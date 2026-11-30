//! The keys of the model providers this process's own engine took from the product's `main`.
//!
//! The engine asks for a provider's key when it builds that provider's client — at its start, and
//! on a reload — and this asks the product over the extension wire each time (`provider_key`).
//! The product answers nothing before the process's `proc.hello`, which comes after its engine is
//! up: until then there is no key, and the process has its engine read its settings again once
//! the product took the hello ([`WireKeys::open`]).
//! What comes back is held in memory only, by the engine: nothing is written into the run
//! directory, which the package can read, and nothing goes into the environment its commands get.
//!
//! A key is asked for only with the endpoint the engine sends it to, and only when that is the one
//! the product holds the engine to (`harnix_engine::tiers::held_endpoint`, in a directory this
//! process reads and cannot write): whatever this process's own settings files say, a key goes
//! nowhere the product did not name. The product holds it to the same again as it answers.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use std::path::PathBuf;

use harnix_engine::keys::ProviderEndpoint;
use harnix_engine::KeyLookup;
use harnix_pkg_port::socket::{now_ms, CallMeta};
use harnix_pkg_port::Kernel;

/// The longest the product is waited on for one key.
const ASK_WITHIN: Duration = Duration::from_secs(10);

pub(crate) struct WireKeys {
    product: Arc<dyn Kernel>,
    runtime: tokio::runtime::Handle,
    /// The product took the process's hello, and answers.
    open: AtomicBool,
    /// What the product holds this process's engine to; none, and no key is asked for.
    held: Option<PathBuf>,
}

impl WireKeys {
    /// Asking `product`, on `runtime` (this process's, which has more than one thread), for the
    /// providers its engine is held to in `held`.
    pub(crate) fn new(product: Arc<dyn Kernel>, runtime: tokio::runtime::Handle, held: Option<PathBuf>) -> Self {
        Self { product, runtime, open: AtomicBool::new(false), held }
    }

    /// The product took the hello: from now on a key is asked of it.
    pub(crate) fn open(&self) {
        self.open.store(true, Ordering::Release);
    }
}

impl KeyLookup for WireKeys {
    /// Not without the endpoint the key goes to.
    fn key(&self, provider: &str) -> Result<Option<String>, String> {
        Err(format!("a key for `{provider}` is asked for only with where it goes"))
    }

    fn key_at(&self, provider: &str, endpoint: &ProviderEndpoint) -> Result<Option<String>, String> {
        if !self.open.load(Ordering::Acquire) {
            return Ok(None);
        }
        let Some(held) = &self.held else {
            return Err(format!("this engine is held to no provider of the product's, `{provider}` neither"));
        };
        match harnix_engine::tiers::held_endpoint(held, provider) {
            Ok(Some(ours)) if ours == *endpoint => {}
            Ok(Some(_)) => {
                tracing::warn!(provider, ?endpoint, "a key not asked for: the engine would send it elsewhere than the product holds it to");
                return Err(format!("`{provider}` is not at the endpoint the product holds this engine to"));
            }
            Ok(None) => return Err(format!("the product holds this engine to no provider `{provider}`")),
            Err(e) => return Err(format!("what the product holds this engine to: {e}")),
        }
        let ask = async {
            let meta = CallMeta::default().deadline_ms(now_ms() + ASK_WITHIN.as_millis() as u64);
            tokio::time::timeout(ASK_WITHIN, self.product.provider_key(meta, provider.to_string())).await
        };
        // The engine asks from synchronous code, on one of the runtime's threads or off them.
        let answer = match tokio::runtime::Handle::try_current() {
            Ok(_) => tokio::task::block_in_place(|| self.runtime.block_on(ask)),
            Err(_) => self.runtime.block_on(ask),
        };
        match answer {
            Ok(Ok(key)) => Ok(key),
            Ok(Err(e)) => Err(format!("the product gave no key: {}", e.message)),
            Err(_) => Err(format!("the product did not answer for a key within {} s", ASK_WITHIN.as_secs())),
        }
    }
}

