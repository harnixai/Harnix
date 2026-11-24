//! What the runner asks of its host: sessions ([`SessionHost`]) and a command gate's command
//! ([`Commands`]).
//!
//! The runner knows runs, stations, tasks, profiles (the scene names definitions write), how a
//! task hands in and what a permission question is; it does not know what a session is made of.
//! The host does — Harnix opens one through its hub, another host through an engine's RPC — and
//! answers these calls in the runner's words. A session is an opaque id the host gives in
//! [`SessionHost::open`] and reads back everywhere else; the runner keeps it in the run record
//! and never looks inside it.
//!
//! What a host promises (the embedding guide, `docs/embed.en.md` §2, has the whole contract):
//!
//! - **Frames in order.** A session's frames arrive as they happened: `TurnStarted(t)` before
//!   anything of `t`, `TurnSettled(t)` last. A host that falls behind may drop frames in between
//!   (it says so with [`Frame::Lagged`]); it never drops a `TurnSettled`.
//! - **`open` is idempotent.** The same `key` opened again answers the same id with `existed:
//!   true`; the same key with another spec is `Refused`.
//! - **`send` queues.** A turn that is running is not cut off; one send starts exactly one turn,
//!   whose `TurnStarted.text` is the text sent.
//! - **`interrupt`** on an idle session is `Ok`; on a running turn a `TurnSettled { end:
//!   Interrupted }` follows.
//! - **`answer`** for a question whose turn is over is `Ok` or `Gone`; the runner minds neither.
//! - **`close`**: the streams of its watchers end; a `send` after it is `Gone`.
//! - Only permission questions come as [`Frame::Asked`]: a question for words (the model's, an
//!   MCP server's) is never the runner's to answer.
//! - **Sub-agents the runner starts** ([`SessionHost::start_agent`], when
//!   [`SessionHost::starts_agents`]) report on their parent session's frames as
//!   [`Frame::AgentTask`] — started, changed, over — and their permission questions as
//!   [`Frame::AgentAsked`]. Neither is part of any turn; a question the host cannot put down to its
//!   sub-agent comes as no `AgentAsked` at all (a person answers it).

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::Duration;

use futures::Stream;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::kernel::host::{Delivery, Placement};
use crate::kernel::run::Usage;

/// A session as the host names it. The runner keeps it in run records and tells it back to the
/// host; it means nothing to the runner.
pub type SessionId = String;

/// Everything a session is opened with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct OpenSpec {
    /// Opening the same key again is opening the same session (a host may derive the session's
    /// id from it). The runner gives a task's own session `flow:<run>/<station>/<task>@<token>`,
    /// a shared one `flow:<run>#<key>`, the main session `flow:<run>@main`.
    pub key: String,
    pub run: String,
    /// The run's main session: the one a person opens to watch and talk to the run.
    pub main: bool,
    /// The scene the definition names (`flow-harnix`, `code`…), which the host maps to its own
    /// scene, prompt and tools.
    pub profile: String,
    /// What to call the session where sessions are listed (the main session's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The project the session works in; none for a session of no project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_root: Option<PathBuf>,
    /// The model and where the session goes, as the definition gave it: the host interprets
    /// `instance`, `template`, `params` and `space`, and refuses one it does not know rather
    /// than ignore it.
    pub placement: Placement,
    /// Tool patterns each call of which must come to the runner as [`Frame::Asked`] to be
    /// judged (the input of `ask_rules`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<String>,
    /// The output contract when the session hands in by structured output; `None` with
    /// `flow_submit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<Value>,
    pub delivery: Delivery,
    /// Where else the host shows the session (the start's `shown_in`); the host's word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown_in: Option<String>,
    /// The recording the session replays when the host runs in replay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<String>,
    /// The flow's own tools this session needs (`flow_state`, `flow_submit`, `flow_propose`),
    /// for the host to register; it answers each call through `FlowTools::call`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolSpec>,
    /// The tokens the session may spend, for an engine that holds a session to a limit: a task's
    /// session of its own gets its station's `token_budget` (the same for each attempt, so a
    /// session opened again is opened alike); the kernel holds the task to it across attempts
    /// either way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_budget: Option<u64>,
}

impl OpenSpec {
    /// A spec with what every session has; the rest is set field by field.
    pub fn new(key: impl Into<String>, run: impl Into<String>, profile: impl Into<String>, delivery: Delivery) -> Self {
        Self {
            key: key.into(),
            run: run.into(),
            main: false,
            profile: profile.into(),
            title: None,
            project_root: None,
            placement: Placement::default(),
            asks: vec![],
            output_schema: None,
            delivery,
            shown_in: None,
            recording: None,
            tools: vec![],
            token_budget: None,
        }
    }
}

