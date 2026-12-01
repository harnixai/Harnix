//! The product's end of a process's relayed model requests: the answers being sent for its own
//! engine, as the process reads them (`proc.model_read`).
//!
//! The process pulls: an answer is read from the provider no faster than the process reads it,
//! and one read carries at most [`MODEL_PART_MAX`] of it, after waiting at most
//! [`MODEL_READ_WAIT`] for something. A process has at most [`MODEL_STREAMS_MAX`] answers open at
//! once, counting the ones being readied (a slot is taken before the instance layer is asked, and
//! given back if nothing comes of it). One it closes (`proc.model_close`), one never read within
//! [`FIRST_READ_WITHIN`] (its open's answer never reached the process), one left unread for
//! [`IDLE`], and every one when its wire goes, is dropped, and its request stopped. What may be sent at all is the instance layer's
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

/// An answer never read this long after it was opened is one whose opening the process gave up on
/// before it heard of it.
pub(crate) const FIRST_READ_WITHIN: Duration = Duration::from_secs(30);

/// One process's open answers.
pub(crate) struct Relays {
    next: AtomicU64,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    open: HashMap<u64, Open>,
    /// Slots taken by opens still being readied.
    reserved: usize,
}

impl State {
    fn taken(&self) -> usize {
        self.open.len() + self.reserved
    }

    /// Drop what was given up on, as of `now`.
    fn sweep(&mut self, now: Instant) {
        self.open.retain(|_, o| {
            let limit = if o.read { IDLE } else { FIRST_READ_WITHIN };
            let keep = now.saturating_duration_since(o.touched) < limit;
            if !keep {
                o.stop.cancel();
            }
            keep
        });
    }
}

struct Open {
    reading: Arc<tokio::sync::Mutex<Reading>>,
    /// Fired when it is dropped: a read waiting on it stops at once.
    stop: CancellationToken,
    /// When it was opened, or a read of it last began.
    touched: Instant,
    /// Whether it has been read at all.
    read: bool,
}

/// A slot taken for an open being readied: given back when dropped unless the answer took it.
pub(crate) struct Reservation<'a> {
    relays: &'a Relays,
    held: bool,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        if self.held {
            lock(&self.relays.state).reserved -= 1;
        }
    }
}

/// An answer, and what a read took of it and left for the next.
struct Reading {
    reply: ModelReply,
    left: Option<Result<Part, String>>,
}

impl Default for Relays {
    fn default() -> Self {
        Self { next: AtomicU64::new(1), state: Mutex::new(State::default()) }
    }
}

fn busy() -> RpcError {
    RpcError::new(codes::BUSY, format!("{MODEL_STREAMS_MAX} model requests are already being sent for this process"))
}

impl Relays {
    /// A slot for one more, taken now: what was given up on is dropped first. None free, `BUSY`.
    pub(crate) fn admit(&self) -> Result<Reservation<'_>, RpcError> {
        let mut state = lock(&self.state);
        state.sweep(Instant::now());
        if state.taken() >= MODEL_STREAMS_MAX {
            return Err(busy());
        }
        state.reserved += 1;
        Ok(Reservation { relays: self, held: true })
    }

    /// `reply` kept to be read, in the slot `reservation` took: its number.
    pub(crate) fn add(&self, mut reservation: Reservation<'_>, reply: ModelReply) -> ModelStream {
        let mut state = lock(&self.state);
        state.reserved -= 1;
        reservation.held = false;
        let stream = self.next.fetch_add(1, Ordering::Relaxed);
        let reading = Arc::new(tokio::sync::Mutex::new(Reading { reply, left: None }));
        state.open.insert(stream, Open { reading, stop: CancellationToken::new(), touched: Instant::now(), read: false });
        ModelStream { stream }
    }

    /// What came of `stream` since its last read: its head, once; its body, up to
    /// [`MODEL_PART_MAX`]; whether it ended. Waits up to [`MODEL_READ_WAIT`] for something.
    pub(crate) async fn read(&self, stream: ModelStream) -> Result<ModelPart, RpcError> {
        let (reading, stop) = {
            let mut state = lock(&self.state);
            state.sweep(Instant::now());
            let Some(entry) = state.open.get_mut(&stream.stream) else {
                return Err(RpcError::missing(format!("no model request {} is being sent for this process: it ended, or was closed", stream.stream)));
            };
            entry.touched = Instant::now();
            entry.read = true;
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
            lock(&self.state).open.remove(&stream.stream);
        }
        part.data_b64 = base64::engine::general_purpose::STANDARD.encode(data);
        Ok(part)
    }

    /// Dropped, and its request stopped.
    pub(crate) fn close(&self, stream: ModelStream) {
        if let Some(open) = lock(&self.state).open.remove(&stream.stream) {
            open.stop.cancel();
        }
    }

    /// Every one dropped: the process is gone.
    pub(crate) fn clear(&self) {
        for (_, open) in lock(&self.state).open.drain() {
            open.stop.cancel();
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        lock(&self.state).open.len()
    }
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
        let stream = relays.add(relays.admit().unwrap(), reply);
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
        let stream = relays.add(relays.admit().unwrap(), reply);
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
        let stream = relays.add(relays.admit().unwrap(), reply);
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

    /// A slot is taken as an open is admitted, so opens being readied at once count against the
    /// limit; one that comes to nothing gives its slot back.
    #[tokio::test]
    async fn an_admitted_open_holds_its_slot_until_it_is_added_or_dropped() {
        let relays = Relays::default();
        let slots: Vec<Reservation<'_>> = (0..MODEL_STREAMS_MAX).map(|_| relays.admit().unwrap()).collect();
        assert_eq!(relays.admit().err().map(|e| e.code), Some(codes::BUSY), "past the limit while all are being readied");
        let mut slots = slots.into_iter();
        drop(slots.next());
        let again = relays.admit().unwrap();
        let (reply, _tx, _) = reply();
        relays.add(again, reply);
        assert_eq!(relays.admit().err().map(|e| e.code), Some(codes::BUSY));
        drop(slots);
        assert!(relays.admit().is_ok());
    }

    /// An answer never read soon after it was opened — the process gave up on its opening before
    /// it heard of it — is dropped, and its request stopped; one read goes on until it idles.
    #[tokio::test]
    async fn an_answer_never_read_is_dropped_soon() {
        let relays = Relays::default();
        let (unread, _tx1, dropped) = reply();
        relays.add(relays.admit().unwrap(), unread);
        let (read, tx2, kept) = reply();
        let stream = relays.add(relays.admit().unwrap(), read);
        tx2.send(Ok(Part::Head { status: 200, headers: vec![] })).await.unwrap();
        relays.read(stream).await.unwrap();
        lock(&relays.state).sweep(Instant::now() + FIRST_READ_WITHIN + Duration::from_secs(1));
        assert!(dropped.load(Ordering::Relaxed), "an answer never read was kept");
        assert!(!kept.load(Ordering::Relaxed));
        assert_eq!(relays.len(), 1);
        lock(&relays.state).sweep(Instant::now() + IDLE + Duration::from_secs(1));
        assert_eq!(relays.len(), 0);
    }

    /// No more than its limit at once; a second read of one being read is refused; clearing drops
    /// every one.
    #[tokio::test]
    async fn the_open_answers_are_limited() {
        let relays = Arc::new(Relays::default());
        let mut kept = Vec::new();
        for _ in 0..MODEL_STREAMS_MAX {
            let (reply, tx, dropped) = reply();
            kept.push((relays.add(relays.admit().unwrap(), reply), tx, dropped));
        }
        assert_eq!(relays.admit().err().map(|e| e.code), Some(codes::BUSY));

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
