//! An Agix daemon in another process, behind [`EngineLink`] (concept §3.1.1).
//!
//! Newline-delimited JSON-RPC over a stream: a unix socket, loopback TCP with the daemon's token,
//! or any stream handed in — an inherited descriptor, say. The link takes a connection, checks
//! that the daemon speaks this build's protocol, subscribes to its events, and reads; whoever
//! gave it the connection decides what happens when it is lost. A spawned daemon's link is kept
//! connected, and its daemon running, by the instance layer; this one only speaks to it.
//!
//! A lost connection is not a lost instance. The link goes `Degraded` while it waits for the next
//! one, and once it has one writes [`EngineEvent::Reconnected`] into the event stream, so the hub
//! knows every subscription it had is gone and resyncs. Turns on the far side keep running
//! meanwhile (Agix §5.6).
//!
//! What the link offers the daemon — its tools, hooks and gates ([`HostSide`]) — is registered on
//! each connection it takes before it says it is ready, and the hub hears of a reconnection only
//! once the link is ready: they are back, and its calls are taken. The daemon's calls of them are
//! answered by the link, never handed to the hub.
//!
//! The daemon trusts an authenticated connection completely and has no per-method authorization
//! (Agix §5.1), so a daemon serves one Harnix: whoever hands this link a stream has made sure
//! nobody else holds one.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use harnix_contract::sync::lock;
use harnix_contract::{codes, RpcError};
use harnix_engine_link::link::{EngineControl, EngineIdentity, EngineLink, EventReceiver, InstanceCarrier, LinkStatus, EVENT_CAPACITY};
use harnix_engine_link::ops::EngineOps;
use harnix_engine_link::{EngineEvent, SceneLayers};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot, watch, Mutex};
use tokio_util::sync::CancellationToken;

use crate::activity::Activity;
use crate::gate::{waking, WakeGate};
use crate::host::{HostSide, Wired};
use crate::replay_link::RootCache;
use crate::translate::{self, AgixOps, Rpc};

/// Where a daemon listens.
#[derive(Debug, Clone)]
pub enum Endpoint {
    Unix(PathBuf),
    /// Loopback TCP. The token is the daemon's `AGIX_DAEMON_TOKEN`, held by Harnix and never given
    /// to a client.
    Tcp { addr: String, token: String },
}

impl Endpoint {
    /// Whether something listens there yet.
    pub async fn listening(&self) -> bool {
        match self {
            Endpoint::Unix(path) => tokio::net::UnixStream::connect(path).await.is_ok(),
            Endpoint::Tcp { addr, .. } => tokio::net::TcpStream::connect(addr).await.is_ok(),
        }
    }

    /// What a connection to it presents first, when anything.
    pub fn token(&self) -> Option<&str> {
        match self {
            Endpoint::Unix(_) => None,
            Endpoint::Tcp { token, .. } => Some(token),
        }
    }
}

type Reader = Box<dyn AsyncRead + Send + Unpin>;
type Writer = Box<dyn AsyncWrite + Send + Unpin>;

/// One connection to a daemon: the two halves of a stream.
pub struct Connection {
    reader: Reader,
    writer: Writer,
}

impl Connection {
    pub fn new(reader: impl AsyncRead + Send + Unpin + 'static, writer: impl AsyncWrite + Send + Unpin + 'static) -> Self {
        Self { reader: Box::new(reader), writer: Box::new(writer) }
    }

    /// A stream somebody already opened: a unix socket, say, or one end of an inherited pair.
    pub fn unix(stream: tokio::net::UnixStream) -> Self {
        let (r, w) = stream.into_split();
        Self::new(r, w)
    }

    /// Open one to `endpoint`.
    pub async fn open(endpoint: &Endpoint) -> std::io::Result<Self> {
        Ok(match endpoint {
            Endpoint::Unix(path) => Self::unix(tokio::net::UnixStream::connect(path).await?),
            Endpoint::Tcp { addr, .. } => {
                let (r, w) = tokio::net::TcpStream::connect(addr).await?.into_split();
                Self::new(r, w)
            }
        })
    }
}

/// Why a connection was not taken.
#[derive(Debug)]
pub enum Refusal {
    /// Trying again cannot help: wrong protocol, wrong token.
    Fatal(String),
    Retry(String),
}

/// A connection the link has taken: done once [`Taken::lost`] returns.
pub struct Taken {
    lost: CancellationToken,
    reading: tokio::task::JoinHandle<()>,
}

impl Taken {
    /// Return once the connection has closed.
    pub async fn lost(&self) {
        self.lost.cancelled().await
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        self.reading.abort();
    }
}

