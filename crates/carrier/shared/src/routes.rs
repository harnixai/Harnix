//! What a package serves over HTTP, under `/ext/<id>/`: its carrier's route of its descriptor,
//! made here and given which packages the carrier runs ([`Hosted`]).
//!
//! `GET /ext/<id>/ui/<file>` — a running package's interface: the modules a trusted publisher's
//! runs in the page, same-origin, so the page can `import()` them; and the pages (and their
//! scripts, styles, images) the shell's isolated frames load (`harnix_pkg::surface`). Only
//! files of a package that is running, only under its `ui/`; like the page's own files, served
//! without a credential. Every one carries [`FRAME_CSP`]: a frame's page has no network, no
//! plugins, no nested frames, and loads only what its own package has.

use std::sync::Arc;

use harnix_ext::http::{full, status, Body, Method, Request, Response, RouteContext, RouteHandler, StatusCode};

use crate::registry::Loaded;

/// The policy every file under `/ext/<id>/ui/` is served with (it is a document's that matters: a
/// module the page imports runs under the page's own). What a frame's page may load is its
/// package's files and inline styles; it may not connect anywhere (`connect-src 'none'`: its data
/// comes over the shell's bridge), submit a form anywhere, frame anything, or be framed by
/// anything but this page. Its sandbox (`allow-scripts allow-forms`, no `allow-same-origin`) is the
/// shell's; together they make it an opaque origin that cannot read the page's token, storage or
/// cookies. (`allow-forms` is for a form's `submit` event, which never fires without it; where a
/// form may submit to is `form-action 'none'`.) Neither stops it navigating itself away; the
/// page's `frame-src 'self'` keeps it to this origin, and the shell empties a frame that does.
pub const FRAME_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
     img-src 'self' data: blob:; font-src 'self'; connect-src 'none'; frame-src 'none'; \
     form-action 'none'; base-uri 'none'; frame-ancestors 'self'; sandbox allow-scripts allow-forms";

/// What the route needs of a carrier: which packages run.
pub trait Hosted: Send + Sync + 'static {
    /// The running package `id`.
    fn running(&self, id: &str) -> Option<Arc<Loaded>>;
}

/// The package a request under `/ext/<id>/` is for, while it runs: the extension the route was
/// declared by.
fn package_of(cx: &RouteContext, hosted: &dyn Hosted) -> Option<Arc<Loaded>> {
    hosted.running(cx.ext().id().as_str())
}

/// `/ext/<id>/ui/<file>`.
pub struct UiFiles<H>(Arc<H>);

impl<H: Hosted> UiFiles<H> {
    pub fn new(hosted: Arc<H>) -> Self {
        Self(hosted)
    }
}

#[async_trait::async_trait]
impl<H: Hosted> RouteHandler for UiFiles<H> {
    async fn handle(&self, cx: RouteContext, req: Request<Body>) -> Response<Body> {
        if req.method() != Method::GET && req.method() != Method::HEAD {
            return status(StatusCode::METHOD_NOT_ALLOWED, "read-only");
        }
        let Some(package) = package_of(&cx, &*self.0) else {
            return status(StatusCode::NOT_FOUND, "no such package is running");
        };
        let file = req.uri().path().trim_start_matches('/').strip_prefix("ui/").unwrap_or_default().to_string();
        if !harnix_pkg::manifest::safe_relative(&file) {
            return status(StatusCode::NOT_FOUND, "not found");
        }
        match tokio::fs::read(package.root.join("ui").join(&file)).await {
            Ok(bytes) => {
                let mut response = Response::new(full(bytes));
                let headers = response.headers_mut();
                for (name, value) in [
                    (http::header::CONTENT_TYPE, content_type(&file)),
                    (http::header::CACHE_CONTROL, "no-store"),
                    (http::header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                    (http::header::CONTENT_SECURITY_POLICY, FRAME_CSP),
                    (http::header::REFERRER_POLICY, "no-referrer"),
                ] {
                    headers.insert(name, http::HeaderValue::from_static(value));
                }
                response
            }
            Err(_) => status(StatusCode::NOT_FOUND, "not found"),
        }
    }
}

fn content_type(file: &str) -> &'static str {
    match file.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::FRAME_CSP;

