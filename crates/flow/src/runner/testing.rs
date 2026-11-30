//! A host played from a script: [`ScriptedHost`].
//!
//! Each session a run opens is a script of turns, one taken for each message sent to it; the
//! frames of a turn — its start, what it asks, how it ends — go to whoever watches. With it a
//! [`Runner`](super::Runner) over a `MemStore` drives a whole flow pack from start to finish with
//! no model, no Harnix and no network (`tests/runner.rs`, `examples/flowctl.rs`); the
//! conformance suite (`crate::conformance`) runs against it too, to keep the suite itself honest.
//!
//! Which script a session plays is read off its key: a task's own session plays its station's
//! ([`ScriptedHost::station`]), the main session [`ScriptedHost::main`]'s, a shared session its
//! key's ([`ScriptedHost::shared`]); a session with no script runs each turn until it is
//! interrupted. A sub-agent the runner starts plays its station's [`AgentScript`]s
//! ([`ScriptedHost::agent`]), one for each start, and reports on its parent session's frames.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use futures::channel::mpsc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::host::{
    AgentError, AgentSpec, AgentStarted, AgentStatus, AgentTask, Decision, Frame, HostError, Note, OpenSpec, Opened,
    SessionHost, SessionId, SessionInfo, TurnEnd, Watch,
};
use crate::kernel::run::Usage;

/// What one message makes a scripted session do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Turn {
    /// The turn ends, with this structured output or none.
    Ends {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<Value>,
    },
    /// The turn runs until it is interrupted.
    Runs,
    /// The turn calls `tool` on `paths` and asks; allowed, it goes on as `then` says; refused,
    /// it ends with nothing.
    Asks {
        tool: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        paths: Vec<String>,
        #[serde(default, skip_serializing_if = "Value::is_null")]
        input: Value,
        then: Box<Turn>,
    },
    /// The turn fails.
    Errors {
        retryable: bool,
        #[serde(default)]
        message: String,
    },
    /// The engine stops the turn at the session's token budget, having called no model.
    Spent {
        #[serde(default)]
        message: String,
    },
    /// The main Agent hands work to a sub-agent through its `Agent` tool, under `description`; the
    /// sub-agent answers `output` and the turn goes on as `then` says. The host tells it apart
    /// from then on ([`SessionHost::agent_tasks`] under the description).
    Delegates {
        description: String,
        output: Value,
        then: Box<Turn>,
    },
}

/// What one start of a sub-agent makes it do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentScript {
    /// It hands this output in and is done.
    Hands {
        output: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<Usage>,
    },
    /// It is done without handing anything in.
    Ends,
    /// It fails with this error.
    Fails { error: String },
    /// It runs until it is stopped (or [`ScriptedHost::finish_agent`]).
    Runs,
    /// It calls `tool` on `paths` and asks its parent session (naming itself only by its own
    /// session, as the engine does now); allowed, it goes on as `then` says; refused, it ends with
    /// nothing.
    Asks {
        tool: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        paths: Vec<String>,
        #[serde(default, skip_serializing_if = "Value::is_null")]
        input: Value,
        then: Box<AgentScript>,
    },
    /// The start is refused: too many sub-agents run now.
    Busy,
}

/// A sub-agent started, as the scripted host keeps it.
struct Agent {
    parent: SessionId,
    spec: AgentSpec,
    task: AgentTask,
    /// A question waiting for its answer, and what follows when allowed.
    asked: Option<(String, AgentScript)>,
}

type OnSend = Box<dyn FnMut(&SessionId, &str) + Send>;

struct Session {
    spec: OpenSpec,
    /// The script it plays (`ScriptedHost::script_of`).
    script: String,
    watchers: Vec<mpsc::UnboundedSender<Frame>>,
    /// The turn running, when one is.
    running: Option<String>,
    /// A question waiting for its answer: the ask's id, the turn, the call it is about, and what
    /// follows when allowed.
    asked: Option<(String, String, String, Turn)>,
    closed: bool,
}

