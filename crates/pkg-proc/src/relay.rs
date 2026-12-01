//! The model requests of this process's own engine, sent by the product.
//!
//! The engine is held to `main`'s providers, each `"auth": "host"`: it holds none of their keys and
//! asks no one for one. It hands each of their requests, every credential header taken off, to
//! [`WireRelay`], which hands it to the product over the extension wire (`proc.model_open`). The
//! product sends it with the key, and only to the endpoint of the provider of `main`'s it is under;
//! the answer comes back as this process reads it (`proc.model_read`), so the product reads no
//! faster than the engine does. The engine letting go of an answer — an interrupted turn — closes
//! it (`proc.model_close`), and the product stops the request. No key is in this process at any
//! time: not in memory, not in its run directory, not in the environment its commands get.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use harnix_engine::{ModelBody, ModelRelay, ModelRequest, ModelResponse, RelayError};
use harnix_pkg_port::socket::{now_ms, CallMeta};
use harnix_pkg_port::{codes, Kernel, ModelOpen, ModelPart, ModelStream, RpcError, MODEL_BODY_MAX, MODEL_READ_WAIT};

/// How long the product is given to answer one call of the relay: a read waits at most
/// [`MODEL_READ_WAIT`] for the answer, and the product cuts a call of the process's at 30 s.
const ANSWER_WITHIN: Duration = Duration::from_secs(25);

const _: () = assert!(MODEL_READ_WAIT.as_secs() < ANSWER_WITHIN.as_secs());

/// The engine's relayed model requests, over the extension wire to the product.
pub(crate) struct WireRelay {
    product: Arc<dyn Kernel>,
}

impl WireRelay {
    pub(crate) fn new(product: Arc<dyn Kernel>) -> Self {
        Self { product }
    }
}

/// Whom it asks.
impl std::fmt::Debug for WireRelay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WireRelay(the product, over the extension wire)")
    }
}

fn meta() -> CallMeta {
    CallMeta::default().deadline_ms(now_ms() + ANSWER_WITHIN.as_millis() as u64)
}

/// The product's refusal is not tried again; anything else — the wire busy, a deadline, the
/// provider's own failure — is the engine's retries to decide.
fn relay_error(e: RpcError) -> RelayError {
    if e.code == codes::REFUSED {
        RelayError::Refused(format!("the product would not send it: {}", e.message))
    } else {
        RelayError::Failed(format!("the product's relay: {}", e.message))
    }
}

#[async_trait::async_trait]
impl ModelRelay for WireRelay {
    /// Sent, and read until its status and headers came.
    async fn open(&self, request: ModelRequest) -> Result<ModelResponse, RelayError> {
        if request.body.len() > MODEL_BODY_MAX {
            return Err(RelayError::Refused(format!("a model request of {} bytes: the product relays one of {} at most", request.body.len(), MODEL_BODY_MAX)));
        }
        let open = ModelOpen {
            method: request.method,
            url: request.url,
            headers: request.headers,
            body_b64: base64::engine::general_purpose::STANDARD.encode(&request.body),
        };
        let stream = self.product.model_open(meta(), open).await.map_err(relay_error)?;
        // From here, a body let go of before its end closes the request.
        let mut body = WireBody { product: self.product.clone(), stream, pending: None, ended: false };
        loop {
            let (part, data) = body.read().await.map_err(relay_error)?;
            if let Some(head) = part.head {
                body.pending = (!data.is_empty()).then_some(data);
                return Ok(ModelResponse { status: head.status, headers: head.headers, body: Box::new(body) });
            }
            if !data.is_empty() {
                return Err(RelayError::Failed("the product's relay sent a body before its status".into()));
            }
            if part.end {
                return Err(RelayError::Failed("the product's relay ended before a status".into()));
            }
        }
    }
}

/// An answer the product is sending, read as the engine reads it.
struct WireBody {
    product: Arc<dyn Kernel>,
    stream: ModelStream,
    /// What came with the status, not yet handed on.
    pending: Option<Vec<u8>>,
    ended: bool,
}

impl WireBody {
    /// One read, its body decoded; an answer that ended or broke off is ended here too.
    async fn read(&mut self) -> Result<(ModelPart, Vec<u8>), RpcError> {
        let part = match self.product.model_read(meta(), self.stream).await {
            Ok(part) => part,
            Err(e) => {
                self.ended = true;
                return Err(e);
            }
        };
        self.ended |= part.end;
        let data = base64::engine::general_purpose::STANDARD
            .decode(&part.data_b64)
            .map_err(|e| RpcError::new(codes::INTERNAL_ERROR, format!("the product's relay: {e}")))?;
        Ok((part, data))
    }
}

#[async_trait::async_trait]
impl ModelBody for WireBody {
    async fn next(&mut self) -> Option<Result<Vec<u8>, String>> {
        if let Some(data) = self.pending.take() {
            return Some(Ok(data));
        }
        while !self.ended {
            match self.read().await {
                Ok((_, data)) if !data.is_empty() => return Some(Ok(data)),
                // Nothing came within the read's wait: the answer is still coming.
                Ok(_) => continue,
                Err(e) => return Some(Err(format!("the product's relay: {}", e.message))),
            }
        }
        None
    }
}

