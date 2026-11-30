//! What the hub asks an engine, one method each.
//!
//! The hub spells none of the engine's method names: it asks for a session to be created, read,
//! subscribed to, run, and the link turns each into the engine's own call. The answers come back
//! as the engine gave them — a client is sent them as they are, and `hello.engine_protocol` names
//! their shape — with the few points the hub acts on read off them here.
//!
//! An engine method a client reaches through the hub without the hub doing anything around it
//! goes by [`EngineOps::passthrough`], under the name the hub's row gives it.

use std::collections::BTreeSet;
use std::path::PathBuf;

use harnix_contract::wire::{EngineProviders, ModelChoice, RewindParams, RewindResult};
use harnix_contract::wire::{SessionHooks, SessionSkills};
use harnix_contract::RpcError;
use serde_json::{json, Value};

use crate::events::Prompt;
use crate::scene::{AppendBlock, ExpandedScene};

pub type Answer<T> = Result<T, RpcError>;

/// The engine's error codes the hub tells apart. The engine's own numbers: the engine crate
/// checks them against its engine's.
pub mod codes {
    /// No such session — or not in memory, for a call that needs it there.
    pub const SESSION_NOT_FOUND: i32 = -32000;
    /// The session has a turn running.
    pub const SESSION_BUSY: i32 = -32015;
    /// The scene needs a project, and the session was created with none.
    pub const PROJECT_REQUIRED: i32 = -32012;
    /// A rewind: files that cannot be restored as asked, and nothing was changed; `data.issues`
    /// lists them.
    pub const REWIND_PRECONDITION: i32 = -32023;
    /// A rewind failed part way; what it had restored was put back unless `data.partial`.
    pub const REWIND_FAILED: i32 = -32024;
}

/// The longest session title an extension's engine may give: past it, the hub cuts it.
pub const TITLE_MAX: usize = 200;

/// The session options only the hub fills — from the session's space and its scene layer — and a
/// caller never gives: the tools and skills a session sees, whether someone answers its
/// questions and which questions it may put, its naming, and its prompt (in the session's own
/// settings). Each is a path in the options, `.` between its keys.
pub const HUB_OWNED_OPTIONS: [&str; 6] = ["host_tools", "skill_dirs", "attended", "auto_name", "prompt_types", "settings.prompt"];

/// The turn states a session can be in: a turn is running, or the engine holds the session to
/// rebuild it or to operate on its context.
const TURN_STATES: &[&str] = &["idle", "running", "rebuilding", "operating"];

#[async_trait::async_trait]
pub trait EngineOps: Send + Sync {
    /// A new session. `params` are the engine's own, as the caller gave them; `setup` is what the
    /// hub sets it up with — the scene layer it is created in, the skills it sees.
    async fn create(&self, params: Value, setup: SessionSetup) -> Answer<SessionCreated>;

    /// One session, live or only on disk.
    async fn get(&self, session: &str) -> Answer<SessionInfo>;

    /// The engine's top-level sessions.
    async fn list(&self) -> Answer<Vec<SessionInfo>>;

    /// Subscribe this link to a session's events. `None`: the session is not in memory, and has
    /// to be resumed first.
    async fn subscribe(&self, session: &str) -> Answer<Option<Subscribed>>;

    /// Bring a session that exists only on disk back into memory, as `from` (its
    /// [`EngineOps::get`]) describes it.
    async fn resume(&self, session: &str, from: &SessionInfo) -> Answer<()>;

    /// How many messages the session's transcript holds.
    async fn history_len(&self, session: &str) -> Answer<u64>;

    /// The first `limit` messages of the session's transcript, as text.
    async fn transcript(&self, session: &str, limit: usize) -> Answer<Vec<Said>>;

    /// Up to `limit` messages of the session's transcript from `offset` on, each with where it is,
    /// who put it there and which turn wrote it.
    async fn history(&self, session: &str, offset: u64, limit: usize) -> Answer<HistoryPage>;

