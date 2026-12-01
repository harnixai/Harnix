//! Recording, and replay: what a session is created and resumed with — the [`ReplayLink`] every
//! link this process builds is wrapped in.
//!
//! Recording is on by default, and it is this layer that turns it on, on the way into the
//! engine, because every way a runnable session comes into being — `session.create`, and the
//! `session.resume` behind opening a past one — goes through a link the instance layer built.
//!
//! Without a recording there is no answer to "what did the model actually see", and that
//! question is not optional (concept §6.4). The root is this layer's: given as `recorder.dir`, so
//! it is known where to remove a recording from. It is the `recorder.root` the engine's effective
//! settings name, asked of it over the link when a session is created or resumed (and again after
//! its settings were reloaded or the link reconnected), or the instance's `recordings` directory
//! when it names none.
//!
//! # Which mode is not a caller's decision
//!
//! A caller cannot ask for `replay`, or for a different root (`recorder.dir`): the key is
//! overwritten, not defaulted. Replay is a **process-level** decision, made by whoever started this one — the
//! same kind of decision as which engine root to serve, and for the same reason.
//!
//! When the operator has made it, and only then, a caller may name *which* recording to play.
//! That is not a loosening: outside replay the name means nothing, and inside it, naming the
//! fixture is the entire point.
//!
//! # Deleting a session deletes its recording
//!
//! The recorder keeps no retention policy and says so — a recording is a self-contained directory
//! for whoever owns the session to remove, and deleting the session is that moment. Closing is
//! not: the conversation can be reopened, and what the model saw should still be there. What went
//! with the session — its sidechains and forks, which the engine deleted too — loses its recording
//! with it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use harnix_contract::sync::lock;
use harnix_contract::RpcError;
use harnix_engine_link::link::{EngineControl, EngineIdentity, EngineLink, EventReceiver, InstanceCarrier, LinkStatus};
use harnix_engine_link::ops::EngineOps;
use harnix_engine_link::SceneLayers;
use serde_json::{json, Value};
use tokio::sync::watch;

use crate::daemon_link::DaemonLink;
use crate::gate::{waking, WakeGate};
use crate::readers::archive::{self, Retention};
use crate::translate::{self, AgixOps, Rpc};

/// How long the engine has been up: when the run a recording holds may have begun.
const DAEMON_STATUS: &str = "daemon.status";

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The process's recording: record, or play back from a directory. One for every instance.
#[derive(Default)]
pub struct Recording {
    /// Where recordings are played back from, when this process was started in replay. `None`
    /// is the ordinary case: record, never play.
    replay_from: Option<PathBuf>,
    /// Replay fails a call whose request differs from the recorded one (ipdrun-45).
    strict: AtomicBool,
    /// In replay, which recording each session was created to play, by `(instance, session)`.
    /// The engine keeps none across a restart of its own (Agix: `recorder` is not persisted), so
    /// a session resumed in a daemon that came back would otherwise call the model for real.
    named: Mutex<HashMap<(String, String), String>>,
    /// The sessions this process has created or resumed, by `(instance, session)`: when the engine
    /// does not say when it began, what a recording holds when this process first meets one is taken
    /// for the previous run's, and is moved aside (`readers::archive`).
    seen: Mutex<std::collections::HashSet<(String, String)>>,
    /// How many earlier runs are kept (`[recordings]`).
    retention: Mutex<Retention>,
}

impl Recording {
    /// How many earlier runs of a session are kept, and how many bytes the recordings may hold,
    /// unless the profile says (`[recordings]`).
    pub const KEEP_RUNS: usize = archive::KEEP_RUNS;
    pub const MAX_BYTES: u64 = archive::MAX_BYTES;

    pub fn new(replay_from: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            replay_from,
            ..Self::default()
        })
    }

    /// In replay, fail a call whose request differs from the recorded one rather than report it
    /// (ipdrun-45). Off by default; meaningless outside replay. Set once, at startup, by whoever
    /// started the process in replay — the same operator's decision as replay itself.
    pub fn set_strict(&self, strict: bool) {
        self.strict.store(strict, Ordering::Relaxed);
    }

    /// How many earlier runs of a session are kept, and the bytes the recordings directory may hold
    /// before the oldest go (`[recordings] keep_runs`, `max_mb`).
    pub fn set_retention(&self, keep_runs: usize, max_bytes: u64) {
        *lock(&self.retention) = Retention { keep_runs, max_bytes };
    }

    /// Where recordings are played back from, when this process was started in replay: an engine
    /// in another process reads them there.
    pub fn replay_from(&self) -> Option<&std::path::Path> {
        self.replay_from.as_deref()
    }

    /// What one instance's link records with. `root` is where its sessions' recordings go when its
    /// engine's settings name no `recorder.root`: given to the engine as `recorder.dir`, and where
    /// a deleted session's are removed from. `None` for a daemon that is somebody else's, which
    /// keeps them where it likes and has none removed.
    pub fn of(self: &Arc<Self>, instance: &str, root: Option<PathBuf>) -> Recorder {
        Recorder {
            instance: instance.to_string(),
            recording: self.clone(),
            fallback: root.map(|r| std::path::absolute(&r).unwrap_or(r)),
            configured: Arc::default(),
            trust_settings: true,
        }
    }

    /// [`Recording::of`] for an extension's own engine: what its settings name as `recorder.root`
    /// is its to write, not a place this process creates or removes recordings in, so only `root`
    /// is used.
    pub fn of_adopted(self: &Arc<Self>, instance: &str, root: Option<PathBuf>) -> Recorder {
        Recorder { trust_settings: false, ..self.of(instance, root) }
    }
}

