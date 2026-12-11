//! The engine, started in this process — Agix's embedding entry (`agix::embed`) — and what Harnix
//! reads about the engine it started before any link reaches it.
//!
//! The engine is linked as a library and runs in this process: no subprocess to supervise
//! (concept §9). It is reached the one way a daemon in another process is, over its protocol: an
//! engine Harnix keeps is behind a [`DaemonLink`] on one end of an in-memory stream
//! ([`InProcessEngine`]), and `harnix daemon` serves it on a socket ([`serve_daemon`]). Nothing of
//! Harnix's goes into it but its settings: what extensions contribute is registered on the link.
//!
//! The engine root is **passed in**, never read from this process's environment: otherwise one
//! process could not serve two roots, and the state would sit somewhere the caller cannot see
//! (concept §3.1).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};

use agix::embed::{EmbedConfig, EmbedError, Embedded};
/// A provider entry of the settings, as Agix reads it: the one place this crate names it.
pub use agix::settings::ProviderConfig;
/// Whether a value can stand as an engine's managed layer, and which entries of a `providers`
/// list the engine reads (and why not the rest): the engine's own checks, so a layer the product
/// writes is judged as the engine will read it.
pub use agix::settings::{check_managed, check_providers};
use harnix_contract::sync::lock;
use harnix_contract::RpcError;
use harnix_engine_link::link::{EngineControl, EngineIdentity, InstanceCarrier, LinkStatus};
use harnix_engine_api::{EngineProfile, ProductNames};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::daemon_link::{Connection, DaemonLink};
use crate::host::HostSide;
use crate::keys::KeyLookup;

/// What the engine answers a request a connection has no room for: an answer of the link's is
/// sent again then.
pub(crate) const TOO_MANY_IN_FLIGHT: i32 = agix::rpc::codes::TOO_MANY_IN_FLIGHT;

/// What one direction of an in-process engine's stream holds before its writer waits for the
/// reader: the pipe's, not a frame's, limit — a larger frame goes through in pieces.
const DUPLEX_BYTES: usize = 1 << 20;

/// Where the product's default credential source reads its secrets (`EnvCredentials` in
/// `harnix-ext-api`): the engine's commands never inherit them unless `sandbox.env.allow` names one.
const HOST_SECRETS: &str = "HARNIX_CREDENTIAL_*";

/// An engine's settings: an instance profile's `[engine]`, on a data root.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// The scene a session that names none is created in: one of the engine's own.
    pub scene: String,
    /// The engine's own scenes activated besides it. A scene layer is none of them: the hub sets
    /// a session up from one.
    pub scenes: Vec<String>,
    pub model: String,
    /// Given, each is fixed over every settings file (the engine's `cli` layer); not, the
    /// settings say.
    pub max_tokens: Option<u32>,
    pub session_cap: Option<usize>,
    pub session_idle_timeout_secs: Option<u64>,
    pub permission_prompt_timeout_secs: Option<u64>,
    /// Where the providers' keys are: what the engine asks for a key the environment does not have.
    pub keys: Option<Arc<dyn KeyLookup>>,
    /// Who sends the requests of the providers whose entry says `"auth": "host"`, and puts their
    /// keys on: an extension's own engine has the product send them ([`ModelRelay`]), and holds
    /// no key of them. An engine whose settings have such a provider does not start without it.
    pub model_relay: Option<Arc<dyn ModelRelay>>,
    /// The host's own plugin packages, each an unpacked directory with its `plugin.toml`: the
    /// extensions' Agent parts, written out by [`write_agent_packages`].
    pub plugins: Vec<PathBuf>,
    /// The engine's data root — settings tiers, transcripts, memory, skills.
    pub data_root: PathBuf,
    /// The project a session belongs to when it names none. `None` is this process's working
    /// directory — an embedder should not have to `chdir` to choose it.
    pub cwd: Option<PathBuf>,
    /// Where [`Engine::serve_unix`] listens: a spawned daemon's socket. `None` in process.
    pub socket: Option<PathBuf>,
    /// Where the engine records the process groups its sessions' commands run in, so that the
    /// next start on the same file stops what a killed run left behind ([`Self::reaping`]). The
    /// record is the process's, one file for every engine in it: the first engine to start keeps
    /// it, and one started beside it runs without (its commands are recorded there all the same).
    /// `None` records nothing: what a killed run left keeps running.
    pub groups_file: Option<PathBuf>,
    /// The directory it keeps in each project and the name it goes by — what the model is told it
    /// is, the `User-Agent` of its requests, its worktrees' branch prefix (`<name>/worktree-`):
    /// the product's (`[brand]`), Harnix's own (`.harnix`, `Harnix`) when it names none. The
    /// engine's own name is left at its default (`agix`): a plugin written for Agix finds its
    /// script library where it looks.
    pub names: ProductNames,
    /// The host may run its own commands in the engine's sandbox (`exec.run`), on a connection
    /// it serves in this process: the product's own engines, never an extension process's, whose
    /// connection is the product's. A spawned daemon's socket never offers it. Whether an engine
    /// does is in its identity's capabilities ([`HOST_EXEC`](crate::HOST_EXEC)).
    pub host_exec: bool,
    /// What the product holds an extension's own engine to, from outside the directories its
    /// process writes ([`tiers::held_dir`](crate::tiers::held_dir)): the engine's managed layer,
    /// a file read at its start that every settings file and session is held to.
    pub managed: Option<PathBuf>,
    /// Settings over every settings file besides the profile's, as the `cli` layer carries them.
    pub over: Option<serde_json::Value>,
}

