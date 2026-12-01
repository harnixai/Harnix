//! Harnix's [`SessionHost`]: the runner's sessions, through the hub.
//!
//! A session is named `<instance>/<session_id>`, as run records have always held it. Opening one
//! places it as the station said (the flow's space by default, an instance, or an instance of a
//! template made ready first), asks the hub for it under an id derived from the runner's key — so
//! opening the same key again, after a restart too, is the same session — shows the main session
//! where the start said, and names it. Watching one is a hub tap, its frames put into the runner's
//! words: a turn's start, its tool calls and results, its permission questions (the only ones the
//! runner answers), its sub-agents, and how it ended.
//!
//! A run's sub-agent tasks are the host's to start (`engine.session.startAgent` under the run's main
//! session, tagged `flow:…`): what becomes of each comes on the main session's frames as the
//! engine's `task_*` frames, put as `AgentTask`; its permission questions, which the engine asks on
//! the parent naming its task and session, as `AgentAsked`. Its calls of the flow's tools are
//! its own session's, which the runner binds to the task. A sub-agent the main Agent starts itself
//! with its `Agent` tool is found by the description it was called with.
//!
//! A flow's session draws no memory from its turns: a station does as its flow's rules and skill
//! say, the same each run, and a call to remember after every turn would be paid for and counted
//! nowhere. A turn's usage is split by the model each of its calls went to (`step_end`'s `served`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use harnix_ext::{Entry, Exposure, OnBusy, RpcError, SessionSpec, Tap, TapEvent};
use serde_json::{json, Value};

use super::lock;
use super::state::{session_name, session_ref, Shared};
use crate::kernel::host::Placement;
use crate::kernel::parts::WRITE_TOOLS;
use crate::kernel::protocol::rule_tool;
use crate::kernel::run::{Tokens, Usage};
use crate::runner::{
    AgentError, AgentSpec, AgentStarted, AgentStatus, AgentTask, Decision, Frame, HostError, Note, OpenSpec,
    Opened, SessionHost, SessionId, SessionInfo, TurnEnd, Watch,
};

/// The permission mode a task's session asks for: the most permissive one that still goes
/// through the session's permission rules without a classifier. The engine only ever tightens
/// what a client asks for, so an instance set stricter keeps its own mode; one set to
/// `bypassPermissions` — which ignores a session's rules — is held to this one instead, so the
/// flow's answers to its questions still hold.
pub const TASK_PERMISSION_MODE: &str = "acceptEdits";

pub(crate) struct HarnixSessionHost {
    sh: Arc<Shared>,
    /// What each key was opened with, while this process runs: a second open of a key with
    /// another spec is refused here; across restarts the engine compares the options.
    opened: Mutex<HashMap<String, OpenSpec>>,
    /// The sub-agents started for flow tasks, by their own session, as the watches hear of them.
    agents: FlowAgents,
}

/// The sessions (`<instance>/<session_id>`) of the sub-agents started for flow tasks that are not
/// over yet, shared by the host and every watch's translator: a question one of them asks on its
/// parent, and its progress there, are its task's rather than the parent's turn's.
pub(crate) type FlowAgents = Arc<Mutex<HashSet<String>>>;

/// What the tag of a sub-agent started for a flow task begins with (`flow:<run>/<station>/<task>@…`).
const FLOW_TAG: &str = "flow:";

/// A session's `ask` rules for the tool patterns a task's calls must be asked about: each tool's
/// name, or a namespace for a group, once.
pub(crate) fn ask_strings(patterns: &[String]) -> Vec<String> {
    let mut tools: Vec<String> = vec![];
    for t in patterns.iter().map(|p| rule_tool(p)) {
        if !tools.contains(&t) {
            tools.push(t);
        }
    }
    tools
}

/// The session's `deny` rules for the directories it must not read: two for each, as the engine's
/// sandbox takes a path itself and `<path>/**` (the latter alone leaves the directory listable).
pub(crate) fn deny_read_rules(dirs: &[std::path::PathBuf]) -> Vec<String> {
    dirs.iter()
        .flat_map(|d| {
            let d = d.display();
            [format!("Read({d})"), format!("Read({d}/**)")]
        })
        .collect()
}

/// The session's `deny` rules for the directories its write tools must not touch (the run records),
/// as [`deny_read_rules`] names a directory: itself and what is under it.
pub(crate) fn deny_write_rules(dirs: &[std::path::PathBuf]) -> Vec<String> {
    deny_write_pairs(dirs).into_iter().map(|(tool, content)| format!("{tool}({content})")).collect()
}

fn deny_write_pairs(dirs: &[std::path::PathBuf]) -> Vec<(&'static str, String)> {
    dirs.iter()
        .flat_map(|d| {
            let d = d.display().to_string();
            WRITE_TOOLS.iter().flat_map(move |t| [(*t, d.clone()), (*t, format!("{d}/**"))])
        })
        .collect()
}

/// The same, as `startAgent`'s `permission_rules` (only a deny has effect there).
fn deny_read_permission_rules(dirs: &[std::path::PathBuf]) -> Vec<Value> {
    dirs.iter()
        .flat_map(|d| {
            let d = d.display();
            [d.to_string(), format!("{d}/**")]
        })
        .map(|content| json!({"source": "session", "behavior": "deny", "tool_name": "Read", "rule_content": content}))
        .collect()
}

fn deny_write_permission_rules(dirs: &[std::path::PathBuf]) -> Vec<Value> {
    deny_write_pairs(dirs)
        .into_iter()
        .map(|(tool, content)| json!({"source": "session", "behavior": "deny", "tool_name": tool, "rule_content": content}))
        .collect()
}

impl HarnixSessionHost {
    pub(crate) fn new(sh: Arc<Shared>) -> Arc<Self> {
        Arc::new(Self { sh, opened: Mutex::new(HashMap::new()), agents: FlowAgents::default() })
    }

    fn cx(&self) -> Result<&harnix_ext::ExtensionContext, HostError> {
        self.sh.cx.get().ok_or_else(|| HostError::Unavailable("the flow extension has not started".into()))
    }

    /// Where a new session goes: the station's space (the extension's when it names none), its
    /// instance, or an instance of its template made ready first; the extension's own space
    /// without an instance means `main`, another space its own default. `Err`: why there is
    /// nowhere to go, as the task's error.
    async fn place(&self, p: &Placement, run: &str) -> Result<(String, Option<String>), HostError> {
        let cx = self.cx()?;
        let space = p.space.clone().unwrap_or_else(|| self.sh.cfg.space.clone());
        if let (Some(template), Some(name)) = (&p.template, p.template_instance(run)) {
            let params = p.params.iter().filter(|(k, _)| k.as_str() != "name").map(|(k, v)| (k.clone(), v.clone())).collect();
            // Named by the extension, the instance is the run's: recorded before it is made,
            // stopped when the run is over (`run_over`).
            if p.names_its_instance() {
                self.sh.own_instance(&name, run);
            }
            cx.instances()
                .ensure_ready(template, &name, params, Duration::from_millis(self.sh.cfg.ensure_ms))
                .await
                .map_err(|e| HostError::Refused(format!("template {template} gave no instance `{name}`: {}", e.message)))?;
            return Ok((space, Some(name)));
        }
        let instance = match &p.instance {
            Some(i) => Some(i.clone()),
            None if space == self.sh.cfg.space => Some(self.sh.cfg.instance.clone()),
            None => None,
        };
        Ok((space, instance))
    }

    /// After a restart: the instances of runs that ended while the extension was down.
    pub(crate) async fn stop_stale_instances(&self) {
        let Some(engine) = self.sh.engine.get().cloned() else {
            return;
        };
        for run in self.sh.instance_runs() {
            let over = match engine.record(&run).await {
                Ok(rec) => !rec.is_active(),
                Err(crate::FlowError::NotFound(_)) => true,
                Err(_) => false,
            };
            if over {
                self.run_over(&run).await;
            }
        }
    }
}

