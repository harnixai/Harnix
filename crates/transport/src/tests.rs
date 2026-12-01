//! Both topologies, served on a real loopback listener against a hub that is
//! only a client registry: what revoking a device, an event stream dropping,
//! and shutting down look like from the client's side of the wire.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use futures::{SinkExt as _, StreamExt as _};
use harnix_contract::sync::lock;
use harnix_contract::{Frame, FrameSink, RpcError};
use harnix_kernel::{CallContext, ClientId, ClientRegistry, Dispatch};
use ring::signature::KeyPair as _;
use serde_json::{json, Value};

use crate::{Admission, BrowserAdmission, Channels, Config, Extensions, Face, LaunchLinks};

/// The part of a hub a transport talks to, and nothing behind it.
#[derive(Default)]
pub(crate) struct FakeHub {
    next: AtomicU64,
    sinks: Mutex<HashMap<ClientId, Arc<dyn FrameSink>>>,
    removed: Mutex<Vec<ClientId>>,
}

impl FakeHub {
    pub fn removed(&self) -> Vec<ClientId> {
        lock(&self.removed).clone()
    }

    /// A host event to every client, as the hub's broadcast does; how many took it.
    pub async fn broadcast(&self, payload: &str) -> usize {
        let sinks: Vec<Arc<dyn FrameSink>> = lock(&self.sinks).values().cloned().collect();
        let mut took = 0;
        for sink in sinks {
            if sink.wants(harnix_contract::Channel::HostEvents) && sink.deliver(Frame::host(payload.into())).await {
                took += 1;
            }
        }
        took
    }
}

#[async_trait::async_trait]
impl ClientRegistry for FakeHub {
    async fn add_client(&self, sink: Arc<dyn FrameSink>) -> ClientId {
        let id = ClientId(self.next.fetch_add(1, Ordering::Relaxed) + 1);
        lock(&self.sinks).insert(id, sink);
        id
    }

    fn describe_client(&self, _id: ClientId, _description: Value) {}

    async fn remove_client(&self, id: ClientId) {
        lock(&self.sinks).remove(&id);
        lock(&self.removed).push(id);
    }
}

/// Answers every call with who made it, and on which client.
struct Echo;

#[async_trait::async_trait]
impl Dispatch for Echo {
    async fn call(&self, cx: CallContext, method: &str, _params: Value) -> Result<Value, RpcError> {
        if method == "test.panic" {
            panic!("a handler that panics");
        }
        if method == "test.busy" {
            let mut e = RpcError::new(harnix_contract::codes::BUSY, "a turn is running");
            e.data = Some(json!({"turn": "t1"}));
            return Err(e);
        }
        Ok(json!({"subject": cx.subject, "method": method, "client": cx.client.map(|c| c.0)}))
    }
}

struct NoBulk;

#[async_trait::async_trait]
impl crate::BulkStore for NoBulk {
    async fn claim(&self, _token: &str) -> Option<(std::path::PathBuf, usize)> {
        None
    }
}

const TOKEN: &str = "the-token";

/// Straight to the listener: a proxy from the environment would answer for it.
fn client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

struct Served {
    base: String,
    ws: String,
    hub: Arc<FakeHub>,
    devices: Arc<harnix_authz::Devices>,
    channels: Channels,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    server: tokio::task::JoinHandle<anyhow::Result<()>>,
}

/// Both topologies on a loopback port, with `admission` as a reachable node would have it.
async fn serve(admission: Admission) -> Served {
    serve_with(admission, Arc::new(NoBulk), crate::ws::Keepalive::default()).await
}

async fn serve_with(
    admission: Admission,
    bulk: Arc<dyn crate::BulkStore>,
    keepalive: crate::ws::Keepalive,
) -> Served {
    let hub = Arc::new(FakeHub::default());
    let devices = Arc::new(harnix_authz::Devices::default());
    let (router, _, channels) = crate::assemble_with(
        Arc::new(Echo),
        hub.clone(),
        bulk,
        devices.clone(),
        Config {
            topologies: vec![harnix_contract::Topology::SingleDuplex, harnix_contract::Topology::SplitStreams],
            token: TOKEN.into(),
            face: Face::Headless,
            tls: None,
            admission,
            max_upload_bytes: 1024,
            browser: BrowserAdmission::PageToken,
            links: Arc::new(LaunchLinks::default()),
            extra_origins: Vec::new(),
        },
        Extensions::default(),
        keepalive,
    );
    let (bound_tx, bound_rx) = tokio::sync::oneshot::channel::<Vec<SocketAddr>>();
    let (stop, stopping) = tokio::sync::oneshot::channel::<()>();
    let addrs = [SocketAddr::from(([127, 0, 0, 1], 0))];
    let server = tokio::spawn(async move {
        crate::serve_with(
            &addrs,
            router,
            None,
            move |bound| {
                let _ = bound_tx.send(bound);
            },
            async move {
                let _ = stopping.await;
            },
        )
        .await
    });
    let addr = bound_rx.await.expect("bound")[0];
    Served {
        base: format!("http://{addr}"),
        ws: format!("ws://{addr}/ws?token={TOKEN}"),
        hub,
        devices,
        channels,
        stop: Some(stop),
        server,
    }
}

