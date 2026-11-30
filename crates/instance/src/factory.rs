//! Turning a carrier description into a running link.
//!
//! The one place that knows how each carrier is stood up: an engine built in
//! this process, `harnix daemon` spawned with its socket in a private
//! directory, or a connection to a daemon somebody else runs.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use harnix_engine::{Chains, Endpoint, Engine, EngineConfig, HostSide, InProcessEngine, Recording, ReplayLink};
use harnix_engine_link::Readers;
use harnix_engine_api::EngineContribution;
use harnix_engine_link::{EngineControl, EngineLink, SceneLayers};

use crate::daemon::{DaemonSpec, SpawnOptions, SpawnSpec, Supervised};
use crate::profile::EngineProfile;
use crate::templates::{InstanceTemplate, TemplateCarrier};

/// What is known about an instance without asking it. Only an in-process
/// engine can answer most of these; a daemon's are its own.
#[derive(Clone, Default)]
pub struct Facts {
    pub data_root: PathBuf,
    pub active_scenes: Vec<String>,
    /// The scene `session.create` uses when it names none.
    pub scene: Option<String>,
    pub model: Option<String>,
}

impl Facts {
    /// Where the instance keeps its data, as the instance list and `hello` show it. What it holds
    /// is this layer's to write: the hub reports the place, and never opens it.
    pub fn root_label(&self) -> String {
        self.data_root.display().to_string()
    }
}

/// What an engine started in this process says about itself.
impl From<&Engine> for Facts {
    fn from(engine: &Engine) -> Self {
        Self {
            data_root: engine.data_root.clone(),
            active_scenes: engine.active_scenes.clone(),
            scene: Some(engine.scene.clone()),
            model: Some(engine.model.clone()),
        }
    }
}

/// What a credential name resolves to.
pub type Resolve = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// An instance as it was stood up: the link the hub is handed, and what the registry keeps to
/// stop it — the same link, or what keeps a daemon running.
pub struct Built {
    pub link: Arc<dyn EngineLink>,
    pub control: Arc<dyn EngineControl>,
    pub facts: Facts,
    /// The readers of what its engine writes down, through its link: its recordings and
    /// transcripts. `None` for an instance that was never built (listed down).
    pub readers: Option<Readers>,
}

impl Built {
    /// A link that is its own control, with nothing to read through.
    pub fn new(link: Arc<dyn EngineLink>, facts: Facts) -> Self {
        let control: Arc<dyn EngineControl> = link.clone();
        Self { link, control, facts, readers: None }
    }

    /// Readers of what the engine writes down, through the link it is reached by.
    pub fn read_through(mut self, readers: Readers) -> Self {
        self.readers = Some(readers);
        self
    }

    fn supervised(daemon: Arc<Supervised>, facts: Facts) -> Self {
        let readers = daemon.readers();
        Self { link: daemon.link(), control: daemon, facts, readers: Some(readers) }
    }
}

pub struct Factory {
    /// The binary `spawn` starts when a template names none: this one.
    pub program: PathBuf,
    /// Where spawned daemons' sockets go. Short, because a unix socket path
    /// has a length limit (104 bytes on macOS) that a data directory nested
    /// in a temporary directory can exceed; private, because anyone who can
    /// open the socket drives the daemon.
    pub socket_dir: PathBuf,
    /// What a credential reference resolves to (an attached daemon's token).
    pub credential: Resolve,
    /// Tool providers every engine this process builds or spawns gets: registered on each one's
    /// link. An attached daemon is somebody else's and gets none.
    pub providers: Vec<Arc<dyn harnix_engine_api::ToolProvider>>,
    /// The data root of the instance a template's `inherit_providers` inherits from: the
    /// main instance's. `None`, nothing is inherited.
    pub providers_from: Option<PathBuf>,
    /// What every link built here records with.
    pub recording: Arc<Recording>,
    /// Which calls each session's running turn is on behalf of, as the hub writes it: what the
    /// tool calls of every engine this process builds or spawns carry.
    pub turns: Arc<harnix_kernel::TurnChains>,
    /// The directory every engine this process builds or spawns keeps in a project, and the name
    /// it goes by: the product's (`[brand]`). An attached daemon is somebody else's, named by them.
    pub names: harnix_engine_api::ProductNames,
    /// The product's store of the model providers' keys, which every engine this process builds or
    /// spawns asks. `None`: the environment only.
    pub keys: Option<Arc<harnix_engine::ProviderKeys>>,
}

