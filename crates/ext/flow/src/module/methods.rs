//! `flow.*`: what a device may do. Packages can opt into individual run operations; the actor
//! recorded is `{kind: "device", id: <the device>}` — but for a person's own decisions (confirming,
//! rejecting, forcing, releasing), recorded as the person every device of this process is
//! (`{kind: "person", id: <owner>}`, `authorize.rs`) so that one person's devices are one vote —
//! and the application's authorizer has the last word on each change.
//!
//! A run whose id starts `dry-` is a dry run's: `get`, `history` and every action on
//! a run reach the sandbox for it, and what the action produced is queued there, not carried
//! out. Writing flows (`save`, `delete`, `part.save`, `part.delete`) needs writable packs.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;

use harnix_ext::{Access, Call, Registrar, RpcError, Subject};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

use super::publish;
use super::state::Shared;
use super::{rpc_error, worktree_error};
use crate::dryrun::{is_dry, StartIn as DryStartIn};
use crate::kernel::def::definition_schema;
use crate::kernel::engine::{CreateIn, Engine};
use crate::kernel::host::Packs;
use crate::kernel::protocol;
use crate::kernel::run::{run_schema, Actor, RunQuery, Trigger, WorktreeEnd};
use crate::wire::{StartParams, StartTrigger, StartedFrom};
use crate::kernel::validate::validate;
use crate::kernel::FlowError;

pub(super) fn device(cx: &Call) -> Actor {
    Actor::device(cx.device().unwrap_or("unknown"))
}

/// Whoever calls, as a run records it: the device, or an extension or the kernel acting as itself.
fn caller(cx: &Call) -> Actor {
    match cx.subject() {
        Subject::Extension { id } => Actor::new("extension", id.to_string()),
        Subject::Kernel => Actor::new("kernel", "harnix"),
        _ => device(cx),
    }
}

/// How a start came about, as the run will hold it. Started by hand is by the caller, whatever
/// the params say; only the kernel and extensions (a scheduler) may say a schedule started it.
fn start_trigger(device: bool, given: Option<StartTrigger>, by: &Actor) -> Result<Trigger, RpcError> {
    match given {
        None | Some(StartTrigger::Manual {}) => Ok(Trigger::manual(by.clone())),
        Some(StartTrigger::Schedule { .. }) if device => Err(RpcError::refused(
            "a device starts a run by hand: only the kernel and extensions start one on a schedule",
        )),
        Some(StartTrigger::Schedule { schedule, fire_at }) => Ok(Trigger::Schedule { schedule, fire_at }),
    }
}

/// A start's project: an existing absolute directory, as given. The same holds for every caller,
/// as for a session's project: a person may open a session in any directory they name, so a task
/// too (`docs/glossary.md`, «项目任务»).
fn project_dir(root: Option<String>) -> Result<Option<String>, RpcError> {
    let Some(root) = root.map(|r| r.trim().to_string()).filter(|r| !r.is_empty()) else {
        return Ok(None);
    };
    if !std::path::Path::new(&root).is_absolute() {
        return Err(RpcError::invalid_params(format!("project_root {root:?} is not an absolute path")));
    }
    match std::fs::metadata(&root) {
        Ok(m) if m.is_dir() => Ok(Some(root)),
        _ => Err(RpcError::invalid_params(format!("project_root {root:?} is not an existing directory"))),
    }
}

/// A start's `shown_in`: a space id as the hub spells them, trimmed; whether the application
/// has such a space the hub says when the main session is exposed, and a start that names none
/// shows the session nowhere else.
fn shown_in(space: Option<String>) -> Result<Option<String>, RpcError> {
    let Some(space) = space.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let well_formed = space.len() <= 64 && space.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !well_formed {
        return Err(RpcError::invalid_params(format!("shown_in {space:?} is not a space id")));
    }
    Ok(Some(space))
}

/// A start's `from_session`: a session id and a space id, both given; the space is the one the
/// card is written claiming, so the hub refuses it for a conversation of another.
fn started_from(from: Option<StartedFrom>) -> Result<Option<StartedFrom>, RpcError> {
    let Some(from) = from else {
        return Ok(None);
    };
    let session_id = from.session_id.trim().to_string();
    if session_id.is_empty() {
        return Err(RpcError::invalid_params("from_session names no session_id"));
    }
    let space = shown_in(Some(from.space))?.ok_or_else(|| RpcError::invalid_params("from_session names no space"))?;
    let instance = from.instance.map(|i| i.trim().to_string()).filter(|i| !i.is_empty());
    Ok(Some(StartedFrom { instance, session_id, space }))
}

#[derive(Deserialize)]
struct RunIn {
    run: String,
}

/// `flow.runOf`'s params: a session by its full name.
#[derive(Deserialize)]
struct SessionIn {
    #[serde(default = "main_instance")]
    instance: String,
    session_id: String,
}

fn main_instance() -> String {
    harnix_ext::MAIN_INSTANCE.to_string()
}

#[derive(Deserialize)]
struct ProjectIn {
    project_root: String,
}

