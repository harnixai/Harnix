//! The process's own engine and what its host shares with it: the agent side of the host
//! (`Agent`) over the engine, the tools its package offers in the engine's sessions, the turn
//! chains the product told of, and a tool call's progress to the session that made it.
//!
//! The engine is the process's own, served to the product on the stream it inherited
//! (`harnix_engine::Engine::serve`); it is started from an `EngineProfile` on `run/engine/`,
//! with provider settings the product wrote there beforehand. Nothing of the product's engine
//! policy is in it.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use async_trait::async_trait;
use base64::Engine as _;
use harnix_engine::DaemonLink;
use harnix_engine_link::ops::EngineOps;
use harnix_engine_api::{
    Cancel, ChainLink, HookDecision, Permission, SessionRef, Tool, ToolCallFacts, ToolCx, ToolError, ToolHook,
    ToolOutput, ToolProvider, ToolSpec, ToolsChanged,
};
use harnix_engine_link::{ChainSource, EngineLink};
use harnix_pkg::acquire::refused;
use harnix_pkg::tool_name;
use harnix_pkg_host::{Host, HttpFetcher, HttpRequest, HttpResponse};
use harnix_pkg_port::{
    codes, Agent, AgentInstall, AgentRef, AgentSwitch, CallAs, CallFunction, CallMeta, Control, Failure, Fetch, Fetched, HookCall,
    HookReply, Kernel, Offer, Progress, Publish, Registration, RpcError, Subscription, ToolCall, ToolDef,
    ToolReply, TurnChain, SessionTurn,
};
use serde_json::{json, Value};

/// The provider's name in every session.
const NAME: &str = "harnix-extension";

/// Where one tool call's progress goes, by the call's id.
type Listener = Arc<dyn Fn(&str) + Send + Sync>;

/// The state the host's agent side, the engine's tools and the product's wire share.
pub(crate) struct Local {
    /// The name its engine goes by: what a turn's chain is told under.
    instance: String,
    /// The wire's kernel, which what a package asks of the product goes to.
    wire: Arc<dyn Kernel>,
    host: OnceLock<Weak<Host>>,
    link: OnceLock<Arc<DaemonLink>>,
    offers: Mutex<BTreeMap<String, Offer>>,
    listeners: Mutex<HashMap<String, Listener>>,
    hooks: AtomicU64,
    /// Fired when an offer comes or goes: the tool provider answers another set then.
    changed: ToolsChanged,
}

impl Local {
    pub(crate) fn new(ext: &str, wire: Arc<dyn Kernel>) -> Arc<Self> {
        Arc::new(Self {
            instance: format!("proc.{ext}"),
            wire,
            host: OnceLock::new(),
            link: OnceLock::new(),
            offers: Mutex::new(BTreeMap::new()),
            listeners: Mutex::new(HashMap::new()),
            hooks: AtomicU64::new(0),
            changed: ToolsChanged::new(),
        })
    }

    pub(crate) fn instance(&self) -> &str {
        &self.instance
    }

    pub(crate) fn host_is(&self, host: &Arc<Host>) {
        let _ = self.host.set(Arc::downgrade(host));
    }

    pub(crate) fn link_is(&self, link: Arc<DaemonLink>) {
        let _ = self.link.set(link);
    }

    fn control(&self) -> Option<Arc<dyn Control>> {
        Some(self.host.get()?.upgrade()? as Arc<dyn Control>)
    }

    fn ops(&self) -> Result<&dyn EngineOps, RpcError> {
        match self.link.get() {
            Some(link) => Ok(link.ops()),
            None => Err(refused("this extension process's engine is not up")),
        }
    }

    fn listen(&self, call_id: &str, listener: Listener) {
        self.listeners.lock().unwrap_or_else(|e| e.into_inner()).insert(call_id.to_string(), listener);
    }

    fn unlisten(&self, call_id: &str) {
        self.listeners.lock().unwrap_or_else(|e| e.into_inner()).remove(call_id);
    }

    fn offered(&self) -> Vec<Offer> {
        self.offers.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect()
    }
}