/// The engine's own codes the hub passes through as they are: no such session, a session asked
/// for by an id it has, under other options, and as many sub-agents under a session as it runs.
const ENGINE_SESSION_NOT_FOUND: i32 = -32000;
const ENGINE_SESSION_EXISTS: i32 = -32025;
const ENGINE_TASK_LIMIT: i32 = -32019;

/// How the engine says a turn stopped at a token budget (`stop_reason`); the runner is told it as
/// an error of kind [`TurnEnd::BUDGET_EXCEEDED`].
const BUDGET_EXCEEDED: &str = "budget_exceeded";

/// A hub error in the host's words: a session that is not there is `Gone`; the hub or the
/// engine being away `Unavailable`; a refusal `Refused` — a key's session id that the engine
/// holds under other options among them, so a second open of a key with another spec is refused
/// after a restart as it is within one.
fn host_error(e: RpcError) -> HostError {
    use harnix_ext::codes;
    match e.code {
        codes::NOT_FOUND | ENGINE_SESSION_NOT_FOUND => HostError::Gone(e.message),
        codes::INSTANCE_UNAVAILABLE => HostError::Unavailable(e.message),
        codes::REFUSED | codes::INVALID_PARAMS | codes::CONFLICT | ENGINE_SESSION_EXISTS => HostError::Refused(e.message),
        _ => HostError::Other(e.message),
    }
}

/// Why a sub-agent was not started: the engine at its limit of sub-agents under the session is
/// busy (the runner asks again later), anything else the host's error.
fn start_error(e: RpcError) -> AgentError {
    if e.code == ENGINE_TASK_LIMIT {
        AgentError::Busy(e.message)
    } else {
        AgentError::Host(host_error(e))
    }
}

/// `engine.session.startAgent`'s params for `spec`, under its parent `parent`: the parent hears of
/// its end by its frames, not by a notification in its next turn.
pub(crate) fn start_params(spec: &AgentSpec, parent: &harnix_ext::SessionRef, records: &[std::path::PathBuf]) -> Value {
    let mut p = json!({
        "instance": parent.instance, "session_id": parent.session_id, "prompt": spec.prompt,
        "notify_parent": false, "tag": spec.tag,
    });
    let o = p.as_object_mut().expect("an object");
    if !spec.description.is_empty() {
        o.insert("description".into(), json!(spec.description));
    }
    for (k, v) in [("subagent_type", &spec.agent_type), ("model", &spec.model), ("provider", &spec.provider)] {
        if let Some(v) = v {
            o.insert(k.into(), json!(v));
        }
    }
    if let Some(schema) = &spec.output_schema {
        o.insert("output_schema".into(), schema.clone());
    }
    // The engine holds the file tools to `writes` (`[]`: none): the globs, and the run's own
    // directory, which the runner still narrows by its `_run/` exception when asked.
    if let Some(w) = &spec.writes {
        let mut globs = w.globs.clone();
        globs.extend(w.run_dir.clone());
        o.insert("writes".into(), json!(globs));
    }
    let disallowed = spec.disallowed_tools.clone();
    if !disallowed.is_empty() {
        o.insert("disallowed_tools".into(), json!(disallowed));
    }
    if let Some(tokens) = spec.token_budget {
        o.insert("token_budget".into(), json!(tokens));
    }
    // What it must not read, as its parent's session: the engine's sandbox holds a deny. The run
    // records it must not write either, by its write tools, nor what the run keeps from them.
    let mut rules = deny_read_permission_rules(&spec.deny_read);
    rules.extend(deny_write_permission_rules(&[records, &spec.deny_write[..]].concat()));
    if !rules.is_empty() {
        o.insert("permission_rules".into(), json!(rules));
    }
    p
}

/// One of the engine's tasks (`engine.session.tasks`, `task_*` frames) as the runner knows a sub-agent,
/// its session named on `instance`; `None` for a task that is no sub-agent started for a flow task.
pub(crate) fn agent_task_of(task: &Value, instance: &str) -> Option<AgentTask> {
    task.pointer("/detail/tag").and_then(Value::as_str).filter(|t| t.starts_with(FLOW_TAG))?;
    sub_agent_of(task, instance)
}

/// One of the engine's tasks as a sub-agent, whoever started it; `None` for a task that is no
/// sub-agent. Its usage is put on the model its calls went to, when the engine says.
fn sub_agent_of(task: &Value, instance: &str) -> Option<AgentTask> {
    if task.get("kind").and_then(Value::as_str) != Some("agent") {
        return None;
    }
    let tag = task.pointer("/detail/tag").and_then(Value::as_str);
    let id = task.get("task_id").and_then(Value::as_str)?;
    let status = match task.get("status").and_then(Value::as_str) {
        Some("waiting") => AgentStatus::Waiting,
        Some("done") => AgentStatus::Done,
        Some("failed") => AgentStatus::Failed,
        Some("stopped") => AgentStatus::Stopped,
        _ => AgentStatus::Running,
    };
    let mut t = AgentTask::new(id, status);
    t.tag = tag.map(String::from);
    t.agent = task.pointer("/detail/agent_session_id").and_then(Value::as_str).map(|s| format!("{instance}/{s}"));
    t.output = task.get("structured_output").filter(|v| !v.is_null()).cloned();
    t.usage = task.get("usage").filter(|u| u.is_object()).map(|u| {
        let mut usage = Usage::of_turn(u);
        if let Some(model) = task.pointer("/detail/model").and_then(Value::as_str).filter(|m| !m.is_empty()) {
            usage.by_model.insert(model.to_string(), Tokens::of(u));
        }
        usage
    });
    t.error = task.get("error").and_then(Value::as_str).map(String::from);
    Some(t)
}

/// Whether a sub-agent of the engine's is the one `tag` asks about: started by the host under that
/// tag, or by the main Agent's `Agent` tool with it as its description (the whole of it, or set off
/// from the rest by what cannot be part of an id, so `flow:r/s/t` is not `flow:r/s/t2`).
fn tagged(task: &Value, tag: &str) -> bool {
    match task.pointer("/detail/tag").and_then(Value::as_str) {
        Some(t) => t == tag,
        None => task.pointer("/detail/description").and_then(Value::as_str).is_some_and(|d| {
            d.match_indices(tag).any(|(at, _)| {
                let next = d[at + tag.len()..].chars().next();
                next.is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | '@')))
            })
        }),
    }
}

/// The sub-agents tagged `tag` among `engine.session.tasks`' answer, oldest first.
pub(crate) fn tagged_tasks(tasks: &Value, tag: &str, instance: &str) -> Vec<AgentTask> {
    let mut found: Vec<&Value> =
        tasks.get("tasks").and_then(Value::as_array).into_iter().flatten().filter(|t| tagged(t, tag)).collect();
    found.sort_by_key(|t| t.get("started_ms").and_then(Value::as_u64).unwrap_or(0));
    found.into_iter().filter_map(|t| sub_agent_of(t, instance)).collect()
}

/// Whether a refusal of a key's session id is only that the engine made it under other options —
/// this extension's options before an upgrade, say — for the same scene and project: the run is
/// held to what it started with, so the session is taken back as it was made rather than its
/// station left with no session for good.
fn made_with_other_options(e: &RpcError, scene: Option<&str>, project_root: Option<&Path>) -> bool {
    let Some(data) = e.data.as_ref().filter(|_| e.code == ENGINE_SESSION_EXISTS) else {
        return false;
    };
    let differ = data.get("options_differ").and_then(Value::as_array).is_some_and(|d| !d.is_empty());
    let same_scene = scene.is_some_and(|s| data.get("scene").and_then(Value::as_str) == Some(s));
    let same_project = match (data.get("project_root").and_then(Value::as_str), project_root) {
        (None, None) => true,
        (Some(had), Some(asked)) => {
            let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
            Path::new(had) == asked || real(Path::new(had)) == real(asked)
        }
        _ => false,
    };
    let primary = data.get("session_kind").and_then(Value::as_str).is_none_or(|k| k == "primary");
    differ && same_scene && same_project && primary
}

/// The session id a key is opened under: a v5 UUID of the key, written as the engine writes its
/// own ids (BASE58), so the same key is the same session across restarts.
pub(crate) fn session_id_of(key: &str) -> String {
    let ns = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_DNS, b"flow.harnix");
    base58(uuid::Uuid::new_v5(&ns, key.as_bytes()).as_bytes())
}

