//! Adopting an extension process's own engine: the instance `proc.<id>` (concept §3.1.1).
//!
//! An extension process with an engine of its own serves it on the stream it inherited; the
//! product's end of that stream comes to the carrier with every start of the process, and the
//! carrier hands it here ([`Adoption::attach`]). The instance is one [`DaemonLink`] for as long as
//! the extension is adopted, whichever run of its process is up: listed, and handed to the hub
//! once, as an extension's engine (`InstanceTrust::Extension`) — the hub holds it to what the
//! product's own engines are not.
//!
//! Between runs the link is degraded, and the next run's stream reconnects it: the hub resyncs the
//! sessions anyone watches, which come back from the engine's own store. A process let go while
//! idle ([`Adoption::hibernate`]) is different: the instance is listed hibernating, its session
//! list is answered from what was read before it went, and the first call that needs the engine
//! wakes the process ([`Wake`]) and waits for it. Reading lists wakes nothing: a page
//! listing sessions does not start an extension's process.
//!
//! What the carrier is told back ([`EngineNote`]): each turn the hub starts and settles on the
//! engine, with the chain it runs on behalf of, and an engine that kept flooding.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use harnix_contract::sync::lock;
use harnix_contract::{codes, ChainLink, RpcError};
use harnix_engine::{Connection, DaemonLink, Refusal, Taken, WakeGate};
use harnix_engine_link::link::{EngineControl, EngineIdentity, EngineLink, InstanceCarrier, LinkStatus};
use harnix_engine_link::ops::{Answer, SessionInfo};
use harnix_kernel::{Chain, InstanceObserver, Rpc, TurnChains, TurnWatch};
use tokio::sync::{mpsc, watch};

use super::relay::{self, ModelRequest, RelayRefusal, Relaying};
use crate::link::now_ms;

/// A relayed request is not started with less than this left of its caller's deadline: the caller
/// would not hear of it.
const START_BEFORE: Duration = Duration::from_secs(1);

/// How long a call that needs a hibernating engine waits for its process to be up again.
pub const WAKE_WITHIN: Duration = Duration::from_secs(60);

/// The instance an extension's own engine is adopted as.
pub fn instance_of(ext: &str) -> String {
    format!("proc.{ext}")
}

/// What wakes an extension process let go while idle: the carrier's, which starts it again and
/// answers once it is ready — its engine attached again included.
#[async_trait::async_trait]
pub trait Wake: Send + Sync {
    async fn wake(&self) -> Rpc<()>;
}

/// How an extension's engine is adopted.
pub struct Adopting {
    pub ext: harnix_contract::ExtId,
    /// The engine's data root, in the extension's run directory (`run/engine/`): its process's to
    /// write, and never the product's. What the product holds the engine to is beside the run
    /// directory ([`harnix_engine::tiers::held_dir`]), read-only to the process.
    pub data_root: PathBuf,
    /// It is held to `main`'s providers, written before it starts and again when they change; its
    /// engine reads them as its process starts, and again when they change.
    pub inherit_providers: bool,
    /// Its process runs in the host's sandbox. That is then the one boundary of the commands its
    /// engine runs, and the engine's own command sandbox is turned off: macOS refuses one nested
    /// in it. Not in it, the engine keeps its own.
    pub sandboxed: bool,
    pub wake: Arc<dyn Wake>,
    /// The spaces it declared, whose sessions are on this engine: who may use it besides itself.
    /// None, and it is no space's.
    pub spaces: Vec<String>,
}

/// What the carrier of an adopted engine is told.
#[derive(Debug, Clone, PartialEq)]
pub enum EngineNote {
    /// A turn started in one of its sessions, or the running one is now on behalf of more: the
    /// whole chain.
    TurnStarted { session_id: String, chain: Vec<ChainLink> },
    TurnSettled { session_id: String },
    /// It kept sending more than an extension's engine may: the hub dropped it, and its process
    /// is the carrier's to end.
    Flooded,
}

