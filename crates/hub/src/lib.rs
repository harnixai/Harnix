//! The hub: the holder of sessions.
//!
//! One invariant, and everything else follows from it:
//!
//! > **The hub subscribes before any client does.**
//!
//! From that come four things, none of which would justify a layer alone and
//! all of which together do (concept §3.2):
//!
//! 1. **Refreshing loses nothing.** Half a turn is in the buffer, and does
//!    not depend on the engine re-sending it.
//! 2. **A turn does not hang off a connection.** `run_turn` is started here,
//!    so closing a tab, switching device or losing the network does not end
//!    it; the final result is broadcast to every watcher.
//! 3. **Several devices agree.** One session can be watched from several
//!    clients; any of them may answer a permission ask, first answer wins.
//! 4. **Queueing is product behavior, not an error.** The engine allows one
//!    turn per session at a time. That constraint should not reach the user
//!    unchanged, so a send during a turn is queued here and sent when the
//!    turn settles.
//!
//! A session is `(instance, session)`, and the hub reaches each instance
//! through an `EngineLink` without knowing which carrier is behind it
//! (concept §3.1.1), in the engine interface's words: it asks for a session
//! to be created, read, run, and reads the engine's events by what they are,
//! never by what the engine calls them. Its callers are of two kinds with one
//! set of semantics: clients, and the server side — the kernel and modules
//! (concept §3.2).
//!
//! An instance's engine is trusted as far as its instance is: one in an
//! extension's own process is held to bounds the product's own are not
//! (`links.rs`).
//!
//! This layer knows nothing about HTTP, TLS, connections or topology. It
//! speaks to `dyn FrameSink`, which is "a downstream that can take frames",
//! and that is all it ever learns about the other side.

mod clients;
mod effective;
mod engine_rows;
mod lifecycle;
mod links;
mod prompt;
mod record;
mod replay;
mod rewind;
mod rows;
mod scenes;
mod session;
mod skills;
mod spaces;
mod tally;
mod topics;
mod turns;
mod views;

pub use clients::ClientId;
pub use record::outline::{preview, PROMPT_CHARS, REPLY_CHARS};
pub use links::{EXTENSION_BUFFER_FRAMES, FRAMES_BURST, FRAMES_PER_SECOND, FRAME_MAX_BYTES};
pub use rows::{HubCell, HubRow, HUB_TOPICS};
pub use replay::{MAX_BYTES as REPLAY_MAX_BYTES, MAX_FRAMES as REPLAY_MAX_FRAMES};
pub use spaces::{AuditHook, Spaces};
pub use topics::TOPIC_ENDED;
pub use harnix_contract::wire::RECORDS_CAPACITY;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex as StdMutex, RwLock as StdRwLock, Weak};

use harnix_contract::sync::{lock, read, write};
use harnix_contract::{codes, FrameSink, RpcError, Subject};
use harnix_engine_link::ops::Entry;
use harnix_engine_link::{After, PassthroughRow};
use harnix_kernel::instances::{holding, holds, Holding, Side};
use harnix_kernel::{InstanceBook, Listed, TopicSource, TurnChains};
use serde_json::{json, Value};
use tokio::sync::{oneshot, Mutex};

use links::Linked;
use session::SessionState;

/// How many answered permission prompts the hub keeps for `harnix.session.answerer`.
pub(crate) const ANSWERERS_KEPT: usize = 1024;

/// `harnix.spaces`: the same value as `harnix.spaces.list`, pushed when a
/// space is added or removed at runtime. Declared only where something can
/// change the list — with `[ext.packages]` — by [`Hub::declare_spaces_topic`];
/// elsewhere the list is fixed at assembly and there is nothing to watch.
pub const SPACES_TOPIC: &str = "harnix.spaces";

/// The instance every process has: the profile's `[engine]`.
pub use harnix_contract::MAIN_INSTANCE as MAIN;

/// A session's full name. Two instances may each have a session `s1`; they
/// are different sessions.
pub(crate) type SessionKey = (String, String);

