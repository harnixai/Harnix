//! What a package's VM is lent (`harnix_pkg_vm::VmHost`), what answers its methods, and what
//! it is counted by.
//!
//! A package reaches the product, and the product reaches it, through the registration the
//! host makes for it ([`Kernel::register`]). That registration is everything the package is
//! to the rest of the product:
//!
//! - **Its methods** (`[[method]]`, `<id>.<name>`) are declared with the principals the
//!   manifest names, so a call from the page, an extension or another package is admitted and
//!   audited before [`Method::answer`] sees it. Its params are checked against the declared schema
//!   here, then the call queues for the resident backend's `handle`.
//! - **Its topics** (`[[topic]]`) are the only ones `host.publish` reaches, in the order the
//!   backend published them.
//! - **Its `calls` capability** is what `host.call` and `host.subscribe` may reach as
//!   `ext:<id>`; the kernel decides, grants and audits. Whatever it refuses is kept here too,
//!   for the settings' diagnostics.
//! - **Its spaces** (`[[space]]`) are listed with every other.
//!
//! **A call's chain.** Every call the host serves for the product comes with its [`CallMeta`], and
//! is kept here while it runs ([`Bridge::serve`]): a `host.call` the package makes while serving
//! it names it as its parent, and — when it holds the backend (a method call, `init`) — carries its
//! chain with the package held on it. A call that comes back into this backend while the
//! backend still serves the call the chain holds it on is refused at once, however it travelled
//! ([`Bridge::holds_backend`]); one whose call was answered long ago is not. What the backend does
//! on its own — a timer firing, a topic value — is served the same way, under an id the VM made
//! for it ([`VmHost::delivering`]): a call it makes then holds the package on that id.
//!
//! Who may call a package's methods, then: whoever its manifest names — `device` (the
//! default) is every paired device and so the page, under its token, `extension` every extension (a
//! compiled-in extension, or another package whose `calls` list the method), `kernel` the product
//! itself — and always the package itself, whose tools reach their backend that way. A session
//! does not call methods: the agent uses the package's tools, and a tool that needs the
//! backend's state asks for it with `host.call`.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use harnix_pkg_port::{
    is_function_name, CallAs, CallFunction, CallMeta, Failure, Kernel, Publish, RpcError, SettledTurn, Subject, Subscription,
};
use harnix_pkg_vm::{FunctionCall, VmHost, PackageVm, CallFailure, WeakPackageVm};
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};

use harnix_pkg_port::codes;
use harnix_contract::sync::lock;

use crate::turns::{TurnEvent, Turns, STATUS_TOPIC};

/// Refused calls kept per package for the settings' diagnostics.
const REFUSALS_KEPT: usize = 20;
/// Publishes waiting for the kernel, and topic values waiting for the backend's VM to start.
/// Past this the package (or the hub, for what it subscribed to) is outrunning what takes them,
/// and dropping — counted — beats growing without bound.
pub(crate) const QUEUE: usize = 256;
/// Method errors kept per package.
const ERRORS_KEPT: usize = 20;

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// A call of the product's the host is serving for one package.
struct Served {
    meta: CallMeta,
    /// It holds the resident backend: a call made while serving it waits on it.
    holds: bool,
    /// How many times it is being served (a product that reuses an id for two calls at once).
    count: usize,
}

/// Ids for calls the product sent with none.
static UNNAMED: AtomicU64 = AtomicU64::new(1);

/// While held, the call is being served ([`Bridge::serve`]).
pub(crate) struct Serving {
    bridge: Arc<Bridge>,
    id: String,
}

impl Serving {
    /// The id the call is served under: the product's, or one made for it when it gave none.
    pub(crate) fn id(&self) -> &str {
        &self.id
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        leave(&mut lock(&self.bridge.served), &self.id);
    }
}

fn enter(served: &mut HashMap<String, Served>, id: &str, meta: CallMeta, holds: bool) {
    let entry = served.entry(id.to_string()).or_insert(Served { meta, holds, count: 0 });
    entry.holds |= holds;
    entry.count += 1;
}

fn leave(served: &mut HashMap<String, Served>, id: &str) {
    if let Some(entry) = served.get_mut(id) {
        entry.count -= 1;
        if entry.count == 0 {
            served.remove(id);
        }
    }
}

/// What one package did, as the settings' diagnostics show it. Every count it makes bumps the host's
/// generation (`Host::generation`): what the package does on its own — a timer's work, what
/// it publishes — moves it as much as a call does.
#[derive(Default)]
pub struct Stats {
    inner: Mutex<Counted>,
    generation: Arc<AtomicU64>,
}

#[derive(Default)]
struct Counted {
    /// Per method: calls, and how many of them failed.
    methods: BTreeMap<String, (u64, u64)>,
    /// `host.call`s it made, and how many were refused.
    hub_calls: u64,
    published: u64,
    /// What a full queue dropped: publishes, values for the backend, a tool call's progress.
    dropped_publishes: u64,
    dropped_topic_values: u64,
    dropped_progress: u64,
    errors: VecDeque<Value>,
    refused: VecDeque<Value>,
}