/// How long a call waits for its reply before the link stops waiting. Generous: an ordinary call
/// answers in milliseconds and the slowest (an install that fetches a package) in seconds, so a
/// call past this is a daemon that stopped answering or a reader stuck behind a hub that stopped
/// reading — and from here the two look the same. Either way the caller is told the deadline passed
/// rather than left waiting for good. A turn is the exception ([`LASTS_A_TURN`]), and
/// a call that carries its own time limit — a command run in the sandbox, a plugin's function, an
/// MCP tool — is waited for as long as it may run (`translate::own_deadline`).
const CALL_TIMEOUT: Duration = Duration::from_secs(300);
/// Calls that last as long as the turn they run: no link-level timeout. A turn that ends is
/// reported on the event stream too, and a link that is lost drains them with the rest.
const LASTS_A_TURN: &[&str] = &[translate::SESSION_RUN_TURN];
/// Calls that may build a session, which takes the tools the connection declared then: a change
/// a provider made just before is declared first (`HostSide::catch_up`).
/// A sub-agent the host starts builds a session too, so it is among them.
const MAKES_A_SESSION: &[&str] =
    &[translate::SESSION_CREATE, translate::SESSION_FORK, translate::SESSION_RESUME, translate::SESSION_RUN_TURN, SESSION_START_AGENT];
const SESSION_START_AGENT: &str = "session.startAgent";
/// How long the calls that open a connection (auth, ping, subscribe, registering what the link
/// offers) wait each: a daemon that took the connection and does not answer is retried soon.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);

/// How long a call waits: the handshake's calls their own short limit, the rest the link's, or
/// the call's own when it is longer.
fn call_wait(call_timeout: Duration, own: Option<Duration>, ready: bool) -> Duration {
    if !ready {
        return HANDSHAKE_TIMEOUT.min(call_timeout);
    }
    own.map_or(call_timeout, |own| own.max(call_timeout))
}

type Pending = HashMap<u64, oneshot::Sender<Result<Value, RpcError>>>;

pub struct DaemonLink {
    wire: Arc<Wire>,
    ops: AgixOps,
    gate: Option<Arc<dyn WakeGate>>,
    events_rx: StdMutex<Option<EventReceiver>>,
}

/// The connection's state, shared with the calls made on it.
struct Wire {
    carrier: InstanceCarrier,
    /// For the log: where the daemon is.
    label: String,
    writer: Mutex<Option<Writer>>,
    pending: StdMutex<Pending>,
    next_id: AtomicU64,
    events_tx: mpsc::Sender<EngineEvent>,
    status: watch::Sender<LinkStatus>,
    identity: StdMutex<EngineIdentity>,
    cancel: CancellationToken,
    call_timeout: Duration,
    /// A connection was taken before: the next one is a reconnection.
    connected_before: AtomicBool,
    /// What it offers on every connection it takes.
    host: Arc<HostSide>,
    /// What frames said of each session since this link was made: when its readers must ask again.
    activity: Arc<Activity>,
    /// Where the engine records, as it said when asked: forgotten when its settings are reloaded
    /// and when a connection is taken, the two times it can have changed unannounced.
    recorder_root: Arc<RootCache>,
    /// The servers the engine announced as failed on this connection: what `mcp.status` need not
    /// announce again.
    mcp_announced: StdMutex<HashSet<String>>,
}

impl DaemonLink {
    /// A link that is `Starting` until it is given its first connection ([`DaemonLink::take`]).
    /// `label` says where the daemon is, for the log.
    pub fn new(carrier: InstanceCarrier, label: impl Into<String>) -> Arc<Self> {
        Self::with_host(carrier, label, HostSide::none())
    }

    /// [`DaemonLink::new`], offering what `host` offers on every connection it takes.
    pub fn with_host(carrier: InstanceCarrier, label: impl Into<String>, host: Arc<HostSide>) -> Arc<Self> {
        Self::build(carrier, label.into(), CALL_TIMEOUT, None, host)
    }

    /// [`DaemonLink::new`], waiting `call_timeout` for a reply before calling the instance
    /// unavailable.
    pub fn with_call_timeout(carrier: InstanceCarrier, label: impl Into<String>, call_timeout: Duration) -> Arc<Self> {
        Self::build(carrier, label.into(), call_timeout, None, HostSide::none())
    }

    /// [`DaemonLink::new`] for a daemon that may be let go while idle: `gate` wakes it before a
    /// call that needs it, and keeps its session list for while it sleeps.
    pub fn gated(carrier: InstanceCarrier, label: impl Into<String>, gate: Arc<dyn WakeGate>) -> Arc<Self> {
        Self::build(carrier, label.into(), CALL_TIMEOUT, Some(gate), HostSide::none())
    }

