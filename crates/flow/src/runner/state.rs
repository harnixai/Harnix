//! What the runner's tasks share: which session serves which task, which claims are in hand,
//! the locks tasks sharing a session take turns on, the main sessions watched, what was sent to a
//! main session and not seen start yet, the sub-agents a run's main session started, and the
//! sub-agents the runner started that its tasks wait for.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::host::{AgentTask, SessionId};
use super::lock;
use crate::kernel::parts::Granted;
use crate::kernel::run::{RunRecord, StationStatus, TaskStatus};

/// The task a session is working on right now, and under which claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub run: String,
    pub station: String,
    pub round: u32,
    pub task: String,
    pub token: String,
    /// What the task works under, references resolved.
    pub permissions: Vec<Granted>,
    /// The task's write allow-list, resolved.
    pub writes: Option<crate::kernel::parts::WriteScope>,
}

/// One task in one round: what is dispatched at most once at a time.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TaskKey {
    pub run: String,
    pub station: String,
    pub round: u32,
    pub task: String,
}

/// What the watch of a sub-agent's parent session tells the task waiting for it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum AgentNews {
    /// What became of a sub-agent under the task's tag.
    Task(Box<AgentTask>),
    /// The parent's frames were dropped somewhere: what became of it is to be asked of the host.
    Lagged,
}

/// A sub-agent the runner started (or is about to), and the task waiting for it.
struct AgentWait {
    parent: SessionId,
    binding: Binding,
    /// The host's task and the sub-agent's own session, once known.
    task: Option<String>,
    agent: Option<SessionId>,
    tx: tokio::sync::mpsc::UnboundedSender<AgentNews>,
}

/// How many runs' sub-agents are remembered.
pub const AGENTS_KEPT: usize = 256;

#[derive(Default)]
pub(crate) struct State {
    /// Session → the task it serves.
    bindings: Mutex<HashMap<SessionId, Binding>>,
    /// Task → the token of the claim being carried out.
    active: Mutex<HashMap<TaskKey, String>>,
    /// One lock per session key: tasks sharing a session take turns.
    session_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Main sessions being watched: session → run.
    watched: Mutex<HashMap<SessionId, String>>,
    /// Watched sessions with a turn begun and not yet counted.
    turning: Mutex<HashSet<SessionId>>,
    /// What the dispatcher sent a main session for a task and has not seen start yet: session →
    /// (the message's text, the task's binding). The turn that begins with that text is the
    /// task's; every other turn of the session is a person's.
    sent: Mutex<HashMap<SessionId, Vec<(String, Binding)>>>,
    /// The sub-agents each run's main session started, as its watch saw them: run →
    /// sub-agents, oldest first. Not kept over a restart.
    agents: Mutex<HashMap<String, (u64, Vec<Value>)>>,
    agents_seq: std::sync::atomic::AtomicU64,
    /// The sub-agents the runner's tasks wait for: tag → the wait.
    agent_waits: Mutex<HashMap<String, AgentWait>>,
    /// How many sub-agents each run may have the runner start at once: run → its slots.
    agent_slots: Mutex<HashMap<String, Arc<tokio::sync::Semaphore>>>,
}

impl State {
    pub fn binding(&self, id: &str) -> Option<Binding> {
        lock(&self.bindings).get(id).cloned()
    }

    pub fn bind(&self, id: &str, b: Binding) {
        lock(&self.bindings).insert(id.to_string(), b);
    }

    /// Forget a session's binding, if it is still this claim's.
    pub fn unbind(&self, id: &str, token: &str) {
        let mut g = lock(&self.bindings);
        if g.get(id).is_some_and(|b| b.token == token) {
            g.remove(id);
        }
    }

    pub fn unbind_session(&self, id: &str) {
        lock(&self.bindings).remove(id);
    }

    /// Drop the bindings of `run` that `keep` says are over.
    pub fn prune_bindings(&self, run: &str, keep: impl Fn(&Binding) -> bool) {
        lock(&self.bindings).retain(|_, b| b.run != run || keep(b));
    }

    /// Take a task for this claim. `false`: it is already being carried out under it.
    pub fn begin(&self, key: &TaskKey, token: &str) -> bool {
        let mut g = lock(&self.active);
        if g.get(key).is_some_and(|t| t == token) {
            return false;
        }
        g.insert(key.clone(), token.to_string());
        true
    }