/// The hub's turns, as an engine's tool calls read them.
struct TurnSource(Arc<harnix_kernel::TurnChains>);

impl harnix_engine_link::ChainSource for TurnSource {
    fn chain(&self, session: &harnix_engine_api::SessionRef) -> Vec<harnix_engine_api::ChainLink> {
        self.0.chain(&session.instance, &session.session_id).links().to_vec()
    }
}

impl Factory {
    pub fn new(credential: Resolve) -> anyhow::Result<Self> {
        let program = std::env::current_exe()?;
        // One directory a factory: a factory dropped takes its directory with it, and another in
        // the same process (the tests make many) must not lose its own.
        let socket_dir = private_socket_dir(&socket_base())?;
        Ok(Self {
            program,
            socket_dir,
            credential,
            providers: Vec::new(),
            providers_from: None,
            recording: Recording::new(None),
            turns: Arc::default(),
            names: harnix_engine_api::ProductNames::default(),
            keys: None,
        })
    }

    /// Where the tool calls of an engine this process links to read their turn's chain.
    pub fn chains(&self) -> Chains {
        Chains(Arc::new(TurnSource(self.turns.clone())))
    }

    /// What an engine this process builds or spawns gets besides its carrier's own: the template's
    /// native contributions, and what every extension gives every engine — the packages' tools.
    /// Registered on the instance's link, so one built here and one spawned get the same.
    fn contribution(&self, template: Option<&InstanceTemplate>) -> EngineContribution {
        let mut contrib = template.and_then(InstanceTemplate::contribution).unwrap_or_default();
        for provider in &self.providers {
            contrib.provider(provider.clone());
        }
        contrib
    }

    /// An engine started in this process from `profile` on `data_root`, `contrib` offered on its
    /// link: the main instance's, or a template's. The registry stops the engine with the link.
    pub async fn in_process(
        &self,
        id: &str,
        profile: &EngineProfile,
        data_root: PathBuf,
        contrib: EngineContribution,
    ) -> anyhow::Result<Built> {
        // `main` is built here and not through `build_with`: Harnix's defaults are written for it
        // too, its engine root being Harnix's own.
        std::fs::create_dir_all(&data_root)?;
        self.harnix_defaults(id, &data_root);
        let host = HostSide::new(id, self.chains(), &contrib).map_err(anyhow::Error::msg)?;
        let profile = engine_scenes(id, profile, host.layers())?;
        let mut config = EngineConfig::from_profile(&profile, &data_root).named(&self.names);
        config.keys = self.keys.clone().map(|keys| keys as Arc<dyn harnix_engine::KeyLookup>);
        config.plugins = harnix_engine::write_agent_packages(&data_root, contrib.agent_packages())?;
        // The product's own engine runs the product's commands too (`engine.exec.*`).
        config.host_exec = true;
        let engine = Engine::start(config).await?;
        let facts = Facts::from(&engine);
        let here = InProcessEngine::start(engine, id, host).await?;
        let recorder = self.recording.of(id, Some(data_root.join("recordings")));
        let readers = here.link().readers();
        Ok(Built { link: ReplayLink::daemon(here.link().clone(), recorder), control: here, facts, readers: Some(readers) })
    }

    pub async fn build(
        &self,
        id: &str,
        carrier: &TemplateCarrier,
        data_root: PathBuf,
    ) -> anyhow::Result<Built> {
        self.build_with(id, carrier, data_root, None).await
    }

    /// An instance of `template`: its carrier, with what the template adds to it — native
    /// contributions (ipdrun-10) and reaping on stop (ipdrun-07).
    pub async fn build_template(
        &self,
        id: &str,
        template: &InstanceTemplate,
        data_root: PathBuf,
    ) -> anyhow::Result<Built> {
        self.build_with(id, &template.carrier, data_root, Some(template)).await
    }