    fn build(
        carrier: InstanceCarrier,
        label: String,
        call_timeout: Duration,
        gate: Option<Arc<dyn WakeGate>>,
        host: Arc<HostSide>,
    ) -> Arc<Self> {
        let (events_tx, events_rx) = mpsc::channel(EVENT_CAPACITY);
        let (status, _) = watch::channel(LinkStatus::Starting);
        let wire = Arc::new(Wire {
            carrier,
            label,
            writer: Mutex::new(None),
            pending: StdMutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            events_tx,
            status,
            identity: StdMutex::new(EngineIdentity::default()),
            cancel: CancellationToken::new(),
            call_timeout,
            connected_before: AtomicBool::new(false),
            host,
            activity: Arc::default(),
            recorder_root: Arc::default(),
            mcp_announced: StdMutex::new(HashSet::new()),
        });
        let wired: Arc<dyn Wired> = wire.clone();
        wire.host.watch(Arc::downgrade(&wired));
        let ops = AgixOps(waking(wire.clone(), gate.clone()));
        Arc::new(Self { ops, gate, wire, events_rx: StdMutex::new(Some(events_rx)) })
    }


    /// What the link has seen of each session: for its readers.
    pub(crate) fn activity(&self) -> Arc<Activity> {
        self.wire.activity.clone()
    }

    /// Where the engine records, as far as it was asked: for the recorder that creates its sessions.
    pub(crate) fn recorder_root(&self) -> Arc<RootCache> {
        self.wire.recorder_root.clone()
    }

    /// What wakes it before a call, when it may be let go while idle ([`DaemonLink::gated`]).
    pub(crate) fn gate(&self) -> Option<Arc<dyn WakeGate>> {
        self.gate.clone()
    }

    /// Take a connection to the daemon: present `token` when there is one, check that it speaks
    /// this build's protocol, subscribe to its events, and start reading. The link is `Ready` once
    /// this returns `Ok`; a connection it refuses is closed again.
    pub async fn take(&self, connection: Connection, token: Option<&str>) -> Result<Taken, Refusal> {
        let Connection { reader, writer } = connection;
        // A connection still held is let go first: what waits on it is told now, not after the
        // link's timeout.
        if self.wire.writer.lock().await.is_some() {
            self.disconnect().await;
        }
        *self.wire.writer.lock().await = Some(writer);
        let lost = CancellationToken::new();
        lock(&self.wire.mcp_announced).clear();
        let reading = tokio::spawn(self.wire.clone().read(reader, lost.clone()));
        let taken = Taken { lost, reading };
        if let Err(refusal) = self.wire.handshake(token).await {
            self.disconnect().await;
            return Err(refusal);
        }
        if let Err(refusal) = self.wire.host.register(&*self.wire, true).await {
            self.disconnect().await;
            return Err(refusal);
        }
        self.wire.activity.connected();
        self.wire.recorder_root.forget();
        // Ready before the hub hears: what it does on hearing — asking after every session it
        // had — is calls, which a link that is not ready refuses.
        self.wire.status.send_replace(LinkStatus::Ready);
        if self.wire.connected_before.swap(true, Ordering::Relaxed) {
            let _ = self.wire.events_tx.send(EngineEvent::Reconnected).await;
        }
        tracing::info!(daemon = %self.wire.label, "daemon link ready");
        tokio::spawn(self.wire.clone().announce_mcp_failures());
        Ok(taken)
    }

    /// Let go of the connection: what is still waiting on a reply is told the instance is
    /// unavailable.
    pub async fn disconnect(&self) {
        self.wire.disconnect().await;
    }

    /// Lost, and being found again — unless the link is being shut down, whose `Down` stands.
    /// Checked under the status's own lock: `shutdown` cancels before it says `Down`, so a degrade
    /// that raced it either lands first and is overwritten, or sees the cancel.
    pub fn degrade(&self, reason: String) {
        let wire = &self.wire;
        wire.status.send_if_modified(|status| {
            if wire.cancel.is_cancelled() {
                return false;
            }
            let since_ms = match status {
                LinkStatus::Degraded { since_ms, .. } => *since_ms,
                _ => now_ms(),
            };
            *status = LinkStatus::Degraded { since_ms, reason };
            true
        });
    }

    /// Not coming back without someone changing something.
    pub fn down(&self, reason: String) {
        if self.wire.cancel.is_cancelled() {
            return;
        }
        tracing::error!(daemon = %self.wire.label, %reason, "daemon link down");
        self.wire.status.send_replace(LinkStatus::Down { reason });
    }

    /// Declare now what its providers offer, if any changed since the last registration, and
    /// return once the daemon has it: a session built on another connection to the daemon (an
    /// extension process's engine, which the product drives on its own) takes no `catch_up` of
    /// this link's. A link that is not ready declares everything when it next connects.
    pub async fn declare(&self) -> Result<(), RpcError> {
        if !self.wire.is_ready() {
            return Ok(());
        }
        self.wire.host.catch_up(&*self.wire).await;
        match self.wire.host.is_behind() {
            true => Err(RpcError::new(codes::INTERNAL_ERROR, "the engine did not take what the link offers")),
            false => Ok(()),
        }
    }