/// One of the flow's tools, as the host registers it to a session.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    /// It changes nothing outside the flow's own record: a host may run it without asking.
    pub read_only: bool,
}

/// What [`SessionHost::open`] answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opened {
    pub id: SessionId,
    /// The key was open already: this is that session, not a new one.
    pub existed: bool,
}

/// What is known of a session when it is looked up or watched.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_root: Option<PathBuf>,
    /// A turn is running right now.
    pub turn_running: bool,
}

/// A session's frames from the moment of watching on, with its state at that moment — so a turn
/// that settles between asking and watching is not missed.
pub struct Watch {
    pub frames: Pin<Box<dyn Stream<Item = Frame> + Send>>,
    pub info: SessionInfo,
}

/// What a session's turn does, as the host reports it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Frame {
    /// A turn began, with the message that started it (the runner tells its own turns by it).
    TurnStarted { turn: String, text: String },
    /// The model called a tool; `agent` names the sub-agent when it was one's.
    ToolCall {
        turn: String,
        call: String,
        tool: String,
        #[serde(default)]
        input: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<SessionId>,
    },
    /// A tool call ended.
    ToolResult {
        turn: String,
        call: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<SessionId>,
    },
    /// A permission question: about a call of a tool the spec's `asks` named, or one the host
    /// holds back on its own (a write outside the project, into a reserved directory). `call` is
    /// the tool call it is about, when the host knows; `paths` what the call touches.
    Asked {
        turn: String,
        ask: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        call: Option<String>,
        tool: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        paths: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<SessionId>,
    },
    /// The main Agent started a sub-agent; `call` is the `ToolCall` it came from.
    AgentStarted {
        turn: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        call: Option<String>,
        agent: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_type: Option<String>,
    },
    AgentEnded { turn: String, agent: SessionId, ok: bool },
    /// The turn ended. Exactly one for each `TurnStarted`, never dropped.
    TurnSettled {
        turn: String,
        end: TurnEnd,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<Usage>,
    },
    /// What became of a sub-agent the runner started ([`SessionHost::start_agent`]): when it
    /// started, when its status changed, and when it is over (with its output, usage and
    /// error). Part of no turn.
    AgentTask(AgentTask),
    /// A sub-agent the runner started asks a permission question on its parent session. The host
    /// names the task when it knows it, else the sub-agent's own session (`agent`); one of the
    /// two at least. Part of no turn; answered with [`SessionHost::answer`] on the parent session.
    AgentAsked {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<SessionId>,
        ask: String,
        /// The sub-agent's tool call it is about, when the host knows.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        call: Option<String>,
        tool: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        paths: Vec<String>,
    },
    /// Frames were dropped here (never a `TurnSettled`).
    Lagged,
}

impl Frame {
    /// The turn a frame belongs to; none for [`Frame::Lagged`].
    pub fn turn(&self) -> Option<&str> {
        match self {
            Frame::TurnStarted { turn, .. }
            | Frame::ToolCall { turn, .. }
            | Frame::ToolResult { turn, .. }
            | Frame::Asked { turn, .. }
            | Frame::AgentStarted { turn, .. }
            | Frame::AgentEnded { turn, .. }
            | Frame::TurnSettled { turn, .. } => Some(turn),
            Frame::AgentTask(_) | Frame::AgentAsked { .. } | Frame::Lagged => None,
        }
    }
}

/// The sub-agent a permission question on a parent session comes from, read off its message: the
/// engine puts `[sub-agent <its session>] ` before a sub-agent's question (the first such mark is
/// the parent's own sub-agent, a nested one's comes after it). `None` for a question of the
/// session's own. A host uses it until the engine names the task on the question itself.
pub fn sub_agent_of_prompt(message: &str) -> Option<&str> {
    let rest = message.strip_prefix("[sub-agent ")?;
    let (id, _) = rest.split_once(']')?;
    (!id.is_empty() && !id.contains(char::is_whitespace)).then_some(id)
}

/// A sub-agent for the runner to start under a run's main session ([`SessionHost::start_agent`]):
/// a `kind: agent` task, which hands its output in by structured output.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AgentSpec {
    pub run: String,
    /// The session it is started under: the run's main session.
    pub parent: SessionId,
    /// What the host tags the sub-agent with, and finds it by again ([`SessionHost::agent_task`]):
    /// `flow:<run>/<station>/<task>@<token>`, one for each claim. A sub-agent started again under
    /// the same claim (to fix its output) has the same tag; the newest one is the claim's.
    pub tag: String,
    /// What it is told: the protocol layer, the rules, the skill.
    pub prompt: String,
    /// One line for people about what it does.
    pub description: String,
    /// A type in the engine's agent catalog; the engine's plain sub-agent when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// The station's output contract, which the engine holds the output to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<Value>,
    /// Tools it must not have (`flow_submit`: it hands in by structured output).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disallowed_tools: Vec<String>,
    /// The tokens it may spend, when the station sets a limit: kept for a host whose engine takes
    /// one; the kernel holds the task to it either way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_budget: Option<u64>,
}