/// A device paired with a real key, and a way to sign what the server asks.
struct Device {
    id: String,
    pair: ring::signature::Ed25519KeyPair,
}

fn pair(devices: &harnix_authz::Devices, code: &str) -> Device {
    let rng = ring::rand::SystemRandom::new();
    let doc = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
    let pair = ring::signature::Ed25519KeyPair::from_pkcs8(doc.as_ref()).unwrap();
    let public = base64::engine::general_purpose::STANDARD.encode(pair.public_key().as_ref());
    let now = std::time::SystemTime::now();
    devices.begin_pairing(code, "test", now);
    let device = devices.complete_pairing(code, &public, now, "0").unwrap();
    Device { id: device.id, pair }
}

/// What a handshake carries to prove the device: a fresh challenge, signed.
async fn proof(http: &reqwest::Client, base: &str, device: &Device) -> Value {
    let challenge: Value = http.get(format!("{base}/challenge")).send().await.unwrap().json().await.unwrap();
    let engine = base64::engine::general_purpose::STANDARD;
    let bytes = engine.decode(challenge["challenge"].as_str().unwrap()).unwrap();
    json!({
        "device_id": device.id,
        "challenge_id": challenge["challenge_id"],
        "signature": engine.encode(device.pair.sign(&bytes).as_ref()),
    })
}

fn hello(topology: &str, extra: Value) -> Value {
    let mut body = json!({
        "token": TOKEN,
        "protocol_version": harnix_contract::PROTOCOL_VERSION,
        "contrib_api_version": harnix_contract::CONTRIB_API_VERSION,
        "topology": topology,
    });
    if let (Some(body), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
        body.extend(extra.clone());
    }
    body
}

async fn split_handshake(http: &reqwest::Client, base: &str, extra: Value) -> String {
    let answer: Value = http
        .post(format!("{base}/handshake"))
        .json(&hello("split_streams", extra))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    answer["credential"].as_str().expect("a credential").to_string()
}

async fn rpc(http: &reqwest::Client, base: &str, credential: &str) -> (u16, Value) {
    let response = http
        .post(format!("{base}/rpc?token={credential}"))
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "harnix.ping", "params": {}}))
        .send()
        .await
        .unwrap();
    (response.status().as_u16(), response.json().await.unwrap_or(Value::Null))
}

/// The next `data:` line of an event stream; `None` when the stream ended.
async fn next_event(stream: &mut (impl futures::Stream<Item = reqwest::Result<bytes::Bytes>> + Unpin), buffer: &mut String) -> Option<String> {
    loop {
        if let Some(cut) = buffer.find("\n\n") {
            let chunk: String = buffer.drain(..cut + 2).collect();
            if let Some(data) = chunk.lines().find_map(|l| l.strip_prefix("data:")) {
                return Some(data.trim().to_string());
            }
            continue;
        }
        let bytes = tokio::time::timeout(std::time::Duration::from_secs(5), stream.next())
            .await
            .expect("the stream said nothing in 5s")?
            .ok()?;
        buffer.push_str(&String::from_utf8_lossy(&bytes));
    }
}

