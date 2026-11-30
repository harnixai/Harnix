//! A package's tools and hooks as a session has them, over whichever carrier runs the package: the
//! tool provider's tools and `events` hooks, built once for both. A carrier gives only
//! [`ControlSource`]: how to reach the package's host for a call, and whether to wake it.
//!
//! Per package:
//!
//! - each tool the package declares, as `ext__<id>__<tool>`. A call runs on the package's host
//!   (`Control::call_tool`), carrying the turn's chain and the package's call timeout as its
//!   deadline, the same in either carrier; `host.progress` goes to the tool's progress and to the
//!   component's `packages.progress` topic, and cancelling the turn stops it (`Control::cancel`).
//!   **Every call asks first**: a tool's `read-only` claim is the package's own word, so it
//!   schedules calls and decides nothing about permission.
//! - its `events` export, as a hook before each of the session's tool calls: offered
//!   `tool.before` with the tool's name and input — for its own tools' calls only, unless its
//!   manifest asks for every one (`[events] tools = "all"`, which the installer is told) and it
//!   was granted `events.all_tools`; none without the export. Decided before the call is sent
//!   ([`offered`]) — it may let the call through, refuse it, or add a note, which the model is
//!   handed as a reminder before its next step. A hook is asked before the engine checks the call
//!   or asks about it. A note is about one of its own tools only, and only so long
//!   ([`MAX_NOTE`]): a downloaded package does not get to write into what the model reads of every
//!   tool it calls. It cannot change the call. A hook that fails lets the call through: a
//!   package's fault is not the user's. A package whose host cannot be reached is the source's
//!   to say ([`ControlSource::for_hook`]): refuse the call, or decide nothing.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use harnix_ext::engine::{
    HookDecision, Permission, Tool, ToolCallFacts, ToolCx, ToolError, ToolHook, ToolOutput, ToolProvider, ToolSpec,
    ToolsChanged,
};
use harnix_pkg_port::{CallMeta, Control, HookCall, HookReply, ToolDef};
use serde_json::{json, Value};

use crate::registry::{Loaded, Roster};
use crate::tools::{cancellable, hook_decision, offered, permission, tool_output, tool_spec, EventScope, NAME};

/// How a carrier reaches a package's host for a call, and what it does around one.
#[async_trait::async_trait]
pub trait ControlSource: Send + Sync + 'static {
    /// The running packages, whose progress is heard.
    fn roster(&self) -> &Roster;

    /// The host a tool call of `package` goes to: woken first if it was let go while idle.
    /// `None` when it is not running.
    async fn for_call(&self, package: &str) -> Option<Arc<dyn Control>>;

    /// The host that decides on a call for `package`'s `events`. `Ok(None)`: it decides nothing
    /// (not running); `Err(why)`: it is to decide and cannot, and the call is refused.
    async fn for_hook(&self, package: &str) -> Result<Option<Arc<dyn Control>>, String>;

    /// Held for as long as a call into `package`'s host is in flight: what keeps an idle timer
    /// from letting it go.
    fn hold<'a>(&'a self, _package: &str) -> Box<dyn Send + 'a> {
        Box::new(())
    }

    /// Whether a tool call is given the calling session's project (a read-only `/project`).
    fn gives_project(&self) -> bool;

    /// Whether `session` is a session of one of `spaces` (`(space, instance)`), as the engine's
    /// own check of a space claim answers it. A source that cannot tell says no: what a package
    /// is offered of the words in a session is held to its own spaces ([`crate::gate`]).
    async fn in_spaces(&self, spaces: &[(String, String)], session: &str) -> bool {
        let _ = (spaces, session);
        false
    }
}

/// Wall-clock milliseconds since the Unix epoch, as [`CallMeta`]'s deadline counts.
fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// The running packages' tools and hooks, for an instance's sessions: a provider of the
/// instance's engine.
pub struct PackageTools<C: ControlSource> {
    source: Arc<C>,
}

impl<C: ControlSource> PackageTools<C> {
    pub fn new(source: Arc<C>) -> Self {
        Self { source }
    }