/// BASE58 (the Bitcoin alphabet), as the engine writes a UUID.
pub(crate) fn base58(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    let zeros = bytes.iter().take_while(|b| **b == 0).count();
    let mut digits: Vec<u8> = vec![];
    for &b in &bytes[zeros..] {
        let mut carry = b as u32;
        for d in digits.iter_mut() {
            carry += (*d as u32) << 8;
            *d = (carry % 58) as u8;
            carry /= 58;
        }
        while carry > 0 {
            digits.push((carry % 58) as u8);
            carry /= 58;
        }
    }
    let mut out = String::with_capacity(zeros + digits.len());
    out.extend(std::iter::repeat_n('1', zeros));
    out.extend(digits.iter().rev().map(|&d| ALPHABET[d as usize] as char));
    out
}

#[async_trait::async_trait]
impl SessionHost for HarnixSessionHost {
    async fn open(&self, spec: OpenSpec) -> Result<Opened, HostError> {
        let cx = self.cx()?;
        if let Some(had) = lock(&self.opened).get(&spec.key) {
            if *had != spec {
                return Err(HostError::Refused(format!("key {} is open with another spec", spec.key)));
            }
        }
        let (space, instance) = self.place(&spec.placement, &spec.run).await?;
        let session_id = session_id_of(&spec.key);
        let mut s = SessionSpec::new()
            .space(&space)
            .scene(&spec.profile)
            .permission_mode(TASK_PERMISSION_MODE)
            .ask(ask_strings(&spec.asks))
            .deny(deny_read_rules(&spec.deny_read).into_iter().chain(deny_write_rules(&[self.sh.record_dirs(), spec.deny_write.clone()].concat())).collect::<Vec<_>>())
            .without_memory_extraction()
            .session_id(&session_id);
        if let Some(i) = &instance {
            s = s.instance(i);
        }
        if let Some(root) = &spec.project_root {
            s = s.project_root(root);
        }
        if let Some(m) = &spec.placement.model {
            s = s.model(m);
        }
        if let Some(p) = &spec.placement.provider {
            s = s.provider(p);
        }
        if let Some(e) = &spec.placement.effort {
            s = s.effort(e);
        }
        if let Some(schema) = &spec.output_schema {
            s = s.output_schema(schema.clone());
        }
        if let Some(r) = &spec.recording {
            s = s.recording(r);
        }
        if let Some(b) = spec.token_budget {
            s = s.token_budget(b);
        }
        let (session, existed) = match cx.sessions().open_or_create(s).await {
            Ok(created) => (created.session, created.existed),
            Err(e) => {
                let base = self.sh.cfg.scene_bases.get(&spec.profile).map(String::as_str);
                match &instance {
                    Some(i) if made_with_other_options(&e, base, spec.project_root.as_deref()) => {
                        tracing::warn!(run = spec.run, key = spec.key, differ = ?e.data, "a flow session is taken back with the options it was made with");
                        (cx.sessions().open(i, &session_id).await.map_err(host_error)?, true)
                    }
                    _ => return Err(host_error(e)),
                }
            }
        };
        if spec.main && !existed {
            // A task started from where a project's sessions are listed is shown there too, to be
            // talked to: the session stays the flow's, in the flow's space. A space the application
            // does not have is the hub's to refuse; the run goes on, and the task opens from the
            // flow's side.
            if let Some(shown) = spec.shown_in.as_deref().filter(|shown| *shown != space) {
                if let Err(e) = cx.sessions().expose(&session, shown, Exposure::interactive()).await {
                    tracing::warn!(run = spec.run, space = shown, error = %e.message, "the main session is not shown in the space the start named");
                }
            }
            if let Some(title) = &spec.title {
                let _ = cx
                    .call(
                        "engine.session.rename",
                        json!({"instance": session.instance, "session_id": session.session_id, "name": title}),
                    )
                    .await;
            }
        }
        lock(&self.opened).insert(spec.key.clone(), spec);
        Ok(Opened { id: session_name(&session), existed })
    }

    async fn lookup(&self, id: &SessionId) -> Result<Option<SessionInfo>, HostError> {
        let cx = self.cx()?;
        let s = session_ref(id);
        match cx.call("engine.session.get", json!({"instance": s.instance, "session_id": s.session_id})).await {
            Ok(v) => Ok(Some(info_of(&v))),
            Err(e) if matches!(host_error(e.clone()), HostError::Gone(_)) => Ok(None),
            Err(e) => Err(host_error(e)),
        }
    }

    async fn watch(&self, id: &SessionId) -> Result<Watch, HostError> {
        let cx = self.cx()?;
        let s = session_ref(id);
        let tap = cx.sessions().tap(&s).await.map_err(host_error)?;
        let info = cx
            .call("engine.session.get", json!({"instance": s.instance, "session_id": s.session_id}))
            .await
            .map(|v| info_of(&v))
            .unwrap_or_default();
        Ok(Watch { frames: Box::pin(frames_of(tap, Translator::new(s.instance.clone()).with_agents(self.agents.clone()))), info })
    }

    async fn send(&self, id: &SessionId, text: &str) -> Result<(), HostError> {
        let cx = self.cx()?;
        cx.sessions().send(&session_ref(id), text, OnBusy::Queue).await.map(|_| ()).map_err(host_error)
    }

    async fn interrupt(&self, id: &SessionId) -> Result<(), HostError> {
        let cx = self.cx()?;
        cx.sessions().interrupt(&session_ref(id)).await.map(|_| ()).map_err(host_error)
    }

    async fn close(&self, id: &SessionId) -> Result<(), HostError> {
        let cx = self.cx()?;
        cx.sessions().close(&session_ref(id)).await.map(|_| ()).map_err(host_error)
    }

    async fn answer(&self, id: &SessionId, ask: &str, decision: Decision) -> Result<(), HostError> {
        let cx = self.cx()?;
        let s = session_ref(id);
        let d = match decision {
            Decision::Allow => json!({"type": "permit"}),
            Decision::Deny { reason } => json!({"type": "deny", "reason": reason}),
        };
        cx.call(
            "harnix.session.respond",
            json!({
                "instance": s.instance, "session_id": s.session_id,
                "prompt_id": ask, "prompt_type": "permission", "decision": d,
            }),
        )
        .await
        .map(|_| ())
        .map_err(host_error)
    }

    async fn note(&self, id: &SessionId, note: Note) -> Result<(), HostError> {
        let cx = self.cx()?;
        let s = session_ref(id);
        let mut payload = note.payload;
        // The card names the session it is in, for the interface to act on it.
        if let Some(obj) = payload.as_object_mut() {
            obj.entry("session").or_insert_with(|| json!({"instance": s.instance, "session_id": s.session_id}));
        }
        cx.sessions().append_entry(&s, Entry::new(note.event, payload)).await.map(|_| ()).map_err(host_error)
    }

    /// Whether the engine says `root` is trusted (`engine.project.status`, which `engine.control`
    /// reaches). Before the extension has started, as last heard.
    async fn project_trusted(&self, root: &Path) -> Result<bool, HostError> {
        let root = root.to_string_lossy();
        let Some(cx) = self.sh.cx.get() else {
            return Ok(self.sh.projects.trusted(&root));
        };
        let status = cx
            .call("engine.project.status", json!({"instance": super::FLOW_INSTANCE, "project_root": root}))
            .await
            .map_err(host_error)?;
        Ok(status.get("trust").and_then(Value::as_str) == Some("trusted"))
    }