impl Stats {
    /// The counts, to change: the generation moves with them.
    fn counted(&self) -> MutexGuard<'_, Counted> {
        self.generation.fetch_add(1, Ordering::Relaxed);
        lock(&self.inner)
    }

    pub(crate) fn method(&self, name: &str, error: Option<&RpcError>) {
        let mut c = self.counted();
        let entry = c.methods.entry(name.to_string()).or_default();
        entry.0 += 1;
        if let Some(e) = error {
            entry.1 += 1;
            if c.errors.len() == ERRORS_KEPT {
                c.errors.pop_front();
            }
            c.errors.push_back(json!({"method": name, "code": e.code, "message": e.message, "at_ms": now_ms()}));
        }
    }

    /// A call the package made as itself (`host.call`, `host.subscribe`) and how it ended.
    fn hub(&self, what: &str, outcome: &Result<Value, RpcError>) {
        let mut c = self.counted();
        c.hub_calls += 1;
        if let Err(e) = outcome {
            if e.code == codes::REFUSED {
                if c.refused.len() == REFUSALS_KEPT {
                    c.refused.pop_front();
                }
                c.refused.push_back(json!({"method": what, "reason": e.message, "at_ms": now_ms()}));
            }
        }
    }

    pub(crate) fn dropped_progress(&self) {
        self.counted().dropped_progress += 1;
    }

    pub fn report(&self) -> Value {
        let c = lock(&self.inner);
        let calls: u64 = c.methods.values().map(|(n, _)| n).sum();
        let errors: u64 = c.methods.values().map(|(_, e)| e).sum();
        json!({
            "calls": calls,
            "errors": errors,
            "methods": c.methods.iter().map(|(name, (n, e))| json!({"name": name, "calls": n, "errors": e})).collect::<Vec<_>>(),
            "hub_calls": c.hub_calls,
            "published": c.published,
            "dropped": {
                "publishes": c.dropped_publishes,
                "topic_values": c.dropped_topic_values,
                "progress": c.dropped_progress,
            },
            // Newest first.
            "recent_errors": c.errors.iter().rev().collect::<Vec<_>>(),
            "refused": c.refused.iter().rev().collect::<Vec<_>>(),
        })
    }
}

/// What the package's VM is lent: the kernel behind `call`, `publish` and `subscribe`, the
/// secrets the profile gives it, and the queue its subscriptions' values wait in until the VM has
/// started.
pub struct Bridge {
    package: String,
    kernel: Arc<dyn Kernel>,
    /// `[[topic]]`: all `host.publish` may reach.
    topics: BTreeSet<String>,
    /// `[ext.packages.secrets."<id>"]`: what `host.secret` reads, for a name `env` declares.
    secrets: BTreeMap<String, String>,
    /// Publishes, in the order the backend made them, to one task that hands them to the kernel.
    publish: mpsc::Sender<(String, Value)>,
    /// Topic values for the backend's `on-topic`, held until its VM has started.
    topic_values: mpsc::Sender<(String, Value)>,
    started: Mutex<Option<oneshot::Sender<WeakPackageVm>>>,
    pub stats: Arc<Stats>,
    /// The product's calls being served for the package, by the id each was served under.
    served: Mutex<HashMap<String, Served>>,
    /// While its VM starts: the start it serves, which `init`'s calls are made for.
    booting: Mutex<Option<String>>,
    /// The timer firing or topic value the backend answers now, by the id the VM gave it.
    delivering: Mutex<Option<String>>,
    /// Turn events waiting for the package's `events` export.
    events: Mutex<Option<mpsc::Sender<TurnEvent>>>,
    /// `[plugin] name` of the package's agent package: what `host.call-function` adds to a name.
    plugin: Mutex<Option<String>>,
    /// The VM, once it has started: where turn events go.
    vm: Mutex<Option<WeakPackageVm>>,
    /// The turns of the package's own spaces, while it asked for turn events.
    turns: Mutex<Option<Turns>>,
    /// The topics the backend itself subscribed to: a status value the host watches for turns is
    /// the backend's only when it did.
    backend_topics: Mutex<BTreeSet<String>>,
    /// The last session status the hub gave, while either holds it: the backend and the host's
    /// watch for turns share one subscription, and whichever comes second starts from this.
    last_status: Mutex<Option<Value>>,
}

impl Bridge {
    /// `generation`: the host's, which every count this bridge makes moves.
    pub fn new(
        package: &str,
        topics: impl IntoIterator<Item = String>,
        secrets: BTreeMap<String, String>,
        kernel: Arc<dyn Kernel>,
        generation: Arc<AtomicU64>,
    ) -> Arc<Self> {
        let (publish, mut publish_rx) = mpsc::channel::<(String, Value)>(QUEUE);
        let (topic_values, mut values) = mpsc::channel::<(String, Value)>(QUEUE);
        let (started, vm) = oneshot::channel::<WeakPackageVm>();
        let stats = Arc::new(Stats {
            inner: Mutex::default(),
            generation,
        });
        // Values that arrive while `init` is still running wait here; the VM queues them behind it.
        tokio::spawn(async move {
            let Ok(vm) = vm.await else { return };
            while let Some((topic, value)) = values.recv().await {
                let Some(vm) = vm.upgrade() else { break };
                vm.deliver_topic(&topic, &value);
            }
        });
        {
            let (package, kernel, stats) = (package.to_string(), kernel.clone(), stats.clone());
            tokio::spawn(async move {
                while let Some((topic, value)) = publish_rx.recv().await {
                    let publish = Publish {
                        package: package.clone(),
                        topic: topic.clone(),
                        value,
                    };
                    match kernel.publish(CallMeta::default(), publish).await {
                        Ok(()) => stats.counted().published += 1,
                        // Withdrawn under it: nothing more can be published.
                        Err(e) => tracing::debug!(%package, %topic, error = %e.message, "not published"),
                    }
                }
            });
        }
        Arc::new(Self {
            package: package.to_string(),
            kernel,
            topics: topics.into_iter().collect(),
            secrets,
            publish,
            topic_values,
            started: Mutex::new(Some(started)),
            stats,
            served: Mutex::new(HashMap::new()),
            booting: Mutex::new(None),
            delivering: Mutex::new(None),
            events: Mutex::new(None),
            plugin: Mutex::new(None),
            vm: Mutex::new(None),
            turns: Mutex::new(None),
            backend_topics: Mutex::new(BTreeSet::new()),
            last_status: Mutex::new(None),
        })
    }

