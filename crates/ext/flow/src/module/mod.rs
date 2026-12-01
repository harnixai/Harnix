//! The Harnix extension: the flow library's runner wired to Harnix's sessions, the application's
//! code, native tools, methods and topics.
//!
//! ```text
//! mod.rs       Flow, its builder, FlowHandle; the Extension impl (spaces, engine, start, stop)
//! state.rs     what the extension's methods, scenes, topics and host share
//! host.rs      HarnixSessionHost: the runner's sessions, through the hub
//! exec.rs      HarnixExec: every process the library starts, in the engine's sandbox (`exec.run`)
//! approvals.rs HarnixApprovals: a `via: mcp` confirmation's tools, through the engine (`mcp.callTool`)
//! authorize.rs HarnixAuthorizer: who decides what a person decides; the person a decision is (the user)
//! plugin_packs.rs, plugin_gates.rs   what plugins bring: packs, gates, program steps
//! hooks.rs     HarnixWebhooks: how a flow's webhooks go out
//! scenes.rs    the scene wrappers: flow-* (flow_state, flow_submit, flow_propose, flow_command)
//! author.rs    flow-author: the library's authoring tools in a scene, a conversation's focus
//! methods.rs   flow.* — the device methods; bundles.rs their bundles' (commands, doctor, archives)
//! goto.rs      what "go to this station" does
//! publish.rs   the topics: `run`, `runs`, `defs`, `focus`, `dry_runs`
//! ```
//!
//! What runs a run is the library's `Runner` (`harnix_flow::runner`): it opens sessions where a
//! station places them, judges each tool call of a task against its permissions, takes the hand-in,
//! runs gates, posts hooks, projects the run into its project. This extension gives it Harnix's
//! sessions (`host.rs`), the application's packs, programs and gates, and tells Harnix what changed.
//!
//! An application registers it like any extension:
//!
//! ```no_run
//! # use std::sync::Arc;
//! # use harnix_ext_flow::{Flow, MemPacks};
//! # use harnix_ext::engine::SceneBase;
//! let flow = Flow::builder()
//!     .packs(MemPacks::new().flow("name: demo\nstations: [{id: a, exit: [{kind: confirm}]}]"))
//!     .scene(SceneBase::builtin("harnix"))   // offered to definitions as `flow-harnix`
//!     .build();
//! let handle = flow.handle();  // the kernel from Rust, once the extension has started
//! # let _ = (flow, handle);
//! ```

mod approvals;
mod author;
mod authorize;
mod bundles;
mod exec;
mod goto;
mod hooks;
mod host;
mod methods;
mod plugin_gates;
mod plugin_packs;
mod publish;
mod scenes;
mod state;

use std::path::Path;
use std::sync::{Arc, Mutex};

use harnix_ext::engine::{InstanceTemplate, SceneBase, SceneLayer};
use harnix_ext::{caps, catalog, Extension, ExtensionContext, Manifest, Registrar, SpaceDecl};
use serde_json::json;
use tokio::sync::broadcast;

use crate::dryrun::{Sandbox, SandboxConfig};
use crate::kernel::engine::{Engine, DEFAULT_LEASE_MS};
use crate::kernel::host::{Approvals, Authorizer, Event, Exec, Gates, Outcome, Packs, Programs, RunStore, Tools, WorkItem};
use crate::kernel::FlowError;
use crate::runner::{CatalogPacks, EndError, HookTransport, MainRecordingFn, RecordingFn, Runner, RunnerConfig};
use crate::store::FileStore;

pub use crate::kernel::protocol::matches_any;
pub use crate::runner::DEFAULT_GUARDED;
pub use author::{AUTHOR_PROMPT, AUTHOR_SCENE, AUTHOR_TOOLS, NO_FOCUS};
pub use authorize::{person, HarnixAuthorizer, USER};
pub use exec::ENV_DENY;
pub use hooks::HarnixWebhooks;
pub use scenes::{SESSION_TOOLS, TOOL_COMMAND, TOOL_PROPOSE, TOOL_STATE, TOOL_SUBMIT};
pub use state::{session_name, session_ref};

use state::{Config, ConversationRecordingFn, Shared};

/// The extension's id: methods and topics are `flow.*`, its templates `flow.<id>`.
pub const EXTENSION_ID: &str = "flow";

/// What a run's worktree branch is named under in Harnix: `harnix/flow/<run>`, apart from the
/// engine's own `harnix/worktree-*`. A branded product's is `<its lowercase name>/flow`.
pub const BRANCH_PREFIX: &str = "harnix/flow";

/// Set to `1`, every run not over is pinned afresh to its flow as the packs hold it when the
/// extension starts (`Engine::repin`): for developing a bundle against a long run, never a method
/// or a model's tool.
pub const DEV_REPIN: &str = "HARNIX_DEV_REPIN";

/// The directories of a project's data directory (`.harnix/`) the engine's sandbox lets a session
/// write, in the engine's `state/`: a task's own there, where the rest of the directory is the
/// application's.
pub const AGENT_DIRS: &[&str] = &["state/scratchpad", "state/memory"];

/// The prefix of the HTTP headers a webhook delivery carries: `X-Harnix-Event`, `-Delivery`,
/// `-Timestamp`, `-Signature`.
pub const HOOK_HEADERS: &str = "X-Harnix";

/// Where the extension keeps what it writes for a project, from the product's names and its data
/// directory: the project's data directory (`.harnix/`, a branded product's `.<product_id>/`,
/// shared with the engine), runs' worktrees in `<data>/worktrees/<run>` on `<product>/flow/<run>`
/// ([`BRANCH_PREFIX`] in Harnix). An extension is handed only its own directory, so the worktrees
/// are there rather than beside the engine's state. A run's commits begin with the product's name
/// (`Harnix run`), as they land in the user's history. A bundle's runs and its data are in the
/// project's directory of artifacts — `artifacts`, by default the product's id (`harnix/`); with
/// none, a bundle's run works in its output directory as any run does.
pub(crate) fn project_layout(
    names: &harnix_ext::engine::ProductNames,
    data_dir: &Path,
    artifacts: Option<&str>,
) -> crate::ProjectLayout {
    let layout = crate::ProjectLayout::new(names.project_dir(), data_dir.join("worktrees"), format!("{}/flow", names.product_id()))
        .with_agent_dirs(AGENT_DIRS.iter().copied())
        .with_commit_word(format!("{} run", names.product_name()));
    match artifacts {
        Some(dir) => layout.with_artifacts_dir(dir),
        None => layout,
    }
}