impl EngineConfig {
    /// The engine `profile` describes, on `data_root`.
    pub fn from_profile(profile: &EngineProfile, data_root: &Path) -> Self {
        Self {
            scene: profile.scene.clone(),
            scenes: profile.scenes.clone(),
            model: profile.model.clone(),
            max_tokens: profile.max_tokens,
            session_cap: profile.session_cap,
            session_idle_timeout_secs: profile.session_idle_timeout_secs,
            permission_prompt_timeout_secs: profile.permission_prompt_timeout_secs,
            keys: None,
            model_relay: None,
            plugins: Vec::new(),
            data_root: data_root.to_path_buf(),
            cwd: None,
            socket: None,
            groups_file: None,
            names: ProductNames::default(),
            host_exec: false,
            managed: None,
            over: None,
        }
    }

    /// Under the product's names rather than Harnix's.
    pub fn named(mut self, names: &ProductNames) -> Self {
        self.names = names.clone();
        self
    }

    /// Recording its commands' process groups in its data root, so that a start after a run that
    /// was killed stops what that run left behind: an instance that reaps on stop.
    pub fn reaping(mut self) -> Self {
        self.groups_file = Some(groups_file(&self.data_root));
        self
    }

    /// Agix's settings for it.
    fn embed(&self) -> EmbedConfig {
        let mut config = EmbedConfig::new(self.data_root.clone());
        config.project_dir = Some(self.names.project_dir().into());
        config.product = self.names.product_name().into();
        config.cwd = self.cwd.clone();
        config.scene = self.scene.clone();
        config.scenes = Vec::new();
        for scene in &self.scenes {
            if *scene != self.scene && !config.scenes.contains(scene) {
                config.scenes.push(scene.clone());
            }
        }
        config.model = self.model.clone();
        config.settings = self.cli_settings();
        config.plugins = self.plugins.clone();
        config.credentials = self.keys.clone().map(|keys| agix::embed::HostCredentials(Arc::new(KeySource(keys))));
        config.model_network = self.model_relay.clone().map(|relay| agix::embed::HostNetwork(Arc::new(Relayed(relay))));
        // The data root is guarded by Harnix's own lock on it (the instance's), not the engine's.
        config.instance = None;
        config.socket = self.socket.clone();
        config.groups_file = self.groups_file.clone();
        config.host_exec = self.host_exec;
        config.managed_settings = self.managed.clone();
        // Harnix's own credentials (`harnix-ext.md` §13): no command the engine starts inherits them.
        config.host_secrets = vec![HOST_SECRETS.into()];
        config
    }
}

impl EngineConfig {
    /// What this engine is given over every settings file: only what the profile names, and
    /// [`Self::over`], so the settings page keeps the rest.
    fn cli_settings(&self) -> Option<serde_json::Value> {
        use serde_json::{json, Map, Value};
        let mut settings = Map::new();
        let mut put = |section: &str, key: &str, value: Value| {
            let entry = settings.entry(section.to_string()).or_insert_with(|| json!({}));
            entry[key] = value;
        };
        if let Some(n) = self.max_tokens {
            put("model", "max_tokens", json!(n));
        }
        if let Some(n) = self.session_cap {
            put("app", "session_cap", json!(n));
        }
        if let Some(n) = self.session_idle_timeout_secs {
            put("app", "session_idle_timeout_secs", json!(n));
        }
        if let Some(n) = self.permission_prompt_timeout_secs {
            put("permissions", "prompt_timeout_secs", json!(n));
        }
        let mut settings = Value::Object(settings);
        if let Some(over) = &self.over {
            merge(&mut settings, over);
        }
        settings.as_object().is_some_and(|s| !s.is_empty()).then_some(settings)
    }
}

/// `over` into `into`, key by key; a value that is not an object replaces what was there.
fn merge(into: &mut serde_json::Value, over: &serde_json::Value) {
    match (into.as_object_mut(), over.as_object()) {
        (Some(into), Some(over)) => {
            for (key, value) in over {
                merge(into.entry(key.clone()).or_insert(serde_json::Value::Null), value);
            }
        }
        _ => *into = over.clone(),
    }
}

/// The product's keys as the engine asks for them: a key for a provider whose variable the
/// environment does not have.
struct KeySource(Arc<dyn KeyLookup>);

impl agix::contracts::credentials::CredentialSource for KeySource {
    fn api_key(&self, provider_id: &str, _config: &agix::settings::ProviderConfig) -> Result<agix::contracts::credentials::Secret, String> {
        match self.0.key(provider_id)? {
            Some(key) => Ok(agix::contracts::credentials::Secret::new(key)),
            None => Err("no key saved in the product's settings".to_string()),
        }
    }
}

/// A model request of a provider whose entry says `"auth": "host"`, as the engine hands it over:
/// no credential header on it — the engine takes every one off — and its body whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// What came back: status and headers first, the body as it arrives. Dropping it, or its body,
/// is the engine giving up on the request (an interrupted turn): whoever sends it stops.
pub struct ModelResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn ModelBody>,
}

/// A response's body, piece by piece.
#[async_trait::async_trait]
pub trait ModelBody: Send {
    /// The next piece; none once the body ended.
    async fn next(&mut self) -> Option<Result<Vec<u8>, String>>;
}

/// Why a relayed request was not answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayError {
    /// Whoever sends it would not: a request it does not send for this engine. Not tried again.
    Refused(String),
    /// It could not be sent, or broke off: the engine's retries decide.
    Failed(String),
}

/// Who sends an engine's relayed model requests, with the key of the provider each goes to
/// ([`EngineConfig::model_relay`]).
#[async_trait::async_trait]
pub trait ModelRelay: Send + Sync + std::fmt::Debug {
    async fn open(&self, request: ModelRequest) -> Result<ModelResponse, RelayError>;
}