    /// Serve the product's call `meta` for as long as the answer is held, by `key`: the id the VM
    /// is told it serves (a method call's own id, a tool call's or a hook's). `holds`: it holds
    /// the resident backend. A call with no id is given one.
    pub(crate) fn serve(self: &Arc<Self>, key: &str, meta: &CallMeta, holds: bool) -> Serving {
        let id = match key {
            "" => format!("unnamed-{}", UNNAMED.fetch_add(1, Ordering::Relaxed)),
            key => key.to_string(),
        };
        let meta = match meta.call_id() {
            "" => meta.clone().with_call_id(id.as_str()),
            _ => meta.clone(),
        };
        enter(&mut lock(&self.served), &id, meta, holds);
        Serving { bridge: self.clone(), id }
    }

    /// While the VM starts, `init`'s calls are made for `start`.
    pub(crate) fn booting(&self, start: Option<&str>) {
        *lock(&self.booting) = start.map(str::to_string);
    }

    /// Whether the backend is still serving the call `call`: a call whose chain holds the
    /// package on it would wait for itself.
    pub fn holds_backend(&self, call: &str) -> bool {
        lock(&self.served).get(call).is_some_and(|s| s.holds)
    }

    /// The metadata of a call the package makes while serving `serving` (or `init`'s call,
    /// while it starts): that call its parent, its chain the served call's — with the
    /// package held on it when it holds the backend — and its deadline the same.
    fn made_within(&self, serving: Option<&str>) -> CallMeta {
        let booting = lock(&self.booting).clone();
        let Some(id) = serving.map(str::to_string).or(booting) else {
            return CallMeta::default();
        };
        match lock(&self.served).get(&id) {
            Some(served) => served.meta.child(&self.package, served.holds),
            None => CallMeta::default(),
        }
    }

    /// The name of the package's agent package, for `host.call-function`. None: it has none, and
    /// the call is refused.
    pub fn agent_plugin(&self, plugin: Option<String>) {
        *lock(&self.plugin) = plugin;
    }

    /// A value on a topic it subscribed to, from the kernel. The session status the host watches
    /// for turn events is read for them, and goes on to the backend only if it subscribed too.
    pub fn deliver(self: &Arc<Self>, topic: String, value: Value) {
        if topic == STATUS_TOPIC {
            *lock(&self.last_status) = Some(value.clone());
            let events = lock(&self.turns).as_mut().map(|turns| turns.observe(&value));
            if let Some(events) = events {
                for event in events {
                    self.fire(event);
                }
                if !lock(&self.backend_topics).contains(&topic) {
                    return;
                }
            }
        }
        self.queue_value(topic, value);
    }

    /// A turn of the package's own space settled, as the product recorded it: told to its
    /// `events` export with its outcome, if it watches turns and was not told already.
    pub fn settled(self: &Arc<Self>, turn: SettledTurn) {
        let events = lock(&self.turns)
            .as_mut()
            .map(|turns| turns.settled(&turn.instance, &turn.session_id, &turn.turn_id, turn.outcome));
        for event in events.into_iter().flatten() {
            self.fire(event);
        }
    }

    /// Watch the package's own spaces' turns for the events in `wants`: subscribes to the session
    /// status in its name — the hub holds it to the spaces it claims, and the manifest checks its
    /// `calls` lists the topic — and tells its `events` export each turn that starts or settles,
    /// in order, one at a time. A failing handler is logged, and the next event goes on.
    pub async fn watch_turns(self: &Arc<Self>, wants: Vec<String>) -> Result<(), String> {
        let mut rx = self.subscribe_turns(wants).await?;
        let bridge = Arc::downgrade(self);
        tokio::spawn(async move {
            while let Some(event) = rx.recv().await {
                let Some(bridge) = bridge.upgrade() else { break };
                bridge.tell(event).await;
            }
        });
        Ok(())
    }

    /// The subscription and the queue of events [`Bridge::watch_turns`] hands to the package.
    async fn subscribe_turns(&self, wants: Vec<String>) -> Result<mpsc::Receiver<TurnEvent>, String> {
        let (tx, rx) = mpsc::channel::<TurnEvent>(QUEUE);
        let mut turns = Turns::new(wants);
        let held = lock(&self.backend_topics).contains(STATUS_TOPIC);
        let value = if held {
            // The backend's subscription already carries it: one is enough.
            lock(&self.last_status).clone().unwrap_or(Value::Null)
        } else {
            // Claiming no space: the product holds a package's subscription to its own.
            let outcome = self
                .kernel
                .subscribe(self.made_within(None), Subscription {
                    package: self.package.clone(),
                    topic: STATUS_TOPIC.to_string(),
                    params: json!({}),
                })
                .await;
            self.stats.hub(&format!("topic:{STATUS_TOPIC}"), &outcome);
            let answer = outcome.map_err(|e| e.message)?;
            *lock(&self.last_status) = Some(answer["value"].clone());
            answer["value"].clone()
        };
        turns.seed(&value);
        *lock(&self.events) = Some(tx);
        *lock(&self.turns) = Some(turns);
        Ok(rx)
    }

    /// The package stopped: its watch for turns ends, and the session status it held is given back
    /// to the hub. The backend letting go of the same topic was not passed on while the watch held
    /// it, so this is the one unsubscribe.
    pub async fn unwatch_turns(&self) {
        let watched = lock(&self.turns).take().is_some();
        *lock(&self.events) = None;
        // The backend still holding it keeps the subscription.
        if !watched || lock(&self.backend_topics).contains(STATUS_TOPIC) {
            return;
        }
        *lock(&self.last_status) = None;
        let _ = self
            .kernel
            .unsubscribe(CallMeta::default(), Subscription {
                package: self.package.clone(),
                topic: STATUS_TOPIC.to_string(),
                params: json!({}),
            })
            .await;
    }