    /// Delete the run's sessions (`harnix.session.delete`): its main one, those shared by key and
    /// its tasks' own — the sub-agents' among them, which go with the session they were started
    /// under. One gone already is fine; the others are tried each, and what failed said.
    async fn run_deleted(&self, run: &str, sessions: &[SessionId]) -> Result<(), HostError> {
        let cx = self.cx()?;
        let mut failed = vec![];
        // The sub-agents' sessions that went with a session deleted.
        let mut went = HashSet::new();
        for id in sessions {
            let s = session_ref(id);
            match cx.call("harnix.session.delete", json!({"instance": s.instance, "session_id": s.session_id})).await {
                Ok(v) => went.extend(
                    v.get("sidechain_ids")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(|c| format!("{}/{c}", s.instance)),
                ),
                Err(e) => match host_error(e) {
                    HostError::Gone(_) => {}
                    other => failed.push((id.clone(), other)),
                },
            }
        }
        let failed: Vec<String> =
            failed.into_iter().filter(|(id, _)| !went.contains(id)).map(|(id, e)| format!("{id}: {e}")).collect();
        lock(&self.opened).retain(|_, spec| spec.run != run);
        lock(&self.agents).retain(|a| !sessions.contains(a));
        if failed.is_empty() {
            Ok(())
        } else {
            Err(HostError::Other(format!("sessions not deleted: {}", failed.join("; "))))
        }
    }

    fn starts_agents(&self) -> bool {
        true
    }

    /// `engine.session.startAgent` under the run's main session; the engine at its limit of
    /// sub-agents there is `Busy`.
    async fn start_agent(&self, spec: AgentSpec) -> Result<AgentStarted, AgentError> {
        let cx = self.cx()?;
        let parent = session_ref(&spec.parent);
        let v = cx.call("engine.session.startAgent", start_params(&spec, &parent, &self.sh.record_dirs())).await.map_err(start_error)?;
        let (Some(task), Some(side)) =
            (v.get("task_id").and_then(Value::as_str), v.get("agent_session_id").and_then(Value::as_str))
        else {
            return Err(AgentError::Host(HostError::Other(format!("the engine started a sub-agent and did not say which: {v}"))));
        };
        let agent = format!("{}/{side}", parent.instance);
        lock(&self.agents).insert(agent.clone());
        Ok(AgentStarted { task: task.to_string(), agent })
    }

    /// The sub-agents under `parent` tagged `tag`, oldest first, from `engine.session.tasks` (which
    /// keeps the last twenty that are over): those started for a flow task by their tag, the main
    /// Agent's own by the description it gave them. None when the parent is gone.
    async fn agent_tasks(&self, parent: &SessionId, tag: &str) -> Result<Option<Vec<AgentTask>>, HostError> {
        let cx = self.cx()?;
        let s = session_ref(parent);
        let tasks = match cx.call("engine.session.tasks", json!({"instance": s.instance, "session_id": s.session_id})).await {
            Ok(v) => v,
            Err(e) => match host_error(e) {
                HostError::Gone(_) => return Ok(Some(vec![])),
                other => return Err(other),
            },
        };
        let found = tagged_tasks(&tasks, tag, &s.instance);
        let mut known = lock(&self.agents);
        for t in found.iter().filter(|t| !t.status.is_over() && t.tag.as_deref().is_some_and(|g| g.starts_with(FLOW_TAG))) {
            if let Some(a) = &t.agent {
                known.insert(a.clone());
            }
        }
        drop(known);
        Ok(Some(found))
    }

    /// `engine.session.stopTask`; a task over already, or a parent gone, is stopped.
    async fn stop_agent(&self, parent: &SessionId, task: &str) -> Result<(), HostError> {
        let cx = self.cx()?;
        let s = session_ref(parent);
        match cx.call("engine.session.stopTask", json!({"instance": s.instance, "session_id": s.session_id, "task_id": task})).await {
            Ok(_) => Ok(()),
            Err(e) => match host_error(e) {
                HostError::Gone(_) => Ok(()),
                other => Err(other),
            },
        }
    }

    /// Stop the instances the extension made for `run` under its own names: a spawned daemon per
    /// run would otherwise outlive it, and a template's `max` run out.
    async fn run_over(&self, run: &str) {
        let Some(cx) = self.sh.cx.get() else { return };
        for name in self.sh.take_instances(run) {
            match cx.instances().stop(&name).await {
                Ok(_) => tracing::debug!(run, instance = name, "the run's instance stopped"),
                Err(e) => tracing::info!(run, instance = name, error = %e, "the run's instance not stopped"),
            }
        }
    }
}

/// What `engine.session.get` says, in the host's words.
fn info_of(v: &Value) -> SessionInfo {
    SessionInfo {
        project_root: v.get("project_root").and_then(Value::as_str).map(std::path::PathBuf::from),
        turn_running: v.get("turn_state").and_then(Value::as_str).is_some_and(|s| s != "idle"),
    }
}

/// Every frame of a tap, in the runner's words; what was missed in a gap is caught up first, and
/// the gap said.
fn frames_of(tap: Tap, translator: Translator) -> impl futures::Stream<Item = Frame> + Send {
    let start = (tap, std::collections::VecDeque::<Frame>::new(), translator);
    futures::stream::unfold(start, |(mut tap, mut queued, mut seen)| async move {
        loop {
            if let Some(f) = queued.pop_front() {
                return Some((f, (tap, queued, seen)));
            }
            match tap.next().await? {
                TapEvent::Frame(f) => queued.extend(seen.translate(&f)),
                TapEvent::Lagged { .. } => {
                    let _ = tap.catch_up_settled().await;
                    queued.push_back(Frame::Lagged);
                }
                _ => {}
            }
        }
    })
}

/// Hub frames into the runner's: `{method: harnix.event, params: {turn_id, event: {kind, …}}}`
/// and `{method: harnix.turn_settled, params: {turn_id, result | error, outcome}}`.
#[derive(Default)]
pub(crate) struct Translator {
    /// The instance the session is on: what a sub-agent's session is named under.
    instance: String,
    /// The sub-agents seen started.
    agents: HashSet<String>,
    /// The sub-agents started for flow tasks ([`FlowAgents`]).
    flow_agents: FlowAgents,
    /// What each model a turn's calls went to spent so far (`step_end`'s `served`), the session's
    /// own calls and its sub-agents' — not those of a sub-agent started for a flow task, which
    /// are its task's: `turn_settled` says only the whole.
    served: HashMap<String, BTreeMap<String, Tokens>>,
    /// The turn last started: a sub-agent's frame need not carry one, and a session runs one turn
    /// at a time.
    current: Option<String>,
}

impl Translator {
    pub(crate) fn new(instance: String) -> Self {
        Self { instance, ..Self::default() }
    }

    /// With the host's sub-agents started for flow tasks, which it adds to as it hears of them.
    pub(crate) fn with_agents(mut self, agents: FlowAgents) -> Self {
        self.flow_agents = agents;
        self
    }

    fn is_flow_agent(&self, agent: &str) -> bool {
        lock(&self.flow_agents).contains(agent)
    }

    /// A `task_*` frame of a sub-agent started for a flow task, as the runner hears of it; the
    /// sub-agent known as the flow's while it is not over.
    fn agent_task(&mut self, ev: &Value) -> Option<Frame> {
        let t = agent_task_of(ev.get("task")?, &self.instance)?;
        if let Some(a) = &t.agent {
            let mut known = lock(&self.flow_agents);
            if t.status.is_over() {
                known.remove(a);
            } else {
                known.insert(a.clone());
            }
        }
        Some(Frame::AgentTask(t))
    }

