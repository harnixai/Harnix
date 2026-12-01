//! Sending an extension's own engine's model requests with the keys of `main`'s providers
//! (`harnix-ext-package.md` §1).
//!
//! That engine is held to `main`'s providers with `"auth": "host"`: it holds none of their keys,
//! and its process hands each of their requests to the product over the extension wire. The
//! process is not taken at its word — a compromised one may hand over any request at all — so a
//! request is sent only when:
//!
//! - its URL is `http(s)`, with no user name or fragment, and under the endpoint of a provider the
//!   engine is held to that `main` has now at the same endpoint (`tiers::relayed_providers`): the
//!   same scheme, host and port, and the endpoint's path followed by one of that protocol's model
//!   calls — sending a message, counting its tokens, listing models — and nothing else of the
//!   provider's API (its files, its batches, an assistant's threads); no other provider of a
//!   different id covers the same call;
//! - its method is the one that call takes, and its query is the call's own (listing models pages)
//!   or what the endpoint was written with — never a key or an override the process chose;
//! - when its process could listen on this machine (no sandbox, or Landlock before ABI 4), it is
//!   not to this machine's own addresses, by name or number: a port the process took there would
//!   receive the key.
//!
//! It then goes out with the key of the provider it matched — `main`'s variable for it, else the
//! product's key store — in the header that protocol takes, with only the headers that protocol's
//! calls use of the ones the process put on it; its body as it came. What a model call may do on
//! that account — the betas it asks for, the files or earlier responses it names — is the body's,
//! and not judged here: the relay bounds where the key goes and which calls, not what a call does.
//! Redirects are not followed: the place a redirect names was matched against nothing. The answer
//! comes back as the carrier takes it, a few pieces ahead at most, and stops when the carrier lets
//! go of it. Each request sent is in the log (`harnix::audit` target): provider, host, path, body
//! size, status. The key never leaves this process. How much one process may send at once, and how
//! large, the carrier holds it to (`harnix_pkg_port::MODEL_STREAMS_MAX`, `MODEL_BODY_MAX`).

use std::net::IpAddr;
use std::sync::OnceLock;
use std::time::Duration;

use harnix_engine::tiers::RelayedProvider;
use harnix_engine::ProviderKeys;
use reqwest::Url;
use tokio::sync::mpsc;

/// A model request of an adopted engine's, as its process handed it over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// What comes of a relayed request, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayPart {
    Head { status: u16, headers: Vec<(String, String)> },
    Data(Vec<u8>),
}

/// Why a relayed request was not sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayRefusal {
    /// It is not one the product sends for this engine: on the record as the process's refusal.
    Refused(String),
    /// The provider it goes to has no key saved.
    NoKey(String),
    /// Its caller's deadline passed while it was being readied: nobody is waiting for it.
    TooLate,
}

/// A relayed request being sent. Dropping it stops the request.
pub struct Relaying(mpsc::Receiver<Result<RelayPart, String>>);

impl Relaying {
    /// The next part; none once it ended, and a failure is the last. A call dropped before it
    /// answers loses nothing.
    pub async fn next(&mut self) -> Option<Result<RelayPart, String>> {
        self.0.recv().await
    }
}

/// Parts sent ahead of the carrier's taking them.
const AHEAD: usize = 2;

/// How long a provider is given to take the connection.
const CONNECT_WITHIN: Duration = Duration::from_secs(30);

/// The model calls of each protocol a relayed request may make: the method, the path after the
/// endpoint's own — with `/v1` before it when the endpoint does not end in it — and the query keys
/// it may carry.
fn calls(api: &str) -> &'static [(&'static str, &'static str, &'static [&'static str])] {
    const PAGES: &[&str] = &["limit", "after_id", "before_id"];
    match api {
        "anthropic" => &[("POST", "/messages", &[]), ("POST", "/messages/count_tokens", &[]), ("GET", "/models", PAGES)],
        "openai_chat" => &[("POST", "/chat/completions", &[]), ("GET", "/models", &[])],
        "openai_responses" => &[("POST", "/responses", &[]), ("GET", "/models", &[])],
        _ => &[],
    }
}