impl AgentSpec {
    /// A spec with what every sub-agent has; the rest is set field by field.
    pub fn new(run: impl Into<String>, parent: impl Into<SessionId>, tag: impl Into<String>, prompt: impl Into<String>) -> Self {
        Self {
            run: run.into(),
            parent: parent.into(),
            tag: tag.into(),
            prompt: prompt.into(),
            description: String::new(),
            agent_type: None,
            model: None,
            provider: None,
            output_schema: None,
            disallowed_tools: vec![],
            token_budget: None,
        }
    }
}

/// What [`SessionHost::start_agent`] answers: the task the host knows the sub-agent by, and the
/// sub-agent's own session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStarted {
    pub task: String,
    pub agent: SessionId,
}

/// Why a sub-agent was not started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentError {
    /// Too many sub-agents run under the session now: the runner tries again a little later, and
    /// the attempt does not count as failed.
    Busy(String),
    Host(HostError),
}

impl std::fmt::Display for AgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AgentError::Busy(m) => write!(f, "too many sub-agents now: {m}"),
            AgentError::Host(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for AgentError {}

impl From<HostError> for AgentError {
    fn from(e: HostError) -> Self {
        AgentError::Host(e)
    }
}

/// Where a sub-agent the runner started is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Running,
    /// It waits for a question to be answered.
    Waiting,
    Done,
    Failed,
    Stopped,
}

impl AgentStatus {
    /// Done, failed or stopped: nothing more comes of it.
    pub fn is_over(self) -> bool {
        matches!(self, AgentStatus::Done | AgentStatus::Failed | AgentStatus::Stopped)
    }
}

/// A sub-agent the runner started, as the host knows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AgentTask {
    /// The task, as [`AgentStarted::task`] named it.
    pub task: String,
    /// The tag it was started with ([`AgentSpec::tag`]), when the host has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// Its own session, when the host has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<SessionId>,
    pub status: AgentStatus,
    /// What it handed in by structured output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<Value>,
    /// What its own model calls spent (not those of sub-agents it started).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl AgentTask {
    /// Task `task` in `status`, nothing else known yet.
    pub fn new(task: impl Into<String>, status: AgentStatus) -> Self {
        Self { task: task.into(), tag: None, agent: None, status, output: None, usage: None, error: None }
    }
}

/// How a turn ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "how", rename_all = "snake_case")]
pub enum TurnEnd {
    Done,
    Interrupted,
    /// The turn failed: `retryable` when another may go through (a rate limit, an overload),
    /// not when nothing will change (no credentials).
    Error { retryable: bool, kind: String, message: String },
}

impl TurnEnd {
    /// The `kind` of an error for a turn the engine stopped at the session's token budget: the
    /// task fails with no attempt after it, however few of its tokens were counted (an engine may
    /// stop before calling a model at all).
    pub const BUDGET_EXCEEDED: &'static str = "budget_exceeded";
}

/// The runner's answer to a permission question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Decision {
    Allow,
    Deny { reason: String },
}

/// A note written into a session's record for people to see (a proposal card, say): never for
/// the model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub event: String,
    pub payload: Value,
}