    /// The CSP's sandbox is the frame's own attribute (`ui/packages/shell/src/surfaces/frame.tsx`): a page
    /// opened on its own gets the same opaque origin, never the shell's.
    #[test]
    fn the_policy_sandboxes_the_page_as_the_frame_is() {
        let sandbox = FRAME_CSP.split(';').map(str::trim).find(|d| d.starts_with("sandbox")).expect("a sandbox directive");
        let tokens: Vec<&str> = sandbox.split_whitespace().skip(1).collect();
        assert_eq!(tokens, ["allow-scripts", "allow-forms"]);
    }
}

/// What the inbound route needs of a carrier: which packages run, and the host a request goes to
/// (woken first, where a package is let go while idle).
#[async_trait::async_trait]
pub trait InboundHost: Send + Sync + 'static {
    /// The running package `id`.
    fn running(&self, id: &str) -> Option<Arc<Loaded>>;

    /// The host a request for `id` goes to; `None` when it is not running.
    async fn control(&self, id: &str) -> Option<Arc<dyn harnix_pkg_port::Control>>;

    /// Held for as long as a request is in flight: what keeps an idle timer from letting the
    /// package go.
    fn hold<'a>(&'a self, _id: &str) -> Box<dyn Send + 'a> {
        Box::new(())
    }
}

/// A carrier's [`crate::provider::ControlSource`] as the host of inbound requests: the package's
/// process woken if it was let go while idle.
pub struct ViaSource<C>(pub Arc<C>);

#[async_trait::async_trait]
impl<C: crate::provider::ControlSource> InboundHost for ViaSource<C> {
    fn running(&self, id: &str) -> Option<Arc<Loaded>> {
        self.0.roster().get(id)
    }

    async fn control(&self, id: &str) -> Option<Arc<dyn harnix_pkg_port::Control>> {
        self.0.for_call(id).await
    }

    fn hold<'a>(&'a self, id: &str) -> Box<dyn Send + 'a> {
        self.0.hold(id)
    }
}