/// The headers of the process's request that go on: what that protocol's calls carry, as Agix's
/// clients send them. Everything else stays behind — whoever it says it is, where it says the
/// request is going, what it overrides.
fn headers(api: &str) -> &'static [&'static str] {
    match api {
        "anthropic" => &["content-type", "accept", "anthropic-version", "anthropic-beta"],
        _ => &["content-type", "accept"],
    }
}

/// Of `sent`, what goes on to a provider of protocol `api`.
pub(crate) fn forwarded(api: &str, sent: &[(String, String)]) -> Vec<(String, String)> {
    let kept = headers(api);
    sent.iter().filter(|(name, _)| kept.contains(&name.to_ascii_lowercase().as_str())).cloned().collect()
}

/// The provider `request` goes to, among `providers`, and the URL to send it to; or why it is not
/// sent. Two providers of different ids that both cover the call — at one endpoint, or one under
/// the other — leave it naming neither, and it is refused.
pub(crate) fn matched<'a>(providers: &'a [RelayedProvider], request: &ModelRequest) -> Result<(&'a RelayedProvider, Url), String> {
    let url = Url::parse(&request.url).map_err(|_| "its URL does not parse".to_string())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("its URL is not an http(s) URL with a host".into());
    }
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err("its URL carries a user name or a fragment".into());
    }
    let found: Vec<&RelayedProvider> = providers.iter().filter(|p| covers(p, &url, &request.method)).collect();
    match found.as_slice() {
        [] => Err(format!(
            "`{} {}` is no model call at the endpoint of a provider of `main`'s it is held to",
            request.method,
            url.host_str().unwrap_or_default()
        )),
        [one, rest @ ..] if rest.iter().all(|p| p.id == one.id) => Ok((one, url)),
        _ => Err(format!("providers of `main`'s share the endpoint at `{}`: a request there names none of them", url.host_str().unwrap_or_default())),
    }
}

/// Whether `url` is one of `provider`'s model calls, by `method`, with the query that call takes.
fn covers(provider: &RelayedProvider, url: &Url, method: &str) -> bool {
    let Ok(base) = Url::parse(&provider.base_url) else { return false };
    if base.scheme() != url.scheme() || base.host_str() != url.host_str() || base.port_or_known_default() != url.port_or_known_default() {
        return false;
    }
    let prefix = base.path().trim_end_matches('/');
    let Some(rest) = url.path().strip_prefix(prefix) else { return false };
    if !(rest.is_empty() || rest.starts_with('/')) {
        return false;
    }
    let written: Vec<(String, String)> = base.query_pairs().into_owned().collect();
    calls(&provider.api).iter().any(|(m, path, keys)| {
        *m == method
            && (rest == *path
                || rest == format!("/v1{path}")
                // The endpoint written out whole: `…/v1/messages`.
                || (rest.is_empty() && prefix.ends_with(path)))
            && url.query_pairs().into_owned().all(|(k, v)| keys.contains(&k.as_str()) || written.contains(&(k, v)))
    })
}

/// Whether `ip` is this machine: a loopback or unspecified address, or one of its interfaces'.
pub(crate) fn this_machine(ip: IpAddr) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        ip => ip,
    };
    ip.is_loopback() || ip.is_unspecified() || interface_addresses().contains(&ip)
}