#[derive(Default)]
struct State {
    scripts: HashMap<String, VecDeque<Turn>>,
    sessions: HashMap<SessionId, Session>,
    by_key: HashMap<String, SessionId>,
    opened: Vec<OpenSpec>,
    sent: Vec<(SessionId, String)>,
    answers: Vec<(SessionId, String, Decision)>,
    interrupts: Vec<SessionId>,
    notes: Vec<(SessionId, Note)>,
    over: Vec<String>,
    deleted: Vec<(String, Vec<SessionId>)>,
    trust: HashMap<PathBuf, bool>,
    seq: u64,
    on_send: Option<OnSend>,
    agent_scripts: HashMap<String, VecDeque<AgentScript>>,
    agents: Vec<Agent>,
    agents_started: Vec<AgentSpec>,
    agent_stops: Vec<(SessionId, String)>,
    starts_agents: bool,
    /// Every `open` is refused with this.
    refusing: Option<String>,
    unavailable: bool,
    /// An interrupted turn settles a moment later with this spent, as the engine's do — unless its
    /// session is closed first; `None`: it settles at once, spending nothing.
    interrupt_spends: Option<crate::Usage>,
    /// Tag → the sub-agent tasks seen under it; `None` until one is scripted: the host cannot tell.
    agent_tasks: Option<HashMap<String, Vec<AgentTask>>>,
}

/// A [`SessionHost`] that answers from scripts, and remembers everything asked of it.
#[derive(Default)]
pub struct ScriptedHost {
    state: Mutex<State>,
}

impl ScriptedHost {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The turns the sessions of `station` play, in order, one for each message.
    pub fn station(&self, station: &str, turns: Vec<Turn>) -> &Self {
        self.lock().scripts.insert(format!("station:{station}"), turns.into());
        self
    }

    /// The turns the run's main session plays.
    pub fn main(&self, turns: Vec<Turn>) -> &Self {
        self.lock().scripts.insert("main".into(), turns.into());
        self
    }

    /// The turns a shared session (`session: per_run`, or a named key) plays.
    pub fn shared(&self, key: &str, turns: Vec<Turn>) -> &Self {
        self.lock().scripts.insert(format!("key:{key}"), turns.into());
        self
    }

    /// What the sub-agents of `station`'s tasks do, in order, one for each start; a start with
    /// none left runs until it is stopped. The host starts sub-agents from now on.
    pub fn agent(&self, station: &str, starts: Vec<AgentScript>) -> &Self {
        let mut g = self.lock();
        g.agent_scripts.insert(station.to_string(), starts.into());
        g.starts_agents = true;
        self
    }

    /// Whether the host starts sub-agents ([`SessionHost::starts_agents`]); [`ScriptedHost::agent`]
    /// turns it on.
    pub fn starting_agents(&self, on: bool) -> &Self {
        self.lock().starts_agents = on;
        self
    }

    /// Every sub-agent started, in order.
    pub fn agents_started(&self) -> Vec<AgentSpec> {
        self.lock().agents_started.clone()
    }

    /// Every sub-agent it started, as it is now, oldest first.
    pub fn agents_now(&self) -> Vec<AgentTask> {
        self.lock().agents.iter().map(|a| a.task.clone()).collect()
    }

    /// How many sub-agents run (or wait for an answer) now.
    pub fn agents_running(&self) -> usize {
        self.lock().agents.iter().filter(|a| !a.task.status.is_over()).count()
    }

    /// Every stop asked for: the parent and the task.
    pub fn agent_stops(&self) -> Vec<(SessionId, String)> {
        self.lock().agent_stops.clone()
    }

    /// A sub-agent that runs is over: done with `output` (or none), its frame sent.
    pub fn finish_agent(&self, task: &str, output: Option<Value>) {
        let mut g = self.lock();
        g.settle_agent(task, AgentStatus::Done, output, None);
    }

    /// A sub-agent that runs has spent `usage` so far, as the engine says after each of its model
    /// calls: its task's usage, its frame sent.
    pub fn spend_agent(&self, task: &str, usage: Usage) {
        let mut g = self.lock();
        if let Some(i) = g.agents.iter().position(|a| a.task.task == task && !a.task.status.is_over()) {
            g.agents[i].task.usage = Some(usage);
            g.agent_frame(i);
        }
    }

    /// The host forgets sub-agent `task`, as an engine that restarted does: it is not found again.
    pub fn forget_agent(&self, task: &str) {
        self.lock().agents.retain(|a| a.task.task != task);
    }

