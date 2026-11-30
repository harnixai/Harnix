//! The keys of the model providers this process's own engine took from the product's `main`.
//!
//! The engine asks for a provider's key when it builds that provider's client — at its start, and
//! on a reload — and this asks the product over the extension wire each time (`provider_key`).
//! The product answers nothing before the process's `proc.hello`, which comes after its engine is
//! up: until then there is no key, and the process has its engine read its settings again once
//! the product took the hello ([`WireKeys::open`]).
//! What comes back is held in memory only, by the engine: nothing is written into the run
//! directory, which the package can read, and nothing goes into the environment its commands get.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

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
}

impl WireKeys {
    /// Asking `product`, on `runtime` (this process's, which has more than one thread).
    pub(crate) fn new(product: Arc<dyn Kernel>, runtime: tokio::runtime::Handle) -> Self {
        Self { product, runtime, open: AtomicBool::new(false) }
    }

    /// The product took the hello: from now on a key is asked of it.
    pub(crate) fn open(&self) {
        self.open.store(true, Ordering::Release);
    }
}

impl KeyLookup for WireKeys {
    fn key(&self, provider: &str) -> Result<Option<String>, String> {
        if !self.open.load(Ordering::Acquire) {
            return Ok(None);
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
        let keys = Arc::new(WireKeys::new(Arc::new(Product), tokio::runtime::Handle::current()));
        assert_eq!(keys.key("ds").unwrap(), None, "the product answers nothing before the hello");
        keys.open();
        assert_eq!(keys.key("ds").unwrap().as_deref(), Some("sk-ds"));
        assert_eq!(keys.key("cc").unwrap(), None);
        assert!(keys.key("mine").unwrap_err().contains("not inherited"));
        let off = keys.clone();
        let from_a_thread = std::thread::spawn(move || off.key("ds")).join().unwrap();
        assert_eq!(from_a_thread.unwrap().as_deref(), Some("sk-ds"));
        assert!(!format!("{keys:?}").contains("sk-"));
    }
}