    /// The tools the engine's sessions are given now.
    pub fn tools(&self) -> Vec<Arc<dyn Tool>> {
        let mut tools: Vec<Arc<dyn Tool>> = Vec::new();
        for package in self.source.roster().loaded() {
            if !package.component {
                continue;
            }
            for def in &package.tools {
                tools.push(Arc::new(PackageTool {
                    spec: tool_spec(&package, def),
                    def: def.clone(),
                    package: package.clone(),
                    source: self.source.clone(),
                }));
            }
        }
        tools
    }

    /// The hooks before every session's tool calls: each running package's `events`, when it is
    /// offered any.
    pub fn hooks(&self) -> Vec<Arc<dyn ToolHook>> {
        self.source
            .roster()
            .loaded()
            .into_iter()
            .filter(|package| package.component && package.events != EventScope::None)
            .map(|package| Arc::new(PackageEvents::new(package, self.source.clone())) as Arc<dyn ToolHook>)
            .collect()
    }
}

impl<C: ControlSource> ToolProvider for PackageTools<C> {
    fn name(&self) -> &str {
        NAME
    }

    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        PackageTools::tools(self)
    }

    fn hooks(&self) -> Vec<Arc<dyn ToolHook>> {
        PackageTools::hooks(self)
    }

    fn changes(&self) -> Vec<ToolsChanged> {
        vec![self.source.roster().changed()]
    }
}

/// One package's tool, as a session has it.
struct PackageTool<C: ControlSource> {
    spec: ToolSpec,
    def: ToolDef,
    package: Arc<Loaded>,
    source: Arc<C>,
}

#[async_trait::async_trait]
impl<C: ControlSource> Tool for PackageTool<C> {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    fn permission(&self, _: &Value) -> Permission {
        permission(&self.package, &self.def.name)
    }

    async fn call(&self, cx: ToolCx, input: Value) -> Result<ToolOutput, ToolError> {
        let _held = self.source.hold(&self.package.id);
        let Some(control) = self.source.for_call(&self.package.id).await else {
            return Err(ToolError::NotFound(format!("`{}` is not running", self.package.id)));
        };
        let call_id = cx.tool_use_id().to_string();
        // A tool call's `host.progress`: to the engine's progress channel, and to the host's
        // listeners (`Roster::progress`), which is what a client sees.
        {
            let source = self.source.clone();
            let progress = cx.progress().clone();
            let (package, tool, session_id, tool_use_id) = (
                self.package.id.clone(),
                self.spec.name().to_string(),
                cx.session_id().to_string(),
                call_id.clone(),
            );
            self.source.roster().listen(
                &call_id,
                Arc::new(move |text: &str| {
                    progress.send(text);
                    source.roster().progress(json!({
                        "package": package,
                        "tool": tool,
                        "session_id": session_id,
                        "tool_use_id": tool_use_id,
                        "text": text,
                    }));
                }),
            );
        }
        let project = self.source.gives_project() && !cx.project().as_os_str().is_empty();
        let call = harnix_pkg_port::ToolCall {
            package: self.package.id.clone(),
            tool: self.def.name.clone(),
            input,
            call_id: call_id.clone(),
            project: project.then(|| cx.project().to_path_buf()),
            progress: true,
        };
        // On behalf of the session's turn: what the tool calls carries the turn's chain, and is
        // given as long as the package gives a call.
        let meta = CallMeta::default()
            .chain(cx.chain().iter().cloned())
            .with_deadline(Some(now_ms() + self.package.timeout.as_millis() as u64));
        let reply = cancellable(&control, &call_id, cx.cancel(), control.call_tool(meta, call)).await;
        self.source.roster().unlisten(&call_id);
        tool_output(&self.package.id, reply)
    }
}

/// A package's `events`, before every tool call of one session.
pub struct PackageEvents<C: ControlSource> {
    package: Arc<Loaded>,
    source: Arc<C>,
}

impl<C: ControlSource> PackageEvents<C> {
    pub fn new(package: Arc<Loaded>, source: Arc<C>) -> Self {
        Self { package, source }
    }
}