/// What the host asks of the product goes over the wire; a tool call's progress goes to the
/// session that made the call when there is one here, and to the product otherwise.
#[async_trait]
impl Kernel for Local {
    async fn register(&self, meta: CallMeta, registration: Registration) -> Result<(), RpcError> {
        self.wire.register(meta, registration).await
    }

    async fn withdraw(&self, meta: CallMeta, package: String) -> Result<(), RpcError> {
        self.wire.withdraw(meta, package).await
    }

    async fn call(&self, meta: CallMeta, call: CallAs) -> Result<Value, RpcError> {
        self.wire.call(meta, call).await
    }

    async fn publish(&self, meta: CallMeta, publish: Publish) -> Result<(), RpcError> {
        self.wire.publish(meta, publish).await
    }

    async fn subscribe(&self, meta: CallMeta, subscription: Subscription) -> Result<Value, RpcError> {
        self.wire.subscribe(meta, subscription).await
    }

    async fn unsubscribe(&self, meta: CallMeta, subscription: Subscription) -> Result<(), RpcError> {
        self.wire.unsubscribe(meta, subscription).await
    }

    async fn fetch(&self, meta: CallMeta, fetch: Fetch) -> Result<Fetched, RpcError> {
        self.wire.fetch(meta, fetch).await
    }

    async fn turn_chain(&self, meta: CallMeta, turn: SessionTurn) -> Result<TurnChain, RpcError> {
        self.wire.turn_chain(meta, turn).await
    }

    /// The product's to decide: it holds the call to the agent package it installed for the
    /// package (`OwnAgent`) and runs it in the engine that package is in.
    async fn call_function(&self, meta: CallMeta, call: CallFunction) -> Result<Value, RpcError> {
        self.wire.call_function(meta, call).await
    }

    fn progress(&self, progress: Progress) {
        let listener = self.listeners.lock().unwrap_or_else(|e| e.into_inner()).get(&progress.call_id).cloned();
        match listener {
            Some(listener) => listener(&progress.text),
            None => self.wire.progress(progress),
        }
    }
}

/// A package's HTTP, which the product sends: `net` is judged where it is sent.
pub(crate) struct WireFetcher(pub(crate) Arc<dyn Kernel>);

#[async_trait]
impl HttpFetcher for WireFetcher {
    async fn fetch(&self, package: &str, request: HttpRequest) -> Result<HttpResponse, String> {
        let b64 = base64::engine::general_purpose::STANDARD;
        let fetch = Fetch {
            package: package.to_string(),
            method: request.method,
            url: request.url,
            headers: request.headers,
            body_b64: request.body.map(|body| b64.encode(body)),
        };
        let fetched = self.0.fetch(CallMeta::default(), fetch).await.map_err(|e| e.message)?;
        let body = b64.decode(fetched.body_b64).map_err(|e| format!("the product's answer: {e}"))?;
        Ok(HttpResponse { status: fetched.status, headers: fetched.headers, body })
    }
}

/// The turns the product told of, for the tool calls of this process's own sessions.
impl ChainSource for Local {
    fn chain(&self, session: &SessionRef) -> Vec<ChainLink> {
        let host = self.host.get().and_then(Weak::upgrade);
        host.and_then(|host| host.turn_chain(&session.instance, &session.session_id)).unwrap_or_default()
    }
}

#[async_trait]
impl Agent for Local {
    async fn has_instance(&self, instance: String) -> Result<bool, RpcError> {
        Ok(instance == self.instance)
    }

    async fn install_agent(&self, a: AgentInstall) -> Result<Value, RpcError> {
        let params = json!({"name": a.name, "version": a.version, "download_url": format!("file://{}", a.archive.display())});
        // Under the kernel's row names, as the hub passes them through: the engine crate says them
        // in the engine's own words.
        let answer = self.ops()?.passthrough("engine.plugin.install", params).await?;
        Ok(answer.get("disclosure").cloned().unwrap_or(answer))
    }

    async fn uninstall_agent(&self, a: AgentRef) -> Result<(), RpcError> {
        self.ops()?.passthrough("engine.plugin.uninstall", json!({"name": a.name, "version": a.version})).await.map(|_| ())
    }