#[derive(Default)]
struct Inner {
    topics: topics::Topics,
    /// The MCP servers an engine could not connect, as the host event said it: a client that
    /// connects later is told too, since the failure happened before it came.
    failed_servers: HashMap<(String, String), Value>,
}

/// Sessions are held in this many shards by their key, each under its own lock: a frame of one
/// session waits for the sessions that share its shard and for nothing else.
const SHARDS: usize = 16;

type Shard = HashMap<SessionKey, SessionState>;

/// The hub's locks, marked held while they are, so that a call into the instance registry can
/// assert it is made holding none (`harnix_kernel::instances`).
///
/// Order: `inner` (topics and the rest), then the shards by index. [`InnerLock::lock`] takes all
/// of them, which is what a call that reads or changes several sessions, or a session with the
/// topics, needs; [`InnerLock::lock_session`] takes the one shard, for a frame of a session
/// (`route_event`) and nothing else. Clients and the sending queue have locks of their own, held
/// for an instant, and are never waited on holding another.
pub(crate) struct InnerLock {
    inner: Mutex<Inner>,
    shards: [Mutex<Shard>; SHARDS],
    clients: clients::Clients,
    /// Sends what was decided under a lock after it is released, in the order decided
    /// ([`send_after`]).
    dispatch: clients::Dispatch,
}

impl Default for InnerLock {
    fn default() -> Self {
        Self::with(Inner::default())
    }
}

fn shard_of(key: &SessionKey) -> usize {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut h);
    (h.finish() as usize) % SHARDS
}

/// The sessions of the shards a guard holds, as one map.
pub(crate) struct Sessions<'a> {
    held: [Option<tokio::sync::MutexGuard<'a, Shard>>; SHARDS],
}

impl<'a> Sessions<'a> {
    fn shard(&mut self, key: &SessionKey) -> &mut Shard {
        self.held[shard_of(key)].as_deref_mut().expect("a session's shard is locked with it")
    }

    pub(crate) fn get(&self, key: &SessionKey) -> Option<&SessionState> {
        self.held[shard_of(key)].as_deref().expect("a session's shard is locked with it").get(key)
    }

    pub(crate) fn get_mut(&mut self, key: &SessionKey) -> Option<&mut SessionState> {
        self.shard(key).get_mut(key)
    }

    pub(crate) fn entry(&mut self, key: SessionKey) -> std::collections::hash_map::Entry<'_, SessionKey, SessionState> {
        self.shard(&key).entry(key)
    }

    pub(crate) fn remove(&mut self, key: &SessionKey) -> Option<SessionState> {
        self.shard(key).remove(key)
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&SessionKey, &mut SessionState) -> bool) {
        for shard in self.held.iter_mut().flatten() {
            shard.retain(|k, v| keep(k, v));
        }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&SessionKey, &SessionState)> + '_ {
        self.held.iter().flatten().flat_map(|s| s.iter())
    }

    pub(crate) fn iter_mut<'s>(&'s mut self) -> impl Iterator<Item = (&'s SessionKey, &'s mut SessionState)> + use<'a, 's> {
        self.held.iter_mut().flatten().flat_map(|s| s.iter_mut())
    }

    pub(crate) fn values_mut<'s>(&'s mut self) -> impl Iterator<Item = &'s mut SessionState> + use<'a, 's> {
        self.held.iter_mut().flatten().flat_map(|s| s.values_mut())
    }
}

impl std::ops::Index<&SessionKey> for Sessions<'_> {
    type Output = SessionState;
    fn index(&self, key: &SessionKey) -> &SessionState {
        self.get(key).expect("no such session")
    }
}

/// Every lock of the hub: what most of it does under.
pub(crate) struct Locked<'a> {
    guard: tokio::sync::MutexGuard<'a, Inner>,
    pub(crate) sessions: Sessions<'a>,
    pub(crate) clients: &'a clients::Clients,
    dispatch: &'a clients::Dispatch,
    _held: Holding,
}

/// One session's shard, and nothing else of the hub's state.
pub(crate) struct SessionLocked<'a> {
    pub(crate) sessions: Sessions<'a>,
    pub(crate) clients: &'a clients::Clients,
    dispatch: &'a clients::Dispatch,
    _held: Holding,
}