    pub fn end(&self, key: &TaskKey, token: &str) {
        let mut g = lock(&self.active);
        if g.get(key).is_some_and(|t| t == token) {
            g.remove(key);
        }
    }

    pub fn session_lock(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.session_locks).entry(key.to_string()).or_default().clone()
    }

    /// Give back a session lock; the last one out removes it, so the table holds only the
    /// sessions some task is using or waiting for.
    pub fn release_lock(&self, key: &str, held: Arc<tokio::sync::Mutex<()>>) {
        let mut g = lock(&self.session_locks);
        drop(held);
        if g.get(key).is_some_and(|l| Arc::strong_count(l) == 1) {
            g.remove(key);
        }
    }

    #[cfg(test)]
    pub fn session_locks(&self) -> usize {
        lock(&self.session_locks).len()
    }

    /// Start watching a main session. `false`: it is watched already.
    pub fn watch(&self, id: &str, run: &str) -> bool {
        let mut g = lock(&self.watched);
        if g.contains_key(id) {
            return false;
        }
        g.insert(id.to_string(), run.to_string());
        true
    }

    pub fn unwatch(&self, id: &str) {
        lock(&self.watched).remove(id);
        lock(&self.turning).remove(id);
    }

    /// A watched session's turn began (`true`), or ended and was counted.
    pub fn turning(&self, id: &str, on: bool) {
        let mut g = lock(&self.turning);
        if on {
            g.insert(id.to_string());
        } else {
            g.remove(id);
        }
    }

    /// A watched session has a turn that is not counted yet.
    pub fn is_turning(&self, id: &str) -> bool {
        lock(&self.turning).contains(id)
    }

    /// The run whose main session is being watched, when it is.
    pub fn watched_run(&self, id: &str) -> Option<String> {
        lock(&self.watched).get(id).cloned()
    }

    /// Note a message sent to a main session for the task `b` (before it is sent).
    pub fn note_sent(&self, id: &str, text: &str, b: Binding) {
        lock(&self.sent).entry(id.to_string()).or_default().push((text.to_string(), b));
    }

    /// The task a turn that began with `text` was started for, taken off the list; `None`: a
    /// person's turn.
    pub fn take_sent(&self, id: &str, text: &str) -> Option<Binding> {
        let mut g = lock(&self.sent);
        let list = g.get_mut(id)?;
        let i = list.iter().position(|(t, _)| t == text)?;
        let (_, b) = list.remove(i);
        if list.is_empty() {
            g.remove(id);
        }
        Some(b)
    }

    /// Note a sub-agent of `run`'s main session, or what more is known of it (by `agent`): the
    /// fields of `seen` go over the ones noted.
    pub fn note_agent(&self, run: &str, seen: Value) {
        let Some(id) = seen.get("agent").and_then(Value::as_str).map(String::from) else {
            return;
        };
        let seq = self.agents_seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut g = lock(&self.agents);
        // The runs whose sub-agents were noted longest ago go first, past AGENTS_KEPT.
        if !g.contains_key(run) && g.len() >= AGENTS_KEPT {
            if let Some(oldest) = g.iter().min_by_key(|(_, (s, _))| *s).map(|(k, _)| k.clone()) {
                g.remove(&oldest);
            }
        }
        let (at, list) = g.entry(run.to_string()).or_insert((seq, vec![]));
        *at = seq;
        match list.iter_mut().find(|a| a.get("agent").and_then(Value::as_str) == Some(id.as_str())) {
            Some(a) => {
                if let (Some(a), Some(n)) = (a.as_object_mut(), seen.as_object()) {
                    for (k, v) in n {
                        if !v.is_null() {
                            a.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
            None => list.push(seen),
        }
    }

    /// The sub-agents noted for `run`.
    pub fn agents(&self, run: &str) -> Vec<Value> {
        lock(&self.agents).get(run).map(|(_, l)| l.clone()).unwrap_or_default()
    }

    /// Wait for the sub-agent tagged `tag` under `parent`, for the task `b` (before it is
    /// started, so nothing it reports is missed): what its parent's watch hears of it comes here.
    pub fn wait_agent(&self, tag: &str, parent: &str, b: Binding) -> tokio::sync::mpsc::UnboundedReceiver<AgentNews> {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let w = AgentWait { parent: parent.to_string(), binding: b, task: None, agent: None, tx };
        lock(&self.agent_waits).insert(tag.to_string(), w);
        rx
    }

    /// The sub-agent waited for under `tag` is the host's `task`, in its own session `agent`.
    pub fn agent_started(&self, tag: &str, task: &str, agent: &str) {
        if let Some(w) = lock(&self.agent_waits).get_mut(tag) {
            w.task = Some(task.to_string());
            w.agent = Some(agent.to_string());
        }
    }

    pub fn end_agent_wait(&self, tag: &str) {
        lock(&self.agent_waits).remove(tag);
    }

    /// Hand what became of a sub-agent under `parent` to the task waiting for it — found by its
    /// tag, else by its task — learning its task and session on the way. The tag and the task's
    /// binding; `None` when no task waits for it (one the main Agent started, one of a task over).
    pub fn agent_news(&self, parent: &str, t: &AgentTask) -> Option<(String, Binding)> {
        let mut g = lock(&self.agent_waits);
        let tag = match t.tag.as_ref().filter(|tag| g.get(*tag).is_some_and(|w| w.parent == parent)) {
            Some(tag) => tag.clone(),
            None => g.iter().find(|(_, w)| w.parent == parent && w.task.as_deref() == Some(t.task.as_str()))?.0.clone(),
        };
        let w = g.get_mut(&tag)?;
        w.task = Some(t.task.clone());
        if let Some(a) = &t.agent {
            w.agent = Some(a.clone());
        }
        let _ = w.tx.send(AgentNews::Task(Box::new(t.clone())));
        Some((tag, w.binding.clone()))
    }

    /// The task a sub-agent under `parent` works for, by the host's task or else the sub-agent's
    /// own session: its tag and binding.
    pub fn agent_binding(&self, parent: &str, task: Option<&str>, agent: Option<&str>) -> Option<(String, Binding)> {
        let g = lock(&self.agent_waits);
        let mine = |w: &AgentWait| match (task, agent) {
            (Some(t), _) => w.task.as_deref() == Some(t),
            (None, Some(a)) => w.agent.as_deref() == Some(a),
            (None, None) => false,
        };
        g.iter().find(|(_, w)| w.parent == parent && mine(w)).map(|(tag, w)| (tag.clone(), w.binding.clone()))
    }

    /// The sub-agent's own session of the wait under `tag`, once known.
    pub fn agent_of(&self, tag: &str) -> Option<SessionId> {
        lock(&self.agent_waits).get(tag).and_then(|w| w.agent.clone())
    }

    /// `parent`'s frames were dropped: every task waiting for a sub-agent under it asks the host.
    pub fn agents_lagged(&self, parent: &str) {
        for w in lock(&self.agent_waits).values().filter(|w| w.parent == parent) {
            let _ = w.tx.send(AgentNews::Lagged);
        }
    }

    /// The slots of `run`'s sub-agents: `n` of them, made on first use.
    pub fn agent_slots(&self, run: &str, n: usize) -> Arc<tokio::sync::Semaphore> {
        lock(&self.agent_slots).entry(run.to_string()).or_insert_with(|| Arc::new(tokio::sync::Semaphore::new(n.max(1)))).clone()
    }

    /// The run is over: its slots go (a task still holding one keeps it until it ends).
    pub fn drop_agent_slots(&self, run: &str) {
        lock(&self.agent_slots).remove(run);
    }

    /// Forget everything held for `run`, a run being deleted: its sessions' bindings, the claims
    /// in hand, its main session's watch and what was sent to it, its sub-agents and the waits for
    /// those the runner started, and the locks of its sessions nobody holds.
    pub fn forget_run(&self, run: &str) {
        // A task waiting for a sub-agent of the run hears no more of it, and stops waiting.
        lock(&self.agent_waits).retain(|_, w| w.binding.run != run);
        lock(&self.agent_slots).remove(run);
        lock(&self.bindings).retain(|_, b| b.run != run);
        lock(&self.active).retain(|k, _| k.run != run);
        let watched: Vec<SessionId> = {
            let mut g = lock(&self.watched);
            let ids = g.iter().filter(|(_, r)| r.as_str() == run).map(|(s, _)| s.clone()).collect();
            g.retain(|_, r| r != run);
            ids
        };
        {
            let mut turning = lock(&self.turning);
            for id in &watched {
                turning.remove(id);
            }
        }
        let mut sent = lock(&self.sent);
        for id in &watched {
            sent.remove(id);
        }
        sent.retain(|_, list| {
            list.retain(|(_, b)| b.run != run);
            !list.is_empty()
        });
        drop(sent);
        lock(&self.agents).remove(run);
        // A session's lock is named `flow:<run>` and then `#`, `/` or `@` (`session_key_of`).
        let ours = |key: &str| {
            key.strip_prefix("flow:")
                .and_then(|k| k.strip_prefix(run))
                .is_some_and(|rest| rest.starts_with(['#', '/', '@']))
        };
        lock(&self.session_locks).retain(|k, l| !(ours(k) && Arc::strong_count(l) == 1));
    }
}

/// Whether a binding's claim still counts: its station open, its task claimed or handed in under
/// the binding's token. A task handed in keeps its session bound so it can hand in again until
/// the station passes.
pub(crate) fn binding_current(rec: &RunRecord, b: &Binding) -> bool {
    rec.is_active()
        && rec.stations.get(&b.station).is_some_and(|st| {
            matches!(st.status, StationStatus::Working | StationStatus::Unmet)
                && st.task(&b.task).is_some_and(|t| {
                    matches!(t.status, TaskStatus::Claimed | TaskStatus::Submitted)
                        && t.lease.as_ref().is_some_and(|l| l.token == b.token)
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn key(round: u32) -> TaskKey {
        TaskKey { run: "r-1".into(), station: "analyze".into(), round, task: "core".into() }
    }

    fn binding(token: &str) -> Binding {
        Binding { run: "r-1".into(), station: "a".into(), round: 1, task: "a".into(), token: token.into(), permissions: vec![], writes: None }
    }

    #[test]
    fn a_claim_is_carried_out_once_and_a_new_one_replaces_it() {
        let st = State::default();
        assert!(st.begin(&key(1), "t1"));
        assert!(!st.begin(&key(1), "t1"), "the same claim twice: once");
        assert!(st.begin(&key(2), "t1"), "another round is another task");
        assert!(st.begin(&key(1), "t2"), "a new claim (retry, expiry) goes ahead");
        st.end(&key(1), "t1");
        assert!(!st.begin(&key(1), "t2"), "ending the old claim leaves the new one");
        st.end(&key(1), "t2");
        assert!(st.begin(&key(1), "t2"));
    }

    #[test]
    fn a_binding_is_dropped_only_by_its_own_claim() {
        let st = State::default();
        st.bind("s", binding("old"));
        st.bind("s", binding("new"));
        st.unbind("s", "old");
        assert_eq!(st.binding("s").map(|b| b.token), Some("new".into()));
        st.unbind("s", "new");
        assert!(st.binding("s").is_none());
    }

    #[tokio::test]
    async fn a_session_lock_is_removed_when_nobody_uses_it() {
        let st = State::default();
        let first = st.session_lock("r#run");
        let second = st.session_lock("r#run");
        let held = first.clone().lock_owned().await;
        st.release_lock("r#run", first);
        assert_eq!(st.session_locks(), 1, "another task still waits on it");
        drop(held);
        st.release_lock("r#run", second);
        assert_eq!(st.session_locks(), 0);
    }

    #[test]
    fn a_sub_agent_is_noted_once_and_what_is_learnt_later_goes_over_it() {
        let st = State::default();
        st.note_agent("r", json!({"agent": "s/a1", "call": "c1", "status": null}));
        st.note_agent("r", json!({"agent": "s/a1", "status": "done"}));
        st.note_agent("r", json!({"nothing": true}));
        let agents = st.agents("r");
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0], json!({"agent": "s/a1", "call": "c1", "status": "done"}));
        assert!(st.agents("other").is_empty());
    }

    #[test]
    fn forgetting_a_run_leaves_every_other_runs_state() {
        let st = State::default();
        let of = |run: &str| Binding { run: run.into(), ..binding("t") };
        st.bind("s1", of("r-1"));
        st.bind("s2", of("r-10"));
        st.begin(&key(1), "t");
        st.watch("main-1", "r-1");
        st.watch("main-10", "r-10");
        st.turning("main-1", true);
        st.note_sent("main-1", "go", of("r-1"));
        st.note_sent("main-10", "go", of("r-10"));
        st.note_agent("r-1", json!({"agent": "a"}));
        let mut waiting = st.wait_agent("flow:r-1/a/a@t", "main-1", of("r-1"));
        let _other = st.wait_agent("flow:r-10/a/a@t", "main-10", of("r-10"));
        st.agent_slots("r-1", 2);
        let held = st.session_lock("flow:r-1#run");
        drop(st.session_lock("flow:r-1/a/a@t"));
        drop(st.session_lock("flow:r-10#run"));
        st.forget_run("r-1");
        assert!(st.binding("s1").is_none() && st.binding("s2").is_some());
        assert!(st.begin(&key(1), "t"), "the claim in hand is forgotten");
        assert!(st.watched_run("main-1").is_none() && st.watched_run("main-10").is_some());
        assert!(!st.is_turning("main-1"));
        assert!(st.take_sent("main-1", "go").is_none() && st.take_sent("main-10", "go").is_some());
        assert!(st.agents("r-1").is_empty());
        assert!(matches!(waiting.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)), "the wait is over");
        let mut tagged = AgentTask::new("x", super::super::host::AgentStatus::Running);
        tagged.tag = Some("flow:r-10/a/a@t".into());
        assert!(st.agent_news("main-10", &tagged).is_some(), "the other run's wait stays");
        assert!(lock(&st.agent_slots).get("r-1").is_none());
        assert_eq!(st.session_locks(), 2, "a lock still held, and the other run's, stay");
        drop(held);
    }

    #[test]
    fn a_sub_agents_news_goes_to_the_task_waiting_by_its_tag_then_by_its_task() {
        use super::super::host::AgentStatus;
        let st = State::default();
        let mut rx = st.wait_agent("flow:r/a/x@t", "main", binding("t"));
        let mut t = AgentTask::new("task1", AgentStatus::Running);
        t.tag = Some("flow:r/a/x@t".into());
        t.agent = Some("side1".into());
        assert_eq!(st.agent_news("other", &t), None, "another parent's sub-agent");
        let (tag, b) = st.agent_news("main", &t).unwrap();
        assert_eq!((tag.as_str(), b.token.as_str()), ("flow:r/a/x@t", "t"));
        assert_eq!(rx.try_recv().unwrap(), AgentNews::Task(Box::new(t.clone())));
        // Learnt from the frame: a question by its session or its task is the task's.
        assert!(st.agent_binding("main", None, Some("side1")).is_some());
        assert!(st.agent_binding("main", Some("task1"), None).is_some());
        assert!(st.agent_binding("main", Some("task2"), None).is_none());
        assert!(st.agent_binding("main", None, None).is_none(), "a question that names nothing is a person's");
        // A frame without its tag is known by its task.
        let untagged = AgentTask::new("task1", AgentStatus::Done);
        assert!(st.agent_news("main", &untagged).is_some());
        st.agents_lagged("main");
        assert_eq!(rx.try_recv().unwrap(), AgentNews::Task(Box::new(untagged)));
        assert_eq!(rx.try_recv().unwrap(), AgentNews::Lagged);
        st.end_agent_wait("flow:r/a/x@t");
        assert_eq!(st.agent_news("main", &t), None);
    }

    #[test]
    fn a_binding_counts_until_its_station_passes_or_its_claim_is_superseded() {
        let mut rec: RunRecord = serde_json::from_value(json!({
            "id": "r", "flow": "f", "def_digest": "d", "subject": "s", "status": "active",
            "rev": 1, "created_at": 0, "created_by": {"kind": "x", "id": "y"},
            "def": {"name": "f", "stations": [{"id": "a", "exit": [{"kind": "confirm"}]}]},
            "stations": {"a": {"status": "working", "round": 1, "tasks": [
                {"id": "t", "status": "submitted", "attempt": 1,
                 "lease": {"by": {"kind": "flow", "id": "dispatch"}, "token": "tok", "until": 9}}
            ]}}
        }))
        .unwrap();
        let b = Binding { run: "r".into(), station: "a".into(), round: 1, task: "t".into(), token: "tok".into(), permissions: vec![], writes: None };
        assert!(binding_current(&rec, &b), "handed in, station open: it may hand in again");
        let other = Binding { token: "old".into(), ..b.clone() };
        assert!(!binding_current(&rec, &other));
        rec.stations.get_mut("a").unwrap().status = StationStatus::Passed;
        assert!(!binding_current(&rec, &b));
    }
}
