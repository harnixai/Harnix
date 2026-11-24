//! Turn events for a package's `events` export: `turn.started` and `turn.settled`, made from the
//! session status the hub publishes (`harnix.sessions.status`).
//!
//! The hub tells every subscriber the sessions that are not idle, each with the turn it runs, and a
//! subscriber that claims a space is told that space's sessions only: the host subscribes in the
//! package's name, so a package is told of its own spaces' turns and no other's. A turn is
//! *started* when a session shows with a turn id it did not show with before, and *settled* when
//! the session no longer shows with that id (it went idle, or its next queued turn took over).
//! A status value is a snapshot, and the hub recomputes it a moment after a change, so a turn that
//! starts and settles inside that moment is never seen. This is the price of using the topic
//! rather than a hub hook; what it carries is exact otherwise. It does not say how a turn ended,
//! so `outcome` is `null`.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

/// The hub topic the turns are read from.
pub(crate) const STATUS_TOPIC: &str = "harnix.sessions.status";

/// One event for the package's `events` export.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TurnEvent {
    pub event: &'static str,
    pub payload: Value,
}

/// The turns running now, as the last status said, and which events the package asked for.
pub(crate) struct Turns {
    wants: BTreeSet<String>,
    running: BTreeMap<(String, String), String>,
}

/// `(instance, session)` → turn id, for the rows of a status value that run a turn.
fn running(value: &Value) -> BTreeMap<(String, String), String> {
    let field = |row: &Value, k: &str| row.get(k).and_then(Value::as_str).map(str::to_string);
    value
        .get("sessions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| Some(((field(row, "instance")?, field(row, "session_id")?), field(row, "turn_id")?)))
        .collect()
}

impl Turns {
    pub(crate) fn new(wants: impl IntoIterator<Item = String>) -> Self {
        Self { wants: wants.into_iter().collect(), running: BTreeMap::new() }
    }

    /// The status as it is when the host first sees it: turns already running are known, and are
    /// not told as started.
    pub(crate) fn seed(&mut self, value: &Value) {
        self.running = running(value);
    }

    /// A new status value: the events it makes, settles first.
    pub(crate) fn observe(&mut self, value: &Value) -> Vec<TurnEvent> {
        let now = running(value);
        let mut events = Vec::new();
        let payload = |(instance, session): &(String, String), turn: &String| {
            json!({"instance": instance, "session_id": session, "turn_id": turn})
        };
        if self.wants.contains("turn.settled") {
            for (key, turn) in self.running.iter().filter(|(key, turn)| now.get(*key) != Some(*turn)) {
                let mut payload = payload(key, turn);
                payload["outcome"] = Value::Null;
                events.push(TurnEvent { event: "turn.settled", payload });
            }
        }
        if self.wants.contains("turn.started") {
            for (key, turn) in now.iter().filter(|(key, turn)| self.running.get(*key) != Some(*turn)) {
                events.push(TurnEvent { event: "turn.started", payload: payload(key, turn) });
            }
        }
        self.running = now;
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(rows: &[(&str, &str, Option<&str>)]) -> Value {
        json!({"sessions": rows.iter().map(|(i, s, t)| json!({
            "instance": i, "session_id": s, "state": if t.is_some() { "running" } else { "queued" },
            "turn_id": t, "queued": 0, "external": false,
        })).collect::<Vec<_>>()})
    }

    fn names(events: &[TurnEvent]) -> Vec<String> {
        events
            .iter()
            .map(|e| format!("{} {} {}", e.event, e.payload["session_id"].as_str().unwrap(), e.payload["turn_id"].as_str().unwrap()))
            .collect()
    }

    #[test]
    fn a_turn_starts_when_it_shows_and_settles_when_it_goes() {
        let mut turns = Turns::new(["turn.started".to_string(), "turn.settled".to_string()]);
        turns.seed(&status(&[("main", "s0", Some("t0"))]));
        // A turn already running when the host looked is not told as started.
        assert!(turns.observe(&status(&[("main", "s0", Some("t0"))])).is_empty());
        let events = turns.observe(&status(&[("main", "s0", Some("t0")), ("main", "s1", Some("t1"))]));
        assert_eq!(names(&events), ["turn.started s1 t1"]);
        assert_eq!(events[0].payload["instance"], json!("main"));
        // s0 settles; s1's next queued turn takes over from its first.
        let events = turns.observe(&status(&[("main", "s1", Some("t2"))]));
        assert_eq!(names(&events), ["turn.settled s0 t0", "turn.settled s1 t1", "turn.started s1 t2"]);
        assert_eq!(events[0].payload["outcome"], Value::Null);
        // A session that only has items queued runs no turn.
        assert_eq!(names(&turns.observe(&status(&[("main", "s1", None)]))), ["turn.settled s1 t2"]);
        assert!(turns.observe(&Value::Null).is_empty());
    }

    #[test]
    fn only_the_events_asked_for_are_made() {
        let mut turns = Turns::new(["turn.settled".to_string()]);
        assert!(turns.observe(&status(&[("main", "s1", Some("t1"))])).is_empty());
        assert_eq!(names(&turns.observe(&status(&[]))), ["turn.settled s1 t1"]);
    }
}
