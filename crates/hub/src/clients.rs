//! Who is watching, and how a frame reaches them.
//!
//! A client here is a `dyn FrameSink` and nothing more. Whether that is one
//! bidirectional connection, two download-only streams or a poll queue is the
//! transport's business — and the fact that this file cannot tell is what
//! makes concept §3.3.3's fifth invariant ("adding a topology does not touch the hub")
//! checkable rather than aspirational.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, RwLock};

use harnix_contract::sync::lock;
use harnix_contract::{Channel, Frame, FrameSink};
use tokio::sync::{mpsc, oneshot};

pub use harnix_kernel::ClientId;

#[derive(Default)]
pub struct Clients {
    sinks: RwLock<HashMap<ClientId, Arc<dyn FrameSink>>>,
    /// Clients whose downstream answered `false`: gone, and sent nothing more
    /// until the transport removes them (`Hub::remove_client`), which it does
    /// once it notices the same thing. Shared with every [`Outgoing`], which
    /// delivers after the hub's lock is released.
    gone: Arc<Mutex<HashSet<ClientId>>>,
}

impl Clients {
    pub fn insert(&self, id: ClientId, sink: Arc<dyn FrameSink>) {
        lock(&self.gone).remove(&id);
        self.sinks.write().unwrap_or_else(|e| e.into_inner()).insert(id, sink);
    }

    pub fn remove(&self, id: ClientId) {
        self.sinks.write().unwrap_or_else(|e| e.into_inner()).remove(&id);
        lock(&self.gone).remove(&id);
    }

    /// A frame for a named set — a session's watchers — to send once the hub's lock is released.
    pub fn to_many(&self, ids: &[ClientId], frame: Frame) -> Outgoing {
        let sinks = self.sinks.read().unwrap_or_else(|e| e.into_inner());
        let to = ids
            .iter()
            .filter_map(|id| sinks.get(id).map(|sink| (*id, sink.clone())))
            .collect();
        self.outgoing(to, frame)
    }

    /// A frame for everyone. Only for host events: a client watching the sidebar
    /// must not receive every session's body just to learn which one is
    /// running (concept §3.3.1).
    pub fn to_all(&self, frame: Frame) -> Outgoing {
        debug_assert_eq!(frame.channel, Channel::HostEvents);
        let to = self.sinks.read().unwrap_or_else(|e| e.into_inner()).iter().map(|(id, sink)| (*id, sink.clone())).collect();
        self.outgoing(to, frame)
    }

    fn outgoing(&self, to: Vec<(ClientId, Arc<dyn FrameSink>)>, frame: Frame) -> Outgoing {
        Outgoing { to, gone: self.gone.clone(), frame }
    }

    /// Whether a client's downstream has said it is gone.
    #[cfg(test)]
    pub fn is_gone(&self, id: ClientId) -> bool {
        lock(&self.gone).contains(&id)
    }
}

/// How many frames may wait for one client. A downstream returns at once (`FrameSink::deliver`),
/// so a queue this long is one that has stopped taking them: the client is gone, as when its
/// downstream answers `false`, and catches up from the hub's buffer when it comes back.
const QUEUE: usize = 1024;

/// Sends the hub's frames outside its lock: each client by a task of its own, started at its
/// first frame, so a client whose downstream takes its time holds up its own frames and no one
/// else's. Each client gets its frames in the order they were handed over (under the lock),
/// within a batch and across batches.
#[derive(Default)]
pub struct Dispatch {
    /// Held while one batch is queued, so every client sees the batches in one order.
    senders: Mutex<HashMap<ClientId, Sender>>,
}

/// One client's sending task, and the queue it reads.
struct Sender {
    sink: Arc<dyn FrameSink>,
    queue: mpsc::Sender<Queued>,
    task: tokio::task::JoinHandle<()>,
}

/// A frame waiting for its client, holding its batch's answer until it is sent or dropped.
struct Queued {
    frame: Frame,
    _batch: Arc<Answer>,
}

/// Answers a batch when the last of its frames lets go of it: sent, or dropped with a client
/// that went.
struct Answer(Option<oneshot::Sender<()>>);

impl Drop for Answer {
    fn drop(&mut self) {
        if let Some(done) = self.0.take() {
            let _ = done.send(());
        }
    }
}