/// The `recorder.root` an engine's settings name, and when the engine began: asked of it once, kept
/// until [`RootCache::forget`] — on every connection the link takes, the engine may be another.
#[derive(Default)]
pub(crate) struct RootCache {
    configured: Mutex<Option<Option<PathBuf>>>,
    /// When the engine now serving began (ms since the epoch), as `daemon.status` says.
    started: Mutex<Option<u64>>,
    /// The instance's own recordings directory, and whether the engine's own `recorder.root` is
    /// believed: where the earlier runs of a session are looked for.
    own: Mutex<(Option<PathBuf>, bool)>,
}

impl RootCache {
    /// Where earlier runs may be: what the engine's settings name (when believed), and the
    /// instance's own directory.
    pub(crate) fn roots(&self) -> Vec<PathBuf> {
        let (own, trust) = lock(&self.own).clone();
        let configured = if trust { lock(&self.configured).clone().flatten() } else { None };
        let mut roots: Vec<PathBuf> = configured.into_iter().collect();
        if let Some(own) = own {
            if !roots.contains(&own) {
                roots.push(own);
            }
        }
        roots
    }

    pub(crate) fn place(&self, own: Option<PathBuf>, trust: bool) {
        *lock(&self.own) = (own, trust);
    }

    pub(crate) fn forget(&self) {
        *lock(&self.configured) = None;
        *lock(&self.started) = None;
    }

    fn get(&self) -> Option<Option<PathBuf>> {
        lock(&self.configured).clone()
    }

    fn set(&self, root: Option<PathBuf>) {
        *lock(&self.configured) = Some(root);
    }
}

/// One instance's side of [`Recording`]: what a link applies to every call it makes.
pub struct Recorder {
    instance: String,
    recording: Arc<Recording>,
    /// Where recordings go when the engine's settings name no root.
    fallback: Option<PathBuf>,
    /// What the engine's settings name; the link's, once the recorder is put on one.
    configured: Arc<RootCache>,
    /// Whether the engine's `recorder.root` is believed (the product's own engine) or not (an
    /// extension's).
    trust_settings: bool,
}

impl Recorder {
    /// A call as the engine is to see it: a session's creation or resumption with the recorder
    /// options, anything else as it is. Also the recording a creation names, to remember once it
    /// answers.
    pub fn prepare(&self, method: &str, params: Value, root: Option<&Path>) -> (Value, Option<String>) {
        let mut params = params;
        match method {
            translate::SESSION_CREATE => {
                let named = named(&params);
                (self.options(params, root), named)
            }
            translate::SESSION_RESUME => {
                let session = params.get("session_id").and_then(Value::as_str).map(str::to_string);
                let remembered = session.and_then(|s| lock(&self.recording.named).get(&(self.instance.clone(), s)).cloned());
                if let (Some(name), Some(obj)) = (remembered, params.as_object_mut()) {
                    let options = obj.entry("options").or_insert_with(|| json!({}));
                    if let Some(options) = options.as_object_mut() {
                        options.insert("recorder".into(), json!({"name": name}));
                    }
                }
                // A resumed session records too, or its next turn would be the one turn with no
                // envelope. Nothing is written until it makes a call, so reopening a
                // conversation just to read it leaves the previous run's recording intact.
                (self.options(params, root), None)
            }
            _ => (params, None),
        }
    }

    /// Where the engine is to record now: what its settings name, else this instance's own
    /// directory; `None` when the daemon is somebody else's. The engine reads its settings for a
    /// scene, so they are asked for the one the call names; a call that names none (a resume, a
    /// delete) takes what was read before, or the instance's directory.
    async fn root(&self, rpc: &dyn Rpc, scene: Option<&str>) -> Option<PathBuf> {
        let fallback = self.fallback.as_ref()?;
        if self.recording.replay_from.is_some() || !self.trust_settings {
            return Some(fallback.clone());
        }
        let configured = match (self.configured.get(), scene) {
            (Some(known), _) => known,
            (None, None) => None,
            (None, Some(scene)) => match rpc.call(translate::CONFIG_GET, json!({"tier": "effective", "scene": scene})).await {
                Ok(answer) => {
                    let root = answer
                        .pointer("/settings/recorder/root")
                        .and_then(Value::as_str)
                        .map(PathBuf::from)
                        .filter(|p| p.is_absolute());
                    self.configured.set(root.clone());
                    root
                }
                // Not asked again until it answers: the default stands meanwhile.
                Err(e) => {
                    tracing::warn!(instance = %self.instance, error = %e.message, "the recorder root was not read from the engine's settings");
                    None
                }
            },
        };
        Some(configured.unwrap_or_else(|| fallback.clone()))
    }