    /// Cancelled once the link is shut down: whoever keeps it connected stops then.
    pub fn stopping(&self) -> CancellationToken {
        self.wire.cancel.clone()
    }
}

impl DaemonLink {
    /// Its calls, for what wraps it ([`crate::ReplayLink`]).
    pub(crate) fn rpc(&self) -> Arc<dyn Rpc> {
        self.wire.clone()
    }

    /// The event stream, the first time it is asked for.
    pub(crate) fn events(&self) -> Option<EventReceiver> {
        lock(&self.events_rx).take()
    }
}

impl Wire {
    async fn handshake(&self, token: Option<&str>) -> Result<(), Refusal> {
        if let Some(token) = token {
            self.call(translate::DAEMON_AUTH, json!({"token": token}))
                .await
                .map_err(|e| Refusal::Fatal(format!("the daemon refused the token: {}", e.message)))?;
        }
        let identity = self
            .call(translate::DAEMON_PING, json!({}))
            .await
            .map_err(|e| Refusal::Retry(format!("daemon.ping failed: {}", e.message)))?;
        let theirs = identity.get("protocol_version").and_then(Value::as_u64).unwrap_or(0);
        let ours = crate::AGIX_PROTOCOL;
        if theirs != ours {
            return Err(Refusal::Fatal(format!(
                "the daemon speaks protocol version {theirs} and this Harnix speaks {ours}; \
                 run a daemon built from the same Agix"
            )));
        }
        let capabilities = identity.get("capabilities").cloned().unwrap_or(Value::Null);
        let has: Vec<&str> = capabilities.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let missing: Vec<&str> = translate::REQUIRED_CAPABILITIES.iter().copied().filter(|c| !has.contains(c)).collect();
        if !missing.is_empty() {
            return Err(Refusal::Fatal(format!(
                "the daemon lacks {missing:?}; run a daemon built from the same Agix"
            )));
        }
        *lock(&self.identity) = EngineIdentity::new(
            identity.get("version").and_then(Value::as_str).map(str::to_string),
            Some(theirs),
            capabilities,
        )
        .modules(
            identity
                .get("modules")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|m| m.as_str().map(str::to_string))
                .collect(),
        );
        self.call(translate::DAEMON_SUBSCRIBE_EVENTS, json!({}))
            .await
            .map_err(|e| Refusal::Retry(format!("daemon.subscribeEvents failed: {}", e.message)))?;
        Ok(())
    }

    /// The engine connects its MCP servers as it starts, before this link has subscribed to its
    /// events: a server that failed then was announced to no one. Once subscribed, ask what
    /// failed and announce those the engine did not announce on this connection. Events come in
    /// the order read, so those ahead of the answer are already counted.
    async fn announce_mcp_failures(self: Arc<Self>) {
        if !translate::has_mcp(&lock(&self.identity).modules) {
            return;
        }
        let Ok(status) = self.call(translate::MCP_STATUS, json!({})).await else { return };
        for (server, event) in translate::mcp_failures(&status) {
            if !lock(&self.mcp_announced).insert(server) {
                continue;
            }
            if self.events_tx.send(event).await.is_err() {
                return;
            }
        }
    }

    /// Route every line: replies to their callers, the daemon's calls of what this link offers to
    /// it, everything else to the event stream, in the order read. A reply is therefore never
    /// handed over before the events the daemon wrote ahead of it. A call of this link's does not
    /// wait behind the hub reading its events unless the event channel is full ([`EVENT_CAPACITY`]):
    /// the reader then waits for the hub, and everything behind it with it.
    async fn read(self: Arc<Self>, reader: Reader, lost: CancellationToken) {
        let wired: Arc<dyn Wired> = self.clone();
        let mut lines = BufReader::new(reader).lines();
        'reading: while let Ok(Some(line)) = lines.next_line().await {
            let Ok(frame) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if let Some((session, stir)) = translate::stir(&frame) {
                self.activity.saw(&session, stir);
            }
            if let Some(server) = translate::mcp_failed_server(&frame) {
                lock(&self.mcp_announced).insert(server.to_string());
            }
            match frame.get("id").and_then(Value::as_u64) {
                Some(id) if frame.get("method").is_none() => {
                    let waiter = lock(&self.pending).remove(&id);
                    if let Some(waiter) = waiter {
                        let _ = waiter.send(reply(frame));
                    }
                }
                _ => {
                    if let Some(host_frame) = translate::host_frame(&frame) {
                        if self.host.offer(host_frame, &wired, &self.events_tx) {
                            continue;
                        }
                    }
                    // A host tool's permission ask may be answered here, or wait for its call.
                    for frame in self.host.screen(frame, &wired, &self.events_tx) {
                        let Some(event) = translate::event(frame) else { continue };
                        if self.events_tx.send(event).await.is_err() {
                            break 'reading;
                        }
                    }
                }
            }
        }
        lost.cancel();
    }

    async fn disconnect(&self) {
        // Shut down rather than only dropped: the writer may be half of a stream whose other half
        // the reader still holds (an in-memory one), and the far side should read the end now.
        let writer = self.writer.lock().await.take();
        if let Some(mut writer) = writer {
            let _ = writer.shutdown().await;
        }
        self.host.lost();
        let waiting: Vec<_> = lock(&self.pending).drain().collect();
        let status = self.status.borrow().clone();
        for (_, waiter) in waiting {
            let _ = waiter.send(Err(status.unavailable()));
        }
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let answer = self.send_call(method, params).await;
        if method == translate::CONFIG_RELOAD {
            self.recorder_root.forget();
        }
        answer
    }

    async fn send_call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let wait = call_wait(self.call_timeout, translate::own_deadline(method, &params), self.status.borrow().is_ready());
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        lock(&self.pending).insert(id, tx);
        let mut line = serde_json::to_string(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .map_err(|e| RpcError::invalid_params(e.to_string()))?;
        line.push('\n');
        let written = {
            let mut writer = self.writer.lock().await;
            match writer.as_mut() {
                Some(w) => w.write_all(line.as_bytes()).await.is_ok() && w.flush().await.is_ok(),
                None => false,
            }
        };
        if !written {
            lock(&self.pending).remove(&id);
            return Err(self.status.borrow().unavailable());
        }
        if LASTS_A_TURN.contains(&method) {
            return rx.await.unwrap_or_else(|_| Err(self.status.borrow().unavailable()));
        }
        match tokio::time::timeout(wait, rx).await {
            Ok(reply) => reply.unwrap_or_else(|_| Err(self.status.borrow().unavailable())),
            Err(_) => {
                lock(&self.pending).remove(&id);
                tracing::warn!(daemon = %self.label, method, "the daemon did not answer in time");
                // The link is still up: the call's deadline passed, not the instance.
                let mut e = RpcError::new(codes::DEADLINE_EXCEEDED, format!("the instance did not answer `{method}` within {}s", wait.as_secs()));
                e.data = Some(json!({"method": method, "seconds": wait.as_secs()}));
                Err(e)
            }
        }
    }
}