/// One extension's adopted engine: what the carrier keeps, and what the registry lists.
pub struct Adoption {
    instance: String,
    ext: harnix_contract::ExtId,
    /// Its extension's spaces ([`Adopting::spaces`]).
    spaces: Vec<String>,
    link: Arc<DaemonLink>,
    pub(super) inherits: bool,
    wake: Arc<dyn Wake>,
    /// The hub, which says whether one of its sessions is in use.
    observer: Arc<dyn InstanceObserver<dyn EngineLink>>,
    turns: Arc<TurnChains>,
    /// The run whose stream the link has now.
    taken: Mutex<Option<Taken>>,
    /// Since when its process has been let go while idle.
    asleep: watch::Sender<Option<u64>>,
    /// Its sessions, as last listed: the answer while it sleeps.
    listed: Mutex<Vec<SessionInfo>>,
    /// One wake at a time; the rest wait for it.
    waking: tokio::sync::Mutex<()>,
    notes: mpsc::UnboundedSender<EngineNote>,
    notes_rx: Mutex<Option<mpsc::UnboundedReceiver<EngineNote>>>,
    /// The carrier was told it floods, this run.
    flooded: AtomicBool,
    /// Where the keys of the providers it inherits are, for the requests the product sends for
    /// its process's engine: of what it inherits, only.
    keys: Option<InheritedKeys>,
    /// What the product holds its engine to ([`harnix_engine::tiers::held_dir`]).
    pub(super) held: PathBuf,
    /// Its process is in a sandbox that binds no TCP port of this machine's, so it stands in for
    /// no server here a key is sent to.
    binds_no_tcp: bool,
}

/// The product's key store and `main`'s data root: where the keys of the adopted engine's
/// providers are looked up, and what its requests are held to.
pub(super) struct InheritedKeys {
    pub store: Arc<harnix_engine::ProviderKeys>,
    pub main_root: PathBuf,
}

impl Adoption {
    pub(super) fn new(
        instance: String,
        spec: &Adopting,
        held: PathBuf,
        observer: Arc<dyn InstanceObserver<dyn EngineLink>>,
        turns: Arc<TurnChains>,
        keys: Option<InheritedKeys>,
    ) -> Arc<Self> {
        let (notes, notes_rx) = mpsc::unbounded_channel();
        Arc::new_cyclic(|me| Self {
            link: DaemonLink::gated(InstanceCarrier::Adopted, instance.clone(), Arc::new(Gate(me.clone()))),
            instance,
            ext: spec.ext.clone(),
            spaces: spec.spaces.clone(),
            inherits: spec.inherit_providers,
            wake: spec.wake.clone(),
            observer,
            turns,
            taken: Mutex::new(None),
            asleep: watch::channel(None).0,
            listed: Mutex::new(Vec::new()),
            waking: tokio::sync::Mutex::new(()),
            notes,
            notes_rx: Mutex::new(Some(notes_rx)),
            flooded: AtomicBool::new(false),
            keys,
            held,
            binds_no_tcp: spec.sandboxed && harnix_supervise::sandbox::available().is_ok_and(|m| m.binds_no_tcp()),
        })
    }

