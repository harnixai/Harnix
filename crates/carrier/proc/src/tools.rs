//! `ProcTools`: the running packages' tools in every session of an instance this process builds
//! or spawns, each call carried over the package's extension wire. What a tool or a hook is, is
//! `harnix_carrier_shared::provider`'s; this is how its process is reached.
//!
//! A tool provider (`harnix_ext::engine::ToolProvider`) the component gives every engine this
//! process builds or spawns (`engine_everywhere`). Its tools are offered on the instance's link to
//! the engine — sub-agents, team members and background tasks have them too — and offered again
//! each time a package's process comes or goes: one up now is in the next session built, one that
//! is not is not (a session already built keeps what it was built with until it is rebuilt). Per
//! package:
//!
//! - each tool its manifest declares, as `ext__<id>__<tool>`. A call goes to its process
//!   (`ctl.call_tool`), carrying the turn's chain and the package's call timeout as its deadline;
//!   it has no `/project` (the project is outside the process's sandbox); `proc.progress` goes to
//!   the tool's progress and to the component's `packages.progress` topic, and cancelling the
//!   turn stops it (`ctl.cancel`, and the wire's `$/cancel`). **Every call asks first**: a tool's
//!   `read-only` claim is the package's own word, so it schedules calls and decides nothing about
//!   permission.
//! - its `events` export, as a hook before each of the session's tool calls: offered
//!   `tool.before` with the tool's name and input — for its own tools' calls only, unless its
//!   manifest asks for every one (`[events] tools = "all"`, which the installer is told) and it
//!   was granted `events.all_tools`; none without the export. Decided here, before the call is
//!   sent ([`offered`]) — it may let the call through, refuse it, or add a note, which the model
//!   is handed as a reminder before its next step. A hook is asked before the engine checks the call or asks
//!   about it. A note is about one of its own tools only, and only so long ([`MAX_NOTE`]): a
//!   downloaded package does not get to write into what the model reads of every tool it calls. It
//!   cannot change the call. A hook that fails lets the call through: a package's fault is not the
//!   user's. Its process not up is another matter: it is woken if it was let go while idle, and
//!   waited for if it exited and is started again, as in-process (where its hook always runs) it
//!   would have decided; up within [`DECIDE_WITHIN`], or the call is refused. A package stopped
//!   decides nothing.

use std::sync::Arc;
use std::time::Duration;

use harnix_carrier_shared::{ControlSource, PackageTools, Roster};
use harnix_pkg_port::Control;

use crate::registry::Registry;

pub use harnix_carrier_shared::tools::{MAX_NOTE, NAME};

/// How long a tool call waits for the process of a package that is to decide on it: woken, or
/// started again.
pub const DECIDE_WITHIN: Duration = Duration::from_secs(30);

/// The running packages' tools and hooks, for an instance's sessions.
pub type ProcTools = PackageTools<ProcControl>;

/// Each package's own process, as its wire reaches it.
pub struct ProcControl {
    registry: Arc<Registry>,
    /// How long a hook waits for the package's process ([`DECIDE_WITHIN`]).
    within: Duration,
}

impl ProcControl {
    pub fn new(registry: Arc<Registry>) -> Self {
        Self { registry, within: DECIDE_WITHIN }
    }
}

#[async_trait::async_trait]
impl ControlSource for ProcControl {
    fn roster(&self) -> &Roster {
        &self.registry
    }

    /// A tool wakes a process let go while idle.
    async fn for_call(&self, package: &str) -> Option<Arc<dyn Control>> {
        self.registry.awake(package).await
    }

    /// Its process woken, or waited for, when it is not up: a call it may refuse does not go by
    /// unasked. Not up within [`DECIDE_WITHIN`], the call is refused; a package stopped decides
    /// nothing.
    async fn for_hook(&self, package: &str) -> Result<Option<Arc<dyn Control>>, String> {
        self.registry.deciding(package, self.within).await
    }