/// Harnix's own layout, with no brand and its default directory of artifacts: what the tests take.
#[cfg(test)]
pub(crate) fn layout(data_dir: &Path) -> crate::ProjectLayout {
    let names = harnix_ext::engine::ProductNames::default();
    project_layout(&names, data_dir, Some(&names.product_id()))
}

/// `spec`, with `set` applied when there is a value to set.
pub(crate) fn spec_with<T>(
    spec: harnix_ext::SessionSpec,
    value: Option<T>,
    set: impl FnOnce(harnix_ext::SessionSpec, T) -> harnix_ext::SessionSpec,
) -> harnix_ext::SessionSpec {
    match value {
        Some(value) => set(spec, value),
        None => spec,
    }
}

/// A lock, taken whatever a thread that panicked holding it left: what is under these is written
/// whole or not at all.
pub(crate) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The instance the flow space's sessions run on, and where a station's session goes when it
/// names no instance or template and stays in the flow's space. `Extension::register` contributes
/// to it alone, so the wrapped scenes and `flow-author` exist only there.
pub const FLOW_INSTANCE: &str = "main";

type MakeStore = Box<dyn FnOnce(&Path) -> Arc<dyn RunStore> + Send>;
type MakePacks = Box<dyn FnOnce(&Path) -> Arc<dyn Packs> + Send>;

/// Where runs are stored: given, or made from the extension's data directory at start.
enum StoreSpec {
    Ready(Arc<dyn RunStore>),
    Lazy(MakeStore),
}

/// What the runner is built with at start, kept from the builder until then.
struct RunnerParts {
    programs: Arc<dyn Programs>,
    gates: Arc<dyn Gates>,
    approvals: Arc<dyn Approvals>,
    command_gates: bool,
    exec: Arc<dyn Exec>,
    env_deny: Vec<String>,
    guarded: Vec<String>,
    recording: Option<RecordingFn>,
    main_recording: Option<MainRecordingFn>,
    hook_transport: Arc<dyn HookTransport>,
    lease_ms: u64,
    tick_ms: u64,
}

impl RunnerParts {
    fn config(&self, sh: &Arc<Shared>) -> RunnerConfig {
        RunnerConfig {
            profiles: sh.cfg.scenes.clone(),
            submit_profiles: sh.cfg.scenes.iter().cloned().collect(),
            main_profile: sh.cfg.main_scene.clone(),
            project_profiles: sh.cfg.project_scenes.clone(),
            guarded: self.guarded.clone(),
            command_gates: self.command_gates,
            exec: Some(self.exec.clone()),
            env_deny: self.env_deny.clone(),
            lease_ms: self.lease_ms,
            tick_ms: self.tick_ms,
            hook_headers: HOOK_HEADERS.into(),
            recording: self.recording.clone(),
            main_recording: self.main_recording.clone(),
            programs: Some(self.programs.clone()),
            gates: Some(self.gates.clone()),
            approvals: Some(self.approvals.clone()),
            hook_transport: Some(self.hook_transport.clone()),
            trust: sh.projects.clone(),
        }
    }
}

/// The flow extension. Build it with [`Flow::builder`], register it with the application.
pub struct Flow {
    sh: Arc<Shared>,
    store: Mutex<Option<StoreSpec>>,
    packs: Arc<CatalogPacks>,
    lazy_packs: Mutex<Option<MakePacks>>,
    /// The plugins' gates and steps, and the application's packs under them once given.
    plugin_calls: Arc<plugin_gates::PluginCalls>,
    tools: Option<Arc<dyn Tools>>,
    auth: Option<Arc<dyn Authorizer>>,
    /// One confirmation by the user passes ([`FlowBuilder::one_approver`]).
    one_approver: bool,
    scenes: Vec<SceneLayer>,
    author: SceneLayer,
    templates: Vec<InstanceTemplate>,
    runner: Mutex<Option<RunnerParts>>,
    /// The directory of artifacts as the builder said ([`FlowBuilder::artifacts_dir`]).
    artifacts_dir: Option<Option<String>>,
    /// Every kernel event, for [`FlowHandle::subscribe`] before and after the runner starts.
    events: broadcast::Sender<Event>,
    /// Why the extension must not start: a guarded-tool pattern no permission rule can say.
    config_error: Option<String>,
}

impl Flow {
    pub fn builder() -> FlowBuilder {
        FlowBuilder::default()
    }

    /// The kernel from Rust, for the application.
    pub fn handle(&self) -> FlowHandle {
        FlowHandle { sh: self.sh.clone(), events: self.events.clone() }
    }
}

/// [`Flow`], from parts.
pub struct FlowBuilder {
    store: Option<StoreSpec>,
    packs: Option<Arc<dyn Packs>>,
    lazy_packs: Option<MakePacks>,
    /// Each base, and whether its sessions need a project (`None`: as the base says).
    scenes: Vec<(SceneBase, Option<bool>)>,
    author: Option<SceneBase>,
    templates: Vec<InstanceTemplate>,
    ensure_ms: u64,
    programs: Option<Arc<dyn Programs>>,
    gates: Option<Arc<dyn Gates>>,
    approvals: Option<Arc<dyn Approvals>>,
    tools: Option<Arc<dyn Tools>>,
    command_gates: bool,
    exec: Option<Arc<dyn Exec>>,
    exec_unconfined: bool,
    env_deny: Vec<String>,
    /// The directory of artifacts: `None` the product's id, `Some(None)` none.
    artifacts_dir: Option<Option<String>>,
    auth: Option<Arc<dyn Authorizer>>,
    one_approver: bool,
    space: String,
    guarded: Vec<String>,
    recording: Option<RecordingFn>,
    main_recording: Option<MainRecordingFn>,
    conversation_recording: Option<ConversationRecordingFn>,
    main_scene: Option<String>,
    hook_transport: Option<Arc<dyn HookTransport>>,
    lease_ms: u64,
    tick_ms: u64,
}