    /// Every directory a session's recording may be in: where it records now, and where it would
    /// have without a root in the settings — it was created before the setting changed, perhaps.
    fn roots(&self, now: Option<PathBuf>) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = now.into_iter().collect();
        if let Some(fallback) = &self.fallback {
            if !roots.contains(fallback) {
                roots.push(fallback.clone());
            }
        }
        roots
    }

    /// The engine answered a call [`Recorder::prepare`] named a recording for: in replay, the
    /// new session plays that one, now and when it is resumed.
    pub fn answered(&self, named: Option<String>, answer: &Result<Value, RpcError>) {
        let (Some(name), Some(_), Ok(created)) = (named, &self.recording.replay_from, answer) else {
            return;
        };
        if let Some(sid) = created.get("session_id").and_then(Value::as_str) {
            lock(&self.recording.named).insert((self.instance.clone(), sid.to_string()), name);
        }
    }

    fn options(&self, params: Value, root: Option<&Path>) -> Value {
        with_recording(params, self.recording.replay_from.as_deref(), self.recording.strict.load(Ordering::Relaxed), root)
    }

    /// A deleted session's recording goes with it, and so do those of what went with it — its
    /// sidechains and forks, which the engine deleted too. A fork records under its own id; a
    /// sidechain has none of its own, so there is nothing to remove for it. Nothing is removed for
    /// a call that only asked what would go, or failed.
    fn deleted(&self, method: &str, params: &Value, answer: &Result<Value, RpcError>, roots: &[PathBuf]) {
        let dry_run = params.get("dry_run").and_then(Value::as_bool) == Some(true);
        let Ok(deleted) = answer else { return };
        if method != translate::SESSION_DELETE || dry_run || roots.is_empty() {
            return;
        }
        let sidechains = deleted.get("sidechain_ids").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
        let ids = params.get("session_id").and_then(Value::as_str).into_iter().chain(sidechains);
        for id in ids.filter(|id| archive::one_segment(id)) {
            for root in roots {
                archive::remove_session(root, id);
            }
        }
    }

    /// Before a session is brought back, a recording the engine now serving did not begin is moved
    /// aside as an earlier run: that engine starts its own over on its first call. Whether the
    /// product's process restarted, the daemon alone, or both, the engine's start says which runs
    /// are its own. An engine that does not say leaves this process's first meeting as the mark: a
    /// session it created is its own from the start.
    async fn before_resume(&self, rpc: &dyn Rpc, session: &str, roots: Vec<PathBuf>) {
        if self.recording.replay_from.is_some() {
            return;
        }
        let first = lock(&self.recording.seen).insert((self.instance.clone(), session.to_string()));
        let begun_before = match self.engine_started(rpc).await {
            // Uptime is whole seconds, rounded down: the engine began up to a second before it
            // says, and a run it began must never be taken for an earlier one.
            Some(started) => Some(started.saturating_sub(1000)),
            None if first => None,
            None => return,
        };
        let retention = *lock(&self.recording.retention);
        let session = session.to_string();
        let moved = tokio::task::spawn_blocking(move || {
            for root in roots {
                archive::rotate(&root, &session, retention, begun_before);
            }
        })
        .await;
        if let Err(e) = moved {
            tracing::warn!(error = %e, "an earlier run was not moved aside");
        }
    }

    /// When the engine now serving began, asked once per connection; `None` when it does not say.
    async fn engine_started(&self, rpc: &dyn Rpc) -> Option<u64> {
        if let Some(started) = *lock(&self.configured.started) {
            return Some(started);
        }
        let uptime = rpc.call(DAEMON_STATUS, json!({})).await.ok()?.get("uptime_secs")?.as_u64()?;
        let started = now_ms().saturating_sub(uptime.saturating_mul(1000));
        *lock(&self.configured.started) = Some(started);
        Some(started)
    }
}

/// A link's calls, through its recorder.
struct Recorded {
    rpc: Arc<dyn Rpc>,
    recorder: Recorder,
}

#[async_trait::async_trait]
impl Rpc for Recorded {
    async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let deleting = (method == translate::SESSION_DELETE).then(|| params.clone());
        let root = match method {
            translate::SESSION_CREATE | translate::SESSION_RESUME | translate::SESSION_DELETE => {
                self.recorder.root(&*self.rpc, params.get("scene").and_then(Value::as_str)).await
            }
            _ => None,
        };
        if method == translate::SESSION_RESUME {
            if let Some(session) = params.get("session_id").and_then(Value::as_str) {
                self.recorder.before_resume(&*self.rpc, session, self.recorder.roots(root.clone())).await;
            }
        }
        let (params, named) = self.recorder.prepare(method, params, root.as_deref());
        let answer = self.rpc.call(method, params).await;
        self.recorder.answered(named, &answer);
        if method == translate::SESSION_CREATE {
            if let Some(sid) = answer.as_ref().ok().and_then(|a| a.get("session_id")).and_then(Value::as_str) {
                lock(&self.recorder.recording.seen).insert((self.recorder.instance.clone(), sid.to_string()));
            }
        }
        if let Some(params) = deleting {
            self.recorder.deleted(method, &params, &answer, &self.recorder.roots(root));
        }
        answer
    }
}

/// A link that records — or, in replay, plays back — every session it creates and resumes: a
/// [`DaemonLink`], with its calls through a [`Recorder`].
pub struct ReplayLink {
    inner: Arc<DaemonLink>,
    ops: AgixOps,
}

