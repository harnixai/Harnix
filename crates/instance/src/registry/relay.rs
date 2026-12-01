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
//!   provider's API (its files, its batches, an assistant's threads);
//! - its method is the one that call takes.
//!
//! It then goes out with the key of the provider it matched — `main`'s variable for it, else the
//! product's key store — in the header that protocol takes, after every credential, cookie and
//! hop-by-hop header the process put on it is taken off; its body as it came. Redirects are not
//! followed: the place a redirect names was matched against nothing. The answer comes back as the
//! carrier takes it, a few pieces ahead at most, and stops when the carrier lets go of it. The
//! key never leaves this process. How much one process may send at once, and how large, the
//! carrier holds it to (`harnix_pkg_port::MODEL_STREAMS_MAX`, `MODEL_BODY_MAX`).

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

/// The model calls of each protocol a relayed request may make: the method, and the path after
/// the endpoint's own — with `/v1` before it when the endpoint does not end in it.
fn calls(api: &str) -> &'static [(&'static str, &'static str)] {
    match api {
        "anthropic" => &[("POST", "/messages"), ("POST", "/messages/count_tokens"), ("GET", "/models")],
        "openai_chat" => &[("POST", "/chat/completions"), ("GET", "/models")],
        "openai_responses" => &[("POST", "/responses"), ("GET", "/models")],
        _ => &[],
    }
}

/// Headers the process's request loses: whoever it says it is, and what is the connection's.
const DROPPED: &[&str] = &[
    "authorization",
    "proxy-authorization",
    "x-api-key",
    "api-key",
    "x-goog-api-key",
    "cookie",
    "host",
    "content-length",
    "connection",
    "keep-alive",
    "proxy-connection",
    "transfer-encoding",
    "te",
    "trailer",
    "upgrade",
    "expect",
];

/// The provider `request` goes to, among `providers`, and the URL to send it to; or why it is not
/// sent. Two providers at one endpoint are one only when they have the same id; otherwise the
/// request names neither, and is refused.
pub(crate) fn matched<'a>(providers: &'a [RelayedProvider], request: &ModelRequest) -> Result<(&'a RelayedProvider, Url), String> {
    let url = Url::parse(&request.url).map_err(|_| "its URL does not parse".to_string())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("its URL is not an http(s) URL with a host".into());
    }
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err("its URL carries a user name or a fragment".into());
    }
    let mut found: Vec<&RelayedProvider> = Vec::new();
    let mut deepest = 0;
    for provider in providers {
        let Some(depth) = under(provider, &url, &request.method) else { continue };
        if depth > deepest {
            found.clear();
            deepest = depth;
        }
        if depth == deepest {
            found.push(provider);
        }
    }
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

/// Whether `url` is one of `provider`'s model calls, by `method`: how long its endpoint's path is
/// (the longer, the closer the match), when it is.
fn under(provider: &RelayedProvider, url: &Url, method: &str) -> Option<usize> {
    let base = Url::parse(&provider.base_url).ok()?;
    if base.scheme() != url.scheme() || base.host_str() != url.host_str() || base.port_or_known_default() != url.port_or_known_default() {
        return None;
    }
    let prefix = base.path().trim_end_matches('/');
    let rest = url.path().strip_prefix(prefix)?;
    if !(rest.is_empty() || rest.starts_with('/')) {
        return None;
    }
    let call = calls(&provider.api).iter().any(|(m, path)| {
        *m == method
            && (rest == *path
                || rest == format!("/v1{path}")
                // The endpoint written out whole: `…/v1/messages`.
                || (rest.is_empty() && prefix.ends_with(path)))
    });
    call.then_some(prefix.len() + 1)
}

/// Send `request` to `provider` at `url` with `key`, as the answer is taken.
pub(crate) fn send(provider: &RelayedProvider, url: Url, request: ModelRequest, key: &str) -> Relaying {
    let host = url.host_str().unwrap_or_default();
    let loopback = host == "localhost" || host.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
    let client = clients().get(usize::from(loopback)).expect("two clients");
    let method = reqwest::Method::from_bytes(request.method.as_bytes()).unwrap_or(reqwest::Method::POST);
    let mut builder = client.request(method, url);
    for (name, value) in &request.headers {
        if !DROPPED.contains(&name.to_ascii_lowercase().as_str()) {
            builder = builder.header(name, value);
        }
    }
    builder = match provider.api.as_str() {
        "anthropic" => builder.header("x-api-key", key),
        _ => builder.bearer_auth(key),
    };
    if !request.body.is_empty() {
        builder = builder.body(request.body);
    }
    let (parts, taken) = mpsc::channel(AHEAD);
    tokio::spawn(answer(builder, parts));
    Relaying(taken)
}