    /// The runner's frames for one hub frame: none for what the runner does not read.
    pub(crate) fn translate(&mut self, frame: &Value) -> Vec<Frame> {
        let turn = frame.pointer("/params/turn_id").and_then(Value::as_str).unwrap_or_default().to_string();
        match frame.get("method").and_then(Value::as_str) {
            Some("harnix.turn_settled") => {
                let params = frame.get("params").cloned().unwrap_or(Value::Null);
                let by_model = self.served.remove(&turn).unwrap_or_default();
                if self.current.as_deref() == Some(turn.as_str()) {
                    self.current = None;
                }
                vec![Frame::TurnSettled {
                    usage: params.pointer("/outcome/usage").filter(|u| u.is_object()).map(|u| Usage { by_model, ..Usage::of_turn(u) }),
                    end: turn_end(&params),
                    output: params.pointer("/outcome/structured_output").filter(|v| !v.is_null()).cloned(),
                    turn,
                }]
            }
            Some("harnix.event") => {
                let Some(ev) = frame.pointer("/params/event") else { return vec![] };
                if matches!(ev.get("kind").and_then(Value::as_str), Some("task_started" | "task_updated" | "task_finished")) {
                    return self.agent_task(ev).into_iter().collect();
                }
                // A sub-agent's calls and questions come wrapped in its progress.
                let (inner, agent) = match ev.get("kind").and_then(Value::as_str) {
                    Some("subagent_progress") => {
                        let Some(id) = ev.get("agent_session_id").and_then(Value::as_str) else { return vec![] };
                        (ev.get("event").unwrap_or(ev), Some(format!("{}/{id}", self.instance)))
                    }
                    _ => (ev, None),
                };
                let mut out = vec![];
                // What becomes of a sub-agent started for a flow task comes as its task's frames.
                let flow_agent = agent.as_deref().is_some_and(|a| self.is_flow_agent(a));
                if let Some(agent) = agent.as_ref().filter(|_| !flow_agent) {
                    if self.agents.insert(agent.clone()) {
                        out.push(Frame::AgentStarted {
                            turn: turn.clone(),
                            call: ev.get("parent_tool_use_id").and_then(Value::as_str).map(String::from),
                            agent: agent.clone(),
                            agent_type: ev.get("agent_type").and_then(Value::as_str).map(String::from),
                        });
                    }
                }
                let str_of = |k: &str| inner.get(k).and_then(Value::as_str).map(String::from);
                match inner.get("kind").and_then(Value::as_str) {
                    Some("user_message") => {
                        if agent.is_none() {
                            self.current = Some(turn.clone());
                            out.push(Frame::TurnStarted { turn, text: str_of("text").unwrap_or_default() });
                        }
                    }
                    Some("step_end") if !flow_agent => {
                        if let Some(model) = inner.pointer("/served/model").and_then(Value::as_str) {
                            let at = match (turn.is_empty(), &self.current) {
                                (true, Some(current)) => current.clone(),
                                _ => turn,
                            };
                            let used = Tokens::of(inner.get("usage").unwrap_or(&Value::Null));
                            self.served.entry(at).or_default().entry(model.to_string()).or_default().add(&used);
                        }
                    }
                    Some("tool_use") => {
                        if let Some(call) = str_of("id") {
                            out.push(Frame::ToolCall {
                                turn,
                                call,
                                tool: str_of("name").unwrap_or_default(),
                                input: inner.get("input").cloned().unwrap_or(Value::Null),
                                agent,
                            });
                        }
                    }
                    Some("tool_result") => {
                        // The engine names the call `id`; a hub may say `tool_use_id`.
                        if let Some(call) = str_of("id").or_else(|| str_of("tool_use_id")) {
                            out.push(Frame::ToolResult { turn, call, agent });
                        }
                    }
                    // Only a permission question is the runner's: one for words (the model's, an
                    // MCP server's) is a person's.
                    Some("prompt") if inner.get("prompt_type").and_then(Value::as_str).is_none_or(|t| t == "permission") => {
                        if let Some(ask) = str_of("prompt_id") {
                            let call = str_of("tool_use_id");
                            let tool = str_of("tool_name").unwrap_or_default();
                            let paths = inner
                                .get("paths")
                                .and_then(Value::as_array)
                                .map(|a| a.iter().filter_map(|p| p.as_str().map(String::from)).collect())
                                .unwrap_or_default();
                            // A sub-agent's question is asked on its parent and names its task and
                            // session: one started for a flow task is its task's, not the parent's turn's.
                            let marked = match &agent {
                                Some(a) => Some(a.clone()),
                                None => str_of("agent_session_id").map(|id| format!("{}/{id}", self.instance)),
                            }
                            .filter(|a| self.is_flow_agent(a));
                            match marked {
                                Some(a) => out.push(Frame::AgentAsked { task: str_of("task_id"), agent: Some(a), ask, call, tool, paths }),
                                None => out.push(Frame::Asked { turn, ask, call, tool, paths, agent }),
                            }
                        }
                    }
                    Some("turn_complete") if agent.is_some() && !flow_agent => {
                        out.push(Frame::AgentEnded { turn, agent: agent.unwrap_or_default(), ok: true });
                    }
                    Some("error") if agent.is_some() && !flow_agent => {
                        out.push(Frame::AgentEnded { turn, agent: agent.unwrap_or_default(), ok: false });
                    }
                    _ => {}
                }
                out
            }
            _ => vec![],
        }
    }
}

