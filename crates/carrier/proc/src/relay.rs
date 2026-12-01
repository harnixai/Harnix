//! The product's end of a process's relayed model requests: the answers being sent for its own
//! engine, as the process reads them (`proc.model_read`).
//!
//! The process pulls: an answer is read from the provider no faster than the process reads it,
//! and one read carries at most [`MODEL_PART_MAX`] of it, after waiting at most
//! [`MODEL_READ_WAIT`] for something. A process has at most [`MODEL_STREAMS_MAX`] answers open at
//! once. One it closes (`proc.model_close`), one left unread for [`IDLE`], and every one when its
//! wire goes, is dropped, and its request stopped. What may be sent at all is the instance layer's
//! to decide (`harnix_instance::registry::Adoption::relay_model`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use harnix_carrier_shared::sync::lock;
use harnix_ext::{codes, RpcError};
use harnix_host_api::{ModelPart as Part, ModelReply};
use harnix_pkg_port::socket::CancellationToken;
use harnix_pkg_port::{ModelHead, ModelPart, ModelStream, MODEL_PART_MAX, MODEL_READ_WAIT, MODEL_STREAMS_MAX};

/// An answer nobody read for this long was given up on: a read comes at least every
/// [`MODEL_READ_WAIT`] while the process wants it.
pub(crate) const IDLE: Duration = Duration::from_secs(120);

/// One process's open answers.
pub(crate) struct Relays {
    next: AtomicU64,
    open: Mutex<HashMap<u64, Open>>,
}

struct Open {
    reading: Arc<tokio::sync::Mutex<Reading>>,
    /// Fired when it is dropped: a read waiting on it stops at once.
    stop: CancellationToken,
    /// When a read of it last began.
    touched: Instant,
}

/// An answer, and what a read took of it and left for the next.
struct Reading {
    reply: ModelReply,
    left: Option<Result<Part, String>>,
}

impl Default for Relays {
    fn default() -> Self {
        Self { next: AtomicU64::new(1), open: Mutex::new(HashMap::new()) }
    }
}

fn busy() -> RpcError {
    RpcError::new(codes::BUSY, format!("{MODEL_STREAMS_MAX} model requests are already being sent for this process"))
}

impl Relays {
    /// Whether one more may be opened: what was given up on is dropped first.
    pub(crate) fn admit(&self) -> Result<(), RpcError> {
        let mut open = lock(&self.open);
        sweep(&mut open);
        if open.len() >= MODEL_STREAMS_MAX {
            return Err(busy());
        }
        Ok(())
    }

    /// `reply` kept to be read: its number. Past the limit (another came in meanwhile) it is
    /// dropped, and its request with it.
    pub(crate) fn add(&self, reply: ModelReply) -> Result<ModelStream, RpcError> {
        let mut open = lock(&self.open);
        sweep(&mut open);
        if open.len() >= MODEL_STREAMS_MAX {
            return Err(busy());
        }
        let stream = self.next.fetch_add(1, Ordering::Relaxed);
        let reading = Arc::new(tokio::sync::Mutex::new(Reading { reply, left: None }));
        open.insert(stream, Open { reading, stop: CancellationToken::new(), touched: Instant::now() });
        Ok(ModelStream { stream })
    }

    /// What came of `stream` since its last read: its head, once; its body, up to
    /// [`MODEL_PART_MAX`]; whether it ended. Waits up to [`MODEL_READ_WAIT`] for something.
    pub(crate) async fn read(&self, stream: ModelStream) -> Result<ModelPart, RpcError> {
        let (reading, stop) = {
            let mut open = lock(&self.open);
            sweep(&mut open);
            let Some(entry) = open.get_mut(&stream.stream) else {
                return Err(RpcError::missing(format!("no model request {} is being sent for this process: it ended, or was closed", stream.stream)));
            };
            entry.touched = Instant::now();
            (entry.reading.clone(), entry.stop.clone())
        };
        let Ok(mut reading) = reading.try_lock() else {
            return Err(RpcError::new(codes::BUSY, format!("model request {} is already being read", stream.stream)));
        };
        let mut part = ModelPart { head: None, data_b64: String::new(), end: false };
        let mut data = Vec::new();
        let first = match reading.left.take() {
            Some(left) => Some(left),
            None => tokio::select! {
                next = reading.reply.next() => next,
                _ = stop.cancelled() => return Ok(ModelPart { end: true, ..part }),
                _ = tokio::time::sleep(MODEL_READ_WAIT) => return Ok(part),
            },
        };
        let mut next = first;
        loop {
            match next {
                None => {
                    part.end = true;
                    break;
                }
                Some(Err(why)) if part.head.is_none() && data.is_empty() => {
                    drop(reading);
                    self.close(stream);
                    return Err(RpcError::new(codes::EXTENSION_UNAVAILABLE, why));
                }
                // What came before it goes first; the failure is the next read's.
                Some(Err(why)) => {
                    reading.left = Some(Err(why));
                    break;
                }
                Some(Ok(Part::Head { status, headers })) => part.head = Some(ModelHead { status, headers }),
                Some(Ok(Part::Data(mut piece))) => {
                    let room = MODEL_PART_MAX - data.len();
                    if piece.len() > room {
                        reading.left = Some(Ok(Part::Data(piece.split_off(room))));
                    }
                    data.extend_from_slice(&piece);
                    if data.len() >= MODEL_PART_MAX {
                        break;
                    }
                }
                Some(Ok(other)) => {
                    drop(reading);
                    self.close(stream);
                    return Err(RpcError::new(codes::INTERNAL_ERROR, format!("a part of a relayed answer this end does not know: {other:?}")));
                }
            }
            // What is there already, without waiting for more.
            next = match tokio::time::timeout(Duration::ZERO, reading.reply.next()).await {
                Ok(next) => next,
                Err(_) => break,
            };
        }
        drop(reading);
        if part.end {
            lock(&self.open).remove(&stream.stream);
        }
        part.data_b64 = base64::engine::general_purpose::STANDARD.encode(data);
        Ok(part)
    }