/// A lock a frame is decided under, to send once it is released ([`send_after`]).
pub(crate) trait Held {
    fn submit(&self, out: Vec<clients::Outgoing>) -> tokio::sync::oneshot::Receiver<()>;
}

impl Held for Locked<'_> {
    fn submit(&self, out: Vec<clients::Outgoing>) -> tokio::sync::oneshot::Receiver<()> {
        self.dispatch.submit(out)
    }
}

impl Held for SessionLocked<'_> {
    fn submit(&self, out: Vec<clients::Outgoing>) -> tokio::sync::oneshot::Receiver<()> {
        self.dispatch.submit(out)
    }
}

impl InnerLock {
    fn with(inner: Inner) -> Self {
        Self {
            inner: Mutex::new(inner),
            shards: std::array::from_fn(|_| Mutex::new(Shard::new())),
            clients: clients::Clients::default(),
            dispatch: clients::Dispatch::default(),
        }
    }

    pub(crate) async fn lock(&self) -> Locked<'_> {
        let guard = self.inner.lock().await;
        let mut held: [Option<tokio::sync::MutexGuard<'_, Shard>>; SHARDS] = std::array::from_fn(|_| None);
        for (slot, shard) in held.iter_mut().zip(&self.shards) {
            *slot = Some(shard.lock().await);
        }
        Locked {
            guard,
            sessions: Sessions { held },
            clients: &self.clients,
            dispatch: &self.dispatch,
            _held: holding(Side::Hub),
        }
    }

    /// The shard `key` is in, alone.
    pub(crate) async fn lock_session(&self, key: &SessionKey) -> SessionLocked<'_> {
        let i = shard_of(key);
        let shard = self.shards[i].lock().await;
        let mut held: [Option<tokio::sync::MutexGuard<'_, Shard>>; SHARDS] = std::array::from_fn(|_| None);
        held[i] = Some(shard);
        SessionLocked {
            sessions: Sessions { held },
            clients: &self.clients,
            dispatch: &self.dispatch,
            _held: holding(Side::Hub),
        }
    }
}

impl std::ops::Deref for Locked<'_> {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.guard
    }
}

impl std::ops::DerefMut for Locked<'_> {
    fn deref_mut(&mut self) -> &mut Inner {
        &mut self.guard
    }
}

pub struct Hub {
    /// The hub itself, for what it starts from a callback that is handed only `&self`.
    this: Weak<Hub>,
    /// Where instances are built, listed and stopped; the hub asks it, holding none of its locks,
    /// what an instance is and to build a space's default.
    instances: Arc<dyn InstanceBook>,
    /// The links the registry handed over, by instance: what the hub routes and calls through.
    links: StdRwLock<BTreeMap<String, Arc<Linked>>>,
    /// What computes each computed topic: the hub's own and those other parts of the kernel serve
    /// through it.
    sources: StdRwLock<HashMap<String, Arc<dyn TopicSource>>>,
    /// The topic values recomputed on a clock ([`TopicSource::every`]), once their first
    /// subscriber came.
    ticking: StdMutex<HashSet<views::Marker>>,
    inner: Arc<InnerLock>,
    next_client: AtomicU64,
    barriers: StdMutex<HashMap<u64, oneshot::Sender<()>>>,
    next_barrier: AtomicU64,
    /// Topic values being recomputed, so a burst of changes costs one
    /// computation rather than one each, and an older one never lands last.
    refreshing: StdMutex<views::Refreshes>,
    /// Who answered a permission prompt, by `(session, tool_use_id)`, until a
    /// module reads it (`harnix.session.answerer`) or [`ANSWERERS_KEPT`] newer
    /// answers push it out: what the tool's own audit names as the person who
    /// confirmed.
    answerers: StdMutex<VecDeque<((String, String), String)>>,
    /// The outlines of the sessions most recently asked about, to read each on from
    /// (`record/outline.rs`).
    outlines: StdMutex<VecDeque<(SessionKey, record::outline::Folded)>>,
    /// What each connected client said about itself (device, topology, user agent, since): who
    /// is connected, for the process's own view. A tap or another in-process client has none and
    /// is not listed.
    described: StdMutex<BTreeMap<ClientId, Value>>,
    spaces: StdMutex<Spaces>,
    /// The skills directories the host components published, by component ([`Hub::set_skill_sources`]).
    skills: StdRwLock<BTreeMap<String, Vec<harnix_contract::SkillSource>>>,
    audit: StdRwLock<Option<AuditHook>>,
    /// Which calls each running turn is on behalf of: written as turns start and settle, read by
    /// the tools their sessions call.
    pub(crate) turns: Arc<TurnChains>,
    /// One `harnix.session.setPrompt` at a time (`prompt.rs`).
    prompting: Mutex<()>,
    /// One context request at a time for each session (`engine_rows.rs`): held while one is with
    /// the engine, and dropped from here once nobody holds or waits for it.
    context_requests: StdMutex<HashMap<SessionKey, Arc<Mutex<()>>>>,
    /// The engine's methods that pass through, as the hub was handed them.
    engine_rows: &'static [PassthroughRow],
    /// Each turn's record as it settles and each task's as it finishes, to whoever observes them
    /// ([`Hub::records`]).
    records: tokio::sync::broadcast::Sender<Arc<harnix_contract::wire::SessionRecord>>,
}