impl ReplayLink {
    /// `link`, its sessions recorded by `recorder`. A gated daemon's link keeps its gate: a call
    /// through the recorder wakes a daemon let go while idle, as one straight to the link would.
    pub fn daemon(link: Arc<DaemonLink>, mut recorder: Recorder) -> Arc<Self> {
        // What the link forgets when the engine's settings may have changed is what this reads.
        recorder.configured = link.recorder_root();
        recorder.configured.place(recorder.fallback.clone(), recorder.trust_settings);
        let gate: Option<Arc<dyn WakeGate>> = link.gate();
        let rpc = link.rpc();
        Arc::new(Self { inner: link, ops: AgixOps(waking(Arc::new(Recorded { rpc, recorder }), gate)) })
    }
}

#[async_trait::async_trait]
impl EngineControl for ReplayLink {
    fn status(&self) -> watch::Receiver<LinkStatus> {
        self.inner.status()
    }

    fn identity(&self) -> EngineIdentity {
        self.inner.identity()
    }

    fn carrier(&self) -> InstanceCarrier {
        self.inner.carrier()
    }

    async fn reload_settings(&self) -> Result<(), RpcError> {
        self.inner.reload_settings().await
    }

    async fn shutdown(&self) {
        self.inner.shutdown().await
    }
}

#[async_trait::async_trait]
impl EngineLink for ReplayLink {
    fn ops(&self) -> &dyn EngineOps {
        &self.ops
    }

    /// The link's own stream: wrapping it is not taking it.
    fn take_events(&self) -> Option<EventReceiver> {
        self.inner.events()
    }

    fn scene_layers(&self) -> SceneLayers {
        self.inner.scene_layers()
    }

    fn host_hooks(&self) -> Vec<harnix_engine_link::HostHook> {
        self.inner.host_hooks()
    }

    async fn mark(&self, id: u64) {
        self.inner.mark(id).await
    }
}