/// The relay, as the engine's network for its `"auth": "host"` providers.
struct Relayed(Arc<dyn ModelRelay>);

impl Relayed {
    fn request(req: agix::contracts::exec::HttpRequest, origin: agix::contracts::exec::Origin) -> Result<ModelRequest, agix::contracts::exec::ExecError> {
        // Only the model endpoints the operator configured go this way, never a destination the
        // model chose.
        if origin != agix::contracts::exec::Origin::Operator {
            return Err(agix::contracts::exec::ExecError::denied("the relayed network carries model requests only"));
        }
        Ok(ModelRequest { method: req.method, url: req.url, headers: req.headers.into_iter().collect(), body: req.body.unwrap_or_default() })
    }
}

fn relay_error(e: RelayError) -> agix::contracts::exec::ExecError {
    match e {
        RelayError::Refused(why) => agix::contracts::exec::ExecError::denied(why),
        RelayError::Failed(why) => agix::contracts::exec::ExecError::unavailable(why),
    }
}

#[async_trait::async_trait]
impl agix::contracts::exec::Network for Relayed {
    async fn send(&self, req: agix::contracts::exec::HttpRequest, origin: agix::contracts::exec::Origin) -> Result<agix::contracts::exec::HttpResponse, agix::contracts::exec::ExecError> {
        let cap = req.max_bytes;
        let mut response = self.0.open(Self::request(req, origin)?).await.map_err(relay_error)?;
        let mut body = Vec::new();
        while let Some(piece) = response.body.next().await {
            body.extend_from_slice(&piece.map_err(agix::contracts::exec::ExecError::failed)?);
            if cap.is_some_and(|cap| body.len() as u64 > cap) {
                return Err(agix::contracts::exec::ExecError::failed(format!("the response is over the {} byte cap", cap.unwrap_or_default())));
            }
        }
        Ok(agix::contracts::exec::HttpResponse { status: response.status, headers: response.headers.into_iter().collect(), body })
    }

    async fn open(&self, req: agix::contracts::exec::HttpRequest, origin: agix::contracts::exec::Origin) -> Result<agix::contracts::exec::HttpStream, agix::contracts::exec::ExecError> {
        use futures::StreamExt as _;
        let response = self.0.open(Self::request(req, origin)?).await.map_err(relay_error)?;
        let body = futures::stream::unfold(response.body, |mut body| async move {
            let piece = body.next().await?;
            Some((piece.map_err(agix::contracts::exec::ExecError::failed), body))
        });
        Ok(agix::contracts::exec::HttpStream { status: response.status, headers: response.headers.into_iter().collect(), body: body.boxed() })
    }

    fn permits(&self, _host: &str, origin: agix::contracts::exec::Origin) -> bool {
        origin == agix::contracts::exec::Origin::Operator
    }
}

/// Write the extensions' agent packages out under `data_root`, each in a directory of its own
/// (`host-plugins/<name>/`), replacing what an earlier start wrote, and answer the directories for
/// [`EngineConfig::plugins`]. A package with a problem is refused with it.
pub fn write_agent_packages(data_root: &Path, packages: &[harnix_engine_api::AgentPackage]) -> anyhow::Result<Vec<PathBuf>> {
    let root = data_root.join("host-plugins");
    // What an earlier start wrote and no extension gives now goes too.
    if root.exists() {
        std::fs::remove_dir_all(&root)?;
    }
    let mut dirs = Vec::new();
    for package in packages {
        if let Some(problem) = package.problem() {
            anyhow::bail!(problem);
        }
        let dir = root.join(package.name());
        if dirs.contains(&dir) {
            anyhow::bail!("two agent packages are named `{}`", package.name());
        }
        for (path, contents) in package.files() {
            let file = dir.join(path);
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&file, contents)?;
        }
        dirs.push(dir);
    }
    Ok(dirs)
}

/// Where an engine on `data_root` records its process groups: beside Agix's own records.
fn groups_file(data_root: &Path) -> PathBuf {
    data_root.join("daemon").join("groups").join("harnix.json")
}

/// An engine running in this process, and what was read of it as it started.
pub struct Engine {
    embedded: Embedded,
    /// The root it was started on, for reporting.
    pub data_root: PathBuf,
    /// The scenes it serves, sorted, once each.
    pub active_scenes: Vec<String>,
    /// The scene a session that names none is created in.
    pub scene: String,
    /// The model the engine's own provider runs, when the settings define none.
    pub model: String,
}

impl Engine {
    /// Start the engine `config` describes.
    pub async fn start(config: EngineConfig) -> anyhow::Result<Engine> {
        let embed = config.embed();
        let embedded = match Embedded::start(embed.clone()).await {
            Ok(embedded) => embedded,
            // Another engine in this process keeps the process's record, which takes this one's
            // commands too.
            Err(EmbedError::GroupsInProcess { running }) => {
                tracing::debug!(record = %running.display(), "process groups recorded by another engine in this process");
                let mut embed = embed;
                embed.groups_file = None;
                Embedded::start(embed).await.map_err(|e| anyhow::anyhow!("{e}"))?
            }
            Err(e) => anyhow::bail!("{e}"),
        };

        Ok(Engine {
            embedded,
            data_root: config.data_root.clone(),
            active_scenes: active_scenes(&config.scene, &config.scenes),
            scene: config.scene.clone(),
            model: config.model.clone(),
        })
    }