pub struct HubConfig {
    /// Where the instances are. The hub is to observe it — every link it builds is handed over —
    /// from before it adds any.
    pub instances: Arc<dyn InstanceBook>,
    pub spaces: Spaces,
    /// Where the hub writes each running turn's chain; the instance layer hands the same one to
    /// every engine it builds in this process.
    pub turns: Arc<TurnChains>,
    /// The engine's methods that pass through the hub, as its crate declares them: the same table
    /// the hub's rows are built from (`Hub::rows`).
    pub engine_rows: &'static [PassthroughRow],
}

impl Hub {
    /// The hub, asking `config.instances` about instances. Whoever made both has the registry
    /// observe the hub before it adds any instance.
    pub fn new(config: HubConfig) -> Arc<Self> {
        let mut spaces = config.spaces;
        spaces.read_engine_rows(config.engine_rows);
        let hub = Arc::new_cyclic(|this: &Weak<Hub>| {
            let mut inner = Inner::default();
            let mut sources: HashMap<String, Arc<dyn TopicSource>> = HashMap::new();
            for (name, params) in HUB_TOPICS {
                inner
                    .topics
                    .declare(name, params.iter().map(|p| p.to_string()).collect());
                sources.insert(name.to_string(), views::own(this, name));
            }
            // Published, not computed: its value is the last piece of feedback given.
            inner.topics.declare(harnix_contract::wire::FEEDBACK_TOPIC, Vec::new());
            Self {
                this: this.clone(),
                instances: config.instances.clone(),
                links: StdRwLock::new(BTreeMap::new()),
                sources: StdRwLock::new(sources),
                ticking: StdMutex::new(HashSet::new()),
                inner: Arc::new(InnerLock::with(inner)),
                next_client: AtomicU64::new(1),
                barriers: StdMutex::new(HashMap::new()),
                next_barrier: AtomicU64::new(1),
                refreshing: StdMutex::new(views::Refreshes::default()),
                answerers: StdMutex::new(VecDeque::new()),
                outlines: StdMutex::new(VecDeque::new()),
                described: StdMutex::new(BTreeMap::new()),
                spaces: StdMutex::new(spaces),
                engine_rows: config.engine_rows,
                skills: StdRwLock::new(BTreeMap::new()),
                audit: StdRwLock::new(None),
                turns: config.turns.clone(),
                prompting: Mutex::new(()),
                context_requests: StdMutex::new(HashMap::new()),
                records: tokio::sync::broadcast::channel(RECORDS_CAPACITY).0,
            }
        });
        hub
    }

    /// Every record from now on: each turn's as it settles (before its `harnix.turn_settled` frame
    /// is sent) and each task's as it finishes. A receiver that falls [`RECORDS_CAPACITY`] behind
    /// loses the oldest, and is told how many.
    pub fn records(&self) -> tokio::sync::broadcast::Receiver<Arc<harnix_contract::wire::SessionRecord>> {
        self.records.subscribe()
    }

