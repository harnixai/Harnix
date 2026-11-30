//! Writing flows in conversation: the `flow-author` scene, with the library's
//! authoring tools (`harnix_flow::author`) and a system prompt block on how to write flows.
//!
//! The flow space's default scene. It wraps a scene the application gives (Agix's harnix by
//! default). What is Harnix's is here: a conversation's **current flow** is its focus — what the
//! person has selected in the panel beside it (device method `focus`), or the flow `flow_create`
//! just made — and a conversation acts on that flow only (`pinned`); the project it works in; and
//! the topics told of what changed (`defs`, `focus`, `dry_runs`).
//!
//! No tool that only changes a definition asks the person (harnix-app.md §11): a change is
//! checked, not approved — a definition with problems is not saved. What runs code (a command or
//! script gate tried) or starts a run (`flow_start`) is asked, as the model's Bash in a session is. A run tool acts only when the user asks for it, and the
//! run's history records the conversation as who did it. Confirming, forcing and releasing a
//! station are a person's alone, not the conversation's: the flow space's buttons, a device's call.
//!
//! Two limits are Harnix's: a session that works in a run (its main session, a task's) only looks
//! — it hands its work in with `flow_submit` and changes no flow and no run, its own included —
//! and a flow with runs not over is neither changed nor deleted until they are.

use std::sync::Arc;

use harnix_ext::engine::{Permission, PromptText, SceneBase, SceneLayer, Tool, ToolCx, ToolError, ToolOutput, ToolSpec as Spec};
use serde_json::Value;

use super::publish;
use super::state::{session_ref, Shared};
use crate::author::{AuthorHost, Notice, CONVERSATION_KIND, RUN_TOOLS};
use crate::kernel::run::Actor;
use crate::runner::{SessionId, ToolSpec as FlowToolSpec};

pub use crate::author::{
    TOOL_CANCEL, TOOL_CREATE, TOOL_DELETE, TOOL_DRY_RUN, TOOL_GATE_TRY, TOOL_GUIDE, TOOL_LIST, TOOL_PART_DELETE,
    TOOL_PART_SET, TOOL_PAUSE, TOOL_RESUME, TOOL_RETRY, TOOL_REWORK, TOOL_RUN, TOOL_RUNS, TOOL_SCHEMA, TOOL_SHOW,
    TOOL_START, TOOL_SWITCH, TOOL_UPDATE, TOOL_VALIDATE,
};

/// The scene's id.
pub const AUTHOR_SCENE: &str = "flow-author";

/// What a tool needing the current flow answers when there is none.
pub const NO_FOCUS: &str = "This conversation works on no flow: ask the user to select the flow \
     in the panel on the right first — its own conversation opens (还没有选择流程：请用户先在右边栏\
     选择要操作的流程，会打开这个流程自己的会话). Creating a new flow with `flow_create` needs no \
     selection.";

/// The authoring tools the scene offers, and whether each is read-only, in the order the library
/// lists them (`harnix_flow::author::tool_specs`). The library's others are not offered.
pub const AUTHOR_TOOLS: [(&str, bool); 21] = [
    (TOOL_LIST, true),
    (TOOL_SHOW, true),
    (TOOL_SCHEMA, true),
    (TOOL_VALIDATE, true),
    (TOOL_CREATE, false),
    (TOOL_UPDATE, false),
    (TOOL_DELETE, false),
    (TOOL_PART_SET, false),
    (TOOL_PART_DELETE, false),
    (TOOL_DRY_RUN, true),
    (TOOL_GATE_TRY, false),
    (TOOL_START, false),
    (TOOL_GUIDE, true),
    (TOOL_RUNS, true),
    (TOOL_RUN, true),
    (TOOL_PAUSE, false),
    (TOOL_RESUME, false),
    (TOOL_CANCEL, false),
    (TOOL_REWORK, false),
    (TOOL_RETRY, false),
    (TOOL_SWITCH, false),
];