impl Dispatch {
    /// Queue a batch. The answer comes once every recipient has been sent its frames — or has
    /// gone — and at once for an empty batch. A caller that stops waiting does not stop the batch.
    pub fn submit(&self, out: Vec<Outgoing>) -> oneshot::Receiver<()> {
        let (done, sent) = oneshot::channel();
        let batch = Arc::new(Answer(Some(done)));
        let mut senders = lock(&self.senders);
        for o in out {
            for (id, sink) in o.to {
                if !sink.wants(o.frame.channel) || lock(&o.gone).contains(&id) {
                    continue;
                }
                // A task that ended, or one for a sink since replaced under the same id, is not reused.
                let running = matches!(senders.get(&id), Some(s) if Arc::ptr_eq(&s.sink, &sink) && !s.queue.is_closed());
                if !running {
                    if let Some(old) = senders.insert(id, Sender::start(id, sink, o.gone.clone())) {
                        old.task.abort();
                    }
                }
                let sender = &senders[&id];
                let queued = Queued { frame: o.frame.clone(), _batch: batch.clone() };
                if let Err(mpsc::error::TrySendError::Full(_)) = sender.queue.try_send(queued) {
                    tracing::debug!(client = id.0, "a client's downstream stopped taking frames; nothing more is sent to it");
                    lock(&o.gone).insert(id);
                    if let Some(s) = senders.remove(&id) {
                        s.task.abort();
                    }
                }
            }
        }
        sent
    }

    /// End a client's sending task; what it had queued is dropped.
    pub fn remove(&self, id: ClientId) {
        if let Some(s) = lock(&self.senders).remove(&id) {
            s.task.abort();
        }
    }
}

impl Sender {
    fn start(id: ClientId, sink: Arc<dyn FrameSink>, gone: Arc<Mutex<HashSet<ClientId>>>) -> Self {
        let (queue, mut rx) = mpsc::channel::<Queued>(QUEUE);
        let to = sink.clone();
        let task = tokio::spawn(async move {
            while let Some(Queued { frame, _batch }) = rx.recv().await {
                if lock(&gone).contains(&id) {
                    return;
                }
                // `false` means gone (`FrameSink::deliver`): not sent to again. Ignoring that kept
                // a closed connection counted as a watcher, every frame of every session it had
                // watched handed to a queue nobody drained.
                if !to.deliver(frame).await {
                    tracing::debug!(client = id.0, "a client's downstream is gone; nothing more is sent to it");
                    lock(&gone).insert(id);
                    return;
                }
            }
        });
        Self { sink, queue, task }
    }
}

/// Who a frame goes to, decided under the hub's lock and sent after it.
///
/// The recipients are a snapshot taken with the frame's seq and its place in the replay buffer,
/// so a client attaching meanwhile either is in it or finds the frame in its replay — never both,
/// never neither. Sending outside the lock means a downstream that takes its time holds up its
/// own frames, not every session's state nor the other clients ([`Dispatch`]).
pub struct Outgoing {
    to: Vec<(ClientId, Arc<dyn FrameSink>)>,
    gone: Arc<Mutex<HashSet<ClientId>>>,
    frame: Frame,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    /// Takes `open` frames, then answers `false` as a closed connection does.
    struct Closing {
        open: usize,
        seen: AtomicUsize,
    }

    #[async_trait::async_trait]
    impl FrameSink for Closing {
        async fn deliver(&self, _frame: Frame) -> bool {
            self.seen.fetch_add(1, Ordering::SeqCst) < self.open
        }
    }

    /// Takes every frame and keeps it.
    #[derive(Default)]
    struct Record(Mutex<Vec<String>>);

    #[async_trait::async_trait]
    impl FrameSink for Record {
        async fn deliver(&self, frame: Frame) -> bool {
            lock(&self.0).push(frame.payload.to_string());
            tokio::task::yield_now().await;
            true
        }
    }

    impl Record {
        fn seen(&self) -> Vec<String> {
            lock(&self.0).clone()
        }