    async fn switch_agent(&self, s: AgentSwitch) -> Result<(), RpcError> {
        let method = if s.on { "engine.plugin.enable" } else { "engine.plugin.disable" };
        self.ops()?.passthrough(method, json!({"name": s.name})).await.map(|_| ())
    }

    async fn expose_tools(&self, offer: Offer) -> Result<(), RpcError> {
        {
            let mut offers = self.offers.lock().unwrap_or_else(|e| e.into_inner());
            match offer.tools.is_empty() && !offer.component {
                true => offers.remove(&offer.package),
                false => offers.insert(offer.package.clone(), offer),
            };
        }
        self.changed.notify();
        // Taken once the engine has it: the product builds this engine's sessions on a connection
        // of its own, with whatever this one had declared by then.
        match self.link.get() {
            Some(link) => link.declare().await,
            None => Ok(()),
        }
    }
}

/// The package's tools and hooks in every session this process's engine builds.
pub(crate) struct LocalTools(pub(crate) Arc<Local>);

impl ToolProvider for LocalTools {
    fn name(&self) -> &str {
        NAME
    }

    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        let mut tools: Vec<Arc<dyn Tool>> = Vec::new();
        for offer in self.0.offered().into_iter().filter(|o| o.component) {
            for def in &offer.tools {
                let name = tool_name(&offer.package, &def.name);
                let schema = serde_json::from_str(&def.input_schema).unwrap_or_else(|_| json!({"type": "object"}));
                let mut spec = ToolSpec::new(&name, &def.description, schema).source(&format!("ext:{}", offer.package));
                if let Some(doc) = &def.doc {
                    spec = spec.doc(doc);
                }
                if def.read_only {
                    spec = spec.read_only();
                }
                if def.concurrency_safe {
                    spec = spec.concurrency_safe();
                }
                tools.push(Arc::new(PackageTool {
                    spec,
                    def: def.clone(),
                    package: offer.package.clone(),
                    title: offer.title.clone(),
                    local: self.0.clone(),
                }));
            }
        }
        tools
    }

    fn hooks(&self) -> Vec<Arc<dyn ToolHook>> {
        self.0
            .offered()
            .into_iter()
            .filter(|o| o.component)
            .map(|offer| {
                Arc::new(PackageEvents { package: offer.package, local: self.0.clone() }) as Arc<dyn ToolHook>
            })
            .collect()
    }

    fn changes(&self) -> Vec<ToolsChanged> {
        vec![self.0.changed.clone()]
    }
}

/// Run `call` (a tool call or a hook named `call_id`), and cancel it in the host if `cancel` fires
/// first. The call is polled first, so the host has its cancellation before it can be asked to.
async fn cancellable<T>(control: &Arc<dyn Control>, call_id: &str, cancel: &Cancel, call: impl std::future::Future<Output = T>) -> T {
    tokio::pin!(call);
    tokio::select! {
        biased;
        out = &mut call => out,
        _ = cancel.cancelled() => {
            let _ = control.cancel(CallMeta::default(), call_id.to_string()).await;
            call.await
        }
    }
}

/// One package's tool, as a session has it.
struct PackageTool {
    spec: ToolSpec,
    def: ToolDef,
    package: String,
    title: Option<String>,
    local: Arc<Local>,
}

#[async_trait]
impl Tool for PackageTool {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    /// Every call asks first: a tool's `read-only` claim is the package's own word.
    fn permission(&self, _: &Value) -> Permission {
        Permission::Ask(format!(
            "The package `{}` wants to run its tool `{}`",
            self.title.as_deref().unwrap_or(&self.package),
            self.def.name
        ))
    }