/// The system prompt block `flow-author` adds.
pub const AUTHOR_PROMPT: &str = "## Writing flows\n\n\
You help the user write and try out **flows**: YAML definitions of a graph of stations that a run \
moves one subject through. Each station has work (`executor`: a `session` working from a skill, an \
`agent` (a sub-agent), a `program`, an `external` claimant, a `subflow`; or `tasks`, or `foreach` + \
`executor`; or none, a pure checkpoint) and exit conditions (`exit`: `output`, `gate`, `confirm`, \
`children`) that must all hold for it to pass; `needs` orders stations (absent = the previous one), \
`rework_to` says where work may be sent back. A session station needs a `skill` and an `output` \
contract (a JSON Schema): the session hands its output in against it.\n\n\
Besides flows and skills, a pack holds **rules** (`rules/<name>.md`: prose every station of a flow \
that names them is told to keep — never enforced), **policies** (`policies/<name>.yaml`: a set of \
permissions), **gates** (`gates/<name>.yaml`: a check a `gate` exit names — `tool`, `command` or \
`host`) and **hooks** (`hooks/<name>.yaml`: tell a URL about runs' events — no flow names them). \
Flows and stations name `rules` and `policies` and may write `permissions` of their own: each tool \
call of a task is judged against them, deny over ask over allow; `ask` waits for a person. Where \
none speaks, the flow's `guard` decides: `auto` (the default) lets a task work freely inside its \
project and refuses any path outside it (an `allow` whose `paths` name the place lets it through); \
`strict` refuses a guarded tool nothing allows and asks a person about a path outside. A task asks \
no questions: where a person must look, write a `confirm` station. A run's deliverables go to its \
`output_dir` (a template relative to the project — `${flow}`, `${date}`, `${seq}`, `${title}`, \
`${inputs.<k>}`; default `flows/${flow}-${date}${seq}`), made when it starts; skills, permissions \
and gates name it `${output_dir}`.\n\n\
How to work:\n\
- Read `flow_schema` before writing: the fields, the parts' shapes, and the names this application \
  offers (scenes, program steps, checks, tools, templates, and the parts on offer). Use only those.\n\
- Before changing a flow, read it with `flow_show`. The flow you work on is the one the user \
  selected in the panel on the right; if none is selected, ask them to select one (creating a \
  new flow with `flow_create` needs no selection, and selects it).\n\
- Check every text with `flow_validate` before saving it with `flow_create` or `flow_update`; a \
  text with problems is not saved.\n\
- Try the path with `flow_dry_run` (nothing outside the flow is called; outputs, gates and tools \
  are mocked, `mocks` can set them). Try a gate with `flow_gate_try` on a sample that should pass \
  and one that should not. Start a real run with `flow_start` only when the user asks.\n\
- Each flow has a conversation of its own (this one, when one is current); the general \
  conversation creates flows and answers questions. `flow_guide` is the guide to flows: what each \
  object means and how to define one — answer questions about flows from it.\n\
- A task without a `scene` works in the run's **main session** (the flow's main Agent, placed by \
  the flow's `main`); `kind: agent` hands a task to a sub-agent of it; a `scene` gives a task a \
  session of its own.\n\
- Saving, deleting and starting take effect at once, without asking the user: validate first, \
  and do only what the user asked for.\n\
- A flow for one project is saved in it (`flow_create` with `project_root`): it is committed \
  with the project and offered only there. A conversation in a project saves everything there \
  and starts its runs as tasks of that project. Save with the flow tools only, never by writing \
  files into the project's `.harnix/` yourself: that directory is the application's, and a task's \
  tools are kept out of it too (only a permission whose `paths` point into it opens it).\n\
- The runs of the current flow: `flow_runs`, `flow_run`. When the user asks, you may pause, resume, \
  cancel, rework, retry or switch (to another flow of its bundle) with the run tools. Never do one \
  the user did not ask for. A flow with runs not over is not changed or deleted until they are.\n\
- Confirming a station (pass or reject), forcing it past its conditions and releasing a held \
  one are the user's alone: no tool does them. Tell the user what waits and where to decide it \
  (the run's station in the flow space, or the card in its session).";

/// An application's scene with the authoring tools and prompt added, served as `flow-author`.
///
/// Attended whatever the base scene says: the module answers this session's permission asks (from
/// its task's permissions, or by asking a person in the flow space), so they must reach the host
/// rather than be refused as no one's to answer. No model call outside the conversation (under
/// replay, one that is not recorded), and no project to choose.
pub(crate) fn author_scene(base: SceneBase, sh: Arc<Shared>) -> SceneLayer {
    let mut layer = SceneLayer::new(AUTHOR_SCENE, base)
        .name("Flow author")
        .description("write, check and try out flows in conversation")
        .prompt(PromptText::plain(AUTHOR_PROMPT));
    for spec in crate::author::tool_specs().into_iter().filter(|spec| AUTHOR_TOOLS.iter().any(|(name, _)| *name == spec.name)) {
        layer = layer.tool(Arc::new(AuthorTool::new(spec, sh.clone())));
    }
    layer
        .requires_project(false)
        .interactive(true)
        .auto_name(false)
}

/// A conversation as the authoring tools see it, in Harnix: its focus, its project, the topics.
/// A conversation is named `<instance>/<session_id>`.
pub(crate) struct HarnixAuthorHost {
    sh: Arc<Shared>,
}

impl HarnixAuthorHost {
    pub(crate) fn new(sh: Arc<Shared>) -> Arc<Self> {
        Arc::new(Self { sh })
    }
}

#[async_trait::async_trait]
impl AuthorHost for HarnixAuthorHost {
    async fn current(&self, session: &SessionId) -> Option<String> {
        if self.sh.method_project(session).is_some() {
            return None;
        }
        let s = session_ref(session);
        self.sh.focus(&s.instance, &s.session_id)
    }