    fn fire(&self, event: TurnEvent) {
        let tx = lock(&self.events).clone();
        if let Some(tx) = tx {
            if tx.try_send(event).is_err() {
                self.stats.counted().dropped_topic_values += 1;
                tracing::warn!(package = %self.package, "the package's turn event queue is full; an event dropped");
            }
        }
    }

    /// Offer one turn event to the package's `events` export. Fire and forget: the answer of a
    /// turn event is not read, and a failure is only logged.
    async fn tell(self: &Arc<Self>, event: TurnEvent) {
        let vm = lock(&self.vm).as_ref().and_then(WeakPackageVm::upgrade);
        let Some(vm) = vm else { return };
        let serving = self.serve("", &CallMeta::default(), false);
        let cancel = tokio_util::sync::CancellationToken::new();
        match vm.on_event_as(Some(serving.id()), event.event, &event.payload, &cancel).await {
            Ok(harnix_pkg_vm::HookDecision::Proceed) => {}
            Ok(_) => tracing::debug!(package = %self.package, event = event.event, "a turn event cannot be vetoed or add context; its answer is ignored"),
            Err(failure) => tracing::warn!(package = %self.package, event = event.event, %failure, "its events export failed on a turn event"),
        }
    }

    /// A private delivery must report loss to the program's session counter.
    pub(crate) fn sidecar(&self, value: Value) -> Result<(), RpcError> {
        self.topic_values.try_send(("$sidecar".into(), value)).map_err(|_| {
            self.stats.counted().dropped_topic_values += 1;
            RpcError::refused("sidecar receiver busy or closed")
        })
    }

    fn queue_value(&self, topic: String, value: Value) {
        if let Err(mpsc::error::TrySendError::Full(_)) = self.topic_values.try_send((topic, value)) {
            self.stats.counted().dropped_topic_values += 1;
            tracing::warn!(package = %self.package, "the backend's topic queue is full; a value dropped");
        }
    }

    /// The VM has started: hand it what arrived meanwhile, and everything after.
    pub fn started(&self, vm: &PackageVm) {
        *lock(&self.vm) = Some(vm.downgrade());
        if let Some(tx) = lock(&self.started).take() {
            let _ = tx.send(vm.downgrade());
        }
    }
}

#[async_trait]
impl VmHost for Bridge {
    async fn call(&self, package: &str, method: &str, params: Value) -> Result<Value, String> {
        self.call_within(package, None, method, params).await
    }

    async fn call_within(&self, _package: &str, serving: Option<&str>, method: &str, params: Value) -> Result<Value, String> {
        // On the same task, so a call that routes back into this backend is recognized by the VM
        // and refused rather than waiting for itself; and carrying the chain of the call it serves,
        // so the host recognizes it too when the route went through another task or process.
        let call = CallAs {
            package: self.package.clone(),
            method: method.to_string(),
            params,
        };
        let outcome = self.kernel.call(self.made_within(serving), call).await;
        self.stats.hub(method, &outcome);
        outcome.map_err(|e| e.message)
    }

    /// Served while it runs, holding the backend, as a call of the product's is: nothing waits on
    /// it, so the chain of what it calls starts with it.
    fn delivering(&self, _package: &str, serving: Option<&str>) {
        let mut served = lock(&self.served);
        let mut delivering = lock(&self.delivering);
        if let Some(done) = delivering.take() {
            leave(&mut served, &done);
        }
        if let Some(id) = serving {
            enter(&mut served, id, CallMeta::new(id), true);
            *delivering = Some(id.to_string());
        }
    }

    /// One function of the package's own agent package: the plugin's name is added here, so the
    /// call can only name its own plugin's; which sessions are its own is the product's to say,
    /// where the sessions are.
    async fn call_function(&self, _package: &str, serving: Option<&str>, call: FunctionCall) -> Result<Value, String> {
        let Some(plugin) = lock(&self.plugin).clone() else {
            return Err(format!("`{}` has no agent package, so it has no functions to call", self.package));
        };
        if !is_function_name(&call.name) {
            return Err(format!(
                "`{}` is not a function name: 1 to 32 lowercase letters, digits and `-`, starting with a letter, \
                 and no plugin before it (`{plugin}` is added)",
                call.name
            ));
        }
        let function = format!("{plugin}.{}", call.name);
        let request = CallFunction {
            package: self.package.clone(),
            function: function.clone(),
            input: call.input,
            session: call.session,
            writes: call.writes,
            timeout_ms: call.timeout_ms,
        };
        let outcome = self.kernel.call_function(self.made_within(serving), request).await;
        self.stats.hub(&format!("function:{function}"), &outcome);
        outcome.map_err(|e| e.message)
    }

    fn publish(&self, _package: &str, topic: &str, value: Value) -> Result<(), String> {
        if !self.topics.contains(topic) {
            return Err(format!(
                "`{topic}` is not a topic `{}` declared (`[[topic]]` in its manifest)",
                self.package
            ));
        }
        match self.publish.try_send((topic.to_string(), value)) {
            Ok(()) => Ok(()),
            Err(mpsc::error::TrySendError::Full(_)) => {
                self.stats.counted().dropped_publishes += 1;
                Err(format!(
                    "dropped: `{}` has {QUEUE} publishes waiting already; it publishes faster than \
                     they can be sent",
                    self.package
                ))
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                Err("the package is stopping".to_string())
            }
        }
    }