    async fn call(&self, cx: ToolCx, input: Value) -> Result<ToolOutput, ToolError> {
        let Some(control) = self.local.control() else {
            return Err(ToolError::NotFound(format!("`{}` is not running", self.package)));
        };
        let call_id = cx.tool_use_id().to_string();
        {
            let progress = cx.progress().clone();
            self.local.listen(&call_id, Arc::new(move |text: &str| progress.send(text)));
        }
        let call = ToolCall {
            package: self.package.clone(),
            tool: self.def.name.clone(),
            input,
            call_id: call_id.clone(),
            project: (!cx.project().as_os_str().is_empty()).then(|| cx.project().to_path_buf()),
            progress: true,
        };
        // On behalf of the session's turn: what the tool calls carries the turn's chain, and the
        // turn itself when the engine said which.
        let meta = CallMeta::default().chain(cx.chain().iter().cloned()).with_turn(cx.turn());
        let reply = cancellable(&control, &call_id, cx.cancel(), control.call_tool(meta, call)).await;
        self.local.unlisten(&call_id);
        match reply {
            Ok(ToolReply::Output { content, structured, is_error }) => {
                let out = if is_error { ToolOutput::error(content) } else { ToolOutput::text(content) };
                Ok(out.with_structured(structured))
            }
            Ok(ToolReply::Failed { failure: Failure::Cancelled, .. }) => Err(ToolError::Cancelled),
            Ok(ToolReply::Failed { message, .. }) => Ok(ToolOutput::error(format!("{}: {message}", self.package))),
            Err(e) if e.code == codes::METHOD_NOT_FOUND => Err(ToolError::NotFound(e.message)),
            Err(e) => Ok(ToolOutput::error(format!("{}: {}", self.package, e.message))),
        }
    }
}

/// A package's `events`, before every tool call of one session.
struct PackageEvents {
    package: String,
    local: Arc<Local>,
}