/// An event stream that dropped is opened again, and events reach it — the
/// browser's own reconnect used to get 409 for good.
#[tokio::test]
async fn a_dropped_event_stream_reopens_and_still_receives() {
    let served = serve(Admission::Token).await;
    let http = client();
    let credential = split_handshake(&http, &served.base, json!({})).await;
    let url = format!("{}/events/host?token={credential}", served.base);

    let first = http.get(&url).send().await.unwrap();
    assert_eq!(first.status(), 200);
    drop(first);
    // Let the server see the reader go.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    let again = http.get(&url).send().await.unwrap();
    assert_eq!(again.status(), 200, "the stream could not be opened again");
    let mut stream = again.bytes_stream();
    assert_eq!(served.hub.broadcast(r#"{"after":"reconnect"}"#).await, 1);
    let mut buffer = String::new();
    assert_eq!(next_event(&mut stream, &mut buffer).await.as_deref(), Some(r#"{"after":"reconnect"}"#));
}

/// Revoking a device ends all of its channels at once: its split credential
/// is refused, its event stream ends, its WebSocket is closed with the reason
/// — and another device's channels go on.
#[tokio::test]
async fn revoking_a_device_ends_all_of_its_channels() {
    let served = serve(Admission::PairedDevice).await;
    let http = client();
    let phone = pair(&served.devices, "PHONE42");
    let laptop = pair(&served.devices, "LAPTOP42");

    let credential = split_handshake(&http, &served.base, proof(&http, &served.base, &phone).await).await;
    assert_eq!(rpc(&http, &served.base, &credential).await.0, 200);
    let mut events = http
        .get(format!("{}/events/session?token={credential}", served.base))
        .send()
        .await
        .unwrap()
        .bytes_stream();

    let (mut socket, _) = tokio_tungstenite::connect_async(&served.ws).await.unwrap();
    let handshake = json!({"jsonrpc": "2.0", "id": 1, "method": "harnix.handshake",
        "params": hello("single_duplex", proof(&http, &served.base, &phone).await)});
    socket.send(tokio_tungstenite::tungstenite::Message::text(handshake.to_string())).await.unwrap();
    let accepted = socket.next().await.unwrap().unwrap().into_text().unwrap();
    assert!(accepted.contains("\"credential\""), "{accepted}");

    let other = split_handshake(&http, &served.base, proof(&http, &served.base, &laptop).await).await;

    assert!(served.devices.revoke(&phone.id));
    assert_eq!(served.channels.revoke_device(&phone.id), 2);

    // The credential, at once.
    let (status, body) = rpc(&http, &served.base, &credential).await;
    assert_eq!(status, 401, "{body}");
    assert_eq!(body["error"]["code"], harnix_contract::codes::HANDSHAKE_REFUSED);
    // The event stream ends.
    let mut buffer = String::new();
    assert_eq!(next_event(&mut events, &mut buffer).await, None);
    // The socket is closed, saying why.
    let closed = tokio::time::timeout(std::time::Duration::from_secs(5), socket.next())
        .await
        .expect("the socket stayed open");
    match closed {
        Some(Ok(tokio_tungstenite::tungstenite::Message::Close(Some(frame)))) => {
            assert_eq!(u16::from(frame.code), 1008);
            assert!(frame.reason.contains("revoked"), "{}", frame.reason);
        }
        other => panic!("not a close frame: {other:?}"),
    }
    // And a revoked device cannot come back.
    let refused = http
        .post(format!("{}/handshake", served.base))
        .json(&hello("split_streams", proof(&http, &served.base, &phone).await))
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 401);

    // Another device is untouched.
    assert_eq!(rpc(&http, &served.base, &other).await.0, 200);
    // The hub forgot both of the revoked one's clients.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(served.hub.removed().len(), 2);
}

/// A credential that was never issued is a 401 with the JSON-RPC reason.
#[tokio::test]
async fn an_unknown_credential_is_unauthorized() {
    let served = serve(Admission::Token).await;
    let http = client();
    let (status, body) = rpc(&http, &served.base, "no-such-credential").await;
    assert_eq!(status, 401);
    assert_eq!(body["error"]["code"], harnix_contract::codes::HANDSHAKE_REFUSED);
    let stream = http.get(format!("{}/events/host?token=nope", served.base)).send().await.unwrap();
    assert_eq!(stream.status(), 401);
}

/// The split topology checks the credential before it reads the frame (`docs/harnix-ext.md` §21.1):
/// a request without a good credential is a 401 whatever its body, answered under the request's id
/// when a small body gives one, and with a good credential a frame with no method or that is not
/// JSON is refused under its own code.
#[tokio::test]
async fn the_split_topology_checks_the_credential_before_the_frame() {
    let served = serve(Admission::Token).await;
    let http = client();
    let credential = split_handshake(&http, &served.base, json!({})).await;
    let post = |query: String, body: String| {
        let http = http.clone();
        let url = format!("{}/rpc{query}", served.base);
        async move {
            let response = http.post(url).header("content-type", "application/json").body(body).send().await.unwrap();
            (response.status().as_u16(), response.json::<Value>().await.unwrap())
        }
    };
    let no_method = json!({"jsonrpc": "2.0", "id": 7, "params": {}}).to_string();
    for query in ["".to_string(), "?token=no-such-credential".to_string()] {
        let (status, body) = post(query.clone(), no_method.clone()).await;
        assert_eq!((status, body["id"].clone()), (401, json!(7)), "{query}: {body}");
        assert_eq!(body["error"]["code"], harnix_contract::codes::HANDSHAKE_REFUSED, "{body}");
        let (status, body) = post(query.clone(), "{not json".into()).await;
        assert_eq!((status, body["id"].clone()), (401, Value::Null), "{query}: {body}");
    }
    let good = format!("?token={credential}");
    let (status, body) = post(good.clone(), no_method).await;
    assert_eq!((status, body["id"].clone()), (200, json!(7)), "{body}");
    assert_eq!(body["error"]["code"], harnix_contract::codes::INVALID_REQUEST, "{body}");
    let (status, body) = post(good, "{not json".into()).await;
    assert_eq!((status, body["id"].clone()), (200, Value::Null), "{body}");
    assert_eq!(body["error"]["code"], harnix_contract::codes::PARSE_ERROR, "{body}");
    let ping = json!({"jsonrpc": "2.0", "id": 8, "method": "harnix.ping", "params": {}}).to_string();
    for query in ["".to_string(), "?token=no-such-credential".to_string()] {
        let (status, body) = post(query.clone(), ping.clone()).await;
        assert_eq!((status, body["id"].clone()), (401, json!(8)), "{query}: {body}");
        assert_eq!(body["error"]["code"], harnix_contract::codes::HANDSHAKE_REFUSED, "{body}");
    }
}

/// Shutting down: the listener stops accepting, open channels are told and
/// end, and the server returns — an open event stream does not hold it up.
#[tokio::test]
async fn shutting_down_stops_the_listener_and_ends_the_channels() {
    let mut served = serve(Admission::Token).await;
    let http = client();
    let credential = split_handshake(&http, &served.base, json!({})).await;
    let mut events = http
        .get(format!("{}/events/host?token={credential}", served.base))
        .send()
        .await
        .unwrap()
        .bytes_stream();
    let (mut socket, _) = tokio_tungstenite::connect_async(&served.ws).await.unwrap();
    let handshake = json!({"jsonrpc": "2.0", "id": 1, "method": "harnix.handshake", "params": hello("single_duplex", json!({}))});
    socket.send(tokio_tungstenite::tungstenite::Message::text(handshake.to_string())).await.unwrap();
    socket.next().await.unwrap().unwrap();

    let _ = served.stop.take().unwrap().send(());
    served.channels.end_all().await;
    let finished = tokio::time::timeout(std::time::Duration::from_secs(5), &mut served.server)
        .await
        .expect("the server did not finish");
    finished.unwrap().expect("a requested stop is not an error");

    let mut buffer = String::new();
    assert_eq!(next_event(&mut events, &mut buffer).await, None);
    match socket.next().await {
        Some(Ok(tokio_tungstenite::tungstenite::Message::Close(Some(frame)))) => assert_eq!(u16::from(frame.code), 1001),
        other => panic!("not a close frame: {other:?}"),
    }
    assert!(http.get(format!("{}/challenge", served.base)).send().await.is_err(), "still accepting");
}

/// A call that panics behind the gate is answered, on both topologies — not a
/// promise that never settles.
#[tokio::test]
async fn a_call_that_panics_is_answered_with_an_error() {
    let served = serve(Admission::Token).await;
    let http = client();
    let credential = split_handshake(&http, &served.base, json!({})).await;
    let response = http
        .post(format!("{}/rpc?token={credential}", served.base))
        .json(&json!({"jsonrpc": "2.0", "id": 7, "method": "test.panic", "params": {}}))
        .send()
        .await
        .unwrap();
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["error"]["code"], harnix_contract::codes::INTERNAL_ERROR, "{body}");

    let (mut socket, _) = tokio_tungstenite::connect_async(&served.ws).await.unwrap();
    let handshake = json!({"jsonrpc": "2.0", "id": 1, "method": "harnix.handshake", "params": hello("single_duplex", json!({}))});
    socket.send(tokio_tungstenite::tungstenite::Message::text(handshake.to_string())).await.unwrap();
    socket.next().await.unwrap().unwrap();
    let call = json!({"jsonrpc": "2.0", "id": 2, "method": "test.panic", "params": {}});
    socket.send(tokio_tungstenite::tungstenite::Message::text(call.to_string())).await.unwrap();
    let reply = tokio::time::timeout(std::time::Duration::from_secs(5), socket.next())
        .await
        .expect("no answer")
        .unwrap()
        .unwrap()
        .into_text()
        .unwrap();
    let reply: Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(reply["id"], 2);
    assert_eq!(reply["error"]["code"], harnix_contract::codes::INTERNAL_ERROR, "{reply}");
}

/// The client a call is for is the credential's, carried beside the params on both topologies:
/// nothing a request puts in its params says which client it is.
#[tokio::test]
async fn the_client_comes_from_the_credential_not_the_params() {
    let served = serve(Admission::Token).await;
    let http = client();
    let credential = split_handshake(&http, &served.base, json!({})).await;
    let posed = json!({"jsonrpc": "2.0", "id": 7, "method": "test.who", "params": {"client": 99}});
    let body: Value = http
        .post(format!("{}/rpc?token={credential}", served.base))
        .json(&posed)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let split = body["result"]["client"].as_u64().expect("a split call has its handshake's client");

    let (mut socket, _) = tokio_tungstenite::connect_async(&served.ws).await.unwrap();
    let handshake = json!({"jsonrpc": "2.0", "id": 1, "method": "harnix.handshake", "params": hello("single_duplex", json!({}))});
    socket.send(tokio_tungstenite::tungstenite::Message::text(handshake.to_string())).await.unwrap();
    socket.next().await.unwrap().unwrap();
    socket.send(tokio_tungstenite::tungstenite::Message::text(posed.to_string())).await.unwrap();
    let reply = tokio::time::timeout(std::time::Duration::from_secs(5), socket.next())
        .await
        .expect("no answer")
        .unwrap()
        .unwrap()
        .into_text()
        .unwrap();
    let reply: Value = serde_json::from_str(&reply).unwrap();
    let duplex = reply["result"]["client"].as_u64().expect("a socket call has its handshake's client");
    assert_ne!(split, duplex, "two handshakes, two clients");
    assert!(split != 99 && duplex != 99, "{split} {duplex}");
}

/// A frame refused before the gate, and an error from behind it, read the same on both
/// topologies: the same code, message and id, and `data` whole.
#[tokio::test]
async fn both_topologies_refuse_and_answer_alike() {
    let served = serve(Admission::Token).await;
    let http = client();
    let credential = split_handshake(&http, &served.base, json!({})).await;
    let split = |frame: Value| {
        let http = http.clone();
        let url = format!("{}/rpc?token={credential}", served.base);
        async move { http.post(url).json(&frame).send().await.unwrap().json::<Value>().await.unwrap() }
    };

    let (mut socket, _) = tokio_tungstenite::connect_async(&served.ws).await.unwrap();
    let handshake = json!({"jsonrpc": "2.0", "id": 1, "method": "harnix.handshake", "params": hello("single_duplex", json!({}))});
    socket.send(tokio_tungstenite::tungstenite::Message::text(handshake.to_string())).await.unwrap();
    socket.next().await.unwrap().unwrap();
    let mut duplex = async |frame: Value| -> Value {
        socket.send(tokio_tungstenite::tungstenite::Message::text(frame.to_string())).await.unwrap();
        let reply = tokio::time::timeout(std::time::Duration::from_secs(5), socket.next())
            .await
            .expect("no answer")
            .unwrap()
            .unwrap();
        serde_json::from_str(&reply.into_text().unwrap()).unwrap()
    };

    let no_method = json!({"jsonrpc": "2.0", "id": 5, "params": {}});
    let (a, b) = (split(no_method.clone()).await, duplex(no_method).await);
    assert_eq!(a, b);
    assert_eq!(a["id"], 5);
    assert_eq!(a["error"]["code"], harnix_contract::codes::INVALID_REQUEST);

    let busy = json!({"jsonrpc": "2.0", "id": 6, "method": "test.busy", "params": {}});
    let (a, b) = (split(busy.clone()).await, duplex(busy).await);
    assert_eq!(a, b);
    assert_eq!(a["error"]["data"]["turn"], "t1", "{a}");

    // A handshake for the other topology is refused on each, saying where it is established.
    let wrong = http
        .post(format!("{}/handshake", served.base))
        .json(&hello("single_duplex", json!({})))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(wrong["error"]["code"], harnix_contract::codes::HANDSHAKE_REFUSED, "{wrong}");
    assert!(wrong["error"]["message"].as_str().unwrap().contains("own connection"), "{wrong}");
    let (mut other, _) = tokio_tungstenite::connect_async(&served.ws).await.unwrap();
    let handshake = json!({"jsonrpc": "2.0", "id": 9, "method": "harnix.handshake", "params": hello("split_streams", json!({}))});
    other.send(tokio_tungstenite::tungstenite::Message::text(handshake.to_string())).await.unwrap();
    let refused: Value = serde_json::from_str(&other.next().await.unwrap().unwrap().into_text().unwrap()).unwrap();
    assert_eq!(refused["id"], 9);
    assert_eq!(refused["error"]["code"], harnix_contract::codes::HANDSHAKE_REFUSED, "{refused}");
    assert!(refused["error"]["message"].as_str().unwrap().contains("POST /handshake"), "{refused}");
}

/// A page's call through the shell's bridge names its extension in `"$ext"`: taken out of the
/// params, into the call's context; a malformed one is the caller's mistake.
#[test]
fn the_bridges_extension_is_taken_out_of_the_params() {
    let cx = || harnix_kernel::CallContext::root(harnix_contract::Subject::device("d"), None);
    let (cx1, params) = super::on_behalf_of(cx(), serde_json::json!({"$ext": "acme.notes", "x": 1})).unwrap();
    assert_eq!(cx1.on_behalf_of.as_ref().map(|e| e.as_str()), Some("acme.notes"));
    assert_eq!(params, serde_json::json!({"x": 1}));
    let (plain, _) = super::on_behalf_of(cx(), serde_json::json!({"x": 1})).unwrap();
    assert!(plain.on_behalf_of.is_none());
    let e = super::on_behalf_of(cx(), serde_json::json!({"$ext": "Not Ok"})).unwrap_err();
    assert_eq!(e.code, harnix_contract::codes::INVALID_PARAMS);
}


// ---- what a request may cost before it is admitted, pairing, and long-lived connections ----

/// A body that sends `sent` bytes and then neither ends nor fails: whoever reads it to the end
/// waits for good.
fn stalled_body(sent: usize) -> reqwest::Body {
    let first = futures::stream::once(async move { Ok::<_, std::io::Error>(bytes::Bytes::from(vec![b'x'; sent])) });
    reqwest::Body::wrap_stream(first.chain(futures::stream::pending()))
}

const SHORTLY: std::time::Duration = std::time::Duration::from_secs(5);

/// A bulk store with one grant, `ok`, good any number of times.
struct OneGrant(std::path::PathBuf);

#[async_trait::async_trait]
impl crate::BulkStore for OneGrant {
    async fn claim(&self, token: &str) -> Option<(std::path::PathBuf, usize)> {
        (token == "ok").then(|| (self.0.clone(), 1024 * 1024))
    }
}

/// A grant that is not good is refused before its body is read: the answer comes while the body is
/// still unfinished, so nothing of it was held.
#[tokio::test]
async fn an_upload_without_a_grant_is_refused_before_its_body_is_read() {
    let served = serve(Admission::Token).await;
    let response = tokio::time::timeout(
        SHORTLY,
        client().post(format!("{}/upload?token=nope", served.base)).body(stalled_body(1 << 20)).send(),
    )
    .await
    .expect("the answer waited for the body")
    .unwrap();
    assert_eq!(response.status(), 403);
}

/// A request without a good credential is read no further than a handshake could be.
#[tokio::test]
async fn an_unadmitted_rpc_is_answered_without_reading_its_body_to_the_end() {
    let served = serve(Admission::Token).await;
    for url in ["/rpc?token=nope", "/respond"] {
        let response = tokio::time::timeout(
            SHORTLY,
            client().post(format!("{}{url}", served.base)).body(stalled_body(1 << 20)).send(),
        )
        .await
        .unwrap_or_else(|_| panic!("{url}: the answer waited for the body"))
        .unwrap();
        assert_eq!(response.status(), 401, "{url}");
    }
}

/// A handshake, a pairing and a launch link carry a small body or none: past 64 KiB they are
/// refused.
#[tokio::test]
async fn an_unadmitted_body_is_small() {
    let served = serve(Admission::Token).await;
    let big = vec![b' '; crate::UNAUTHENTICATED_BODY_BYTES + 1];
    for path in ["/handshake", "/pair"] {
        let response = client()
            .post(format!("{}{path}", served.base))
            .header("content-type", "application/json")
            .body(big.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 413, "{path}");
    }
}

/// An upload under its grant lands whole, and over it is refused and leaves no file.
#[tokio::test]
async fn an_upload_is_streamed_to_disk_under_its_grants_ceiling() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in.bin");
    let served = serve_with(Admission::Token, Arc::new(OneGrant(path.clone())), Default::default()).await;
    let url = format!("{}/upload?token=ok", served.base);
    let body = vec![7u8; 300 * 1024];
    let answer: Value = client().post(&url).body(body.clone()).send().await.unwrap().json().await.unwrap();
    assert_eq!(answer["path"], path.display().to_string());
    assert_eq!(std::fs::read(&path).unwrap(), body);
    let response = client().post(&url).body(vec![0u8; 1024 * 1024 + 1]).send().await.unwrap();
    assert_eq!(response.status(), 413);
    assert!(!path.exists(), "a refused upload left its partial file");
}

/// At most eight bodies are read at once; the ninth is told to come back, and a slot is free again
/// once a body ends.
#[tokio::test]
async fn uploads_in_flight_are_capped_for_the_process() {
    let dir = tempfile::tempdir().unwrap();
    let served = serve_with(Admission::Token, Arc::new(OneGrant(dir.path().join("in.bin"))), Default::default()).await;
    let url = format!("{}/upload?token=ok", served.base);
    let mut held = Vec::new();
    for _ in 0..crate::MAX_UPLOADS_IN_FLIGHT {
        let request = client().post(&url).body(stalled_body(10)).send();
        held.push(tokio::spawn(request));
    }
    // Let the eight reach the server and start reading.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let ninth = tokio::time::timeout(SHORTLY, client().post(&url).body(vec![1u8; 10]).send())
        .await
        .expect("no answer")
        .unwrap();
    assert_eq!(ninth.status(), 503);
    for h in held {
        h.abort();
    }
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let again = client().post(&url).body(vec![1u8; 10]).send().await.unwrap();
    assert_eq!(again.status(), 200);
}

async fn pair_with(http: &reqwest::Client, base: &str, origin: Option<&str>, code: &str) -> reqwest::Response {
    let mut request = http.post(format!("{base}/pair")).json(&json!({"token": TOKEN, "code": code, "public_key": "pk"}));
    if let Some(origin) = origin {
        request = request.header("origin", origin);
    }
    request.send().await.unwrap()
}

/// `/pair` refuses a browser page from another origin and takes a client that sends none.
#[tokio::test]
async fn pairing_refuses_a_foreign_origin_and_takes_no_origin() {
    let served = serve(Admission::PairedDevice).await;
    served.devices.begin_pairing("ABC123", "laptop", std::time::SystemTime::now());
    let http = client();
    let refused = pair_with(&http, &served.base, Some("https://evil.example"), "ABC123").await;
    assert_eq!(refused.status(), 403);
    let paired = pair_with(&http, &served.base, None, "ABC123").await;
    assert_eq!(paired.status(), 200, "{}", paired.text().await.unwrap());
}

/// Wrong guesses cost the source, not the window: after several, the code still pairs once the
/// source's pause is over, and the pause is real (an immediate retry is told to wait).
#[tokio::test]
async fn wrong_guesses_do_not_burn_the_pairing_window() {
    let served = serve(Admission::PairedDevice).await;
    served.devices.begin_pairing("ABC123", "first device", std::time::SystemTime::now());
    let http = client();
    for _ in 0..3 {
        assert_eq!(pair_with(&http, &served.base, None, "WRONG1").await.status(), 401);
    }
    let paused = pair_with(&http, &served.base, None, "ABC123").await;
    assert_eq!(paused.status(), 429);
    assert!(paused.headers().contains_key("retry-after"));
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    let paired = pair_with(&http, &served.base, None, "ABC123").await;
    assert_eq!(paired.status(), 200, "the window was burned: {}", paired.text().await.unwrap());
}

fn quick(ping_every: u64, idle: u64) -> crate::ws::Keepalive {
    crate::ws::Keepalive {
        ping_every: std::time::Duration::from_millis(ping_every),
        idle: std::time::Duration::from_millis(idle),
    }
}

/// A connection that answers nothing is closed once it has been silent for the idle time, and one
/// that is answering pings is not.
#[tokio::test]
async fn a_silent_websocket_is_closed_and_a_live_one_is_not() {
    let served = serve_with(Admission::Token, Arc::new(NoBulk), quick(100, 400)).await;
    // The first never reads, so its pings go unanswered.
    let (mut silent, _) = tokio_tungstenite::connect_async(&served.ws).await.unwrap();
    // The second reads, and so answers every ping.
    let (mut live, _) = tokio_tungstenite::connect_async(&served.ws).await.unwrap();
    let keep_reading = tokio::spawn(async move {
        let mut pings = 0;
        while let Some(Ok(message)) = live.next().await {
            if matches!(message, tokio_tungstenite::tungstenite::Message::Ping(_)) {
                pings += 1;
            }
        }
        pings
    });
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    // The silent one is gone: what is left to read is the end.
    let ended = tokio::time::timeout(SHORTLY, async {
        loop {
            match silent.next().await {
                None | Some(Err(_)) | Some(Ok(tokio_tungstenite::tungstenite::Message::Close(_))) => return,
                Some(Ok(_)) => {}
            }
        }
    })
    .await;
    assert!(ended.is_ok(), "a silent connection was kept");
    assert!(!keep_reading.is_finished(), "a connection that answers pings was closed");
    keep_reading.abort();
}

/// A credential has sixteen calls at once on `/rpc`, as a connection has on the socket; the
/// seventeenth is `BUSY`.
#[tokio::test]
async fn the_split_topologys_rpc_has_the_same_in_flight_cap() {
    struct Slow;
    #[async_trait::async_trait]
    impl Dispatch for Slow {
        async fn call(&self, _cx: CallContext, method: &str, _params: Value) -> Result<Value, RpcError> {
            if method == "test.slow" {
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            }
            Ok(json!({}))
        }
    }
    let hub = Arc::new(FakeHub::default());
    let (router, _, _) = crate::assemble(
        Arc::new(Slow),
        hub,
        Arc::new(NoBulk),
        Arc::new(harnix_authz::Devices::default()),
        Config {
            topologies: vec![harnix_contract::Topology::SplitStreams],
            token: TOKEN.into(),
            face: Face::Headless,
            tls: None,
            admission: Admission::Token,
            max_upload_bytes: 1024,
            browser: BrowserAdmission::PageToken,
            links: Arc::new(LaunchLinks::default()),
            extra_origins: Vec::new(),
        },
        Extensions::default(),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await });
    let http = client();
    let credential = split_handshake(&http, &base, json!({})).await;
    let slow = json!({"jsonrpc": "2.0", "id": 1, "method": "test.slow", "params": {}});
    let calls: Vec<_> = (0..harnix_contract::MAX_IN_FLIGHT)
        .map(|_| {
            let request = http.post(format!("{base}/rpc?token={credential}")).json(&slow).send();
            tokio::spawn(request)
        })
        .collect();
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let over = http.post(format!("{base}/rpc?token={credential}")).json(&slow).send().await.unwrap();
    assert_eq!(over.status(), 429);
    let body: Value = over.json().await.unwrap();
    assert_eq!(body["error"]["code"], harnix_contract::codes::BUSY, "{body}");
    for call in calls {
        call.abort();
    }
}