    async fn build_with(
        &self,
        id: &str,
        carrier: &TemplateCarrier,
        data_root: PathBuf,
        template: Option<&InstanceTemplate>,
    ) -> anyhow::Result<Built> {
        std::fs::create_dir_all(&data_root)?;
        // Not for an engine somebody else runs: its settings are theirs. One built in this process
        // has them written by `in_process`.
        if matches!(carrier, TemplateCarrier::Spawn { .. }) {
            self.harnix_defaults(id, &data_root);
        }
        if template.is_some_and(|t| t.inherit_providers) {
            if let Err(e) = self.inherit(&data_root) {
                tracing::warn!(instance = id, error = %e, "the inherited providers were not written");
            }
        }
        let reap_on_stop = template.is_some_and(|t| t.reap_on_stop);
        if reap_on_stop {
            harnix_engine::tiers::engine_reaps(&data_root)?;
        }
        match carrier {
            TemplateCarrier::InProcess { engine } => {
                let contrib = self.contribution(template);
                self.in_process(id, engine, data_root, contrib).await
            }
            TemplateCarrier::Spawn {
                engine,
                program,
                args,
            } => {
                let socket = self.socket_dir.join(format!("{}.sock", short_name(id)));
                // What this process offers is offered on the link — the template's native
                // contributions and the packages' tools — and called here: a daemon has nowhere to
                // build them, and whose binary it is does not matter to the protocol. Its scene
                // layers are the hub's to set a session up from, and their tools are answered on
                // the link.
                let contrib = self.contribution(template);
                let host = HostSide::new(id, self.chains(), &contrib).map_err(anyhow::Error::msg)?;
                let engine = &engine_scenes(id, engine, host.layers())?;
                let mut argv = daemon_args(engine, &data_root, &socket);
                if let Some(keys) = &self.keys {
                    argv.extend(["--keys".to_string(), keys.place().to_arg()]);
                }
                for dir in harnix_engine::write_agent_packages(&data_root, contrib.agent_packages())? {
                    argv.extend(["--plugin".to_string(), dir.display().to_string()]);
                }
                // This binary's daemon holds the instance's lock on its data root (ipdrun-08); a
                // program of somebody else's gets the arguments it always got.
                let lock = program.is_none().then(|| {
                    argv.extend(names_args(&self.names));
                    argv.push("--instance".into());
                    argv.push(id.to_string());
                    if reap_on_stop {
                        argv.push("--reap".into());
                    }
                    crate::data_lock::lock_path(&data_root, id)
                });
                argv.extend(args.iter().cloned());
                let mut options = if reap_on_stop {
                    SpawnOptions::default().reap_on_stop()
                } else {
                    SpawnOptions::default()
                };
                // Its sessions record where its settings say, or under its data root, as the ones of
                // an engine in this process do.
                options.recorder = Some(self.recording.of(id, Some(data_root.join("recordings"))));
                options.host = Some(host);
                let daemon = Supervised::start_with(DaemonSpec {
                    endpoint: Endpoint::Unix(socket),
                    spawn: Some(SpawnSpec {
                        program: program.clone().unwrap_or_else(|| self.program.clone()),
                        args: argv,
                        env: Vec::new(),
                        lock,
                    }),
                }, options);
                let facts = Facts {
                    data_root,
                    active_scenes: harnix_engine::active_scenes(&engine.scene, &engine.scenes),
                    scene: Some(engine.scene.clone()),
                    model: Some(engine.model.clone()),
                };
                Ok(Built::supervised(daemon, facts))
            }
            TemplateCarrier::Attach(to) => {
                // An attached daemon is somebody else's: nothing is registered on it. A tool on the
                // connection is every session's there, so another client's session would run this
                // process's code with this product's grants; a name would be first come, first
                // served; and a hook sees every tool call's input in that daemon.
                if template.is_some_and(|t| t.contribute.is_some()) {
                    tracing::warn!(instance = id, "an attached daemon is somebody else's: the template's native contributions do not reach it");
                }
                let endpoint = match (&to.socket, &to.tcp) {
                    (Some(socket), None) => Endpoint::Unix(socket.clone()),
                    (None, Some(addr)) => {
                        let name = to.token.as_deref().ok_or_else(|| {
                            anyhow::anyhow!("attaching over TCP needs `token`, a credential name")
                        })?;
                        let token = (self.credential)(name).ok_or_else(|| {
                            anyhow::anyhow!("the credential `{name}` has no value")
                        })?;
                        Endpoint::Tcp {
                            addr: addr.clone(),
                            token,
                        }
                    }
                    _ => anyhow::bail!("attach takes exactly one of `socket` and `tcp`"),
                };
                // Somebody else's daemon records where it likes: no directory is named and none removed.
                let options = SpawnOptions { recorder: Some(self.recording.of(id, None)), ..SpawnOptions::default() };
                let daemon = Supervised::start_with(DaemonSpec { endpoint, spawn: None }, options);
                Ok(Built::supervised(daemon, Facts { data_root, ..Facts::default() }))
            }
            _ => anyhow::bail!("instance `{id}`: a carrier this build does not know"),
        }
    }

