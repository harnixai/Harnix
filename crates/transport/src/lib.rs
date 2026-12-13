//! Transport: a set of channel semantics, not a connection topology.
//!
//! **The semantics are fixed; the topology is a choice** (concept §3.3). Different
//! deployments want different things from a connection: at the edge on a weak
//! link, one fewer connection is one fewer reconnect and heartbeat; behind a
//! reverse proxy, letting requests go over ordinary HTTP buys the middleware,
//! caching and rate limiting that already exist; a read-only client that only
//! wants progress should not be made to open a channel it could send on.
//! None of that should force the hub to speak differently.
//!
//! So this layer maps five semantics — unary, session events, host events,
//! out-of-band answers, bulk — onto whichever topology was negotiated, and
//! everything below it is written in terms of the semantics. That is what
//! makes concept §3.3.3's fifth invariant checkable: adding a topology changes this
//! crate and nothing under it.
//!
//! It does not know what a session is. It moves frames, checks an origin,
//! serves a static face if there is one, and takes uploads.

mod admission;
mod ext_mount;
mod bulk;
mod frame;
mod handshake;
mod launch;
mod pair_limit;
mod session;
mod split;
mod statics;
#[cfg(test)]
mod tests;
mod ws;

pub use ext_mount::ExtRoutes;
pub use bulk::BulkStore;
pub use launch::{BrowserAdmission, LaunchLinks, LINK_TTL};
pub use session::{OUTBOUND_FRAMES, SPLIT_IDLE};
pub use statics::{page_csp, Face, StaticFace, BRAND_ICON_PATH, CSP};
pub use ws::dropped_notifications;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::routing::{get, post};
use axum::Router;
use harnix_contract::Topology;
use harnix_kernel::{CallContext, ClientRegistry, Dispatch, RouteDecider};

#[derive(Clone)]
pub struct Config {
    /// Topologies this deployment serves. A client picks one at handshake;
    /// anything else is refused with a reason, never silently downgraded.
    pub topologies: Vec<Topology>,
    /// One per-process token, injected into the page and checked on connect.
    ///
    /// Binding to loopback does not keep other pages out: a web page cannot
    /// read a cross-origin response, but it *can* open a WebSocket to
    /// `ws://127.0.0.1:<port>`. The origin check refuses browsers that are
    /// not us — a page cannot forge that header — and this refuses everything
    /// else.
    pub token: String,
    /// Where the interface comes from: the one compiled in, a directory that
    /// replaces it, or none at all.
    pub face: statics::Face,
    /// TLS material. Required for any non-loopback bind — see [`serve`].
    pub tls: Option<Tls>,
    /// How a connection proves it may be here.
    ///
    /// On loopback the per-process token is the whole story: the listener is
    /// unreachable from the network, and the token is what keeps another page
    /// on this machine out. Off loopback the token is **not** enough — it is
    /// one secret shared by every device, so it cannot be revoked for one of
    /// them — and a paired device signing a server-chosen challenge is
    /// required as well (concept §6.3).
    pub admission: Admission,
    pub max_upload_bytes: usize,
    /// How a browser comes to hold what admits it: the token
    /// written into the page (the default), or a one-time launch link
    /// exchanged for a session cookie, with no token in the page (`launch.rs`).
    pub browser: BrowserAdmission,
    /// Outstanding launch links and the sessions they opened.
    /// Held here so the binary can mint the first one it prints at startup.
    pub links: Arc<LaunchLinks>,
    /// Origins a browser may connect from besides loopback,
    /// exactly as a browser serializes them: `https://192.168.1.20:4317`
    /// (scheme, host, and the port unless it is the scheme's default).
    ///
    /// Empty is the default. A deployment that serves its interface on
    /// a reachable address names that address here — the Origin check is what
    /// keeps a page from elsewhere out, and it can only do that if it knows
    /// which page is ours. Matched whole and case-insensitively; no patterns,
    /// because "any port on this host" would let in whatever else that host
    /// serves.
    pub extra_origins: Vec<String>,
}