/// Where a refused request is put on the record: `(what, why)`, as `ExtensionHandle::refused`
/// takes them.
pub type Audit = Arc<dyn Fn(&str, &'static str) + Send + Sync>;

/// The largest answer a route's backend may give back, in bytes.
const MAX_ANSWER: usize = 1024 * 1024;

/// What the backend may not say about an answer: what is the product's to set on a page it serves
/// from its own origin, and what would let a package set cookies or open the answer to another
/// origin.
const OWN_HEADERS: &[&str] = &[
    "content-security-policy",
    "content-security-policy-report-only",
    "x-content-type-options",
    "referrer-policy",
    "cache-control",
    "set-cookie",
    "set-cookie2",
    "content-length",
    "transfer-encoding",
    "connection",
    "keep-alive",
    "upgrade",
    "access-control-allow-origin",
    "access-control-allow-credentials",
    "access-control-allow-headers",
    "access-control-allow-methods",
    "access-control-expose-headers",
    "strict-transport-security",
];

/// What a request carries that is Harnix's own and must not reach a package.
const CREDENTIAL_HEADERS: &[&str] = &["authorization", "proxy-authorization", "cookie"];

/// The answer's page policy: whatever the backend sends is shown as a page with no rights — an
/// opaque origin, no scripts, no network — so a package's answer cannot act as this origin.
const ANSWER_CSP: &str = "default-src 'none'; sandbox";

/// `/ext/<id>/route<path>`: the inbound HTTP the package's manifest declares (`[[route]]`), turned
/// into a call of its backend, `route:<name>`, from nobody (the backend is told the caller is
/// anonymous: the request carried no Harnix credential, and the ones that might — `Authorization`,
/// `Cookie` — are not passed on).
///
/// Decided here, before the backend hears of a request, and each refusal put on the record by
/// what the manifest declared: a path no route has (404), a method it does not take (405), a body
/// past the route's `max_body_kb` (413), refused unread when the request says so up front. The
/// backend's answer is `{status, headers?, body?}` or `{status, headers?, body_b64}`; the page
/// policy, `nosniff` and `no-store` are the product's ([`OWN_HEADERS`]).
pub struct Inbound {
    package: String,
    routes: Vec<harnix_pkg::manifest::Route>,
    host: Arc<dyn InboundHost>,
    audit: Audit,
}

impl Inbound {
    pub fn new(package: &str, routes: Vec<harnix_pkg::manifest::Route>, host: Arc<dyn InboundHost>, audit: Audit) -> Self {
        Self { package: package.to_string(), routes, host, audit }
    }

    /// The request as the route table has it: refused, or answered by the backend.
    pub async fn serve(&self, req: Request<Body>) -> Response<Body> {
        use base64::Engine as _;
        let (parts, body) = req.into_parts();
        let path = parts.uri.path().strip_prefix("/route").unwrap_or_default().to_string();
        let on_path: Vec<&harnix_pkg::manifest::Route> = self.routes.iter().filter(|r| r.path == path).collect();
        if on_path.is_empty() {
            (self.audit)("route.unknown", "a path no route of the package declares");
            return status(StatusCode::NOT_FOUND, "no such route");
        }
        let Some(route) = on_path.iter().find(|r| r.methods.iter().any(|m| m == parts.method.as_str())) else {
            (self.audit)("route.method", "a method the route does not take");
            let allow: Vec<&str> = on_path.iter().flat_map(|r| r.methods.iter().map(String::as_str)).collect();
            let mut response = status(StatusCode::METHOD_NOT_ALLOWED, "that method is not taken here");
            if let Ok(value) = http::HeaderValue::from_str(&allow.join(", ")) {
                response.headers_mut().insert(http::header::ALLOW, value);
            }
            return response;
        };
        let cap = route.max_body_kb as usize * 1024;
        let declared = parts.headers.get(http::header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<usize>().ok());
        if declared.is_some_and(|n| n > cap) {
            (self.audit)("route.size", "a body past the route's max_body_kb");
            return status(StatusCode::PAYLOAD_TOO_LARGE, "the body is larger than this route takes");
        }
        let bytes = match read_within(body, cap).await {
            Ok(bytes) => bytes,
            Err(Unread::TooLarge) => {
                (self.audit)("route.size", "a body past the route's max_body_kb");
                return status(StatusCode::PAYLOAD_TOO_LARGE, "the body is larger than this route takes");
            }
            Err(Unread::Broken) => return status(StatusCode::BAD_REQUEST, "the body could not be read"),
        };
        let Some(package) = self.host.running(&self.package) else {
            return status(StatusCode::SERVICE_UNAVAILABLE, "the package is not running");
        };
        let _held = self.host.hold(&self.package);
        let Some(control) = self.host.control(&self.package).await else {
            return status(StatusCode::SERVICE_UNAVAILABLE, "the package is not running");
        };
        let headers: Vec<[String; 2]> = parts
            .headers
            .iter()
            .filter(|(name, _)| !CREDENTIAL_HEADERS.contains(&name.as_str()))
            .filter_map(|(name, value)| Some([name.as_str().to_string(), value.to_str().ok()?.to_string()]))
            .collect();
        let params = serde_json::json!({
            "method": parts.method.as_str(),
            "path": route.path,
            "query": parts.uri.query().unwrap_or(""),
            "headers": headers,
            "body_b64": base64::engine::general_purpose::STANDARD.encode(&bytes),
        });
        tracing::info!(package = %self.package, route = %route.name, method = %parts.method, bytes = bytes.len(), "an inbound request");
        let call = harnix_pkg_port::MethodCall {
            package: self.package.clone(),
            method: harnix_pkg::manifest::route_method(&route.name),
            caller: harnix_pkg_port::Subject::Kernel,
            params,
        };
        let meta = harnix_pkg_port::CallMeta::default().with_deadline(Some(now_ms() + package.timeout.as_millis() as u64));
        match control.call_method(meta, call).await {
            Ok(answer) => answer_of(&answer),
            Err(e) => {
                tracing::warn!(package = %self.package, route = %route.name, error = %e.message, "a route's backend did not answer");
                status(StatusCode::BAD_GATEWAY, "the package did not answer")
            }
        }
    }
}

/// Why a request's body was not read.
enum Unread {
    TooLarge,
    Broken,
}

/// The body, read only as far as `cap` bytes: one byte more and it is refused, however it was
/// sent.
async fn read_within(mut body: Body, cap: usize) -> Result<Vec<u8>, Unread> {
    use http_body_util::BodyExt;

    let mut bytes = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| Unread::Broken)?;
        if let Some(data) = frame.data_ref() {
            if bytes.len() + data.len() > cap {
                return Err(Unread::TooLarge);
            }
            bytes.extend_from_slice(data);
        }
    }
    Ok(bytes)
}