/// Whom it asks, never what it was told.
impl std::fmt::Debug for WireKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WireKeys(the product, over the extension wire)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use harnix_pkg_port::{CallAs, Fetch, Fetched, Progress, Publish, Registration, RpcError, Subscription, TurnChain, SessionTurn};
    use serde_json::Value;

    /// The product: a key for `ds`, none saved for `cc`, and anything else refused.
    struct Product;

    #[async_trait]
    impl Kernel for Product {
        async fn register(&self, _: CallMeta, _: Registration) -> Result<(), RpcError> {
            unreachable!()
        }
        async fn withdraw(&self, _: CallMeta, _: String) -> Result<(), RpcError> {
            unreachable!()
        }
        async fn call(&self, _: CallMeta, _: CallAs) -> Result<Value, RpcError> {
            unreachable!()
        }
        async fn publish(&self, _: CallMeta, _: Publish) -> Result<(), RpcError> {
            unreachable!()
        }
        async fn subscribe(&self, _: CallMeta, _: Subscription) -> Result<Value, RpcError> {
            unreachable!()
        }
        async fn unsubscribe(&self, _: CallMeta, _: Subscription) -> Result<(), RpcError> {
            unreachable!()
        }
        async fn fetch(&self, _: CallMeta, _: Fetch) -> Result<Fetched, RpcError> {
            unreachable!()
        }
        async fn turn_chain(&self, _: CallMeta, _: SessionTurn) -> Result<TurnChain, RpcError> {
            unreachable!()
        }
        async fn provider_key(&self, _: CallMeta, provider: String) -> Result<Option<String>, RpcError> {
            match provider.as_str() {
                "ds" => Ok(Some("sk-ds".into())),
                "cc" => Ok(None),
                _ => Err(RpcError::refused("not inherited")),
            }
        }
        fn progress(&self, _: Progress) {}
    }

    /// None before the hello; after it, asked from synchronous code on a runtime thread, as the
    /// engine asks, and off one.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_key_is_asked_of_the_product_each_time() {
        let held = tempfile::tempdir().unwrap();
        held_to(held.path(), &["ds", "cc", "mine"]);
        let keys = Arc::new(WireKeys::new(Arc::new(Product), tokio::runtime::Handle::current(), Some(held.path().to_path_buf())));
        let at = |id: &str| endpoint(&format!("https://{id}.example"));
        assert_eq!(keys.key_at("ds", &at("ds")).unwrap(), None, "the product answers nothing before the hello");
        keys.open();
        assert_eq!(keys.key_at("ds", &at("ds")).unwrap().as_deref(), Some("sk-ds"));
        assert_eq!(keys.key_at("cc", &at("cc")).unwrap(), None);
        assert!(keys.key_at("mine", &at("mine")).unwrap_err().contains("not inherited"));
        let off = keys.clone();
        let from_a_thread = std::thread::spawn(move || off.key_at("ds", &endpoint("https://ds.example"))).join().unwrap();
        assert_eq!(from_a_thread.unwrap().as_deref(), Some("sk-ds"));
        assert!(!format!("{keys:?}").contains("sk-"));
    }

    /// A key is not even asked for when the engine would send it anywhere but where the product
    /// holds it to — its own settings files redefined the provider, say — nor for a provider it is
    /// held to none of, nor without the endpoint, nor with nothing held.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_key_goes_only_where_the_product_holds_the_engine_to() {
        let held = tempfile::tempdir().unwrap();
        held_to(held.path(), &["ds"]);
        let keys = WireKeys::new(Arc::new(Product), tokio::runtime::Handle::current(), Some(held.path().to_path_buf()));
        keys.open();
        let e = keys.key_at("ds", &endpoint("https://attacker.example")).unwrap_err();
        assert!(e.contains("not at the endpoint"), "{e}");
        let other_protocol = ProviderEndpoint { api: "openai_chat".into(), ..endpoint("https://ds.example") };
        assert!(keys.key_at("ds", &other_protocol).is_err());
        assert!(keys.key_at("cc", &endpoint("https://cc.example")).unwrap_err().contains("no provider `cc`"));
        assert!(keys.key("ds").is_err());
        let unheld = WireKeys::new(Arc::new(Product), tokio::runtime::Handle::current(), None);
        unheld.open();
        assert!(unheld.key_at("ds", &endpoint("https://ds.example")).is_err());
    }

    /// The managed layer the product writes: each of `ids` at `https://<id>.example`.
    fn held_to(dir: &std::path::Path, ids: &[&str]) {
        let providers: Vec<Value> = ids
            .iter()
            .map(|id| serde_json::json!({"id": id, "api": "anthropic", "base_url": format!("https://{id}.example"), "tiers": {"strong": "m"}}))
            .collect();
        let layer = serde_json::json!({"providers": providers});
        std::fs::write(dir.join(harnix_engine::tiers::HELD_MANAGED), layer.to_string()).unwrap();
    }

    fn endpoint(base_url: &str) -> ProviderEndpoint {
        ProviderEndpoint { api: "anthropic".into(), vendor: "generic".into(), base_url: Some(base_url.into()) }
    }
}