/// The addresses of this machine's interfaces, as they are now.
pub(crate) fn interface_addresses() -> Vec<IpAddr> {
    let mut found = Vec::new();
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `getifaddrs` fills `list` with a list it allocated, read here and freed below.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return found;
    }
    let mut at = list;
    while !at.is_null() {
        // SAFETY: a node of the list `getifaddrs` gave, which lives until `freeifaddrs`.
        let node = unsafe { &*at };
        if !node.ifa_addr.is_null() {
            // SAFETY: `ifa_addr` points at a socket address of the family it says.
            match unsafe { (*node.ifa_addr).sa_family } as libc::c_int {
                libc::AF_INET => {
                    // SAFETY: an AF_INET address is a `sockaddr_in`.
                    let sin = unsafe { &*(node.ifa_addr as *const libc::sockaddr_in) };
                    found.push(IpAddr::from(sin.sin_addr.s_addr.to_ne_bytes()));
                }
                libc::AF_INET6 => {
                    // SAFETY: an AF_INET6 address is a `sockaddr_in6`.
                    let sin6 = unsafe { &*(node.ifa_addr as *const libc::sockaddr_in6) };
                    found.push(IpAddr::from(sin6.sin6_addr.s6_addr));
                }
                _ => {}
            }
        }
        at = node.ifa_next;
    }
    // SAFETY: the list `getifaddrs` gave, freed once.
    unsafe { libc::freeifaddrs(list) };
    found
}

/// Whether `url`'s host is this machine, by its address or by what its name resolves to now.
pub(crate) async fn names_this_machine(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default().trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = host.parse::<IpAddr>() {
        return this_machine(ip);
    }
    let port = url.port_or_known_default().unwrap_or(443);
    match tokio::net::lookup_host((host, port)).await {
        Ok(found) => found.into_iter().any(|a| this_machine(a.ip())),
        // A name that does not resolve reaches nothing here either.
        Err(_) => false,
    }
}

/// Send `request` to `provider` at `url` with `key`, as the answer is taken; `guarded`, no address
/// of this machine's is connected to, whatever the name resolves to by then. `instance` names the
/// engine in the log.
pub(crate) fn send(instance: &str, provider: &RelayedProvider, url: Url, request: ModelRequest, key: &str, guarded: bool) -> Relaying {
    let host = url.host_str().unwrap_or_default();
    let loopback = host == "localhost" || host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
    let client = &clients()[usize::from(guarded)][usize::from(loopback)];
    let method = reqwest::Method::from_bytes(request.method.as_bytes()).unwrap_or(reqwest::Method::POST);
    let sent = Sent { instance: instance.to_string(), provider: provider.id.clone(), host: host.to_string(), path: url.path().to_string(), bytes: request.body.len() };
    let mut builder = client.request(method, url);
    for (name, value) in forwarded(&provider.api, &request.headers) {
        builder = builder.header(name, value);
    }
    builder = match provider.api.as_str() {
        "anthropic" => builder.header("x-api-key", key),
        _ => builder.bearer_auth(key),
    };
    if !request.body.is_empty() {
        builder = builder.body(request.body);
    }
    let (parts, taken) = mpsc::channel(AHEAD);
    tokio::spawn(answer(builder, parts, sent));
    Relaying(taken)
}

/// What the log keeps of a request sent with a key.
struct Sent {
    instance: String,
    provider: String,
    host: String,
    path: String,
    bytes: usize,
}

/// The proxied client and one that goes straight to this machine's own addresses (a proxy
/// elsewhere cannot reach them); then the same two, guarded: connecting to no address of this
/// machine's.
fn clients() -> &'static [[reqwest::Client; 2]; 2] {
    static CLIENTS: OnceLock<[[reqwest::Client; 2]; 2]> = OnceLock::new();
    CLIENTS.get_or_init(|| {
        let builder = |guarded: bool| {
            let b = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).connect_timeout(CONNECT_WITHIN);
            if guarded {
                b.dns_resolver(std::sync::Arc::new(NotThisMachine))
            } else {
                b
            }
        };
        let pair = |guarded: bool| [builder(guarded).build().unwrap_or_default(), builder(guarded).no_proxy().build().unwrap_or_default()];
        [pair(false), pair(true)]
    })
}

/// Resolves a name, and refuses it when any address it names is this machine's.
struct NotThisMachine;