/// The recording a call names, if any.
fn named(params: &Value) -> Option<String> {
    params
        .get("options")
        .and_then(|o| o.get("recorder"))
        .and_then(|r| r.get("name"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// `params` with the recorder options this process decides: record into `root` (the engine's own
/// when `None`), or replay from `replay_from` (by the name the call gave, if any).
fn with_recording(mut params: Value, replay_from: Option<&Path>, strict: bool, root: Option<&Path>) -> Value {
    let recorder = match replay_from {
        Some(dir) => json!({
            "mode": "replay",
            "name": named(&params),
            "dir": dir.display().to_string(),
            // Divergences are reported, not fatal, unless the operator
            // asked for strict replay (`--replay-strict`, ipdrun-45).
            //
            // Strict replay compares the live request against the recorded
            // one. The prompt carries a date and absolute paths: the engine
            // now dates a replaying session by its recording (Agix ipdrun-06),
            // but paths are the application's to keep stable — fixed roots, or
            // workspace-relative tool paths. Until an application has done
            // that, strictness would only be a test that fails on another
            // machine, so it stays the operator's choice.
            "strict": strict,
        }),
        // Whatever else the caller put in `recorder` is gone with it: a name means nothing
        // outside replay, and the root is not the caller's.
        None => match root {
            Some(root) => json!({"mode": "record", "dir": root.display().to_string()}),
            None => json!({"mode": "record"}),
        },
    };
    let options = params
        .as_object_mut()
        .map(|obj| obj.entry("options").or_insert_with(|| json!({})));
    if let Some(Value::Object(options)) = options {
        options.insert("recorder".into(), recorder);
    }
    params
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_is_lenient_unless_the_operator_asked_for_strict() {
        let dir = std::path::Path::new("/rec");
        let named = json!({"options": {"recorder": {"name": "fixture", "mode": "record", "strict": true}}});
        let lenient = with_recording(named.clone(), Some(dir), false, None);
        assert_eq!(
            lenient["options"]["recorder"],
            json!({"mode": "replay", "name": "fixture", "dir": "/rec", "strict": false}),
            "a caller's own mode and strictness are overwritten"
        );
        let strict = with_recording(named.clone(), Some(dir), true, Some(Path::new("/r")));
        assert_eq!(strict["options"]["recorder"]["strict"], true);
        assert_eq!(strict["options"]["recorder"]["dir"], "/rec", "in replay `dir` is where the recordings are played from");
        assert_eq!(
            with_recording(named, None, true, None)["options"]["recorder"],
            json!({"mode": "record"}),
            "outside replay strictness means nothing"
        );
    }

    /// In replay, a session resumed after its engine came back plays the recording it was
    /// created to play.
    #[test]
    fn a_resumed_session_replays_what_it_was_created_with() {
        let recording = Recording::new(Some(PathBuf::from("/rec")));
        let recorder = recording.of("w", None);
        let (sent, named) = recorder.prepare("session.create", json!({"options": {"recorder": {"name": "fixture"}}}), None);
        assert_eq!(sent["options"]["recorder"]["mode"], "replay");
        recorder.answered(named, &Ok(json!({"session_id": "s1"})));
        let (resumed, _) = recorder.prepare("session.resume", json!({"session_id": "s1"}), None);
        assert_eq!(resumed["options"]["recorder"]["name"], "fixture");
        let (other, _) = recording.of("v", None).prepare("session.resume", json!({"session_id": "s1"}), None);
        assert_eq!(other["options"]["recorder"]["name"], Value::Null, "another instance's s1 is another session");
        let (passed, _) = recorder.prepare("session.get", json!({"session_id": "s1"}), None);
        assert_eq!(passed, json!({"session_id": "s1"}), "anything else goes as it is");
    }

    /// Outside replay a name is not remembered: it means nothing there. The root is this layer's,
    /// on creation and on resumption, and a caller's own is not honoured.
    #[test]
    fn outside_replay_every_session_records_in_the_root_this_layer_names() {
        let recording = Recording::new(None);
        let recorder = recording.of("w", Some(PathBuf::from("/r")));
        let root = Some(Path::new("/r"));
        let (sent, named) = recorder.prepare("session.create", json!({"options": {"recorder": {"name": "x", "dir": "/elsewhere"}}}), root);
        assert_eq!(sent["options"]["recorder"], json!({"mode": "record", "dir": "/r"}));
        recorder.answered(named, &Ok(json!({"session_id": "s1"})));
        assert!(lock(&recording.named).is_empty());
        let (resumed, _) = recorder.prepare("session.resume", json!({"session_id": "s1"}), root);
        assert_eq!(resumed["options"]["recorder"], json!({"mode": "record", "dir": "/r"}));
        let (none, _) = recorder.prepare("session.create", json!({}), None);
        assert_eq!(none["options"]["recorder"], json!({"mode": "record"}), "no root: the engine's own");
    }

    /// An engine answering by method, noting what it was asked.
    struct Engine {
        settings: Value,
        asked: Mutex<Vec<String>>,
        deleted: Value,
    }

    #[async_trait::async_trait]
    impl Rpc for Engine {
        async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
            lock(&self.asked).push(method.to_string());
            match method {
                // The engine reads settings for a scene, and refuses a read that names none.
                translate::CONFIG_GET if params.get("scene").is_none() => Err(RpcError::invalid_params("missing field `scene`")),
                translate::CONFIG_GET => Ok(json!({"settings": self.settings})),
                translate::SESSION_DELETE => Ok(self.deleted.clone()),
                _ => Ok(params),
            }
        }
    }

    fn engine(settings: Value) -> Arc<Engine> {
        Arc::new(Engine { settings, asked: Mutex::new(Vec::new()), deleted: json!({}) })
    }

    /// The settings' `recorder.root` is where sessions record, asked once and kept until
    /// forgotten; with none, the instance's own directory.
    #[tokio::test]
    async fn the_root_is_what_the_engines_settings_name_asked_once() {
        let configured = engine(json!({"recorder": {"mode": "record", "root": "/configured"}}));
        let rec = Recorded { rpc: configured.clone(), recorder: Recording::new(None).of("w", Some(PathBuf::from("/own"))) };
        // Read for the scene a creation names: one that names none is not a read the engine takes.
        let unnamed = rec.call(translate::SESSION_CREATE, json!({})).await.unwrap();
        assert_eq!(unnamed["options"]["recorder"]["dir"], "/own");
        assert!(lock(&configured.asked).iter().all(|m| m != translate::CONFIG_GET), "asked without a scene");
        let created = rec.call(translate::SESSION_CREATE, json!({"scene": "harnix"})).await.unwrap();
        assert_eq!(created["options"]["recorder"]["dir"], "/configured");
        let resumed = rec.call(translate::SESSION_RESUME, json!({"session_id": "s1"})).await.unwrap();
        assert_eq!(resumed["options"]["recorder"]["dir"], "/configured");
        assert_eq!(lock(&configured.asked).iter().filter(|m| *m == translate::CONFIG_GET).count(), 1);
        rec.recorder.configured.forget();
        rec.call(translate::SESSION_CREATE, json!({"scene": "harnix"})).await.unwrap();
        assert_eq!(lock(&configured.asked).iter().filter(|m| *m == translate::CONFIG_GET).count(), 2, "asked again once forgotten");

        let plain = Recorded { rpc: engine(json!({})), recorder: Recording::new(None).of("w", Some(PathBuf::from("/own"))) };
        let created = plain.call(translate::SESSION_CREATE, json!({"scene": "harnix"})).await.unwrap();
        assert_eq!(created["options"]["recorder"]["dir"], "/own");

        let relative = Recorded { rpc: engine(json!({"recorder": {"root": "rel"}})), recorder: Recording::new(None).of("w", Some(PathBuf::from("/own"))) };
        let created = relative.call(translate::SESSION_CREATE, json!({"scene": "harnix"})).await.unwrap();
        assert_eq!(created["options"]["recorder"]["dir"], "/own", "a root that is not absolute is not one");

        let theirs = engine(json!({"recorder": {"root": "/configured"}}));
        let somebody_elses = Recorded { rpc: theirs.clone(), recorder: Recording::new(None).of("w", None) };
        let created = somebody_elses.call(translate::SESSION_CREATE, json!({"scene": "harnix"})).await.unwrap();
        assert_eq!(created["options"]["recorder"], json!({"mode": "record"}));
        assert!(lock(&theirs.asked).iter().all(|m| m != translate::CONFIG_GET), "a daemon that is not ours is not asked");
    }

    /// A resumed session's options are merged with the recorder's, not replaced: whatever else
    /// they say goes in with it.
    #[tokio::test]
    async fn the_recorder_merges_into_a_resumed_sessions_options() {
        let recording = Recording::new(Some(PathBuf::from("/rec")));
        let rec = Recorded { rpc: engine(json!({})), recorder: recording.of("w", None) };
        let created = rec.call(translate::SESSION_CREATE, json!({"options": {"attended": true, "recorder": {"name": "f"}}})).await.unwrap();
        rec.recorder.answered(Some("f".into()), &Ok(json!({"session_id": "s1"})));
        assert_eq!((&created["options"]["attended"], &created["options"]["recorder"]["mode"]), (&json!(true), &json!("replay")));
        let resumed = rec.call(translate::SESSION_RESUME, json!({"session_id": "s1", "options": {"attended": true}})).await.unwrap();
        assert_eq!(resumed["options"]["attended"], true);
        assert_eq!((&resumed["options"]["recorder"]["mode"], &resumed["options"]["recorder"]["name"]), (&json!("replay"), &json!("f")));
    }

    /// Deleting a session removes its recording, and those of its sidechains and forks that have
    /// one; asking what a delete would remove, or closing it, does not; an id that is not one
    /// path segment is not followed out of the root.
    #[tokio::test]
    async fn a_deleted_sessions_recording_goes_with_it_and_with_what_went_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("rec");
        let outside = dir.path().join("x");
        std::fs::create_dir_all(&outside).unwrap();
        let recorded = |root: Option<&Path>| Recorded {
            rpc: Arc::new(Engine { settings: json!({}), asked: Mutex::new(Vec::new()), deleted: json!({"sidechain_ids": ["f1", "../x"]}) }),
            recorder: Recording::new(None).of("w", root.map(Path::to_path_buf)),
        };
        let make = || {
            for id in ["s1", "f1", "s2"] {
                std::fs::create_dir_all(root.join(id)).unwrap();
            }
        };
        make();
        let rec = recorded(Some(&root));
        rec.call(translate::SESSION_CLOSE, json!({"session_id": "s1"})).await.unwrap();
        rec.call(translate::SESSION_DELETE, json!({"session_id": "s1", "dry_run": true})).await.unwrap();
        assert!(root.join("s1").is_dir() && root.join("f1").is_dir());
        rec.call(translate::SESSION_DELETE, json!({"session_id": "s1"})).await.unwrap();
        assert!(!root.join("s1").exists() && !root.join("f1").exists(), "the session's and its fork's");
        assert!(root.join("s2").is_dir() && outside.is_dir(), "nothing else, and nothing outside the root");

        make();
        recorded(None).call(translate::SESSION_DELETE, json!({"session_id": "s1"})).await.unwrap();
        assert!(root.join("s1").is_dir(), "a daemon that is somebody else's keeps its recordings");
    }

    /// An id the engine answers with is one name inside the root, never a way out of it; a root
    /// that has become a link, or a recording that is one, is not followed.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_deletion_never_reaches_outside_the_recordings_root() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(outside.join("s1")).unwrap();
        std::fs::write(outside.join("s1/keep"), "x").unwrap();
        std::fs::write(outside.join("keep"), "x").unwrap();
        let deleted = |ids: Value| Arc::new(Engine { settings: json!({}), asked: Mutex::new(Vec::new()), deleted: json!({"sidechain_ids": ids}) });

        // An id that climbs out, or is hidden, is not one.
        let root = dir.path().join("rec");
        std::fs::create_dir_all(root.join("s1")).unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        let rec = Recorded { rpc: deleted(json!(["../outside", ".hidden", "a/../../outside"])), recorder: Recording::new(None).of("w", Some(root.clone())) };
        rec.call(translate::SESSION_DELETE, json!({"session_id": "s1"})).await.unwrap();
        assert!(!root.join("s1").exists());
        assert!(root.join(".hidden").is_dir(), "a name that starts with a dot is not a recording's");
        assert!(outside.join("keep").exists() && outside.join("s1/keep").exists());

        // A root swapped for a link to somewhere else holds nothing of ours.
        let linked = dir.path().join("linked");
        symlink(&outside, &linked).unwrap();
        let rec = Recorded { rpc: deleted(json!([])), recorder: Recording::new(None).of("w", Some(linked.clone())) };
        rec.call(translate::SESSION_DELETE, json!({"session_id": "s1"})).await.unwrap();
        assert!(outside.join("s1/keep").exists(), "the root is a link: nothing is removed through it");

        // A recording that is a link goes alone; what it points at stays. So does a link inside one.
        let root = dir.path().join("rec2");
        std::fs::create_dir_all(root.join("s2")).unwrap();
        symlink(&outside, root.join("s1")).unwrap();
        symlink(&outside, root.join("s2/inner")).unwrap();
        let rec = Recorded { rpc: deleted(json!(["s2"])), recorder: Recording::new(None).of("w", Some(root.clone())) };
        rec.call(translate::SESSION_DELETE, json!({"session_id": "s1"})).await.unwrap();
        assert!(root.join("s1").symlink_metadata().is_err(), "the link itself is removed");
        assert!(!root.join("s2").exists());
        assert!(outside.join("keep").exists() && outside.join("s1/keep").exists());
    }

    /// An extension engine's own `recorder.root` is not believed: its recordings stay in the
    /// directory the product chose, and so does what is removed.
    #[tokio::test]
    async fn an_adopted_engines_own_recorder_root_is_not_followed() {
        let theirs = engine(json!({"recorder": {"root": "/somewhere/else"}}));
        let rec = Recorded { rpc: theirs.clone(), recorder: Recording::new(None).of_adopted("x", Some(PathBuf::from("/own"))) };
        let created = rec.call(translate::SESSION_CREATE, json!({"scene": "harnix"})).await.unwrap();
        assert_eq!(created["options"]["recorder"]["dir"], "/own");
        assert!(lock(&theirs.asked).iter().all(|m| m != translate::CONFIG_GET), "its settings are not even asked");
    }

    /// A recording as the engine writes it: `calls.jsonl` with its header, `bytes` more bytes after it.
    fn record(root: &Path, session: &str, started: u64, bytes: usize) {
        let dir = root.join(session);
        std::fs::create_dir_all(&dir).unwrap();
        let header = format!("{{\"type\":\"recording\",\"version\":1,\"name\":\"{session}\",\"session_id\":\"{session}\",\"created_at\":{started}}}\n");
        std::fs::write(dir.join("calls.jsonl"), format!("{header}{}", "x".repeat(bytes))).unwrap();
    }

    fn runs_of(root: &Path, session: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(root.join(format!("{session}.runs")))
            .map(|d| d.flatten().map(|e| e.file_name().into_string().unwrap()).collect())
            .unwrap_or_default();
        names.sort();
        names
    }

    fn rec_in(root: &Path, recording: &Arc<Recording>) -> Recorded {
        Recorded { rpc: engine(json!({})), recorder: recording.of("w", Some(root.to_path_buf())) }
    }

    /// The first time a process creates or resumes a session, what the previous process recorded is
    /// moved aside as an earlier run; the same process resuming it again leaves its own recording.
    #[tokio::test]
    async fn a_new_generation_moves_the_previous_recording_aside_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        record(root, "s1", 1_000, 10);
        let recording = Recording::new(None);
        let rec = rec_in(root, &recording);
        rec.call(translate::SESSION_RESUME, json!({"session_id": "s1"})).await.unwrap();
        assert!(!root.join("s1").exists(), "the engine starts a new one");
        assert_eq!(runs_of(root, "s1"), ["1000"]);
        assert!(root.join("s1.runs/1000/calls.jsonl").is_file());
        // This process records now; resuming it again must not move that.
        record(root, "s1", 2_000, 10);
        rec.call(translate::SESSION_RESUME, json!({"session_id": "s1"})).await.unwrap();
        assert!(root.join("s1/calls.jsonl").is_file());
        assert_eq!(runs_of(root, "s1"), ["1000"]);
        // Another process: the next generation.
        let next = rec_in(root, &Recording::new(None));
        next.call(translate::SESSION_RESUME, json!({"session_id": "s1"})).await.unwrap();
        assert_eq!(runs_of(root, "s1"), ["1000", "2000"]);
        // A session this process created is its own: resuming it moves nothing.
        struct Creating;
        #[async_trait::async_trait]
        impl Rpc for Creating {
            async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
                Ok(if method == translate::SESSION_CREATE { json!({"session_id": "s9"}) } else { params })
            }
        }
        let rec = Recorded { rpc: Arc::new(Creating), recorder: Recording::new(None).of("w", Some(root.to_path_buf())) };
        rec.call(translate::SESSION_CREATE, json!({})).await.unwrap();
        record(root, "s9", 3_000, 10);
        rec.call(translate::SESSION_RESUME, json!({"session_id": "s9"})).await.unwrap();
        assert!(root.join("s9/calls.jsonl").is_file() && runs_of(root, "s9").is_empty());
    }

    /// An engine that says when it began (`daemon.status`), and a restart of it.
    struct Daemon {
        started_ms: Mutex<u64>,
    }

    #[async_trait::async_trait]
    impl Rpc for Daemon {
        async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
            Ok(match method {
                DAEMON_STATUS => json!({"uptime_secs": now_ms().saturating_sub(*lock(&self.started_ms)) / 1000}),
                _ => params,
            })
        }
    }

    /// The engine process changing is what starts a recording over, whether the product's process
    /// did too or not: a daemon restarted alone moves the run before it aside on the next resume, and
    /// a run the engine now serving began is never moved, even by a product process new to it.
    #[tokio::test]
    async fn a_run_is_moved_aside_when_the_engine_serving_it_restarted() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = now_ms();
        let daemon = Arc::new(Daemon { started_ms: Mutex::new(now - 60_000) });
        let recording = Recording::new(None);
        let rec = Recorded { rpc: daemon.clone(), recorder: recording.of("w", Some(root.to_path_buf())) };
        record(root, "s1", now - 120_000, 10);
        rec.call(translate::SESSION_RESUME, json!({"session_id": "s1"})).await.unwrap();
        assert_eq!(runs_of(root, "s1"), [(now - 120_000).to_string()], "begun by the engine before this one");

        // This daemon records, and is asked again (the hub reads the permission mode by resuming).
        record(root, "s1", now - 30_000, 10);
        rec.call(translate::SESSION_RESUME, json!({"session_id": "s1"})).await.unwrap();
        assert_eq!(runs_of(root, "s1").len(), 1);

        // The daemon restarts and the link takes a connection to the new one; the product goes on.
        *lock(&daemon.started_ms) = now;
        rec.recorder.configured.forget();
        rec.call(translate::SESSION_RESUME, json!({"session_id": "s1"})).await.unwrap();
        assert_eq!(runs_of(root, "s1"), [(now - 120_000).to_string(), (now - 30_000).to_string()]);
        assert!(!root.join("s1").exists());

        // The new daemon records; a product process new to the session finds the daemon's own run.
        record(root, "s1", now + 5, 10);
        let next = Recorded { rpc: daemon.clone(), recorder: Recording::new(None).of("w", Some(root.to_path_buf())) };
        next.call(translate::SESSION_RESUME, json!({"session_id": "s1"})).await.unwrap();
        assert!(root.join("s1/calls.jsonl").is_file(), "the run the engine now serving began stays");
        assert_eq!(runs_of(root, "s1").len(), 2);
    }

    /// Past the number of runs kept, the oldest go; the keep is per session.
    #[tokio::test]
    async fn runs_past_the_number_kept_are_removed_oldest_first() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let recording = Recording::new(None);
        recording.set_retention(2, u64::MAX);
        for start in [1u64, 2, 3] {
            record(root, "s1", start * 1000, 10);
            let rec = Recorded { rpc: engine(json!({})), recorder: recording.of("w", Some(root.to_path_buf())) };
            // The same `Recording` has seen s1: forget it as a new process would.
            lock(&recording.seen).clear();
            rec.call(translate::SESSION_RESUME, json!({"session_id": "s1"})).await.unwrap();
        }
        assert_eq!(runs_of(root, "s1"), ["2000", "3000"]);
        record(root, "s2", 9_000, 10);
        lock(&recording.seen).clear();
        rec_in(root, &recording).call(translate::SESSION_RESUME, json!({"session_id": "s2"})).await.unwrap();
        assert_eq!(runs_of(root, "s2"), ["9000"]);
        assert_eq!(runs_of(root, "s1"), ["2000", "3000"], "another session's run is not counted");
    }

    /// Past the bytes the root may hold, the oldest earlier run of any session goes.
    #[tokio::test]
    async fn runs_past_the_byte_limit_are_removed_oldest_first() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        record(root, "a", 1_000, 4000);
        record(root, "b", 2_000, 4000);
        record(root, "c", 3_000, 4000);
        let recording = Recording::new(None);
        recording.set_retention(5, 9_000);
        for s in ["a", "b", "c"] {
            rec_in(root, &recording).call(translate::SESSION_RESUME, json!({"session_id": s})).await.unwrap();
        }
        // Three runs of about 4.1 KB: the oldest went to get under 9 KB.
        assert!(runs_of(root, "a").is_empty(), "the oldest went");
        assert_eq!(runs_of(root, "b"), ["2000"]);
        assert_eq!(runs_of(root, "c"), ["3000"]);
    }

    /// Deleting a session deletes its earlier runs with it.
    #[tokio::test]
    async fn deleting_a_session_deletes_its_earlier_runs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        record(root, "s1", 1_000, 10);
        record(root, "s2", 1_000, 10);
        let recording = Recording::new(None);
        let rec = rec_in(root, &recording);
        rec.call(translate::SESSION_RESUME, json!({"session_id": "s1"})).await.unwrap();
        rec.call(translate::SESSION_RESUME, json!({"session_id": "s2"})).await.unwrap();
        record(root, "s1", 2_000, 10);
        rec.call(translate::SESSION_DELETE, json!({"session_id": "s1"})).await.unwrap();
        assert!(!root.join("s1").exists() && !root.join("s1.runs").exists());
        assert_eq!(runs_of(root, "s2"), ["1000"], "another session's runs stay");
    }

    /// A recording or an earlier-runs directory that is a link is not followed: not moved, not
    /// pruned through, removed alone.
    #[cfg(unix)]
    #[tokio::test]
    async fn earlier_runs_are_never_reached_through_a_link() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        record(&outside, "s1", 1_000, 10);
        std::fs::write(outside.join("keep"), "x").unwrap();
        let root = dir.path().join("rec");
        std::fs::create_dir_all(&root).unwrap();
        // The recording is a link: left where it is.
        symlink(outside.join("s1"), root.join("s1")).unwrap();
        let recording = Recording::new(None);
        rec_in(&root, &recording).call(translate::SESSION_RESUME, json!({"session_id": "s1"})).await.unwrap();
        assert!(outside.join("s1/calls.jsonl").is_file() && root.join("s1").symlink_metadata().is_ok());
        assert!(!root.join("s1.runs").exists());
        // A run that is a link is not counted, and not removed through when pruned or deleted.
        record(&root, "s2", 5_000, 10);
        std::fs::create_dir_all(root.join("s2.runs")).unwrap();
        symlink(&outside, root.join("s2.runs/1")).unwrap();
        let recording = Recording::new(None);
        recording.set_retention(1, u64::MAX);
        rec_in(&root, &recording).call(translate::SESSION_RESUME, json!({"session_id": "s2"})).await.unwrap();
        assert_eq!(runs_of(&root, "s2"), ["1", "5000"], "the link is not a run");
        // The earlier-runs directory itself a link: nothing is moved into it; delete removes the link alone.
        record(&root, "s3", 7_000, 10);
        symlink(&outside, root.join("s3.runs")).unwrap();
        rec_in(&root, &Recording::new(None)).call(translate::SESSION_RESUME, json!({"session_id": "s3"})).await.unwrap();
        assert!(root.join("s3/calls.jsonl").is_file() && !outside.join("7000").exists());
        rec_in(&root, &Recording::new(None)).call(translate::SESSION_DELETE, json!({"session_id": "s3"})).await.unwrap();
        assert!(root.join("s3.runs").symlink_metadata().is_err(), "the link itself is removed");
        assert!(outside.join("keep").exists() && outside.join("s1/calls.jsonl").is_file());
    }
}