    async fn subscribe(&self, _package: &str, topic: &str, params: &Value) -> Result<(), String> {
        // The host's watch for turns holds the session status already: the backend shares it, and
        // starts from the last value it brought.
        if topic == STATUS_TOPIC && lock(&self.turns).is_some() {
            lock(&self.backend_topics).insert(topic.to_string());
            let value = lock(&self.last_status).clone();
            if let Some(value) = value.filter(|v| !v.is_null()) {
                self.queue_value(topic.to_string(), value);
            }
            return Ok(());
        }
        let outcome = self
            .kernel
            .subscribe(self.made_within(None), Subscription {
                package: self.package.clone(),
                topic: topic.to_string(),
                params: params.clone(),
            })
            .await;
        self.stats.hub(&format!("topic:{topic}"), &outcome);
        let answer = outcome.map_err(|e| e.message)?;
        lock(&self.backend_topics).insert(topic.to_string());
        if topic == STATUS_TOPIC {
            *lock(&self.last_status) = Some(answer["value"].clone());
        }
        // The value now, as any subscriber is given it; every later one comes from the kernel.
        let value = &answer["value"];
        if !value.is_null() {
            self.queue_value(topic.to_string(), value.clone());
        }
        Ok(())
    }

    async fn unsubscribe(&self, _package: &str, topic: &str, params: &Value) {
        lock(&self.backend_topics).remove(topic);
        // The host's own watch for turns holds the session status; the backend letting go of it
        // does not end that.
        if topic == STATUS_TOPIC && lock(&self.turns).is_some() {
            return;
        }
        let _ = self
            .kernel
            .unsubscribe(CallMeta::default(), Subscription {
                package: self.package.clone(),
                topic: topic.to_string(),
                params: params.clone(),
            })
            .await;
    }

    /// From the profile, never from this process's environment (`VmHost::secret`).
    fn secret(&self, _package: &str, key: &str) -> Option<String> {
        let value = self.secrets.get(key).cloned();
        if value.is_none() {
            tracing::debug!(package = %self.package, %key, "a declared secret the profile does not set");
        }
        value
    }
}

/// One `[[method]]`, answered by the resident backend.
pub struct Method {
    pub package: String,
    pub name: String,
    pub schema: Option<jsonschema::Validator>,
    /// An inbound HTTP request (`route:<name>`): whoever the carrier says called, the backend is
    /// told the caller is anonymous — the request carried no Harnix credential.
    pub anonymous: bool,
}

/// What the backend's `handle` is told of who called: `{"subject": "device:d1", "kind", "id"}`.
fn caller_json(caller: &Subject) -> Value {
    let mut caller_value = serde_json::to_value(caller).unwrap_or(json!({}));
    if let Some(obj) = caller_value.as_object_mut() {
        obj.insert("subject".into(), json!(caller.label()));
    }
    caller_value
}

/// What the backend's `handle` is told of a caller that carried no credential.
fn anonymous_json() -> Value {
    json!({"kind": "anonymous", "subject": "anonymous"})
}

pub(crate) fn failure_of(failure: &CallFailure) -> Failure {
    match failure {
        CallFailure::TimedOut => Failure::TimedOut,
        CallFailure::Cancelled => Failure::Cancelled,
        CallFailure::Faulted(_) => Failure::Faulted,
        CallFailure::Unavailable(_) | CallFailure::Reentrant(_) => Failure::Unavailable,
    }
}

impl Method {
    fn full(&self) -> String {
        format!("{}.{}", self.package, self.name)
    }

    /// Checked against its schema, then answered by `vm` (none: the package is not running),
    /// serving the product's call `serving`.
    pub async fn answer(
        &self,
        vm: Option<&PackageVm>,
        serving: &str,
        caller: &Subject,
        params: Value,
    ) -> Result<Value, RpcError> {
        let params = if params.is_null() { json!({}) } else { params };
        if let Some(schema) = &self.schema {
            let problems: Vec<String> = schema
                .iter_errors(&params)
                .take(5)
                .map(|e| {
                    let at = e.instance_path().to_string();
                    if at.is_empty() { e.to_string() } else { format!("{at}: {e}") }
                })
                .collect();
            if !problems.is_empty() {
                return Err(RpcError::invalid_params(format!(
                    "`{}`'s params do not match its schema: {}",
                    self.full(),
                    problems.join("; ")
                )));
            }
        }
        let Some(vm) = vm else {
            return Err(unavailable(&self.package, &self.full(), "the package is not running", "stopped"));
        };
        let caller = if self.anonymous { anonymous_json() } else { caller_json(caller) };
        match vm.handle_as(Some(serving), &self.name, &params, &caller).await {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(e)) => {
                let mut error = RpcError::new(e.code, e.message);
                error.data = e.data;
                Err(error)
            }
            Err(failure) => Err(no_answer(&self.package, &self.full(), &failure, vm)),
        }
    }
}

/// The backend gave no answer, in the codes a caller tells the reasons apart by: its timeout
/// passed (`DEADLINE_EXCEEDED`), the call was cancelled (`CANCELLED`), or the package could
/// not take it (`EXTENSION_UNAVAILABLE`, `data.failure` saying why: it crashed or was set aside —
/// `faulted` —, it is stopped, the call would have re-entered it).
pub(crate) fn no_answer(package: &str, method: &str, failure: &CallFailure, vm: &PackageVm) -> RpcError {
    let (code, why) = match failure {
        CallFailure::TimedOut => (codes::DEADLINE_EXCEEDED, "timed_out"),
        CallFailure::Cancelled => (codes::CANCELLED, "cancelled"),
        CallFailure::Faulted(_) => (codes::EXTENSION_UNAVAILABLE, "faulted"),
        CallFailure::Reentrant(_) => (codes::EXTENSION_UNAVAILABLE, "reentrant"),
        CallFailure::Unavailable(_) => match vm.health().state {
            harnix_pkg_vm::VmState::Disabled { .. } => (codes::EXTENSION_UNAVAILABLE, "faulted"),
            harnix_pkg_vm::VmState::Stopped => (codes::EXTENSION_UNAVAILABLE, "stopped"),
            _ => (codes::EXTENSION_UNAVAILABLE, "unavailable"),
        },
    };
    let mut e = RpcError::new(code, format!("`{method}`: {failure}"));
    e.data = Some(json!({"package": package, "failure": why}));
    e
}