/// What the application serves beyond the kernel's own surface: extension
/// routes, and who decides who reaches them.
#[derive(Default)]
pub struct Extensions {
    pub routes: Vec<ExtRoutes>,
    pub route_gate: Option<Arc<dyn RouteDecider>>,
    /// What answers `/ext/<id>/…` for an id no native extension took: the packages' own paths
    /// (their interface files). Handed the request whole, path and all, with the subject it was
    /// admitted as, if any, in its extensions. Without one those paths are 404.
    pub packages: Option<Router>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Admission {
    /// Loopback: the per-process token.
    Token,
    /// Reachable: the token *and* a paired device's signature.
    PairedDevice,
}

/// A certificate and its key, as files on disk.
///
/// Operator-provided, and there is no generator here on purpose. A
/// self-signed certificate this process minted would need a trust story to go
/// with it — a fingerprint to check, somewhere to check it — and inventing
/// half of one is how a system ends up with a security feature that is really
/// a habit. Whoever exposes this to a network already has a way to get a
/// certificate.
#[derive(Clone, Debug)]
pub struct Tls {
    pub cert: std::path::PathBuf,
    pub key: std::path::PathBuf,
}

#[derive(Clone)]
pub(crate) struct AppState {
    /// Every call goes here: the route table, deciding first.
    pub gate: Arc<dyn Dispatch>,
    /// The hub, as far as this layer knows it: where clients are registered.
    pub hub: Arc<dyn ClientRegistry>,
    pub bulk: Arc<dyn BulkStore>,
    pub config: Arc<Config>,
    pub statics: Arc<StaticFace>,
    /// Established handshakes, by credential. Shared by every topology,
    /// because a credential belongs to the subject rather than to whichever
    /// connection happens to carry it.
    pub sessions: Arc<session::Sessions>,
    pub devices: Arc<harnix_authz::Devices>,
    pub challenges: Arc<admission::Challenges>,
    pub route_gate: ext_mount::SharedGate,
    /// Upload bodies being read, process-wide: a body is held in no more than this many places.
    pub upload_slots: Arc<tokio::sync::Semaphore>,
    pub pair_limit: Arc<pair_limit::PairLimit>,
    pub keepalive: ws::Keepalive,
}

/// Upload bodies read at once, across every connection.
pub(crate) const MAX_UPLOADS_IN_FLIGHT: usize = 8;

/// The most a request that has not been admitted may send: enough for a handshake or a pairing.
pub(crate) const UNAUTHENTICATED_BODY_BYTES: usize = 64 * 1024;

/// The channels this transport has open, for what has to end them from
/// outside: revoking a device, and shutting down.
///
/// A credential belongs to the subject, so a device's channels are found by
/// subject — every connection and every split credential it holds — and not
/// by whichever one happens to be noticed next.
#[derive(Clone)]
pub struct Channels {
    sessions: Arc<session::Sessions>,
    hub: Arc<dyn ClientRegistry>,
}

impl Channels {
    /// End every channel the device holds, before this returns: its
    /// credentials are refused from now on, its connections are told they
    /// were revoked and close, its event streams end. Forgetting its clients
    /// in the hub follows on a task. Returns how many handshakes ended.
    pub fn revoke_device(&self, id: &str) -> usize {
        let clients = self.sessions.end_subject(&harnix_contract::Subject::Device { id: id.into() });
        self.forget(clients)
    }

    /// End every channel, for a process on its way out.
    pub async fn end_all(&self) {
        for client in self.sessions.end_all() {
            self.hub.remove_client(client).await;
        }
    }

    fn forget(&self, clients: Vec<harnix_kernel::ClientId>) -> usize {
        let count = clients.len();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let hub = self.hub.clone();
            runtime.spawn(async move {
                for client in clients {
                    hub.remove_client(client).await;
                }
            });
        }
        count
    }
}

/// How often idle split-streams handshakes are looked for.
const SWEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

pub fn router(
    gate: Arc<dyn Dispatch>,
    hub: Arc<dyn ClientRegistry>,
    bulk: Arc<dyn BulkStore>,
    devices: Arc<harnix_authz::Devices>,
    config: Config,
    extensions: Extensions,
) -> (Router, Arc<StaticFace>, Channels) {
    assemble(gate, hub, bulk, devices, config, extensions)
}

/// [`router`], against any registry of clients.
pub(crate) fn assemble(
    gate: Arc<dyn Dispatch>,
    hub: Arc<dyn ClientRegistry>,
    bulk: Arc<dyn BulkStore>,
    devices: Arc<harnix_authz::Devices>,
    config: Config,
    extensions: Extensions,
) -> (Router, Arc<StaticFace>, Channels) {
    assemble_with(gate, hub, bulk, devices, config, extensions, ws::Keepalive::default())
}