/// The proxied client, and one that goes straight to this machine's own addresses: a proxy
/// elsewhere cannot reach them.
fn clients() -> &'static [reqwest::Client; 2] {
    static CLIENTS: OnceLock<[reqwest::Client; 2]> = OnceLock::new();
    CLIENTS.get_or_init(|| {
        let builder = || reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).connect_timeout(CONNECT_WITHIN);
        [builder().build().unwrap_or_default(), builder().no_proxy().build().unwrap_or_default()]
    })
}

/// The answer, onto `parts` as the carrier takes them; stopped as soon as it lets go.
async fn answer(request: reqwest::RequestBuilder, parts: mpsc::Sender<Result<RelayPart, String>>) {
    let sent = tokio::select! {
        _ = parts.closed() => return,
        sent = request.send() => sent,
    };
    let mut response = match sent {
        Ok(response) => response,
        Err(e) => {
            let _ = parts.send(Err(format!("the provider: {}", e.without_url()))).await;
            return;
        }
    };
    let headers = response.headers().iter().filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.to_string()))).collect();
    if parts.send(Ok(RelayPart::Head { status: response.status().as_u16(), headers })).await.is_err() {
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
/// store. Read off the runtime: the keychain may take a moment.
pub(crate) async fn key_of(provider: &RelayedProvider, store: std::sync::Arc<ProviderKeys>) -> Result<String, String> {
    if let Some(key) = provider.api_key_env.as_deref().and_then(|name| std::env::var(name).ok()).filter(|k| !k.is_empty()) {
        return Ok(key);
    }
    let id = provider.id.clone();
    let found = tokio::task::spawn_blocking(move || store.get(&id)).await.map_err(|e| e.to_string())?;
    found?.ok_or_else(|| format!("no key is saved for `{}`", provider.id))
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
    /// whichever way the endpoint is written; the closest endpoint wins.
    #[test]
    fn a_request_goes_to_the_provider_whose_model_call_it_is() {
        let providers = [
            provider("cc", "anthropic", "https://api.anthropic.com"),
            provider("gw", "anthropic", "https://gw.example/anthropic/"),
            provider("gw-v1", "anthropic", "https://gw.example/anthropic/v1/messages"),
            provider("ds", "openai_chat", "https://api.deepseek.com/v1"),
            provider("oa", "openai_responses", "https://api.openai.com"),
            provider("local", "openai_chat", "http://localhost:11434"),
        ];
        assert_eq!(to(&providers, "POST", "https://api.anthropic.com/v1/messages").unwrap(), "cc");
        assert_eq!(to(&providers, "POST", "https://API.Anthropic.com:443/v1/messages?beta=true").unwrap(), "cc");
        assert_eq!(to(&providers, "POST", "https://api.anthropic.com/v1/messages/count_tokens").unwrap(), "cc");
        assert_eq!(to(&providers, "GET", "https://api.anthropic.com/v1/models?limit=1000").unwrap(), "cc");
        assert_eq!(to(&providers, "POST", "https://gw.example/anthropic/v1/messages").unwrap(), "gw-v1", "the closer endpoint");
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
    }

    /// A key from `main`'s variable before the store; none at all is refused, naming the provider.
    #[tokio::test]
    async fn the_key_is_mains_variable_then_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProviderKeys::new(harnix_engine::KeyPlace::File(dir.path().join("keys.json")));
        let mut cc = provider("cc", "anthropic", "https://api.anthropic.com");
        assert!(key_of(&cc, store.clone()).await.unwrap_err().contains("`cc`"));
        store.set("cc", Some("sk-store")).unwrap();
        assert_eq!(key_of(&cc, store.clone()).await.unwrap(), "sk-store");
        cc.api_key_env = Some("HARNIX_TEST_RELAY_UNSET_VARIABLE".into());
        assert_eq!(key_of(&cc, store.clone()).await.unwrap(), "sk-store", "an unset variable falls to the store");
        cc.api_key_env = Some("PATH".into());
        assert_eq!(key_of(&cc, store).await.unwrap(), std::env::var("PATH").unwrap());
    }
}