    /// `main`'s providers into the instance whose data `facts` describes; `Ok(true)` when its
    /// settings changed and it should reload. For `harnix.instances.inheritProviders`, after the
    /// settings page changed one; an instance built from a template that inherits got them as it
    /// was built.
    pub fn inherit_into(&self, facts: &Facts) -> std::io::Result<bool> {
        // An instance that was never built (listed down) has no data root to write into.
        if facts.data_root.as_os_str().is_empty() {
            return Ok(false);
        }
        self.inherit(&facts.data_root)
    }

    fn inherit(&self, data_root: &Path) -> std::io::Result<bool> {
        match &self.providers_from {
            Some(from) => harnix_engine::tiers::inherit_providers(from, data_root),
            None => Ok(false),
        }
    }
}

/// `profile` with the engine's own scenes alone: a scene layer of the instance's is none of the
/// engine's, and is not activated in it. A default scene that is a layer is refused: the engine
/// creates a session in its default without the hub, which sets one up from a layer.
fn engine_scenes(id: &str, profile: &EngineProfile, layers: &SceneLayers) -> anyhow::Result<EngineProfile> {
    if layers.get(&profile.scene).is_some() {
        anyhow::bail!(
            "instance `{id}`: `EngineProfile.scene` names one of the engine's own scenes; give a scene layer's id (`{}`) as the space's or the session's `scene`",
            profile.scene
        );
    }
    let mut profile = profile.clone();
    profile.scenes.retain(|scene| {
        let layer = layers.get(scene).is_some();
        if layer {
            tracing::debug!(instance = id, scene = %scene, "a scene layer, not one of the engine's: not activated in it");
        }
        !layer
    });
    Ok(profile)
}

/// The `harnix daemon` command line for these settings. Read back by [`crate::DaemonArgs`] on the
/// other side.
fn daemon_args(engine: &EngineProfile, data_root: &Path, socket: &Path) -> Vec<String> {
    let scene = engine.scene.clone();
    let mut scenes: Vec<String> = Vec::new();
    for other in &engine.scenes {
        if *other != scene && !scenes.contains(other) {
            scenes.push(other.clone());
        }
    }
    let mut argv = vec![
        "daemon".to_string(),
        "--data-root".into(),
        data_root.display().to_string(),
        "--socket".into(),
        socket.display().to_string(),
        "--scene".into(),
        scene,
        "--model".into(),
        engine.model.clone(),
        "--exit-with-stdin".into(),
    ];
    let given = [
        ("--max-tokens", engine.max_tokens.map(|n| n.to_string())),
        ("--session-cap", engine.session_cap.map(|n| n.to_string())),
        ("--session-idle-timeout", engine.session_idle_timeout_secs.map(|n| n.to_string())),
        ("--permission-prompt-timeout", engine.permission_prompt_timeout_secs.map(|n| n.to_string())),
    ];
    for (flag, value) in given {
        if let Some(value) = value {
            argv.extend([flag.to_string(), value]);
        }
    }
    if !scenes.is_empty() {
        argv.push("--scenes".into());
        argv.push(scenes.join(","));
    }
    argv
}

/// The product's names, as this binary's `daemon` takes them: what a program of somebody else's
/// is not given, its arguments being the ones it always got.
fn names_args(names: &harnix_engine_api::ProductNames) -> [String; 4] {
    ["--project-dir".into(), names.project_dir().into(), "--product-name".into(), names.product_name().into()]
}

impl Factory {
    /// What an instance of Harnix's own starts with: its settings files moved to the keys the
    /// engine reads, if they were written for an engine before 0.4, and Harnix's defaults where
    /// the engine's are not Harnix's. Neither is fatal: the engine says what it could not read
    /// (`daemon.doctor`), and its own default stands.
    fn harnix_defaults(&self, id: &str, data_root: &Path) {
        match harnix_engine::tiers::migrate(data_root, self.keys.as_deref()) {
            Ok(moved) => {
                for note in moved {
                    tracing::info!(instance = id, "settings moved for the engine: {note}");
                }
            }
            Err(e) => tracing::warn!(instance = id, error = %e, "the settings written for an older engine were not moved"),
        }
        if let Err(e) = harnix_engine::tiers::telemetry_off(data_root) {
            tracing::warn!(instance = id, error = %e, "the telemetry default was not written");
        }
    }
}