        /// Wait until `n` frames are in, or a second has passed.
        async fn until(&self, n: usize) -> bool {
            tokio::time::timeout(Duration::from_secs(1), async {
                while lock(&self.0).len() < n {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .is_ok()
        }
    }

    /// Never takes a frame: a downstream that breaks the "return at once" rule.
    struct Stuck;

    #[async_trait::async_trait]
    impl FrameSink for Stuck {
        async fn deliver(&self, _frame: Frame) -> bool {
            std::future::pending().await
        }
    }

    /// Takes the first frame once `release` is notified, the rest at once.
    #[derive(Default)]
    struct Gated {
        seen: Mutex<Vec<String>>,
        release: tokio::sync::Notify,
    }

    #[async_trait::async_trait]
    impl FrameSink for Gated {
        async fn deliver(&self, frame: Frame) -> bool {
            if lock(&self.seen).is_empty() {
                self.release.notified().await;
            }
            lock(&self.seen).push(frame.payload.to_string());
            true
        }
    }

    fn frame(s: impl Into<String>) -> Frame {
        Frame::session("s", s.into())
    }

    #[tokio::test]
    async fn a_downstream_that_never_takes_a_frame_does_not_hold_up_the_others() {
        let clients = Clients::default();
        let dispatch = Dispatch::default();
        let fine = Arc::new(Record::default());
        clients.insert(ClientId(1), Arc::new(Stuck));
        clients.insert(ClientId(2), fine.clone());
        for n in 0..3 {
            drop(dispatch.submit(vec![clients.to_many(&[ClientId(1), ClientId(2)], frame(format!("f{n}")))]));
        }
        assert!(fine.until(3).await, "the other client got {:?}", fine.seen());
        assert_eq!(fine.seen(), ["f0", "f1", "f2"]);
    }

    /// Each client gets its frames in the order they were handed over, within a batch and
    /// across batches, whatever the others are sent.
    #[tokio::test]
    async fn each_client_gets_its_frames_in_order() {
        let clients = Clients::default();
        let dispatch = Dispatch::default();
        let (a, b) = (Arc::new(Record::default()), Arc::new(Record::default()));
        clients.insert(ClientId(1), a.clone());
        clients.insert(ClientId(2), b.clone());
        let mut last = None;
        for n in 0..20 {
            last = Some(dispatch.submit(vec![
                clients.to_many(&[ClientId(1), ClientId(2)], frame(format!("both-{n}"))),
                clients.to_many(&[ClientId(2)], frame(format!("b-{n}"))),
                clients.to_many(&[ClientId(2), ClientId(1)], frame(format!("again-{n}"))),
            ]));
        }
        last.unwrap().await.unwrap();
        let want_a: Vec<String> = (0..20).flat_map(|n| [format!("both-{n}"), format!("again-{n}")]).collect();
        let want_b: Vec<String> =
            (0..20).flat_map(|n| [format!("both-{n}"), format!("b-{n}"), format!("again-{n}")]).collect();
        assert_eq!(a.seen(), want_a);
        assert_eq!(b.seen(), want_b);
    }

    /// The answer waits for every recipient of the batch; one recipient waiting does not keep
    /// the others from theirs.
    #[tokio::test]
    async fn the_answer_comes_once_every_recipient_has_its_frames() {
        let clients = Clients::default();
        let dispatch = Dispatch::default();
        let gated = Arc::new(Gated::default());
        let fine = Arc::new(Record::default());
        clients.insert(ClientId(1), gated.clone());
        clients.insert(ClientId(2), fine.clone());
        let mut sent = dispatch.submit(vec![clients.to_many(&[ClientId(1), ClientId(2)], frame("x"))]);
        assert!(fine.until(1).await);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(sent.try_recv().is_err(), "answered before every recipient had the frame");
        gated.release.notify_one();
        tokio::time::timeout(Duration::from_secs(1), sent).await.unwrap().unwrap();
        assert_eq!(*lock(&gated.seen), ["x"]);
    }

    /// A client whose queue fills is gone: dropped from the batches it holds up, its sending
    /// task ended, the others sent everything.
    #[tokio::test]
    async fn a_client_whose_queue_overflows_is_gone() {
        let clients = Clients::default();
        let dispatch = Dispatch::default();
        let stuck: Arc<dyn FrameSink> = Arc::new(Stuck);
        let fine = Arc::new(Record::default());
        clients.insert(ClientId(1), stuck.clone());
        clients.insert(ClientId(2), fine.clone());
        let total = QUEUE + 10;
        let mut answers = Vec::new();
        for n in 0..total {
            answers.push(dispatch.submit(vec![clients.to_many(&[ClientId(1), ClientId(2)], frame(format!("f{n}")))]));
            // The other client keeps up, as a downstream that returns at once does.
            assert!(fine.until(n + 1).await);
        }
        let all = futures_all(answers);
        tokio::time::timeout(Duration::from_secs(2), all).await.expect("a batch waits on the client that overflowed");
        assert!(clients.is_gone(ClientId(1)));
        assert_eq!(fine.seen().len(), total);
        // The client list holds one, this test one; the sending task let go of its own.
        let ended = tokio::time::timeout(Duration::from_secs(1), async {
            while Arc::strong_count(&stuck) > 2 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        });
        assert!(ended.await.is_ok(), "the gone client's sending task is still running");
    }

    async fn futures_all(answers: Vec<oneshot::Receiver<()>>) {
        for a in answers {
            let _ = a.await;
        }
    }

    #[tokio::test]
    async fn a_downstream_that_is_gone_is_not_sent_to_again() {
        let clients = Clients::default();
        let gone = Arc::new(Closing { open: 1, seen: AtomicUsize::new(0) });
        let fine = Arc::new(Closing { open: usize::MAX, seen: AtomicUsize::new(0) });
        clients.insert(ClientId(1), gone.clone());
        clients.insert(ClientId(2), fine.clone());
        let dispatch = Dispatch::default();
        for _ in 0..5 {
            let host = clients.to_all(Frame::host("x".into()));
            let session = clients.to_many(&[ClientId(1), ClientId(2)], Frame::session("s", "y".into()));
            dispatch.submit(vec![host, session]).await.unwrap();
        }
        // One taken, one refused, and nothing after.
        assert_eq!(gone.seen.load(Ordering::SeqCst), 2);
        assert!(clients.is_gone(ClientId(1)));
        assert_eq!(fine.seen.load(Ordering::SeqCst), 10);
        assert!(!clients.is_gone(ClientId(2)));
        dispatch.remove(ClientId(1));
        clients.remove(ClientId(1));
        assert!(!clients.is_gone(ClientId(1)));
    }
}