impl reqwest::dns::Resolve for NotThisMachine {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let found: Vec<std::net::SocketAddr> = tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            if found.iter().any(|a| this_machine(a.ip())) {
                return Err(format!("`{}` is this machine, which the request may not go to", name.as_str()).into());
            }
            Ok(Box::new(found.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// The answer, onto `parts` as the carrier takes them; stopped as soon as it lets go.
async fn answer(request: reqwest::RequestBuilder, parts: mpsc::Sender<Result<RelayPart, String>>, sent: Sent) {
    let sent_now = tokio::select! {
        _ = parts.closed() => return,
        sent = request.send() => sent,
    };
    let mut response = match sent_now {
        Ok(response) => response,
        Err(e) => {
            let e = e.without_url();
            tracing::info!(target: "harnix::audit", instance = %sent.instance, provider = %sent.provider, host = %sent.host, path = %sent.path, bytes = sent.bytes, error = %e, "a model request sent with a provider's key failed");
            let _ = parts.send(Err(format!("the provider: {e}"))).await;
            return;
        }
    };
    let status = response.status().as_u16();
    tracing::info!(target: "harnix::audit", instance = %sent.instance, provider = %sent.provider, host = %sent.host, path = %sent.path, bytes = sent.bytes, status, "a model request sent with a provider's key");
    let headers = response.headers().iter().filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.to_string()))).collect();
    if parts.send(Ok(RelayPart::Head { status, headers })).await.is_err() {
        return;
    }
    loop {
        let piece = tokio::select! {
            _ = parts.closed() => return,
            piece = response.chunk() => piece,
        };
        let part = match piece {
            Ok(Some(data)) => Ok(RelayPart::Data(data.to_vec())),
            Ok(None) => return,
            Err(e) => Err(format!("the provider's answer broke off: {}", e.without_url())),
        };
        let failed = part.is_err();
        if parts.send(part).await.is_err() || failed {
            return;
        }
    }
}