    async fn project(&self, session: &SessionId) -> Option<String> {
        if let Some(given) = self.sh.method_project(session) {
            return given;
        }
        let s = session_ref(session);
        self.sh.conversation_project(&s.instance, &s.session_id)
    }

    fn guide_notes(&self, topic: Option<&str>, zh: bool) -> Option<String> {
        let dir = self.sh.cx.get().map_or_else(|| harnix_ext::engine::PROJECT_DIR.to_string(), |cx| cx.product().project_dir().to_string());
        let command_gates = self.sh.runner.get().is_some_and(|rn| rn.config().command_gates);
        let one = self.sh.engine.get().is_none_or(|e| e.one_approver());
        guide_notes(topic, zh, &dir, command_gates, one)
    }

    /// What changes or runs a flow names it, and acts only if it is still the current one: the
    /// call means that flow, not whatever is selected when it runs.
    fn pinned(&self, _: &SessionId) -> bool {
        true
    }

    fn no_current(&self, _: &SessionId) -> String {
        NO_FOCUS.to_string()
    }

    async fn set_project(&self, session: &SessionId, root: &str) {
        let s = session_ref(session);
        self.sh.set_conversation_project(&s.instance, &s.session_id, Some(root.to_string()));
    }

    async fn created(&self, session: &SessionId, flow: &str) -> Option<String> {
        let s = session_ref(session);
        let (instance, id) = (s.instance.as_str(), s.session_id.as_str());
        let note = match self.sh.flow_of_session(instance, id) {
            // The general conversation becomes the new flow's own; the next one asked for is a new
            // general conversation.
            Some(own) if own.is_empty() => {
                self.sh.set_flow_session("", None);
                self.sh.set_flow_session(flow, Some(session.clone()));
                None
            }
            // Another flow's conversation stays that flow's.
            Some(own) => Some(format!(
                "this is flow {own}'s conversation: the new flow has its own — the user selects it on the right"
            )),
            None => {
                self.sh.set_focus(instance, id, Some(flow.to_string()));
                None
            }
        };
        publish::publish_focus(&self.sh, instance, id).await;
        note
    }

    async fn notice(&self, notice: Notice) {
        match notice {
            Notice::Packs => publish::publish_defs(&self.sh).await,
            Notice::Deleted { flow, gone } => {
                if gone {
                    self.sh.set_flow_session(&flow, None);
                }
                for (i, s) in self.sh.focused_on(&flow) {
                    if gone {
                        self.sh.set_focus(&i, &s, None);
                    }
                    publish::publish_focus(&self.sh, &i, &s).await;
                }
            }
            Notice::DryRun { run } => publish::publish_dry(&self.sh, Some(&run)).await,
            _ => {}
        }
    }
}

/// One authoring tool as the engine sees it: its spec from the library, its calls routed to the
/// library's `AuthorTools` under the calling conversation's name.
struct AuthorTool {
    told: Spec,
    name: String,
    read_only: bool,
    sh: Arc<Shared>,
}

impl AuthorTool {
    /// Why this call is not made here: a session working in a run only looks, and a flow with runs
    /// not over is not changed or deleted.
    async fn refused(&self, session: &SessionId, input: &Value) -> Option<String> {
        if self.read_only {
            return None;
        }
        // Fail closed: what cannot be looked up is not taken for "nothing there".
        let Some(rn) = self.sh.runner.get() else {
            return Some("not allowed: the flow module has not started, so it is not known whether this session works in a run".into());
        };
        let run = match rn.binding(session) {
            Some(b) => Some(b.run),
            None => rn.run_of_session(session).await,
        };
        if let Some(run) = run {
            let what = if RUN_TOOLS.contains(&self.name.as_str()) {
                "operates no run, its own included: it hands its work in with flow_submit, and the user decides the rest"
            } else {
                "changes no flow and starts no run"
            };
            return Some(format!("not allowed: a session working in flow run {run} only looks — it {what}"));
        }
        if ![TOOL_UPDATE, TOOL_DELETE].contains(&self.name.as_str()) {
            return None;
        }
        let s = session_ref(session);
        let flow = match input.get("flow").and_then(Value::as_str).filter(|f| !f.trim().is_empty()) {
            Some(f) => f.to_string(),
            None => self.sh.focus(&s.instance, &s.session_id)?,
        };
        let q = crate::RunQuery {
            flow: Some(flow.clone()),
            status: Some(crate::RunStatus::Active),
            project: self.sh.conversation_project(&s.instance, &s.session_id),
            ..Default::default()
        };
        let Some(engine) = self.sh.engine.get() else {
            return Some("not allowed: the flow module has not started, so the runs of the flow are not known".into());
        };
        let active = match engine.list(q).await {
            Ok(runs) => runs,
            Err(e) => {
                return Some(format!(
                    "refused: the runs of flow {flow} cannot be looked up ({e}), so it is not known whether any is not over: it is not changed or deleted until they can be"
                ))
            }
        };
        if active.is_empty() {
            return None;
        }
        let ids: Vec<&str> = active.iter().map(|r| r.id.as_str()).collect();
        Some(format!(
            "refused: flow {flow} has {} run(s) not over ({}): it is not changed or deleted until they are — cancel them (flow_cancel) when the user asks, or let them finish",
            ids.len(),
            ids.join(", ")
        ))
    }
}