    /// The session's tasks; none for a session not in memory.
    async fn tasks(&self, session: &str) -> Answer<Tasks>;

    /// Run one turn, and answer when it has ended — or, steered into a running turn, when that
    /// turn took it.
    async fn run_turn(&self, session: &str, input: TurnInput) -> Answer<Value>;

    async fn interrupt(&self, session: &str) -> Answer<Value>;

    /// Give the session a title: the engine's name for it, the one every client lists.
    async fn rename(&self, session: &str, title: &str) -> Answer<Value>;

    /// Change what the session's next model call is: its model, its provider when named, and its
    /// own reasoning effort and thinking switch; a key the choice leaves out is left as it is.
    async fn set_model(&self, session: &str, choice: &ModelChoice) -> Answer<Value>;

    /// The session's own system prompt: `append`, the blocks at the end of the prompt, `override`
    /// in place of all of it. For each, `None` leaves it as it is, `Some(None)` clears it (back to
    /// the settings'), `Some(Some(_))` sets it.
    async fn set_prompt(&self, session: &str, append: Option<Option<Vec<AppendBlock>>>, override_text: Option<Option<String>>) -> Answer<Value>;

    /// Replace the host skill directories the session lists, as a whole (none: it lists none).
    /// The next turn sees them; a session not in memory has them from when it is resumed.
    async fn set_skill_dirs(&self, session: &str, dirs: &[PathBuf]) -> Answer<Value>;

    /// Close the session, or `delete` it. `params` are the engine's own (a dry run, say).
    async fn close(&self, params: Value, delete: bool) -> Answer<Value>;

    /// A new session from one that exists. `params` are the engine's own.
    async fn fork(&self, params: Value) -> Answer<SessionCreated>;

    /// An entry in the session's log, for people and never for the model.
    async fn append_entry(&self, session: &str, entry: Entry) -> Answer<Value>;

    /// Answer a question the session asked. `params` are `harnix.session.respond`'s
    /// (`harnix_contract::wire::RespondParams`, checked, without `instance` and `tool_use_id`); the
    /// link puts them in its engine's terms.
    async fn respond(&self, params: Value) -> Answer<Value>;

    /// Any other engine method, under the name the hub's row gives it; the answer as it is.
    async fn passthrough(&self, method: &str, params: Value) -> Answer<Value>;

    /// The models a session can be switched to, by provider, and which provider a session goes to
    /// when it names none. An engine that cannot say answers so.
    async fn models(&self) -> Answer<EngineProviders> {
        Err(RpcError::not_found("this engine does not say which models it runs"))
    }

    /// The skills a session sees, as the engine says them: each with its tier, its directory and
    /// its plugin package, the host directories the session lists, and its project's trust. Which
    /// package a directory is, is the hub's to say; `instance` and `session_id` are left empty.
    /// An engine that cannot say answers so.
    async fn session_skills(&self, session: &str) -> Answer<SessionSkills> {
        let _ = session;
        Err(RpcError::not_found("this engine does not say which skills a session sees"))
    }

    /// The hooks the engine's settings tiers configure for a session's turns, each said by its
    /// kind and matcher only, which are in force, and the tiers it could not read. What this
    /// process registers on its connection is the link's to say ([`crate::EngineControl::host_hooks`]);
    /// `instance` and `session_id` are left empty.
    async fn settings_hooks(&self, session: &str) -> Answer<SessionHooks> {
        let _ = session;
        Err(RpcError::not_found("this engine does not say which hooks a session runs"))
    }

    /// Put the session's files, its conversation or both back to an earlier point between turns
    /// — or, with `dry_run`, say what that would do. `ask.to` is never a `before_turn`: the hub
    /// finds the turn it comes to first ([`EngineOps::live_turns`]). The answer's `instance` is
    /// the hub's to fill.
    async fn rewind(&self, session: &str, ask: &RewindParams) -> Answer<RewindResult> {
        let _ = (session, ask);
        Err(RpcError::new(harnix_contract::codes::METHOD_NOT_FOUND, "this engine does not rewind"))
    }