/// A call through the link, once it is ready.
#[async_trait::async_trait]
impl Rpc for Wire {
    async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let status = self.status.borrow().clone();
        if !status.is_ready() {
            return Err(status.unavailable());
        }
        if MAKES_A_SESSION.contains(&method) {
            self.host.catch_up(self).await;
        }
        Wire::call(self, method, params).await
    }
}

#[async_trait::async_trait]
impl Wired for Wire {
    async fn send(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        // A connection that has not said it is ready has not been authenticated yet: only the
        // registration (`daemon.*`) goes before, whatever the old connection's tasks still send.
        if !self.is_ready() && !method.starts_with("daemon.") {
            return Err(self.status.borrow().unavailable());
        }
        Wire::call(self, method, params).await
    }

    fn is_ready(&self) -> bool {
        self.status.borrow().is_ready()
    }
}

fn reply(frame: Value) -> Result<Value, RpcError> {
    if let Some(error) = frame.get("error") {
        let mut e = RpcError::new(
            error.get("code").and_then(Value::as_i64).unwrap_or(-32603) as i32,
            error.get("message").and_then(Value::as_str).unwrap_or(""),
        );
        e.data = error.get("data").cloned();
        return Err(e);
    }
    Ok(frame.get("result").cloned().unwrap_or(Value::Null))
}

#[async_trait::async_trait]
impl EngineControl for DaemonLink {
    fn status(&self) -> watch::Receiver<LinkStatus> {
        self.wire.status.subscribe()
    }

    fn identity(&self) -> EngineIdentity {
        lock(&self.wire.identity).clone()
    }

    fn carrier(&self) -> InstanceCarrier {
        self.wire.carrier
    }

    async fn reload_settings(&self) -> Result<(), RpcError> {
        Rpc::call(&*self.wire, translate::CONFIG_RELOAD, json!({})).await.map(|_| ())
    }

    async fn shutdown(&self) {
        self.wire.cancel.cancel();
        self.wire.host.shutdown();
        self.wire.disconnect().await;
        self.wire.status.send_replace(LinkStatus::Down { reason: "stopped".into() });
    }
}