/// The longest a command gate runs (1800 s) with a margin.
const GATE_TRY_TIMEOUT_SECS: u64 = 1830;

impl AuthorTool {
    /// What changes nothing is read-only and may run beside other calls.
    fn new(spec: FlowToolSpec, sh: Arc<Shared>) -> Self {
        let mut told = Spec::new(&spec.name, &spec.description, spec.input_schema);
        if spec.read_only {
            told = told.read_only().concurrency_safe();
        }
        // A command gate it tries may run its full 1800 s; the engine waits a little longer.
        if spec.name == TOOL_GATE_TRY {
            told = told.timeout(std::time::Duration::from_secs(GATE_TRY_TIMEOUT_SECS));
        }
        Self { told, name: spec.name, read_only: spec.read_only, sh }
    }
}

#[async_trait::async_trait]
impl Tool for AuthorTool {
    fn spec(&self) -> &Spec {
        &self.told
    }
    /// What changes something is checked as it runs, not asked about; what a model makes run code
    /// (a command or script gate tried) or a run (`flow_start`) is the user's to allow, as the same
    /// model's Bash in a session is.
    fn permission(&self, input: &Value) -> Permission {
        match self.name.as_str() {
            TOOL_START => Permission::Ask("start a flow run".into()),
            TOOL_GATE_TRY => {
                let no_packs = || -> Option<bool> {
                    let engine = self.sh.engine.get()?;
                    Some(crate::author::gate_try_runs_code(input, engine.packs().as_ref()))
                };
                if no_packs().unwrap_or(true) {
                    Permission::Ask("try a gate that runs a command or a script".into())
                } else {
                    Permission::Allow
                }
            }
            _ => Permission::Allow,
        }
    }
    async fn call(&self, cx: ToolCx, input: Value) -> Result<ToolOutput, ToolError> {
        let Some(tools) = self.sh.author.get() else {
            return Ok(ToolOutput::error("the flow module has not started"));
        };
        // The session the call is made in, on the instance its engine carries (the flow space's
        // when an engine does not say).
        let me = cx.session();
        let instance = if me.instance.is_empty() { self.sh.cfg.instance.as_str() } else { me.instance.as_str() };
        let session = format!("{instance}/{}", me.session_id);
        if let Some(why) = self.refused(&session, &input).await {
            return Ok(ToolOutput::error(why));
        }
        // A run's history records the conversation acting on it; what it saves or starts, the
        // conversation's session.
        let by = if RUN_TOOLS.contains(&self.name.as_str()) {
            Actor::new(CONVERSATION_KIND, session.clone())
        } else {
            Actor::agent(session.clone())
        };
        let reply = tools.call(&session, &self.name, input, &by).await;
        Ok(super::scenes::tool_output(reply))
    }
}

