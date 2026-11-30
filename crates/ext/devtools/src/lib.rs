//! `devtools`: what whoever develops a product looks at while it runs — a session's frames as the
//! hub sends them, the engine's plugin functions and a call of one, each turn's and task's record
//! as it settles.
//!
//! A product links it and registers it with `AppBuilder::devtools`, which registers it only when
//! the profile says `[dev] devtools = true`: a release profile does not write that, and the
//! extension is not there at all — no methods, no space, no tap. Its space, `devtools`, reaches
//! across spaces (`cross_space`), so the interface lists every session to pick from.
//!
//! - `devtools.frames {instance?, session_id, after?, limit?, turn_id?}` — the session's frames,
//!   each `{n, at_ms, method, seq?, turn_id?, kind?, frame}`: the first read starts watching it
//!   (a tap, what the hub's buffer still holds first), and the last [`FRAMES_KEPT`] are kept; read
//!   on with `after`, the last `n` read. At most [`WATCHED_MAX`] sessions are watched; one more
//!   lets go of the one read longest ago. `devtools.unwatch` lets go of one, `devtools.watched`
//!   lists them.
//! - `devtools.functions {instance?, session_id?, cwd?}` — the engine's `engine.plugin.functions`.
//! - `devtools.call {instance?, function, input?, session_id?, cwd?, writes?, timeout_ms?}` — one
//!   call of a function through `engine.plugin.call` with the caller's input, as this extension
//!   (`engine.functions`); kept in the timeline. No session and no `cwd`: its own data directory.
//! - `devtools.session {instance?, session_id}` — what the engine says of the session itself
//!   (`engine.session.get`'s `scripts`, `health`, `usage`) and its tasks (`engine.inspect`).
//! - `devtools.turns {after?, limit?, session_id?}` — the hub's records (`sessions.observe`), the
//!   last [`RECORDS_KEPT`] kept, each `{n, at_ms, record}`; the topic `devtools.turns` pushes the
//!   newest [`PUSHED`] as each comes.
//! - `devtools.rerun {instance?, session_id, index, generation?, edits?, provider?, model?}` — one
//!   recorded call sent again through `engine.session.rerunCall` (`recordings.rerun`), its system
//!   blocks replaced or taken out and messages dropped as `edits` says; the engine's answer (the new
//!   response and how it differs from the recorded one) and how long it took. Kept in the
//!   timeline; the recording and the session are not changed.
//!
//! Everything is held in memory and goes with the process.