#[async_trait::async_trait]
impl<C: ControlSource> ToolHook for PackageEvents<C> {
    async fn before(&self, call: &ToolCallFacts) -> HookDecision {
        // Decided before anything crosses to its host: what it was not granted to see, it is not
        // sent.
        if !offered(&self.package, call.name()) {
            return HookDecision::Proceed;
        }
        let _held = self.source.hold(&self.package.id);
        let control = match self.source.for_hook(&self.package.id).await {
            Ok(Some(control)) => control,
            Ok(None) => return HookDecision::Proceed,
            Err(why) => {
                tracing::warn!(package = %self.package.id, tool = %call.name(), %why, "a tool call refused: the package that decides on it is not up");
                return HookDecision::Block(format!("refused: the package `{}`, which decides on this call, is not up ({why})", self.package.id));
            }
        };
        let payload = json!({
            "tool": call.name(),
            "input": call.input(),
            "session_id": call.session_id(),
            "depth": call.depth(),
        });
        let call_id = uuid::Uuid::new_v4().simple().to_string();
        let hook = HookCall {
            package: self.package.id.clone(),
            event: "tool.before".into(),
            payload,
            call_id: call_id.clone(),
        };
        let decision = cancellable(&control, &call_id, call.cancel(), control.hook(CallMeta::default(), hook))
            .await
            .unwrap_or_else(|e| HookReply::Failed(e.message));
        hook_decision(&self.package.id, call.name(), decision)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;

    use harnix_ext::engine::Cancel;
    use harnix_pkg::manifest::Interface;
    use harnix_pkg::signature::Trust;
    use harnix_pkg_port::{
        Place, Placement, RpcError, SessionTurn, Start, Started, Stop, ToolCall, ToolReply, TopicValue, TurnChain, Unplace,
        MethodCall,
    };

    use super::*;

    /// A host that remembers what each tool call and hook was sent.
    #[derive(Default)]
    struct Recorder {
        deadlines: Mutex<Vec<Option<u64>>>,
        projects: Mutex<Vec<Option<PathBuf>>>,
        hooks: Mutex<Vec<String>>,
    }

    fn unused<T>() -> Result<T, RpcError> {
        Err(RpcError::new(harnix_ext::codes::INTERNAL_ERROR, "not in this test"))
    }

    #[async_trait::async_trait]
    impl Control for Recorder {
        async fn place(&self, _: CallMeta, _: Place) -> Result<Placement, RpcError> {
            unused()
        }
        async fn unplace(&self, _: CallMeta, _: Unplace) -> Result<Value, RpcError> {
            unused()
        }
        async fn start(&self, _: CallMeta, _: Start) -> Result<Started, RpcError> {
            unused()
        }
        async fn stop(&self, _: CallMeta, _: Stop) -> Result<(), RpcError> {
            unused()
        }
        async fn forget(&self, _: CallMeta, _: String) -> Result<(), RpcError> {
            unused()
        }
        async fn status(&self, _: CallMeta, _: String) -> Result<Value, RpcError> {
            unused()
        }
        async fn call_method(&self, _: CallMeta, _: MethodCall) -> Result<Value, RpcError> {
            unused()
        }
        async fn deliver(&self, _: CallMeta, _: TopicValue) -> Result<(), RpcError> {
            unused()
        }
        async fn call_tool(&self, meta: CallMeta, call: ToolCall) -> Result<ToolReply, RpcError> {
            self.deadlines.lock().unwrap().push(meta.deadline());
            self.projects.lock().unwrap().push(call.project);
            Ok(ToolReply::Output { content: "ok".into(), structured: None, is_error: false })
        }
        async fn hook(&self, _: CallMeta, call: HookCall) -> Result<HookReply, RpcError> {
            self.hooks.lock().unwrap().push(call.payload["tool"].as_str().unwrap_or_default().to_string());
            Ok(HookReply::Proceed)
        }
        async fn cancel(&self, _: CallMeta, _: String) -> Result<(), RpcError> {
            Ok(())
        }
        async fn shutdown(&self, _: CallMeta, _: String) -> Result<(), RpcError> {
            Ok(())
        }
        fn turn_started(&self, _: TurnChain) {}
        fn turn_settled(&self, _: SessionTurn) {}
    }

    struct Source {
        roster: Roster,
        control: Arc<Recorder>,
        project: bool,
        hook: Result<bool, String>,
    }

    #[async_trait::async_trait]
    impl ControlSource for Source {
        fn roster(&self) -> &Roster {
            &self.roster
        }
        async fn for_call(&self, _: &str) -> Option<Arc<dyn Control>> {
            Some(self.control.clone())
        }
        async fn for_hook(&self, _: &str) -> Result<Option<Arc<dyn Control>>, String> {
            self.hook.clone().map(|up| up.then(|| self.control.clone() as Arc<dyn Control>))
        }
        fn gives_project(&self) -> bool {
            self.project
        }
    }

    fn package(timeout: std::time::Duration) -> Arc<Loaded> {
        Arc::new(Loaded {
            id: "acme.a".into(),
            version: "1.0.0".into(),
            title: None,
            root: PathBuf::new(),
            component: true,
            events: EventScope::Own,
            tools: vec![ToolDef {
                name: "search".into(),
                description: "d".into(),
                doc: None,
                input_schema: "{}".into(),
                read_only: true,
                concurrency_safe: true,
            }],
            ui: Vec::new(),
            interface: Interface::default(),
            surfaces: Vec::new(),
            trust: Trust::parse("unsigned"),
            backend_spaces: Vec::new(),
            inline: Value::Null,
            prompt_spaces: Vec::new(),
            timeout,
        })
    }

    fn source(project: bool, hook: Result<bool, String>) -> Arc<Source> {
        let source = Source { roster: Roster::default(), control: Arc::new(Recorder::default()), project, hook };
        source.roster.insert(package(std::time::Duration::from_secs(7)));
        Arc::new(source)
    }

    /// A call is given as long as the package gives one, whichever carrier it goes by, and the
    /// project only where the source hands it over.
    #[tokio::test]
    async fn a_tool_call_carries_the_packages_deadline_and_the_project_only_where_given() {
        for project in [true, false] {
            let source = source(project, Ok(true));
            let tools = PackageTools::new(source.clone()).tools();
            assert_eq!(tools.len(), 1);
            let before = now_ms();
            let cx = ToolCx::new("s1", "t1").with_project("/work/p");
            tools[0].call(cx, json!({})).await.unwrap();
            let deadline = source.control.deadlines.lock().unwrap()[0].expect("a call without a deadline");
            assert!((before + 7_000..=now_ms() + 7_000).contains(&deadline), "{deadline} from {before}");
            let sent = source.control.projects.lock().unwrap()[0].clone();
            assert_eq!(sent, project.then(|| PathBuf::from("/work/p")));
        }
    }

    /// A hook goes to the host its source names: decided without it, or refused without it.
    #[tokio::test]
    async fn a_hook_asks_the_host_its_source_names_or_is_refused_or_skipped() {
        let tool = harnix_pkg::tool_name("acme.a", "search");
        let facts = ToolCallFacts::new(&tool, json!({}), Cancel::new());
        let up = source(false, Ok(true));
        let hooks = PackageTools::new(up.clone()).hooks();
        assert_eq!(hooks.len(), 1);
        assert!(matches!(hooks[0].before(&facts).await, HookDecision::Proceed));
        assert_eq!(up.control.hooks.lock().unwrap().as_slice(), std::slice::from_ref(&tool));

        let stopped = source(false, Ok(false));
        let hooks = PackageTools::new(stopped.clone()).hooks();
        assert!(matches!(hooks[0].before(&facts).await, HookDecision::Proceed));
        assert!(stopped.control.hooks.lock().unwrap().is_empty());

        let down = source(false, Err("its process is not up".into()));
        let hooks = PackageTools::new(down).hooks();
        let HookDecision::Block(why) = hooks[0].before(&facts).await else { panic!("a call went by unasked") };
        assert!(why.contains("acme.a") && why.contains("not up"), "{why}");
    }
}