pub(crate) fn assemble_with(
    gate: Arc<dyn Dispatch>,
    hub: Arc<dyn ClientRegistry>,
    bulk: Arc<dyn BulkStore>,
    devices: Arc<harnix_authz::Devices>,
    config: Config,
    extensions: Extensions,
    keepalive: ws::Keepalive,
) -> (Router, Arc<StaticFace>, Channels) {
    let statics = Arc::new(StaticFace::new(config.face.clone()));
    let topologies = config.topologies.clone();
    let state = AppState {
        gate,
        hub,
        bulk,
        config: Arc::new(config),
        statics,
        sessions: Arc::new(session::Sessions::default()),
        devices,
        challenges: Arc::new(admission::Challenges::default()),
        route_gate: extensions.route_gate,
        upload_slots: Arc::new(tokio::sync::Semaphore::new(MAX_UPLOADS_IN_FLIGHT)),
        pair_limit: Arc::new(pair_limit::PairLimit::default()),
        keepalive,
    };
    let channels = Channels {
        sessions: state.sessions.clone(),
        hub: state.hub.clone(),
    };
    // Bulk is registered once and is identical in every topology: it is not a
    // property of any of them, it is what stops one image from filling the
    // frame ceiling.
    // `/ws` is routed even where the bidirectional topology is not served, so
    // a client that speaks it gets a refusal naming what *is* offered instead
    // of a 404. "There is no such endpoint" and "this deployment does not
    // carry that topology" are different answers, and only the second one
    // tells the client what to try next.
    let mut router = Router::new()
        // The handler takes the raw body: the grant is checked before a byte is read, and the body
        // is then streamed to disk under the grant's own ceiling (`bulk.rs`).
        .route("/upload", post(bulk::upload))
        .route("/ws", get(ws::upgrade))
        // The two things available before admission. Minting a challenge
        // gives away nothing; redeeming a pairing code is how the first
        // device on a reachable node comes to exist at all.
        .route("/challenge", get(admission::mint))
        .route("/pair", post(admission::pair).layer(unauthenticated_body()))
        // Minting needs the token; redeeming needs a code that
        // only a token holder could have minted. Routed in both browser
        // admission modes — under the page token the page sets the same cookie itself.
        .route("/auth/link", post(launch::create).layer(unauthenticated_body()))
        .route("/auth/{code}", get(launch::redeem));
    // Whatever the topology: a handshake that ended on its own (a full queue) is only forgotten
    // by the sweep.
    sweep_idle(&channels);
    if topologies.contains(&Topology::SplitStreams) {
        router = router
            .route("/handshake", post(split::establish).layer(unauthenticated_body()))
            // Deliberately *above* the frame ceiling, for the same reason
            // the socket's own cap is: a body cut off at exactly the limit
            // never reaches the check that names it, and the caller gets the
            // framework's plain-text "failed to buffer the request body"
            // where the other topology answers a JSON-RPC error. One
            // semantic, two topologies (concept §3.3).
            .route("/rpc", post(split::rpc))
            .route("/respond", post(split::respond))
            .route("/events/session", get(split::session_events))
            .route("/events/host", get(split::host_events));
    }
    router = ext_mount::mount(router, &state, extensions.routes, extensions.packages);
    if state.statics.serves_anything() {
        router = router.fallback(get(statics::serve));
    }
    let face = state.statics.clone();
    (router.with_state(state), face, channels)
}

/// End split-streams handshakes nobody uses any more (`session::SPLIT_IDLE`), every
/// [`SWEEP_EVERY`], for as long as the transport is there.
fn sweep_idle(channels: &Channels) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let sessions = Arc::downgrade(&channels.sessions);
    let hub = Arc::downgrade(&channels.hub);
    runtime.spawn(async move {
        loop {
            tokio::time::sleep(SWEEP_EVERY).await;
            let (Some(sessions), Some(hub)) = (sessions.upgrade(), hub.upgrade()) else {
                return;
            };
            let ended = sessions
                .sweep(hub.as_ref(), std::time::Instant::now(), session::SPLIT_IDLE)
                .await;
            if ended > 0 {
                tracing::debug!(ended, "idle split-streams handshakes ended");
            }
        }
    });
}

/// The params' reserved `"$ext"`, taken out: the extension whose page in a frame made this call,
/// as the shell's bridge says. It goes in the call's context, where the router narrows the call to
/// what that extension's interface may do; the handler never sees it.
pub const ON_BEHALF_OF: &str = "$ext";