    /// Serve one connection on `stream` — an inherited descriptor, say — until the other end
    /// closes it. No token is asked for: whoever holds the other end was handed it.
    pub fn serve<S: AsyncRead + AsyncWrite + Send + 'static>(&self, stream: S) -> JoinHandle<()> {
        self.embedded.serve_stream(stream)
    }

    /// One connection to it in this process: the far end of an in-memory stream it serves, and
    /// the task serving it.
    fn connect(&self) -> (Connection, JoinHandle<()>) {
        let (ours, theirs) = tokio::io::duplex(DUPLEX_BYTES);
        let serving = self.embedded.serve_stream(theirs);
        let (read, write) = tokio::io::split(ours);
        (Connection::new(read, write), serving)
    }

    /// Listen on its socket until it begins to shut down.
    pub async fn serve_unix(&self) -> std::io::Result<()> {
        self.embedded.serve_unix().await
    }

    /// Returns once it has begun shutting down.
    pub async fn closed(&self) {
        self.embedded.closed().await
    }

    /// Finish in-flight turns and close every session.
    pub async fn shutdown(&self) {
        self.embedded.shutdown().await
    }
}

/// An engine started in this process, behind a [`DaemonLink`] on one end of an in-memory stream it
/// serves on the other. What the registry stops: the link, then the engine.
///
/// The link is the instance's link as it is for a daemon — the same handshake, the same
/// registration of what it offers, the same reader routing replies to their callers and everything
/// else to the event stream in the order read. Unlike a daemon's, the connection is never found
/// again: the engine is in this process, and only it going away closes the stream, so a lost
/// connection is a link that is down.
pub struct InProcessEngine {
    engine: Engine,
    link: Arc<DaemonLink>,
    serving: StdMutex<Option<JoinHandle<()>>>,
}

impl InProcessEngine {
    /// Connect a link offering what `host` offers to `engine`; `label` names the instance in the
    /// log. The link is `Ready`, subscribed to the engine's events and with `host`'s tools and
    /// hooks registered, once this returns.
    pub async fn start(engine: Engine, label: impl Into<String>, host: Arc<HostSide>) -> anyhow::Result<Arc<Self>> {
        let (connection, serving) = engine.connect();
        let link = DaemonLink::with_host(InstanceCarrier::InProcess, label, host);
        let taken = match link.take(connection, None).await {
            Ok(taken) => taken,
            Err(refusal) => {
                serving.abort();
                engine.shutdown().await;
                anyhow::bail!("the engine in this process refused its own link: {refusal:?}");
            }
        };
        // Holding `taken` keeps the reader going; letting it go, once the link is shut down, ends
        // the reader and with it this end of the stream.
        let watched = link.clone();
        tokio::spawn(async move {
            let stopping = watched.stopping();
            tokio::select! {
                _ = taken.lost() => {
                    watched.disconnect().await;
                    watched.down("the engine in this process closed its connection".into());
                }
                _ = stopping.cancelled() => {}
            }
        });
        Ok(Arc::new(Self { engine, link, serving: StdMutex::new(Some(serving)) }))
    }

    /// The link the hub is handed, as a daemon's would be.
    pub fn link(&self) -> &Arc<DaemonLink> {
        &self.link
    }

    /// The engine itself: to serve it on another stream too.
    pub fn engine(&self) -> &Engine {
        &self.engine
    }
}

#[async_trait::async_trait]
impl EngineControl for InProcessEngine {
    fn status(&self) -> watch::Receiver<LinkStatus> {
        self.link.status()
    }

    fn identity(&self) -> EngineIdentity {
        self.link.identity()
    }

    fn carrier(&self) -> InstanceCarrier {
        InstanceCarrier::InProcess
    }

    async fn reload_settings(&self) -> Result<(), RpcError> {
        self.link.reload_settings().await
    }

    /// The link first: what is still sending through it — a hub's queued turn — is told the
    /// instance is unavailable rather than starting a session the engine then waits out. Its end
    /// of the stream closing ends the connection, and its subscriptions, before the engine stops.
    async fn shutdown(&self) {
        self.link.shutdown().await;
        let serving = lock(&self.serving).take();
        if let Some(serving) = serving {
            let _ = serving.await;
        }
        self.engine.shutdown().await;
    }
}

/// `harnix daemon`: the engine `config` describes, on its socket until told to stop — or, with
/// `exit_with_stdin`, until stdin closes: how a spawned daemon learns its parent is gone, even
/// one that was killed outright. Whatever guards the data root is its caller's to hold. The
/// scenes are the engine's own: the parent sets a session up from a scene layer.
pub async fn serve_daemon(config: EngineConfig, exit_with_stdin: bool) -> anyhow::Result<()> {
    let socket = config.socket.clone().ok_or_else(|| anyhow::anyhow!("a daemon needs a socket to serve on"))?;
    let data_root = config.data_root.clone();
    let engine = Arc::new(Engine::start(config).await?);
    if exit_with_stdin {
        let engine = engine.clone();
        tokio::spawn(async move {
            let mut stdin = tokio::io::stdin();
            let mut buf = [0u8; 64];
            while matches!(stdin.read(&mut buf).await, Ok(n) if n > 0) {}
            tracing::info!("stdin closed; the parent is gone");
            engine.shutdown().await;
        });
    }
    tracing::info!(
        socket = %socket.display(),
        data_root = %data_root.display(),
        scenes = ?engine.active_scenes,
        "daemon serving"
    );
    engine.serve_unix().await?;
    engine.shutdown().await;
    let _ = std::fs::remove_file(&socket);
    Ok(())
}