    /// Dropped, and its request stopped.
    pub(crate) fn close(&self, stream: ModelStream) {
        if let Some(open) = lock(&self.open).remove(&stream.stream) {
            open.stop.cancel();
        }
    }

    /// Every one dropped: the process is gone.
    pub(crate) fn clear(&self) {
        for (_, open) in lock(&self.open).drain() {
            open.stop.cancel();
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        lock(&self.open).len()
    }
}

/// Drop what nobody read for [`IDLE`].
fn sweep(open: &mut HashMap<u64, Open>) {
    open.retain(|_, o| {
        let keep = o.touched.elapsed() < IDLE;
        if !keep {
            o.stop.cancel();
        }
        keep
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    /// An answer whose parts the test sends, and which says when it was let go of.
    struct Parts {
        rx: mpsc::Receiver<Result<Part, String>>,
        dropped: Arc<std::sync::atomic::AtomicBool>,
    }

    #[async_trait::async_trait]
    impl harnix_host_api::ModelParts for Parts {
        async fn next(&mut self) -> Option<Result<Part, String>> {
            self.rx.recv().await
        }
    }

    impl Drop for Parts {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::Relaxed);
        }
    }

    fn reply() -> (ModelReply, mpsc::Sender<Result<Part, String>>, Arc<std::sync::atomic::AtomicBool>) {
        let (tx, rx) = mpsc::channel(16);
        let dropped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        (Box::new(Parts { rx, dropped: dropped.clone() }), tx, dropped)
    }

    fn decoded(part: &ModelPart) -> Vec<u8> {
        base64::engine::general_purpose::STANDARD.decode(&part.data_b64).unwrap()
    }

    /// A read takes what is there, head first, up to its size; what is past it is the next read's;
    /// the end comes as it comes and the answer is gone after it.
    #[tokio::test]
    async fn a_read_takes_what_is_there_up_to_its_size() {
        let relays = Relays::default();
        let (reply, tx, _) = reply();
        let stream = relays.add(reply).unwrap();
        tx.send(Ok(Part::Head { status: 200, headers: vec![] })).await.unwrap();
        tx.send(Ok(Part::Data(b"ab".to_vec()))).await.unwrap();
        tx.send(Ok(Part::Data(vec![b'x'; MODEL_PART_MAX]))).await.unwrap();
        let first = relays.read(stream).await.unwrap();
        assert_eq!(first.head.as_ref().map(|h| h.status), Some(200));
        assert_eq!(decoded(&first).len(), MODEL_PART_MAX);
        assert!(!first.end);
        drop(tx);
        let second = relays.read(stream).await.unwrap();
        assert_eq!((second.head.is_none(), decoded(&second).len(), second.end), (true, 2, true));
        assert_eq!(relays.len(), 0);
        assert_eq!(relays.read(stream).await.unwrap_err().code, codes::NOT_FOUND);
    }

    /// A failure after some of the body is the next read's; one with nothing before it is this
    /// read's, and the answer is gone.
    #[tokio::test]
    async fn a_failure_comes_after_what_came_before_it() {
        let relays = Relays::default();
        let (reply, tx, _) = reply();
        let stream = relays.add(reply).unwrap();
        tx.send(Ok(Part::Data(b"ab".to_vec()))).await.unwrap();
        tx.send(Err("it broke off".into())).await.unwrap();
        assert_eq!(decoded(&relays.read(stream).await.unwrap()), b"ab");
        let failed = relays.read(stream).await.unwrap_err();
        assert!(failed.message.contains("broke off"), "{failed:?}");
        assert_eq!(relays.len(), 0);
    }

    /// Closing drops the answer, which stops its request, and ends a read waiting on it at once.
    #[tokio::test]
    async fn closing_stops_the_request_and_a_waiting_read() {
        let relays = Arc::new(Relays::default());
        let (reply, _tx, dropped) = reply();
        let stream = relays.add(reply).unwrap();
        let waiting = tokio::spawn({
            let relays = relays.clone();
            async move { relays.read(stream).await }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        relays.close(stream);
        let read = tokio::time::timeout(Duration::from_secs(5), waiting).await.unwrap().unwrap().unwrap();
        assert!(read.end);
        assert!(dropped.load(Ordering::Relaxed), "the request was not stopped");
    }

    /// No more than its limit at once; a second read of one being read is refused; clearing drops
    /// every one.
    #[tokio::test]
    async fn the_open_answers_are_limited() {
        let relays = Arc::new(Relays::default());
        let mut kept = Vec::new();
        for _ in 0..MODEL_STREAMS_MAX {
            let (reply, tx, dropped) = reply();
            kept.push((relays.add(reply).unwrap(), tx, dropped));
        }
        assert_eq!(relays.admit().unwrap_err().code, codes::BUSY);
        let (reply, _, dropped) = reply();
        assert_eq!(relays.add(reply).unwrap_err().code, codes::BUSY);
        assert!(dropped.load(Ordering::Relaxed), "one past the limit is not sent");

        let stream = kept[0].0;
        let waiting = tokio::spawn({
            let relays = relays.clone();
            async move { relays.read(stream).await }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(relays.read(stream).await.unwrap_err().code, codes::BUSY);
        relays.clear();
        assert!(waiting.await.unwrap().unwrap().end);
        assert!(kept.iter().all(|(_, _, dropped)| dropped.load(Ordering::Relaxed)));
        assert!(relays.admit().is_ok());
    }
}