fn on_behalf_of(
    mut cx: CallContext,
    mut params: serde_json::Value,
) -> Result<(CallContext, serde_json::Value), harnix_contract::RpcError> {
    let Some(ext) = params.as_object_mut().and_then(|o| o.remove(ON_BEHALF_OF)) else {
        return Ok((cx, params));
    };
    let id = ext
        .as_str()
        .and_then(|s| harnix_contract::ExtId::package(s).ok())
        .ok_or_else(|| harnix_contract::RpcError::invalid_params(format!("`{ON_BEHALF_OF}` is not an extension id")))?;
    cx.on_behalf_of = Some(id);
    Ok((cx, params))
}

/// One call through the route table, answered whatever happens behind it.
///
/// A panic behind the gate used to take the request with it: on the socket the
/// task that would have replied was simply gone, on HTTP the connection was cut,
/// and either way the client held a promise that never settled. It is answered
/// as an internal error instead, and logged.
pub(crate) async fn call_settled(
    gate: &dyn Dispatch,
    cx: CallContext,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, harnix_contract::RpcError> {
    use futures::FutureExt as _;
    let (cx, params) = on_behalf_of(cx, params)?;
    match std::panic::AssertUnwindSafe(gate.call(cx, method, params))
        .catch_unwind()
        .await
    {
        Ok(outcome) => outcome,
        Err(_) => {
            tracing::error!(method, "a call panicked behind the gate");
            Err(harnix_contract::RpcError::new(
                harnix_contract::codes::INTERNAL_ERROR,
                format!("`{method}` failed inside the server; its log says where"),
            ))
        }
    }
}

/// What a body is read up to once its sender is admitted: above Harnix's own frame ceiling, so
/// the frame check is the one that answers rather than the framework's.
pub(crate) const FRAME_BODY_BYTES: usize = harnix_contract::MAX_FRAME_BYTES + 1024 * 1024;

fn unauthenticated_body() -> axum::extract::DefaultBodyLimit {
    axum::extract::DefaultBodyLimit::max(UNAUTHENTICATED_BODY_BYTES)
}

/// Origins a browser may connect from: loopback, any port — and
/// whatever the deployment named in `extra_origins`.
///
/// Which port the interface is served on is a deployment detail — pinning it
/// would mean changing the backend to change the interface's port. A missing
/// `Origin` is not a browser and is left to the token.
pub(crate) fn origin_allowed(headers: &axum::http::HeaderMap, extra: &[String]) -> bool {
    let Some(origin) = headers
        .get(axum::http::header::ORIGIN)
        .and_then(|v| v.to_str().ok())
    else {
        return true;
    };
    // An origin the deployment named, matched whole.
    let named = origin.trim_end_matches('/');
    if extra
        .iter()
        .any(|o| o.trim_end_matches('/').eq_ignore_ascii_case(named))
    {
        return true;
    }
    let host = origin
        .split("://")
        .nth(1)
        .unwrap_or("")
        .split('/')
        .next()
        .unwrap_or("");
    // An IPv6 literal is bracketed, and its own colons are not a port's: `[::1]`, `[::1]:4317`.
    let host = match host.strip_prefix('[') {
        Some(v6) => match v6.split_once(']') {
            Some((addr, rest)) if rest.is_empty() || rest.starts_with(':') => addr,
            _ => return false,
        },
        None => host.rsplit_once(':').map(|(h, _)| h).unwrap_or(host),
    };
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

/// Serve on every given address, sharing one router.
///
/// Loopback is **two** addresses. Most systems resolve `localhost` to `::1`
/// first, so a service bound only to v4 answers `curl` and fails to open a
/// page. The v6 bind failing is a warning, not a startup failure.
///
/// # There is no plaintext remote
///
/// A non-loopback bind without TLS is refused here, at the point of binding.
/// Not a default that can be turned off, not a warning — the path does not
/// exist (concept §6.3). Anything reachable from a network carries a fully-tooled
/// agent and a live model credential, and "it was only for a minute" is how
/// every one of those gets exposed.
pub async fn serve(addrs: &[SocketAddr], router: Router, tls: Option<Tls>) -> anyhow::Result<()> {
    serve_with(addrs, router, tls, |_| {}, std::future::pending()).await
}

/// [`serve`], telling `bound` where it listens once every listener is bound: the real addresses,
/// with the port the system chose when one was asked for as 0. Later addresses asking for port 0
/// take the port the first one got, so both loopback families answer on one port.
///
/// # Stopping
///
/// When `shutdown` resolves, every listener stops accepting, and this returns once the requests
/// already in flight have answered. A long-lived one — an event stream, which never answers — is
/// the caller's to end first ([`Channels::end_all`]); the caller bounds the wait. That order is the
/// point: a process that stopped its modules while its listener still took requests handed a
/// reconnecting page to modules that had stopped.
///
/// A listener that fails, or stops without being asked to, is an error, and this returns it at
/// once: the process must not report success while it no longer serves.
pub async fn serve_with(
    addrs: &[SocketAddr],
    router: Router,
    tls: Option<Tls>,
    bound: impl FnOnce(Vec<SocketAddr>) + Send,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    use std::future::IntoFuture;

    if let Some(addr) = addrs.iter().find(|a| !a.ip().is_loopback()) {
        if tls.is_none() {
            anyhow::bail!(
                "{addr} is reachable from the network and no TLS material was given. \
                 There is no plaintext remote: pass --tls-cert and --tls-key, or bind loopback."
            );
        }
    }

    let config = match &tls {
        Some(tls) => {
            // Installed once, and only when TLS is actually used, so a
            // loopback-only run links the provider without initialising it. ring, as the engine
            // uses, rather than a second crypto library (aws-lc) for post-quantum key exchange.
            #[allow(deprecated)]
            let _ = rustls::crypto::ring::default_provider().install_default();
            Some(
                axum_server::tls_rustls::RustlsConfig::from_pem_file(&tls.cert, &tls.key)
                    .await
                    .map_err(|e| {
                        anyhow::anyhow!(
                            "TLS material at {} / {}: {e}",
                            tls.cert.display(),
                            tls.key.display()
                        )
                    })?,
            )
        }
        None => None,
    };

    // One signal, every listener: each waits on its own copy.
    let (stop, stopping) = tokio::sync::watch::channel(false);
    let stopped = |mut rx: tokio::sync::watch::Receiver<bool>| async move {
        let _ = rx.wait_for(|s| *s).await;
    };

    let mut servers = tokio::task::JoinSet::new();
    let mut listening: Vec<SocketAddr> = Vec::new();
    for asked in addrs {
        let mut addr = *asked;
        if addr.port() == 0 {
            if let Some(first) = listening.first() {
                addr.set_port(first.port());
            }
        }
        let addr = &addr;
        let bound_listener = tokio::net::TcpListener::bind(addr).await;
        if let Ok(listener) = &bound_listener {
            listening.push(listener.local_addr().unwrap_or(*addr));
        }
        match (&config, bound_listener) {
            (Some(config), Ok(listener)) => {
                tracing::info!(%addr, "listening (TLS)");
                let listener = listener.into_std()?;
                let router = router.clone();
                let config = config.clone();
                let handle = axum_server::Handle::new();
                let graceful = handle.clone();
                let until = stopped(stopping.clone());
                tokio::spawn(async move {
                    until.await;
                    graceful.graceful_shutdown(None);
                });
                let addr = *addr;
                servers.spawn(async move {
                    axum_server::from_tcp_rustls(listener, config)
                        .map_err(|e| anyhow::anyhow!("{addr}: {e}"))?
                        .handle(handle)
                        .serve(router.into_make_service_with_connect_info::<SocketAddr>())
                        .await
                        .map_err(|e| anyhow::anyhow!("{addr}: {e}"))
                });
            }
            (None, Ok(listener)) => {
                tracing::info!(%addr, "listening");
                let router = router.clone();
                let until = stopped(stopping.clone());
                let addr = *addr;
                servers.spawn(async move {
                    // Who each connection is from, for what is served to this machine only (an
                    // extension package's MCP endpoint).
                    axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>())
                        .with_graceful_shutdown(until)
                        .into_future()
                        .await
                        .map_err(|e| anyhow::anyhow!("{addr}: {e}"))
                });
            }
            (_, Err(e)) if addr.is_ipv6() => {
                tracing::warn!(%addr, error = %e, "no IPv6 listener; IPv4 only")
            }
            (_, Err(e)) => anyhow::bail!("could not bind {addr}: {e}"),
        }
    }
    if servers.is_empty() {
        anyhow::bail!("no listener could be bound");
    }
    bound(listening);
    tokio::spawn(async move {
        shutdown.await;
        let _ = stop.send(true);
    });
    while let Some(joined) = servers.join_next().await {
        let outcome = joined
            .map_err(|e| anyhow::anyhow!("a listener's task ended: {e}"))
            .and_then(|served| served);
        match outcome {
            Ok(()) if *stopping.borrow() => {}
            Ok(()) => anyhow::bail!("a listener stopped without being asked to"),
            Err(e) => {
                tracing::error!(error = %e, "a listener failed");
                return Err(e);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod serve_tests {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

    /// `--port 0`: what a module is told is the port the system chose, one for both loopback
    /// families (ipdrun-14).
    #[tokio::test]
    async fn port_zero_is_reported_as_the_port_bound() {
        let addrs = [
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 0),
        ];
        let (tx, rx) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            super::serve_with(
                &addrs,
                axum::Router::new(),
                None,
                move |bound| {
                    let _ = tx.send(bound);
                },
                std::future::pending(),
            )
            .await
        });
        let bound = rx.await.expect("told where it listens");
        server.abort();
        assert!(!bound.is_empty());
        let port = bound[0].port();
        assert_ne!(port, 0);
        assert!(bound.iter().all(|a| a.port() == port), "{bound:?}");
        assert!(bound[0].ip().is_loopback());
    }
}

#[cfg(test)]
mod listener_failure_tests {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::time::Duration;

    /// A listener that cannot be bound — its port taken — is an error the caller gets back at
    /// once: not a hang, not a panic, and nothing reported as bound.
    #[tokio::test]
    async fn a_port_already_taken_is_an_error_not_a_hang() {
        let taken = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), taken.local_addr().unwrap().port());
        let mut told = false;
        let served = tokio::time::timeout(
            Duration::from_secs(10),
            super::serve_with(&[addr], axum::Router::new(), None, |_| told = true, std::future::pending()),
        )
        .await
        .expect("a bind that failed left the caller waiting");
        let e = served.expect_err("a port already taken was served");
        assert!(e.to_string().contains(&format!("could not bind {addr}")), "{e:#}");
        assert!(!told, "a listener that was never bound was reported as bound");
    }

    /// A network-facing address without TLS is refused before anything is bound.
    #[tokio::test]
    async fn a_plaintext_remote_is_refused_before_binding() {
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);
        let e = super::serve_with(&[addr], axum::Router::new(), None, |_| {}, std::future::pending())
            .await
            .expect_err("a plaintext remote was served");
        assert!(e.to_string().contains("no TLS material was given"), "{e:#}");
    }
}