/// How a turn ended, from `harnix.turn_settled`'s params: an `error` (the engine's kind and
/// whether a retry may work ride in its `data`), an interrupted `stop_reason`, one stopped at a
/// token budget (an error no retry gets past: the session's budget stays spent), else done.
fn turn_end(params: &Value) -> TurnEnd {
    if let Some(e) = params.get("error").filter(|e| !e.is_null()) {
        let data = e.get("data").cloned().unwrap_or(Value::Null);
        return TurnEnd::Error {
            retryable: data.get("retryable").and_then(Value::as_bool).unwrap_or(true),
            kind: data.get("kind").and_then(Value::as_str).unwrap_or("error").to_string(),
            message: e.get("message").and_then(Value::as_str).unwrap_or_default().to_string(),
        };
    }
    match params.pointer("/outcome/stop_reason").and_then(Value::as_str) {
        Some("interrupted") => TurnEnd::Interrupted,
        Some(BUDGET_EXCEEDED) => TurnEnd::Error {
            retryable: false,
            kind: TurnEnd::BUDGET_EXCEEDED.into(),
            message: params
                .pointer("/outcome/message")
                .and_then(Value::as_str)
                .unwrap_or("the session's token budget is used up")
                .to_string(),
        },
        _ => TurnEnd::Done,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engines_session_codes_are_gone_and_refused() {
        let e = |code| host_error(RpcError::new(code, "said"));
        assert_eq!(e(-32025), HostError::Refused("said".into()));
        assert_eq!(e(-32000), HostError::Gone("said".into()));
        assert_eq!(e(harnix_ext::codes::NOT_FOUND), HostError::Gone("said".into()));
        assert_eq!(e(-32603), HostError::Other("said".into()));
    }

    #[test]
    fn a_key_is_the_same_session_id_every_time_written_as_the_engine_writes_one() {
        let a = session_id_of("flow:r-1@main");
        assert_eq!(a, session_id_of("flow:r-1@main"));
        assert_ne!(a, session_id_of("flow:r-2@main"));
        assert!(a.len() >= 21 && a.len() <= 22 && a.chars().all(|c| c.is_ascii_alphanumeric()), "{a}");
        // BASE58 of a UUID, with the alphabet the engine uses.
        assert_eq!(base58(&[0u8; 16]), "1111111111111111");
        assert_eq!(base58(&[0x00, 0xff]), "15Q");
        let u = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_DNS, b"flow:r-1@main");
        assert_eq!(u.to_string(), "74bb92f5-ded8-5413-a9d3-0a4e80ba0c4c");
        assert_eq!(base58(u.as_bytes()), "FR3tkA8wTXcvtWsBd1V66P");
    }

    /// The frames a hub tap gives, as the LIVE recordings show them, in the runner's words.
    #[test]
    fn hub_frames_are_put_into_the_runners_words() {
        let mut t = Translator::new("main".into());
        let ev = |turn: &str, event: Value| json!({"method": "harnix.event", "params": {"turn_id": turn, "seq": 1, "event": event}});
        assert_eq!(
            t.translate(&ev("t1", json!({"kind": "user_message", "text": "Do it."}))),
            [Frame::TurnStarted { turn: "t1".into(), text: "Do it.".into() }]
        );
        assert_eq!(
            t.translate(&ev("t1", json!({"kind": "tool_use", "id": "c1", "name": "Write", "input": {"file_path": "a.md"}}))),
            [Frame::ToolCall { turn: "t1".into(), call: "c1".into(), tool: "Write".into(), input: json!({"file_path": "a.md"}), agent: None }]
        );
        assert_eq!(
            t.translate(&ev("t1", json!({"kind": "prompt", "prompt_type": "permission", "prompt_id": "p1", "tool_name": "Write", "tool_use_id": "c1", "paths": ["/p/a.md"]}))),
            [Frame::Asked { turn: "t1".into(), ask: "p1".into(), call: Some("c1".into()), tool: "Write".into(), paths: vec!["/p/a.md".into()], agent: None }]
        );
        assert!(t.translate(&ev("t1", json!({"kind": "prompt", "prompt_type": "question", "prompt_id": "q1", "tool_name": "AskUserQuestion"}))).is_empty(), "words are a person's");
        assert_eq!(
            t.translate(&ev("t1", json!({"kind": "tool_result", "tool_use_id": "c1"}))),
            [Frame::ToolResult { turn: "t1".into(), call: "c1".into(), agent: None }]
        );
        assert!(t.translate(&ev("t1", json!({"kind": "text_delta", "text": "x"}))).is_empty());
        // A sub-agent's progress: started once, its calls and questions under its name, its end.
        let sub = |event: Value| json!({"kind": "subagent_progress", "agent_session_id": "a1", "agent_type": "general", "parent_tool_use_id": "call_Agent_1", "event": event});
        assert_eq!(
            t.translate(&ev("t1", sub(json!({"kind": "tool_use", "id": "c9", "name": "Bash", "input": {"command": "ls"}})))),
            [
                Frame::AgentStarted { turn: "t1".into(), call: Some("call_Agent_1".into()), agent: "main/a1".into(), agent_type: Some("general".into()) },
                Frame::ToolCall { turn: "t1".into(), call: "c9".into(), tool: "Bash".into(), input: json!({"command": "ls"}), agent: Some("main/a1".into()) },
            ]
        );
        assert_eq!(
            t.translate(&ev("t1", sub(json!({"kind": "prompt", "prompt_type": "permission", "prompt_id": "p9", "tool_name": "Bash"})))),
            [Frame::Asked { turn: "t1".into(), ask: "p9".into(), call: None, tool: "Bash".into(), paths: vec![], agent: Some("main/a1".into()) }]
        );
        assert_eq!(
            t.translate(&ev("t1", sub(json!({"kind": "turn_complete", "stop_reason": "end_turn"})))),
            [Frame::AgentEnded { turn: "t1".into(), agent: "main/a1".into(), ok: true }]
        );
        // How a turn ended.
        let settled = |params: Value| json!({"method": "harnix.turn_settled", "params": params});
        assert_eq!(
            t.translate(&settled(json!({"turn_id": "t1", "result": "done", "outcome": {"stop_reason": "end_turn", "structured_output": {"n": 1}, "usage": {"input_tokens": 3, "output_tokens": 2}}}))),
            [Frame::TurnSettled { turn: "t1".into(), end: TurnEnd::Done, output: Some(json!({"n": 1})), usage: Some(Usage::of_turn(&json!({"input_tokens": 3, "output_tokens": 2}))) }]
        );
        assert!(matches!(
            t.translate(&settled(json!({"turn_id": "t2", "result": "done", "outcome": {"stop_reason": "interrupted"}})))[0],
            Frame::TurnSettled { end: TurnEnd::Interrupted, .. }
        ));
        let Frame::TurnSettled { end, .. } = &t.translate(&settled(json!({"turn_id": "t3", "error": {"code": -32000, "message": "no_credentials: none for acme", "data": {"kind": "no_credentials", "retryable": false}}})))[0] else { panic!() };
        assert_eq!(end, &TurnEnd::Error { retryable: false, kind: "no_credentials".into(), message: "no_credentials: none for acme".into() });
        let Frame::TurnSettled { end, .. } = &t.translate(&settled(json!({"turn_id": "t4", "error": {"code": -32000, "message": "boom"}})))[0] else { panic!() };
        assert!(matches!(end, TurnEnd::Error { retryable: true, .. }), "an error that says nothing may pass");
        // A turn stopped at its session's budget: no retry gets past it.
        let budget = json!({"turn_id": "t5", "result": "done", "outcome": {"stop_reason": "budget_exceeded",
            "message": "this session's token budget of 300 is used up", "usage": {"input_tokens": 280, "output_tokens": 30}}});
        let Frame::TurnSettled { end, usage, .. } = &t.translate(&settled(budget))[0] else { panic!() };
        assert_eq!(end, &TurnEnd::Error { retryable: false, kind: "budget_exceeded".into(), message: "this session's token budget of 300 is used up".into() });
        assert_eq!(usage.as_ref().map(|u| u.input_tokens), Some(280), "what it spent is still counted");
    }

    /// A turn's usage is split by the models its calls went to, the session's own and its
    /// sub-agents' (a frame without a turn is the running turn's); a sub-agent started for a flow
    /// task is its task's, and a call no model is named for is in the whole only.
    #[test]
    fn a_turns_usage_is_split_by_the_model_each_call_went_to() {
        let agents = FlowAgents::default();
        lock(&agents).insert("main/flow-side".into());
        let mut t = Translator::new("main".into()).with_agents(agents);
        let ev = |turn: &str, event: Value| json!({"method": "harnix.event", "params": {"turn_id": turn, "seq": 1, "event": event}});
        let step = |model: Option<&str>, input: u64| {
            let mut s = json!({"kind": "step_end", "step": 0, "usage": {"input_tokens": input, "output_tokens": 1}});
            if let Some(m) = model {
                s["served"] = json!({"provider": "p", "model": m});
            }
            s
        };
        let sub = |side: &str, event: Value| json!({"kind": "subagent_progress", "agent_session_id": side, "agent_type": "general", "event": event});
        t.translate(&ev("t1", json!({"kind": "user_message", "text": "Go."})));
        assert!(t.translate(&ev("t1", step(Some("opus"), 10))).is_empty());
        t.translate(&ev("t1", step(Some("opus"), 5)));
        t.translate(&ev("", sub("model-side", step(Some("flash"), 7))));
        t.translate(&ev("", sub("flow-side", step(Some("flash"), 100))));
        t.translate(&ev("t1", step(None, 50)));
        let settled = json!({"method": "harnix.turn_settled", "params": {"turn_id": "t1", "result": "done",
            "outcome": {"stop_reason": "end_turn", "usage": {"input_tokens": 72, "output_tokens": 4}}}});
        let Frame::TurnSettled { usage: Some(u), .. } = &t.translate(&settled)[0] else { panic!() };
        assert_eq!((u.input_tokens, u.turns), (72, 1), "the whole as the engine says");
        let by: Vec<(&str, u64, u64)> = u.by_model.iter().map(|(m, k)| (m.as_str(), k.input_tokens, k.output_tokens)).collect();
        assert_eq!(by, [("flash", 7, 1), ("opus", 15, 2)]);
        // The next turn starts from nothing.
        t.translate(&ev("t2", json!({"kind": "user_message", "text": "Again."})));
        let settled = json!({"method": "harnix.turn_settled", "params": {"turn_id": "t2", "result": "done",
            "outcome": {"usage": {"input_tokens": 1, "output_tokens": 1}}}});
        let Frame::TurnSettled { usage: Some(u), .. } = &t.translate(&settled)[0] else { panic!() };
        assert!(u.by_model.is_empty());
    }

    /// A session's options in the engine's words: what it must not read, as the sandbox takes it;
    /// the tools a task's calls are asked about, a group as its namespace, each once.
    #[test]
    fn a_sessions_rules_say_what_it_must_not_read_and_what_is_asked() {
        assert_eq!(
            deny_read_rules(&["/w/parent".into(), "/w/c2".into()]),
            ["Read(/w/parent)", "Read(/w/parent/**)", "Read(/w/c2)", "Read(/w/c2/**)"]
        );
        assert!(deny_read_rules(&[]).is_empty());
        assert_eq!(ask_strings(&["Bash".into(), "mcp__db__*".into(), "Bash".into(), "Write".into()]), ["Bash", "mcp__db", "Write"]);
    }

    /// A key's session made under other options — before an upgrade — is taken back when the scene
    /// and the project are the same; another scene's or project's is another session.
    #[test]
    fn a_session_made_under_other_options_is_taken_back_only_for_the_same_scene_and_project() {
        let exists = |data: Value| {
            let mut e = RpcError::new(ENGINE_SESSION_EXISTS, "session exists");
            e.data = Some(data);
            e
        };
        let p = Path::new("/work/p");
        let older = exists(json!({"scene": "code", "session_kind": "primary", "project_root": "/work/p", "options_differ": ["settings"]}));
        assert!(made_with_other_options(&older, Some("code"), Some(p)));
        assert!(!made_with_other_options(&older, Some("harnix"), Some(p)), "another scene");
        assert!(!made_with_other_options(&older, Some("code"), Some(Path::new("/work/other"))), "another project");
        assert!(!made_with_other_options(&older, None, Some(p)), "a scene not known");
        let same = exists(json!({"scene": "code", "session_kind": "primary", "project_root": "/work/p"}));
        assert!(!made_with_other_options(&same, Some("code"), Some(p)), "options alike: something else is wrong");
        let none = exists(json!({"scene": "mini", "session_kind": "primary", "project_root": null, "options_differ": ["settings"]}));
        assert!(made_with_other_options(&none, Some("mini"), None));
        let side = exists(json!({"scene": "mini", "session_kind": "sidechain", "options_differ": ["settings"]}));
        assert!(!made_with_other_options(&side, Some("mini"), None));
        let other = RpcError::new(harnix_ext::codes::CONFLICT, "x");
        assert!(!made_with_other_options(&other, Some("mini"), None));
    }

    /// A sub-agent for a flow task is started under the run's main session, tagged, held to the
    /// station's contract, without `flow_submit`, and with no notification for the parent.
    #[test]
    fn a_sub_agent_is_started_as_the_engine_takes_one() {
        let mut spec = AgentSpec::new("r-1", "main/parent", "flow:r-1/check/a@tok", "Do it.");
        spec.description = "check/a of flow run r-1".into();
        spec.agent_type = Some("reviewer".into());
        spec.provider = Some("deepseek".into());
        spec.output_schema = Some(json!({"type": "object"}));
        spec.disallowed_tools = vec![crate::runner::TOOL_SUBMIT.into()];
        spec.token_budget = Some(1000);
        let p = start_params(&spec, &session_ref(&spec.parent), &[]);
        assert_eq!(
            p,
            json!({
                "instance": "main", "session_id": "parent", "prompt": "Do it.", "description": "check/a of flow run r-1",
                "subagent_type": "reviewer", "provider": "deepseek", "output_schema": {"type": "object"},
                "disallowed_tools": ["flow_submit"], "token_budget": 1000, "notify_parent": false, "tag": "flow:r-1/check/a@tok",
            })
        );
        let bare = start_params(&AgentSpec::new("r", "main/p", "flow:r/s/t@x", "go"), &session_ref("main/p"), &[]);
        assert_eq!(bare, json!({"instance": "main", "session_id": "p", "prompt": "go", "notify_parent": false, "tag": "flow:r/s/t@x"}));
        // What the run's sessions must not read, it must not either.
        let mut kept = AgentSpec::new("r", "main/p", "flow:r/s/t@x", "go");
        kept.deny_read = vec!["/w/parent".into()];
        assert_eq!(
            start_params(&kept, &session_ref("main/p"), &[])["permission_rules"],
            json!([
                {"source": "session", "behavior": "deny", "tool_name": "Read", "rule_content": "/w/parent"},
                {"source": "session", "behavior": "deny", "tool_name": "Read", "rule_content": "/w/parent/**"},
            ])
        );
        // The engine at its limit is busy, not a failure.
        assert_eq!(start_error(RpcError::new(-32019, "6 running")), AgentError::Busy("6 running".into()));
        assert_eq!(start_error(RpcError::new(-32000, "no parent")), AgentError::Host(HostError::Gone("no parent".into())));
    }

    /// What a session of a run, or a sub-agent, must not write: the run records, and what the run
    /// keeps from them. The engine's permission layer holds the write tools to it by path.
    #[test]
    fn a_session_and_a_sub_agent_may_not_write_the_run_records() {
        let records = [std::path::PathBuf::from("/state/ext/flow/data/runs")];
        let rules = deny_write_rules(&records);
        assert_eq!(rules.len(), 8, "{rules:?}");
        for tool in ["Write", "Edit", "MultiEdit", "NotebookEdit"] {
            assert!(rules.contains(&format!("{tool}(/state/ext/flow/data/runs)")), "{tool}: {rules:?}");
            assert!(rules.contains(&format!("{tool}(/state/ext/flow/data/runs/**)")), "{tool}: {rules:?}");
        }
        assert!(deny_write_rules(&[]).is_empty());
        let spec = AgentSpec::new("r", "main/p", "flow:r/s/t@x", "go");
        let rules = start_params(&spec, &session_ref("main/p"), &records)["permission_rules"].clone();
        let rules = rules.as_array().unwrap();
        assert_eq!(rules.len(), 8, "{rules:?}");
        assert!(rules.iter().all(|r| r["behavior"] == "deny" && r["source"] == "session"), "{rules:?}");
        assert!(rules.contains(&json!({"source": "session", "behavior": "deny", "tool_name": "Edit", "rule_content": "/state/ext/flow/data/runs/**"})));
        // What the run keeps from its sessions' writes: its process directory, its bundle's data.
        let mut spec = AgentSpec::new("r", "main/p", "flow:r/s/t@x", "go");
        spec.deny_write = vec!["/p/harnix/dev".into()];
        let rules = start_params(&spec, &session_ref("main/p"), &records)["permission_rules"].clone();
        assert_eq!(rules.as_array().unwrap().len(), 16, "{rules}");
        assert!(rules.as_array().unwrap().contains(&json!({"source": "session", "behavior": "deny", "tool_name": "Write", "rule_content": "/p/harnix/dev/**"})));
    }

    /// `writes` goes to the engine as the list it holds the file tools to: empty is `[]`, not the
    /// write tools taken away; none given sends none.
    #[test]
    fn a_sub_agent_s_writes_go_to_the_engine() {
        let mut none = AgentSpec::new("r", "main/p", "flow:r/s/t@x", "go");
        none.disallowed_tools = vec!["flow_submit".into()];
        none.writes = Some(crate::WriteScope::default());
        let p = start_params(&none, &session_ref("main/p"), &[]);
        assert_eq!(p["writes"], json!([]));
        assert_eq!(p["disallowed_tools"], json!(["flow_submit"]));
        let mut some = AgentSpec::new("r", "main/p", "flow:r/s/t@x", "go");
        some.writes = Some(crate::WriteScope { globs: vec!["src/**".into()], run_dir: Some("/w/harnix/runs/r".into()), ..Default::default() });
        assert_eq!(start_params(&some, &session_ref("main/p"), &[])["writes"], json!(["src/**", "/w/harnix/runs/r"]));
        let unset = AgentSpec::new("r", "main/p", "flow:r/s/t@x", "go");
        assert!(start_params(&unset, &session_ref("main/p"), &[]).get("writes").is_none());
    }

    /// The engine's tasks, as the runner knows a sub-agent: those under a tag, oldest first, and
    /// only those started for a flow task among the frames.
    #[test]
    fn a_sub_agent_is_found_again_by_its_tag() {
        let tasks = json!({"active": true, "tasks": [
            {"task_id": "k1", "kind": "agent", "status": "failed", "started_ms": 10, "error": "boom",
             "detail": {"agent_session_id": "side-1", "tag": "flow:r/s/t@tok"}},
            {"task_id": "k2", "kind": "agent", "status": "done", "started_ms": 20,
             "usage": {"input_tokens": 5, "output_tokens": 2, "cache_creation_input_tokens": 1},
             "structured_output": {"n": 1}, "detail": {"agent_session_id": "side-2", "tag": "flow:r/s/t@tok", "model": "flash"}},
            {"task_id": "k3", "kind": "agent", "status": "running", "started_ms": 30,
             "detail": {"agent_session_id": "side-3", "tag": "flow:r/s/t@other"}},
            {"task_id": "k4", "kind": "shell", "status": "running", "started_ms": 40, "detail": {"command": "ls"}},
        ]});
        let found = tagged_tasks(&tasks, "flow:r/s/t@tok", "main");
        assert_eq!(found.iter().map(|t| t.task.as_str()).collect::<Vec<_>>(), ["k1", "k2"], "oldest first");
        let t = found.last().unwrap();
        assert_eq!((t.task.as_str(), t.status, t.agent.as_deref()), ("k2", AgentStatus::Done, Some("main/side-2")));
        assert_eq!(t.tag.as_deref(), Some("flow:r/s/t@tok"));
        assert_eq!(t.output, Some(json!({"n": 1})));
        let u = t.usage.clone().unwrap();
        assert_eq!((u.input_tokens, u.cache_creation_input_tokens, u.output_tokens), (5, 1, 2));
        assert_eq!(u.by_model.get("flash").map(|k| (k.input_tokens, k.output_tokens)), Some((5, 2)), "on the model it went to");
        assert!(tagged_tasks(&tasks, "flow:r/s/t@gone", "main").is_empty());
        let failed = agent_task_of(&tasks["tasks"][0], "main").unwrap();
        assert_eq!((failed.status, failed.error.as_deref()), (AgentStatus::Failed, Some("boom")));
        // Another's sub-agent, or no sub-agent at all, is not the flow's.
        let theirs = json!({"task_id": "k", "kind": "agent", "status": "running", "detail": {"tag": "notes:x"}});
        assert!(agent_task_of(&theirs, "main").is_none());
        assert!(agent_task_of(&tasks["tasks"][3], "main").is_none());
        let waiting = json!({"task_id": "k", "kind": "agent", "status": "waiting", "detail": {"tag": "flow:r/s/t@x"}});
        assert_eq!(agent_task_of(&waiting, "main").unwrap().status, AgentStatus::Waiting);
    }

    /// The frames of a sub-agent started for a flow task, on its parent's tap: what becomes of it
    /// as its task's, its questions (marked with its session) as its own, its calls under its name,
    /// and no start or end of its own beside its task's.
    #[test]
    fn a_flow_sub_agents_frames_are_its_tasks() {
        let agents = FlowAgents::default();
        let mut t = Translator::new("main".into()).with_agents(agents.clone());
        let ev = |turn: &str, event: Value| json!({"method": "harnix.event", "params": {"turn_id": turn, "seq": 1, "event": event}});
        let task = |status: &str| json!({"task_id": "k1", "kind": "agent", "status": status, "started_ms": 1,
            "detail": {"agent_session_id": "side", "tag": "flow:r/s/t@tok"}});
        let mut started = AgentTask::new("k1", AgentStatus::Running);
        started.tag = Some("flow:r/s/t@tok".into());
        started.agent = Some("main/side".into());
        assert_eq!(t.translate(&ev("", json!({"kind": "task_started", "task": task("running")}))), [Frame::AgentTask(started.clone())]);
        assert!(lock(&agents).contains("main/side"));
        // Its question, on the parent, with no turn.
        let prompt = json!({"kind": "prompt", "prompt_type": "permission", "prompt_id": "p1", "tool_name": "Write",
            "message": "Allow Write to /p/a.md?", "paths": ["/p/a.md"], "task_id": "k1", "agent_session_id": "side", "tool_use_id": "c1"});
        assert_eq!(
            t.translate(&ev("", prompt)),
            [Frame::AgentAsked { task: Some("k1".into()), agent: Some("main/side".into()), ask: "p1".into(), call: Some("c1".into()), tool: "Write".into(), paths: vec!["/p/a.md".into()] }]
        );
        // Another sub-agent's (one the model's Agent tool started) is the turn's, as before.
        let theirs = json!({"kind": "prompt", "prompt_type": "permission", "prompt_id": "p2", "tool_name": "Bash", "message": "Allow Bash?", "task_id": "k7", "agent_session_id": "model-1"});
        assert_eq!(
            t.translate(&ev("t1", theirs)),
            [Frame::Asked { turn: "t1".into(), ask: "p2".into(), call: None, tool: "Bash".into(), paths: vec![], agent: None }]
        );
        // Its progress: its calls under its name, no start or end of its own.
        let sub = |event: Value| json!({"kind": "subagent_progress", "agent_session_id": "side", "task_id": "k1", "parent_tool_use_id": null, "event": event});
        assert_eq!(
            t.translate(&ev("", sub(json!({"kind": "tool_use", "id": "c1", "name": "Write", "input": {"file_path": "a.md"}})))),
            [Frame::ToolCall { turn: "".into(), call: "c1".into(), tool: "Write".into(), input: json!({"file_path": "a.md"}), agent: Some("main/side".into()) }]
        );
        assert!(t.translate(&ev("", sub(json!({"kind": "turn_complete", "stop_reason": "end_turn"})))).is_empty());
        // Waiting, then over: its output and usage, and it is no longer the flow's to know.
        assert!(matches!(&t.translate(&ev("", json!({"kind": "task_updated", "task": task("waiting")})))[..], [Frame::AgentTask(a)] if a.status == AgentStatus::Waiting));
        let mut done = task("done");
        done["structured_output"] = json!({"ok": true});
        done["usage"] = json!({"input_tokens": 3, "output_tokens": 2});
        let [Frame::AgentTask(over)] = &t.translate(&ev("", json!({"kind": "task_finished", "task": done})))[..] else { panic!() };
        assert_eq!((over.status, over.output.clone()), (AgentStatus::Done, Some(json!({"ok": true}))));
        assert_eq!(over.usage.as_ref().map(|u| (u.input_tokens, u.output_tokens)), Some((3, 2)));
        assert!(!lock(&agents).contains("main/side"));
        // Tasks that are not a flow task's sub-agent say nothing.
        let shell = json!({"kind": "task_started", "task": {"task_id": "k9", "kind": "shell", "status": "running"}});
        assert!(t.translate(&ev("", shell)).is_empty());
        let theirs = json!({"kind": "task_started", "task": {"task_id": "k8", "kind": "agent", "status": "running", "detail": {"tag": "notes:1"}}});
        assert!(t.translate(&ev("", theirs)).is_empty());
    }

    /// A sub-agent the main Agent started with its `Agent` tool is found by the description it was
    /// given — the whole of it, or set off from other words — and never by a longer task's.
    #[test]
    fn the_main_agents_own_sub_agent_is_found_by_its_description() {
        let task = |id: &str, started: u64, description: &str, status: &str| {
            json!({"task_id": id, "kind": "agent", "status": status, "started_ms": started,
                "detail": {"agent_type": "general-purpose", "description": description, "agent_session_id": format!("side-{id}"), "model": "opus"}})
        };
        let tasks = json!({"tasks": [
            task("a2", 20, "flow:r/check/t", "done"),
            task("a1", 10, "flow:r/check/t: review the diff", "failed"),
            task("b", 30, "flow:r/check/t2", "running"),
            task("c", 40, "review flow:r/check/t", "running"),
            {"task_id": "h", "kind": "agent", "status": "running", "started_ms": 50,
             "detail": {"description": "flow:r/check/t", "tag": "flow:r/check/t@tok", "agent_session_id": "side-h"}},
        ]});
        let found = tagged_tasks(&tasks, "flow:r/check/t", "main");
        assert_eq!(found.iter().map(|t| t.task.as_str()).collect::<Vec<_>>(), ["a1", "a2", "c"]);
        assert_eq!(found[1].agent.as_deref(), Some("main/side-a2"));
        assert_eq!(found[1].tag, None);
        assert!(tagged_tasks(&tasks, "flow:r/never/t", "main").is_empty(), "a description never given finds nothing");
    }

    #[test]
    fn what_the_hub_says_of_a_session_is_read() {
        let info = info_of(&json!({"project_root": "/p", "turn_state": "running"}));
        assert_eq!(info, SessionInfo { project_root: Some("/p".into()), turn_running: true });
        assert_eq!(info_of(&json!({"turn_state": "idle"})), SessionInfo::default());
    }
}