/// Lets every admitted subject reach every extension route.
struct AnyRoute;

impl harnix_kernel::RouteDecider for AnyRoute {
    fn decide_route(&self, _subject: &harnix_contract::Subject, _ext: &str, _path: &str) -> Result<(), RpcError> {
        Ok(())
    }
}

/// The page from a directory, and an extension `acme` serving a module under `/ext/acme/ui/`, as the
/// one serving engine packages' interface modules does.
async fn serve_page(browser: BrowserAdmission) -> (String, Arc<LaunchLinks>, tempfile::TempDir) {
    let ui = tempfile::tempdir().unwrap();
    std::fs::write(
        ui.path().join("index.html"),
        r#"<!doctype html><meta name="harnix-token" content="__HARNIX_TOKEN__">"#,
    )
    .unwrap();
    let links = Arc::new(LaunchLinks::default());
    let modules = axum::Router::new().route("/ui/{*rest}", axum::routing::get(|| async { "export function register() {}" }));
    let (router, _, _) = crate::assemble_with(
        Arc::new(Echo),
        Arc::new(FakeHub::default()),
        Arc::new(NoBulk),
        Arc::new(harnix_authz::Devices::default()),
        Config {
            topologies: vec![harnix_contract::Topology::SingleDuplex],
            token: TOKEN.into(),
            face: Face::Directory(ui.path().to_path_buf()),
            tls: None,
            admission: Admission::Token,
            max_upload_bytes: 1024,
            browser,
            links: links.clone(),
            extra_origins: Vec::new(),
        },
        Extensions {
            routes: vec![crate::ExtRoutes { id: "acme".into(), router: modules }],
            route_gate: Some(Arc::new(AnyRoute)),
            packages: None,
        },
        crate::ws::Keepalive::default(),
    );
    let (bound_tx, bound_rx) = tokio::sync::oneshot::channel::<Vec<SocketAddr>>();
    let addrs = [SocketAddr::from(([127, 0, 0, 1], 0))];
    tokio::spawn(async move {
        crate::serve_with(&addrs, router, None, move |bound| { let _ = bound_tx.send(bound); }, std::future::pending::<()>()).await
    });
    let addr = bound_rx.await.expect("bound")[0];
    (format!("http://{addr}"), links, ui)
}