    /// Called with each message sent, before its turn: what the session does about it besides.
    pub fn on_send(&self, f: impl FnMut(&SessionId, &str) + Send + 'static) -> &Self {
        self.lock().on_send = Some(Box::new(f));
        self
    }

    /// Whether `root` is trusted (nothing is until told).
    pub fn trust(&self, root: &Path, trusted: bool) -> &Self {
        self.lock().trust.insert(root.to_path_buf(), trusted);
        self
    }

    /// Interrupted turns settle late, with `u` spent ([`State::interrupt_spends`]).
    pub fn interrupted_turns_spend(&self, u: crate::Usage) -> &Self {
        self.lock().interrupt_spends = Some(u);
        self
    }

    /// Refuse every `open` from now on with `why` (`None` opens again).
    pub fn refuse(&self, why: Option<&str>) -> &Self {
        self.lock().refusing = why.map(String::from);
        self
    }

    /// Answer every call `Unavailable` from now on.
    pub fn unavailable(&self, on: bool) -> &Self {
        self.lock().unavailable = on;
        self
    }

    /// A sub-agent the main Agent started, seen under `tag` (from then on the host tells, for
    /// every tag).
    pub fn agent_task(&self, tag: &str, task: AgentTask) -> &Self {
        self.lock().agent_tasks.get_or_insert_with(HashMap::new).entry(tag.to_string()).or_default().push(task);
        self
    }

    /// Tell sub-agent tasks apart, none seen yet.
    pub fn tells_agent_tasks(&self) -> &Self {
        self.lock().agent_tasks.get_or_insert_with(HashMap::new);
        self
    }

    /// Every spec opened, in order (an `open` that found its key already counts).
    pub fn opened(&self) -> Vec<OpenSpec> {
        self.lock().opened.clone()
    }

    /// Every message sent, in order.
    pub fn sent(&self) -> Vec<(SessionId, String)> {
        self.lock().sent.clone()
    }

    /// The messages sent to one session.
    pub fn sent_to(&self, id: &str) -> Vec<String> {
        self.lock().sent.iter().filter(|(s, _)| s == id).map(|(_, t)| t.clone()).collect()
    }

    pub fn answers(&self) -> Vec<(SessionId, String, Decision)> {
        self.lock().answers.clone()
    }

    pub fn interrupts(&self) -> Vec<SessionId> {
        self.lock().interrupts.clone()
    }

    pub fn notes(&self) -> Vec<(SessionId, Note)> {
        self.lock().notes.clone()
    }

    /// The runs told over, in order.
    pub fn over(&self) -> Vec<String> {
        self.lock().over.clone()
    }

    /// The runs told deleted, in order, each with the sessions it named.
    pub fn deleted(&self) -> Vec<(String, Vec<SessionId>)> {
        self.lock().deleted.clone()
    }

    /// The session a key is open as.
    pub fn session_of(&self, key: &str) -> Option<SessionId> {
        self.lock().by_key.get(key).cloned()
    }

    /// Whether a turn is running in `id`.
    pub fn running(&self, id: &str) -> bool {
        self.lock().sessions.get(id).is_some_and(|s| s.running.is_some())
    }

    /// A frame from outside the script: a person's turn, one from before a restart.
    pub fn push(&self, id: &str, frame: Frame) {
        let mut g = self.lock();
        if let Some(s) = g.sessions.get_mut(id) {
            s.watchers.retain(|w| w.unbounded_send(frame.clone()).is_ok());
        }
    }

    /// The script a key's session plays: its station's, the main one's, or its shared key's.
    fn script_of(key: &str) -> String {
        let rest = key.strip_prefix("flow:").unwrap_or(key);
        if rest.ends_with("@main") {
            return "main".into();
        }
        if let Some((_, k)) = rest.split_once('#') {
            return format!("key:{k}");
        }
        match rest.split('/').nth(1) {
            Some(station) => format!("station:{station}"),
            None => "main".into(),
        }
    }
}

impl State {
    fn next(&mut self, what: &str) -> String {
        self.seq += 1;
        format!("{what}{}", self.seq)
    }

    fn emit(&mut self, id: &str, frame: Frame) {
        if let Some(s) = self.sessions.get_mut(id) {
            s.watchers.retain(|w| w.unbounded_send(frame.clone()).is_ok());
        }
    }