/// Why the host could not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostError {
    /// The session is not there (deleted, or never known).
    Gone(String),
    /// The host will not: no such profile, model or placement; the project cannot be used.
    Refused(String),
    /// The host cannot right now (not started, stopping).
    Unavailable(String),
    Other(String),
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HostError::Gone(m) => write!(f, "the session is gone: {m}"),
            HostError::Refused(m) => write!(f, "refused: {m}"),
            HostError::Unavailable(m) => write!(f, "the host is unavailable: {m}"),
            HostError::Other(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for HostError {}

/// The sessions a host provides to the runner.
#[async_trait::async_trait]
pub trait SessionHost: Send + Sync {
    /// Open the session `spec` describes, or the one its `key` already names.
    async fn open(&self, spec: OpenSpec) -> Result<Opened, HostError>;
    /// Whether a session a run record names is still there, brought back when it was only on
    /// disk. `None`: it is not.
    async fn lookup(&self, id: &SessionId) -> Result<Option<SessionInfo>, HostError>;
    /// Its frames from now on, and its state now.
    async fn watch(&self, id: &SessionId) -> Result<Watch, HostError>;
    /// Send a message, queued behind a turn that is running.
    async fn send(&self, id: &SessionId, text: &str) -> Result<(), HostError>;
    /// Stop the turn that is running, if one is.
    async fn interrupt(&self, id: &SessionId) -> Result<(), HostError>;
    async fn close(&self, id: &SessionId) -> Result<(), HostError>;
    /// Answer a permission question ([`Frame::Asked`]'s `ask`).
    async fn answer(&self, id: &SessionId, ask: &str, decision: Decision) -> Result<(), HostError>;
    /// Write a note into the session's record, for people.
    async fn note(&self, id: &SessionId, note: Note) -> Result<(), HostError>;
    /// Whether the project at `root` is trusted (an `Err` counts as not).
    async fn project_trusted(&self, root: &Path) -> Result<bool, HostError>;
    /// The run is over: whatever the host made for it alone can go. Nothing by default.
    async fn run_over(&self, _run: &str) {}
    /// The run is being deleted (`Runner::delete_run`): its sessions — the main one, those its
    /// tasks had of their own and those shared by key — can go, with whatever else the host keeps
    /// for it alone. Asked again when a deletion that did not finish goes on, so a session gone
    /// already is not an error. Nothing by default.
    async fn run_deleted(&self, _run: &str, _sessions: &[SessionId]) -> Result<(), HostError> {
        Ok(())
    }
    /// Whether the host starts sub-agents for `kind: agent` tasks itself ([`SessionHost::start_agent`]).
    /// With `Engine::with_host_agents(true)` it must; otherwise those tasks are the main Agent's
    /// to hand to a sub-agent. `false` by default.
    fn starts_agents(&self) -> bool {
        false
    }
    /// Start a sub-agent under `spec.parent`, at once: what becomes of it comes as
    /// [`Frame::AgentTask`] on the parent's frames. Refused by default.
    async fn start_agent(&self, _spec: AgentSpec) -> Result<AgentStarted, AgentError> {
        Err(AgentError::Host(HostError::Refused("this host starts no sub-agents".into())))
    }
    /// The newest sub-agent started under `parent` with `tag`, as it is now; `None` when there is
    /// none (it never started, or the host no longer knows it). `None` by default.
    async fn agent_task(&self, _parent: &SessionId, _tag: &str) -> Result<Option<AgentTask>, HostError> {
        Ok(None)
    }
    /// Stop the sub-agent `task` under `parent`; one that is over already is `Ok`. Nothing by default.
    async fn stop_agent(&self, _parent: &SessionId, _task: &str) -> Result<(), HostError> {
        Ok(())
    }
}

/// How a `command` gate's command runs: the host's to decide — on this machine, in an engine's
/// sandbox, nowhere. The library runs no program itself. The runner does the rest around it: it
/// resolves where the command runs and makes the directory, writes the station's `context.json`,
/// puts the run in the environment, keeps the output as `gate-<gate>.log` and judges the result
/// (exit status 0 passes).
#[async_trait::async_trait]
pub trait Commands: Send + Sync {
    async fn run(&self, c: CommandRun) -> CommandResult;
}

/// A command gate's command, to run.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CommandRun {
    pub run: String,
    pub station: String,
    pub gate: String,
    /// The command line, for `sh -c` or the like. It holds no references: the run reaches it in
    /// [`CommandRun::env`].
    pub command: String,
    /// Where it runs, made already: the gate's `cwd` resolved, else the run's workspace.
    pub cwd: PathBuf,
    /// What the run puts in its environment: `FLOW_RUN`, `FLOW_STATION`, `FLOW_WORKSPACE`,
    /// `FLOW_CONTEXT_FILE` and, when the context is small, `FLOW_CONTEXT`. Of the host's own
    /// environment the command needs only the basics (`PATH`, `HOME`, the locale…): no provider
    /// key, no hook secret.
    pub env: Vec<(String, String)>,
    /// How long it may run; stopped after, with whatever it started.
    pub timeout: Duration,
    /// The run's project, when it has one.
    pub project_root: Option<PathBuf>,
}

impl CommandRun {
    /// `command` of gate `gate` of run `run`'s station `station`, to run in `cwd` for at most
    /// `timeout`, with nothing in its environment yet and no project: what a host's tests of its
    /// own `Commands` start from.
    pub fn new(run: &str, station: &str, gate: &str, command: &str, cwd: impl Into<PathBuf>, timeout: Duration) -> Self {
        Self {
            run: run.into(),
            station: station.into(),
            gate: gate.into(),
            command: command.into(),
            cwd: cwd.into(),
            env: vec![],
            timeout,
            project_root: None,
        }
    }
}

