//! The `host` interface a component imports.
//!
//! Every function here is a place a component asks for something it cannot
//! do itself, so every one is a place a capability is checked. The pattern is
//! uniform on purpose: check the declaration, and on a miss give the
//! component an error naming the capability that would have allowed it —
//! silently returning nothing leaves a package author debugging the
//! wrong thing. Only what passes reaches the host's services.

use crate::bindings::harnix::ext::host::Host;
use crate::bindings::harnix::ext::types::HttpResponse;
use crate::state::{PackageState, Role};
use crate::HttpRequest;
use serde_json::Value;
use std::time::Duration;

/// `types` declares only shapes, so its generated trait has no methods;
/// implementing it is how the linker learns they are accounted for.
impl crate::bindings::harnix::ext::types::Host for PackageState {}

fn parse(what: &str, json: &str) -> Result<Value, String> {
    serde_json::from_str(json).map_err(|e| format!("{what} is not valid JSON: {e}"))
}

impl PackageState {
    /// A storage error, as the component is told it: the reason, never the host's path, which
    /// is none of its business (the log has the whole of it).
    fn kv_error(&self, what: &str, e: crate::KvError) -> String {
        match e {
            crate::KvError::Io(detail) => {
                tracing::warn!(package = %self.shared.package, error = %detail, "{what} failed");
                format!("{what} failed: the package's storage could not be reached")
            }
            other => other.to_string(),
        }
    }

    fn backend_only(&self, function: &str) -> Result<(), String> {
        match self.role {
            Role::Backend => Ok(()),
            Role::Transient => Err(format!(
                "`{function}` is for the backend: a tool call or event instance ends when it \
                 returns, and what it set up would have nowhere to go"
            )),
        }
    }
}

impl Host for PackageState {
    async fn log(&mut self, level: String, msg: String) {
        let package = &self.shared.package;
        match level.as_str() {
            "error" => tracing::error!(package = %package, "{msg}"),
            "warn" => tracing::warn!(package = %package, "{msg}"),
            "debug" | "trace" => tracing::debug!(package = %package, "{msg}"),
            _ => tracing::info!(package = %package, "{msg}"),
        }
    }

    async fn now_ms(&mut self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    async fn config(&mut self) -> String {
        self.shared.config_json.clone()
    }

    async fn progress(&mut self, call_id: String, text: String) {
        if let Some(sink) = &self.progress {
            sink.on_progress(&call_id, &text);
        }
    }

    async fn http_request(
        &mut self,
        method: String,
        url: String,
        headers: Vec<(String, String)>,
        body: Option<Vec<u8>>,
    ) -> Result<HttpResponse, String> {
        // `net` is the lender's to judge, where the request is made: one parse of the URL there,
        // the same one it is sent with.
        let request = HttpRequest {
            method,
            url,
            headers,
            body,
        };
        let response = self
            .shared
            .services
            .http
            .fetch(&self.shared.package, request)
            .await?;
        Ok(HttpResponse {
            status: response.status,
            headers: response.headers,
            body: response.body,
        })
    }

    async fn secret(&mut self, key: String) -> Option<String> {
        if !self.shared.caps.allows_env(&key) {
            tracing::warn!(package = %self.shared.package, key = %key,
                "a package asked for an environment variable it did not declare");
            return None;
        }
        self.shared.services.host.secret(&self.shared.package, &key)
    }

    async fn kv_get(&mut self, key: String) -> Result<Option<Vec<u8>>, String> {
        // An error is not an absent key: storage that cannot be read must not look empty to code
        // that would then write over it.
        self.shared
            .services
            .kv
            .get(&key)
            .map_err(|e| self.kv_error("kv-get", e))
    }

    async fn kv_set(&mut self, key: String, value: Vec<u8>) -> Result<(), String> {
        // The files under `/data` take their share of the same quota first.
        let shared = &self.shared;
        let quota = shared.kv_quota();
        shared
            .services
            .kv
            .put(&key, Some(&value), quota)
            .map_err(|e| match e {
                crate::KvError::QuotaExceeded { .. } => format!(
                    "storage quota exceeded: the package's `storage_mb` allows {} bytes, and \
                     its stored values and its files under /data would take more",
                    shared.caps.storage_bytes
                ),
                other => self.kv_error("kv-set", other),
            })
    }

    async fn kv_delete(&mut self, key: String) -> Result<(), String> {
        // A delete never grows the namespace, so the quota cannot refuse it; anything else can.
        self.shared
            .services
            .kv
            .put(&key, None, 0)
            .map_err(|e| self.kv_error("kv-delete", e))
    }

    async fn call(&mut self, method: String, params_json: String) -> Result<String, String> {
        let params = parse("params-json", &params_json)?;
        let result = self
            .shared
            .services
            .host
            .call_within(&self.shared.package, self.serving.as_deref(), &method, params)
            .await?;
        Ok(result.to_string())
    }

    async fn call_function(
        &mut self,
        name: String,
        input_json: String,
        session: Option<String>,
        writes: bool,
        timeout_ms: Option<u32>,
    ) -> Result<String, String> {
        let input = parse("input-json", &input_json)?;
        let call = crate::FunctionCall { name, input, session, writes, timeout_ms };
        let value = self
            .shared
            .services
            .host
            .call_function(&self.shared.package, self.serving.as_deref(), call)
            .await?;
        Ok(value.to_string())
    }

    async fn publish(&mut self, topic: String, value_json: String) -> Result<(), String> {
        let value = parse("value-json", &value_json)?;
        self.shared
            .services
            .host
            .publish(&self.shared.package, &topic, value)
    }

    async fn subscribe(&mut self, topic: String, params_json: String) -> Result<(), String> {
        self.backend_only("subscribe")?;
        let params = parse("params-json", &params_json)?;
        self.shared.subscribe(&topic, params).await
    }

    async fn unsubscribe(&mut self, topic: String, params_json: String) {
        if self.role != Role::Backend {
            return;
        }
        if let Ok(params) = parse("params-json", &params_json) {
            self.shared.unsubscribe(&topic, params).await;
        }
    }

    async fn set_timer(&mut self, id: String, after_ms: u64) -> Result<(), String> {
        self.backend_only("set-timer")?;
        if id.is_empty() || id.len() > 128 {
            return Err("a timer id is 1 to 128 bytes".into());
        }
        self.shared.arm_timer(id, Duration::from_millis(after_ms))
    }

    async fn cancel_timer(&mut self, id: String) {
        if self.role == Role::Backend {
            self.shared.cancel_timer(&id);
        }
    }
}