    /// Play `turn` in session `id`'s turn `t`.
    fn play(&mut self, id: &str, t: &str, turn: Turn) {
        match turn {
            Turn::Ends { output } => {
                if let Some(s) = self.sessions.get_mut(id) {
                    s.running = None;
                }
                self.emit(id, Frame::TurnSettled { turn: t.into(), end: TurnEnd::Done, output, usage: None });
            }
            Turn::Runs => {
                if let Some(s) = self.sessions.get_mut(id) {
                    s.running = Some(t.into());
                }
            }
            Turn::Asks { tool, paths, input, then } => {
                let call = self.next("call");
                let ask = self.next("ask");
                let input = if input.is_null() { json!({}) } else { input };
                self.emit(id, Frame::ToolCall { turn: t.into(), call: call.clone(), tool: tool.clone(), input, agent: None });
                self.emit(
                    id,
                    Frame::Asked { turn: t.into(), ask: ask.clone(), call: Some(call.clone()), tool, paths, agent: None },
                );
                if let Some(s) = self.sessions.get_mut(id) {
                    s.running = Some(t.into());
                    s.asked = Some((ask, t.into(), call, *then));
                }
            }
            Turn::Errors { retryable, message } => {
                if let Some(s) = self.sessions.get_mut(id) {
                    s.running = None;
                }
                let kind = if retryable { "rate_limited" } else { "no_credentials" };
                let end = TurnEnd::Error { retryable, kind: kind.into(), message };
                self.emit(id, Frame::TurnSettled { turn: t.into(), end, output: None, usage: None });
            }
            Turn::Spent { message } => {
                if let Some(s) = self.sessions.get_mut(id) {
                    s.running = None;
                }
                let end = TurnEnd::Error { retryable: false, kind: TurnEnd::BUDGET_EXCEEDED.into(), message };
                self.emit(id, Frame::TurnSettled { turn: t.into(), end, output: None, usage: Some(Usage::default()) });
            }
            Turn::Delegates { description, output, then } => {
                let call = self.next("call");
                let agent = self.next("side-");
                let input = json!({"description": description, "prompt": "as the script says"});
                self.emit(id, Frame::ToolCall { turn: t.into(), call: call.clone(), tool: "Agent".into(), input, agent: None });
                self.emit(id, Frame::AgentStarted { turn: t.into(), call: Some(call.clone()), agent: agent.clone(), agent_type: None });
                let mut task = AgentTask::new(self.next("task"), AgentStatus::Done);
                task.agent = Some(agent.clone());
                task.output = Some(output);
                self.agent_tasks.get_or_insert_with(HashMap::new).entry(description).or_default().push(task);
                self.emit(id, Frame::AgentEnded { turn: t.into(), agent, ok: true });
                self.emit(id, Frame::ToolResult { turn: t.into(), call, agent: None });
                self.play(id, t, *then);
            }
        }
    }

    fn agent_frame(&mut self, i: usize) {
        let (parent, task) = (self.agents[i].parent.clone(), self.agents[i].task.clone());
        self.emit(&parent, Frame::AgentTask(task));
    }

    /// Sub-agent `task` is over as `status` says.
    fn settle_agent(&mut self, task: &str, status: AgentStatus, output: Option<Value>, error: Option<String>) {
        let Some(i) = self.agents.iter().position(|a| a.task.task == task && !a.task.status.is_over()) else {
            return;
        };
        let a = &mut self.agents[i];
        a.task.status = status;
        a.task.output = output;
        a.task.error = error;
        a.asked = None;
        self.agent_frame(i);
    }