impl Default for FlowBuilder {
    fn default() -> Self {
        Self {
            store: None,
            packs: None,
            lazy_packs: None,
            scenes: vec![],
            author: None,
            templates: vec![],
            ensure_ms: 60_000,
            programs: None,
            gates: None,
            approvals: None,
            tools: None,
            command_gates: false,
            exec: None,
            exec_unconfined: false,
            env_deny: ENV_DENY.iter().map(|s| s.to_string()).collect(),
            artifacts_dir: None,
            auth: None,
            one_approver: true,
            space: "flow".into(),
            guarded: DEFAULT_GUARDED.iter().map(|s| s.to_string()).collect(),
            recording: None,
            main_recording: None,
            conversation_recording: None,
            main_scene: None,
            hook_transport: None,
            lease_ms: DEFAULT_LEASE_MS,
            tick_ms: 1000,
        }
    }
}

/// The engine's own scenes, the ones a flow offers when the application gives none: `harnix` (the
/// main scene), `code` and `mini`, each with whether its sessions need a project (`code`'s do).
/// Attended, as the wrapper is: the runner answers a flow session's asks in place of a person, so
/// they must reach the host. A flow session lists no questions to put, so it has no
/// `AskUserQuestion`.
pub fn builtin_scenes() -> Vec<(SceneBase, bool)> {
    vec![
        (SceneBase::builtin("harnix"), false),
        (SceneBase::builtin("code"), true),
        (SceneBase::builtin("mini"), false),
    ]
}

impl FlowBuilder {
    /// Where runs live. Without one, a [`FileStore`] in the extension's data directory (`runs/`).
    pub fn store(mut self, store: impl RunStore + 'static) -> Self {
        self.store = Some(StoreSpec::Ready(Arc::new(store)));
        self
    }

    /// A store made at start from the extension's data directory, which is not known before.
    pub fn store_with<S, F>(mut self, make: F) -> Self
    where
        S: RunStore + 'static,
        F: FnOnce(&Path) -> S + Send + 'static,
    {
        self.store = Some(StoreSpec::Lazy(Box::new(move |dir: &Path| Arc::new(make(dir)) as Arc<dyn RunStore>)));
        self
    }

    /// Definitions, skills and the catalog.
    pub fn packs(mut self, packs: impl Packs + 'static) -> Self {
        self.packs = Some(Arc::new(packs));
        self
    }

    pub fn packs_arc(mut self, packs: Arc<dyn Packs>) -> Self {
        self.packs = Some(packs);
        self
    }

    /// Packs made at start from the extension's data directory — a writable layer there, say:
    /// `DirPacks::writable(dir.join("packs")).with_builtin(…)`.
    pub fn packs_with<P, F>(mut self, make: F) -> Self
    where
        P: Packs + 'static,
        F: FnOnce(&Path) -> P + Send + 'static,
    {
        self.lazy_packs = Some(Box::new(move |dir: &Path| Arc::new(make(dir)) as Arc<dyn Packs>));
        self
    }

    /// A scene stations may run sessions in. It is offered as `flow-<id>`: the same scene
    /// with the flow's native tools added (its sessions hand in with `flow_submit`). Repeatable.
    /// Given none, the extension offers the engine's own ones ([`builtin_scenes`]): `flow-harnix`,
    /// `flow-code` and `flow-mini`, with `flow-harnix` the main scene.
    pub fn scene(mut self, base: SceneBase) -> Self {
        self.scenes.push((base, None));
        self
    }

    /// [`FlowBuilder::scene`], for a scene whose sessions work in a project: a run's session in it
    /// gets a workspace directory of the run's own.
    pub fn project_scene(mut self, base: SceneBase) -> Self {
        self.scenes.push((base, Some(true)));
        self
    }

    /// The scene `flow-author` wraps — the flow space's conversations. The engine's harnix scene
    /// when not given.
    pub fn author_scene(mut self, base: SceneBase) -> Self {
        self.author = Some(base);
        self
    }

    /// A template of the extension's own, which stations may name as `flow.<id>` (the hub lets an
    /// extension build only from its own templates and the profile's). Repeatable.
    pub fn template(mut self, template: InstanceTemplate) -> Self {
        self.templates.push(template);
        self
    }

    /// How long a station's template instance may take to be ready; a minute by default.
    pub fn ensure_ms(mut self, ms: u64) -> Self {
        self.ensure_ms = ms.max(1000);
        self
    }

    /// The application's program steps (`kind: program`), each name also in the catalog's
    /// `steps`. A step the catalog does not list is a plugin's, when one brings it
    /// (`[x-harnix-flows.steps]`), before this.
    pub fn programs(mut self, p: impl Programs + 'static) -> Self {
        self.programs = Some(Arc::new(p));
        self
    }

    /// The application's own checks, which `host` gates and script gates' `function:` name (each
    /// name also in the catalog's `gates`). A check the catalog does not list is a plugin's, when
    /// one brings it (`[x-harnix-flows.gates]`), before this.
    pub fn gates(mut self, g: impl Gates + 'static) -> Self {
        self.gates = Some(Arc::new(g));
        self
    }

    /// How a `confirm` exit `via: mcp` reaches its approval system, in place of the engine's
    /// `mcp.callTool` with the MCP servers the engine has configured.
    pub fn approvals(mut self, a: Arc<dyn Approvals>) -> Self {
        self.approvals = Some(a);
        self
    }

    /// Read-only application tools `tool` gates call.
    pub fn tools(mut self, t: impl Tools + 'static) -> Self {
        self.tools = Some(Arc::new(t));
        self
    }