    /// A record, to whoever observes them; nobody may.
    pub(crate) fn record(&self, record: harnix_contract::wire::SessionRecord) {
        let _ = self.records.send(Arc::new(record));
    }

    /// The hub, as an `Arc`, from a callback handed `&self`. Always there: whoever calls it
    /// holds one.
    pub(crate) fn arc(&self) -> Arc<Hub> {
        self.this.upgrade().expect("the hub is alive while it is called")
    }

    /// Declare [`SPACES_TOPIC`]. Its value is computed when it is subscribed
    /// to and recomputed when a space is added or removed.
    pub async fn declare_spaces_topic(&self) {
        self.serve_topic(SPACES_TOPIC, Vec::new(), views::own(&self.this, SPACES_TOPIC)).await;
    }

    /// Declare a host topic, at assembly. Subscribing to one that was never
    /// declared is refused.
    pub async fn declare_topic(&self, name: &str, params: Vec<String>) {
        self.inner.lock().await.topics.declare(name, params);
    }

    /// Publish the whole current value of a topic for one parameter set,
    /// and push it to that set's subscribers.
    pub async fn publish(&self, topic: &str, params: Value, value: Value) {
        let guard = self.inner.lock().await;
        self.publish_locked(guard, topic, params, value).await;
    }

    /// [`Hub::publish`], with the hub's lock already taken.
    pub(crate) async fn publish_locked(
        &self,
        mut guard: Locked<'_>,
        topic: &str,
        params: Value,
        value: Value,
    ) {
        let key = match guard.topics.key(topic, &params) {
            Ok(key) => key,
            Err(e) => {
                tracing::warn!(topic, error = %e.message, "not published");
                return;
            }
        };
        let told = guard.topics.publish(key, params, value, &|t, v, s| self.within(t, v, s));
        let out: Vec<_> = told.into_iter().map(|(to, frame)| guard.clients.to_many(&to, frame)).collect();
        send_after(guard, out).await;
    }

    /// What the registry knows of a listed instance: whose it is. Asked holding none of the hub's
    /// locks.
    pub(crate) fn slot(&self, instance: &str) -> Option<Listed> {
        debug_assert!(!holds(Side::Hub), "the hub calls the registry holding its own lock");
        self.instances.listed(instance)
    }

    /// Every listed instance.
    pub(crate) fn slots(&self) -> Vec<Listed> {
        debug_assert!(!holds(Side::Hub), "the hub calls the registry holding its own lock");
        self.instances.all()
    }

    /// Build a space's default instance from its template, for its space.
    pub(crate) async fn build_owned(&self, template: &str, name: &str, space: &str) -> Result<(), RpcError> {
        debug_assert!(!holds(Side::Hub), "the hub calls the registry holding its own lock");
        self.instances.ensure_for_space(template, name, space).await
    }

    /// The link an instance was handed over with.
    pub(crate) fn linked(&self, instance: &str) -> Option<Arc<Linked>> {
        read(&self.links).get(instance).cloned()
    }

    /// Which instance a call means: the one it names, or `main`. One the
    /// hub was not handed is refused by name.
    pub(crate) fn instance_of(&self, params: &Value) -> Result<String, RpcError> {
        let name = match params.get("instance") {
            None | Some(Value::Null) => MAIN,
            Some(Value::String(name)) => name.as_str(),
            Some(other) => {
                return Err(RpcError::invalid_params(format!(
                    "`instance` is a name, not {other}"
                )))
            }
        };
        if self.linked(name).is_none() {
            return Err(RpcError::new(
                codes::INSTANCE_NOT_FOUND,
                format!("there is no instance `{name}`"),
            ));
        }
        Ok(name.to_string())
    }

    /// The link to an instance, to ask its engine something; refused by name for one the hub was
    /// not handed.
    pub(crate) fn engine(&self, instance: &str) -> Result<Arc<Linked>, RpcError> {
        self.linked(instance).ok_or_else(|| {
            RpcError::new(codes::INSTANCE_NOT_FOUND, format!("there is no instance `{instance}`"))
        })
    }

