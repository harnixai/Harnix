//! Where an audit entry ends up.
//!
//! `harnix_authz::Audit` keeps a bounded ring so the diagnostics page can show
//! recent decisions, and a ring dies with the process. concept §6.5 asks for
//! something else: decisions written into the **session timeline**, in order
//! with every other entry, surviving load, fork and resume.
//!
//! The engine already has exactly that seam (`session.appendEntry`), and reusing it rather than
//! building a second log buys one specific thing: **an unknown namespace is
//! inert, never an error.** The kernel never parses an extension entry's
//! payload, so a session whose log contains entries from something that is no
//! longer installed still loads, forks and resumes unchanged. A separate
//! audit file would have had to re-earn that, and would have been a second
//! place where "what happened in this session" is written down.
//!
//! # Not every decision
//!
//! An allow on a read-only method, several times a second, would bury the
//! entries that matter under entries nobody will ever read — and a log nobody
//! reads is the same as no log. What lands here is what someone would go
//! looking for afterwards: a refusal, a device paired or revoked, an
//! extension installed. Routine allows stay in the ring.

use harnix_authz::{AuditEntry, AuditSink};
use std::sync::Arc;

use harnix_hub::Hub;

/// The namespace these entries are filed under. One key, opaque to the
/// engine, and the thing that makes them skippable by anything that does not
/// know what they are.
const NS: &str = "harnix.audit";

/// Writes waiting for the single writer. A caller can make refusals faster than the engine files
/// them; past this they are counted and dropped, as the host's tap drops frames.
const QUEUE: usize = 256;

/// A bounded queue with one task draining it, and a count of what did not fit.
pub(crate) struct Queue<J> {
    tx: tokio::sync::mpsc::Sender<J>,
    dropped: std::sync::atomic::AtomicU64,
}

impl<J: Send + 'static> Queue<J> {
    /// On the runtime `handle`; `write` is called for one job at a time, in order.
    pub fn new<F, Fut>(handle: &tokio::runtime::Handle, capacity: usize, write: F) -> Self
    where
        F: Fn(J) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<J>(capacity);
        handle.spawn(async move {
            while let Some(job) = rx.recv().await {
                write(job).await;
            }
        });
        Self { tx, dropped: std::sync::atomic::AtomicU64::new(0) }
    }

    /// Never waits: `false` when the queue is full, counted.
    pub fn offer(&self, job: J) -> bool {
        let taken = self.tx.try_send(job).is_ok();
        if !taken {
            let n = self.dropped.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            if n == 1 || n.is_power_of_two() {
                tracing::warn!(dropped = n, "audit entries are arriving faster than they are written; dropping");
            }
        }
        taken
    }

    #[cfg(test)]
    pub fn dropped(&self) -> u64 {
        self.dropped.load(std::sync::atomic::Ordering::Relaxed)
    }
}