    /// Let the processes projects and bundles define run — `command` gates, a plan's runs, a
    /// bundle script's `flow.exec`: each then runs in the engine's sandbox (`exec.run`), reading
    /// what the sandbox lets it read, writing only what its profile names, off the network unless
    /// it says otherwise, for at most half an hour. Off unless turned on.
    pub fn command_gates(mut self, on: bool) -> Self {
        self.command_gates = on;
        self
    }

    /// Where the library's processes run, in place of the engine's sandbox: the application's own
    /// confinement, or a test's.
    pub fn exec(mut self, exec: Arc<dyn Exec>) -> Self {
        self.exec = Some(exec);
        self
    }

    /// Run a process outside the sandbox where the engine's sandbox cannot hold it on this machine
    /// (Linux without `bwrap`), rather than refuse it. Off by default: such a process is refused.
    pub fn exec_unconfined(mut self, allow: bool) -> Self {
        self.exec_unconfined = allow;
        self
    }

    /// Names to deny besides [`ENV_DENY`], which always applies: the variables no process of a
    /// project or a bundle is given, whatever it names. A name ending in `*` is a prefix, one
    /// starting with `*` a suffix; matched in any case.
    pub fn env_deny<I, S>(mut self, patterns: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.env_deny.extend(patterns.into_iter().map(Into::into));
        self
    }

    /// The deny list as given, [`ENV_DENY`] left out: for an application that knows better than
    /// the library which of its variables are credentials.
    pub fn env_deny_replace<I, S>(mut self, patterns: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.env_deny = patterns.into_iter().map(Into::into).collect();
        self
    }

    /// The project's directory of artifacts, where a bundle's runs and its data go
    /// (`<dir>/runs/<run>/`, `<dir>/<bundle>/`): by default the product's id (`harnix`); `None`
    /// keeps none, and a bundle's run works in its output directory as any run does.
    pub fn artifacts_dir(mut self, dir: Option<impl Into<String>>) -> Self {
        self.artifacts_dir = Some(dir.map(Into::into));
        self
    }

    /// Who may do what, in place of [`HarnixAuthorizer`] (a person's decisions from people only,
    /// an outside approval from its system): an application that checks a confirmation's `who`
    /// gives its own.
    pub fn authorizer(mut self, a: impl Authorizer + 'static) -> Self {
        self.auth = Some(Arc::new(a));
        self
    }

    /// Whether one confirmation by the user passes a `confirm` exit (`Engine::with_one_approver`):
    /// on by default — in Harnix the person who decides is the user, and `min`, `distinct`,
    /// `reject`, `not` and `separate` are not counted. Off, they are, for an application whose
    /// people vote (with an [`FlowBuilder::authorizer`] that tells them apart). Either way
    /// approval by several people outside goes `via: mcp`.
    pub fn one_approver(mut self, on: bool) -> Self {
        self.one_approver = on;
        self
    }

    /// The space flow sessions belong to; `flow` by default.
    pub fn space(mut self, id: impl Into<String>) -> Self {
        self.space = id.into();
        self
    }

    /// The tools refused to a flow task unless one of its permissions allows them: a flow
    /// session asks about each, the runner answers, and the protocol layer names them. Only
    /// these are refused by default — an application whose sessions reach other writing tools
    /// (its own MCP tools, plugin tools) lists them here, by name or as a namespace group
    /// `ns__*`. By default the engine's own: [`DEFAULT_GUARDED`].
    pub fn guarded_tools<I, S>(mut self, patterns: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.guarded = patterns.into_iter().map(Into::into).collect();
        self
    }

    /// The recording a session task's session replays (tests and demos): ignored unless the
    /// process runs in replay.
    pub fn recording(mut self, f: impl Fn(&WorkItem) -> Option<String> + Send + Sync + 'static) -> Self {
        self.recording = Some(Arc::new(f));
        self
    }

    /// The recording a run's main session replays (tests and demos): ignored unless the process
    /// runs in replay. Every task in the main session takes its turns in that one recording.
    pub fn main_recording(mut self, f: impl Fn(&crate::RunRecord) -> Option<String> + Send + Sync + 'static) -> Self {
        self.main_recording = Some(Arc::new(f));
        self
    }