    /// Play `script` in the sub-agent at `i`.
    fn play_agent(&mut self, i: usize, script: AgentScript) {
        let task = self.agents[i].task.task.clone();
        match script {
            AgentScript::Hands { output, usage } => {
                self.agents[i].task.usage = usage;
                self.settle_agent(&task, AgentStatus::Done, Some(output), None);
            }
            AgentScript::Ends | AgentScript::Busy => self.settle_agent(&task, AgentStatus::Done, None, None),
            AgentScript::Fails { error } => self.settle_agent(&task, AgentStatus::Failed, None, Some(error)),
            AgentScript::Runs => {}
            AgentScript::Asks { tool, paths, input, then } => {
                let call = self.next("call");
                let ask = self.next("ask");
                let input = if input.is_null() { json!({}) } else { input };
                let (parent, agent) = (self.agents[i].parent.clone(), self.agents[i].task.agent.clone());
                self.emit(&parent, Frame::ToolCall { turn: task.clone(), call, tool: tool.clone(), input, agent: agent.clone() });
                self.agents[i].task.status = AgentStatus::Waiting;
                self.agents[i].asked = Some((ask.clone(), *then));
                self.agent_frame(i);
                self.emit(&parent, Frame::AgentAsked { task: None, agent, ask, call: None, tool, paths });
            }
        }
    }

    fn live(&self, id: &str) -> Result<&Session, HostError> {
        if self.unavailable {
            return Err(HostError::Unavailable("the scripted host is away".into()));
        }
        match self.sessions.get(id) {
            Some(s) if !s.closed => Ok(s),
            _ => Err(HostError::Gone(id.to_string())),
        }
    }
}

#[async_trait::async_trait]
impl SessionHost for ScriptedHost {
    async fn open(&self, spec: OpenSpec) -> Result<Opened, HostError> {
        let mut g = self.lock();
        if g.unavailable {
            return Err(HostError::Unavailable("the scripted host is away".into()));
        }
        if let Some(why) = &g.refusing {
            return Err(HostError::Refused(why.clone()));
        }
        g.opened.push(spec.clone());
        if let Some(id) = g.by_key.get(&spec.key).cloned() {
            let had = &g.sessions[&id];
            if had.closed {
                // A closed session's key opens a new one.
            } else if had.spec != spec {
                return Err(HostError::Refused(format!("key {} is open with another spec", spec.key)));
            } else {
                return Ok(Opened { id, existed: true });
            }
        }
        let id = g.next("s");
        let script = Self::script_of(&spec.key);
        g.by_key.insert(spec.key.clone(), id.clone());
        g.sessions.insert(
            id.clone(),
            Session { spec, script, watchers: vec![], running: None, asked: None, closed: false },
        );
        Ok(Opened { id, existed: false })
    }

    async fn lookup(&self, id: &SessionId) -> Result<Option<SessionInfo>, HostError> {
        let g = self.lock();
        if g.unavailable {
            return Err(HostError::Unavailable("the scripted host is away".into()));
        }
        Ok(g.sessions.get(id).filter(|s| !s.closed).map(|s| SessionInfo {
            project_root: s.spec.project_root.clone(),
            turn_running: s.running.is_some(),
        }))
    }

    async fn watch(&self, id: &SessionId) -> Result<Watch, HostError> {
        let mut g = self.lock();
        let info = {
            let s = g.live(id)?;
            SessionInfo { project_root: s.spec.project_root.clone(), turn_running: s.running.is_some() }
        };
        let (tx, rx) = mpsc::unbounded();
        if let Some(s) = g.sessions.get_mut(id) {
            s.watchers.push(tx);
        }
        Ok(Watch { frames: Box::pin(rx), info })
    }

    async fn send(&self, id: &SessionId, text: &str) -> Result<(), HostError> {
        let mut g = self.lock();
        g.live(id)?;
        g.sent.push((id.clone(), text.to_string()));
        if let Some(f) = g.on_send.as_mut() {
            f(id, text);
        }
        let turn = g.next("t");
        g.emit(id, Frame::TurnStarted { turn: turn.clone(), text: text.to_string() });
        let script = g.sessions[id].script.clone();
        let next = g.scripts.get_mut(&script).and_then(|s| s.pop_front()).unwrap_or(Turn::Runs);
        g.play(id, &turn, next);
        Ok(())
    }