#[async_trait::async_trait]
impl EngineLink for DaemonLink {
    fn ops(&self) -> &dyn EngineOps {
        &self.ops
    }

    fn take_events(&self) -> Option<EventReceiver> {
        self.events()
    }

    fn scene_layers(&self) -> SceneLayers {
        self.wire.host.layers().clone()
    }

    fn host_hooks(&self) -> Vec<harnix_engine_link::HostHook> {
        self.wire.host.registered_hooks()
    }

    /// Replies and events come off one socket in the order the daemon wrote them, and the reader
    /// hands events over before it resolves a later reply. A mark queued after a reply arrived is
    /// therefore behind that call's events already.
    async fn mark(&self, id: u64) {
        let _ = self.wire.events_tx.send(EngineEvent::Barrier { id }).await;
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::UnixListener;

    /// A daemon that answers `daemon.ping` with this build's protocol and anything else with
    /// `{}` — or holds a call, unanswered, when told to.
    struct Fake {
        lines: tokio::io::Lines<BufReader<tokio::net::unix::OwnedReadHalf>>,
        writer: tokio::net::unix::OwnedWriteHalf,
    }

    impl Fake {
        async fn accept(listener: &UnixListener) -> Self {
            let (stream, _) = listener.accept().await.unwrap();
            let (r, w) = stream.into_split();
            Self { lines: BufReader::new(r).lines(), writer: w }
        }

        async fn request(&mut self) -> Option<(u64, String)> {
            let line = self.lines.next_line().await.ok()??;
            let v: Value = serde_json::from_str(&line).unwrap();
            Some((v["id"].as_u64().unwrap(), v["method"].as_str().unwrap().to_string()))
        }

        async fn answer(&mut self, id: u64, result: Value) {
            let line = format!("{}\n", json!({"jsonrpc": "2.0", "id": id, "result": result}));
            self.writer.write_all(line.as_bytes()).await.unwrap();
        }

        /// Answer the handshake.
        async fn greet(&mut self) {
            for _ in 0..2 {
                let (id, method) = self.request().await.unwrap();
                let result = if method == translate::DAEMON_PING {
                    json!({"version": "x", "protocol_version": crate::AGIX_PROTOCOL, "capabilities": crate::REQUIRED_CAPABILITIES})
                } else {
                    json!({})
                };
                self.answer(id, result).await;
            }
        }
    }

    async fn pair(dir: &std::path::Path, call_timeout: Duration) -> (Arc<DaemonLink>, UnixListener, PathBuf) {
        let socket = dir.join("d.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        (DaemonLink::with_call_timeout(InstanceCarrier::Attach, "test", call_timeout), listener, socket)
    }

    fn unavailable(r: &Result<Value, RpcError>) -> bool {
        matches!(r, Err(e) if e.code == codes::INSTANCE_UNAVAILABLE)
    }

    /// The second connection a link takes is a reconnection: the hub is told every subscription
    /// is gone.
    #[tokio::test]
    async fn a_second_connection_is_a_reconnection_the_hub_is_told_of() {
        let dir = tempfile::tempdir().unwrap();
        let (link, listener, socket) = pair(dir.path(), CALL_TIMEOUT).await;
        let mut events = link.take_events().unwrap();
        for round in 0..2 {
            let endpoint = Endpoint::Unix(socket.clone());
            let (taken, fake) = tokio::join!(
                async { link.take(Connection::open(&endpoint).await.unwrap(), None).await },
                async {
                    let mut fake = Fake::accept(&listener).await;
                    fake.greet().await;
                    fake
                }
            );
            let taken = taken.map_err(|r| format!("{r:?}")).unwrap();
            assert!(link.status().borrow().is_ready());
            assert_eq!(link.identity().version.as_deref(), Some("x"));
            if round == 1 {
                assert!(matches!(events.recv().await, Some(EngineEvent::Reconnected)));
            }
            drop(fake);
            taken.lost().await;
            link.disconnect().await;
            link.degrade("the connection closed".into());
        }
        assert!(events.try_recv().is_err(), "the first connection is not a reconnection");
    }

    /// A server that failed before the link subscribed is announced once from `mcp.status`; one the
    /// engine announced itself is not announced again.
    #[tokio::test]
    async fn a_server_that_failed_before_the_subscription_is_announced_once_from_the_status() {
        let dir = tempfile::tempdir().unwrap();
        let (link, listener, socket) = pair(dir.path(), CALL_TIMEOUT).await;
        let mut events = link.take_events().unwrap();
        let endpoint = Endpoint::Unix(socket);
        let (taken, mut fake) = tokio::join!(
            async { link.take(Connection::open(&endpoint).await.unwrap(), None).await },
            async {
                let mut fake = Fake::accept(&listener).await;
                for _ in 0..2 {
                    let (id, method) = fake.request().await.unwrap();
                    let result = if method == translate::DAEMON_PING {
                        json!({"version": "x", "protocol_version": crate::AGIX_PROTOCOL,
                               "capabilities": crate::REQUIRED_CAPABILITIES, "modules": ["mcp"]})
                    } else {
                        json!({})
                    };
                    fake.answer(id, result).await;
                }
                fake
            }
        );
        let _taken = taken.map_err(|r| format!("{r:?}")).unwrap();
        let (id, method) = fake.request().await.unwrap();
        assert_eq!(method, translate::MCP_STATUS);
        // One failure the engine announced on this connection, one it did not.
        let seen = json!({"method": "daemon.event", "params": {"kind": "mcp_connect_failed", "server": "seen", "error": "x"}});
        fake.writer.write_all(format!("{seen}\n").as_bytes()).await.unwrap();
        let servers = json!({"servers": [
            {"name": "seen", "state": "failed", "error": "x"},
            {"name": "up", "state": "connected"},
            {"name": "early", "state": "failed", "error": "no such binary"},
        ]});
        fake.answer(id, servers).await;
        let mut told = Vec::new();
        while told.len() < 2 {
            let Some(EngineEvent::Daemon { event, .. }) = events.recv().await else { panic!("not a daemon event") };
            told.push(event);
        }
        assert_eq!(told[0]["server"], "seen");
        assert_eq!(told[1], json!({"kind": "mcp_connect_failed", "server": "early", "error": "no such binary"}));
        assert!(
            tokio::time::timeout(Duration::from_millis(200), events.recv()).await.is_err(),
            "the one the engine announced is not announced again"
        );
    }

    #[tokio::test]
    async fn calls_in_flight_when_the_connection_drops_are_drained_as_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let (link, listener, socket) = pair(dir.path(), CALL_TIMEOUT).await;
        let endpoint = Endpoint::Unix(socket);
        let (taken, mut fake) = tokio::join!(
            async { link.take(Connection::open(&endpoint).await.unwrap(), None).await },
            async {
                let mut fake = Fake::accept(&listener).await;
                fake.greet().await;
                fake
            }
        );
        let taken = taken.map_err(|r| format!("{r:?}")).unwrap();
        let call = {
            let link = link.clone();
            tokio::spawn(async move { link.ops().passthrough("daemon.status", json!({})).await })
        };
        // Taken, and never answered.
        assert!(fake.request().await.is_some());
        drop(fake);
        taken.lost().await;
        link.disconnect().await;
        assert!(unavailable(&call.await.unwrap()));
    }

    #[tokio::test]
    async fn a_call_the_daemon_never_answers_is_answered_deadline_exceeded_after_the_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let (link, listener, socket) = pair(dir.path(), Duration::from_millis(200)).await;
        let endpoint = Endpoint::Unix(socket);
        let (taken, mut fake) = tokio::join!(
            async { link.take(Connection::open(&endpoint).await.unwrap(), None).await },
            async {
                let mut fake = Fake::accept(&listener).await;
                fake.greet().await;
                fake
            }
        );
        let _taken = taken.map_err(|r| format!("{r:?}")).unwrap();
        let answer = link.ops().passthrough("daemon.status", json!({})).await;
        assert_eq!(answer.unwrap_err().code, codes::DEADLINE_EXCEEDED);
        assert!(fake.request().await.is_some(), "the call went out");
        assert!(link.status().borrow().is_ready(), "a slow answer is not a lost link");
    }