/// The package cannot take the call (`EXTENSION_UNAVAILABLE`); `failure` says why:
/// `stopped`, `reentrant`.
pub(crate) fn unavailable(package: &str, method: &str, why: &str, failure: &str) -> RpcError {
    let mut e = RpcError::new(codes::EXTENSION_UNAVAILABLE, format!("`{method}`: {why}"));
    e.data = Some(json!({"package": package, "failure": failure}));
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A kernel that never takes a publish: one the package outruns.
    struct Stuck;

    #[async_trait]
    impl Kernel for Stuck {
        async fn publish(&self, _: CallMeta, _: Publish) -> Result<(), RpcError> {
            std::future::pending().await
        }
        async fn register(&self, _: CallMeta, _: harnix_pkg_port::Registration) -> Result<(), RpcError> {
            unreachable!()
        }
        async fn withdraw(&self, _: CallMeta, _: String) -> Result<(), RpcError> {
            unreachable!()
        }
        async fn call(&self, _: CallMeta, _: CallAs) -> Result<Value, RpcError> {
            unreachable!()
        }
        async fn subscribe(&self, _: CallMeta, _: Subscription) -> Result<Value, RpcError> {
            unreachable!()
        }
        async fn unsubscribe(&self, _: CallMeta, _: Subscription) -> Result<(), RpcError> {
            unreachable!()
        }
        async fn fetch(&self, _: CallMeta, _: harnix_pkg_port::Fetch) -> Result<harnix_pkg_port::Fetched, RpcError> {
            unreachable!()
        }
        async fn turn_chain(&self, _: CallMeta, _: harnix_pkg_port::SessionTurn) -> Result<harnix_pkg_port::TurnChain, RpcError> {
            unreachable!()
        }
        fn progress(&self, _: harnix_pkg_port::Progress) {
            unreachable!()
        }
    }

    /// A kernel that keeps the function calls it is asked, and answers a subscription with a
    /// status in which one session runs a turn.
    #[derive(Default)]
    struct Rec {
        functions: Mutex<Vec<(CallMeta, CallFunction)>>,
        subscribed: Mutex<Vec<Subscription>>,
        unsubscribed: Mutex<Vec<Subscription>>,
    }

    #[async_trait]
    impl Kernel for Rec {
        async fn register(&self, _: CallMeta, _: harnix_pkg_port::Registration) -> Result<(), RpcError> {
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
        async fn subscribe(&self, _: CallMeta, s: Subscription) -> Result<Value, RpcError> {
            lock(&self.subscribed).push(s);
            Ok(json!({"value": {"sessions": [{"instance": "main", "session_id": "old", "turn_id": "t0"}]}}))
        }
        async fn unsubscribe(&self, _: CallMeta, s: Subscription) -> Result<(), RpcError> {
            lock(&self.unsubscribed).push(s);
            Ok(())
        }
        async fn fetch(&self, _: CallMeta, _: harnix_pkg_port::Fetch) -> Result<harnix_pkg_port::Fetched, RpcError> {
            unreachable!()
        }
        async fn turn_chain(&self, _: CallMeta, _: harnix_pkg_port::SessionTurn) -> Result<harnix_pkg_port::TurnChain, RpcError> {
            unreachable!()
        }
        async fn call_function(&self, meta: CallMeta, call: CallFunction) -> Result<Value, RpcError> {
            lock(&self.functions).push((meta, call));
            Ok(json!({"checked": true}))
        }
        fn progress(&self, _: harnix_pkg_port::Progress) {
            unreachable!()
        }
    }

    fn function(name: &str, session: Option<&str>) -> FunctionCall {
        FunctionCall { name: name.into(), input: json!({"n": 1}), session: session.map(str::to_string), writes: true, timeout_ms: Some(900) }
    }

    #[tokio::test]
    async fn a_function_is_called_in_its_own_plugin_and_no_other() {
        let kernel = Arc::new(Rec::default());
        let bridge = Bridge::new("acme.notes", [], BTreeMap::new(), kernel.clone(), Default::default());
        // No agent package: nothing to call.
        let none = VmHost::call_function(&*bridge, "acme.notes", None, function("check", None)).await.unwrap_err();
        assert!(none.contains("no agent package"), "{none}");
        bridge.agent_plugin(Some("acme-notes".into()));
        let serving = bridge.serve("c1", &CallMeta::new("c1"), false);
        let value = VmHost::call_function(&*bridge, "acme.notes", Some(serving.id()), function("check", Some("s1"))).await.unwrap();
        assert_eq!(value, json!({"checked": true}));
        {
            let calls = lock(&kernel.functions);
            let (meta, call) = &calls[0];
            // The plugin's name is the host's to add; the rest is as the package gave it.
            assert_eq!(call.function, "acme-notes.check");
            assert_eq!((call.package.as_str(), call.session.as_deref(), call.writes, call.timeout_ms), ("acme.notes", Some("s1"), true, Some(900)));
            assert_eq!(meta.parent_id(), Some("c1"), "made within the call it serves");
        }
        // A name that is another plugin's, a command line or not a name never leaves the host.
        for name in ["xflow.check", "acme-notes.check", "check --all", "Check", "", "a/b"] {
            let refused = VmHost::call_function(&*bridge, "acme.notes", None, function(name, None)).await.unwrap_err();
            assert!(refused.contains("is not a function name"), "{name}: {refused}");
        }
        assert_eq!(lock(&kernel.functions).len(), 1);
        assert_eq!(bridge.stats.report()["hub_calls"], json!(1));
    }

    fn status(rows: &[(&str, &str)]) -> Value {
        json!({"sessions": rows.iter().map(|(s, t)| json!({"instance": "main", "session_id": s, "turn_id": t})).collect::<Vec<_>>()})
    }

    #[tokio::test]
    async fn turn_events_are_the_asked_for_ones_of_what_the_hub_tells_its_own_space() {
        let kernel = Arc::new(Rec::default());
        let bridge = Bridge::new("acme.notes", [], BTreeMap::new(), kernel.clone(), Default::default());
        let mut events = bridge.subscribe_turns(vec!["turn.settled".into()]).await.unwrap();
        {
            // In its own name and claiming no space: the product holds it to its own.
            let subscribed = lock(&kernel.subscribed);
            assert_eq!((subscribed[0].package.as_str(), subscribed[0].topic.as_str()), ("acme.notes", "harnix.sessions.status"));
            assert_eq!(subscribed[0].params, json!({}));
        }
        // The turn already running when it looked is known; one that starts is not asked for.
        bridge.deliver(STATUS_TOPIC.into(), status(&[("old", "t0"), ("new", "t1")]));
        assert!(events.try_recv().is_err());
        bridge.deliver(STATUS_TOPIC.into(), status(&[("new", "t1")]));
        let settled = events.try_recv().unwrap();
        assert_eq!(settled.event, "turn.settled");
        assert_eq!(settled.payload, json!({"instance": "main", "session_id": "old", "turn_id": "t0", "outcome": null}));
        // The product's record of a turn settles it with its outcome; the status saying so later
        // tells nothing more.
        let outcome = json!({"stop_reason": "end_turn", "usage": {"output_tokens": 2}, "api_calls": 1, "tool_calls": 0});
        bridge.settled(SettledTurn {
            package: "acme.notes".into(),
            instance: "main".into(),
            session_id: "new".into(),
            turn_id: "t1".into(),
            outcome: outcome.clone(),
        });
        let settled = events.try_recv().unwrap();
        assert_eq!(settled.payload, json!({"instance": "main", "session_id": "new", "turn_id": "t1", "outcome": outcome}));
        bridge.deliver(STATUS_TOPIC.into(), status(&[]));
        assert!(events.try_recv().is_err());
        bridge.deliver(STATUS_TOPIC.into(), status(&[("new", "t1")]));
        // Other topics are not turns.
        bridge.deliver("harnix.instances.sessions".into(), status(&[]));
        assert!(events.try_recv().is_err());
        // The status is the backend's only if it subscribed: none of it waits in the backend's
        // queue until it does (a full queue counts what it drops; the one value waiting is the
        // other topic's above).
        for _ in 0..QUEUE + 3 {
            bridge.deliver(STATUS_TOPIC.into(), status(&[("new", "t1")]));
        }
        assert_eq!(bridge.stats.report()["dropped"]["topic_values"], json!(0));
        VmHost::subscribe(&*bridge, "acme.notes", STATUS_TOPIC, &json!({})).await.unwrap();
        for _ in 0..QUEUE + 3 {
            bridge.deliver(STATUS_TOPIC.into(), status(&[("new", "t1")]));
        }
        // Now two are waiting already (that one and the value the subscription answered with).
        assert_eq!(bridge.stats.report()["dropped"]["topic_values"], json!(QUEUE + 3 + 2 - QUEUE));
    }

    #[test]
    fn a_call_made_while_serving_one_is_its_child_and_held_on_it_only_when_it_holds_the_backend() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let _in = runtime.enter();
        let bridge = Bridge::new("acme.notes", [], BTreeMap::new(), Arc::new(Stuck), Default::default());
        let method = CallMeta::new("41").chain([harnix_pkg_port::ChainLink::new("acme.todo", "7")]).deadline_ms(9);
        let held = bridge.serve("41", &method, true);
        let tool = bridge.serve("", &CallMeta::default(), false);
        assert!(bridge.holds_backend("41") && !bridge.holds_backend(tool.id()));
        let made = bridge.made_within(Some("41"));
        assert_eq!((made.parent_id(), made.deadline()), (Some("41"), Some(9)));
        assert!(made.holds("acme.todo", "7") && made.holds("acme.notes", "41"));
        let from_tool = bridge.made_within(Some(tool.id()));
        assert_eq!(from_tool.parent_id(), Some(tool.id()));
        assert!(from_tool.links().is_empty(), "a tool holds no backend");
        assert_eq!(bridge.made_within(None), CallMeta::default(), "what the backend does on its own");
        // Answered, it holds nothing any more.
        drop(held);
        assert!(!bridge.holds_backend("41"));
        assert_eq!(bridge.made_within(Some("41")), CallMeta::default());
        // While it starts, `init` serves the start.
        let start = bridge.serve("s1", &CallMeta::new("s1"), true);
        bridge.booting(Some(start.id()));
        assert!(bridge.made_within(None).holds("acme.notes", "s1"));
        bridge.booting(None);
        drop(start);
        // A timer firing or a topic value: served under the VM's id while it runs, holding the
        // backend, with nothing before it.
        VmHost::delivering(&*bridge, "acme.notes", Some("delivery-1"));
        assert!(bridge.holds_backend("delivery-1"));
        let made = bridge.made_within(Some("delivery-1"));
        assert_eq!(made.parent_id(), Some("delivery-1"));
        assert!(made.holds("acme.notes", "delivery-1") && made.links().len() == 1, "{made:?}");
        VmHost::delivering(&*bridge, "acme.notes", None);
        assert!(!bridge.holds_backend("delivery-1"));
        assert_eq!(bridge.made_within(Some("delivery-1")), CallMeta::default());
    }

    #[tokio::test]
    async fn the_backend_and_the_turn_watch_share_one_status_subscription() {
        let counts = |k: &Rec| (lock(&k.subscribed).len(), lock(&k.unsubscribed).len());
        // The backend first, then the watch: subscribed once, given back once both let go.
        let kernel = Arc::new(Rec::default());
        let bridge = Bridge::new("acme.notes", [], BTreeMap::new(), kernel.clone(), Default::default());
        VmHost::subscribe(&*bridge, "acme.notes", STATUS_TOPIC, &json!({})).await.unwrap();
        let mut events = bridge.subscribe_turns(vec!["turn.settled".into()]).await.unwrap();
        assert_eq!(counts(&kernel), (1, 0));
        // Seeded from the value the backend's subscription brought: its turn settling is told.
        bridge.deliver(STATUS_TOPIC.into(), status(&[]));
        assert_eq!(events.try_recv().unwrap().payload["turn_id"], json!("t0"));
        bridge.unwatch_turns().await;
        assert_eq!(counts(&kernel), (1, 0), "the backend still holds it");
        VmHost::unsubscribe(&*bridge, "acme.notes", STATUS_TOPIC, &json!({})).await;
        assert_eq!(counts(&kernel), (1, 1));

        // The watch first, then the backend, which starts from the last value; stopped as a
        // package stops: the backend lets go, then the watch.
        let kernel = Arc::new(Rec::default());
        let bridge = Bridge::new("acme.notes", [], BTreeMap::new(), kernel.clone(), Default::default());
        let _events = bridge.subscribe_turns(vec!["turn.settled".into()]).await.unwrap();
        VmHost::subscribe(&*bridge, "acme.notes", STATUS_TOPIC, &json!({})).await.unwrap();
        assert_eq!(counts(&kernel), (1, 0));
        VmHost::unsubscribe(&*bridge, "acme.notes", STATUS_TOPIC, &json!({})).await;
        assert_eq!(counts(&kernel), (1, 0), "the watch still holds it");
        bridge.unwatch_turns().await;
        assert_eq!(counts(&kernel), (1, 1));
    }

    #[tokio::test]
    async fn publishes_past_the_queue_are_dropped_counted_and_said() {
        let bridge = Bridge::new("acme.notes", ["notes".to_string()], BTreeMap::new(), Arc::new(Stuck), Default::default());
        let mut refused = Vec::new();
        for n in 0..QUEUE + 10 {
            if let Err(e) = VmHost::publish(&*bridge, "acme.notes", "notes", json!(n)) {
                refused.push(e);
            }
        }
        // The queue, and at most one taken off it and stuck in the kernel.
        assert!((9..=10).contains(&refused.len()), "{}", refused.len());
        assert!(refused[0].starts_with("dropped"), "{}", refused[0]);
        assert_eq!(bridge.stats.report()["dropped"]["publishes"], json!(refused.len()));
        // Topic values for a VM that has not started wait in a queue of the same bound.
        for n in 0..QUEUE + 3 {
            bridge.deliver("harnix.sessions.status".into(), json!(n));
        }
        assert_eq!(bridge.stats.report()["dropped"]["topic_values"], json!(3));
    }

    #[test]
    fn a_secret_is_the_profiles_or_none() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let _in = runtime.enter();
        let secrets = BTreeMap::from([("TOKEN".to_string(), "given".to_string())]);
        let bridge = Bridge::new("acme.notes", [], secrets, Arc::new(Stuck), Default::default());
        std::env::set_var("HARNIX_BRIDGE_TEST_ENV", "the-process-own");
        assert_eq!(VmHost::secret(&*bridge, "acme.notes", "TOKEN").as_deref(), Some("given"));
        assert_eq!(VmHost::secret(&*bridge, "acme.notes", "HARNIX_BRIDGE_TEST_ENV"), None);
    }

    #[test]
    fn the_caller_is_named_for_the_backend() {
        assert_eq!(
            caller_json(&Subject::Device { id: "d1".into() }),
            json!({"kind": "device", "id": "d1", "subject": "device:d1"})
        );
        assert_eq!(caller_json(&Subject::Kernel)["subject"], json!("kernel"));
    }

    #[test]
    fn refusals_and_errors_are_kept_newest_first_and_bounded() {
        let stats = Stats::default();
        for n in 0..(REFUSALS_KEPT + 5) {
            stats.hub(&format!("m{n}"), &Err(RpcError::refused("no")));
        }
        stats.hub("ok", &Ok(json!(1)));
        stats.hub("broken", &Err(RpcError::new(codes::INTERNAL_ERROR, "x")));
        stats.method("notes.add", None);
        stats.method("notes.add", Some(&RpcError::invalid_params("bad")));
        let report = stats.report();
        assert_eq!(report["hub_calls"], json!(REFUSALS_KEPT + 7));
        let refused = report["refused"].as_array().unwrap();
        assert_eq!(refused.len(), REFUSALS_KEPT, "only refusals, and only so many");
        assert_eq!(refused[0]["method"], json!(format!("m{}", REFUSALS_KEPT + 4)));
        assert_eq!((report["calls"].clone(), report["errors"].clone()), (json!(2), json!(1)));
        assert_eq!(report["recent_errors"][0]["code"], json!(codes::INVALID_PARAMS));
    }
}