    /// One engine method of an instance, its answer as the engine gives it: for the assembly's
    /// own reads of the engine (`hello`), which name a row of the hub's. The scene list has the
    /// instance's scene layers in it, as the row's does.
    pub async fn passthrough(&self, instance: &str, method: &str, params: Value) -> Result<Value, RpcError> {
        let linked = self.engine(instance)?;
        let answer = linked.ops().passthrough(method, params).await?;
        Ok(match harnix_engine_link::find(self.engine_rows, method).map(|row| row.after) {
            Some(After::SceneList) => scenes::listed(&linked.link.scene_layers(), answer),
            _ => answer,
        })
    }

    /// The models a session on `instance` can be switched to, as its engine says them.
    pub async fn models(&self, instance: &str) -> Result<harnix_contract::wire::EngineProviders, RpcError> {
        self.engine(instance)?.ops().models().await
    }

    /// File an entry under `ns` and `event` in the log of `session` on `instance`, through its
    /// engine's link: for the assembly's own entries (the audit), which belong to no extension.
    pub async fn append_entry_to(
        &self,
        instance: &str,
        session: &str,
        ns: &str,
        event: &str,
        payload: Value,
    ) -> Result<Value, RpcError> {
        self.engine(instance)?.ops().append_entry(session, Entry::new(ns, event, payload)).await
    }

    /// Return once every frame the instance sent before this call has been
    /// routed — not merely received.
    ///
    /// `run_turn`'s reply can overtake the turn's last events, so without
    /// this a turn could be settled while `turn_complete` was still on its
    /// way, and watchers would see the settlement first.
    pub(crate) async fn barrier(&self, instance: &str) {
        let Some(linked) = self.linked(instance) else {
            return;
        };
        let id = self
            .next_barrier
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        lock(&self.barriers).insert(id, tx);
        linked.link.mark(id).await;
        // Bounded, because a link that went down between the reply and the
        // mark will never route it; settling late beats never settling.
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), rx).await;
        lock(&self.barriers).remove(&id);
    }

    pub(crate) fn barrier_reached(&self, id: u64) {
        if let Some(tx) = lock(&self.barriers).remove(&id) {
            let _ = tx.send(());
        }
    }

    /// Register a client and get the id its frames are addressed by.
    pub async fn add_client(&self, sink: Arc<dyn FrameSink>) -> ClientId {
        let id = ClientId(
            self.next_client
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        );
        self.inner.clients.insert(id, sink);
        self.tell_held_failures(id).await;
        id
    }

    /// The MCP servers that failed before this client could hear of it, told to it now.
    async fn tell_held_failures(&self, id: ClientId) {
        let guard = self.inner.lock().await;
        let told: Vec<_> = guard
            .failed_servers
            .values()
            .map(|event| guard.clients.to_many(&[id], harnix_contract::Frame::host(notification("harnix.host_event", event.clone()))))
            .collect();
        send_after(guard, told).await;
    }

    /// What a client is, as the transport saw it at handshake: shown among who is connected.
    pub fn describe_client(&self, id: ClientId, description: Value) {
        lock(&self.described).insert(id, description);
    }

    /// Who is connected, each as the transport described it, with its client id.
    pub fn connections(&self) -> Vec<Value> {
        lock(&self.described)
            .iter()
            .map(|(id, d)| {
                let mut d = d.clone();
                d["client"] = json!(id.0);
                d
            })
            .collect()
    }

    pub async fn remove_client(&self, id: ClientId) {
        lock(&self.described).remove(&id);
        let mut guard = self.inner.lock().await;
        guard.dispatch.remove(id);
        guard.clients.remove(id);
        guard.topics.forget(id);
        for state in guard.sessions.values_mut() {
            state.watchers.remove(&id);
        }
    }

    /// Stop routing every instance. The registry stops the instances themselves.
    pub async fn shutdown(&self) {
        let linked: Vec<Arc<Linked>> = write(&self.links).values().cloned().collect();
        for linked in linked {
            linked.stop();
        }
    }

    /// `harnix.session.answerer {session_id, tool_use_id}`: the device that answered that tool's
    /// permission prompt, once (it is forgotten on reading); `null` when no device answered it
    /// (the session's permission mode let it run) or the answer was pushed out. For the
    /// application's audit; its row is not a device's to ask.
    pub(crate) fn answerer(&self, params: &Value) -> Result<Value, RpcError> {
        let field = |k: &str| {
            params
                .get(k)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| RpcError::invalid_params(format!("missing {k}")))
        };
        let key = (field("session_id")?, field("tool_use_id")?);
        let mut kept = lock(&self.answerers);
        let who = kept
            .iter()
            .position(|(k, _)| *k == key)
            .and_then(|i| kept.remove(i))
            .map(|(_, who)| who);
        Ok(json!({ "answerer": who }))
    }

    /// `harnix.session.entries.append {instance, session_id, event, payload}`: an entry in the session's log,
    /// for people and never for the model (concept §3.2.1). An extension writes under its own id
    /// as the namespace, as its methods are named, so none can write another's; the kernel names
    /// one. A person's words are `harnix.session.send`, so a device writes none.
    pub(crate) async fn append_entry(&self, subject: &Subject, params: Value) -> Result<Value, RpcError> {
        let key = self.key_of(&params)?;
        let ns = match subject {
            Subject::Extension { id } => id.as_str().to_string(),
            Subject::Kernel => params
                .get("ns")
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| RpcError::invalid_params("the kernel names an entry's ns"))?,
            // The row is closed to every other subject; a person's words are
            // `harnix.session.send`.
            _ => return Err(RpcError::new(codes::REFUSED, "entries are an extension's")),
        };
        let event = params
            .get("event")
            .and_then(Value::as_str)
            .filter(|e| !e.is_empty())
            .ok_or_else(|| RpcError::invalid_params("missing event"))?;
        let payload = params.get("payload").cloned().unwrap_or(Value::Null);
        self.engine(&key.0)?.ops().append_entry(&key.1, Entry::new(ns, event, payload)).await
    }

    /// `(instance, session_id)` from a call's params.
    pub(crate) fn key_of(&self, params: &Value) -> Result<SessionKey, RpcError> {
        Ok((self.instance_of(params)?, require_session_id(params)?))
    }
}