/// Let go of before its end: the product stops sending it.
impl Drop for WireBody {
    fn drop(&mut self) {
        if !self.ended {
            self.product.model_close(self.stream);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use harnix_pkg_port::{CallAs, Fetch, Fetched, ModelHead, Progress, Publish, Registration, SessionTurn, Subscription, TurnChain};
    use serde_json::Value;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    /// The product: answers a request with the parts it was given, one a read, and keeps what it
    /// was told.
    #[derive(Default)]
    struct Product {
        parts: Mutex<VecDeque<Result<ModelPart, RpcError>>>,
        told: Mutex<Vec<String>>,
    }

    fn part(head: Option<u16>, data: &str, end: bool) -> Result<ModelPart, RpcError> {
        let head = head.map(|status| ModelHead { status, headers: vec![("content-type".into(), "text/event-stream".into())] });
        Ok(ModelPart { head, data_b64: base64::engine::general_purpose::STANDARD.encode(data), end })
    }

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
        async fn model_open(&self, meta: CallMeta, open: ModelOpen) -> Result<ModelStream, RpcError> {
            assert!(meta.deadline().is_some(), "a call of the relay has a deadline");
            let body = base64::engine::general_purpose::STANDARD.decode(&open.body_b64).unwrap();
            self.told.lock().unwrap().push(format!("open {} {} {}", open.method, open.url, String::from_utf8_lossy(&body)));
            if open.url.contains("elsewhere") {
                return Err(RpcError::refused("no provider of main's is there"));
            }
            Ok(ModelStream { stream: 3 })
        }
        async fn model_read(&self, _: CallMeta, s: ModelStream) -> Result<ModelPart, RpcError> {
            self.told.lock().unwrap().push(format!("read {}", s.stream));
            self.parts.lock().unwrap().pop_front().unwrap_or_else(|| part(None, "", true))
        }
        fn model_close(&self, s: ModelStream) {
            self.told.lock().unwrap().push(format!("close {}", s.stream));
        }
        fn progress(&self, _: Progress) {}
    }

    fn request(url: &str) -> ModelRequest {
        ModelRequest { method: "POST".into(), url: url.into(), headers: vec![("content-type".into(), "application/json".into())], body: b"{}".to_vec() }
    }

    async fn all(body: &mut Box<dyn ModelBody>) -> Result<String, String> {
        let mut text = String::new();
        while let Some(piece) = body.next().await {
            text.push_str(&String::from_utf8(piece?).unwrap());
        }
        Ok(text)
    }

    /// The answer is read as the engine reads it: reads that found nothing yet are read again,
    /// the status comes first with whatever came with it, and an answer read to its end is not
    /// closed.
    #[tokio::test]
    async fn an_answer_is_pulled_from_the_product_to_its_end() {
        let product = Arc::new(Product::default());
        product.parts.lock().unwrap().extend([part(None, "", false), part(Some(200), "event: a\n", false), part(None, "", false), part(None, "data: 1\n\n", true)]);
        let relay = WireRelay::new(product.clone());
        let mut answer = relay.open(request("https://a.example/v1/messages")).await.unwrap();
        assert_eq!(answer.status, 200);
        assert_eq!(all(&mut answer.body).await.unwrap(), "event: a\ndata: 1\n\n");
        drop(answer);
        assert_eq!(*product.told.lock().unwrap(), ["open POST https://a.example/v1/messages {}", "read 3", "read 3", "read 3", "read 3"]);
    }

    /// An answer let go of before its end — the turn was interrupted — is closed, so the product
    /// stops it; one that broke off is the engine's error, and is not closed again.
    #[tokio::test]
    async fn an_answer_let_go_of_is_closed_and_one_that_broke_off_is_an_error() {
        let product = Arc::new(Product::default());
        product.parts.lock().unwrap().extend([part(Some(200), "", false)]);
        let relay = WireRelay::new(product.clone());
        let answer = relay.open(request("https://a.example/v1/messages")).await.unwrap();
        drop(answer);
        assert_eq!(product.told.lock().unwrap().last().map(String::as_str), Some("close 3"));

        product.told.lock().unwrap().clear();
        product.parts.lock().unwrap().extend([part(Some(200), "x", false), Err(RpcError::new(codes::INTERNAL_ERROR, "the provider went away"))]);
        let mut answer = relay.open(request("https://a.example/v1/messages")).await.unwrap();
        let broke = all(&mut answer.body).await.unwrap_err();
        assert!(broke.contains("went away"), "{broke}");
        drop(answer);
        assert!(!product.told.lock().unwrap().iter().any(|t| t.starts_with("close")), "{:?}", product.told.lock().unwrap());
    }

    /// The product's refusal is not tried again; a body past what one frame holds is not sent.
    #[tokio::test]
    async fn a_refusal_is_final_and_an_oversized_body_is_not_sent() {
        let product = Arc::new(Product::default());
        let relay = WireRelay::new(product.clone());
        let Err(RelayError::Refused(why)) = relay.open(request("https://elsewhere.example/v1/messages")).await else { panic!("not refused") };
        assert!(why.contains("main's"), "{why}");
        let mut big = request("https://a.example/v1/messages");
        big.body = vec![b' '; MODEL_BODY_MAX + 1];
        assert!(matches!(relay.open(big).await, Err(RelayError::Refused(_))));
        assert_eq!(product.told.lock().unwrap().len(), 1, "{:?}", product.told.lock().unwrap());
    }
}