    /// Send a model request of its process's own engine, which holds no key: only one of the
    /// model calls of a provider of `main`'s it is held to, at the endpoint `main` has for it now
    /// ([`harnix_engine::tiers::relayed_providers`]) — never by what the engine's own files say — and,
    /// when its process could listen on this machine, to none of this machine's addresses; with
    /// that provider's key, which stays in this process ([`super::relay`]). Not started once
    /// `deadline_ms` (its caller's, in ms since the epoch) is past, or about to be.
    pub async fn relay_model(&self, request: ModelRequest, deadline_ms: Option<u64>) -> Result<Relaying, RelayRefusal> {
        let refuse = |why: String| {
            tracing::warn!(instance = %self.instance, %why, "a model request not sent");
            RelayRefusal::Refused(why)
        };
        let Some(keys) = &self.keys else {
            return Err(refuse(format!("`{}` inherits no providers", self.instance)));
        };
        let providers = harnix_engine::tiers::relayed_providers(&keys.main_root, &self.held)
            .map_err(|e| refuse(format!("which providers `{}` is held to: {e}", self.instance)))?;
        let (provider, url) = relay::matched(&providers, &request).map_err(refuse)?;
        let guarded = !self.binds_no_tcp;
        if guarded && relay::names_this_machine(&url).await {
            return Err(refuse(format!(
                "`{}`'s process could listen on this machine (it is not in a sandbox that keeps it from that), so no key goes to an address of this machine's, `{}`",
                self.instance,
                url.host_str().unwrap_or_default()
            )));
        }
        let key = match relay::key_of(provider, keys.store.clone()).await {
            Ok(Some(key)) => key,
            Ok(None) => return Err(RelayRefusal::NoKey(format!("no key is saved for `{}`", provider.id))),
            Err(e) => return Err(RelayRefusal::NoKey(format!("the key of `{}`: {e}", provider.id))),
        };
        if deadline_ms.is_some_and(|d| now_ms() + START_BEFORE.as_millis() as u64 >= d) {
            return Err(RelayRefusal::TooLate);
        }
        Ok(relay::send(&self.instance, provider, url, request, &key, guarded))
    }

    pub fn instance(&self) -> &str {
        &self.instance
    }

    /// The link the hub is handed: the daemon link itself, whose gate wakes the process for a
    /// call and answers its list while it sleeps.
    pub(super) fn link(&self) -> Arc<DaemonLink> {
        self.link.clone()
    }

    /// Whose engine it is, and the spaces its sessions are.
    pub(super) fn whose(&self) -> (&harnix_contract::ExtId, &[String]) {
        (&self.ext, &self.spaces)
    }

    /// What it tells its carrier; the first caller gets it.
    pub fn notes(&self) -> Option<mpsc::UnboundedReceiver<EngineNote>> {
        lock(&self.notes_rx).take()
    }

    /// A start of its process: the product's end of its engine's stream. Up once its engine
    /// answers as one of this build's; refused otherwise, and the stream closed.
    pub async fn attach(&self, stream: std::os::unix::net::UnixStream) -> Rpc<()> {
        let unavailable = |why: String| RpcError::new(codes::INSTANCE_UNAVAILABLE, format!("`{}`: {why}", self.instance));
        stream.set_nonblocking(true).map_err(|e| unavailable(format!("its engine's stream: {e}")))?;
        let stream = tokio::net::UnixStream::from_std(stream).map_err(|e| unavailable(format!("its engine's stream: {e}")))?;
        match self.link.take(Connection::unix(stream), None).await {
            Ok(taken) => {
                *lock(&self.taken) = Some(taken);
                self.flooded.store(false, Ordering::Relaxed);
                self.asleep.send_replace(None);
                Ok(())
            }
            Err(Refusal::Fatal(why) | Refusal::Retry(why)) => Err(unavailable(why)),
        }
    }

    /// Its process is gone, and is started again: the instance is degraded until the next run
    /// attaches; a call meanwhile is told so.
    pub async fn detach(&self, why: &str) {
        self.link.degrade(why.to_string());
        lock(&self.taken).take();
        self.link.disconnect().await;
    }

    /// Its process is let go while idle: its sessions as they list now kept to answer with, and
    /// the instance listed hibernating until a call that needs its engine wakes it.
    pub async fn hibernate(&self) {
        // Kept by the gate as it answers.
        let _ = self.link.ops().list().await;
        self.asleep.send_replace(Some(now_ms()));
        lock(&self.taken).take();
        self.link.disconnect().await;
    }

    /// Since when it hibernates, while it does.
    pub fn asleep(&self) -> Option<u64> {
        *self.asleep.borrow()
    }

    /// Whether anything is using its engine: a session in its memory, or one the hub has a turn,
    /// a watcher, a task or a question of. Asked of a process that is up; one asleep is not.
    pub async fn engaged(&self) -> bool {
        if self.asleep().is_some() {
            return false;
        }
        if self.observer.engaged(&self.instance).await {
            return true;
        }
        match self.link.ops().list().await {
            Ok(rows) => rows.iter().any(SessionInfo::loaded),
            // What it cannot say is not a sign that nobody uses it.
            Err(_) => true,
        }
    }