/// The transport registers its clients here.
#[async_trait::async_trait]
impl harnix_kernel::ClientRegistry for Hub {
    async fn add_client(&self, sink: Arc<dyn FrameSink>) -> ClientId {
        Hub::add_client(self, sink).await
    }

    fn describe_client(&self, id: ClientId, description: Value) {
        Hub::describe_client(self, id, description)
    }

    async fn remove_client(&self, id: ClientId) {
        Hub::remove_client(self, id).await
    }

    async fn host_face_opened(&self, id: ClientId) {
        self.tell_held_failures(id).await
    }
}

/// What an extension observing sessions is fed: whether it may is its context's to check.
impl harnix_kernel::seat::SessionRecords for Hub {
    fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Arc<harnix_contract::wire::SessionRecord>> {
        self.records()
    }
}

/// The engine has no notion of instances or spaces; the names are Harnix's.
pub(crate) fn without_instance(mut params: Value) -> Value {
    if let Some(obj) = params.as_object_mut() {
        obj.remove("instance");
        obj.remove("space");
    }
    params
}


/// A caller (device, extension, application) giving one of the options only the hub fills is
/// refused, by name.
pub(crate) fn refuse_hub_owned_options(params: &Value) -> Result<(), RpcError> {
    let Some(options) = params.get("options").and_then(Value::as_object) else {
        return Ok(());
    };
    let given = |path: &str| {
        let mut keys = path.split('.');
        let first = keys.next().and_then(|k| options.get(k));
        keys.fold(first, |at, k| at.and_then(|v| v.get(k))).is_some()
    };
    match harnix_engine_link::HUB_OWNED_OPTIONS.iter().find(|path| given(path)) {
        Some(key) => Err(RpcError::refused(format!(
            "session option `{key}` is the hub's to set, from the space and the preset: a caller does not give it"
        ))),
        None => Ok(()),
    }
}