    async fn interrupt(&self, id: &SessionId) -> Result<(), HostError> {
        let mut g = self.lock();
        g.live(id)?;
        g.interrupts.push(id.clone());
        let running = g.sessions.get_mut(id).and_then(|s| {
            s.asked = None;
            s.running.take()
        });
        match (running, g.interrupt_spends.clone()) {
            (Some(t), Some(u)) => {
                // Late: what a watcher still has when it comes is what the session was not closed on.
                let watchers = g.sessions.get(id).map(|s| s.watchers.clone()).unwrap_or_default();
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    let frame = Frame::TurnSettled { turn: t, end: TurnEnd::Interrupted, output: None, usage: Some(u) };
                    for w in watchers.iter().filter(|w| !w.is_closed()) {
                        let _ = w.unbounded_send(frame.clone());
                    }
                });
            }
            (Some(t), None) => g.emit(id, Frame::TurnSettled { turn: t, end: TurnEnd::Interrupted, output: None, usage: None }),
            (None, _) => {}
        }
        Ok(())
    }

    async fn close(&self, id: &SessionId) -> Result<(), HostError> {
        let mut g = self.lock();
        g.live(id)?;
        if let Some(s) = g.sessions.get_mut(id) {
            s.closed = true;
            s.running = None;
            s.asked = None;
            // Closed under them: what was to come no longer does.
            for w in s.watchers.drain(..) {
                w.close_channel();
            }
        }
        Ok(())
    }

    async fn answer(&self, id: &SessionId, ask: &str, decision: Decision) -> Result<(), HostError> {
        let mut g = self.lock();
        g.live(id)?;
        g.answers.push((id.clone(), ask.to_string(), decision.clone()));
        let waiting = g.sessions.get_mut(id).and_then(|s| match &s.asked {
            Some((a, _, _, _)) if a == ask => s.asked.take(),
            _ => None,
        });
        let Some((_, turn, call, then)) = waiting else {
            // A sub-agent's question, asked on its parent session.
            let i = g.agents.iter().position(|a| a.parent == *id && a.asked.as_ref().is_some_and(|(k, _)| k == ask));
            if let Some(i) = i {
                let (_, then) = g.agents[i].asked.take().expect("found asking");
                g.agents[i].task.status = AgentStatus::Running;
                g.agent_frame(i);
                match decision {
                    Decision::Allow => g.play_agent(i, then),
                    Decision::Deny { .. } => g.play_agent(i, AgentScript::Ends),
                }
            }
            return Ok(());
        };
        g.emit(id, Frame::ToolResult { turn: turn.clone(), call, agent: None });
        match decision {
            Decision::Allow => g.play(id, &turn, then),
            Decision::Deny { .. } => g.play(id, &turn, Turn::Ends { output: None }),
        }
        Ok(())
    }

    async fn note(&self, id: &SessionId, note: Note) -> Result<(), HostError> {
        let mut g = self.lock();
        g.live(id)?;
        g.notes.push((id.clone(), note));
        Ok(())
    }

    /// The ones [`ScriptedHost::agent_task`] said were seen, then those it started; it tells once
    /// either is told or it starts sub-agents.
    async fn agent_tasks(&self, parent: &SessionId, tag: &str) -> Result<Option<Vec<AgentTask>>, HostError> {
        let g = self.lock();
        if g.unavailable {
            return Err(HostError::Unavailable("the scripted host is away".into()));
        }
        let started = g.agents.iter().filter(|a| a.parent == *parent && a.spec.tag == tag).map(|a| a.task.clone());
        let mut seen = match &g.agent_tasks {
            Some(m) => m.get(tag).cloned().unwrap_or_default(),
            None if g.starts_agents || !g.agents.is_empty() => vec![],
            None => return Ok(None),
        };
        seen.extend(started);
        Ok(Some(seen))
    }

    async fn project_trusted(&self, root: &Path) -> Result<bool, HostError> {
        let g = self.lock();
        if g.unavailable {
            return Err(HostError::Unavailable("the scripted host is away".into()));
        }
        Ok(g.trust.get(root).copied().unwrap_or(false))
    }

    async fn run_over(&self, run: &str) {
        self.lock().over.push(run.to_string());
    }

    async fn run_deleted(&self, run: &str, sessions: &[SessionId]) -> Result<(), HostError> {
        let mut g = self.lock();
        if g.unavailable {
            return Err(HostError::Unavailable("the scripted host is away".into()));
        }
        g.deleted.push((run.to_string(), sessions.to_vec()));
        g.agents.retain(|a| a.spec.run != run);
        for id in sessions {
            if let Some(s) = g.sessions.get_mut(id) {
                s.closed = true;
                s.running = None;
                s.asked = None;
                s.watchers.clear();
            }
        }
        Ok(())
    }

    fn starts_agents(&self) -> bool {
        self.lock().starts_agents
    }

    async fn start_agent(&self, spec: AgentSpec) -> Result<AgentStarted, AgentError> {
        let mut g = self.lock();
        g.live(&spec.parent)?;
        // The station is read off the tag, `flow:<run>/<station>/<task>@<token>`.
        let station = spec.tag.strip_prefix("flow:").and_then(|r| r.split('/').nth(1)).unwrap_or_default().to_string();
        let script = g.agent_scripts.get_mut(&station).and_then(|s| s.pop_front()).unwrap_or(AgentScript::Runs);
        g.agents_started.push(spec.clone());
        if script == AgentScript::Busy {
            return Err(AgentError::Busy("the scripted host runs as many sub-agents as it will".into()));
        }
        let (task, agent) = (g.next("task"), g.next("side"));
        let mut t = AgentTask::new(task.clone(), AgentStatus::Running);
        t.tag = Some(spec.tag.clone());
        t.agent = Some(agent.clone());
        g.agents.push(Agent { parent: spec.parent.clone(), spec, task: t, asked: None });
        let i = g.agents.len() - 1;
        g.agent_frame(i);
        g.play_agent(i, script);
        Ok(AgentStarted { task, agent })
    }

    async fn stop_agent(&self, parent: &SessionId, task: &str) -> Result<(), HostError> {
        let mut g = self.lock();
        if g.unavailable {
            return Err(HostError::Unavailable("the scripted host is away".into()));
        }
        g.agent_stops.push((parent.clone(), task.to_string()));
        g.settle_agent(task, AgentStatus::Stopped, None, None);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::host::Delivery;
    use futures::StreamExt;

    fn spec(key: &str) -> OpenSpec {
        OpenSpec::new(key, "r", "flow-harnix", Delivery::FlowSubmit)
    }

    #[tokio::test]
    async fn a_key_opens_once_and_a_station_plays_its_script() {
        let h = ScriptedHost::new();
        h.station("a", vec![Turn::Ends { output: Some(json!({"n": 1})) }, Turn::Runs]);
        let first = h.open(spec("flow:r/a/a@tok")).await.unwrap();
        assert!(!first.existed);
        let again = h.open(spec("flow:r/a/a@tok")).await.unwrap();
        assert_eq!((again.id.as_str(), again.existed), (first.id.as_str(), true));
        let mut other = spec("flow:r/a/a@tok");
        other.main = true;
        assert!(matches!(h.open(other).await, Err(HostError::Refused(_))));

        let mut w = h.watch(&first.id).await.unwrap();
        assert!(!w.info.turn_running);
        h.send(&first.id, "do it").await.unwrap();
        assert_eq!(w.frames.next().await.unwrap(), Frame::TurnStarted { turn: "t2".into(), text: "do it".into() });
        assert!(matches!(w.frames.next().await.unwrap(), Frame::TurnSettled { end: TurnEnd::Done, output: Some(_), .. }));
        h.send(&first.id, "again").await.unwrap();
        let _ = w.frames.next().await;
        assert!(h.running(&first.id));
        h.interrupt(&first.id).await.unwrap();
        assert!(matches!(w.frames.next().await.unwrap(), Frame::TurnSettled { end: TurnEnd::Interrupted, .. }));
        assert_eq!(h.sent_to(&first.id), ["do it", "again"]);
        h.close(&first.id).await.unwrap();
        assert!(w.frames.next().await.is_none(), "the stream ends with the session");
        assert!(matches!(h.send(&first.id, "x").await, Err(HostError::Gone(_))));
        assert_eq!(h.lookup(&first.id).await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_question_waits_for_its_answer() {
        let h = ScriptedHost::new();
        h.main(vec![Turn::Asks {
            tool: "Write".into(),
            paths: vec!["/p/a.txt".into()],
            input: Value::Null,
            then: Box::new(Turn::Ends { output: Some(json!({"ok": true})) }),
        }]);
        let s = h.open(spec("flow:r@main")).await.unwrap().id;
        let mut w = h.watch(&s).await.unwrap();
        h.send(&s, "go").await.unwrap();
        let _started = w.frames.next().await;
        assert!(matches!(w.frames.next().await.unwrap(), Frame::ToolCall { tool, .. } if tool == "Write"));
        let Frame::Asked { ask, paths, .. } = w.frames.next().await.unwrap() else { panic!() };
        assert_eq!(paths, ["/p/a.txt"]);
        assert!(h.running(&s));
        h.answer(&s, &ask, Decision::Allow).await.unwrap();
        assert!(matches!(w.frames.next().await.unwrap(), Frame::ToolResult { .. }));
        assert!(matches!(w.frames.next().await.unwrap(), Frame::TurnSettled { output: Some(_), .. }));
        assert_eq!(h.answers().len(), 1);
        h.note(&s, Note { event: "proposal".into(), payload: json!({}) }).await.unwrap();
        assert_eq!(h.notes().len(), 1);
        h.run_over("r").await;
        assert_eq!(h.over(), ["r"]);
    }

    #[tokio::test]
    async fn a_sub_agent_reports_on_its_parents_frames_and_asks_there() {
        let h = ScriptedHost::new();
        h.agent(
            "check",
            vec![
                AgentScript::Busy,
                AgentScript::Asks {
                    tool: "Write".into(),
                    paths: vec!["/p/a".into()],
                    input: Value::Null,
                    then: Box::new(AgentScript::Hands { output: json!({"ok": true}), usage: None }),
                },
                AgentScript::Runs,
            ],
        );
        assert!(h.starts_agents());
        let parent = h.open(spec("flow:r@main")).await.unwrap().id;
        let mut w = h.watch(&parent).await.unwrap();
        let tag = "flow:r/check/c@tok";
        let start = || AgentSpec::new("r", parent.clone(), tag, "do it");
        assert!(matches!(h.start_agent(start()).await, Err(AgentError::Busy(_))));
        let started = h.start_agent(start()).await.unwrap();
        let Frame::AgentTask(t) = w.frames.next().await.unwrap() else { panic!() };
        assert_eq!((t.task.as_str(), t.status, t.tag.as_deref()), (started.task.as_str(), AgentStatus::Running, Some(tag)));
        assert!(matches!(w.frames.next().await.unwrap(), Frame::ToolCall { agent: Some(a), .. } if a == started.agent));
        let Frame::AgentTask(t) = w.frames.next().await.unwrap() else { panic!() };
        assert_eq!(t.status, AgentStatus::Waiting);
        let Frame::AgentAsked { task: None, agent: Some(a), ask, .. } = w.frames.next().await.unwrap() else { panic!() };
        assert_eq!(a, started.agent);
        h.answer(&parent, &ask, Decision::Allow).await.unwrap();
        let _running = w.frames.next().await;
        let Frame::AgentTask(t) = w.frames.next().await.unwrap() else { panic!() };
        assert_eq!((t.status, t.output), (AgentStatus::Done, Some(json!({"ok": true}))));
        // The newest under the tag is the one found.
        let again = h.start_agent(start()).await.unwrap();
        assert_eq!(h.agent_tasks(&parent, tag).await.unwrap().unwrap().last().cloned().unwrap().task, again.task);
        assert_eq!(h.agents_running(), 1);
        h.stop_agent(&parent, &again.task).await.unwrap();
        assert_eq!(h.agent_tasks(&parent, tag).await.unwrap().unwrap().last().cloned().unwrap().status, AgentStatus::Stopped);
        assert_eq!(h.agent_stops(), [(parent.clone(), again.task.clone())]);
        h.forget_agent(&again.task);
        assert_eq!(h.agent_tasks(&parent, tag).await.unwrap().unwrap().last().cloned().unwrap().task, started.task, "the older one now");
        h.forget_agent(&started.task);
        assert_eq!(h.agent_tasks(&parent, tag).await.unwrap(), Some(vec![]), "a host that starts sub-agents tells");
    }

    #[test]
    fn scripts_are_read_off_keys() {
        assert_eq!(ScriptedHost::script_of("flow:r/a/t@tok"), "station:a");
        assert_eq!(ScriptedHost::script_of("flow:r#run"), "key:run");
        assert_eq!(ScriptedHost::script_of("flow:r@main"), "main");
    }
}