/// The session cookie a response sets, whole (`harnix_session=…; Path=/; …`).
fn set_cookie(response: &reqwest::Response) -> Option<String> {
    response
        .headers()
        .get_all(axum::http::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with(&format!("{}=", crate::launch::COOKIE)))
        .map(str::to_string)
}

/// A package's interface module is imported by its bare address: the page that carries the token
/// also holds the session cookie, and the module route takes that instead of a `?token=`.
#[tokio::test]
async fn the_page_sets_the_session_cookie_and_a_module_route_takes_it() {
    let (base, _links, _ui) = serve_page(BrowserAdmission::PageToken).await;
    let http = client();
    let module = format!("{base}/ext/acme/ui/rows/rows.js");
    // Without a credential: refused.
    assert_eq!(http.get(&module).send().await.unwrap().status(), 401);

    let page = http.get(format!("{base}/")).send().await.unwrap();
    assert_eq!(page.status(), 200);
    let cookie = set_cookie(&page).expect("the page sets the session cookie");
    for attribute in ["Path=/", "HttpOnly", "SameSite=Strict"] {
        assert!(cookie.contains(attribute), "{cookie}");
    }
    assert!(page.text().await.unwrap().contains(TOKEN));
    let pair = cookie.split(';').next().unwrap().to_string();

    // With it: the module.
    let answered = http.get(&module).header("cookie", &pair).send().await.unwrap();
    assert_eq!(answered.status(), 200);
    // A cookie this process did not issue is nothing.
    let guessed = http.get(&module).header("cookie", format!("{}=guess", crate::launch::COOKIE)).send().await.unwrap();
    assert_eq!(guessed.status(), 401);
    // Every load of the page hands out the same one: loading it does not grow what is kept.
    let again = set_cookie(&http.get(format!("{base}/")).send().await.unwrap()).unwrap();
    assert_eq!(again.split(';').next().unwrap(), pair);
}

/// Under launch links the page is still refused without a session, and sets no cookie itself.
#[tokio::test]
async fn under_launch_links_the_page_hands_out_no_cookie() {
    let (base, links, _ui) = serve_page(BrowserAdmission::LaunchLink).await;
    let http = client();
    let refused = http.get(format!("{base}/")).send().await.unwrap();
    assert_eq!(refused.status(), 401);
    assert!(set_cookie(&refused).is_none());
    let code = links.mint(std::time::SystemTime::now());
    let redeemed = http.get(format!("{base}/auth/{code}")).send().await.unwrap();
    let pair = set_cookie(&redeemed).unwrap().split(';').next().unwrap().to_string();
    let page = http.get(format!("{base}/")).header("cookie", &pair).send().await.unwrap();
    assert_eq!(page.status(), 200);
    assert!(set_cookie(&page).is_none());
    let module = http.get(format!("{base}/ext/acme/ui/rows/rows.js")).header("cookie", &pair).send().await.unwrap();
    assert_eq!(module.status(), 200);
}