    /// Put the session in permission mode `mode` from now on — the rest of a running turn too —
    /// held to what its settings allow. An engine that cannot answers so.
    async fn set_permission_mode(&self, session: &str, mode: &str) -> Answer<PermissionModeChoice> {
        let _ = (session, mode);
        Err(RpcError::new(harnix_contract::codes::METHOD_NOT_FOUND, "this engine does not change a session's permission mode"))
    }

    /// The permission mode a live session is in now; `None` when the engine does not say.
    /// `from` is what [`EngineOps::get`] said of it.
    async fn permission_mode(&self, session: &str, from: &SessionInfo) -> Answer<Option<String>> {
        let _ = (session, from);
        Ok(None)
    }

    /// The turns still in the session's conversation, oldest first: what a rewind can go back to.
    async fn live_turns(&self, session: &str) -> Answer<Vec<String>> {
        let _ = session;
        Err(RpcError::new(harnix_contract::codes::METHOD_NOT_FOUND, "this engine does not rewind"))
    }
}

/// What a change of a session's permission mode left it in.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionModeChoice {
    /// The mode it is in now.
    pub mode: String,
    /// The mode asked for.
    pub requested: String,
    /// Its settings held it to a narrower mode than the one asked for.
    pub clamped: bool,
}

impl PermissionModeChoice {
    pub fn new(mode: impl Into<String>, requested: impl Into<String>, clamped: bool) -> Self {
        Self { mode: mode.into(), requested: requested.into(), clamped }
    }
}

/// What the hub sets a new session up with, beyond what its caller gave.
#[non_exhaustive]
#[derive(Debug, Clone, Default)]
pub struct SessionSetup {
    /// The scene layer it is created in, expanded; `None` for one of the engine's own scenes.
    pub scene: Option<ExpandedScene>,
    /// The skill directories it sees.
    pub skill_dirs: Vec<PathBuf>,
    /// A person started it, and answers more than permissions: the model's questions and an MCP
    /// server's asks reach the host, as they cannot for an extension that answers by policy.
    pub person: bool,
}

impl SessionSetup {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn scene(mut self, scene: Option<ExpandedScene>) -> Self {
        self.scene = scene;
        self
    }

    pub fn skill_dirs(mut self, dirs: Vec<PathBuf>) -> Self {
        self.skill_dirs = dirs;
        self
    }

    pub fn person(mut self, person: bool) -> Self {
        self.person = person;
        self
    }
}

/// A session just made.
#[non_exhaustive]
#[derive(Debug, Clone)]
pub struct SessionCreated {
    pub session_id: Option<String>,
    /// The engine's answer, as it gave it.
    pub value: Value,
}

impl SessionCreated {
    pub fn new(value: Value) -> Self {
        let session_id = value.get("session_id").and_then(Value::as_str).map(str::to_string);
        Self { session_id, value }
    }
}

/// One session as the engine describes it: its row in a list, or the whole of it.
#[non_exhaustive]
#[derive(Debug, Clone, Default)]
pub struct SessionInfo {
    value: Value,
}

impl SessionInfo {
    pub fn new(value: Value) -> Self {
        Self { value }
    }

    pub fn session_id(&self) -> Option<&str> {
        self.value.get("session_id").and_then(Value::as_str)
    }

    /// What it is called.
    pub fn title(&self) -> Option<&str> {
        self.value.get("name").and_then(Value::as_str)
    }

    /// A turn is running in it.
    pub fn running(&self) -> bool {
        self.turn_state() == Some("running")
    }

    /// Nothing is running in it.
    pub fn idle(&self) -> bool {
        self.turn_state() == Some("idle")
    }