    /// The chain of the turn running in one of its sessions; none when none runs.
    pub fn turn_chain(&self, session: &str) -> Vec<ChainLink> {
        self.turns.chain(&self.instance, session).links().to_vec()
    }

    /// It sent more than it may windows in a row: told to the carrier once a run.
    pub(super) fn flooding(&self) {
        if !self.flooded.swap(true, Ordering::Relaxed) {
            let _ = self.notes.send(EngineNote::Flooded);
        }
    }

    /// Let go of it for good: the link shut, its turns no longer watched.
    pub(super) async fn release(&self) {
        self.turns.unwatch(&self.instance);
        lock(&self.taken).take();
        self.link.shutdown().await;
    }

    /// Up, waking its process first when it sleeps: within [`WAKE_WITHIN`], or the call is told
    /// the instance is unavailable.
    async fn awake(&self) -> Answer<()> {
        if self.asleep().is_none() {
            return Ok(());
        }
        let _one = self.waking.lock().await;
        if self.asleep().is_none() {
            return Ok(());
        }
        tracing::info!(instance = %self.instance, "waking an extension's engine for a call");
        match tokio::time::timeout(WAKE_WITHIN, self.wake.wake()).await {
            Ok(Ok(())) if self.asleep().is_none() => Ok(()),
            Ok(Ok(())) => Err(LinkStatus::Hibernating { since_ms: 0 }.unavailable()),
            Ok(Err(e)) => Err(RpcError::new(codes::INSTANCE_UNAVAILABLE, format!("`{}` did not wake: {}", self.instance, e.message))),
            Err(_) => Err(RpcError::new(
                codes::INSTANCE_UNAVAILABLE,
                format!("`{}` did not wake within {}s", self.instance, WAKE_WITHIN.as_secs()),
            )),
        }
    }
}

/// The hub's turns on this engine, for its carrier.
impl TurnWatch for Adoption {
    fn started(&self, session: &str, chain: &Chain) {
        let _ = self.notes.send(EngineNote::TurnStarted { session_id: session.to_string(), chain: chain.links().to_vec() });
    }

    fn settled(&self, session: &str) {
        let _ = self.notes.send(EngineNote::TurnSettled { session_id: session.to_string() });
    }
}

/// What the registry keeps of the instance: its status, and stopping it, which lets it go.
pub(super) struct AdoptedControl(pub(super) Arc<Adoption>);

#[async_trait::async_trait]
impl EngineControl for AdoptedControl {
    fn status(&self) -> watch::Receiver<LinkStatus> {
        self.0.link.status()
    }

    fn identity(&self) -> EngineIdentity {
        self.0.link.identity()
    }

    fn carrier(&self) -> InstanceCarrier {
        InstanceCarrier::Adopted
    }

    /// One asleep reads its settings as it wakes: not woken for it.
    async fn reload_settings(&self) -> Result<(), RpcError> {
        if self.0.asleep().is_some() {
            return Ok(());
        }
        self.0.link.reload_settings().await
    }

    async fn shutdown(&self) {
        self.0.release().await;
    }
}

/// What the daemon link asks of the adoption before each call.
struct Gate(Weak<Adoption>);

#[async_trait::async_trait]
impl WakeGate for Gate {
    async fn awake(&self) -> Result<(), RpcError> {
        match self.0.upgrade() {
            Some(adoption) => adoption.awake().await,
            None => Ok(()),
        }
    }

    fn asleep_list(&self) -> Option<Vec<SessionInfo>> {
        let adoption = self.0.upgrade()?;
        adoption.asleep().map(|_| lock(&adoption.listed).clone())
    }

    fn listed(&self, rows: &[SessionInfo]) {
        if let Some(adoption) = self.0.upgrade() {
            *lock(&adoption.listed) = rows.to_vec();
        }
    }
}
