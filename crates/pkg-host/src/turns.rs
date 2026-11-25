//! Turn events for a package's `events` export: `turn.started` and `turn.settled`.
//!
//! **Started** is read from the session status the hub publishes (`harnix.sessions.status`). The
//! hub tells every subscriber the sessions that are not idle, each with the turn it runs, and a
//! subscriber that claims a space is told that space's sessions only: the host subscribes in the
//! package's name, so a package is told of its own spaces' turns and no other's. A turn is
//! started when a session shows with a turn id it did not show with before. A status value is a
//! snapshot, and the hub recomputes it a moment after a change, so a turn that starts and settles
//! inside that moment is never seen starting.
//!
//! **Settled** comes from the product's record of the turn ([`Turns::settled`], from
//! `Control::turn_outcome`), which carries how it ended: its `outcome` is `{stop_reason, usage,
//! usage_breakdown, api_calls, tool_calls}`. The record is made before the hub recomputes the
//! status, so it is told first, and a turn too short to be seen starting is still told settled.
//! A turn that goes from the status without a record having come (a product that sends none, a
//! session lent to the space from another, a record dropped on the way) is told settled then, with
//! `outcome: null`. Either way a turn is told settled once: the turns told lately are kept, and a
//! status value computed before a record came does not bring its turn back.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde_json::{json, Value};

/// The hub topic the turns are read from.
pub(crate) const STATUS_TOPIC: &str = "harnix.sessions.status";

/// How many turns told settled are kept, so that none is told twice.
const SETTLED_KEPT: usize = 256;

/// One event for the package's `events` export.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TurnEvent {
    pub event: &'static str,
    pub payload: Value,
}

type Key = (String, String);

/// The turns running now, as the last status said, the turns told settled lately, and which
/// events the package asked for.
pub(crate) struct Turns {
    wants: BTreeSet<String>,
    running: BTreeMap<Key, String>,
    settled: VecDeque<(Key, String)>,
}

/// `(instance, session)` → turn id, for the rows of a status value that run a turn.
fn running(value: &Value) -> BTreeMap<Key, String> {
    let field = |row: &Value, k: &str| row.get(k).and_then(Value::as_str).map(str::to_string);
    value
        .get("sessions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| Some(((field(row, "instance")?, field(row, "session_id")?), field(row, "turn_id")?)))
        .collect()
}

fn payload((instance, session): &Key, turn: &str) -> Value {
    json!({"instance": instance, "session_id": session, "turn_id": turn})
}

impl Turns {
    pub(crate) fn new(wants: impl IntoIterator<Item = String>) -> Self {
        Self { wants: wants.into_iter().collect(), running: BTreeMap::new(), settled: VecDeque::new() }
    }

    /// The status as it is when the host first sees it: turns already running are known, and are
    /// not told as started.
    pub(crate) fn seed(&mut self, value: &Value) {
        self.running = running(value);
    }

    fn was_settled(&self, key: &Key, turn: &str) -> bool {
        self.settled.iter().any(|(k, t)| k == key && t == turn)
    }

    fn remember(&mut self, key: Key, turn: String) {
        if self.settled.len() == SETTLED_KEPT {
            self.settled.pop_front();
        }
        self.settled.push_back((key, turn));
    }

    fn settle(&mut self, key: Key, turn: String, outcome: Value) -> Option<TurnEvent> {
        let mut payload = payload(&key, &turn);
        self.remember(key, turn);
        if !self.wants.contains("turn.settled") {
            return None;
        }
        payload["outcome"] = outcome;
        Some(TurnEvent { event: "turn.settled", payload })
    }

    /// The product's record of a turn of the package's space that settled, with its outcome:
    /// the turn is told settled now, unless it was already.
    pub(crate) fn settled(&mut self, instance: &str, session: &str, turn: &str, outcome: Value) -> Vec<TurnEvent> {
        let key = (instance.to_string(), session.to_string());
        if self.was_settled(&key, turn) {
            return Vec::new();
        }
        if self.running.get(&key).map(String::as_str) == Some(turn) {
            self.running.remove(&key);
        }
        self.settle(key, turn.to_string(), outcome).into_iter().collect()
    }

    /// A new status value: the events it makes, settles first.
    pub(crate) fn observe(&mut self, value: &Value) -> Vec<TurnEvent> {
        let mut now = running(value);
        // A value computed before a turn's record came still shows it running.
        now.retain(|key, turn| !self.was_settled(key, turn));
        let mut events = Vec::new();
        let gone: Vec<(Key, String)> =
            self.running.iter().filter(|(key, turn)| now.get(*key) != Some(*turn)).map(|(k, t)| (k.clone(), t.clone())).collect();
        for (key, turn) in gone {
            events.extend(self.settle(key, turn, Value::Null));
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

    #[test]
    fn a_record_settles_a_turn_with_its_outcome_once() {
        let mut turns = Turns::new(["turn.started".to_string(), "turn.settled".to_string()]);
        let outcome = json!({"stop_reason": "end_turn", "usage": {"input_tokens": 3}, "api_calls": 1, "tool_calls": 0});
        assert_eq!(names(&turns.observe(&status(&[("main", "s1", Some("t1"))]))), ["turn.started s1 t1"]);
        // The record comes before the status says the turn went.
        let events = turns.settled("main", "s1", "t1", outcome.clone());
        assert_eq!(names(&events), ["turn.settled s1 t1"]);
        assert_eq!(events[0].payload["outcome"], outcome);
        // A value computed before the record came still shows it: not started again, not settled again.
        assert!(turns.observe(&status(&[("main", "s1", Some("t1"))])).is_empty());
        assert!(turns.observe(&status(&[])).is_empty());
        assert!(turns.settled("main", "s1", "t1", outcome.clone()).is_empty(), "told once");

        // A turn too short to be seen starting is still told settled.
        assert_eq!(names(&turns.settled("main", "s2", "t2", outcome.clone())), ["turn.settled s2 t2"]);

        // The status said it went first: settled then, with no outcome, and the late record is let go.
        turns.observe(&status(&[("main", "s3", Some("t3"))]));
        let events = turns.observe(&status(&[]));
        assert_eq!(names(&events), ["turn.settled s3 t3"]);
        assert_eq!(events[0].payload["outcome"], Value::Null);
        assert!(turns.settled("main", "s3", "t3", outcome).is_empty());
    }

    #[test]
    fn a_record_ends_a_turn_for_a_package_that_asked_only_for_starts() {
        let mut turns = Turns::new(["turn.started".to_string()]);
        assert_eq!(names(&turns.observe(&status(&[("main", "s1", Some("t1"))]))), ["turn.started s1 t1"]);
        assert!(turns.settled("main", "s1", "t1", json!({})).is_empty());
        assert!(turns.observe(&status(&[("main", "s1", Some("t1"))])).is_empty(), "not started again");
        assert_eq!(names(&turns.observe(&status(&[("main", "s1", Some("t2"))]))), ["turn.started s1 t2"]);
    }
}