    /// The engine holds it with no turn to interrupt: it is rebuilding in place, or an operation
    /// on its context has it alone.
    pub fn held(&self) -> bool {
        matches!(self.turn_state(), Some("rebuilding" | "operating"))
    }

    fn turn_state(&self) -> Option<&str> {
        self.value.get("turn_state").and_then(Value::as_str)
    }

    /// It is in the engine's memory, not only on disk.
    pub fn loaded(&self) -> bool {
        self.value.get("status").and_then(Value::as_str) == Some("active")
    }

    /// The turn running in it, when one is.
    pub fn current_turn(&self) -> Option<&str> {
        self.value.get("current_turn_id").and_then(Value::as_str)
    }

    /// How many times its transcript has been compacted; zero when it does not say.
    pub fn compactions(&self) -> u64 {
        self.value.get("compact_count").and_then(Value::as_u64).unwrap_or(0)
    }

    /// The scene it runs in.
    pub fn scene(&self) -> Option<&str> {
        self.value.get("scene").and_then(Value::as_str)
    }

    /// The project it works in.
    pub fn project_root(&self) -> Option<&Value> {
        self.value.get("project_root").filter(|r| !r.is_null())
    }

    /// Held to what a session can say, for an engine under third-party control: its title cut to
    /// [`TITLE_MAX`] characters, a turn state outside the known ones dropped.
    pub fn harden(&mut self) {
        let Some(obj) = self.value.as_object_mut() else { return };
        if let Some(Value::String(title)) = obj.get_mut("name") {
            if let Some((cut, _)) = title.char_indices().nth(TITLE_MAX) {
                title.truncate(cut);
            }
        }
        let known = obj.get("turn_state").and_then(Value::as_str).is_none_or(|s| TURN_STATES.contains(&s));
        if !known {
            obj.insert("turn_state".into(), Value::Null);
        }
    }

    pub fn value(&self) -> &Value {
        &self.value
    }

    pub fn into_value(self) -> Value {
        self.value
    }
}

/// A subscription taken: where the engine's sequence stands, and what is waiting on a person.
#[non_exhaustive]
#[derive(Debug, Clone, Default)]
pub struct Subscribed {
    pub last_seq: Option<u64>,
    pub pending: Vec<Prompt>,
}

impl Subscribed {
    pub fn new(last_seq: Option<u64>, pending: Vec<Prompt>) -> Self {
        Self { last_seq, pending }
    }
}

/// A session's tasks: the engine's answer, and which of them are running or waiting.
#[non_exhaustive]
#[derive(Debug, Clone, Default)]
pub struct Tasks {
    pub value: Value,
    pub live: BTreeSet<String>,
}

impl Tasks {
    pub fn new(value: Value, live: BTreeSet<String>) -> Self {
        Self { value, live }
    }
}

/// One message of a transcript, as text.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub role: String,
    pub text: String,
}

impl Said {
    pub fn new(role: impl Into<String>, text: impl Into<String>) -> Self {
        Self { role: role.into(), text: text.into() }
    }
}

/// A page of a session's transcript: how many messages it holds in all, and the page's own.
#[non_exhaustive]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryPage {
    pub total: u64,
    pub messages: Vec<Message>,
}

impl HistoryPage {
    pub fn new(total: u64, messages: Vec<Message>) -> Self {
        Self { total, messages }
    }
}

/// One message of a transcript, as text, with the points read off it to find its turn.
#[non_exhaustive]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Message {
    /// Where it is in the transcript: a history `offset`.
    pub seq: u64,
    pub role: String,
    /// Who put it there: `user` (a person typed it), `steer` (sent into a running turn),
    /// `command` (a person's command, expanded), and the engine's own kinds; `None` in a log
    /// written before messages said.
    pub origin: Option<String>,
    /// The turn that wrote it; `None` in a log written before turns had ids.
    pub turn_id: Option<String>,
    /// The id of the log row it was written as: what tells it from another at the same `seq`.
    pub id: Option<String>,
    /// When it was written, as the engine wrote it.
    pub ts: Option<String>,
    /// Its text parts, joined.
    pub text: String,
}