/// What became of a command.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandResult {
    /// Its exit status; `None` when it did not exit of itself (a signal, stopped for its time).
    pub exit: Option<i32>,
    /// What it printed, its output then its errors; a host may keep only the end of a long one.
    pub output: String,
    /// It ran out of time and was stopped.
    pub timed_out: bool,
    /// Why it did not run, or was lost.
    pub error: Option<String>,
    /// A line the host adds to the gate's detail: where or how the command ran.
    pub note: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn frames_are_tagged_by_kind_on_the_wire() {
        let f = Frame::TurnSettled { turn: "t1".into(), end: TurnEnd::Done, output: Some(json!({"n": 1})), usage: None };
        let v = serde_json::to_value(&f).unwrap();
        assert_eq!(v, json!({"kind": "turn_settled", "turn": "t1", "end": {"how": "done"}, "output": {"n": 1}}));
        assert_eq!(serde_json::from_value::<Frame>(v).unwrap(), f);
        let asked: Frame = serde_json::from_value(json!({"kind": "asked", "turn": "t", "ask": "a", "tool": "Write"})).unwrap();
        assert_eq!(asked.turn(), Some("t"));
        assert_eq!(Frame::Lagged.turn(), None);
        let err = TurnEnd::Error { retryable: false, kind: "no_credentials".into(), message: "none".into() };
        assert_eq!(serde_json::to_value(&err).unwrap(), json!({"how": "error", "retryable": false, "kind": "no_credentials", "message": "none"}));
    }

    #[test]
    fn a_spec_starts_bare_and_a_decision_says_why_not() {
        let s = OpenSpec::new("flow:r@main", "r", "flow-harnix", Delivery::FlowSubmit);
        assert!(!s.main && s.asks.is_empty() && s.output_schema.is_none());
        let v = serde_json::to_value(&s).unwrap();
        assert!(v.get("title").is_none() && v.get("tools").is_none(), "{v}");
        assert_eq!(
            serde_json::to_value(Decision::Deny { reason: "no".into() }).unwrap(),
            json!({"kind": "deny", "reason": "no"})
        );
        assert_eq!(HostError::Gone("s1".into()).to_string(), "the session is gone: s1");
    }

    #[test]
    fn a_sub_agents_frames_are_part_of_no_turn() {
        let mut t = AgentTask::new("task1", AgentStatus::Done);
        t.tag = Some("flow:r/a/x@tok".into());
        t.output = Some(json!({"n": 1}));
        t.usage = Some(Usage { input_tokens: 3, output_tokens: 2, ..Default::default() });
        let f = Frame::AgentTask(t);
        let v = serde_json::to_value(&f).unwrap();
        assert_eq!(
            v,
            json!({"kind": "agent_task", "task": "task1", "tag": "flow:r/a/x@tok", "status": "done", "output": {"n": 1},
                   "usage": {"input_tokens": 3, "output_tokens": 2, "turns": 0}})
        );
        assert_eq!(serde_json::from_value::<Frame>(v).unwrap(), f);
        assert_eq!(f.turn(), None);
        let asked: Frame =
            serde_json::from_value(json!({"kind": "agent_asked", "agent": "side-1", "ask": "p1", "tool": "Write"})).unwrap();
        assert_eq!(
            asked,
            Frame::AgentAsked { task: None, agent: Some("side-1".into()), ask: "p1".into(), call: None, tool: "Write".into(), paths: vec![] }
        );
        assert_eq!(asked.turn(), None);
        assert!(AgentStatus::Stopped.is_over() && !AgentStatus::Waiting.is_over());
        assert_eq!(AgentError::Busy("6 running".into()).to_string(), "too many sub-agents now: 6 running");
    }

    /// The mark the engine puts before a sub-agent's question, as it is now: a host reads the
    /// sub-agent off it until the question names its task.
    #[test]
    fn a_sub_agents_question_is_known_by_its_mark() {
        assert_eq!(sub_agent_of_prompt("[sub-agent 0193-abc] Allow Write to /p/a.md?"), Some("0193-abc"));
        assert_eq!(sub_agent_of_prompt("[sub-agent outer] [sub-agent inner] Allow Bash?"), Some("outer"));
        for none in ["Allow Write?", "[sub-agent ] x", "[sub-agent a b] x", "[sub-agent abc", " [sub-agent a] x"] {
            assert_eq!(sub_agent_of_prompt(none), None, "{none:?}");
        }
    }
}