/// What the guide leaves to "the application", as Harnix does it: where flows live, who confirms,
/// whether commands run, what an outside approval needs. `dir`: a project's data directory; `one`:
/// one confirmation by the user passes (`FlowBuilder::one_approver`).
fn guide_notes(topic: Option<&str>, zh: bool, dir: &str, command_gates: bool, one: bool) -> Option<String> {
    let counting = match (one, zh) {
        (true, false) => "One confirmation by the user passes a `confirm` exit: `min`, `distinct`, `reject`, `not` and `separate` are not counted here (keep them for an application that counts votes), and a `who` role names no one Harnix checks. `binds` and `timeout` hold. For approval by several people, use `via: mcp`.",
        (false, false) => "Votes are counted as the exit says (`min`, `distinct`, `reject`, `not`, `separate`), every decision made here being the user's: the user's devices are one person, so a confirmation that counts distinct people counts them once. A `who` role names no one Harnix checks. For approval by several people, use `via: mcp`.",
        (true, true) => "用户确认一次就过 `confirm` 出口：这里不计 `min`、`distinct`、`reject`、`not`、`separate`（留给要计票的应用），`who` 的角色 Harnix 不核对。`binds` 和 `timeout` 照样起作用。要多人审批，用 `via: mcp`。",
        (false, true) => "照出口写的计票（`min`、`distinct`、`reject`、`not`、`separate`），这里做的每个决定都是用户的：用户的几台设备算一个人，按不同的人计票时只算一票。`who` 的角色 Harnix 不核对。要多人审批，用 `via: mcp`。",
    };
    let commands = match (command_gates, zh) {
        (true, false) => "Commands are on here: a command gate, a plan's runs and a bundle's `flow.exec` run in the engine's sandbox — in a trusted project only, reading the project, writing nothing it does not declare (`writable`), off the network unless declared (`network`), never given the application's credentials.",
        (false, false) => "Commands are off here (the application's switch for every process a project or a bundle defines): a command gate is an error, a bundle's `flow.exec` throws — write `check` or `script` gates.",
        (true, true) => "这里命令是打开的：命令门禁、plan 的命令、包脚本的 `flow.exec` 都在引擎的沙箱里跑——只在受信的项目里，读项目、只写声明的目录（`writable`）、不声明 `network` 就不联网，拿不到应用的凭据。",
        (false, true) => "这里命令是关着的（应用对项目和包定义的一切进程的总开关）：命令门禁是 error，包脚本的 `flow.exec` 会抛错——用 `check` 或 `script` 门禁。",
    };
    let text = match (topic, zh) {
        (None, false) => format!(
            "## In Harnix\n\n\
             - Flows and parts are saved in the application's packs, or — for a flow of one project — in the project's `{dir}/flows/` (committed with it; read and written only while the project is trusted). A bundle is a directory there: `<bundle>/bundle.yaml` with its flows and parts.\n\
             - A bundle's run keeps its files in the project's directory of artifacts (`runs/<run>/` there); one that finished is archived in `<bundle>/archive/` beside the bundle's data.\n\
             - Confirming, rejecting, forcing and releasing a station are the user's, in the flow space (the run's station, or the card in its session): you have no tool for them. Tell the user what waits.\n\
             - {commands}\n\
             - Read `flow_guide {{topic: \"gates\"}}` before writing a gate, `flow_guide {{topic: \"confirm\"}}` when someone must approve."
        ),
        (None, true) => format!(
            "## 在 Harnix 里\n\n\
             - 流程和件存在应用的包里；只给一个项目用的存在项目的 `{dir}/flows/`（随项目提交，项目受信才读、才写）。流程包是那里的一个目录：`<包>/bundle.yaml` 和它的流程、件。\n\
             - 包的运行把文件放在项目的制品目录里（其中的 `runs/<运行>/`）；结束了的归档进包的数据目录旁的 `<包>/archive/`。\n\
             - 确认、驳回、强制放行、放行搁置的站都由用户在流程 space 里做（运行的站，或它会话里的卡片）：你没有这些工具，告诉用户在等什么。\n\
             - {commands}\n\
             - 写门禁前读 `flow_guide {{topic: \"gates\"}}`；要人批的读 `flow_guide {{topic: \"confirm\"}}`。"
        ),
        (Some("gates"), false) => format!(
            "## In Harnix\n\n- {commands}\n- `flow_gate_try` is not read-only: a command gate it tries runs its command.\n- A plugin may bring checks of its own (`[x-harnix-flows.gates]` in its `plugin.toml`): a `host` gate, or a script gate's `function:`, names them as the catalog lists them."
        ),
        (Some("gates"), true) => format!(
            "## 在 Harnix 里\n\n- {commands}\n- `flow_gate_try` 不是只读的：试命令门禁会跑它的命令。\n- 插件可以带自己的检查（它 `plugin.toml` 里的 `[x-harnix-flows.gates]`）：`host` 门禁或 script 门禁的 `function:` 按目录里列的名字用它们。"
        ),
        (Some("confirm"), false) => format!(
            "## In Harnix\n\n\
             - The one who confirms is the user, in the flow space, on any device they paired; it is recorded as the user (`person:user`).\n\
             - {counting}\n\
             - A `via: mcp` station is decided by its approval system alone; nobody approves it in Harnix. Its `mcp.server` is an MCP server configured in Harnix's engine settings for the run's project (the project trusted, the server signed in); its tools are called through the engine."
        ),
        (Some("confirm"), true) => format!(
            "## 在 Harnix 里\n\n\
             - 确认的人是用户，在他配对过的任何设备上、在流程 space 里确认；记成用户（`person:user`）。\n\
             - {counting}\n\
             - `via: mcp` 的站只由审批系统决定，在 Harnix 里谁都不能代批。它的 `mcp.server` 是 Harnix 引擎设置里给这个运行的项目配好的 MCP server（项目受信、已登录），工具经引擎调用。"
        ),
        _ => return None,
    };
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_guide_is_told_how_harnix_does_what_it_leaves_to_the_application() {
        let n = guide_notes(None, false, ".harnix", false, true).unwrap();
        assert!(n.contains(".harnix/flows/") && n.contains("flow space") && n.contains("Commands are off"), "{n}");
        assert!(guide_notes(None, true, ".acme", true, true).unwrap().contains(".acme/flows/"));
        assert!(guide_notes(Some("gates"), false, ".harnix", true, true).unwrap().contains("not read-only"));
        let c = guide_notes(Some("confirm"), false, ".harnix", true, true).unwrap();
        assert!(c.contains("One confirmation by the user passes") && c.contains("MCP server") && !c.contains("roles.yaml"), "{c}");
        let c = guide_notes(Some("confirm"), true, ".harnix", true, false).unwrap();
        assert!(c.contains("照出口写的计票") && c.contains("只算一票"), "{c}");
        assert!(guide_notes(Some("deliver"), false, ".harnix", true, true).is_none());
    }

    #[test]
    fn the_scene_offers_the_librarys_tools_and_none_is_asked_about() {
        let sh = Arc::new(Shared::for_tests());
        let layer = author_scene(SceneBase::builtin("harnix"), sh);
        let p = layer.parts();
        let told: Vec<(&str, bool)> = p.tools.iter().map(|t| (t.spec().name(), t.spec().is_read_only())).collect();
        assert_eq!(told, AUTHOR_TOOLS, "the library's tools, in its order");
        let timeout = |n: &str| p.tools.iter().find(|t| t.spec().name() == n).unwrap().spec().call_timeout().map(|d| d.as_secs());
        assert_eq!(timeout(TOOL_GATE_TRY), Some(1830), "a command gate runs up to 1800 s");
        let library: Vec<String> = crate::author::tool_specs().into_iter().map(|t| t.name).collect();
        let offered: Vec<&String> = library.iter().filter(|n| AUTHOR_TOOLS.iter().any(|(a, _)| a == n)).collect();
        assert_eq!(offered.len(), AUTHOR_TOOLS.len(), "each one the library's");
        // No tool decides for a person.
        for decided in ["flow_confirm", "flow_force", "flow_release"] {
            assert!(!told.iter().any(|(n, _)| *n == decided), "{decided}");
        }
        assert_eq!((p.interactive, p.auto_name, p.requires_project), (Some(true), Some(false), Some(false)));
        // A change is checked as it runs, not approved: only what runs code, or a run, asks the person.
        for tool in p.tools {
            // Before the engine is there nothing is known of a gate: asked.
            let asks = [TOOL_START, TOOL_GATE_TRY].contains(&tool.spec().name());
            let got = tool.permission(&json!({"flow": "f", "run": "r-1"}));
            assert_eq!(matches!(got, Permission::Ask(_)), asks, "{}", tool.spec().name());
            assert!(asks || got == Permission::Allow, "{}", tool.spec().name());
        }
        let live = author_scene(SceneBase::builtin("harnix"), started());
        let p = live.parts();
        let permission = |tool: &str, input: Value| p.tools.iter().find(|t| t.spec().name() == tool).unwrap().permission(&input);
        for runs_code in [
            json!({"text": "{name: x, kind: command, command: make, network: true, env: [GITHUB_TOKEN]}"}),
            json!({"text": "{name: x, kind: script, script: s}", "script": "export default 1"}),
            json!({"gate": "nowhere-listed"}),
        ] {
            assert!(matches!(permission(TOOL_GATE_TRY, runs_code.clone()), Permission::Ask(_)), "{runs_code}");
        }
        assert_eq!(permission(TOOL_GATE_TRY, json!({"text": "{name: x, kind: check, check: files, paths: [a.txt]}"})), Permission::Allow);
    }

    #[tokio::test]
    async fn before_the_extension_starts_a_tool_says_so() {
        let layer = author_scene(SceneBase::builtin("harnix"), Arc::new(Shared::for_tests()));
        let out = layer.parts().tools[0].call(ToolCx::new("nobody", "t"), json!({})).await.unwrap();
        assert!(out.is_error() && out.content().contains("has not started"));
    }

    /// A module with an engine over `MemPacks` and its project packs, a runner and the authoring
    /// tools, before start (no context: a project's trust is what the test sets).
    fn started() -> Arc<Shared> {
        started_over(Arc::new(crate::MemStore::new()))
    }

    fn started_over(store: Arc<dyn crate::RunStore>) -> Arc<Shared> {
        let sh = Arc::new(Shared::for_tests());
        let cfg = crate::runner::RunnerConfig {
            profiles: vec!["flow-harnix".into()],
            guarded: vec![],
            trust: sh.projects.clone(),
            ..Default::default()
        };
        let packs = Arc::new(crate::runner::CatalogPacks::over(
            &cfg,
            vec![],
            Arc::new(crate::MemPacks::new().skill("look", "Look.").writable()),
        ));
        packs.set_layout(super::super::layout(std::path::Path::new("/state/ext/flow/data")));
        let engine = Arc::new(crate::Engine::new(store, packs.clone()));
        let _ = sh.engine.set(engine.clone());
        let runner = crate::runner::Runner::new(engine, super::super::host::HarnixSessionHost::new(sh.clone()), cfg);
        let sandbox = Arc::new(crate::Sandbox::new(packs, Default::default()));
        let _ = sh.author.set(Arc::new(crate::author::AuthorTools::new(&runner, sandbox, HarnixAuthorHost::new(sh.clone()))));
        let _ = sh.runner.set(runner);
        sh
    }

    async fn call(sh: &Arc<Shared>, tool: &str, session: &str, input: Value) -> ToolOutput {
        let spec = crate::author::tool_specs().into_iter().find(|t| t.name == tool).unwrap();
        let cx = ToolCx::new(session, "t1").with_instance("main");
        AuthorTool::new(spec, sh.clone()).call(cx, input).await.unwrap()
    }

    /// A store whose list of runs fails.
    struct NoList(crate::MemStore);

    #[async_trait::async_trait]
    impl crate::RunStore for NoList {
        async fn alloc_id(&self, flow: &str) -> Result<String, crate::StoreError> {
            self.0.alloc_id(flow).await
        }
        async fn load(&self, run: &str) -> Result<Option<crate::RunRecord>, crate::StoreError> {
            self.0.load(run).await
        }
        async fn list(&self, _: &crate::RunQuery) -> Result<Vec<crate::RunSummary>, crate::StoreError> {
            Err(crate::StoreError::Other("disk gone".into()))
        }
        async fn commit(&self, cs: &crate::ChangeSet) -> Result<(), crate::StoreError> {
            self.0.commit(cs).await
        }
        async fn history(&self, run: &str) -> Result<Vec<crate::History>, crate::StoreError> {
            self.0.history(run).await
        }
    }

    #[tokio::test]
    async fn a_flow_is_not_changed_or_deleted_when_its_runs_cannot_be_looked_up() {
        let sh = started_over(Arc::new(NoList(crate::MemStore::new())));
        let yaml = "name: fresh\nstations: [{id: a, exit: [{kind: confirm}]}]";
        let out = call(&sh, TOOL_CREATE, "s1", json!({"yaml": yaml})).await;
        assert!(!out.is_error(), "{}", out.content());
        for tool in [TOOL_UPDATE, TOOL_DELETE] {
            let out = call(&sh, tool, "s1", json!({"flow": "fresh", "yaml": yaml})).await;
            assert!(out.is_error() && out.content().contains("cannot be looked up"), "{tool}: {}", out.content());
        }
        assert!(sh.engine().unwrap().packs().flow("fresh").is_some(), "still there");
    }

    #[tokio::test]
    async fn before_the_runner_is_there_a_tool_that_changes_something_is_refused() {
        let sh = Arc::new(Shared::for_tests());
        let tool = |name: &str| {
            let spec = crate::author::tool_specs().into_iter().find(|t| t.name == name).unwrap();
            AuthorTool::new(spec, sh.clone())
        };
        let why = tool(TOOL_UPDATE).refused(&"main/s1".to_string(), &json!({"flow": "f"})).await;
        assert!(why.is_some_and(|w| w.contains("has not started")));
        let why = tool(TOOL_CREATE).refused(&"main/s1".to_string(), &json!({})).await;
        assert!(why.is_some());
        assert_eq!(tool(TOOL_LIST).refused(&"main/s1".to_string(), &json!({})).await, None, "a read is not held");
    }

    #[tokio::test]
    async fn a_change_acts_only_on_the_selected_flow_and_creating_one_selects_it() {
        let sh = started();
        let yaml = "name: fresh\nstations: [{id: a, exit: [{kind: confirm}]}]";
        // Nothing selected: the person is asked to select one.
        let out = call(&sh, TOOL_UPDATE, "s1", json!({"flow": "fresh", "yaml": yaml})).await;
        assert!(out.is_error() && out.content() == NO_FOCUS, "{}", out.content());
        let out = call(&sh, TOOL_CREATE, "s1", json!({"yaml": yaml})).await;
        assert!(out.content().contains("\"current\": \"fresh\""), "{}", out.content());
        assert_eq!(sh.focus("main", "s1").as_deref(), Some("fresh"));
        // Another flow named than the selected one: nothing done.
        sh.engine().unwrap().packs().save_flow("name: other\nstations: [{id: a, exit: [{kind: confirm}]}]").unwrap();
        let out = call(&sh, TOOL_DELETE, "s1", json!({"flow": "other"})).await;
        assert!(out.is_error() && out.content().contains("changed to `fresh`"), "{}", out.content());
        // Deleted: no longer selected.
        let out = call(&sh, TOOL_DELETE, "s1", json!({"flow": "fresh"})).await;
        assert!(!out.is_error(), "{}", out.content());
        assert_eq!(sh.focus("main", "s1"), None);
    }

    /// A flow with a run not over is neither changed nor deleted; once it is over, it is.
    #[tokio::test]
    async fn a_flow_with_runs_not_over_is_not_changed_or_deleted() {
        let sh = started();
        let yaml = "name: busy\nstations: [{id: a, exit: [{kind: confirm}]}]";
        let engine = sh.engine().unwrap();
        engine.packs().save_flow(yaml).unwrap();
        let input = crate::CreateIn { flow: "busy".into(), subject: "s".into(), ..Default::default() };
        let o = engine.create(input, Actor::device("d")).await.unwrap();
        let run = o.value["run"].as_str().unwrap().to_string();
        sh.set_focus("main", "s1", Some("busy".into()));
        let out = call(&sh, TOOL_DELETE, "s1", json!({"flow": "busy"})).await;
        assert!(out.is_error() && out.content().contains("not over") && out.content().contains(&run), "{}", out.content());
        let out = call(&sh, TOOL_UPDATE, "s1", json!({"yaml": yaml})).await;
        assert!(out.is_error() && out.content().contains("not over"), "{}", out.content());
        // Looking is not changing.
        assert!(!call(&sh, TOOL_SHOW, "s1", json!({})).await.is_error());
        engine.cancel(&run, "done with it", Actor::device("d")).await.unwrap();
        let out = call(&sh, TOOL_DELETE, "s1", json!({"flow": "busy"})).await;
        assert!(!out.is_error(), "{}", out.content());
    }

    #[tokio::test]
    async fn a_flow_created_for_a_project_is_saved_in_it_and_the_conversation_stays_there() {
        let sh = started();
        let root = tempfile::tempdir().unwrap();
        let at = root.path().to_str().unwrap().to_string();
        let yaml = "name: fresh\nstations: [{id: a, executor: {kind: session, scene: flow-harnix}, skill: house, output: {type: object}, exit: [{kind: output}]}]";
        let parts = json!([{"kind": "skill", "name": "house", "text": "The house way."}]);
        // The project's own flows, in its `.harnix/`. Tasks' tools are kept out of that directory
        // (`judge_under`'s reserved); `flow_create` is the module's own tool, which nothing judges.
        let dir = crate::project_pack_dir(root.path(), &super::super::layout(std::path::Path::new("/state/ext/flow/data")));
        assert_eq!(dir, root.path().join(".harnix/flows"));

        // Not trusted: nothing is written in it.
        let out = call(&sh, TOOL_CREATE, "s1", json!({"yaml": yaml, "parts": parts, "project_root": at})).await;
        assert!(out.is_error() && out.content().contains("not trusted"), "{}", out.content());
        assert!(!dir.exists());
        assert!(sh.conversation_project("main", "s1").is_none(), "refused: the conversation is not moved");

        sh.projects.set(&at, true);
        let out = call(&sh, TOOL_CREATE, "s1", json!({"yaml": yaml, "parts": parts, "project_root": at})).await;
        assert!(!out.is_error() && out.content().contains("\"saved\": true"), "{}", out.content());
        assert!(dir.join("fresh.yaml").is_file() && dir.join("skills/house/SKILL.md").is_file());
        let engine = sh.engine().unwrap();
        assert!(engine.packs().flow("fresh").is_none() && engine.packs().skill("house").is_none(), "only the project has them");
        assert_eq!(sh.conversation_project("main", "s1").as_deref(), Some(at.as_str()));

        // The conversation lists and changes the project's, and saves there.
        let list: Value = serde_json::from_str(call(&sh, TOOL_LIST, "s1", json!({})).await.content()).unwrap();
        assert_eq!(list["project"], at);
        assert!(list["flows"].as_array().unwrap().iter().any(|f| f["name"] == "fresh" && f["origin"] == "project"));
        let out = call(&sh, TOOL_PART_SET, "s1", json!({"kind": "rule", "name": "tone", "text": "# Tone"})).await;
        assert!(!out.is_error(), "{}", out.content());
        assert!(dir.join("rules/tone.md").is_file());
        // Validation as ever; a name that would leave the directory is not a name.
        let out = call(&sh, TOOL_PART_SET, "s1", json!({"kind": "rule", "name": "../../x", "text": "# X"})).await;
        assert!(out.is_error(), "{}", out.content());
        assert!(!root.path().join("x.md").exists() && !root.path().join(".harnix/x.md").exists());
        let bad = "name: worse\nstations: [{id: a, executor: {kind: session, scene: flow-harnix}, skill: nowhere, output: {type: object}, exit: [{kind: output}]}]";
        let out = call(&sh, TOOL_CREATE, "s1", json!({"yaml": bad})).await;
        assert!(out.content().contains("\"saved\": false"), "{}", out.content());
        assert!(!dir.join("worse.yaml").exists());

        // Another conversation is not in the project.
        let list: Value = serde_json::from_str(call(&sh, TOOL_LIST, "s2", json!({})).await.content()).unwrap();
        assert!(list["project"].is_null());
        assert!(!list["flows"].as_array().unwrap().iter().any(|f| f["name"] == "fresh"));
    }
}