impl Message {
    pub fn new(seq: u64, role: impl Into<String>, text: impl Into<String>) -> Self {
        Self { seq, role: role.into(), text: text.into(), ..Self::default() }
    }

    pub fn origin(mut self, origin: impl Into<String>) -> Self {
        self.origin = Some(origin.into());
        self
    }

    pub fn turn(mut self, turn_id: impl Into<String>) -> Self {
        self.turn_id = Some(turn_id.into());
        self
    }

    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn at(mut self, ts: impl Into<String>) -> Self {
        self.ts = Some(ts.into());
        self
    }

    /// Whether a person's words start a turn: what they typed or the command they ran. What the
    /// engine or a tool put in is nobody's turn. A log that does not say who put a message there
    /// is read by its text: the engine marks what it injects with a `<system-reminder>` prefix.
    pub fn starts_turn(&self) -> bool {
        if self.role != "user" {
            return false;
        }
        match self.origin.as_deref() {
            Some(origin) => matches!(origin, "user" | "command"),
            None => {
                let text = self.text.trim_start();
                !text.is_empty() && !text.starts_with("<system-reminder>")
            }
        }
    }
}

/// What a turn is given.
#[non_exhaustive]
#[derive(Debug, Clone)]
pub struct TurnInput {
    pub turn_id: String,
    pub message: String,
    pub attachments: Value,
    /// Handed to the running turn, which reads it at its next step boundary, rather than run as
    /// a turn of its own.
    pub steer: bool,
}

impl TurnInput {
    pub fn new(turn_id: impl Into<String>, message: impl Into<String>, attachments: Value) -> Self {
        Self { turn_id: turn_id.into(), message: message.into(), attachments, steer: false }
    }

    /// A message for the running turn. Attachments do not steer.
    pub fn steer(turn_id: impl Into<String>, message: impl Into<String>) -> Self {
        Self { turn_id: turn_id.into(), message: message.into(), attachments: json!([]), steer: true }
    }
}

/// An entry for a session's log.
#[non_exhaustive]
#[derive(Debug, Clone)]
pub struct Entry {
    /// Whose: an extension writes under its own.
    pub ns: String,
    pub event: String,
    pub payload: Value,
}

impl Entry {
    pub fn new(ns: impl Into<String>, event: impl Into<String>, payload: Value) -> Self {
        Self { ns: ns.into(), event: event.into(), payload }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hardened(state: &str) -> SessionInfo {
        let mut info = SessionInfo::new(json!({"turn_state": state}));
        info.harden();
        info
    }

    #[test]
    fn a_session_the_engine_holds_is_neither_running_nor_free() {
        let rebuilding = hardened("rebuilding");
        assert!(rebuilding.held() && !rebuilding.running() && !rebuilding.idle());
        assert!(hardened("operating").held());
        assert!(!hardened("running").held());
        assert!(!hardened("weird").held() && hardened("weird").value()["turn_state"].is_null());
    }

    #[test]
    fn only_a_persons_words_start_a_turn() {
        assert!(Message::new(0, "user", "hi").origin("user").starts_turn());
        assert!(Message::new(0, "user", "/x").origin("command").starts_turn());
        assert!(!Message::new(0, "user", "hi").origin("steer").starts_turn());
        assert!(!Message::new(0, "assistant", "hi").origin("user").starts_turn());
        // No origin: read by the text.
        assert!(Message::new(0, "user", "hi").starts_turn());
        assert!(!Message::new(0, "user", "  <system-reminder>x</system-reminder>").starts_turn());
        assert!(!Message::new(0, "user", "  ").starts_turn());
    }
}