#[cfg(test)]
mod origin_tests {
    use super::origin_allowed;
    use axum::http::{header, HeaderMap, HeaderValue};

    fn from(origin: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::ORIGIN, HeaderValue::from_str(origin).unwrap());
        headers
    }

    #[test]
    fn loopback_any_port_and_no_origin() {
        assert!(origin_allowed(&HeaderMap::new(), &[]));
        assert!(origin_allowed(&from("http://127.0.0.1:4317"), &[]));
        assert!(origin_allowed(&from("http://localhost:9"), &[]));
        assert!(origin_allowed(&from("http://[::1]:4317"), &[]));
        assert!(!origin_allowed(&from("https://192.168.1.20:4317"), &[]));
    }

    /// Without a port, as a browser sends the origin of a page on the scheme's own port: an IPv6
    /// literal's colons are not taken for one.
    #[test]
    fn loopback_without_a_port() {
        assert!(origin_allowed(&from("http://localhost"), &[]));
        assert!(origin_allowed(&from("http://127.0.0.1"), &[]));
        assert!(origin_allowed(&from("http://[::1]"), &[]));
        assert!(origin_allowed(&from("https://[::1]"), &[]));
        // Another address, or something that only starts like the loopback one: not loopback.
        assert!(!origin_allowed(&from("http://[::2]"), &[]));
        assert!(!origin_allowed(&from("http://[::1]evil.example"), &[]));
        assert!(!origin_allowed(&from("http://[::1"), &[]));
        assert!(!origin_allowed(&from("http://::1"), &[]));
    }

    /// An extra origin is matched whole, not as a prefix of a longer host.
    #[test]
    fn extra_origins_match_whole() {
        let extra = vec!["https://192.168.1.20:4317".to_string()];
        assert!(origin_allowed(&from("https://192.168.1.20:4317"), &extra));
        assert!(origin_allowed(&from("HTTPS://192.168.1.20:4317"), &extra));
        // Another port, another scheme, another host: not ours.
        assert!(!origin_allowed(&from("https://192.168.1.20:8080"), &extra));
        assert!(!origin_allowed(&from("http://192.168.1.20:4317"), &extra));
        assert!(!origin_allowed(&from("https://192.168.1.21:4317"), &extra));
        assert!(!origin_allowed(
            &from("https://192.168.1.20:4317.evil.example"),
            &extra
        ));
        // Loopback is still allowed alongside.
        assert!(origin_allowed(&from("http://127.0.0.1:4317"), &extra));
    }
}
