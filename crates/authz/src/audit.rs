//! What was decided, and what came of it.
//!
//! An authorization decision, a plugin call and its outcome, a permission
//! answer, a device paired or revoked: all of it is recorded and can be
//! asked about. "My plugin does nothing" is otherwise a guess
//! (concept_and_architecture.md §2.4, §6.5).
//!
//! The ring is in memory and bounded. The durable home for these is the
//! session timeline as engine extension entries, where an unknown namespace
//! is skippable — so uninstalling a plugin does not make its history
//! unreadable. `AuditSink` is where that lands; this crate keeps no files.

use std::sync::Mutex;

use harnix_contract::sync::lock;
use harnix_contract::Subject;
use harnix_kernel::CallContext;
use serde::Serialize;

/// The longest method name an entry keeps. The name is whatever the caller sent, and an entry sits
/// in the ring and in a transcript.
pub const MAX_METHOD_BYTES: usize = 256;

fn clipped(method: &str) -> String {
    if method.len() <= MAX_METHOD_BYTES {
        return method.to_string();
    }
    let mut end = MAX_METHOD_BYTES;
    while !method.is_char_boundary(end) {
        end -= 1;
    }
    method[..end].to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Allow,
    #[serde(rename = "refuse")]
    Refuse(&'static str),
    /// Not in the table at all.
    Unknown,
}

impl Decision {
    pub fn as_str(&self) -> &'static str {
        match self {
            Decision::Allow => "allow",
            Decision::Refuse(_) => "refuse",
            Decision::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditEntry {
    pub subject: String,
    pub method: String,
    pub decision: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
    /// The session this call named, if it named one.
    ///
    /// Read out of the call's own parameters rather than known by this layer:
    /// authorization decides about a subject and a method and must not learn
    /// what a session is. It is here because a durable sink needs somewhere
    /// to file the entry, and `None` simply means there is nowhere — a device
    /// being paired belongs to no conversation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// When, in milliseconds since the epoch: on what changed the table at
    /// runtime (a package's names declared or withdrawn), where "when"
    /// is half the question. A decision on a call is in order in the ring and
    /// carries none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<u64>,
    /// The call decided, by the id this process gave it: on a decision about a call.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call_id: Option<u64>,
    /// The call it was made while handling, when it was made by one: an extension acting for a
    /// device, a module calling while it answers. The audit reads as a tree.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<u64>,
    /// The extension whose page in a frame made a device's call: `ext:<id>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// The session's turn the call was made for, by its id: a call an extension's tool made, and
    /// every call made while handling it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<String>,
    /// The row says a call it lets through is worth keeping (`Access::consequential`), not only a
    /// refusal: what a durable sink files.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub consequential: bool,
}

/// What a runtime change to the table was, as an entry's `decision`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// A name was put in the table.
    Declare,
    /// A name was taken out again.
    Withdraw,
    /// Putting a name in was refused, and nothing was written.
    Refuse,
    /// An existing name was opened to an extension package (its `calls`
    /// capability, as its manifest asks).
    Grant,
    /// That grant was taken back, with the package.
    Revoke,
}

impl Change {
    pub fn as_str(&self) -> &'static str {
        match self {
            Change::Declare => "declare",
            Change::Withdraw => "withdraw",
            Change::Refuse => "refuse",
            Change::Grant => "grant",
            Change::Revoke => "revoke",
        }
    }
}

/// Somewhere entries outlive the process. Wired by the app to the engine's
/// extension-entry log; absent, the ring is all there is.
pub trait AuditSink: Send + Sync {
    fn append(&self, entry: &AuditEntry);
}

pub struct Audit {
    ring: Mutex<std::collections::VecDeque<AuditEntry>>,
    capacity: usize,
    sink: Mutex<Option<Box<dyn AuditSink>>>,
}

impl Default for Audit {
    fn default() -> Self {
        Self::with_capacity(2048)
    }
}

impl Audit {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            ring: Mutex::new(std::collections::VecDeque::with_capacity(capacity.min(256))),
            capacity,
            sink: Mutex::new(None),
        }
    }

    pub fn set_sink(&self, sink: Box<dyn AuditSink>) {
        *lock(&self.sink) = Some(sink);
    }

    pub fn record(
        &self,
        subject: &Subject,
        method: &str,
        decision: Decision,
        reason: Option<&'static str>,
        session: Option<String>,
    ) {
        self.push(AuditEntry {
            subject: subject.label(),
            method: clipped(method),
            decision: decision.as_str(),
            reason,
            session,
            at_ms: None,
            call_id: None,
            parent: None,
            via: None,
            turn: None,
            consequential: false,
        });
    }

    /// A decision about one call: [`Audit::record`], with the call's id and its parent's.
    pub fn record_call(
        &self,
        cx: &CallContext,
        method: &str,
        decision: Decision,
        reason: Option<&'static str>,
        session: Option<String>,
        consequential: bool,
    ) {
        self.push(AuditEntry {
            subject: cx.subject.label(),
            method: clipped(method),
            decision: decision.as_str(),
            reason,
            session,
            at_ms: None,
            call_id: Some(cx.call_id.get()),
            parent: cx.parent.map(|p| p.get()),
            via: cx.on_behalf_of.as_ref().map(|ext| format!("ext:{ext}")),
            turn: cx.turn.as_ref().map(|t| t.turn_id.clone()),
            consequential,
        });
    }

    /// A change to the table at runtime: `subject` (the host component carrying the
    /// package) declared or withdrew `name`, or was refused it. `reason`
    /// says on whose behalf, or why not.
    pub fn record_change(&self, subject: &Subject, name: &str, change: Change, reason: Option<&'static str>) {
        let at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        self.push(AuditEntry {
            subject: subject.label(),
            method: clipped(name),
            decision: change.as_str(),
            reason,
            session: None,
            at_ms: Some(at_ms),
            call_id: None,
            parent: None,
            via: None,
            turn: None,
            consequential: false,
        });
    }

    fn push(&self, entry: AuditEntry) {
        if let Some(sink) = lock(&self.sink).as_ref() {
            sink.append(&entry);
        }
        let mut ring = lock(&self.ring);
        if ring.len() == self.capacity {
            ring.pop_front();
        }
        ring.push_back(entry);
    }

    pub fn recent(&self, limit: usize) -> Vec<AuditEntry> {
        let ring = lock(&self.ring);
        ring.iter().rev().take(limit).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A panic while the ring was held does not turn every later call into a second panic: the
    /// next decision is still recorded and read back.
    #[test]
    fn a_poisoned_ring_still_records() {
        let audit = std::sync::Arc::new(Audit::with_capacity(4));
        let held = audit.clone();
        let _ = std::thread::spawn(move || {
            let _ring = held.ring.lock().unwrap();
            panic!("while holding the ring");
        })
        .join();
        assert!(audit.ring.is_poisoned());
        let subject = Subject::Device { id: harnix_contract::LOCAL_DEVICE.into() };
        audit.record(&subject, "harnix.ping", Decision::Allow, None, None);
        assert_eq!(audit.recent(1)[0].method, "harnix.ping");
    }

    /// A call's entry says which call it was and which call it was made in.
    #[test]
    fn a_call_is_recorded_with_its_id_and_its_parent() {
        let audit = Audit::default();
        let root = CallContext::root(Subject::Device { id: "d".into() }, None);
        let child = root.child(&harnix_contract::ExtId::native("system").unwrap(), false);
        audit.record_call(&root, "system.compact", Decision::Allow, None, None, false);
        audit.record_call(&child, "engine.session.compact", Decision::Allow, None, None, false);
        let [inner, outer] = [&audit.recent(2)[0], &audit.recent(2)[1]];
        assert_eq!(outer.call_id, Some(root.call_id.get()));
        assert_eq!(outer.parent, None);
        assert_eq!(inner.parent, outer.call_id);
        assert_eq!(inner.subject, "ext:system");
        let json = serde_json::to_value(outer).unwrap();
        assert!(json.get("parent").is_none(), "{json}");
        assert!(json.get("turn").is_none(), "a call made for no turn says none: {json}");
    }

    /// A name the caller made up is kept clipped, not whole.
    #[test]
    fn a_long_method_name_is_clipped() {
        let audit = Audit::default();
        let subject = Subject::Device { id: "d".into() };
        let long = format!("{}é", "x".repeat(MAX_METHOD_BYTES - 1));
        audit.record(&subject, &long, Decision::Unknown, None, None);
        audit.record(&subject, &"y".repeat(1 << 20), Decision::Unknown, None, None);
        let recent = audit.recent(2);
        assert!(recent.iter().all(|e| e.method.len() <= MAX_METHOD_BYTES));
        assert_eq!(recent[1].method.len(), MAX_METHOD_BYTES - 1);
    }

    /// A call made for a turn, and one made while handling it, say which turn.
    #[test]
    fn a_call_made_for_a_turn_is_recorded_with_it() {
        let audit = Audit::default();
        let turn = harnix_kernel::TurnRef::new("main", "s", "t1");
        let root = CallContext::root(Subject::extension(harnix_contract::ExtId::native("acme").unwrap()), None)
            .for_turn(Some(turn));
        let child = root.child(&harnix_contract::ExtId::native("system").unwrap(), false);
        audit.record_call(&child, "engine.session.compact", Decision::Refuse("no"), None, Some("s".into()), false);
        let entry = &audit.recent(1)[0];
        assert_eq!(entry.turn.as_deref(), Some("t1"));
        assert_eq!(serde_json::to_value(entry).unwrap()["turn"], "t1");
    }
}