pub mod ring;
pub mod wire;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use harnix_ext::{
    caps, codes, Access, Call, Extension, ExtensionContext, FeedItem, Manifest, Registrar, Rpc, RpcError, SessionRef,
    SpaceDecl, Tap, TapEvent, TurnFeed, MAIN_INSTANCE,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::ring::Ring;

/// The extension's id: its methods are `devtools.*`.
pub const ID: &str = "devtools";
/// Its space: one that reaches across every other.
pub const SPACE: &str = "devtools";
/// The frames kept of each session watched.
pub const FRAMES_KEPT: usize = 2000;
/// And the most they hold, written: a frame can carry a whole tool result, so the count alone is
/// no bound on memory. The oldest go first.
pub const FRAME_BYTES_KEPT: usize = 32 * 1024 * 1024;
/// The sessions watched at once.
pub const WATCHED_MAX: usize = 8;
/// The turn and task records kept.
pub const RECORDS_KEPT: usize = 500;
/// The records the topic pushes each time.
pub const PUSHED: usize = 50;
/// What one read gives unless it says: items, and bytes about.
const READ_LIMIT: usize = 200;
const READ_MAX: usize = 2000;
const READ_BYTES: usize = 4 * 1024 * 1024;

/// What it is granted, and all it needs: a session's inside read (its tasks), the plugins'
/// functions called, the hub's records fed, a recorded call sent again.
pub const GRANTS: [harnix_ext::Capability; 4] = [caps::ENGINE_INSPECT, caps::ENGINE_FUNCTIONS, caps::SESSIONS_OBSERVE, caps::RECORDINGS_RERUN];

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// A session named by a call: `main` unless it says.
#[derive(Debug, Deserialize)]
struct Target {
    #[serde(default)]
    instance: Option<String>,
    session_id: String,
}

impl Target {
    fn session(&self) -> SessionRef {
        SessionRef::new(self.instance.as_deref().unwrap_or(MAIN_INSTANCE), &self.session_id)
    }
}

#[derive(Debug, Deserialize)]
struct FramesParams {
    #[serde(default)]
    instance: Option<String>,
    session_id: String,
    after: Option<u64>,
    limit: Option<usize>,
    turn_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct TurnsParams {
    after: Option<u64>,
    limit: Option<usize>,
    session_id: Option<String>,
}

/// `devtools.functions`: where the function table is read, at most one of the two.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FunctionsParams {
    instance: Option<String>,
    session_id: Option<String>,
    cwd: Option<String>,
    space: Option<String>,
}

/// `devtools.call`: one call of a plugin's function, as the engine takes it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallParams {
    #[serde(default)]
    pub instance: Option<String>,
    /// The function's call name, `<plugin>.<name>`.
    pub function: String,
    #[serde(default)]
    pub input: Value,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub writes: bool,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub space: Option<String>,
}

impl CallParams {
    /// The params of `engine.plugin.call`: the caller's function, input and target, its own
    /// `writes`; never permission rules of its own — what the session's or the engine's rules
    /// deny stays denied. With neither a session nor a directory, `fallback_cwd`.
    pub fn engine_params(&self, fallback_cwd: &std::path::Path) -> Rpc<Value> {
        if !self.function.contains('.') {
            return Err(RpcError::invalid_params("`function` is a call name, `<plugin>.<name>`"));
        }
        let mut params = json!({"function": self.function, "input": self.input, "writes": self.writes});
        if let Some(instance) = &self.instance {
            params["instance"] = json!(instance);
        }
        match (&self.session_id, &self.cwd) {
            (Some(_), Some(_)) => return Err(RpcError::invalid_params("a session or a `cwd`, not both")),
            (Some(session), None) => params["session_id"] = json!(session),
            (None, Some(cwd)) => {
                if !std::path::Path::new(cwd).is_absolute() {
                    return Err(RpcError::invalid_params("`cwd` is an absolute path"));
                }
                params["cwd"] = json!(cwd);
            }
            (None, None) => params["cwd"] = json!(fallback_cwd.display().to_string()),
        }
        if let Some(ms) = self.timeout_ms {
            params["timeout_ms"] = json!(ms);
        }
        Ok(params)
    }
}

/// `devtools.rerun`: a recorded call, by the session whose recording it is in, and what to change.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RerunParams {
    #[serde(default)]
    pub instance: Option<String>,
    pub session_id: String,
    /// The call's place in the recording, as `observability.trace` gives it.
    pub index: u64,
    /// The recording's generation the call was read from: a recording written over since is refused.
    #[serde(default)]
    pub generation: Option<u64>,
    /// `{system?: [{index | source, text | null}], drop_messages?: [n]}`, the engine's to check.
    #[serde(default)]
    pub edits: Option<Value>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub space: Option<String>,
}

impl RerunParams {
    /// The params of `engine.session.rerunCall`: what the caller gave, an empty provider or model
    /// left out (the recorded one), and `edits` only when it is an object.
    pub fn engine_params(&self) -> Rpc<Value> {
        let mut params = json!({"session_id": self.session_id, "index": self.index});
        if let Some(instance) = &self.instance {
            params["instance"] = json!(instance);
        }
        if let Some(generation) = self.generation {
            params["generation"] = json!(generation);
        }
        match &self.edits {
            None | Some(Value::Null) => {}
            Some(edits @ Value::Object(_)) => params["edits"] = edits.clone(),
            Some(_) => return Err(RpcError::invalid_params("`edits` is `{system?, drop_messages?}`")),
        }
        for (key, value) in [("provider", &self.provider), ("model", &self.model)] {
            if let Some(value) = value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
                params[key] = json!(value);
            }
        }
        Ok(params)
    }
}