    /// A call that carries its own time limit is waited for past the link's: a command in the
    /// sandbox may run for half an hour.
    #[tokio::test]
    async fn a_call_with_its_own_time_limit_outlasts_the_links() {
        let dir = tempfile::tempdir().unwrap();
        let (link, listener, socket) = pair(dir.path(), Duration::from_millis(100)).await;
        let endpoint = Endpoint::Unix(socket);
        let (taken, mut fake) = tokio::join!(
            async { link.take(Connection::open(&endpoint).await.unwrap(), None).await },
            async {
                let mut fake = Fake::accept(&listener).await;
                fake.greet().await;
                fake
            }
        );
        let _taken = taken.map_err(|r| format!("{r:?}")).unwrap();
        let call = {
            let link = link.clone();
            tokio::spawn(async move { link.ops().passthrough(translate::EXEC_RUN, json!({"argv": ["true"], "timeout_ms": 1})).await })
        };
        let (id, method) = fake.request().await.unwrap();
        assert_eq!(method, translate::EXEC_RUN);
        tokio::time::sleep(Duration::from_millis(400)).await;
        fake.answer(id, json!({"code": 0})).await;
        assert_eq!(call.await.unwrap().unwrap(), json!({"code": 0}));
    }

    #[tokio::test]
    async fn a_daemon_on_another_protocol_is_refused_for_good() {
        let dir = tempfile::tempdir().unwrap();
        let (link, listener, socket) = pair(dir.path(), CALL_TIMEOUT).await;
        let endpoint = Endpoint::Unix(socket);
        let (taken, ()) = tokio::join!(
            async { link.take(Connection::open(&endpoint).await.unwrap(), None).await },
            async {
                let mut fake = Fake::accept(&listener).await;
                let (id, _) = fake.request().await.unwrap();
                fake.answer(id, json!({"protocol_version": crate::AGIX_PROTOCOL + 1})).await;
            }
        );
        assert!(matches!(taken, Err(Refusal::Fatal(_))));
        assert!(!link.status().borrow().is_ready());
    }