pub(crate) fn notification(method: &str, params: Value) -> String {
    serde_json::to_string(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
        .unwrap_or_else(|_| String::from("{}"))
}

pub(crate) fn require_session_id(params: &Value) -> Result<String, RpcError> {
    params
        .get("session_id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| RpcError::invalid_params("missing session_id"))
}

pub(crate) fn new_id(prefix: &str) -> String {
    format!("{prefix}-{}", uuid::Uuid::new_v4().simple())
}

/// Release the hub's lock, then send what was decided under it; return once it is sent.
///
/// Handed to the dispatcher while the lock is still held, so each client's frames leave in the
/// order their seqs were given, whichever task decided them. The lock is not held while they are
/// sent: a downstream that takes its time holds up its own frames and nothing else of the hub
/// (and `FrameSink::deliver` must return at once in any case).
async fn send_after(
    guard: impl Held,
    out: impl IntoIterator<Item = clients::Outgoing>,
) {
    let sent = guard.submit(out.into_iter().collect());
    drop(guard);
    let _ = sent.await;
}

pub(crate) fn is_code(result: &Result<Value, RpcError>, code: i32) -> bool {
    matches!(result, Err(e) if e.code == code)
}

/// Now, in ms since the epoch.
pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod sending_tests {
    use super::*;
    use harnix_contract::Frame;
    use std::time::Duration;

    /// Takes every frame, in order; holds the first up until `release` is notified.
    struct Slow {
        seen: StdMutex<Vec<String>>,
        release: tokio::sync::Notify,
    }

    #[async_trait::async_trait]
    impl FrameSink for Slow {
        async fn deliver(&self, frame: Frame) -> bool {
            if lock(&self.seen).is_empty() {
                self.release.notified().await;
            }
            lock(&self.seen).push(frame.payload.to_string());
            true
        }
    }

    /// A downstream that takes its time holds up the frames behind it, not the hub's state: the
    /// lock is free while it waits, and what it is sent arrives in the order it was decided.
    #[tokio::test]
    async fn a_slow_downstream_does_not_hold_the_hub() {
        let inner = Arc::new(InnerLock::default());
        let slow = Arc::new(Slow { seen: StdMutex::new(Vec::new()), release: tokio::sync::Notify::new() });
        inner.clients.insert(ClientId(1), slow.clone());

        let mut sending = Vec::new();
        for n in 0..3 {
            let inner = inner.clone();
            sending.push(tokio::spawn(async move {
                let guard = inner.lock().await;
                let out = guard.clients.to_many(&[ClientId(1)], Frame::host(format!("f{n}")));
                send_after(guard, [out]).await;
            }));
            // Each decided before the next: the order the frames must arrive in.
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let free = tokio::time::timeout(Duration::from_secs(1), inner.lock()).await;
        assert!(free.is_ok(), "the hub's lock was held while a downstream waited");
        drop(free);
        assert!(lock(&slow.seen).is_empty());
        slow.release.notify_one();
        for s in sending {
            s.await.unwrap();
        }
        assert_eq!(*lock(&slow.seen), ["f0", "f1", "f2"]);
    }
}

#[cfg(test)]
mod options_tests {
    use super::*;

    #[test]
    fn options_the_hub_owns_are_refused_by_name_and_the_rest_pass() {
        for key in harnix_engine_link::HUB_OWNED_OPTIONS {
            let mut options = json!({"model": "m"});
            let mut at = &mut options;
            let keys: Vec<&str> = key.split('.').collect();
            for (i, k) in keys.iter().enumerate() {
                at[*k] = if i + 1 == keys.len() { json!(true) } else { json!({}) };
                at = &mut at[*k];
            }
            let refused = refuse_hub_owned_options(&json!({"options": options})).unwrap_err();
            assert_eq!(refused.code, codes::REFUSED);
            assert!(refused.message.contains(key), "{}", refused.message);
        }
        let allowed = json!({"options": {"model": "m", "settings": {"permissions": {"mode": "default"}}, "recorder": {"name": "r"}}});
        assert!(refuse_hub_owned_options(&allowed).is_ok());
        assert!(refuse_hub_owned_options(&json!({})).is_ok());
    }
}