    /// The recording a flow's conversation replays (the flow's name; `""` for the general
    /// conversation) — tests and demos: ignored unless the process runs in replay.
    pub fn conversation_recording(mut self, f: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Self {
        self.conversation_recording = Some(Arc::new(f));
        self
    }

    /// The scene (an id given to [`FlowBuilder::scene`], or `harnix`, `code` or `mini` when none
    /// is) a run's main session is opened on when its flow's `main` names none; it is wrapped
    /// (`flow-<id>`). The first scene by default: `harnix` when none is given.
    pub fn main_scene(mut self, id: impl Into<String>) -> Self {
        self.main_scene = Some(id.into());
        self
    }

    /// How the hooks' webhooks go out: [`HarnixWebhooks`] by default (HTTP from this process, through
    /// the environment's proxy, none for this machine). The application's own egress policy for
    /// hooks — an allow list of hosts, a proxy, a queue of its own, or none at all — is a
    /// transport given here.
    pub fn hook_transport(mut self, transport: Arc<dyn HookTransport>) -> Self {
        self.hook_transport = Some(transport);
        self
    }

    /// The lease the runner holds on the tasks it carries out (it renews it while working).
    pub fn lease_ms(mut self, ms: u64) -> Self {
        self.lease_ms = ms.max(1000);
        self
    }

    /// How often expired leases are looked for; 1 s by default.
    pub fn tick_ms(mut self, ms: u64) -> Self {
        self.tick_ms = ms.max(50);
        self
    }

    pub fn build(mut self) -> Flow {
        if self.scenes.is_empty() {
            self.scenes = builtin_scenes().into_iter().map(|(base, project)| (base, Some(project))).collect();
        }
        let (events, _) = broadcast::channel(1024);
        let own_templates: Vec<String> = self.templates.iter().map(|t| format!("{EXTENSION_ID}.{}", t.id)).collect();
        let sh = Arc::new(Shared::new(Config {
            space: self.space.clone(),
            instance: FLOW_INSTANCE.to_string(),
            scenes: self.scenes.iter().map(|(s, _)| scenes::wrapped_id(s.id())).collect(),
            conversation_recording: self.conversation_recording.clone(),
            main_scene: self
                .main_scene
                .clone()
                .or_else(|| self.scenes.first().map(|(s, _)| s.id().to_string()))
                .map(|id| scenes::wrapped_id(&id)),
            project_scenes: self
                .scenes
                .iter()
                .filter(|(_, project)| *project == Some(true))
                .map(|(s, _)| scenes::wrapped_id(s.id()))
                .collect(),
            scene_bases: self.scenes.iter().map(|(s, _)| (scenes::wrapped_id(s.id()), s.id().to_string())).collect(),
            ensure_ms: self.ensure_ms,
        }));
        let engine_for_calls = sh.clone();
        let plugin_calls = plugin_gates::PluginCalls::new(
            Arc::new(exec::ByContext(sh.clone())),
            sh.plugin_map.clone(),
            Box::new(move || engine_for_calls.engine.get().cloned()),
        );
        let runner = RunnerParts {
            programs: Arc::new(plugin_gates::HarnixPrograms { app: self.programs.clone(), plugins: plugin_calls.clone() }),
            gates: Arc::new(plugin_gates::HarnixGates { app: self.gates.clone(), plugins: plugin_calls.clone() }),
            approvals: self.approvals.clone().unwrap_or_else(|| Arc::new(approvals::HarnixApprovals::new(sh.clone()))),
            command_gates: self.command_gates,
            exec: self.exec.clone().unwrap_or_else(|| Arc::new(exec::HarnixExec::new(sh.clone(), self.exec_unconfined))),
            env_deny: self.env_deny.clone(),
            guarded: self.guarded.clone(),
            recording: self.recording.clone(),
            main_recording: self.main_recording.clone(),
            hook_transport: self.hook_transport.clone().unwrap_or_else(|| Arc::new(HarnixWebhooks::new())),
            lease_ms: self.lease_ms,
            tick_ms: self.tick_ms,
        };
        let tools = scenes::FlowTools::new(sh.clone());
        let scenes: Vec<SceneLayer> = self
            .scenes
            .iter()
            .map(|(base, project)| scenes::flow_scene(base.clone(), &tools, *project))
            .collect();
        let base = self.author.unwrap_or_else(|| SceneBase::builtin("harnix"));
        let author = author::author_scene(base, sh.clone());
        let packs = Arc::new(CatalogPacks::new(&runner.config(&sh), own_templates));
        let problems = crate::kernel::protocol::guard_problems(&self.guarded);
        let config_error = (!problems.is_empty()).then(|| {
            format!(
                "the flow extension's guarded tools cannot all be refused by a session's permission rules: {}",
                problems.join("; ")
            )
        });
        if let Some(p) = self.packs {
            packs.set_inner(with_plugin_names(&plugin_calls, p, &sh));
        }
        Flow {
            sh,
            store: Mutex::new(self.store),
            packs,
            lazy_packs: Mutex::new(self.lazy_packs),
            plugin_calls,
            tools: self.tools,
            auth: self.auth,
            one_approver: self.one_approver,
            scenes,
            author,
            templates: self.templates,
            runner: Mutex::new(Some(runner)),
            artifacts_dir: self.artifacts_dir,
            events,
            config_error,
        }
    }
}

/// The kernel from Rust. Clone freely.
///
/// The application fills in the [`crate::Actor`] itself. An operation's [`Outcome`] carries
/// work (sessions to start, programs to run) that only the runner can carry out: hand it to
/// [`FlowHandle::dispatch`].
#[derive(Clone)]
pub struct FlowHandle {
    sh: Arc<Shared>,
    events: broadcast::Sender<Event>,
}

impl FlowHandle {
    /// The kernel; `None` until the extension has started.
    pub fn engine(&self) -> Option<Arc<Engine>> {
        self.sh.engine.get().cloned()
    }

    /// Every kernel event, as committed, from here on.
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// Carry out what an operation produced: publish the runs it touched, broadcast its
    /// events, start its work. The extension does this itself for its methods and tools. Before
    /// the extension has started nothing can be carried out, and the outcome is dropped.
    pub async fn dispatch(&self, outcome: Outcome) {
        match self.sh.runner.get() {
            Some(rn) => rn.apply(outcome).await,
            None => tracing::warn!("an outcome handed to the flow extension before it started is dropped"),
        }
    }

    /// [`FlowHandle::dispatch`] for the result of an engine call, passing the value through.
    pub async fn settle(&self, result: crate::Result<Outcome>) -> crate::Result<serde_json::Value> {
        let o = result?;
        let value = o.value.clone();
        self.dispatch(o).await;
        Ok(value)
    }
}

#[async_trait::async_trait]
impl Extension for Flow {
    type Config = ();

    fn manifest(&self) -> Manifest {
        Manifest::new(EXTENSION_ID, env!("CARGO_PKG_VERSION"))
            .title("Flows")
            .disclosure(
                "runs flows: headless sessions in its space (or where a station places them, on \
                 instances of its templates), the application's programs and gates; the processes \
                 a project or a bundle defines (command gates, a plan's runs, a bundle script's \
                 commands — only when the application turned them on) run in the engine's sandbox \
                 with no model and no session, on a minimal environment without the application's \
                 credentials; calls the functions plugins name for the gates and program steps \
                 they bring, and the MCP tools of a confirmation an outside system approves, \
                 through the engine; answers its sessions' permission questions from the flow's \
                 permissions; posts run events to the hooks' URLs; writes run records and saved \
                 flows where the application said, and a bundle's runs in the project's directory \
                 of artifacts; names the sessions it opens and lists a run's sub-agents",
            )
            // Naming a run's main session and a flow's conversation; a main session's sub-agents
            // and other tasks; a plugin's functions; a process in the engine's sandbox; an MCP
            // server's tool called for a station's approval.
            .requires([caps::ENGINE_CONTROL, caps::ENGINE_INSPECT, caps::ENGINE_FUNCTIONS, caps::ENGINE_EXEC, caps::ENGINE_MCP_CALL])
    }