    fn hold<'a>(&'a self, package: &str) -> Box<dyn Send + 'a> {
        Box::new(self.registry.hold(package))
    }

    /// The project is outside the process's sandbox.
    fn gives_project(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;

    use harnix_carrier_shared::tools::EventScope;
    use harnix_carrier_shared::{Loaded, PackageEvents};
    use harnix_ext::engine::{Cancel, HookDecision, ToolCallFacts, ToolHook};
    use harnix_pkg_port::{CallMeta, HookCall, HookReply, ToolDef};
    use serde_json::{json, Value};
    use harnix_pkg::manifest::Interface;
    use harnix_pkg::signature::Trust;
    use harnix_pkg_port::{
        Control, MethodCall, Place, Placement, RpcError, Start, Started, Stop, ToolCall, ToolReply, TopicValue,
        TurnChain, SessionTurn, Unplace,
    };

    use super::*;

    /// A package's process that only remembers which tool calls its `events` was sent.
    #[derive(Default)]
    struct Heard(Mutex<Vec<String>>);

    fn unused<T>() -> Result<T, RpcError> {
        Err(RpcError::new(harnix_ext::codes::INTERNAL_ERROR, "not in this test"))
    }

    #[async_trait::async_trait]
    impl Control for Heard {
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
        async fn call_tool(&self, _: CallMeta, _: ToolCall) -> Result<ToolReply, RpcError> {
            unused()
        }
        async fn hook(&self, _: CallMeta, call: HookCall) -> Result<HookReply, RpcError> {
            let tool = call.payload["tool"].as_str().unwrap_or_default().to_string();
            self.0.lock().unwrap().push(format!("{} {tool}", call.package));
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

    fn package(id: &str, events: EventScope) -> Arc<Loaded> {
        Arc::new(Loaded {
            id: id.into(),
            version: "1.0.0".into(),
            title: None,
            root: PathBuf::new(),
            component: true,
            events,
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
            timeout: harnix_carrier_shared::DEFAULT_TIMEOUT,
        })
    }

    /// Each package's process is sent what it was granted to see, and nothing else: its own tools'
    /// calls (`own`, or `all` without `events.all_tools`), every call (`all`, granted), or none
    /// (no `events` export).
    #[tokio::test]
    async fn a_tool_call_crosses_only_to_the_processes_granted_to_see_it() {
        let registry = Arc::new(Registry::default());
        let heard = Arc::new(Heard::default());
        for (id, events) in [("acme.own", EventScope::Own), ("acme.all", EventScope::All), ("acme.none", EventScope::None)] {
            registry.insert(package(id, events), heard.clone());
        }
        let tools = ProcTools::new(Arc::new(ProcControl::new(registry.clone())));
        let hooks = tools.hooks();
        assert_eq!(hooks.len(), 2, "a package offered nothing has no hook");
        let own_tool = harnix_pkg::tool_name("acme.own", "search");
        let none_tool = harnix_pkg::tool_name("acme.none", "search");
        for tool in ["Bash", own_tool.as_str(), none_tool.as_str()] {
            let facts = ToolCallFacts::new(tool, json!({"command": "echo secret"}), Cancel::new());
            for hook in &hooks {
                assert!(matches!(hook.before(&facts).await, HookDecision::Proceed));
            }
        }
        let mut heard = heard.0.lock().unwrap().clone();
        heard.sort();
        assert_eq!(
            heard,
            [
                "acme.all Bash".to_string(),
                format!("acme.all {none_tool}"),
                format!("acme.all {own_tool}"),
                format!("acme.own {own_tool}"),
            ]
        );
    }

    /// Wakes a package's process by putting it back, or fails to.
    struct Wakes {
        registry: std::sync::Weak<Registry>,
        package: Arc<Loaded>,
        heard: Arc<Heard>,
        wakes: bool,
    }

    #[async_trait::async_trait]
    impl harnix_host_api::Waker for Wakes {
        async fn wake(&self) -> harnix_ext::Rpc<()> {
            if !self.wakes {
                return Err(RpcError::new(harnix_ext::codes::INSTANCE_UNAVAILABLE, "it did not come up"));
            }
            self.registry.upgrade().unwrap().insert(self.package.clone(), self.heard.clone());
            Ok(())
        }
    }

    /// A process let go while idle is woken to decide, as in-process its hook would run; one that
    /// does not wake, or one that exited and is not up again in time, has the call refused. A
    /// package stopped decides nothing.
    #[tokio::test]
    async fn a_package_not_up_is_woken_to_decide_or_the_call_is_refused() {
        let registry = Arc::new(Registry::default());
        let heard = Arc::new(Heard::default());
        let own = package("acme.own", EventScope::Own);
        let source = ProcControl { registry: registry.clone(), within: Duration::from_millis(300) };
        let hook = PackageEvents::new(own.clone(), Arc::new(source));
        let tool = harnix_pkg::tool_name("acme.own", "search");
        let facts = ToolCallFacts::new(&tool, json!({}), Cancel::new());
        let asleep = |wakes: bool| {
            registry.insert(own.clone(), heard.clone());
            let waker = Wakes { registry: Arc::downgrade(&registry), package: own.clone(), heard: heard.clone(), wakes };
            registry.sleep("acme.own", Arc::new(waker));
        };

        asleep(true);
        assert!(matches!(hook.before(&facts).await, HookDecision::Proceed));
        assert_eq!(heard.0.lock().unwrap().as_slice(), [format!("acme.own {tool}")], "woken, and asked");
        assert!(registry.control("acme.own").is_some());

        asleep(false);
        let HookDecision::Block(why) = hook.before(&facts).await else { panic!("a call went by unasked") };
        assert!(why.contains("acme.own") && why.contains("not up"), "{why}");

        // Exited, started again: waited for, and refused when it is not up in time.
        registry.remove("acme.own");
        registry.restarting("acme.own", true);
        assert!(matches!(hook.before(&facts).await, HookDecision::Block(_)));
        let back = {
            let (registry, own, heard) = (registry.clone(), own.clone(), heard.clone());
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(100)).await;
                registry.insert(own, heard);
            })
        };
        assert!(matches!(hook.before(&facts).await, HookDecision::Proceed));
        back.await.unwrap();
        assert_eq!(heard.0.lock().unwrap().len(), 2);

        // Stopped.
        registry.remove("acme.own");
        assert!(matches!(hook.before(&facts).await, HookDecision::Proceed));
        assert_eq!(heard.0.lock().unwrap().len(), 2);
    }
}