    /// A new connection let go of the old one first: what waited on it is told at once.
    #[tokio::test]
    async fn taking_a_connection_lets_go_of_the_one_held() {
        let dir = tempfile::tempdir().unwrap();
        let (link, listener, socket) = pair(dir.path(), CALL_TIMEOUT).await;
        let endpoint = Endpoint::Unix(socket);
        let (taken, mut fake) = tokio::join!(
            async { link.take(Connection::open(&endpoint).await.unwrap(), None).await },
            async {
                let mut fake = Fake::accept(&listener).await;
                fake.greet().await;
                fake
            }
        );
        let _first = taken.map_err(|r| format!("{r:?}")).unwrap();
        let call = {
            let link = link.clone();
            tokio::spawn(async move { link.ops().passthrough("daemon.status", json!({})).await })
        };
        assert!(fake.request().await.is_some());
        let (second, _fake2) = tokio::join!(
            async { link.take(Connection::open(&endpoint).await.unwrap(), None).await },
            async {
                let mut fake = Fake::accept(&listener).await;
                fake.greet().await;
                fake
            }
        );
        let _second = second.map_err(|r| format!("{r:?}")).unwrap();
        let answered = tokio::time::timeout(Duration::from_secs(5), call).await.expect("the call waited for the old connection").unwrap();
        assert!(unavailable(&answered));
    }

    /// Before the handshake is through, only `daemon.*` is written to a new connection: a task of
    /// the old one answering a call does not reach a daemon that wants `daemon.auth` first.
    #[tokio::test]
    async fn nothing_but_the_registration_is_written_before_the_link_is_ready() {
        let dir = tempfile::tempdir().unwrap();
        let (link, listener, socket) = pair(dir.path(), CALL_TIMEOUT).await;
        let endpoint = Endpoint::Unix(socket);
        let taking = {
            let (link, endpoint) = (link.clone(), endpoint.clone());
            tokio::spawn(async move { link.take(Connection::open(&endpoint).await.unwrap(), None).await.map(|_| ()) })
        };
        let mut fake = Fake::accept(&listener).await;
        let (ping, method) = fake.request().await.unwrap();
        assert_eq!(method, translate::DAEMON_PING);
        let wired: Arc<dyn Wired> = link.wire.clone();
        let early = wired.send("session.respondToolCall", json!({})).await;
        assert!(unavailable(&early), "{early:?}");
        fake.answer(ping, json!({"version": "x", "protocol_version": crate::AGIX_PROTOCOL, "capabilities": crate::REQUIRED_CAPABILITIES})).await;
        let (id, method) = fake.request().await.unwrap();
        assert_eq!(method, translate::DAEMON_SUBSCRIBE_EVENTS, "something else was written first");
        fake.answer(id, json!({})).await;
        taking.await.unwrap().map_err(|r| format!("{r:?}")).unwrap();
    }

    /// The handshake's calls wait a short limit of their own; the link's applies once it is ready.
    #[test]
    fn the_handshake_has_a_limit_of_its_own() {
        let link = Duration::from_secs(300);
        assert_eq!(call_wait(link, None, false), HANDSHAKE_TIMEOUT);
        assert_eq!(call_wait(link, Some(Duration::from_secs(900)), false), HANDSHAKE_TIMEOUT);
        assert_eq!(call_wait(Duration::from_millis(100), None, false), Duration::from_millis(100));
        assert_eq!(call_wait(link, None, true), link);
        assert_eq!(call_wait(link, Some(Duration::from_secs(900)), true), Duration::from_secs(900));
    }

    /// Shut down, a link stays down whatever its connection does after.
    #[tokio::test]
    async fn a_link_shut_down_stays_down() {
        let link = DaemonLink::new(InstanceCarrier::Attach, "test");
        link.shutdown().await;
        link.degrade("the connection closed".into());
        link.down("anything".into());
        assert_eq!(*link.status().borrow(), LinkStatus::Down { reason: "stopped".into() });
        assert!(link.stopping().is_cancelled());
    }
}