    fn register(&self, r: &mut Registrar<'_, ()>) {
        // On the main instance: the wrapped scenes and `flow-author`.
        let engine = r.engine();
        for s in &self.scenes {
            engine.scene(s.clone());
        }
        engine.scene(self.author.clone());
        for template in &self.templates {
            r.template(template.clone());
        }
        // The flow space: its conversations write flows (`flow-author`) on the main instance.
        r.space(SpaceDecl::new(&self.sh.cfg.space).instance(FLOW_INSTANCE).scene(AUTHOR_SCENE));
        let packs: Arc<dyn Packs> = self.packs.clone();
        methods::register(r, &self.sh, &packs);
        r.topic("runs");
        r.topic("run").param("run");
        r.topic("defs");
        r.topic("focus").param("instance").param("session_id");
        r.topic("dry_runs");
        // Its UI package defines a task row's badges and the other ways to start a flow, for others to fill.
        for point in catalog::points_of(EXTENSION_ID) {
            r.ui().point(point.decl());
        }
    }

    async fn start(&self, cx: ExtensionContext) -> anyhow::Result<()> {
        let spec = lock(&self.store).take();
        let store: Arc<dyn RunStore> = match spec {
            Some(StoreSpec::Ready(s)) => s,
            Some(StoreSpec::Lazy(make)) => make(cx.data_dir()),
            None => Arc::new(FileStore::new(cx.data_dir().join("runs"))),
        };
        if let Some(why) = &self.config_error {
            anyhow::bail!("{why}");
        }
        let Some(parts) = lock(&self.runner).take() else {
            anyhow::bail!("the flow extension was started twice");
        };
        let cfg = parts.config(&self.sh);
        self.sh.load_ledger(cx.data_dir().join("instances.json"));
        self.sh.load_flow_sessions(cx.data_dir().join("sessions.json"));
        if let Some(make) = lock(&self.lazy_packs).take() {
            self.packs.set_inner(with_plugin_names(&self.plugin_calls, make(cx.data_dir()), &self.sh));
        }
        let artifacts = match &self.artifacts_dir {
            None => Some(cx.product().product_id()),
            Some(dir) => dir.clone(),
        };
        let layout = project_layout(cx.product(), cx.data_dir(), artifacts.as_deref());
        self.packs.set_layout(layout.clone());
        let packs: Arc<dyn Packs> = self.packs.clone();
        let mut engine = Engine::new(store, packs.clone())
            .with_lease_ms(cfg.lease_ms)
            .with_guarded(cfg.guarded.clone())
            .with_submit_scenes(cfg.profiles.clone())
            // A sub-agent task's sub-agent is the host's to start (`engine.session.startAgent`).
            .with_host_agents(true)
            .with_workspaces(cx.data_dir().join("workspaces"))
            .with_layout(layout)
            .with_app(bundles::APP, env!("CARGO_PKG_VERSION"));
        if let Some(m) = &cfg.main_profile {
            engine = engine.with_main_scene(m.clone());
        }
        let auth: Arc<dyn Authorizer> = match &self.auth {
            Some(a) => a.clone(),
            None => Arc::new(HarnixAuthorizer),
        };
        engine = engine.with_authorizer(auth).with_one_approver(self.one_approver);
        if let Some(t) = &self.tools {
            engine = engine.with_tools(t.clone());
        }
        let engine = Arc::new(engine);
        if self.sh.engine.set(engine.clone()).is_err() {
            anyhow::bail!("the flow extension was started twice");
        }
        let _ = self.sh.sandbox.set(Arc::new(Sandbox::new(
            packs,
            SandboxConfig {
                guarded: cfg.guarded.clone(),
                submit_scenes: cfg.profiles.clone(),
                main_scene: cfg.main_profile.clone(),
            },
        )));
        let _ = self.sh.cx.set(cx.clone());
        let host = host::HarnixSessionHost::new(self.sh.clone());
        let runner = Runner::new(engine, host.clone(), cfg);
        let sandbox = self.sh.sandbox().map_err(|e| anyhow::anyhow!(e.message))?;
        let author = crate::author::AuthorTools::new(&runner, sandbox, author::HarnixAuthorHost::new(self.sh.clone()));
        let _ = self.sh.author.set(Arc::new(author));
        let _ = self.sh.runner.set(runner.clone());
        for scene in self.sh.cfg.scenes.iter().map(String::as_str).chain([AUTHOR_SCENE]) {
            if let Err(e) = cx.call("engine.scene.activate", json!({"instance": FLOW_INSTANCE, "scene": scene})).await {
                anyhow::bail!("scene {scene} could not be activated: {}", e.message);
            }
        }
        publish::publish_all(&self.sh).await;
        self.sh.refresh_plugins().await;
        publish::publish_defs(&self.sh).await;
        // Nothing says when plugins are installed or removed, so their packs are looked for again now and then.
        tokio::spawn(plugin_packs::follow(self.sh.clone()));
        publish::publish_dry(&self.sh, None).await;
        // What the runner changes goes out on the topics; its events to the handle's subscribers.
        tokio::spawn(publish::follow(self.sh.clone(), runner.changes()));
        let events = self.events.clone();
        let mut from_runner = runner.events();
        tokio::spawn(async move {
            loop {
                match from_runner.recv().await {
                    Ok(e) => {
                        let _ = events.send(e);
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        });
        host.stop_stale_instances().await;
        if std::env::var(DEV_REPIN).as_deref() == Ok("1") {
            repin_active(&self.sh).await;
        }
        runner.start().await;
        Ok(())
    }

    /// Every task told to stop, and waited for a little: the extension can say when it is quiet.
    /// Runs are not cancelled; the next start recovers their work.
    async fn stop(&self) {
        if let Some(rn) = self.sh.runner.get() {
            if !rn.stop(STOP_GRACE).await {
                tracing::warn!(left = rn.tasks_left(), "tasks still running after the stop's grace");
            }
        }
    }
}

/// [`DEV_REPIN`]: each run not over pinned afresh, once, before the runner takes up their work (it
/// carries on from the records as they are then). One that cannot be (a station it went through is
/// gone) goes on as it was. Said in the log, never anywhere a person or a model acts.
async fn repin_active(sh: &Arc<state::Shared>) {
    let Ok(engine) = sh.engine() else { return };
    let by = crate::Actor::new("system", DEV_REPIN);
    let active = engine
        .list(crate::RunQuery { status: Some(crate::RunStatus::Active), ..Default::default() })
        .await
        .unwrap_or_default();
    for s in active {
        match engine.repin(&s.id, by.clone()).await {
            Ok(o) if o.value["unchanged"] == true => {}
            Ok(o) => tracing::warn!(run = s.id, from = %o.value["from"], to = %o.value["to"], "{DEV_REPIN}: pinned afresh to its flow and its parts as they are now"),
            Err(e) => tracing::warn!(run = s.id, error = %e, "{DEV_REPIN}: not pinned afresh"),
        }
    }
}

/// The application's packs with the plugins' gates and steps in their catalog; the gates and steps
/// told which names are the application's own.
fn with_plugin_names(calls: &Arc<plugin_gates::PluginCalls>, packs: Arc<dyn Packs>, sh: &Arc<state::Shared>) -> Arc<dyn Packs> {
    let named = Arc::new(plugin_gates::PluginNames::new(packs, sh.plugin_map.clone()));
    calls.set_own(named.clone());
    named
}

/// How long stopping waits for the runner's tasks to notice.
const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// A kernel error as a method answers it: the code by kind — `NOT_FOUND` for no such run, station,
/// task or flow; `INVALID_PARAMS` for a request that does not fit the run or the contract;
/// `REFUSED`; `CONFLICT` for a lease that is not the caller's or revisions that moved on;
/// `INTERNAL_ERROR` for the store — and `data.flow` the kernel's own (`not_found`, `invalid`,
/// `contract`, `denied`, `lease`, `conflict`, `store`).
pub fn rpc_error(e: FlowError) -> harnix_ext::RpcError {
    use harnix_ext::codes;
    let code = match &e {
        FlowError::Denied(_) => codes::REFUSED,
        FlowError::NotFound(_) => codes::NOT_FOUND,
        FlowError::Invalid(_) | FlowError::Contract(_) => codes::INVALID_PARAMS,
        // Someone else's claim, or a run that moved on between the read and the write.
        FlowError::Lease(_) | FlowError::Conflict(_) => codes::CONFLICT,
        FlowError::Store(_) => codes::INTERNAL_ERROR,
    };
    let mut err = harnix_ext::RpcError::new(code, e.to_string());
    err.data = Some(json!({"flow": e.code()}));
    err
}

/// Why a worktree could not be ended, as a method answers it: a merge that conflicts is
/// `CONFLICT` with the files (`data: {flow: "conflict", files, branch, worktree}`), git's refusal
/// `CONFLICT` too (`data: {flow: "git", branch}`), the kernel's as [`rpc_error`] says.
pub fn worktree_error(e: EndError) -> harnix_ext::RpcError {
    use harnix_ext::codes;
    match e {
        EndError::Flow(e) => rpc_error(e),
        EndError::Conflict { files, branch, worktree } => {
            let message = EndError::Conflict { files: files.clone(), branch: branch.clone(), worktree: worktree.clone() }.to_string();
            harnix_ext::RpcError::with_data(
                codes::CONFLICT,
                message,
                json!({"flow": "conflict", "files": files, "branch": branch, "worktree": worktree}),
            )
        }
        EndError::Git { message, branch } => {
            harnix_ext::RpcError::with_data(codes::CONFLICT, message, json!({"flow": "git", "branch": branch}))
        }
        EndError::Lost(m) => harnix_ext::RpcError::new(codes::INTERNAL_ERROR, m),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A client tells "no such run" from "that run cannot do this now" from "the lease is not
    /// yours" by the code, not by reading `data.flow`.
    #[test]
    fn kernel_errors_answer_codes_by_kind() {
        use harnix_ext::codes;
        let code = |e| rpc_error(e).code;
        assert_eq!(code(FlowError::NotFound("run r".into())), codes::NOT_FOUND);
        assert_eq!(code(FlowError::Invalid("paused".into())), codes::INVALID_PARAMS);
        assert_eq!(code(FlowError::Contract("output".into())), codes::INVALID_PARAMS);
        assert_eq!(code(FlowError::Lease("not yours".into())), codes::CONFLICT);
        assert_eq!(code(FlowError::Conflict("revs".into())), codes::CONFLICT);
        assert_eq!(code(FlowError::Denied("no".into())), codes::REFUSED);
        assert_eq!(rpc_error(FlowError::Lease("x".into())).data, Some(json!({"flow": "lease"})));
        let conflict = worktree_error(EndError::Conflict { files: vec!["a.txt".into()], branch: "b".into(), worktree: "/w".into() });
        assert_eq!(conflict.code, codes::CONFLICT);
        assert_eq!(conflict.data.unwrap()["files"], json!(["a.txt"]));
        assert_eq!(worktree_error(EndError::Flow(FlowError::Invalid("x".into()))).code, codes::INVALID_PARAMS);
    }

    #[test]
    fn a_guarded_pattern_no_permission_rule_can_say_keeps_the_extension_from_starting() {
        let ok = Flow::builder().guarded_tools(["Bash", "mcp__db__*"]).build();
        assert!(ok.config_error.is_none());
        let bad = Flow::builder().guarded_tools(["Bash", "Note*"]).build();
        let why = bad.config_error.unwrap();
        assert!(why.contains("Note*") && why.contains("ns__*"), "{why}");
        // The catalog carries what is guarded, for validation.
        assert_eq!(ok.packs.catalog().guarded, ["Bash", "mcp__db__*"]);
    }

    /// Hooks go out through the extension's own HTTP client unless the application gives a
    /// transport of its own.
    #[test]
    fn the_hooks_transport_is_harnixs_unless_the_application_gives_one() {
        struct Nowhere;
        #[async_trait::async_trait]
        impl HookTransport for Nowhere {
            async fn post(&self, _: &str, _: &[(String, String)], _: Vec<u8>) -> Result<u16, String> {
                Err("not here".into())
            }
        }
        let transport = |flow: &Flow| lock(&flow.runner).as_ref().unwrap().config(&flow.sh).hook_transport.unwrap();
        let mine: Arc<dyn HookTransport> = Arc::new(Nowhere);
        let given = Flow::builder().hook_transport(mine.clone()).build();
        assert!(Arc::ptr_eq(&transport(&given), &mine));
        let default = Flow::builder().build();
        assert!(!Arc::ptr_eq(&transport(&default), &mine));
        assert_eq!(lock(&default.runner).as_ref().unwrap().config(&default.sh).hook_headers, HOOK_HEADERS);
    }

    /// Every process the library starts goes to the engine's sandbox unless the application gives
    /// a backend of its own, and none is given the credentials the deny list names.
    #[test]
    fn processes_go_to_the_engine_and_credentials_stay_out_of_them() {
        let config = |flow: &Flow| lock(&flow.runner).as_ref().unwrap().config(&flow.sh);
        let default = config(&Flow::builder().build());
        assert!(default.exec.is_some(), "a process is never refused for want of a backend");
        assert_eq!(default.env_deny, ENV_DENY);
        // Every kind of credential the default names, in any case, whoever asks for it.
        let deny = &default.env_deny;
        for name in [
            "MY_API_KEY", "X_KEY", "GH_TOKEN", "GITHUB_TOKEN", "NPM_TOKEN", "MY_SECRET", "AWS_SECRET_ACCESS_KEY", "AWS_PROFILE",
            "AZURE_CLIENT_ID", "DB_PASSWORD", "DB_PASSWD", "GOOGLE_APPLICATION_CREDENTIALS", "SSH_AUTH_SOCK", "ANTHROPIC_BASE_URL",
            "OPENAI_ORG", "CLAUDE_CONFIG_DIR", "HARNIX_CREDENTIAL_X", "SERVICE_CREDENTIALS", "GH_HOST", "anthropic_api_key", "aws_session_token",
        ] {
            assert!(harnix_flow::runner::env_denied(deny, name), "{name} is not denied");
        }
        for name in ["PATH", "HOME", "LANG", "RUST_LOG"] {
            assert!(!harnix_flow::runner::env_denied(deny, name), "{name} is denied");
        }
        struct Nowhere;
        #[async_trait::async_trait]
        impl Exec for Nowhere {
            async fn run(&self, _: crate::ExecRequest) -> Result<crate::ExecOutcome, crate::ExecError> {
                Err(crate::ExecError::Refused("not here".into()))
            }
        }
        let mine: Arc<dyn Exec> = Arc::new(Nowhere);
        let given = config(&Flow::builder().exec(mine.clone()).env_deny(["MINE_*"]).build());
        assert!(Arc::ptr_eq(&given.exec.unwrap(), &mine));
        // Added to the default, never in its place; replaced only when asked.
        assert!(given.env_deny.iter().any(|d| d == "MINE_*") && given.env_deny.iter().any(|d| d == "ANTHROPIC_*"));
        let swapped = config(&Flow::builder().env_deny_replace(["MINE_*"]).build());
        assert_eq!(swapped.env_deny, ["MINE_*"]);
    }

    /// In Harnix one confirmation by the user passes a confirm exit, unless the application
    /// counts votes.
    #[test]
    fn one_confirmation_by_the_user_passes_unless_the_application_counts_votes() {
        assert!(Flow::builder().build().one_approver);
        assert!(!Flow::builder().one_approver(false).build().one_approver);
    }

    #[test]
    fn with_no_scene_given_the_built_in_ones_are_offered_on_harnix() {
        let flow = Flow::builder().build();
        assert_eq!(flow.sh.cfg.scenes, ["flow-harnix", "flow-code", "flow-mini"]);
        assert_eq!(flow.sh.cfg.main_scene.as_deref(), Some("flow-harnix"));
        assert!(flow.scenes.iter().all(|s| s.parts().interactive == Some(true)));
        assert_eq!(flow.sh.cfg.project_scenes.iter().collect::<Vec<_>>(), ["flow-code"], "code's sessions work in a project");
        let code = Flow::builder().main_scene("code").build();
        assert_eq!(code.sh.cfg.main_scene.as_deref(), Some("flow-code"));
    }

    #[test]
    fn the_layout_is_the_projects_data_directory_shared_with_the_engine() {
        let l = layout(Path::new("/state/ext/flow/data"));
        assert_eq!(l.dir, harnix_ext::engine::PROJECT_DIR);
        assert_eq!(l.commit_word, "Harnix run");
        assert_eq!(l.artifacts.as_deref(), Some("harnix"));
        assert_eq!(l.worktree_dir("f-1"), Path::new("/state/ext/flow/data/worktrees/f-1"));
        assert_eq!(l.worktree_branch("f-1"), format!("{BRANCH_PREFIX}/f-1"));
        assert_eq!(l.agent_dirs_in("/p"), ["/p/.harnix/state/scratchpad", "/p/.harnix/state/memory"]);
    }

    /// A branded product's projects keep its own directory, and its runs' branches its own name.
    #[test]
    fn a_branded_products_layout_is_its_own() {
        let names = harnix_ext::engine::ProductNames::new(".acme", "Acme").unwrap();
        let l = project_layout(&names, Path::new("/state/ext/flow/data"), Some("acme"));
        assert_eq!(l.dir, ".acme");
        assert_eq!(l.commit_word, "Acme run");
        assert_eq!(l.artifacts_dir(Path::new("/p")).as_deref(), Some(Path::new("/p/acme")));
        assert_eq!(project_layout(&names, Path::new("/d"), None).artifacts, None, "an application may keep none");
        assert_eq!(l.worktree_branch("f-1"), "acme/flow/f-1");
        assert_eq!(l.runs_dir(Path::new("/p")), Path::new("/p/.acme/runs"));
        assert_eq!(l.agent_dirs_in("/p"), ["/p/.acme/state/scratchpad", "/p/.acme/state/memory"]);
    }
}