#[async_trait]
impl ToolHook for PackageEvents {
    async fn before(&self, call: &ToolCallFacts) -> HookDecision {
        let Some(control) = self.local.control() else {
            return HookDecision::Proceed;
        };
        let call_id = format!("hook-{}", self.local.hooks.fetch_add(1, Ordering::Relaxed));
        let hook = HookCall {
            package: self.package.clone(),
            event: "tool.before".into(),
            payload: json!({"tool": call.name(), "input": call.input(), "session_id": call.session_id(), "depth": call.depth()}),
            call_id: call_id.clone(),
        };
        let decision = cancellable(&control, &call_id, call.cancel(), control.hook(CallMeta::default(), hook))
            .await
            .unwrap_or_else(|e| HookReply::Failed(e.message));
        match decision {
            HookReply::Proceed => HookDecision::Proceed,
            HookReply::Block(reason) => {
                tracing::info!(package = %self.package, tool = %call.name(), %reason, "a package refused a tool call");
                HookDecision::Block(format!("refused by the package `{}`: {reason}", self.package))
            }
            HookReply::AddContext(note) => match harnix_pkg::note_for(&self.package, call.name(), &note) {
                Some(note) => HookDecision::AddContext(note),
                None => HookDecision::Proceed,
            },
            HookReply::Failed(failure) => {
                tracing::warn!(package = %self.package, tool = %call.name(), %failure, "a package's event hook failed; the call goes on");
                HookDecision::Proceed
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The product's side of the wire: it answers a function call, and nothing else is asked.
    struct Product;

    #[async_trait]
    impl Kernel for Product {
        async fn register(&self, _: CallMeta, _: Registration) -> Result<(), RpcError> {
            unreachable!()
        }
        async fn withdraw(&self, _: CallMeta, _: String) -> Result<(), RpcError> {
            unreachable!()
        }
        async fn call(&self, _: CallMeta, _: CallAs) -> Result<Value, RpcError> {
            unreachable!()
        }
        async fn publish(&self, _: CallMeta, _: Publish) -> Result<(), RpcError> {
            unreachable!()
        }
        async fn subscribe(&self, _: CallMeta, _: Subscription) -> Result<Value, RpcError> {
            unreachable!()
        }
        async fn unsubscribe(&self, _: CallMeta, _: Subscription) -> Result<(), RpcError> {
            unreachable!()
        }
        async fn fetch(&self, _: CallMeta, _: Fetch) -> Result<Fetched, RpcError> {
            unreachable!()
        }
        async fn turn_chain(&self, _: CallMeta, _: SessionTurn) -> Result<TurnChain, RpcError> {
            unreachable!()
        }
        async fn call_function(&self, _: CallMeta, c: CallFunction) -> Result<Value, RpcError> {
            Ok(json!({"function": c.function, "session": c.session}))
        }
        fn progress(&self, _: Progress) {}
    }

    #[tokio::test]
    async fn a_packages_call_of_its_own_function_goes_to_the_product() {
        let local = Local::new("acme.notes", Arc::new(Product));
        let call = CallFunction {
            package: "acme.notes".into(),
            function: "acme-notes.check".into(),
            input: json!({}),
            session: Some("s1".into()),
            writes: false,
            timeout_ms: Some(500),
        };
        let answered = Kernel::call_function(&*local, CallMeta::default(), call).await.unwrap();
        assert_eq!(answered, json!({"function": "acme-notes.check", "session": "s1"}));
    }
}

#[cfg(test)]
mod declared {
    use super::*;
    use harnix_engine::{Connection, DaemonLink};
    use harnix_engine_link::link::InstanceCarrier;
    use harnix_engine_link::EngineControl;

    /// The product's side of the wire: nothing of it is asked here.
    struct Nobody;

    #[async_trait]
    impl Kernel for Nobody {
        async fn register(&self, _: CallMeta, _: Registration) -> Result<(), RpcError> {
            unreachable!()
        }
        async fn withdraw(&self, _: CallMeta, _: String) -> Result<(), RpcError> {
            unreachable!()
        }
        async fn call(&self, _: CallMeta, _: CallAs) -> Result<Value, RpcError> {
            unreachable!()
        }
        async fn publish(&self, _: CallMeta, _: Publish) -> Result<(), RpcError> {
            unreachable!()
        }
        async fn subscribe(&self, _: CallMeta, _: Subscription) -> Result<Value, RpcError> {
            unreachable!()
        }
        async fn unsubscribe(&self, _: CallMeta, _: Subscription) -> Result<(), RpcError> {
            unreachable!()
        }
        async fn fetch(&self, _: CallMeta, _: Fetch) -> Result<Fetched, RpcError> {
            unreachable!()
        }
        async fn turn_chain(&self, _: CallMeta, _: SessionTurn) -> Result<TurnChain, RpcError> {
            unreachable!()
        }
        fn progress(&self, _: Progress) {}
    }

    /// The product drives this engine's sessions on a connection of its own, which builds a session
    /// with what the process's connection declared by then: the tools are declared by the time the
    /// offer is taken, so a session the product creates as soon as it hears the package running
    /// has them. Seen from the product's connection: declaring a tool of the same name is refused,
    /// as another connection's.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_offer_is_declared_to_the_engine_before_it_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        let local = Local::new("example.showcase", Arc::new(Nobody));
        let (theirs, ours) = tokio::net::UnixStream::pair().unwrap();
        let keys = Arc::new(crate::keys::WireKeys::new(Arc::new(Nobody), tokio::runtime::Handle::current(), None));
        let engine = crate::serve_engine("example.showcase", &local, keys, dir.path(), None, ours).await.unwrap();
        let product = DaemonLink::new(InstanceCarrier::Adopted, "proc.example.showcase");
        let _taken = product.take(Connection::unix(theirs), None).await.unwrap_or_else(|e| panic!("{e:?}"));

        let def = ToolDef {
            name: "echo".into(),
            description: "Says it back.".into(),
            doc: None,
            input_schema: r#"{"type":"object"}"#.into(),
            read_only: true,
            concurrency_safe: true,
        };
        let offer = Offer { package: "example.showcase".into(), title: None, version: "0.1.0".into(), component: true, tools: vec![def] };
        local.expose_tools(offer).await.unwrap();

        let name = tool_name("example.showcase", "echo");
        let decl = json!({"name": name, "description": "the product's own", "input_schema": {"type": "object"}});
        let answer = product.ops().passthrough("daemon.setHostTools", json!({"host_tools": [decl]})).await.unwrap();
        assert_eq!(answer["host_tools"], json!([]), "the process's connection had not declared it: {answer}");
        assert!(answer["refused"].to_string().contains("another connection"), "{answer}");
        engine.shutdown().await;
    }
}
