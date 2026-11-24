//! The services a host lends its packages.
//!
//! These traits are the seam between this crate and the rest of Harnix: the
//! hub's admission point behind [`VmHost::call`], its topics behind
//! `publish` and `subscribe`, an HTTP client behind [`HttpFetcher`], storage
//! behind [`crate::KvStore`]. The VM checks a request against the
//! package's capabilities *before* handing it to one of these, so an
//! implementation sees only requests that were allowed — and need not, and
//! must not, re-implement those checks with a second answer.
//!
//! Every method names the package asking (`package`, its id), because one
//! implementation serves every package in the process.

use async_trait::async_trait;
use serde_json::Value;
use std::sync::Arc;

/// `host.call-function`: one function of the package's own agent package.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionCall {
    /// The function's name inside the plugin, as the component gave it: the host adds the plugin.
    pub name: String,
    pub input: Value,
    /// The session whose environment it runs in; none runs it outside any session.
    pub session: Option<String>,
    pub writes: bool,
    pub timeout_ms: Option<u32>,
}

/// Harnix, as a package's component sees it.
#[async_trait]
pub trait VmHost: Send + Sync {
    /// `host.call`: call a hub method as `ext:<package>`. Admission (the
    /// manifest's `calls` capability) and audit are the implementation's.
    ///
    /// When the backend makes this call it holds its own instance, so a call
    /// that routes back into the same package's backend cannot be
    /// answered; the VM refuses that one itself rather than deadlock, as long
    /// as the implementation awaits the routed call on the same task.
    async fn call(&self, package: &str, method: &str, params: Value) -> Result<Value, String>;

    /// `host.call`, made while the instance serves the host's call `serving` (the id the host
    /// handed [`crate::PackageVm::handle_as`], [`crate::PackageVm::call_tool`] or
    /// [`crate::PackageVm::on_event_as`]); none for what the backend does on its own. A host that
    /// carries calls between processes names the served call as the new one's parent.
    async fn call_within(&self, package: &str, serving: Option<&str>, method: &str, params: Value) -> Result<Value, String> {
        let _ = serving;
        self.call(package, method, params).await
    }

    /// The backend answers something of its own — a timer firing, a topic value — as `serving`,
    /// an id the VM made for it, until it is told `None`. What it calls meanwhile is made within
    /// `serving` ([`VmHost::call_within`]) and waits on the backend as a method call's would: a
    /// host that sees the call come back into this backend, on another task or from another
    /// process, refuses it by that id instead of letting it wait for itself.
    fn delivering(&self, package: &str, serving: Option<&str>) {
        let _ = (package, serving);
    }

    /// `host.call-function`, made while the instance serves `serving` (as for
    /// [`VmHost::call_within`]). The implementation holds the call to the package's own plugin and
    /// its own space's sessions: the VM has no way to know either. A host with no agent engine
    /// refuses.
    async fn call_function(&self, package: &str, serving: Option<&str>, call: FunctionCall) -> Result<Value, String> {
        let _ = (serving, call);
        Err(format!("this host runs no agent engine for `{package}`'s functions"))
    }

    /// `host.publish`: publish on `<id>.<topic>`.
    fn publish(&self, package: &str, topic: &str, value: Value) -> Result<(), String>;

    /// `host.subscribe` from the backend. Values are delivered back with
    /// [`crate::PackageVm::deliver_topic`]. The VM records the subscription and
    /// undoes it with [`VmHost::unsubscribe`] when the instance that made it
    /// ends, so the implementation never has to track instance lifetimes.
    async fn subscribe(&self, package: &str, topic: &str, params: &Value) -> Result<(), String>;

    async fn unsubscribe(&self, package: &str, topic: &str, params: &Value);

    /// `host.secret`, for a name the package declared in `env`: what the
    /// person running it gave *it* under that name. Never the process's own
    /// environment — a name is not a grant of whatever this process happens
    /// to hold under it (its model key, say). A host that keeps no secrets
    /// for its packages gives none.
    fn secret(&self, package: &str, key: &str) -> Option<String> {
        let _ = (package, key);
        None
    }
}

/// An outgoing HTTP request, as the component made it: its URL not yet judged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Where a package's HTTP goes out, and where its `net` is judged: an
/// implementation refuses a URL whose host the package was not granted, and
/// sends what it judged (`harnix_pkg::egress` is that rule).
///
/// An implementation **must not follow redirects**: the `net` check was made
/// against the URL the component asked for, and a redirect is a second URL
/// nobody checked. A 3xx goes back to the component, which may ask again —
/// and be checked again.
#[async_trait]
pub trait HttpFetcher: Send + Sync {
    async fn fetch(&self, package: &str, request: HttpRequest) -> Result<HttpResponse, String>;
}

/// A fetcher that reaches nothing: for a host that has not wired a client,
/// and for tests.
pub struct NoNetwork;

#[async_trait]
impl HttpFetcher for NoNetwork {
    async fn fetch(&self, _package: &str, _request: HttpRequest) -> Result<HttpResponse, String> {
        Err("this host offers packages no network".into())
    }
}

/// Where a tool call's `host.progress` goes.
pub trait ProgressSink: Send + Sync {
    fn on_progress(&self, call_id: &str, text: &str);
}

/// The services one package's VM uses.
#[derive(Clone)]
pub struct Services {
    pub host: Arc<dyn VmHost>,
    /// This package's own namespace; nothing else should share it.
    pub kv: Arc<dyn crate::KvStore>,
    pub http: Arc<dyn HttpFetcher>,
}