/// `provider`'s key, as `main`'s engine finds it: `main`'s variable for it, else the product's key
/// store. Read off the runtime: the keychain may take a moment. `None` when there is none.
pub(crate) async fn key_of(provider: &RelayedProvider, store: std::sync::Arc<ProviderKeys>) -> Result<Option<String>, String> {
    if let Some(key) = provider.api_key_env.as_deref().and_then(|name| std::env::var(name).ok()).filter(|k| !k.is_empty()) {
        return Ok(Some(key));
    }
    let id = provider.id.clone();
    tokio::task::spawn_blocking(move || store.get(&id)).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(id: &str, api: &str, base_url: &str) -> RelayedProvider {
        RelayedProvider { id: id.into(), api: api.into(), base_url: base_url.into(), api_key_env: None }
    }

    fn request(method: &str, url: &str) -> ModelRequest {
        ModelRequest { method: method.into(), url: url.into(), headers: Vec::new(), body: Vec::new() }
    }

    fn to(providers: &[RelayedProvider], method: &str, url: &str) -> Result<String, String> {
        matched(providers, &request(method, url)).map(|(p, _)| p.id.clone())
    }

    /// A request is matched to a provider by its endpoint, to one of that protocol's model calls,
    /// whichever way the endpoint is written.
    #[test]
    fn a_request_goes_to_the_provider_whose_model_call_it_is() {
        let providers = [
            provider("cc", "anthropic", "https://api.anthropic.com"),
            provider("gw", "anthropic", "https://gw.example/anthropic/"),
            provider("gw-v1", "anthropic", "https://gw2.example/anthropic/v1/messages"),
            provider("ds", "openai_chat", "https://api.deepseek.com/v1"),
            provider("oa", "openai_responses", "https://api.openai.com"),
            provider("local", "openai_chat", "http://localhost:11434"),
        ];
        assert_eq!(to(&providers, "POST", "https://api.anthropic.com/v1/messages").unwrap(), "cc");
        assert_eq!(to(&providers, "POST", "https://API.Anthropic.com:443/v1/messages").unwrap(), "cc");
        assert_eq!(to(&providers, "POST", "https://api.anthropic.com/v1/messages/count_tokens").unwrap(), "cc");
        assert_eq!(to(&providers, "GET", "https://api.anthropic.com/v1/models?limit=1000").unwrap(), "cc");
        assert_eq!(to(&providers, "POST", "https://gw2.example/anthropic/v1/messages").unwrap(), "gw-v1");
        assert_eq!(to(&providers, "POST", "https://gw.example/anthropic/v1/messages").unwrap(), "gw");
        assert_eq!(to(&providers, "POST", "https://gw.example/anthropic/v1/messages/count_tokens").unwrap(), "gw");
        assert_eq!(to(&providers, "POST", "https://api.deepseek.com/v1/chat/completions").unwrap(), "ds");
        assert_eq!(to(&providers, "POST", "https://api.openai.com/v1/responses").unwrap(), "oa");
        assert_eq!(to(&providers, "POST", "http://localhost:11434/v1/chat/completions").unwrap(), "local");
    }

    /// Anything else is refused: another host, port or scheme, a path beside the endpoint's, the
    /// provider's API past its model calls, another method, a user name, another protocol's call.
    #[test]
    fn anything_else_is_refused() {
        let providers = [
            provider("cc", "anthropic", "https://api.anthropic.com"),
            provider("gw", "anthropic", "https://gw.example/anthropic"),
            provider("oa", "openai_chat", "https://api.openai.com/v1"),
        ];
        for (method, url) in [
            ("POST", "https://attacker.example/v1/messages"),
            ("POST", "https://api.anthropic.com.attacker.example/v1/messages"),
            ("POST", "http://api.anthropic.com/v1/messages"),
            ("POST", "https://api.anthropic.com:8443/v1/messages"),
            ("POST", "https://user:pw@api.anthropic.com/v1/messages"),
            ("POST", "https://api.anthropic.com/v1/messages#x"),
            ("POST", "https://gw.example/anthropicx/v1/messages"),
            ("POST", "https://gw.example/other/v1/messages"),
            ("GET", "https://api.anthropic.com/v1/files"),
            ("POST", "https://api.anthropic.com/v1/messages/batches"),
            ("GET", "https://api.anthropic.com/v1/messages/batches/b1/results"),
            ("GET", "https://api.anthropic.com/v1/messages"),
            ("DELETE", "https://api.anthropic.com/v1/models"),
            ("POST", "https://api.anthropic.com/v1/chat/completions"),
            ("GET", "https://api.openai.com/v1/threads/t1/messages"),
            ("POST", "https://api.openai.com/v1/files/../chat/completions/x"),
            ("POST", "file:///v1/messages"),
            // The query is the protocol's own, or nothing: no key, no override the process chose.
            ("POST", "https://api.anthropic.com/v1/messages?beta=true"),
            ("POST", "https://api.anthropic.com/v1/messages?key=x"),
            ("GET", "https://api.anthropic.com/v1/models?limit=10&key=x"),
            ("GET", "https://api.openai.com/v1/models?limit=10"),
            ("POST", "not a url"),
        ] {
            assert!(to(&providers, method, url).is_err(), "{method} {url}");
        }
        assert!(to(&[], "POST", "https://api.anthropic.com/v1/messages").is_err(), "held to none");
        let e = to(&providers, "POST", "https://attacker.example/v1/messages?k=secret").unwrap_err();
        assert!(!e.contains("secret"), "{e}");
    }

    /// Two providers at one endpoint: a request there names neither, unless they are one.
    #[test]
    fn two_providers_at_one_endpoint_are_told_apart_or_refused() {
        let two = [provider("a", "anthropic", "https://gw.example"), provider("b", "anthropic", "https://gw.example/")];
        assert!(to(&two, "POST", "https://gw.example/v1/messages").unwrap_err().contains("share"));
        let one = [provider("a", "anthropic", "https://gw.example"), provider("a", "anthropic", "https://gw.example")];
        assert_eq!(to(&one, "POST", "https://gw.example/v1/messages").unwrap(), "a");
        // Whatever their depth: both cover the call, so it names neither.
        let nested = [provider("a", "anthropic", "https://gw.example"), provider("b", "anthropic", "https://gw.example/v1")];
        assert!(to(&nested, "POST", "https://gw.example/v1/messages").unwrap_err().contains("share"));
    }

    /// The query a model call may carry: listing models pages; a query the endpoint itself was
    /// written with stays as it is.
    #[test]
    fn a_query_is_the_protocols_own_or_the_endpoints() {
        let providers = [provider("cc", "anthropic", "https://api.anthropic.com"), provider("az", "openai_chat", "https://az.example/openai?api-version=2025-01-01")];
        assert_eq!(to(&providers, "GET", "https://api.anthropic.com/v1/models?limit=1000&after_id=m1").unwrap(), "cc");
        assert_eq!(to(&providers, "POST", "https://az.example/openai/chat/completions?api-version=2025-01-01").unwrap(), "az");
        assert!(to(&providers, "POST", "https://az.example/openai/chat/completions?api-version=2024-01-01").is_err());
    }

    /// Only the headers the protocol's calls take go on: nothing the process says of who it is,
    /// where the request is going or what it is overriding.
    #[test]
    fn only_the_protocols_headers_go_on() {
        let sent: Vec<(String, String)> = [
            ("Content-Type", "application/json"),
            ("anthropic-version", "2023-06-01"),
            ("anthropic-beta", "b1"),
            ("x-api-key", "sk-own"),
            ("Authorization", "Bearer sk-own"),
            ("X-HTTP-Method-Override", "DELETE"),
            ("X-Original-URL", "/v1/files"),
            ("X-Forwarded-Host", "elsewhere"),
            ("OpenAI-Organization", "org-x"),
            ("Host", "elsewhere"),
            ("Cookie", "c=1"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let names = |api: &str| forwarded(api, &sent).into_iter().map(|(k, _)| k.to_ascii_lowercase()).collect::<Vec<_>>();
        assert_eq!(names("anthropic"), ["content-type", "anthropic-version", "anthropic-beta"]);
        assert_eq!(names("openai_chat"), ["content-type"]);
    }

    /// This machine's own addresses, by whichever name: what a process that can listen here could
    /// stand behind.
    #[test]
    fn this_machines_own_addresses_are_told() {
        for ip in ["127.0.0.1", "127.9.9.9", "::1", "0.0.0.0", "::", "::ffff:127.0.0.1"] {
            assert!(this_machine(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "2606:4700::1111"] {
            assert!(!this_machine(ip.parse().unwrap()), "{ip}");
        }
        let own = interface_addresses();
        assert!(own.iter().any(|ip| ip.is_loopback()), "{own:?}");
        for ip in own {
            assert!(this_machine(ip), "{ip}");
        }
    }

    /// A key from `main`'s variable before the store, or none.
    #[tokio::test]
    async fn the_key_is_mains_variable_then_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProviderKeys::new(harnix_engine::KeyPlace::File(dir.path().join("keys.json")));
        let mut cc = provider("cc", "anthropic", "https://api.anthropic.com");
        assert_eq!(key_of(&cc, store.clone()).await.unwrap(), None);
        store.set("cc", Some("sk-store")).unwrap();
        assert_eq!(key_of(&cc, store.clone()).await.unwrap().as_deref(), Some("sk-store"));
        cc.api_key_env = Some("HARNIX_TEST_RELAY_UNSET_VARIABLE".into());
        assert_eq!(key_of(&cc, store.clone()).await.unwrap().as_deref(), Some("sk-store"), "an unset variable falls to the store");
        cc.api_key_env = Some("PATH".into());
        assert_eq!(key_of(&cc, store).await.unwrap(), std::env::var("PATH").ok());
    }
}