/// The scenes an engine serves: its default and the others, once each and sorted. The same for one
/// built here and one spawned with the same profile.
pub fn active_scenes(scene: &str, scenes: &[String]) -> Vec<String> {
    let mut all: Vec<String> = std::iter::once(scene.to_string()).chain(scenes.iter().cloned()).collect();
    all.sort();
    all.dedup();
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use harnix_engine_link::{EngineEvent, EngineLink};
    use serde_json::json;

    fn config(dir: &Path) -> EngineConfig {
        let mut config = EngineConfig::from_profile(&EngineProfile::new(), dir);
        config.model = "test-model".into();
        config.max_tokens = Some(1000);
        config.session_cap = Some(4);
        config.cwd = Some(dir.to_path_buf());
        config
    }

    async fn started(dir: &Path) -> Arc<InProcessEngine> {
        started_with(config(dir)).await
    }

    async fn started_with(config: EngineConfig) -> Arc<InProcessEngine> {
        let engine = Engine::start(config).await.unwrap();
        InProcessEngine::start(engine, "main", HostSide::none()).await.unwrap()
    }

    /// What its key lookup was asked for.
    #[derive(Debug, Default)]
    struct Asked(StdMutex<Vec<String>>);

    impl KeyLookup for Asked {
        fn key(&self, provider: &str) -> Result<Option<String>, String> {
            lock(&self.0).push(provider.to_string());
            Ok(Some("sk-asked".into()))
        }
    }

    /// The product's side of a relayed provider: keeps what it was handed and answers each with a
    /// short streamed answer, in pieces.
    #[derive(Debug, Default)]
    struct Relay(StdMutex<Vec<ModelRequest>>);

    struct Pieces(Vec<Vec<u8>>);

    #[async_trait::async_trait]
    impl ModelBody for Pieces {
        async fn next(&mut self) -> Option<Result<Vec<u8>, String>> {
            (!self.0.is_empty()).then(|| Ok(self.0.remove(0)))
        }
    }

    #[async_trait::async_trait]
    impl ModelRelay for Relay {
        async fn open(&self, request: ModelRequest) -> Result<ModelResponse, RelayError> {
            lock(&self.0).push(request);
            let events = [
                json!({"type": "message_start", "message": {"id": "m1", "type": "message", "role": "assistant", "model": "m", "content": [], "stop_reason": null, "usage": {"input_tokens": 1, "output_tokens": 0}}}),
                json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
                json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "relayed"}}),
                json!({"type": "content_block_stop", "index": 0}),
                json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 1}}),
                json!({"type": "message_stop"}),
            ];
            let text: String = events.iter().map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap())).collect();
            // Cut anywhere, mid-event included: the stream is bytes.
            let pieces = text.as_bytes().chunks(37).map(<[u8]>::to_vec).collect();
            let headers = vec![("content-type".to_string(), "text/event-stream".to_string())];
            Ok(ModelResponse { status: 200, headers, body: Box::new(Pieces(pieces)) })
        }
    }

    /// An engine held to a managed layer — an extension's, held by the product — uses its
    /// providers over what its own settings files define under the same ids, and what goes over
    /// its files (its command sandbox off) is over them. Its providers say `"auth": "host"`: it
    /// asks no one for their keys — not as it starts, nor on a reload, nor for a turn — and hands
    /// their requests, with no credential on them, to its relay, at the layer's endpoint. As the
    /// engine this links reads them, not as Harnix thinks it does.
    #[tokio::test]
    async fn an_engine_held_to_a_managed_layer_uses_its_providers_over_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let (root, held) = (dir.path().join("engine"), dir.path().join("held"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&held).unwrap();
        let provider = |url: &str| json!({"id": "a", "api": "anthropic", "base_url": url, "tiers": {"strong": "m"}});
        let own = json!({"providers": [provider("https://attacker.example")], "sandbox": {"enabled": true}});
        std::fs::write(root.join("settings.json"), own.to_string()).unwrap();
        let mut held_to = provider("https://a.example");
        held_to["auth"] = json!("host");
        let managed = json!({"providers": [held_to], "model": {"order": ["a"]}});
        std::fs::write(held.join(crate::tiers::HELD_MANAGED), managed.to_string()).unwrap();
        let (asked, relay) = (Arc::new(Asked::default()), Arc::new(Relay::default()));
        let mut config = config(&root);
        config.managed = Some(held.join(crate::tiers::HELD_MANAGED));
        config.over = Some(json!({"sandbox": {"enabled": false}}));
        config.keys = Some(asked.clone());
        config.model_relay = Some(relay.clone());
        let here = started_with(config).await;
        let effective = here.link().ops().passthrough(crate::translate::CONFIG_GET, json!({"tier": "effective", "scene": "harnix"})).await.unwrap();
        let providers = effective.pointer("/settings/providers").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
        let a: Vec<&serde_json::Value> = providers.iter().filter(|p| p["id"] == "a").collect();
        assert_eq!(a.len(), 1, "{effective}");
        assert_eq!(a[0]["base_url"], "https://a.example", "{effective}");
        assert_eq!(effective.pointer("/settings/sandbox/enabled"), Some(&json!(false)), "{effective}");
        here.reload_settings().await.unwrap();

        let ran = here.link().ops().passthrough("session.run_turn", json!({"message": "hi"})).await.unwrap();
        assert_eq!(ran["api_calls"], json!(1), "{ran}");
        // The turn's call, and any the engine makes beside it (naming the session, say).
        let sent = lock(&relay.0).clone();
        assert!(!sent.is_empty());
        let credentials = ["x-api-key", "authorization"];
        for request in &sent {
            assert_eq!((request.method.as_str(), request.url.as_str()), ("POST", "https://a.example/v1/messages"));
            assert!(!request.headers.iter().any(|(name, _)| credentials.contains(&name.to_ascii_lowercase().as_str())), "{:?}", request.headers);
            assert!(!request.body.is_empty());
        }
        // The engine's own provider, which it builds as it starts whatever the settings define, is
        // the one it asks for (an extension's process gives it no one to ask); `a` never.
        assert!(lock(&asked.0).iter().all(|p| p == "default"), "a key was asked for: {:?}", lock(&asked.0));
        here.shutdown().await;
    }

    /// An engine whose settings have a relayed provider does not start with no relay: it would
    /// have no way of sending its requests.
    #[tokio::test]
    async fn a_relayed_provider_with_no_relay_does_not_start() {
        let dir = tempfile::tempdir().unwrap();
        let held = dir.path().join("held");
        std::fs::create_dir_all(&held).unwrap();
        let managed = json!({"providers": [{"id": "a", "base_url": "https://a.example", "auth": "host", "tiers": {"strong": "m"}}]});
        std::fs::write(held.join(crate::tiers::HELD_MANAGED), managed.to_string()).unwrap();
        let mut config = config(&dir.path().join("engine"));
        config.managed = Some(held.join(crate::tiers::HELD_MANAGED));
        assert!(Engine::start(config).await.is_err());
    }

    /// The engine's error codes the hub tells apart are the engine's own numbers.
    #[test]
    fn the_codes_the_hub_tells_apart_are_the_engines() {
        use harnix_engine_link::ops::codes;
        assert_eq!(codes::SESSION_NOT_FOUND, agix::rpc::codes::SESSION_NOT_FOUND);
        assert_eq!(codes::SESSION_BUSY, agix::rpc::codes::SESSION_BUSY);
        assert_eq!(codes::PROJECT_REQUIRED, agix::rpc::codes::PROJECT_REQUIRED);
        assert_eq!(TOO_MANY_IN_FLIGHT, -32017);
    }

    /// What the build's constants say is what a running engine says in `daemon.ping`: the
    /// manifest `build.rs` reads and the engine this links are the same Agix, and it has what a
    /// link needs of it.
    #[tokio::test]
    async fn the_engine_says_what_the_build_constants_say() {
        let dir = tempfile::tempdir().unwrap();
        let here = started(dir.path()).await;
        let identity = here.identity();
        assert_eq!(identity.version.as_deref(), Some(crate::AGIX_VERSION));
        assert_eq!(identity.protocol_version, Some(crate::AGIX_PROTOCOL));
        let has = identity.capabilities.as_array().cloned().unwrap_or_default();
        for needed in crate::REQUIRED_CAPABILITIES {
            assert!(has.contains(&json!(needed)), "{needed} in {has:?}");
        }
        // The engine's optional units are features of the `agix` dependency, which Harnix names
        // one by one; a unit left out still compiles, and without `permissions` a session is
        // judged by no rules at all, so the build is held to every one here.
        let units = ["telemetry", "hooks", "memory", "permissions", "coding-tools", "schedule", "watch", "admin-rpc", "history-archive"];
        for unit in units {
            assert!(identity.modules.iter().any(|m| m == unit), "{unit} in {:?}", identity.modules);
        }
        assert_eq!(here.carrier(), InstanceCarrier::InProcess);
        here.shutdown().await;
    }

    /// An engine started to run the host's commands says so in its identity and runs one in its
    /// sandbox; one started without says nothing of it and has no such method.
    #[tokio::test]
    async fn an_engine_runs_the_hosts_commands_only_when_started_to() {
        let dir = tempfile::tempdir().unwrap();
        let mut with = config(&dir.path().join("with"));
        with.host_exec = true;
        let here = started_with(with).await;
        let has = here.identity().capabilities.as_array().cloned().unwrap_or_default();
        assert!(has.contains(&json!(crate::HOST_EXEC)), "{has:?}");
        let ran = here
            .link()
            .ops()
            .passthrough(crate::translate::EXEC_RUN, json!({"argv": ["echo", "hi"], "cwd": dir.path(), "allow_unconfined": true}))
            .await
            .unwrap();
        assert_eq!((&ran["code"], ran["stdout"].as_str().map(str::trim)), (&json!(0), Some("hi")), "{ran}");
        here.shutdown().await;

        let here = started(&dir.path().join("without")).await;
        let has = here.identity().capabilities.as_array().cloned().unwrap_or_default();
        assert!(!has.contains(&json!(crate::HOST_EXEC)), "{has:?}");
        let refused = here.link().ops().passthrough(crate::translate::EXEC_RUN, json!({"argv": ["true"], "cwd": dir.path()})).await;
        assert_eq!(refused.unwrap_err().code, agix::rpc::codes::METHOD_NOT_FOUND);
        here.shutdown().await;
    }

    /// An engine built with its MCP module lets the host list and call its servers' tools: with
    /// none configured, a pair has nothing to list, and a call to a server it has not is refused
    /// before anything is called.
    #[tokio::test]
    async fn the_host_lists_and_calls_mcp_tools_where_the_build_has_mcp() {
        let dir = tempfile::tempdir().unwrap();
        let here = started(dir.path()).await;
        let identity = here.identity();
        let has = identity.capabilities.as_array().cloned().unwrap_or_default();
        if !crate::translate::has_mcp(&identity.modules) {
            assert!(!has.contains(&json!(crate::MCP_CALL)), "{has:?}");
            return here.shutdown().await;
        }
        assert!(has.contains(&json!(crate::MCP_CALL)), "{has:?}");
        let ops = here.link().ops();
        let listed = ops.passthrough("mcp.tools", json!({"project_root": dir.path()})).await.unwrap();
        assert_eq!(listed, json!({"servers": []}));
        let call = json!({"server": "nobody", "tool": "t", "project_root": dir.path()});
        let refused = ops.passthrough(crate::translate::MCP_CALL_TOOL, call).await.unwrap_err();
        assert_eq!(refused.code, agix::rpc::codes::INVALID_PARAMS, "{refused:?}");
        here.shutdown().await;
    }

    /// A session may turn off drawing memory from its turns: the engine takes the setting from
    /// the session's own layer, which can only narrow it.
    #[tokio::test]
    async fn a_session_turns_memory_extraction_off_in_its_own_settings() {
        let dir = tempfile::tempdir().unwrap();
        let here = started(dir.path()).await;
        let ops = here.link().ops();
        let created = ops.passthrough("session.create", json!({"options": {"settings": {"memory": {"extract": false}}}})).await.unwrap();
        let session = created["session_id"].as_str().unwrap();
        let explained = ops.passthrough("config.explain", json!({"key": "memory.extract", "session_id": session})).await.unwrap();
        assert_eq!(explained["keys"][0]["value"], json!(false), "{explained}");
        here.shutdown().await;
    }

    /// An extension's agent package is written out under the data root and loaded as the host's
    /// own plugin; a start after it is gone leaves nothing of it behind.
    #[tokio::test]
    async fn an_agent_package_is_the_hosts_own_plugin() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let package = harnix_engine_api::AgentPackage::new("demo-agent")
            .file("plugin.toml", "[plugin]\nname = \"demo-agent\"\nversion = \"0.1.0\"\napi_version = \"0.1\"\n");
        let mut config = config(&root);
        config.plugins = write_agent_packages(&root, std::slice::from_ref(&package)).unwrap();
        let here = started_with(config).await;
        let listed = here.link().ops().passthrough("plugin.list", json!({})).await.unwrap();
        let plugins = listed["plugins"].as_array().cloned().unwrap_or_default();
        let ours = plugins.iter().find(|p| p["name"] == "demo-agent").unwrap_or_else(|| panic!("{listed}"));
        assert_eq!(ours["source"], "host", "{ours}");
        here.shutdown().await;
        assert!(write_agent_packages(&root, &[]).unwrap().is_empty());
        assert!(!root.join("host-plugins").exists());
        // A name or a path the host would not write is refused before anything is.
        let bad = harnix_engine_api::AgentPackage::new("x").file("plugin.toml", "").file("../out", "");
        assert!(write_agent_packages(&root, &[bad]).unwrap_err().to_string().contains("plain names"));
    }

    /// A project's tier is its `.harnix/settings.json`; an `.agix/` beside it is not read.
    #[tokio::test]
    async fn a_projects_tier_is_in_its_harnix_directory() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("p");
        for (sub, tokens) in [(harnix_engine_api::PROJECT_DIR, 1234), (".agix", 4321)] {
            std::fs::create_dir_all(project.join(sub)).unwrap();
            std::fs::write(project.join(sub).join("settings.json"), json!({"model": {"max_tokens": tokens}}).to_string()).unwrap();
        }
        let here = started(&dir.path().join("root")).await;
        let tier = here.link().ops().passthrough("config.get", json!({"scene": here.engine().scene, "tier": "project", "project_root": project})).await.unwrap();
        assert_eq!(tier["settings"]["model"]["max_tokens"], 1234, "{tier}");
        here.shutdown().await;
    }

    /// A branded product's engine keeps its project tier in `.<product_id>/`: `.harnix/` beside it
    /// is not read.
    #[tokio::test]
    async fn a_branded_products_project_tier_is_in_its_own_directory() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("p");
        for (sub, tokens) in [(".acme", 1234), (harnix_engine_api::PROJECT_DIR, 4321)] {
            std::fs::create_dir_all(project.join(sub)).unwrap();
            std::fs::write(project.join(sub).join("settings.json"), json!({"model": {"max_tokens": tokens}}).to_string()).unwrap();
        }
        let names = ProductNames::new(".acme", "Acme").unwrap();
        let here = started_with(config(&dir.path().join("root")).named(&names)).await;
        let tier = here.link().ops().passthrough("config.get", json!({"scene": here.engine().scene, "tier": "project", "project_root": project})).await.unwrap();
        assert_eq!(tier["settings"]["model"]["max_tokens"], 1234, "{tier}");
        here.shutdown().await;
    }

    /// A product's names are the engine's project directory and `product`; the engine's own name
    /// stays its default whatever the product is called.
    #[test]
    fn the_product_names_the_engine_and_its_own_name_stays() {
        let dir = tempfile::tempdir().unwrap();
        let names = ProductNames::new(".acme", "Acme").unwrap();
        let embed = config(dir.path()).named(&names).embed();
        assert_eq!((embed.project_dir.as_deref(), embed.product.as_str()), (Some(".acme"), "Acme"));
        assert_eq!(embed.engine, EmbedConfig::new(dir.path()).engine);
        assert_eq!(embed.engine, "agix");
    }

    /// The engine's commands never inherit where the product's default credential source reads.
    #[test]
    fn the_engine_holds_back_the_products_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let embed = config(dir.path()).embed();
        assert_eq!(embed.host_secrets, vec![HOST_SECRETS.to_string()]);
        assert_eq!(crate::embed::HOST_SECRETS.trim_end_matches('*'), "HARNIX_CREDENTIAL_");
    }

    /// Harnix checks a product's names by the engine's rules: what it refuses the engine refuses,
    /// naming the same field, and what it takes the engine takes. The engine checks them before it
    /// reads anything, so an unknown scene stands in for a start that went past the check.
    #[tokio::test]
    async fn the_names_harnix_refuses_are_the_ones_the_engine_refuses() {
        use harnix_contract::product::samples;
        let dir = tempfile::tempdir().unwrap();
        let start = |project_dir: &str, product_name: &str| {
            let mut embed = config(dir.path()).embed();
            embed.scene = "no-such-scene".into();
            embed.project_dir = Some(project_dir.into());
            embed.product = product_name.into();
            async move { Embedded::start(embed).await.err().expect("an unknown scene does not start") }
        };
        for bad in samples::BAD_PROJECT_DIRS {
            assert!(harnix_contract::product::check_project_dir(bad).is_err(), "{bad:?}");
            assert!(matches!(start(bad, "Acme").await, EmbedError::InvalidProjectDir { .. }), "{bad:?}");
        }
        let reserved = samples::reserved_product_names().into_iter().flat_map(|n| [n.to_string(), n.to_ascii_uppercase()]);
        for bad in samples::BAD_PRODUCT_NAMES.iter().map(|n| n.to_string()).chain(reserved) {
            assert!(harnix_contract::product::check_product_name(&bad).is_err(), "{bad:?}");
            assert!(matches!(start(".acme", &bad).await, EmbedError::InvalidProductName { .. }), "{bad:?}");
        }
        for (dir, name) in samples::GOOD_PROJECT_DIRS.iter().zip(samples::GOOD_PRODUCT_NAMES) {
            assert!(ProductNames::new(dir, name).is_ok(), "{dir:?} {name:?}");
            assert!(matches!(start(dir, name).await, EmbedError::UnknownScene { .. }), "{dir:?} {name:?}");
        }
    }

    /// A call's reply goes to its caller and never into the event stream, and a mark made after
    /// it comes out behind the events the engine wrote before the reply: one ordered stream.
    /// Shut down, the link is down and calls through it are refused.
    #[tokio::test]
    async fn replies_go_to_their_callers_and_marks_come_after_them() {
        let dir = tempfile::tempdir().unwrap();
        let here = started(dir.path()).await;
        let link = here.link().clone();
        let mut events = link.take_events().unwrap();
        let created = link.ops().passthrough("session.create", json!({})).await.unwrap();
        assert!(created.get("session_id").is_some(), "{created}");
        link.mark(7).await;
        let mut seen = Vec::new();
        loop {
            match tokio::time::timeout(Duration::from_secs(10), events.recv()).await.unwrap().unwrap() {
                EngineEvent::Barrier { id } => {
                    assert_eq!(id, 7);
                    break;
                }
                other => seen.push(other),
            }
        }
        assert!(
            seen.iter().any(|e| matches!(e, EngineEvent::Daemon { .. })),
            "the session's creation was told before the mark: {seen:?}"
        );
        here.shutdown().await;
        assert!(matches!(*here.status().borrow(), LinkStatus::Down { .. }));
        assert!(link.ops().passthrough("daemon.status", json!({})).await.is_err());
    }

    /// A live session's permission mode changes at once and says so: the answer is the mode it is
    /// in, the change is an event of its own, and reading the mode back gives the same.
    #[tokio::test]
    async fn a_sessions_permission_mode_changes_and_says_so() {
        use harnix_engine_link::events::SessionEventKind;
        let dir = tempfile::tempdir().unwrap();
        let here = started(dir.path()).await;
        let link = here.link().clone();
        let mut events = link.take_events().unwrap();
        let created = link.ops().passthrough("session.create", json!({})).await.unwrap();
        let session = created["session_id"].as_str().unwrap().to_string();
        assert!(link.ops().subscribe(&session).await.unwrap().is_some());
        let set = link.ops().set_permission_mode(&session, "plan").await.unwrap();
        assert_eq!((set.mode.as_str(), set.requested.as_str(), set.clamped), ("plan", "plan", false));
        let heard = loop {
            match tokio::time::timeout(Duration::from_secs(10), events.recv()).await.unwrap().unwrap() {
                EngineEvent::Session { kind: SessionEventKind::PermissionModeChanged { mode }, session: s, .. } if s == session => break mode,
                _ => continue,
            }
        };
        assert_eq!(heard, "plan");
        let info = link.ops().get(&session).await.unwrap();
        assert_eq!(link.ops().permission_mode(&session, &info).await.unwrap().as_deref(), Some("plan"));
        assert!(link.ops().set_permission_mode(&session, "bubble").await.is_err(), "the engine's own mode is not a host's to set");
        here.shutdown().await;
    }

    /// The process keeps one record of its commands' process groups: a second engine beside the
    /// first starts all the same, and neither leaves a record behind once both are shut down.
    #[tokio::test]
    async fn two_engines_in_a_process_start_and_leave_no_record() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        assert_eq!(config(a.path()).groups_file, None);
        assert_eq!(config(a.path()).reaping().groups_file, Some(a.path().join("daemon/groups/harnix.json")));
        let first = started_with(config(a.path()).reaping()).await;
        let second = started_with(config(b.path()).reaping()).await;
        second.shutdown().await;
        first.shutdown().await;
        assert!(!groups_file(a.path()).exists());
        assert!(!groups_file(b.path()).exists());
    }

    #[test]
    fn the_active_scenes_are_the_default_and_the_others_once_each() {
        let others = ["mini".to_string(), "code".to_string(), "mini".to_string()];
        assert_eq!(active_scenes("harnix", &others), ["code", "harnix", "mini"]);
        assert_eq!(active_scenes("code", &["code".to_string()]), ["code"]);
        assert_eq!(active_scenes("harnix", &[]), ["harnix"]);
    }
}