/// One frame as kept: when it came, what it is, and the frame whole.
pub fn frame_entry(frame: Value, at_ms: u64) -> Value {
    let params = frame.get("params");
    let field = |key: &str| params.and_then(|p| p.get(key)).cloned();
    let mut entry = json!({
        "at_ms": at_ms,
        "method": frame.get("method").cloned().unwrap_or(Value::Null),
    });
    if let Some(seq) = field("seq").filter(Value::is_u64) {
        entry["seq"] = seq;
    }
    if let Some(turn) = field("turn_id").filter(|t| t.as_str().is_some_and(|s| !s.is_empty())) {
        entry["turn_id"] = turn;
    }
    if let Some(kind) = params.and_then(|p| p.get("event")).and_then(|e| e.get("kind")).filter(|k| k.is_string()) {
        entry["kind"] = kind.clone();
    }
    entry["frame"] = frame;
    entry
}

pub use harnix_ext::engine::session_parts;

/// A session watched: its frames, and the task that reads its tap.
struct Watch {
    session: SessionRef,
    since_ms: u64,
    frames: Arc<Mutex<Ring>>,
    /// The turns its frames named, in the order first heard.
    turns: Arc<Mutex<Vec<String>>>,
    /// How many times the tap fell behind and caught up.
    lagged: Arc<AtomicU64>,
    /// Read last, by a clock of reads: the one read longest ago goes first.
    read_at: u64,
    task: tokio::task::AbortHandle,
}