pub struct TimelineAudit {
    /// Which session an entry belongs to.
    ///
    /// Authorization decides about a *subject and a method*; it has no idea
    /// which conversation was open, and giving it one would be exactly the
    /// leak the layering test forbids. So entries are filed under the session
    /// named in the call's own parameters when there is one, and dropped into
    /// the ring alone when there is not — a device being paired belongs to no
    /// conversation, and inventing one for it would be worse than not having
    /// it in a transcript.
    queue: Queue<(String, &'static str, serde_json::Value)>,
}

impl TimelineAudit {
    /// On the runtime this is called on. Entries go to the `main` instance's engine: a session
    /// elsewhere is kept in the ring only.
    pub fn new(hub: Arc<Hub>) -> Self {
        let handle = tokio::runtime::Handle::current();
        let queue = Queue::new(&handle, QUEUE, move |(session, event, payload): (String, &'static str, serde_json::Value)| {
            let hub = hub.clone();
            async move {
                // A session the engine does not know is refused by it: nothing to say about it.
                if let Err(e) = hub.append_entry_to(harnix_hub::MAIN, &session, NS, event, payload).await {
                    tracing::debug!(error = %e.message, "entry not written to the timeline");
                }
            }
        });
        Self { queue }
    }
}

/// Whether an entry is worth a line in the session's timeline: a refusal always; an allow when the
/// row it was decided by says its calls are (`Access::consequential`), which each row's declarer
/// says for itself — this layer names no method. A name that is not in the table is never one:
/// anyone can make those up, and they would be the timeline's growth.
pub(crate) fn kept(entry: &AuditEntry) -> bool {
    match entry.decision {
        "unknown" => false,
        "allow" => entry.consequential,
        _ => true,
    }
}

impl AuditSink for TimelineAudit {
    fn append(&self, entry: &AuditEntry) {
        if !kept(entry) {
            return;
        }
        // A session id the engine does not know — a typo in a call that was refused, most likely —
        // is refused by it, and that lands in the log only. The write is fire and forget: an
        // audit write must never be able to fail a call, and it must never be able to slow one
        // down either.
        let Some(session) = entry.session.as_deref() else {
            return;
        };
        self.queue.offer((session.to_string(), entry.decision, payload(entry)));
    }
}

/// What an entry's line in the timeline says: who, what and why, and the turn the call was made
/// for when it was made for one.
fn payload(entry: &AuditEntry) -> serde_json::Value {
    let mut payload = serde_json::json!({
        "subject": entry.subject,
        "method": entry.method,
        "reason": entry.reason,
    });
    if let Some(turn) = &entry.turn {
        payload["turn"] = turn.clone().into();
    }
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(decision: &'static str, consequential: bool) -> AuditEntry {
        AuditEntry {
            subject: "device:d".into(),
            method: "anything".into(),
            decision,
            reason: None,
            session: Some("s".into()),
            at_ms: None,
            call_id: None,
            parent: None,
            via: None,
            turn: None,
            consequential,
        }
    }

    /// The rule that keeps the timeline readable: a refusal is always worth a line, an allow only
    /// when its row says so. Which rows say so is pinned with the whole route table
    /// (`crates/cli/tests/method_table.rs`).
    #[test]
    fn a_refusal_is_kept_and_an_allow_only_when_its_row_says_so() {
        assert!(kept(&entry("refuse", false)));
        assert!(kept(&entry("allow", true)));
        assert!(!kept(&entry("allow", false)));
        // A made-up name is a probe, not a refusal.
        assert!(!kept(&entry("unknown", false)));
    }

    /// A caller outrunning the writer costs a bounded queue, not memory: what does not fit is
    /// dropped and counted, and what fit is written in order once the writer is free.
    #[tokio::test]
    async fn a_full_queue_drops_and_counts() {
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let written = Arc::new(std::sync::Mutex::new(Vec::new()));
        let queue = {
            let (gate, written) = (gate.clone(), written.clone());
            Queue::new(&tokio::runtime::Handle::current(), 4, move |n: u32| {
                let (gate, written) = (gate.clone(), written.clone());
                async move {
                    gate.acquire().await.unwrap().forget();
                    written.lock().unwrap().push(n);
                }
            })
        };
        // The writer takes one and waits on the gate; four more fit; the rest are dropped.
        assert!(queue.offer(0));
        tokio::task::yield_now().await;
        for n in 1..=4 {
            assert!(queue.offer(n));
        }
        for n in 5..105 {
            assert!(!queue.offer(n));
        }
        assert_eq!(queue.dropped(), 100);
        gate.add_permits(100);
        for _ in 0..50 {
            if written.lock().unwrap().len() == 5 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert_eq!(*written.lock().unwrap(), vec![0, 1, 2, 3, 4]);
    }

    /// A line says the turn its call was made for, and nothing of one when it was made for none.
    #[test]
    fn a_line_says_the_turn_of_its_call() {
        let mut e = entry("refuse", false);
        assert!(payload(&e).get("turn").is_none());
        e.turn = Some("t1".into());
        assert_eq!(payload(&e)["turn"], "t1");
    }
}