/// Wall-clock milliseconds since the Unix epoch, as a call's deadline counts.
fn now_ms() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// The backend's answer as a response: its status, its headers but the product's own, its body.
fn answer_of(answer: &serde_json::Value) -> Response<Body> {
    use base64::Engine as _;

    let bad = || status(StatusCode::BAD_GATEWAY, "the package's answer is not one a route may give");
    let Some(code) = answer["status"].as_u64().and_then(|s| u16::try_from(s).ok()).and_then(|s| StatusCode::from_u16(s).ok()) else {
        return bad();
    };
    if code.is_informational() {
        return bad();
    }
    let body: Vec<u8> = match (answer["body_b64"].as_str(), answer["body"].as_str()) {
        (Some(b64), _) => match base64::engine::general_purpose::STANDARD.decode(b64) {
            Ok(bytes) => bytes,
            Err(_) => return bad(),
        },
        (None, Some(text)) => text.as_bytes().to_vec(),
        (None, None) => Vec::new(),
    };
    if body.len() > MAX_ANSWER {
        return bad();
    }
    let mut response = Response::new(full(body));
    *response.status_mut() = code;
    let headers = response.headers_mut();
    for pair in answer["headers"].as_array().into_iter().flatten() {
        let (Some(name), Some(value)) = (pair[0].as_str(), pair[1].as_str()) else { return bad() };
        let (Ok(name), Ok(value)) = (http::HeaderName::from_bytes(name.as_bytes()), http::HeaderValue::from_str(value)) else {
            return bad();
        };
        if !OWN_HEADERS.contains(&name.as_str()) {
            headers.append(name, value);
        }
    }
    for (name, value) in [
        (http::header::CONTENT_SECURITY_POLICY, ANSWER_CSP),
        (http::header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (http::header::CACHE_CONTROL, "no-store"),
        (http::header::REFERRER_POLICY, "no-referrer"),
    ] {
        headers.insert(name, http::HeaderValue::from_static(value));
    }
    response
}

#[async_trait::async_trait]
impl RouteHandler for Inbound {
    async fn handle(&self, _cx: RouteContext, req: Request<Body>) -> Response<Body> {
        self.serve(req).await
    }
}

#[cfg(test)]
mod inbound_tests {
    use std::path::PathBuf;
    use std::sync::Mutex;

    use harnix_pkg::manifest::{Interface, Route};
    use harnix_pkg::signature::Trust;
    use harnix_pkg_port::{
        CallMeta, Control, HookCall, HookReply, MethodCall, Place, Placement, RpcError, SessionTurn, Start, Started, Stop,
        ToolCall, ToolReply, TopicValue, TurnChain, Unplace,
    };
    use http_body_util::BodyExt;
    use serde_json::{json, Value};

    use super::*;
    use crate::registry::DEFAULT_TIMEOUT;
    use crate::tools::EventScope;

    /// A host that remembers each call and answers every one with `answer`.
    struct Backend {
        calls: Mutex<Vec<MethodCall>>,
        answer: Result<Value, RpcError>,
    }

    fn unused<T>() -> Result<T, RpcError> {
        Err(RpcError::new(harnix_ext::codes::INTERNAL_ERROR, "not in this test"))
    }

    #[async_trait::async_trait]
    impl Control for Backend {
        async fn place(&self, _: CallMeta, _: Place) -> Result<Placement, RpcError> {
            unused()
        }
        async fn unplace(&self, _: CallMeta, _: Unplace) -> Result<Value, RpcError> {
            unused()
        }
        async fn start(&self, _: CallMeta, _: Start) -> Result<Started, RpcError> {
            unused()
        }
        async fn stop(&self, _: CallMeta, _: Stop) -> Result<(), RpcError> {
            unused()
        }
        async fn forget(&self, _: CallMeta, _: String) -> Result<(), RpcError> {
            unused()
        }
        async fn status(&self, _: CallMeta, _: String) -> Result<Value, RpcError> {
            unused()
        }
        async fn call_method(&self, _: CallMeta, call: MethodCall) -> Result<Value, RpcError> {
            self.calls.lock().unwrap().push(call);
            self.answer.clone()
        }
        async fn deliver(&self, _: CallMeta, _: TopicValue) -> Result<(), RpcError> {
            unused()
        }
        async fn call_tool(&self, _: CallMeta, _: ToolCall) -> Result<ToolReply, RpcError> {
            unused()
        }
        async fn hook(&self, _: CallMeta, _: HookCall) -> Result<HookReply, RpcError> {
            unused()
        }
        async fn cancel(&self, _: CallMeta, _: String) -> Result<(), RpcError> {
            Ok(())
        }
        async fn shutdown(&self, _: CallMeta, _: String) -> Result<(), RpcError> {
            Ok(())
        }
        fn turn_started(&self, _: TurnChain) {}
        fn turn_settled(&self, _: SessionTurn) {}
    }

    struct Host(Arc<Backend>);

    #[async_trait::async_trait]
    impl InboundHost for Host {
        fn running(&self, id: &str) -> Option<Arc<Loaded>> {
            Some(Arc::new(Loaded {
                id: id.into(),
                version: "1.0.0".into(),
                title: None,
                root: PathBuf::new(),
                component: true,
                events: EventScope::None,
                tools: Vec::new(),
                ui: Vec::new(),
                interface: Interface::default(),
                surfaces: Vec::new(),
                trust: Trust::parse("unsigned"),
                backend_spaces: Vec::new(),
                inline: Value::Null,
                prompt_spaces: Vec::new(),
                timeout: DEFAULT_TIMEOUT,
            }))
        }
        async fn control(&self, _: &str) -> Option<Arc<dyn Control>> {
            Some(self.0.clone())
        }
    }

    fn route(name: &str, path: &str, methods: &[&str], kb: u32) -> Route {
        Route { name: name.into(), path: path.into(), methods: methods.iter().map(|m| m.to_string()).collect(), max_body_kb: kb }
    }

    fn rig(answer: Result<Value, RpcError>) -> (Inbound, Arc<Backend>, Arc<Mutex<Vec<String>>>) {
        let backend = Arc::new(Backend { calls: Mutex::new(Vec::new()), answer });
        let refused = Arc::new(Mutex::new(Vec::new()));
        let seen = refused.clone();
        let audit: Audit = Arc::new(move |what, _| seen.lock().unwrap().push(what.to_string()));
        let routes = vec![route("hook", "/hooks/a", &["POST"], 1), route("feed", "/feed", &["GET", "POST"], 1)];
        (Inbound::new("acme.a", routes, Arc::new(Host(backend.clone())), audit), backend, refused)
    }

    fn request(method: &str, uri: &str, body: &str, extra: &[(&str, &str)]) -> Request<Body> {
        let mut builder = Request::builder().method(method).uri(uri);
        for (name, value) in extra {
            builder = builder.header(*name, *value);
        }
        builder.body(full(body.to_string())).unwrap()
    }

    async fn text(response: Response<Body>) -> String {
        String::from_utf8(response.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap()
    }

    #[tokio::test]
    async fn a_path_or_method_the_manifest_does_not_declare_is_refused_before_the_backend_hears_of_it() {
        let (inbound, backend, refused) = rig(Ok(json!({"status": 200})));
        let unknown = inbound.serve(request("POST", "/route/hooks/b", "", &[])).await;
        assert_eq!(unknown.status(), StatusCode::NOT_FOUND);
        let wrong = inbound.serve(request("GET", "/route/hooks/a", "", &[])).await;
        assert_eq!(wrong.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(wrong.headers()["allow"], "POST");
        // Past the ui's own prefix is no route either.
        assert_eq!(inbound.serve(request("POST", "/ui/hooks/a", "", &[])).await.status(), StatusCode::NOT_FOUND);
        assert!(backend.calls.lock().unwrap().is_empty());
        assert_eq!(refused.lock().unwrap().as_slice(), ["route.unknown", "route.method", "route.unknown"]);
    }

    #[tokio::test]
    async fn a_body_past_the_routes_limit_is_refused_whether_it_says_so_or_not() {
        let (inbound, backend, refused) = rig(Ok(json!({"status": 200})));
        let big = "x".repeat(1025);
        let declared = inbound.serve(request("POST", "/route/hooks/a", &big, &[("content-length", "1025")])).await;
        assert_eq!(declared.status(), StatusCode::PAYLOAD_TOO_LARGE);
        let undeclared = inbound.serve(request("POST", "/route/hooks/a", &big, &[])).await;
        assert_eq!(undeclared.status(), StatusCode::PAYLOAD_TOO_LARGE);
        let fits = inbound.serve(request("POST", "/route/hooks/a", &"x".repeat(1024), &[])).await;
        assert_eq!(fits.status(), StatusCode::OK);
        assert_eq!(backend.calls.lock().unwrap().len(), 1, "only the body that fit reached the backend");
        assert_eq!(refused.lock().unwrap().as_slice(), ["route.size", "route.size"]);
    }

    #[tokio::test]
    async fn the_backend_is_asked_as_the_route_with_no_credential_of_harnixs_and_its_answer_is_held_to_a_page_with_no_rights() {
        let answer = json!({
            "status": 202,
            "headers": [["content-type", "text/html"], ["x-mine", "1"], ["set-cookie", "a=b"], ["content-security-policy", "default-src *"],
                        ["access-control-allow-origin", "*"], ["cache-control", "public"]],
            "body": "<script>alert(1)</script>",
        });
        let (inbound, backend, refused) = rig(Ok(answer));
        let req = request(
            "POST",
            "/route/hooks/a?x=1&y=2",
            "hello",
            &[("x-github-event", "push"), ("authorization", "Bearer secret"), ("cookie", "harnix_session=secret")],
        );
        let response = inbound.serve(req).await;
        assert_eq!(response.status(), StatusCode::ACCEPTED);
        let h = response.headers().clone();
        assert_eq!(h["x-mine"], "1");
        assert_eq!(h["content-type"], "text/html");
        assert!(h.get("set-cookie").is_none() && h.get("access-control-allow-origin").is_none(), "{h:?}");
        assert_eq!(h["content-security-policy"], "default-src 'none'; sandbox");
        assert_eq!((h["x-content-type-options"].to_str().unwrap(), h["cache-control"].to_str().unwrap()), ("nosniff", "no-store"));
        assert_eq!(text(response).await, "<script>alert(1)</script>");
        let calls = backend.calls.lock().unwrap();
        assert_eq!(calls[0].method, "route:hook");
        assert_eq!(calls[0].params["method"], "POST");
        assert_eq!((calls[0].params["path"].clone(), calls[0].params["query"].clone()), (json!("/hooks/a"), json!("x=1&y=2")));
        assert_eq!(calls[0].params["body_b64"], "aGVsbG8=");
        let names: Vec<&str> = calls[0].params["headers"].as_array().unwrap().iter().map(|p| p[0].as_str().unwrap()).collect();
        assert_eq!(names, ["x-github-event"], "a credential of the product's went to the package: {names:?}");
        assert!(refused.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_backend_that_fails_or_answers_what_no_route_may_is_a_bad_gateway() {
        for answer in [
            Err(RpcError::new(harnix_ext::codes::INTERNAL_ERROR, "boom")),
            Ok(json!({"status": 99})),
            Ok(json!({"status": "ok"})),
            Ok(json!({"status": 200, "headers": [["bad header", "x"]]})),
            Ok(json!({"status": 200, "body_b64": "!!!"})),
        ] {
            let (inbound, _, _) = rig(answer.clone());
            let response = inbound.serve(request("POST", "/route/hooks/a", "", &[])).await;
            assert_eq!(response.status(), StatusCode::BAD_GATEWAY, "{answer:?}");
        }
        let (inbound, _, _) = rig(Ok(json!({"status": 204})));
        let ok = inbound.serve(request("POST", "/route/hooks/a", "", &[])).await;
        assert_eq!((ok.status(), text(ok).await.as_str()), (StatusCode::NO_CONTENT, ""));
    }
}