impl Watch {
    fn row(&self) -> wire::Watch {
        let frames = lock(&self.frames);
        wire::Watch {
            instance: self.session.instance.clone(),
            session_id: self.session.session_id.clone(),
            since_ms: self.since_ms,
            frames: frames.len() as u64,
            last: frames.last(),
            lagged: self.lagged.load(Ordering::Relaxed),
            ended: self.task.is_finished(),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the methods answer from.
struct State {
    watched: Mutex<Vec<Watch>>,
    reads: AtomicU64,
    records: Mutex<Ring>,
    /// Records the feed lost since the process started.
    dropped: AtomicU64,
}

impl State {
    fn new() -> Self {
        Self { watched: Mutex::new(Vec::new()), reads: AtomicU64::new(0), records: Mutex::new(Ring::new(RECORDS_KEPT)), dropped: AtomicU64::new(0) }
    }

    /// The session's watch, started when there is none: what it shares with its reader.
    async fn watch(&self, cx: &ExtensionContext, session: &SessionRef) -> Rpc<(Arc<Mutex<Ring>>, Arc<Mutex<Vec<String>>>, wire::Watch)> {
        let read_at = self.reads.fetch_add(1, Ordering::Relaxed);
        {
            let mut watched = lock(&self.watched);
            watched.retain(|w| !w.task.is_finished() || w.session != *session);
            if let Some(w) = watched.iter_mut().find(|w| w.session == *session) {
                w.read_at = read_at;
                return Ok((w.frames.clone(), w.turns.clone(), w.row()));
            }
        }
        let tap = cx.sessions().tap(session).await?;
        let frames = Arc::new(Mutex::new(Ring::new(FRAMES_KEPT).with_byte_cap(FRAME_BYTES_KEPT)));
        let turns = Arc::new(Mutex::new(Vec::new()));
        let lagged = Arc::new(AtomicU64::new(0));
        let task = tokio::spawn(read_tap(tap, frames.clone(), turns.clone(), lagged.clone())).abort_handle();
        let watch = Watch { session: session.clone(), since_ms: now_ms(), frames: frames.clone(), turns: turns.clone(), lagged, read_at, task };
        let row = watch.row();
        let mut watched = lock(&self.watched);
        // Two first reads at once: the one that came second keeps its own and lets the other go.
        if let Some(i) = watched.iter().position(|w| w.session == *session) {
            watched.remove(i).task.abort();
        }
        if watched.len() >= WATCHED_MAX {
            if let Some(oldest) = watched.iter().enumerate().min_by_key(|(_, w)| w.read_at).map(|(i, _)| i) {
                let gone = watched.remove(oldest);
                gone.task.abort();
                tracing::info!(session = %gone.session.session_id, "stopped watching the session read longest ago");
            }
        }
        watched.push(watch);
        Ok((frames, turns, row))
    }

    fn unwatch(&self, session: &SessionRef) -> bool {
        let mut watched = lock(&self.watched);
        let before = watched.len();
        watched.retain(|w| {
            let keep = w.session != *session;
            if !keep {
                w.task.abort();
            }
            keep
        });
        before != watched.len()
    }

    fn stop(&self) {
        for w in lock(&self.watched).drain(..) {
            w.task.abort();
        }
    }

    /// The newest records, as the topic pushes them.
    fn pushed(&self) -> Value {
        let read = lock(&self.records).read(None, PUSHED, READ_BYTES, |_| true);
        json!(wire::RecordsPushed { records: read.items, next: read.next, dropped: self.dropped.load(Ordering::Relaxed) })
    }
}

/// Every frame of the tap kept; a gap caught up from the hub's buffer, settlements in place.
async fn read_tap(mut tap: Tap, frames: Arc<Mutex<Ring>>, turns: Arc<Mutex<Vec<String>>>, lagged: Arc<AtomicU64>) {
    while let Some(event) = tap.next().await {
        match event {
            TapEvent::Frame(frame) => {
                let entry = frame_entry(frame, now_ms());
                if let Some(turn) = entry.get("turn_id").and_then(Value::as_str) {
                    let mut turns = lock(&turns);
                    if !turns.iter().any(|t| t == turn) {
                        turns.push(turn.to_string());
                        // As many turns as frames could name; the oldest go first.
                        if turns.len() > FRAMES_KEPT {
                            turns.remove(0);
                        }
                    }
                }
                lock(&frames).push(entry);
            }
            TapEvent::Lagged { last_seq } => {
                lagged.fetch_add(1, Ordering::Relaxed);
                lock(&frames).push(json!({"at_ms": now_ms(), "method": "devtools.lagged", "last_seq": last_seq}));
                if let Err(e) = tap.catch_up_settled().await {
                    tracing::warn!(error = %e.message, "a watched session's tap did not catch up");
                }
            }
            _ => {}
        }
    }
}

/// Every record the feed gives, kept and pushed; what it lost, counted.
async fn read_feed(cx: ExtensionContext, mut feed: TurnFeed, state: Arc<State>) {
    while let Some(item) = feed.recv().await {
        match item {
            FeedItem::Record(record) => {
                let value = serde_json::to_value(&*record).unwrap_or(Value::Null);
                lock(&state.records).push(json!({"at_ms": now_ms(), "record": value}));
            }
            FeedItem::Dropped(n) => {
                state.dropped.fetch_add(n, Ordering::Relaxed);
            }
            _ => continue,
        }
        if let Err(e) = cx.topics().publish("turns", Value::Null, state.pushed()).await {
            tracing::debug!(error = %e.message, "the turn records not pushed");
        }
    }
}

fn limit_of(limit: Option<usize>) -> usize {
    limit.unwrap_or(READ_LIMIT).clamp(1, READ_MAX)
}

fn internal(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(codes::INTERNAL_ERROR, e.to_string())
}

/// `instance` and `session_id` as an engine call's params.
fn engine_target(target: &Target) -> Value {
    let session = target.session();
    json!({"instance": session.instance, "session_id": session.session_id})
}

/// The `devtools` extension.
#[derive(Default)]
pub struct Devtools {
    tasks: Mutex<Vec<tokio::task::AbortHandle>>,
    state: Mutex<Option<Arc<State>>>,
}

impl Devtools {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait::async_trait]
impl Extension for Devtools {
    type Config = ();

    fn manifest(&self) -> Manifest {
        Manifest::new(ID, env!("CARGO_PKG_VERSION"))
            .title("Devtools")
            .disclosure(
                "开发工具，只在 profile 写了 [dev] devtools = true 时有：看任何会话的原始帧（说了什么都在里面）、\
                 列 Agix 插件的函数并以它的名义调一次、看每一轮与每件任务的记录；都只在内存里，进程停了就没了",
            )
            .requires(GRANTS)
    }

    fn register(&self, r: &mut Registrar<'_, ()>) {
        let device = Access::device;
        r.space(SpaceDecl::new(SPACE).cross_space());
        r.topic("turns").access(device());
        r.method("frames")
            .access(device())
            .describe("a session's frames as the hub sends them, watched from the first read on: {instance?, session_id, after?, limit?, turn_id?}; read on with `after`, the last `n` read")
            .handler(|call: Call, p: FramesParams| async move {
                let state = call.state::<State>()?;
                let target = Target { instance: p.instance, session_id: p.session_id };
                let (frames, turns, watch) = state.watch(call.ext(), &target.session()).await?;
                let turn = p.turn_id.filter(|t| !t.is_empty());
                let read = lock(&frames).read(p.after, limit_of(p.limit), READ_BYTES, |entry| {
                    turn.as_deref().is_none_or(|t| entry.get("turn_id").and_then(Value::as_str) == Some(t))
                });
                let turns = lock(&turns).clone();
                Ok(json!(wire::FramesRead { frames: read.items, next: read.next, skipped: read.skipped, more: read.more, turns, watch }))
            });
        r.method("unwatch")
            .access(device())
            .describe("stop watching a session and forget its frames: {instance?, session_id}")
            .handler(|call: Call, p: Target| async move {
                let state = call.state::<State>()?;
                Ok(json!(wire::Unwatched { unwatched: state.unwatch(&p.session()) }))
            });
        r.method("watched")
            .access(device())
            .describe("the sessions watched, each with how many frames are kept and since when")
            .handler(|call: Call, _: Value| async move {
                let state = call.state::<State>()?;
                let watched = lock(&state.watched).iter().map(Watch::row).collect();
                Ok(json!(wire::WatchedRead { watched, max: WATCHED_MAX, kept: FRAMES_KEPT }))
            });
        r.method("functions")
            .access(device())
            .describe("the engine's plugin functions: {instance?, session_id?, cwd?}, the engine's engine.plugin.functions")
            .handler(|call: Call, p: FunctionsParams| async move {
                let mut params = json!({});
                if let Some(instance) = p.instance {
                    params["instance"] = json!(instance);
                }
                match (p.session_id, p.cwd) {
                    (Some(_), Some(_)) => return Err(RpcError::invalid_params("a session or a `cwd`, not both")),
                    (Some(session), None) => params["session_id"] = json!(session),
                    (None, Some(cwd)) => params["cwd"] = json!(cwd),
                    (None, None) => {}
                }
                let _ = p.space;
                call.call("engine.plugin.functions", params).await
            });
        r.method("call")
            .access(device())
            .consequential()
            .describe("call a plugin function once with this input, through engine.plugin.call as this extension: {instance?, function, input?, session_id?, cwd?, writes?, timeout_ms?}; the engine's answer and how long it took")
            .handler(|call: Call, p: CallParams| async move {
                let dir = call.ext().data_dir().to_path_buf();
                let params = p.engine_params(&dir)?;
                if p.session_id.is_none() && p.cwd.is_none() {
                    std::fs::create_dir_all(&dir).map_err(internal)?;
                }
                let started = std::time::Instant::now();
                let answer = call.call("engine.plugin.call", params.clone()).await;
                let ms = started.elapsed().as_millis() as u64;
                Ok(match answer {
                    Ok(answer) => json!({"answer": answer, "ms": ms, "sent": params}),
                    Err(e) => json!({"refused": {"code": e.code, "message": e.message, "data": e.data}, "ms": ms, "sent": params}),
                })
            });
        r.method("session")
            .access(device())
            .describe("what the engine says of a session itself — its scripts, its plugins' health, what it has spent — and its tasks: {instance?, session_id}")
            .handler(|call: Call, p: Target| async move {
                let target = engine_target(&p);
                let info = call.call("engine.session.get", target.clone()).await?;
                let mut parts = session_parts(&info);
                match call.call("engine.session.tasks", target).await {
                    Ok(tasks) => parts["tasks"] = tasks.get("tasks").cloned().unwrap_or(tasks),
                    Err(e) => parts["tasks_error"] = json!(e.message),
                }
                Ok(parts)
            });
        r.method("rerun")
            .access(device())
            .consequential()
            .describe("send a recorded call again to a real provider through engine.session.rerunCall as this extension, its system blocks or messages edited: {instance?, session_id, index, generation?, edits?, provider?, model?}; the new response, how it differs from the recorded one, and how long it took")
            .handler(|call: Call, p: RerunParams| async move {
                let params = p.engine_params()?;
                let started = std::time::Instant::now();
                let answer = call.call("engine.session.rerunCall", params).await?;
                Ok(json!({"answer": answer, "ms": started.elapsed().as_millis() as u64}))
            });
        r.method("turns")
            .access(device())
            .describe("the hub's records of turns and tasks as they settled: {after?, limit?, session_id?}; read on with `after`, the last `n` read")
            .handler(|call: Call, p: TurnsParams| async move {
                let state = call.state::<State>()?;
                let session = p.session_id.filter(|s| !s.is_empty());
                let read = lock(&state.records).read(p.after, limit_of(p.limit), READ_BYTES, |entry| {
                    session.as_deref().is_none_or(|s| entry["record"].get("session_id").and_then(Value::as_str) == Some(s))
                });
                Ok(json!(wire::RecordsRead {
                    records: read.items,
                    next: read.next,
                    skipped: read.skipped,
                    more: read.more,
                    dropped: state.dropped.load(Ordering::Relaxed),
                }))
            });
    }

    async fn start(&self, cx: ExtensionContext) -> anyhow::Result<()> {
        let feed = cx.turns().map_err(|e| anyhow::anyhow!("{}", e.message))?;
        let state = Arc::new(State::new());
        cx.provide_arc(state.clone());
        cx.topics().publish("turns", Value::Null, state.pushed()).await.map_err(|e| anyhow::anyhow!("{}", e.message))?;
        let task = tokio::spawn(read_feed(cx, feed, state.clone()));
        lock(&self.tasks).push(task.abort_handle());
        *lock(&self.state) = Some(state);
        Ok(())
    }

    async fn stop(&self) {
        for task in lock(&self.tasks).drain(..) {
            task.abort();
        }
        if let Some(state) = lock(&self.state).take() {
            state.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_requires_what_it_is_granted_and_reaches_across_spaces() {
        let ext = Devtools::new();
        assert_eq!(ext.manifest().required(), GRANTS);
        assert_eq!(GRANTS, [caps::ENGINE_INSPECT, caps::ENGINE_FUNCTIONS, caps::SESSIONS_OBSERVE, caps::RECORDINGS_RERUN]);
    }

    #[test]
    fn a_rerun_goes_to_the_engine_as_the_caller_wrote_it() {
        let p: RerunParams = serde_json::from_value(json!({"session_id": "S", "index": 3})).unwrap();
        assert_eq!(p.engine_params().unwrap(), json!({"session_id": "S", "index": 3}));
        let edits = json!({"system": [{"index": 1, "text": "shorter"}, {"source": "memory.session", "text": null}], "drop_messages": [0]});
        let p: RerunParams = serde_json::from_value(json!({
            "instance": "side", "session_id": "S", "index": 0, "generation": 17, "edits": edits, "provider": " anthropic ", "model": "", "space": "devtools"
        }))
        .unwrap();
        assert_eq!(
            p.engine_params().unwrap(),
            json!({"session_id": "S", "index": 0, "instance": "side", "generation": 17, "edits": edits, "provider": "anthropic"}),
            "an empty model is the recorded one; the space is not the engine's"
        );
        let refused = |v: Value| serde_json::from_value::<RerunParams>(v).map_err(|e| e.to_string()).and_then(|p| p.engine_params().map_err(|e| e.message));
        assert!(refused(json!({"session_id": "S", "index": 0, "edits": [1]})).unwrap_err().contains("edits"));
        assert!(refused(json!({"session_id": "S"})).is_err(), "a call names its index");
        assert!(refused(json!({"session_id": "S", "index": 0, "max_tokens": 9})).is_err(), "nothing the engine does not take");
    }

    #[test]
    fn a_frame_is_kept_with_what_it_is() {
        let frame = json!({"method": "harnix.event", "params": {"instance": "main", "session_id": "s", "seq": 7, "turn_id": "t1", "event": {"kind": "text_delta", "text": "hi"}}});
        let entry = frame_entry(frame.clone(), 42);
        assert_eq!(entry["at_ms"], 42);
        assert_eq!((entry["method"].as_str(), entry["seq"].as_u64(), entry["turn_id"].as_str(), entry["kind"].as_str()), (Some("harnix.event"), Some(7), Some("t1"), Some("text_delta")));
        assert_eq!(entry["frame"], frame);
        // A settlement has its turn and no seq; a queue frame neither.
        let settled = frame_entry(json!({"method": "harnix.turn_settled", "params": {"turn_id": "t1", "result": {}}}), 1);
        assert_eq!((settled.get("seq"), settled["turn_id"].as_str()), (None, Some("t1")));
        let queue = frame_entry(json!({"method": "harnix.queue", "params": {"turn_id": "", "items": []}}), 1);
        assert_eq!((queue.get("turn_id"), queue.get("kind")), (None, None));
    }

    #[test]
    fn a_call_goes_to_the_engine_as_the_caller_wrote_it_and_nothing_more() {
        let dir = std::path::Path::new("/data/devtools");
        let p: CallParams = serde_json::from_value(json!({"function": "xflow.check", "input": {"change": "c1"}, "session_id": "S"})).unwrap();
        assert_eq!(p.engine_params(dir).unwrap(), json!({"function": "xflow.check", "input": {"change": "c1"}, "writes": false, "session_id": "S"}));
        let p: CallParams = serde_json::from_value(json!({"function": "xflow.check", "instance": "side", "writes": true, "timeout_ms": 5000})).unwrap();
        assert_eq!(
            p.engine_params(dir).unwrap(),
            json!({"function": "xflow.check", "input": null, "writes": true, "instance": "side", "cwd": "/data/devtools", "timeout_ms": 5000})
        );
        let refused = |v: Value| serde_json::from_value::<CallParams>(v).map_err(|e| e.to_string()).and_then(|p| p.engine_params(dir).map_err(|e| e.message));
        assert!(refused(json!({"function": "check"})).unwrap_err().contains("<plugin>.<name>"));
        assert!(refused(json!({"function": "a.b", "session_id": "S", "cwd": "/p"})).unwrap_err().contains("not both"));
        assert!(refused(json!({"function": "a.b", "cwd": "rel"})).unwrap_err().contains("absolute"));
        assert!(refused(json!({"function": "a.b", "permission_rules": []})).is_err(), "no rules of the caller's");
    }

    #[test]
    fn the_session_parts_are_the_engines_when_it_gave_them() {
        let info = json!({"session_id": "S", "scripts": {"calls": 2}, "health": {"status": "ok"}, "usage": {"input_tokens": 3}, "context": {"tokens": 9}, "name": null});
        assert_eq!(session_parts(&info), json!({"scripts": {"calls": 2}, "health": {"status": "ok"}, "usage": {"input_tokens": 3}}));
        assert_eq!(session_parts(&json!({"scripts": null})), json!({}));
    }

    fn keys(v: &Value) -> Vec<String> {
        let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
        k.sort_unstable();
        k
    }

    #[test]
    fn the_answers_carry_exactly_the_fields_the_declared_types_do() {
        // A frame with every optional field, as the ring numbers it.
        let frame = json!({"method": "harnix.event", "params": {"seq": 7, "turn_id": "t1", "event": {"kind": "text_delta"}}});
        let mut ring = Ring::new(4);
        ring.push(frame_entry(frame, 5));
        let read = ring.read(None, 10, READ_BYTES, |_| true);
        let declared = wire::FrameEntry {
            n: 1,
            at_ms: 5,
            method: "m".into(),
            seq: Some(1),
            turn_id: Some("t".into()),
            kind: Some("k".into()),
            last_seq: Some(1),
            frame: Some(json!({})),
        };
        let mut built = keys(&read.items[0]);
        let mut said = keys(&json!(declared));
        // `last_seq` belongs to the lag marker alone.
        said.retain(|k| k != "last_seq");
        built.sort_unstable();
        assert_eq!(built, said);
        let lag = json!({"at_ms": 1, "method": "devtools.lagged", "last_seq": 3});
        let mut ring = Ring::new(4);
        ring.push(lag);
        assert_eq!(keys(&ring.read(None, 10, READ_BYTES, |_| true).items[0]), ["at_ms", "last_seq", "method", "n"]);

        let watch = wire::Watch { instance: "main".into(), session_id: "s".into(), since_ms: 1, frames: 2, last: 2, lagged: 0, ended: false };
        assert_eq!(keys(&json!(watch)), ["ended", "frames", "instance", "lagged", "last", "session_id", "since_ms"]);
        let read = wire::FramesRead { frames: vec![], next: 0, skipped: 0, more: false, turns: vec![], watch };
        assert_eq!(keys(&json!(read)), ["frames", "more", "next", "skipped", "turns", "watch"]);

        let state = State::new();
        lock(&state.records).push(json!({"at_ms": 1, "record": {"record": "turn", "session_id": "a"}}));
        let pushed = state.pushed();
        assert_eq!(keys(&pushed), ["dropped", "next", "records"]);
        assert_eq!(keys(&pushed["records"][0]), ["at_ms", "n", "record"]);
    }

    #[tokio::test]
    async fn the_records_are_kept_and_the_newest_pushed() {
        let state = State::new();
        for i in 0..(PUSHED + 5) {
            lock(&state.records).push(json!({"at_ms": i, "record": {"record": "turn", "session_id": if i % 2 == 0 { "a" } else { "b" }}}));
        }
        state.dropped.fetch_add(3, Ordering::Relaxed);
        let pushed = state.pushed();
        assert_eq!(pushed["records"].as_array().unwrap().len(), PUSHED);
        assert_eq!((pushed["next"].as_u64(), pushed["dropped"].as_u64()), (Some((PUSHED + 5) as u64), Some(3)));
        assert_eq!(pushed["records"][0]["n"], 6, "the newest, oldest first");
        assert!(!state.unwatch(&SessionRef::new("main", "nobody")));
    }
}