#[derive(Deserialize)]
struct NameIn {
    name: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SchemaIn {
    of: Option<String>,
}

#[derive(Deserialize)]
struct YamlIn {
    yaml: String,
}

#[derive(Deserialize)]
struct PartIn {
    kind: crate::PartKind,
    name: String,
    #[serde(default)]
    text: String,
}

#[derive(Deserialize)]
struct KindIn {
    kind: crate::PartKind,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct GuideIn {
    lang: Option<String>,
    topic: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct FlowSessionIn {
    flow: Option<String>,
}

#[derive(Deserialize)]
struct FocusIn {
    instance: String,
    session_id: String,
    #[serde(default)]
    flow: Option<String>,
    /// The project the conversation works in from now on; `""` takes it out of one.
    #[serde(default)]
    project: Option<String>,
}

#[derive(Deserialize)]
struct DefIn {
    name: String,
    /// Read as a task of this project would: the project's own over the rest.
    #[serde(default)]
    project: Option<String>,
}

#[derive(Deserialize)]
struct RetryIn {
    run: String,
    station: String,
    /// Absent: the station's gates that did not pass, run again.
    #[serde(default)]
    task: Option<String>,
}

#[derive(Deserialize)]
struct SwitchIn {
    run: String,
    to: String,
    reason: String,
    #[serde(default)]
    inputs: Option<Value>,
}

#[derive(Deserialize)]
struct GotoIn {
    run: String,
    station: String,
    #[serde(default)]
    reason: Option<String>,
    /// Say what would be done, and do nothing.
    #[serde(default)]
    dry: bool,
}

#[derive(Deserialize)]
struct ProposalIn {
    run: String,
    id: String,
    /// Accepting: the reason the rework or the cancel is recorded with; the proposal's own when absent.
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Deserialize)]
struct ClaimIn {
    run: String,
    station: String,
    task: String,
    #[serde(default)]
    lease_ms: Option<u64>,
}

#[derive(Deserialize)]
struct HeartbeatIn {
    run: String,
    station: String,
    task: String,
    token: String,
    #[serde(default)]
    lease_ms: Option<u64>,
}

#[derive(Deserialize)]
struct SubmitIn {
    run: String,
    station: String,
    task: String,
    token: String,
    output: Value,
}

#[derive(Deserialize)]
struct FailIn {
    run: String,
    station: String,
    task: String,
    token: String,
    error: String,
}

#[derive(Deserialize)]
struct ConfirmIn {
    run: String,
    station: String,
    pass: bool,
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Deserialize)]
struct ReasonIn {
    run: String,
    station: String,
    reason: String,
}

/// An older session `proposal` entry, whose acceptance is looked up.
#[derive(Deserialize, Clone)]
struct ProposalRef {
    instance: String,
    session_id: String,
    entry: String,
}

#[derive(Deserialize)]
struct ReworkIn {
    run: String,
    to: String,
    #[serde(default)]
    tasks: Option<Vec<String>>,
    reason: String,
}

#[derive(Deserialize)]
struct StationIn {
    run: String,
    station: String,
}

#[derive(Deserialize)]
struct CancelIn {
    run: String,
    reason: String,
}

/// The lease an external claimant gets when it names none: five minutes.
const CLAIM_MS: u64 = 5 * 60 * 1000;

pub(super) type Answer = Result<Value, RpcError>;

/// Declare `name` for devices with a handler given the shared state and the packs.
pub(super) fn method<C, P, F, Fut>(
    m: &mut Registrar<'_, C>,
    sh: &Arc<Shared>,
    packs: &Arc<dyn Packs>,
    name: &str,
    describe: &str,
    f: F,
) where
    P: DeserializeOwned + Send + 'static,
    F: Fn(Arc<Shared>, Arc<dyn Packs>, Call, P) -> Fut + Send + Sync + Copy + 'static,
    Fut: Future<Output = Answer> + Send + 'static,
{
    let access = match name {
        "list" | "history" | "cancel" | "schema" | "validate" => Access::device().with_extensions(),
        _ => Access::device(),
    };
    method_for(m, sh, packs, name, access, describe, f);
}

/// [`method`], open as `access` says.
fn method_for<C, P, F, Fut>(
    m: &mut Registrar<'_, C>,
    sh: &Arc<Shared>,
    packs: &Arc<dyn Packs>,
    name: &str,
    access: Access,
    describe: &str,
    f: F,
) where
    P: DeserializeOwned + Send + 'static,
    F: Fn(Arc<Shared>, Arc<dyn Packs>, Call, P) -> Fut + Send + Sync + Copy + 'static,
    Fut: Future<Output = Answer> + Send + 'static,
{
    let sh = sh.clone();
    let packs = packs.clone();
    m.method(name)
        .access(access)
        .describe(describe)
        .handler(move |cx: Call, p: P| {
            let (sh, packs) = (sh.clone(), packs.clone());
            async move {
                // Plugins come and go while this runs: what a method reads is what is installed now.
                sh.refresh_plugins().await;
                f(sh, packs, cx, p).await
            }
        });
}

/// Only the scheduler may start a scheduled run. A package owns its manual runs.
const SCHEDULER: &str = "schedule";

fn extension_owner(cx: &Call) -> Option<Trigger> {
    cx.subject().extension_id().map(|_| Trigger::manual(caller(cx)))
}

async fn own_run(sh: &Arc<Shared>, cx: &Call, run: &str, scheduler: bool) -> Result<(), RpcError> {
    if scheduler && cx.subject().extension_id().is_some_and(|id| id.as_str() == SCHEDULER) {
        return Ok(());
    }
    if let Some(owner) = extension_owner(cx) {
        if is_dry(run) || !engine(sh)?.record(run).await.is_ok_and(|r| r.trigger == owner) {
            return Err(RpcError::refused("extensions may access only their own runs"));
        }
    }
    Ok(())
}

/// Run a change, carry out what it produced (a dry run's: queue it in the sandbox), answer its
/// value.
pub(super) async fn change(sh: &Arc<Shared>, run: Option<&str>, r: crate::Result<crate::Outcome>) -> Answer {
    let o = r.map_err(rpc_error)?;
    let value = o.value.clone();
    match run {
        Some(run) if in_sandbox(sh, run).await => {
            sh.sandbox()?.absorb(run, o).await.map_err(rpc_error)?;
            publish::publish_dry(sh, Some(run)).await;
        }
        _ => match run {
            Some(run) => sh.runner()?.apply_for(run, o).await,
            None => sh.runner()?.apply(o).await,
        },
    }
    Ok(value)
}

/// Whether `run` is a dry run the sandbox holds: only then does a call go there. (No flow may
/// be named `dry-…`, so a real run's id never looks like one; this does not rely on it.)
pub(super) async fn in_sandbox(sh: &Shared, run: &str) -> bool {
    match (is_dry(run), sh.sandbox()) {
        (true, Ok(sandbox)) => sandbox.holds(run).await,
        _ => false,
    }
}

pub(super) fn engine(sh: &Shared) -> Result<Arc<Engine>, RpcError> {
    sh.engine()
}

/// The engine `run` is in: the sandbox's for a dry run, the module's otherwise.
pub(super) async fn engine_of(sh: &Shared, run: &str) -> Result<Arc<Engine>, RpcError> {
    if in_sandbox(sh, run).await {
        sh.sandbox()?.engine_for(run).await.map_err(rpc_error)
    } else {
        engine(sh)
    }
}

/// After the packs changed: the `defs` topic, and the focus of conversations on a flow that is
/// gone.
async fn packs_changed(sh: &Arc<Shared>, flow: Option<&str>) {
    publish::publish_defs(sh).await;
    if let (Some(flow), Ok(engine)) = (flow, sh.engine()) {
        let gone = engine.packs().flow(flow).is_none();
        // A flow that is gone has no conversation any more (the session stays, as history).
        if gone {
            sh.set_flow_session(flow, None);
        }
        for (i, s) in sh.focused_on(flow) {
            if gone {
                sh.set_focus(&i, &s, None);
            }
            publish::publish_focus(sh, &i, &s).await;
        }
    }
}

/// The conversation of `flow` (`""`: the general one): the one recorded while it still exists,
/// else a new `flow-author` session in the flow space, named after the flow.
pub(crate) async fn flow_session(
    sh: &Arc<Shared>,
    packs: &Arc<dyn Packs>,
    flow: &str,
) -> Result<harnix_ext::SessionRef, RpcError> {
    let cx = sh
        .cx
        .get()
        .ok_or_else(|| RpcError::new(harnix_ext::codes::INSTANCE_UNAVAILABLE, "the flow module has not started"))?;
    let _one = sh.making_session.lock().await;
    if let Some(name) = sh.flow_session(flow) {
        let s = super::session_ref(&name);
        if cx.sessions().open(&s.instance, &s.session_id).await.is_ok() {
            return Ok(s);
        }
    }
    let s = cx
        .sessions()
        .create(super::spec_with(
            harnix_ext::SessionSpec::new()
                .space(&sh.cfg.space)
                .instance(super::FLOW_INSTANCE)
                .scene(super::AUTHOR_SCENE),
            sh.cfg.conversation_recording.as_ref().and_then(|f| f(flow)),
            |s, v| s.recording(&v),
        ))
        .await?;
    sh.set_flow_session(flow, Some(super::session_name(&s)));
    let name = if flow.is_empty() {
        GENERAL_TITLE.to_string()
    } else {
        let title = packs.flow(flow).map(|(d, _)| d.title).unwrap_or_default();
        format!("{FLOW_TITLE}{}", if title.is_empty() { flow.to_string() } else { format!("{title} ({flow})") })
    };
    let _ = cx
        .call(
            "engine.session.rename",
            json!({"instance": s.instance, "session_id": s.session_id, "name": name}),
        )
        .await;
    publish::publish_focus(sh, &s.instance, &s.session_id).await;
    Ok(s)
}

/// The entry a conversation a task was started from gets (`flow.start`'s `from_session`): the
/// card linking to the task, drawn by the interface; the conversation does not become the task.
pub(crate) const TASK_STARTED: &str = "task_started";

/// What that card says: the run, its flow (and the flow's title), the run's title and subject,
/// and its project.
pub(crate) fn task_card(rec: &crate::RunRecord) -> Value {
    json!({
        "run": rec.id,
        "flow": rec.flow,
        "flow_title": rec.def.title,
        "title": rec.title,
        "subject": rec.subject,
        "project_root": rec.project_root,
    })
}

/// Write the card into the conversation `run` was started from, claiming the space it belongs
/// to: the hub refuses a conversation of another space. The run is started either way; a card
/// that cannot be written is logged.
async fn link_from(sh: &Shared, engine: &Engine, from: &StartedFrom, run: &str) {
    let Some(cx) = sh.cx.get() else { return };
    let rec = match engine.record(run).await {
        Ok(rec) => rec,
        Err(e) => {
            tracing::warn!(run, error = %e, "no card for a run whose record cannot be read");
            return;
        }
    };
    let instance = from.instance.as_deref().unwrap_or(harnix_ext::MAIN_INSTANCE);
    let session = harnix_ext::SessionRef::new(instance, from.session_id.as_str());
    let written = cx
        .sessions()
        .in_space(&from.space)
        .append_entry(&session, harnix_ext::Entry::new(TASK_STARTED, task_card(&rec)))
        .await;
    if let Err(e) = written {
        tracing::warn!(run, session = %from.session_id, space = %from.space, error = %e.message, "the conversation a task was started from has no card");
    }
}

/// A run's sub-agents as the runner noted them, in the rows `flow.sessions` has always answered
/// with: the session split into its instance and id.
fn agent_rows(agents: Vec<Value>) -> Vec<Value> {
    agents
        .into_iter()
        .map(|a| {
            let r = super::session_ref(a.get("agent").and_then(Value::as_str).unwrap_or_default());
            json!({
                "agent_session_id": r.session_id, "instance": r.instance,
                "agent_type": a.get("agent_type"), "tool_use_id": a.get("call"),
                "description": a.get("description"), "flow": a.get("flow"), "status": a.get("status"),
            })
        })
        .collect()
}

/// [`run_sessions`]' answer for one run.
async fn run_sessions(cx: &Call, rec: &crate::RunRecord) -> Answer {
    let own: Vec<Value> = rec
        .def
        .stations
        .iter()
        .filter_map(|d| rec.stations.get(&d.id).map(|s| (d, s)))
        .flat_map(|(d, s)| {
            s.tasks
                .iter()
                .filter(|t| t.session.is_some() && Some(t.session.as_deref()) != Some(rec.main_session()))
                .map(|t| {
                    let r = super::session_ref(t.session.as_deref().unwrap_or_default());
                    json!({"station": d.id, "task": t.id, "session": {"instance": r.instance, "session_id": r.session_id}})
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let Some(main) = rec.main_session().map(super::session_ref) else {
        return Ok(json!({"main": null, "own": own, "tasks": [], "tasks_active": false, "sidechains": []}));
    };
    let module = cx.ext();
    let target = json!({"instance": main.instance, "session_id": main.session_id});
    let listed = module.call("engine.session.tasks", target.clone()).await;

    if let Err(e) = &listed {
        tracing::warn!(run = rec.id, error = %e.message, "a main session's tasks not listed");
    }
    // The engine lists a session's sub-agents only while it is in memory (`engine.session.tasks`'s
    // `active`): once it has let the main session go, the run's own `agents` are what remains.
    let tasks_active = listed.as_ref().ok().and_then(|v| v.get("active")).and_then(Value::as_bool).unwrap_or(false);
    let tasks: Vec<Value> = listed
        .ok()
        .and_then(|v| v.get("tasks").and_then(Value::as_array).cloned())
        .unwrap_or_default()
        .into_iter()
        .map(|mut t| {
            // A sub-agent a flow task asked for is named by its tag (`agent_tag`).
            let tag = t.pointer("/detail/description").and_then(Value::as_str).unwrap_or("");
            let flow_task = tag
                .strip_prefix(&format!("flow:{}/", rec.id))
                .and_then(|r| r.split_once('/'))
                .map(|(st, task)| json!({"station": st, "task": task}));
            if let (Some(obj), Some(ft)) = (t.as_object_mut(), flow_task) {
                obj.insert("flow".into(), ft);
            }
            t
        })
        .collect();
    let side = module
        .call(
            "engine.session.list",
            json!({"instance": main.instance, "parent_session_id": main.session_id}),
        )
        .await;

    let sidechains: Vec<Value> = side
        .ok()
        .and_then(|v| match v {
            Value::Array(a) => Some(a),
            Value::Object(o) => o.get("sessions").and_then(Value::as_array).cloned(),
            _ => None,
        })
        .unwrap_or_default()
        .into_iter()
        .map(|mut row| {
            if let Some(o) = row.as_object_mut() {
                o.insert("instance".into(), json!(main.instance));
            }
            row
        })
        .collect();
    Ok(json!({
        "main": {"instance": main.instance, "session_id": main.session_id},
        "own": own, "tasks": tasks, "tasks_active": tasks_active, "sidechains": sidechains,
    }))
}

/// The name of the general conversation, and the start of a flow's conversation's name.
pub const GENERAL_TITLE: &str = "Flows · general";
pub const FLOW_TITLE: &str = "Flow · ";

pub(super) fn to_value(v: impl serde::Serialize) -> Answer {
    serde_json::to_value(v)
        .map_err(|e| RpcError::new(harnix_ext::codes::INTERNAL_ERROR, e.to_string()))
}

pub(crate) fn register<C>(m: &mut Registrar<'_, C>, sh: &Arc<Shared>, packs: &Arc<dyn Packs>) {
    method_for(
        m, sh, packs, "inboxBinding",
        Access::only(harnix_ext::ExtId::native("packages").expect("native packages")),
        "verify a pending item's run owner, project and liveness",
        |sh, _, _, p: RunIn| async move {
            let r = engine(&sh)?.record(&p.run).await.map_err(rpc_error)?;
            let active = r.is_active();
            let Trigger::Manual { by } = r.trigger else { return Ok(json!(null)); };
            if by.kind != "extension" || !active { return Ok(json!(null)); }
            Ok(json!({"owner":by.id, "project_root":r.project_root}))
        },
    );
    // ── reads ────────────────────────────────────────────────────────────────
    method(
        m,
        sh,
        packs,
        "list",
        "runs, newest first: {flow?, status?, subject?, parent?, project?, ended_before?, deleting?, limit?}; project: the runs of that project (its tasks); ended_before: ended (finished or cancelled) before this epoch-ms instant; deleting: only the runs whose deletion did not finish, instead of the others",
        |sh, _, cx, mut q: RunQuery| async move {
            let owner = extension_owner(&cx);
            let limit = owner.as_ref().and_then(|_| q.limit.take());
            let mut rows = engine(&sh)?.list(q).await.map_err(rpc_error)?;
            if let Some(owner) = owner {
                rows.retain(|row| row.trigger == owner);
                if let Some(n) = limit { rows.truncate(n); }
            }
            to_value(rows)
        },
    );
    method_for(
        m,
        sh,
        packs,
        "get",
        Access::device().with_extensions(),
        "a run with its pinned definition and what each open station lacks (a dry run's session tasks carry `preview`): {run}",
        |sh, _, cx, p: RunIn| async move {
            own_run(&sh, &cx, &p.run, true).await?;
            if in_sandbox(&sh, &p.run).await {
                return sh.sandbox()?.get(&p.run).await.map_err(rpc_error);
            }
            to_value(engine(&sh)?.get(&p.run).await.map_err(rpc_error)?)
        },
    );
    method(
        m,
        sh,
        packs,
        "history",
        "a run's history, oldest first: {run}",
        |sh, _, cx, p: RunIn| async move {
            own_run(&sh, &cx, &p.run, false).await?;
            to_value(
                engine_of(&sh, &p.run)
                    .await?
                    .history(&p.run)
                    .await
                    .map_err(rpc_error)?,
            )
        },
    );
    method(
        m,
        sh,
        packs,
        "defs",
        "the flows on offer, as the `defs` topic has them: [{name, title, description?, digest, origin, source?, bundle?, valid, reason?, inputs}]; source: the plugin of a plugin's flow (origin plugin) or of the one an override is over; bundle: the bundle it is a flow of; inputs: a JSON Schema of what a run is started with. {project?}: the flows a task of that project may run, the project's own (origin project, <project>/.harnix/flows/) over the rest; while the project is not trusted its own are listed unread, valid false, reason untrusted",
        |sh, packs, _, p: Value| async move {
            let project = p.get("project").and_then(Value::as_str).filter(|r| !r.trim().is_empty());
            match project {
                Some(root) => to_value(publish::defs_list(sh.packs_in(Some(root)).await?.as_ref())),
                None => to_value(publish::defs_list(packs.as_ref())),
            }
        },
    );
    method(
        m,
        sh,
        packs,
        "def",
        "one flow: {name, project?} → {def, yaml, digest, origin, source?, valid, problems, writable, skills: {name: body}, protocol: {station: text}, one_approver: whether one confirmation by the user passes a confirm exit}; project: as a task of that project reads it",
        |sh, packs, _, p: DefIn| async move {
            let packs = match p.project.as_deref() {
                Some(root) if !root.trim().is_empty() => sh.packs_in(Some(root)).await?,
                _ => packs,
            };
            crate::runner::withheld(packs.as_ref(), &p.name).map_err(rpc_error)?;
            def_info(&*engine(&sh)?, packs.as_ref(), &p.name)
        },
    );
    method(
        m,
        sh,
        packs,
        "schema",
        "the JSON Schema of a definition (of: definition) or a run record (of: run)",
        |_, _, _, p: SchemaIn| async move {
            match p.of.as_deref().unwrap_or("definition") {
                "definition" | "def" | "flow" => Ok(definition_schema()),
                "run" => Ok(run_schema()),
                other => Err(RpcError::invalid_params(format!(
                    "no schema of {other}: definition or run"
                ))),
            }
        },
    );
    method(
        m,
        sh,
        packs,
        "catalog",
        "the names definitions may use: {scenes, steps, checks, tools, command_gates, templates, instances, spaces, models, guarded, parts: {kind: [name]}, writable, events}; steps and checks: the application's and its plugins'; events: every kind a hook's `on` may name",
        |_, packs, _, _: Value| async move {
            let mut v = crate::author::catalog_json(packs.as_ref());
            v["writable"] = json!(packs.writable());
            v["events"] = json!(crate::EVENT_KINDS);
            Ok(v)
        },
    );
    method(
        m,
        sh,
        packs,
        "validate",
        "every structural problem of a definition text: [{station?, message}]",
        |sh, _, _, p: YamlIn| async move { to_value(engine(&sh)?.validate(&p.yaml).await) },
    );

    // ── writing flows ────────────────────────────────────────────────────────
    method(
        m,
        sh,
        packs,
        "save",
        "save a definition in the writable packs, once it validates: {yaml} → {name, digest, origin}",
        |sh, _, cx, p: YamlIn| async move {
            let v = engine(&sh)?.save_flow(&p.yaml, device(&cx)).await.map_err(rpc_error)?;
            packs_changed(&sh, v["name"].as_str()).await;
            Ok(v)
        },
    );
    method(
        m,
        sh,
        packs,
        "delete",
        "delete a saved flow (an override: the built-in one is back): {name} → {name, origin}",
        |sh, _, cx, p: NameIn| async move {
            let v = engine(&sh)?
                .delete_flow(&p.name, device(&cx))
                .await
                .map_err(rpc_error)?;
            packs_changed(&sh, Some(&p.name)).await;
            Ok(v)
        },
    );
    // ── the other parts of a pack (xops-04) ─────────────────────────────────
    method(
        m,
        sh,
        packs,
        "parts",
        "the parts of a kind on offer: {kind: skill|rule|policy|gate|hook} → [{name, title, description, origin, source?, flows}] (flows: the flows that use it)",
        |_, packs, _, p: KindIn| async move { Ok(Value::Array(parts_list(packs.as_ref(), p.kind))) },
    );
    method(
        m,
        sh,
        packs,
        "part",
        "one part: {kind, name} → {kind, name, text, digest, origin, source?, title, description, parsed?, problems, flows}",
        |_, packs, _, p: PartIn| async move { part_info(packs.as_ref(), p.kind, &p.name) },
    );
    method(
        m,
        sh,
        packs,
        "part.save",
        "save a part in the writable packs, once it is sound: {kind, name, text} → {kind, name, digest, origin, broken: [{flow, problems}]}",
        |sh, _, cx, p: PartIn| async move {
            let v = engine(&sh)?
                .save_part(p.kind, &p.name, &p.text, device(&cx))
                .await
                .map_err(rpc_error)?;
            packs_changed(&sh, None).await;
            Ok(v)
        },
    );
    method(
        m,
        sh,
        packs,
        "part.delete",
        "delete a saved part (an override: the built-in one is back): {kind, name} → {kind, name, origin, broken}",
        |sh, _, cx, p: PartIn| async move {
            let v = engine(&sh)?
                .delete_part(p.kind, &p.name, device(&cx))
                .await
                .map_err(rpc_error)?;
            packs_changed(&sh, None).await;
            Ok(v)
        },
    );
    method(
        m,
        sh,
        packs,
        "hooks",
        "the hooks of the pack, each with its last delivery: [{name, title, description, on, flows, kind, action, signed, last: {at, event, run, status, code?, error?, tries} | null}]",
        |sh, _, _, _: Value| async move { Ok(Value::Array(sh.runner()?.hook_status())) },
    );
    method(
        m,
        sh,
        packs,
        "focus",
        "the flow a conversation works on (the panel's selection): {instance, session_id, flow | null, project?} → {flow, project}; the session must be a flow-author conversation; project: the project it works in from now on (its flows are read and saved in <project>/.harnix/flows/), \"\" for none",
        |sh, packs, cx, p: FocusIn| async move {
            // Only a conversation that can use it: an existing session in the flow-author scene.
            let session = cx
                .call(
                    "engine.session.get",
                    json!({"instance": p.instance, "session_id": p.session_id}),
                )
                .await
                .map_err(|e| {
                    RpcError::invalid_params(format!(
                        "no session {}/{}: {}",
                        p.instance, p.session_id, e.message
                    ))
                })?;
            // The engine names the scene it runs on; the hub, the scene layer it was created in.
            if session.get("scene_layer").and_then(Value::as_str) != Some(super::AUTHOR_SCENE) {
                return Err(RpcError::invalid_params(format!(
                    "session {}/{} is not a {} conversation",
                    p.instance,
                    p.session_id,
                    super::AUTHOR_SCENE
                )));
            }
            match p.project.as_deref().map(str::trim) {
                None => {}
                Some("") => sh.set_conversation_project(&p.instance, &p.session_id, None),
                Some(root) => {
                    let root = super::state::project_root(root).map_err(RpcError::invalid_params)?;
                    sh.set_conversation_project(&p.instance, &p.session_id, Some(root));
                }
            }
            let project = sh.conversation_project(&p.instance, &p.session_id);
            let packs = match &project {
                Some(root) => sh.packs_in(Some(root)).await?,
                None => packs,
            };
            let flow = p.flow.filter(|f| !f.is_empty());
            if let Some(f) = &flow {
                if packs.flow(f).is_none() {
                    return Err(rpc_error(FlowError::NotFound(format!("flow {f}"))));
                }
            }
            // A flow's own conversation works on that flow for good; the general one on none.
            if let Some(own) = sh.flow_of_session(&p.instance, &p.session_id) {
                let own = (!own.is_empty()).then_some(own);
                if own != flow {
                    return Err(RpcError::invalid_params(format!(
                        "session {}/{} is {}: its flow does not change",
                        p.instance,
                        p.session_id,
                        own.map_or("the general conversation".to_string(), |f| format!("flow {f}'s conversation")),
                    )));
                }
                return Ok(json!({"flow": own, "project": project}));
            }
            sh.set_focus(&p.instance, &p.session_id, flow.clone());
            publish::publish_focus(&sh, &p.instance, &p.session_id).await;
            Ok(json!({"flow": flow, "project": project}))
        },
    );

    method(
        m,
        sh,
        packs,
        "session",
        "a flow's conversation, made when it has none: {flow?} → {instance, session_id, flow}; no flow: the general one (new flows, help)",
        |sh, packs, _, p: FlowSessionIn| async move {
            let flow = p.flow.filter(|f| !f.is_empty()).unwrap_or_default();
            if !flow.is_empty() && packs.flow(&flow).is_none() {
                return Err(rpc_error(FlowError::NotFound(format!("flow {flow}"))));
            }
            let s = flow_session(&sh, &packs, &flow).await?;
            Ok(json!({"instance": s.instance, "session_id": s.session_id, "flow": (!flow.is_empty()).then_some(flow)}))
        },
    );
    method(
        m,
        sh,
        packs,
        "sessions",
        "a run's sessions: {run} → {main, own: [{station, task, session}], agents: [the main session's sub-agents as its events showed them: {agent_session_id, instance, agent_type, tool_use_id, description, flow: {station, task}?, status}], tasks: [the engine's tasks of the main session], tasks_active: whether the engine had the main session in memory to list them (when not, only its scheduled tasks are there), sidechains: [its sub-agents' sessions on disk]}",
        |sh, _, cx, p: RunIn| async move {
            if in_sandbox(&sh, &p.run).await {
                return Ok(json!({"main": null, "own": [], "tasks": [], "tasks_active": false, "sidechains": []}));
            }
            let mut rec = engine(&sh)?.record(&p.run).await.map_err(rpc_error)?;
            // Every run has its main session; one that has none (made where the module was not
            // running) is given it now.
            let rn = sh.runner()?;
            if rec.main_session().is_none() {
                if let Err(why) = rn.ensure_main(&p.run).await {
                    tracing::warn!(run = p.run, why, "no main session");
                }
                rec = engine(&sh)?.record(&p.run).await.map_err(rpc_error)?;
            }
            let mut v = run_sessions(&cx, &rec).await?;
            v["agents"] = json!(agent_rows(rn.agents_of(&p.run)));
            Ok(v)
        },
    );
    method(
        m,
        sh,
        packs,
        "guide",
        "the guide to flows, markdown: {lang?: en | zh-CN, topic?: gates | confirm | deliver} → {text, lang, topic?}; topic: one chapter whole; Harnix's own notes follow it",
        |sh, _, _, p: GuideIn| async move {
            let zh = p.lang.as_deref().is_some_and(|l| l.starts_with("zh"));
            let topic = p.topic.as_deref().filter(|t| !t.trim().is_empty());
            let text = match topic {
                None => if zh { crate::GUIDE_ZH } else { crate::GUIDE_EN },
                Some(t) => crate::guide_topic(t, zh).ok_or_else(|| {
                    RpcError::invalid_params(format!("no guide topic {t}: {}", crate::GUIDE_TOPICS.join(", ")))
                })?,
            };
            let notes = crate::author::AuthorHost::guide_notes(&*super::author::HarnixAuthorHost::new(sh), topic, zh);
            Ok(json!({
                "lang": if zh { "zh-CN" } else { "en" },
                "topic": topic,
                "text": match notes { Some(n) => format!("{text}\n\n{n}"), None => text.to_string() },
            }))
        },
    );
    method(
        m,
        sh,
        packs,
        "pause",
        "pause a run: what is in hand finishes, nothing new starts: {run}",
        |sh, _, cx, p: RunIn| async move {
            let r = engine_of(&sh, &p.run)
                .await?
                .pause(&p.run, device(&cx))
                .await;
            change(&sh, Some(&p.run), r).await
        },
    );
    method(
        m,
        sh,
        packs,
        "resume",
        "carry on with a paused run: {run}",
        |sh, _, cx, p: RunIn| async move {
            let r = engine_of(&sh, &p.run)
                .await?
                .resume(&p.run, device(&cx))
                .await;
            change(&sh, Some(&p.run), r).await
        },
    );

    // ── dry runs ─────────────────────────────────────────────────────────────
    method(
        m,
        sh,
        packs,
        "dry_run.start",
        "start a dry run, nothing outside the flow called: {flow | yaml, inputs?, mocks?, subject?, title?} → {run}",
        |sh, _, cx, p: DryStartIn| async move {
            let sandbox = sh.sandbox()?;
            let run = sandbox.start(p, device(&cx)).await.map_err(rpc_error)?;
            publish::publish_dry(&sh, Some(&run)).await;
            Ok(json!({"run": run}))
        },
    );
    method(
        m,
        sh,
        packs,
        "dry_run.step",
        "take a dry run's next work item: {run} → {run, steps, pending, status}",
        |sh, _, _, p: RunIn| async move {
            let progress = sh.sandbox()?.step(&p.run).await.map_err(rpc_error)?;
            publish::publish_dry(&sh, Some(&p.run)).await;
            to_value(progress)
        },
    );
    method(
        m,
        sh,
        packs,
        "dry_run.run",
        "take a dry run's work until it is over or waits for a person: {run} → {run, steps, pending, status}",
        |sh, _, _, p: RunIn| async move {
            let progress = sh.sandbox()?.run(&p.run).await.map_err(rpc_error)?;
            publish::publish_dry(&sh, Some(&p.run)).await;
            to_value(progress)
        },
    );
    method(
        m,
        sh,
        packs,
        "dry_run.list",
        "the dry runs kept, newest first: [{id, flow, status, created_at}]",
        |sh, _, _, _: Value| async move { to_value(sh.sandbox()?.list().await) },
    );

    // ── runs ─────────────────────────────────────────────────────────────────
    method_for(
        m,
        sh,
        packs,
        "start",
        Access::device().with_extensions(),
        "start a run: {flow, subject, inputs?, title?, project_root?, workspace?: project|worktree|scratch, output_dir?, trigger?: {kind: manual} | {kind: schedule, schedule, fire_at}, shown_in?, from_session?: {instance?, session_id, space}, pace?: auto|step, reason?} → {run, flow, routed, pace} | {run: null, triage: {bundle, skill, text, candidates: [{flow, title?, description?, inputs}]}}; flow may name a bundle: its start takes the first of its flows whose inputs accept these (routed says which and why), and when the inputs given cannot decide nothing starts and the answer is the bundle's triage — the skill to judge them by and the flows with what each takes — after which a start names the bundle again with the inputs judged and the reason, or one of the candidates; pace step holds every station for a person to release; with a project_root (an existing absolute directory) the run is a task of that project; output_dir (a template relative to the project, before the flow's and flows/${flow}-${date}${seq}) is made at start and must stay inside it; workspace (absent: the flow's, else project) worktree needs a git repository with a commit: the run works in a worktree of its own out of the project, on the branch harnix/flow/<run>, decided with worktree.merge|keep|discard once over; only the kernel and extensions start one on a schedule; shown_in names a space the main session is also shown in, to be looked at and talked to there; from_session names the conversation it was started from, which gets a card linking to the run (an entry task_started; one that cannot be written is logged and the run goes on)",
        |sh, _, cx, p: StartParams| async move {
            let by = caller(&cx);
            let app = cx.subject().extension_id().is_some_and(|id| id.as_str() != SCHEDULER);
            if app && (p.from_session.is_some() || p.shown_in.is_some() || p.output_dir.is_some()) {
                return Err(RpcError::refused("an extension cannot bind another session, space or output directory"));
            }
            let trigger = start_trigger(cx.device().is_some() || app, p.trigger, &by)?;
            let input = CreateIn {
                flow: p.flow,
                subject: p.subject,
                inputs: p.inputs,
                title: p.title,
                parent: None,
                project_root: project_dir(p.project_root)?,
                workspace: p.workspace,
                output_dir: p.output_dir,
                trigger: Some(trigger),
                shown_in: shown_in(p.shown_in)?,
                ..Default::default()
            };
            let from = started_from(p.from_session)?;
            let engine = engine(&sh)?;
            if let Some(root) = &input.project_root {
                if !sh.hear(root).await && app {
                    return Err(RpcError::refused("an extension can start a project flow only in a trusted project"));
                }
            }
            // A bundle's name whose inputs do not decide: its triage, nothing started. A project's
            // own flow while the project is not trusted is refused as the start would refuse it.
            let route = crate::runner::route_start(&engine, &input.flow, &input.inputs, input.project_root.as_deref()).map_err(rpc_error)?;
            let routed_by = match route {
                crate::Route::Triage { bundle, skill, candidates } => {
                    let packs = engine.packs_for(input.project_root.as_deref());
                    let text = packs.skill(&skill).map(|(t, _)| crate::skill_body(&t)).unwrap_or_default();
                    return Ok(json!({"run": null, "triage": {"bundle": bundle, "skill": skill, "text": text, "candidates": candidates}}));
                }
                crate::Route::Flow { by, .. } => by,
            };
            let reason = p.reason.filter(|r| !r.trim().is_empty());
            let input = CreateIn {
                pace: p.pace,
                // The reason given with a bundle's name is the judgement its triage made.
                routed: reason.map(|r| crate::RoutedRec {
                    by: if routed_by == crate::RoutedBy::Named { crate::RoutedBy::Named } else { crate::RoutedBy::Triage },
                    reason: Some(r),
                }),
                ..input
            };
            let r = sh.runner()?.start_run(input, by).await;
            let mut value = change(&sh, None, r).await?;
            if let Some(run) = value.get("run").and_then(Value::as_str).map(String::from) {
                if let Some(from) = &from {
                    link_from(&sh, &engine, from, &run).await;
                }
                // Which flow it is, and why: a bundle's name says neither by itself.
                if let Ok(rec) = engine.record(&run).await {
                    value["flow"] = json!(rec.flow);
                    value["routed"] = json!(rec.routed);
                    value["pace"] = json!(rec.pace);
                }
            }
            Ok(value)
        },
    );
    method(
        m,
        sh,
        packs,
        "runOf",
        "the run whose main session this is: {instance?, session_id} → {run: id | null}",
        |sh, _, _, p: SessionIn| async move {
            let id = super::session_name(&harnix_ext::SessionRef::new(p.instance, p.session_id));
            let run = sh.runner()?.run_of_session(&id).await;
            Ok(json!({"run": run}))
        },
    );
    method(
        m,
        sh,
        packs,
        "cancel",
        "cancel a run, its tasks and its child runs: {run, reason}",
        |sh, _, cx, p: CancelIn| async move {
            own_run(&sh, &cx, &p.run, false).await?;
            let r = engine_of(&sh, &p.run)
                .await?
                .cancel(&p.run, &p.reason, caller(&cx))
                .await;
            change(&sh, Some(&p.run), r).await
        },
    );
    method(
        m,
        sh,
        packs,
        "run.delete",
        "delete a run that is over, and every run under it, children first — refused while any of them is still going: its record and history, its sessions, its process directory, a run of no project's own directory, its worktree and branch unless they hold uncommitted changes or commits not merged into the project's HEAD; output directories are kept: {run} → {runs: [{run, deleted, removed, kept, failed}]}, each item {what, path?, branch?, why?}; a run with something in failed stays marked as being deleted, and deleting it again goes on",
        |sh, _, cx, p: RunIn| async move {
            if is_dry(&p.run) {
                return Err(RpcError::invalid_params("a dry run is not kept: there is nothing to delete"));
            }
            let deleted = sh.runner()?.delete_run(&p.run, device(&cx)).await.map_err(rpc_error)?;
            to_value(deleted)
        },
    );
    method(
        m,
        sh,
        packs,
        "proposal",
        "whether a session's proposal was accepted: {instance, session_id, entry} → {handled}",
        |_, _, cx, p: ProposalRef| async move { Ok(json!({"handled": handled(&cx, &p).await?})) },
    );

    // ── external tasks ───────────────────────────────────────────────────────
    method(
        m,
        sh,
        packs,
        "claim",
        "claim an external task: {run, station, task, lease_ms?} → {token, until}",
        |sh, _, cx, p: ClaimIn| async move {
            let r = engine_of(&sh, &p.run)
                .await?
                .claim(
                    &p.run,
                    &p.station,
                    &p.task,
                    device(&cx),
                    p.lease_ms.unwrap_or(CLAIM_MS),
                )
                .await;
            change(&sh, Some(&p.run), r).await
        },
    );
    method(
        m,
        sh,
        packs,
        "heartbeat",
        "extend a claim: {run, station, task, token, lease_ms?} → {until}",
        |sh, _, cx, p: HeartbeatIn| async move {
            let r = engine_of(&sh, &p.run)
                .await?
                .heartbeat(
                    &p.run,
                    &p.station,
                    &p.task,
                    &p.token,
                    p.lease_ms.unwrap_or(CLAIM_MS),
                    device(&cx),
                )
                .await;
            change(&sh, Some(&p.run), r).await
        },
    );
    method(
        m,
        sh,
        packs,
        "submit",
        "hand in a claimed task's output: {run, station, task, token, output}",
        |sh, _, cx, p: SubmitIn| async move {
            let r = engine_of(&sh, &p.run)
                .await?
                .submit(&p.run, &p.station, &p.task, &p.token, p.output, device(&cx))
                .await;
            change(&sh, Some(&p.run), r).await
        },
    );
    method(
        m,
        sh,
        packs,
        "fail",
        "report a claimed task's attempt failed: {run, station, task, token, error}",
        |sh, _, cx, p: FailIn| async move {
            let r = engine_of(&sh, &p.run)
                .await?
                .fail(&p.run, &p.station, &p.task, &p.token, &p.error, device(&cx))
                .await;
            change(&sh, Some(&p.run), r).await
        },
    );
    method(
        m,
        sh,
        packs,
        "retry",
        "put a failed task back to ready, with a fresh retry budget: {run, station, task}; without task, run the station's gates that did not pass again (one that errored — it came to no conclusion — or a failure seen to by hand): {run, station}",
        |sh, _, cx, p: RetryIn| async move {
            let engine = engine_of(&sh, &p.run).await?;
            let r = match p.task.as_deref().filter(|t| !t.trim().is_empty()) {
                Some(task) => engine.retry(&p.run, &p.station, task, device(&cx)).await,
                None => engine.rerun_gates(&p.run, &p.station, device(&cx)).await,
            };
            change(&sh, Some(&p.run), r).await
        },
    );

    // ── stations ─────────────────────────────────────────────────────────────
    method(
        m,
        sh,
        packs,
        "confirm",
        "confirm (pass: true) or reject a station, as the user (person:user, whichever device calls; with one approver, the default, that one confirmation passes the exit): {run, station, pass, reason?} → {run, station: its status, votes: [{cond, approvals, rejections, min}] (each confirm exit this round), voters: [{by, pass, at, reason?}] (this round's)}; a station confirmed only via mcp is its approval system's, refused here",
        |sh, _, _, p: ConfirmIn| async move {
            let engine = engine_of(&sh, &p.run).await?;
            let r = engine.confirm(&p.run, &p.station, p.pass, p.reason.as_deref(), super::person()).await;
            let mut value = change(&sh, Some(&p.run), r).await?;
            if let Ok(view) = engine.get(&p.run).await {
                value["votes"] = json!(view.votes.get(&p.station).cloned().unwrap_or_default());
                let voters: Vec<Value> = view
                    .record
                    .stations
                    .get(&p.station)
                    .map(|st| {
                        st.confirms
                            .iter()
                            .filter(|c| c.round == st.round && c.via.is_none())
                            .map(|c| json!({"by": c.by, "pass": c.pass, "at": c.at, "reason": c.reason}))
                            .collect()
                    })
                    .unwrap_or_default();
                value["voters"] = json!(voters);
            }
            Ok(value)
        },
    );
    method(
        m,
        sh,
        packs,
        "force",
        "pass a station whose conditions are not met, as the user (person:user; refused for a governed flow's run): {run, station, reason}",
        |sh, _, _, p: ReasonIn| async move {
            let r = engine_of(&sh, &p.run)
                .await?
                .force(&p.run, &p.station, &p.reason, super::person())
                .await;
            change(&sh, Some(&p.run), r).await
        },
    );
    method(
        m,
        sh,
        packs,
        "rework",
        "send work back to a station: {run, to, tasks?, reason}",
        |sh, _, cx, p: ReworkIn| async move {
            let r = engine_of(&sh, &p.run)
                .await?
                .rework(&p.run, &p.to, p.tasks, &p.reason, device(&cx))
                .await;
            change(&sh, Some(&p.run), r).await
        },
    );
    method(
        m,
        sh,
        packs,
        "release",
        "let a held station in, as the user (person:user): {run, station}",
        |sh, _, _, p: StationIn| async move {
            let r = engine_of(&sh, &p.run)
                .await?
                .release(&p.run, &p.station, super::person())
                .await;
            change(&sh, Some(&p.run), r).await
        },
    );

    method(
        m,
        sh,
        packs,
        "switch",
        "switch a run to another flow of its bundle while its first station has not passed: {run, to: a full name (bundle/flow) or the flow's own name, reason, inputs?} → {run, from, to}; the station starts over under the new flow, what the run wrote stays; inputs: some of the run's inputs changed for the new flow",
        |sh, _, cx, p: SwitchIn| async move {
            let r = engine_of(&sh, &p.run).await?.switch(&p.run, &p.to, &p.reason, p.inputs, device(&cx)).await;
            change(&sh, Some(&p.run), r).await
        },
    );
    method(
        m,
        sh,
        packs,
        "goto",
        "go to a station: what is done follows from how it stands — a held one is released, its failed tasks retried, its gates that did not pass run again, a passed one gone back to (rework, with reason), and otherwise nothing is done and the answer says what it waits for: {run, station, reason?, dry?} → {run, station, did: release|retry|rerun_gates|rework|nothing, tasks?, text, dry?}; dry: what it would do, nothing done",
        |sh, _, cx, p: GotoIn| async move { goto(&sh, &cx, p).await },
    );
    method(
        m,
        sh,
        packs,
        "proposal.accept",
        "accept a station's session's open proposal: a rework to its station (which takes the proposal) or cancelling the run: {run, id, reason?} → {run, proposal, did: rework|cancel}; reason: the proposal's own when absent",
        |sh, _, cx, p: ProposalIn| async move {
            let engine = engine_of(&sh, &p.run).await?;
            let rec = engine.record(&p.run).await.map_err(rpc_error)?;
            let prop = rec
                .proposals
                .iter()
                .find(|x| x.id == p.id)
                .ok_or_else(|| rpc_error(FlowError::NotFound(format!("proposal {} of run {}", p.id, p.run))))?;
            if !prop.is_open() {
                return Err(rpc_error(FlowError::Invalid(format!("proposal {} is {:?} already", p.id, prop.status))));
            }
            let reason = p.reason.filter(|r| !r.trim().is_empty()).unwrap_or_else(|| prop.reason.clone());
            let (did, r) = match (prop.kind, prop.to.clone()) {
                (crate::ProposalKind::Rework, Some(to)) => ("rework", engine.rework(&p.run, &to, None, &reason, device(&cx)).await),
                (crate::ProposalKind::Cancel, _) => ("cancel", engine.cancel(&p.run, &reason, device(&cx)).await),
                (crate::ProposalKind::Rework, None) => {
                    return Err(rpc_error(FlowError::Invalid(format!("proposal {} names no station to go back to", p.id))))
                }
            };
            change(&sh, Some(&p.run), r).await?;
            Ok(json!({"run": p.run, "proposal": p.id, "did": did}))
        },
    );
    method(
        m,
        sh,
        packs,
        "proposal.dismiss",
        "dismiss a station's session's open proposal: nobody is going to do it: {run, id} → {run, proposal}",
        |sh, _, cx, p: ProposalIn| async move {
            let r = engine_of(&sh, &p.run).await?.dismiss_proposal(&p.run, &p.id, device(&cx)).await;
            change(&sh, Some(&p.run), r).await
        },
    );
    method(
        m,
        sh,
        packs,
        "rerun",
        "start a run that is over again as it was: the same flow, subject, inputs, title, project, workspace and pace (its output directory the flow's again): {run} → {run, from}; refused for a run not over and for a child run (its parent's to run again)",
        |sh, _, cx, p: RunIn| async move {
            if is_dry(&p.run) {
                return Err(RpcError::invalid_params("a dry run is started again with dry_run.start"));
            }
            let engine = engine(&sh)?;
            let rec = engine.record(&p.run).await.map_err(rpc_error)?;
            if rec.is_active() {
                return Err(rpc_error(FlowError::Invalid(format!("run {} is not over: pause, resume or cancel it instead", p.run))));
            }
            if rec.parent.is_some() {
                return Err(rpc_error(FlowError::Invalid(format!("run {} is a child run: run its parent again", p.run))));
            }
            let input = CreateIn {
                flow: rec.flow.clone(),
                subject: rec.subject.clone(),
                inputs: rec.inputs.clone(),
                title: Some(rec.title.clone()).filter(|t| !t.is_empty()),
                project_root: rec.project_root.clone(),
                workspace: Some(rec.workspace),
                trigger: Some(Trigger::manual(device(&cx))),
                shown_in: rec.shown_in.clone(),
                pace: Some(rec.pace),
                ..Default::default()
            };
            let r = sh.runner()?.start_run(input, device(&cx)).await;
            let mut value = change(&sh, None, r).await?;
            value["from"] = json!(p.run);
            Ok(value)
        },
    );
    method(
        m,
        sh,
        packs,
        "gate_try",
        "judge a gate once, as a run would, nothing recorded — the authoring tool flow_gate_try's own path: {project_root?, gate? | text?, script?, files?: {path: text}, workspace?, station?, inputs?, outputs?, output_dir?, data_dir?} → {verdict, summary, findings, evidence, metrics, facts, judged, log?, tried: true} | {problems, tried: false}; a command gate runs only in a trusted project, with commands turned on",
        |sh, _, cx, p: Value| async move {
            let tools = sh.author.get().cloned().ok_or_else(|| RpcError::new(harnix_ext::codes::INSTANCE_UNAVAILABLE, "the flow extension has not started"))?;
            let project = match p.get("project_root").and_then(Value::as_str).filter(|r| !r.trim().is_empty()) {
                Some(root) => Some(super::state::project_root(root).map_err(RpcError::invalid_params)?),
                None => None,
            };
            let mut input = p.clone();
            if let Some(o) = input.as_object_mut() {
                o.remove("project_root");
            }
            let call = sh.method_call(project);
            let reply = tools.call(&call, crate::author::TOOL_GATE_TRY, input, &device(&cx)).await;
            sh.end_method_call(&call);
            if reply.is_error {
                return Err(RpcError::invalid_params(reply.text));
            }
            serde_json::from_str(&reply.text).map_err(|e| RpcError::new(harnix_ext::codes::INTERNAL_ERROR, e.to_string()))
        },
    );
    super::bundles::register(m, sh, packs);

    // ── worktrees ────────────────────────────────────────────────────────────
    method(
        m,
        sh,
        packs,
        "workspace_info",
        "whether a task of a project can run in a worktree: {project_root} → {git: true, branch, prefix} | {git: false, reason: not_a_repository|bare|no_commit|no_git, detail}",
        |_, _, _, p: ProjectIn| async move {
            let Some(root) = project_dir(Some(p.project_root))? else {
                return Err(RpcError::invalid_params("project_root is empty"));
            };
            Ok(crate::runner::worktree_info(root.into()).await)
        },
    );
    for (name, end, describe) in [
        (
            "worktree.merge",
            WorktreeEnd::Merged,
            "merge a finished run's worktree branch into the project's current branch — a fast-forward when it can be, else a merge commit; what the task left uncommitted is committed on the branch first; on a conflict (CONFLICT, data.files) nothing in the project changes; merged, the worktree and the branch are removed: {run} → {run, worktree}",
        ),
        (
            "worktree.keep",
            WorktreeEnd::Kept,
            "keep a finished run's worktree branch: what the task left uncommitted is committed on it, the worktree directory removed: {run} → {run, worktree}",
        ),
        (
            "worktree.discard",
            WorktreeEnd::Discarded,
            "discard a finished run's worktree: the directory and the branch removed, uncommitted work and all: {run} → {run, worktree}",
        ),
    ] {
        let sh = sh.clone();
        m.method(name)
            .access(Access::device())
            .describe(describe)
            .handler(move |cx: Call, p: RunIn| {
                let sh = sh.clone();
                async move {
                    if in_sandbox(&sh, &p.run).await {
                        return Err(RpcError::invalid_params("a dry run has no worktree"));
                    }
                    let rn = sh.runner()?;
                    let o = rn.end_worktree(&p.run, end, device(&cx)).await.map_err(worktree_error)?;
                    let value = o.value.clone();
                    rn.apply_for(&p.run, o).await;
                    Ok(value)
                }
            });
    }
}

/// `flow.goto`: the plan for the station, carried out with the engine's own operations.
async fn goto(sh: &Arc<Shared>, cx: &Call, p: GotoIn) -> Answer {
    use super::goto::Plan;
    let engine = engine_of(sh, &p.run).await?;
    let view = engine.get(&p.run).await.map_err(rpc_error)?;
    let plan = super::goto::plan(&view, &p.station).map_err(RpcError::invalid_params)?;
    let (run, station) = (p.run.as_str(), p.station.as_str());
    let answer = |did: &str, text: String| json!({"run": run, "station": station, "did": did, "text": text});
    if p.dry {
        let mut v = match &plan {
            Plan::Say(text) => answer("nothing", text.clone()),
            Plan::Release => answer("release", format!("would release station {station}")),
            Plan::Retry(tasks) => {
                let mut v = answer("retry", format!("would put {} of station {station} back to work", tasks.join(", ")));
                v["tasks"] = json!(tasks);
                v
            }
            Plan::RerunGates => answer("rerun_gates", format!("would run the gates of station {station} that did not pass again")),
            Plan::Rework => answer("rework", format!("would send the run back to station {station}")),
        };
        v["dry"] = json!(true);
        return Ok(v);
    }
    Ok(match plan {
        Plan::Say(text) => answer("nothing", text),
        Plan::Release => {
            change(sh, Some(run), engine.release(run, station, super::person()).await).await?;
            answer("release", format!("released station {station}"))
        }
        Plan::Retry(tasks) => {
            for t in &tasks {
                change(sh, Some(run), engine.retry(run, station, t, device(cx)).await).await?;
            }
            let mut v = answer("retry", format!("put {} of station {station} back to work", tasks.join(", ")));
            v["tasks"] = json!(tasks);
            v
        }
        Plan::RerunGates => {
            change(sh, Some(run), engine.rerun_gates(run, station, device(cx)).await).await?;
            answer("rerun_gates", format!("ran the gates of station {station} that did not pass again"))
        }
        Plan::Rework => {
            let reason = p.reason.as_deref().filter(|r| !r.trim().is_empty()).unwrap_or("gone back to from the flow space");
            change(sh, Some(run), engine.rework(run, station, None, reason, device(cx)).await).await?;
            answer("rework", format!("sent the run back to station {station}"))
        }
    })
}

/// The entry an older proposal's acceptance was recorded as, in the proposal's own session; read only now.
pub const PROPOSAL_HANDLED: &str = "proposal_handled";

/// The record of an older proposal's acceptance, if there is one.
async fn handled(cx: &Call, p: &ProposalRef) -> Result<Option<Value>, RpcError> {
    let session = harnix_ext::SessionRef::new(p.instance.clone(), p.session_id.clone());
    let entries = cx.ext().sessions().entries(&session).await?;
    Ok(entries.into_iter().find_map(|e| {
        (e.get("event").and_then(Value::as_str) == Some(PROPOSAL_HANDLED)
            && e.pointer("/payload/entry").and_then(Value::as_str) == Some(p.entry.as_str()))
        .then(|| e.get("payload").cloned().unwrap_or(Value::Null))
    }))
}

/// `def`: the definition as parsed and as written, where it comes from and whether it is valid,
/// the parts it uses (skills, rules, policies, gates) and the hooks over it, each station's rules
/// and permissions, and the protocol layer each session station's tasks are given (with
/// placeholders for the run).
fn def_info(engine: &Engine, packs: &dyn Packs, name: &str) -> Answer {
    let (def, digest) = packs
        .flow(name)
        .ok_or_else(|| rpc_error(FlowError::NotFound(format!("flow {name}"))))?;
    let yaml = packs
        .flow_text(name)
        .or_else(|| serde_yaml::to_string(&def).ok())
        .unwrap_or_default();
    let mut proto = BTreeMap::new();
    let mut stations = BTreeMap::new();
    let pinned = crate::kernel::parts::pin(&def, packs);
    for s in &def.stations {
        let specs = s.task_specs();
        let permissions = crate::kernel::parts::permissions_of(&def, s, &pinned.policies);
        stations.insert(
            s.id.clone(),
            json!({"rules": crate::kernel::parts::rules_of(&def, s), "permissions": permissions}),
        );
        if let Some(t) = specs
            .iter()
            .find(|t| matches!(t.executor, crate::Executor::Session { .. } | crate::Executor::Agent { .. }))
        {
            let delivery = match &t.executor {
                crate::Executor::Session { scene, .. } if !t.executor.in_main() => {
                    engine.delivery_of(scene)
                }
                // The sub-agent the host starts hands in by structured output.
                crate::Executor::Agent { .. } if engine.host_agents() => crate::Delivery::StructuredOutput,
                _ => crate::Delivery::FlowSubmit,
            };
            let text = protocol::render(&protocol::TaskContext {
                def: &def,
                station: s,
                run: "<run>",
                subject: "<subject>",
                round: 1,
                task: &t.id,
                item: None,
                guarded: engine.guarded(),
                permissions: &permissions,
                writes: None,
                gates: &pinned.gates,
                delivery,
                executor: Some(&t.executor),
                guard: def.guard,
                root: Some("<project>"),
                output_dir: Some("<output_dir>"),
                data_dir: None,
                commands: &[],
                reworked: None,
            });
            // What the session is told before its skill: the rules too.
            let rules: Vec<(String, String)> = crate::kernel::parts::rules_of(&def, s)
                .into_iter()
                .filter_map(|r| packs.rule(&r).map(|(t, _)| (r, t)))
                .collect();
            proto.insert(s.id.clone(), protocol::task_message(&text, &rules, None));
        }
    }
    let problems = validate(&def, packs);
    let used = crate::author::parts_used(packs, &def);
    Ok(with_source(
        json!({
            "def": def, "yaml": yaml, "digest": digest, "origin": packs.origin(name),
            "valid": problems.is_empty(), "problems": problems, "writable": packs.writable(),
            "parts": used["parts"], "hooks": used["hooks"], "stations": stations, "protocol": proto,
            "one_approver": engine.one_approver(),
        }),
        packs.source(name),
    ))
}

/// A row with the plugin it is of (`Packs::source`), when it is a plugin's.
fn with_source(mut row: Value, source: Option<String>) -> Value {
    if let Some(source) = source {
        row["source"] = json!(source);
    }
    row
}

/// A part's title and description: a YAML part's fields, a rule's heading, a skill's front matter.
fn part_heading(kind: crate::PartKind, name: &str, text: &str) -> (String, String) {
    use crate::PartKind as K;
    match kind {
        K::Rule => {
            let (title, body) = crate::kernel::parts::rule_parts(name, text);
            (title, body.lines().next().unwrap_or_default().to_string())
        }
        K::Skill => {
            let front = text
                .trim_start()
                .strip_prefix("---\n")
                .and_then(|r| r.split_once("\n---"))
                .and_then(|(f, _)| serde_yaml::from_str::<serde_yaml::Value>(f).ok());
            let get = |k: &str| {
                front
                    .as_ref()
                    .and_then(|f| f.get(k))
                    .and_then(|v| v.as_str())
                    .map(String::from)
            };
            (get("name").unwrap_or_else(|| name.to_string()), get("description").unwrap_or_default())
        }
        K::Policy | K::Gate | K::Hook => {
            let v = serde_yaml::from_str::<serde_yaml::Value>(text).ok();
            let get = |k: &str| {
                v.as_ref()
                    .and_then(|f| f.get(k))
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .unwrap_or_default()
            };
            (get("title"), get("description"))
        }
        // A script's name, and the first line of the comment it opens with.
        K::Script => {
            let first = text.lines().map(str::trim).find(|l| !l.is_empty()).and_then(|l| l.strip_prefix("//"));
            (name.to_string(), first.map(|l| l.trim().to_string()).unwrap_or_default())
        }
    }
}

/// The flows that use a part.
fn users_of(packs: &dyn Packs, kind: crate::PartKind, name: &str) -> Vec<String> {
    match kind {
        crate::PartKind::Hook => packs
            .hook(name)
            .map(|h| if h.flows.is_empty() { packs.flows() } else { h.flows })
            .unwrap_or_default(),
        _ => packs
            .flows()
            .into_iter()
            .filter(|f| packs.flow(f).is_some_and(|(d, _)| crate::kernel::parts::uses(&d, kind, name)))
            .collect(),
    }
}

fn parts_list(packs: &dyn Packs, kind: crate::PartKind) -> Vec<Value> {
    packs
        .parts(kind)
        .into_iter()
        .filter_map(|n| {
            let (text, _) = packs.part(kind, &n)?;
            let (title, description) = part_heading(kind, &n, &text);
            Some(with_source(
                json!({
                    "name": n, "title": title, "description": description,
                    "origin": packs.part_origin(kind, &n), "flows": users_of(packs, kind, &n),
                }),
                packs.part_source(kind, &n),
            ))
        })
        .collect()
}

fn part_info(packs: &dyn Packs, kind: crate::PartKind, name: &str) -> Answer {
    let (text, digest) = packs
        .part(kind, name)
        .ok_or_else(|| rpc_error(FlowError::NotFound(format!("{kind} {name}"))))?;
    let (title, description) = part_heading(kind, name, &text);
    let parsed = match kind {
        crate::PartKind::Policy => packs.policy(name).and_then(|p| serde_json::to_value(p).ok()),
        crate::PartKind::Gate => packs.gate(name).and_then(|g| serde_json::to_value(g).ok()),
        crate::PartKind::Hook => packs.hook(name).and_then(|h| serde_json::to_value(h).ok()),
        _ => None,
    };
    Ok(with_source(
        json!({
            "kind": kind, "name": name, "text": text, "digest": digest,
            "origin": packs.part_origin(kind, name), "title": title, "description": description,
            "parsed": parsed, "problems": crate::kernel::validate::part_problems(kind, name, &text, packs),
            "flows": users_of(packs, kind, name), "writable": packs.writable(),
        }),
        packs.part_source(kind, name),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_root_is_an_existing_absolute_directory() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().to_string();
        assert_eq!(project_dir(Some(root.clone())).unwrap(), Some(root.clone()));
        assert_eq!(project_dir(None).unwrap(), None);
        assert_eq!(project_dir(Some("  ".into())).unwrap(), None);
        let file = dir.path().join("f");
        std::fs::write(&file, "").unwrap();
        for bad in [
            "relative/dir".to_string(),
            dir.path().join("missing").to_string_lossy().to_string(),
            file.to_string_lossy().to_string(),
        ] {
            let e = project_dir(Some(bad.clone())).unwrap_err();
            assert_eq!(e.code, harnix_ext::codes::INVALID_PARAMS, "{bad}");
        }
    }

    #[test]
    fn only_the_kernel_and_extensions_start_a_run_on_a_schedule() {
        let me = Actor::device("d1");
        let fired = || Some(StartTrigger::Schedule { schedule: "nightly".into(), fire_at: 7 });
        assert_eq!(start_trigger(true, None, &me).unwrap(), Trigger::manual(me.clone()));
        assert_eq!(start_trigger(true, Some(StartTrigger::Manual {}), &me).unwrap(), Trigger::manual(me.clone()));
        assert_eq!(start_trigger(true, fired(), &me).unwrap_err().code, harnix_ext::codes::REFUSED);
        let ext = Actor::new("extension", "schedule");
        assert_eq!(
            start_trigger(false, fired(), &ext).unwrap(),
            Trigger::Schedule { schedule: "nightly".into(), fire_at: 7 }
        );
    }

    #[test]
    fn start_params_take_a_task_s_fields() {
        let p: StartParams = serde_json::from_value(json!({
            "flow": "f", "subject": "s", "project_root": "/p", "workspace": "worktree",
            "output_dir": "out/${date}", "trigger": {"kind": "manual"},
        }))
        .unwrap();
        assert_eq!(p.workspace, Some(crate::kernel::run::Workspace::Worktree));
        assert_eq!(p.trigger, Some(StartTrigger::Manual {}));
        assert_eq!(p.output_dir.as_deref(), Some("out/${date}"));
        assert_eq!(p.shown_in, None);
        let bare: StartParams = serde_json::from_value(json!({"flow": "f", "subject": "s"})).unwrap();
        assert_eq!((bare.project_root, bare.workspace, bare.trigger), (None, None, None));
        let shown: StartParams = serde_json::from_value(json!({"flow": "f", "subject": "s", "shown_in": "sessions"})).unwrap();
        assert_eq!(shown.shown_in.as_deref(), Some("sessions"));
        // Its earlier name is not read.
        let earlier: StartParams = serde_json::from_value(json!({"flow": "f", "subject": "s", "show_in_space": "sessions"})).unwrap();
        assert_eq!(earlier.shown_in, None);
    }

    /// The space a start shows the main session in is a space id, trimmed; none or blank is none;
    /// anything else is refused before a run is made.
    #[test]
    fn a_start_s_shown_in_is_a_space_id_or_nothing() {
        assert_eq!(shown_in(Some(" sessions ".into())).unwrap().as_deref(), Some("sessions"));
        assert_eq!(shown_in(Some("my.space-1_x".into())).unwrap().as_deref(), Some("my.space-1_x"));
        assert_eq!(shown_in(None).unwrap(), None);
        assert_eq!(shown_in(Some("   ".into())).unwrap(), None);
        for bad in ["two words", "a/b", &"x".repeat(65)] {
            assert_eq!(shown_in(Some(bad.to_string())).unwrap_err().code, harnix_ext::codes::INVALID_PARAMS, "{bad}");
        }
    }

    /// The conversation a start came from names a session and the space it belongs to; a
    /// blank one of either is refused before a run is made.
    #[test]
    fn a_start_s_from_session_names_a_session_and_its_space() {
        let p: StartParams = serde_json::from_value(json!({
            "flow": "f", "subject": "s", "from_session": {"instance": "main", "session_id": "s1", "space": "sessions"},
        }))
        .unwrap();
        let from = started_from(p.from_session).unwrap().unwrap();
        assert_eq!((from.instance.as_deref(), from.session_id.as_str(), from.space.as_str()), (Some("main"), "s1", "sessions"));
        assert_eq!(started_from(None).unwrap(), None);
        let given = |instance: &str, session_id: &str, space: &str| StartedFrom { instance: Some(instance.into()), session_id: session_id.into(), space: space.into() };
        assert_eq!(started_from(Some(given(" ", " s1 ", " sessions "))).unwrap(), Some(StartedFrom { instance: None, session_id: "s1".into(), space: "sessions".into() }));
        for bad in [given("main", "  ", "sessions"), given("main", "s1", " "), given("main", "s1", "two words")] {
            assert_eq!(started_from(Some(bad.clone())).unwrap_err().code, harnix_ext::codes::INVALID_PARAMS, "{bad:?}");
        }
    }

    #[test]
    fn a_defs_row_carries_its_inputs_as_a_schema() {
        let packs = crate::MemPacks::new().flow(
            "name: f\ntitle: F\ndescription: does f\ninputs:\n  topic: {schema: {type: string}, description: what about}\n  depth: {schema: {type: integer}, default: 2}\nstations: [{id: a, exit: [{kind: confirm}]}]",
        );
        let rows = super::publish::defs_list(&packs);
        let row = serde_json::to_value(&rows[0]).unwrap();
        assert_eq!(row["name"], "f");
        assert_eq!(row["description"], "does f");
        assert_eq!(row["origin"], "builtin");
        assert_eq!(row["valid"], true);
        assert_eq!(
            row["inputs"],
            json!({
                "type": "object",
                "properties": {
                    "depth": {"type": "integer", "default": 2},
                    "topic": {"type": "string", "description": "what about"},
                },
                "required": ["topic"],
                "additionalProperties": false,
            })
        );
        assert!(row.get("source").is_none(), "only a plugin's says whose");
    }

    /// A plugin's flow and parts say which plugin they are of, on every row that carries an origin.
    #[test]
    fn a_plugins_rows_name_the_plugin() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("acme");
        std::fs::create_dir_all(dir.join("flows")).unwrap();
        std::fs::create_dir_all(dir.join("rules")).unwrap();
        std::fs::write(dir.join("flows/p.yaml"), "name: p\nstations: [{id: a, rules: [r], exit: [{kind: confirm}]}]").unwrap();
        std::fs::write(dir.join("rules/r.md"), "# R").unwrap();
        let packs = crate::DirPacks::new(Vec::<std::path::PathBuf>::new()).with_plugin("acme", &dir);
        let row = serde_json::to_value(&super::publish::defs_list(&packs)[0]).unwrap();
        assert_eq!((row["origin"].as_str(), row["source"].as_str()), (Some("plugin"), Some("acme")));
        let part = &parts_list(&packs, crate::PartKind::Rule)[0];
        assert_eq!((part["origin"].as_str(), part["source"].as_str()), (Some("plugin"), Some("acme")));
        let one = part_info(&packs, crate::PartKind::Rule, "r").unwrap();
        assert_eq!(one["source"], "acme");
    }
}