/// Instance ids can be 64 characters; socket names should not be.
fn short_name(id: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut h);
    let safe: String = id.chars().take(16).collect();
    format!("{safe}-{:08x}", h.finish() as u32)
}

/// Where the daemons' sockets go: the user's runtime directory when the system has one, else the
/// temporary directory (a user's own on macOS).
fn socket_base() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
        Some(dir) if dir.is_absolute() && dir.is_dir() => dir,
        _ => std::env::temp_dir(),
    }
}

/// A directory of a name nobody can guess, made by this call alone and private from its first
/// instant (mode 0700 at creation, never an existing one taken over): another user cannot have
/// made it first in a shared directory, so it cannot be made to fail or be used by another.
fn private_socket_dir(base: &Path) -> std::io::Result<PathBuf> {
    use std::hash::{BuildHasher, Hasher};
    use std::os::unix::fs::DirBuilderExt;
    let mut last = None;
    for _ in 0..16 {
        // `RandomState` is seeded from the system's randomness, and every one differently.
        let name = format!("hx-{:012x}", std::collections::hash_map::RandomState::new().build_hasher().finish() & 0xffff_ffff_ffff);
        let dir = base.join(name);
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("no private directory made")))
}

impl Drop for Factory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.socket_dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::tests::Fake;
    use crate::templates::AttachTo;
    use harnix_engine_link::link::LinkStatus;
    use harnix_engine_api::{Tool, ToolCx, ToolError, ToolOutput, ToolProvider, ToolSpec};
    use serde_json::{json, Value};
    use std::time::Duration;
    use tokio::net::UnixListener;

    /// This binary's daemon is told the product's names, by the flags `harnix daemon` reads.
    #[test]
    fn a_spawned_daemon_of_this_binary_is_told_the_products_names() {
        let names = harnix_engine_api::ProductNames::new(".acme", "Acme").unwrap();
        assert_eq!(names_args(&names), ["--project-dir", ".acme", "--product-name", "Acme"]);
    }

    struct Echo(ToolSpec);

    #[async_trait::async_trait]
    impl Tool for Echo {
        fn spec(&self) -> &ToolSpec {
            &self.0
        }
        async fn call(&self, _: ToolCx, _: Value) -> Result<ToolOutput, ToolError> {
            Ok(ToolOutput::text("echo"))
        }
    }

    /// What every engine of the process gets, as the packages' carrier gives it.
    struct Packages;

    impl ToolProvider for Packages {
        fn name(&self) -> &str {
            "harnix-packages"
        }
        fn tools(&self) -> Vec<Arc<dyn Tool>> {
            vec![Arc::new(Echo(ToolSpec::new("ext__acme_notes__echo", "says it back", json!({"type": "object"}))))]
        }
    }

    /// A template's own provider.
    struct Fleet;

    impl ToolProvider for Fleet {
        fn name(&self) -> &str {
            "fleet"
        }
        fn tools(&self) -> Vec<Arc<dyn Tool>> {
            vec![Arc::new(Echo(ToolSpec::new("fleet_status", "how the fleet is", json!({"type": "object"}))))]
        }
    }

    fn factory(socket_dir: &Path) -> Factory {
        let mut factory = Factory::new(Arc::new(|_: &str| None)).unwrap();
        factory.socket_dir = socket_dir.to_path_buf();
        factory.providers.push(Arc::new(Packages));
        factory
    }

    /// The sockets' directory is private from the start, named by chance, and one a factory made
    /// by itself: another that already exists is not taken.
    #[test]
    fn the_socket_directory_is_private_and_not_guessable() {
        use std::os::unix::fs::PermissionsExt;
        let base = tempfile::tempdir().unwrap();
        let a = private_socket_dir(base.path()).unwrap();
        let b = private_socket_dir(base.path()).unwrap();
        assert_ne!(a, b);
        for dir in [&a, &b] {
            assert_eq!(std::fs::metadata(dir).unwrap().permissions().mode() & 0o777, 0o700);
            assert!(!dir.to_string_lossy().contains(&std::process::id().to_string()), "not a name from the pid");
        }
    }

    async fn ready(built: &Built) {
        let mut status = built.control.status();
        tokio::time::timeout(Duration::from_secs(20), status.wait_for(LinkStatus::is_ready))
            .await
            .expect("never ready")
            .unwrap();
    }

    /// A spawned daemon has the packages' tools under their own names, and the template's, on its
    /// socket: this process registers them there, before the link says it is ready.
    #[tokio::test]
    async fn a_spawned_daemon_is_offered_the_packages_tools_and_the_templates() {
        let dir = tempfile::tempdir().unwrap();
        let factory = factory(dir.path());
        // The "daemon" says it started and waits for its stdin to close; the test listens for it.
        let started = dir.path().join("started");
        let program = dir.path().join("daemon.sh");
        std::fs::write(&program, format!("#!/bin/sh\ntouch '{}'\nexec cat > /dev/null\n", started.display())).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let template = InstanceTemplate::new(
            "fleet",
            TemplateCarrier::Spawn { engine: EngineProfile::default(), program: Some(program), args: Vec::new() },
        )
        .contribute(|c| {
            c.provider(Arc::new(Fleet));
        });
        let built = factory.build_template("far", &template, dir.path().join("far")).await.unwrap();

        tokio::time::timeout(Duration::from_secs(20), async {
            while !started.exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the daemon never started");
        let listener = UnixListener::bind(factory.socket_dir.join(format!("{}.sock", short_name("far")))).unwrap();
        let mut fake = loop {
            let (stream, _) = listener.accept().await.unwrap();
            if let Some(fake) = Fake::answering(stream).await {
                break fake;
            }
        };
        let (id, method, params) = fake.request_with().await.unwrap();
        assert_eq!(method, "daemon.setHostTools");
        let names: Vec<Value> = params["host_tools"].as_array().unwrap().iter().map(|t| t["name"].clone()).collect();
        assert!(names.contains(&json!("ext__acme_notes__echo")), "{names:?}");
        assert!(names.contains(&json!("fleet_status")), "{names:?}");
        fake.answer(id, json!({"host_tools": names, "refused": []})).await;
        ready(&built).await;
        built.control.shutdown().await;
    }

    /// An attached daemon is somebody else's: nothing is registered on it, not the packages' tools
    /// and not a template's, and the link is ready without.
    #[tokio::test]
    async fn an_attached_daemon_is_offered_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let factory = factory(dir.path());
        let socket = dir.path().join("theirs.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let attach = AttachTo::socket(socket);
        let template = InstanceTemplate::new("theirs", TemplateCarrier::Attach(attach)).contribute(|c| {
            c.provider(Arc::new(Fleet));
        });
        let built = factory.build_template("theirs", &template, dir.path().join("theirs")).await.unwrap();
        let mut fake = Fake::accept(listener.accept().await.unwrap().0).await;
        ready(&built).await;
        let next = tokio::time::timeout(Duration::from_millis(300), fake.request_with()).await;
        assert!(next.is_err(), "something was registered on an attached daemon: {next:?}");
        built.control.shutdown().await;
    }

    /// A scene layer is not activated in the engine, and is no engine's default.
    #[test]
    fn the_engine_is_started_with_its_own_scenes_alone() {
        use harnix_engine_api::{SceneBase, SceneLayer};
        let layers = SceneLayers::new(&[SceneLayer::new("probe", SceneBase::builtin("harnix"))]).unwrap();
        let profile = EngineProfile::new().scene("harnix").scenes(["probe", "mini"]);
        assert_eq!(engine_scenes("i", &profile, &layers).unwrap().scenes, ["mini"]);
        let wrong = EngineProfile::new().scene("probe");
        assert!(engine_scenes("i", &wrong, &layers).unwrap_err().to_string().contains("scene layer"));
    }

    #[test]
    fn providers_go_only_where_there_is_a_data_root() {
        let dir = tempfile::tempdir().unwrap();
        let (system, instance) = (dir.path().join("system"), dir.path().join("instance"));
        std::fs::create_dir_all(&system).unwrap();
        std::fs::write(system.join("settings.json"), r#"{"providers": [{"id": "a", "api": "anthropic"}]}"#).unwrap();
        let mut factory = Factory::new(Arc::new(|_: &str| None)).unwrap();
        let built = Facts {
            data_root: instance.clone(),
            ..Facts::default()
        };
        assert!(!factory.inherit_into(&built).unwrap(), "inherited with nowhere to inherit from");
        factory.providers_from = Some(system);
        assert!(factory.inherit_into(&built).unwrap());
        assert!(instance.join("settings.json").is_file());
        // An instance listed down was never built and has none: not the working directory's.
        assert!(!factory.inherit_into(&Facts::default()).unwrap());
    }
}
