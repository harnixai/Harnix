//! A package's call of its own agent functions (`host.call-function`), as the product decides it.
//!
//! The package's host has checked the name already, but a host in a process of its own is not
//! taken at its word: what is checked again here is against the agent package the product
//! installed for the package ([`OwnAgent`]), read from the package's own directory. A call is
//! made to run:
//!
//! - only a function of that plugin: `<plugin>.<name>`, the plugin from `agent/plugin.toml`;
//! - in the agent instance the package's agent package is in, claiming one of the package's spaces
//!   (the session's, or its first): its own engine is used from those alone;
//! - in a session of the package's own spaces, or, with none, in the package's data directory;
//! - with no permission rules of the package's: it cannot loosen what the engine would ask. The
//!   engine's own rules still hold, and a call that would need a person's answer fails.

use std::path::{Path, PathBuf};

use harnix_ext::{codes, ExtensionContext, RpcError};
use harnix_pkg_port::{is_function_name, CallFunction};
use serde_json::{json, Value};

/// What a package's agent package is, for checking its calls of its own functions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnAgent {
    pub package: String,
    /// `[plugin] name` of its `agent/plugin.toml`.
    pub plugin: String,
    /// The agent instance its agent package is in.
    pub instance: String,
    /// The spaces whose sessions a call may run in.
    pub spaces: Vec<String>,
    /// Where a call outside any session runs: the package's own data directory.
    pub cwd: PathBuf,
}

impl OwnAgent {
    /// The package unpacked at `pkg_dir`, whose data is under `run_dir`, with its agent package in
    /// `instance` (its engine's own, when it has one; else the first the manifest names). None when
    /// it has no agent package or no instance for it.
    pub fn read(pkg_dir: &Path, run_dir: &Path, instance: Option<&str>) -> Option<Self> {
        let inspected = harnix_pkg::package::inspect_dir(pkg_dir).ok()?;
        let agent = inspected.agent?;
        let manifest = inspected.manifest;
        let instance = instance.map(str::to_string).or_else(|| manifest.agent.install_into.first().cloned())?;
        let mut spaces: Vec<String> = manifest.spaces.iter().map(|s| s.id.clone()).collect();
        if spaces.is_empty() {
            // A package claims its own space whether or not it declared one.
            spaces.push(manifest.package.id.clone());
        }
        Some(Self { package: manifest.package.id, plugin: agent.name, instance, spaces, cwd: run_dir.join("data") })
    }

    /// The parameters of the engine's `plugin.call` for `call`, or why it is refused. Never carries
    /// `permission_rules`.
    pub fn params(&self, call: &CallFunction) -> Result<Value, RpcError> {
        if call.package != self.package {
            return Err(RpcError::refused(format!("`{}` may call the functions of its own agent package only", call.package)));
        }
        let name = call.function.strip_prefix(&format!("{}.", self.plugin)).unwrap_or_default();
        if !is_function_name(name) {
            return Err(RpcError::refused(format!(
                "`{}` is not a function of `{}`'s agent package (`{}`)",
                call.function, self.package, self.plugin
            )));
        }
        let mut params = json!({
            "function": call.function,
            "input": call.input,
            "instance": self.instance,
            "writes": call.writes,
        });
        match &call.session {
            Some(session) => params["session_id"] = json!(session),
            None => params["cwd"] = json!(self.cwd),
        }
        if let Some(ms) = call.timeout_ms {
            params["timeout_ms"] = json!(ms);
        }
        Ok(params)
    }

    /// The one of the package's spaces `session` is a session of, as the engine's own check of a
    /// space claim answers it.
    async fn space_of(&self, engine: &dyn Engine, session: &str) -> Option<&str> {
        for space in &self.spaces {
            if engine.has_session(space, &self.instance, session).await {
                return Some(space);
            }
        }
        None
    }

    /// Run `call` on the engine as the product's `packages` component: the call is on the record
    /// as `engine.plugin.call` is.
    pub async fn run(&self, cx: &ExtensionContext, call: CallFunction) -> Result<Value, RpcError> {
        self.run_on(&Context(cx), call).await
    }

    async fn run_on(&self, engine: &dyn Engine, call: CallFunction) -> Result<Value, RpcError> {
        let mut params = self.params(&call)?;
        // Made from one of its own spaces: the package's own engine is used from those alone.
        let space = match &call.session {
            Some(session) => self.space_of(engine, session).await.ok_or_else(|| {
                RpcError::refused(format!("`{session}` is not a session of `{}`'s own spaces", self.package))
            })?,
            None => {
                // The engine takes an absolute directory that exists.
                std::fs::create_dir_all(&self.cwd).map_err(|e| RpcError::new(codes::INTERNAL_ERROR, format!("its data directory: {e}")))?;
                self.spaces.first().map_or(self.package.as_str(), String::as_str)
            }
        };
        params["space"] = json!(space);
        answer(engine.call("engine.plugin.call", params).await?)
    }
}

/// What a call of a package's own function needs of the engine: whether a session is a space's,
/// and the call itself. The product's extension context is one; a test's is another.
#[async_trait::async_trait]
trait Engine: Send + Sync {
    async fn has_session(&self, space: &str, instance: &str, session: &str) -> bool;
    async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError>;
}

struct Context<'a>(&'a ExtensionContext);

#[async_trait::async_trait]
impl Engine for Context<'_> {
    /// Opening a session claiming the space: the engine answers a session of another space with
    /// `SPACE_MISMATCH`.
    async fn has_session(&self, space: &str, instance: &str, session: &str) -> bool {
        self.0.sessions().in_space(space).open(instance, session).await.is_ok()
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.0.call(method, params).await
    }
}

/// The engine's answer to `plugin.call`: the function's value, or an error that says what the
/// engine did.
pub fn answer(result: Value) -> Result<Value, RpcError> {
    if result.get("ok").and_then(Value::as_bool) == Some(true) {
        return Ok(result.get("value").cloned().unwrap_or(Value::Null));
    }
    let error = result.get("error");
    let code = error.and_then(|e| e.get("code")).and_then(Value::as_str).unwrap_or("failed");
    let message = error.and_then(|e| e.get("message")).and_then(Value::as_str).unwrap_or("the function failed");
    let rpc = match code {
        "refused" => RpcError::refused(message),
        "invalid_input" => RpcError::invalid_params(message),
        _ => RpcError::new(codes::INTERNAL_ERROR, format!("{code}: {message}")),
    };
    Err(rpc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own() -> OwnAgent {
        OwnAgent {
            package: "acme.notes".into(),
            plugin: "acme-notes".into(),
            instance: "main".into(),
            spaces: vec!["acme.notes".into()],
            cwd: PathBuf::from("/run/acme.notes/data"),
        }
    }

    fn call(function: &str, session: Option<&str>) -> CallFunction {
        CallFunction {
            package: "acme.notes".into(),
            function: function.into(),
            input: json!({"n": 1}),
            session: session.map(str::to_string),
            writes: false,
            timeout_ms: Some(500),
        }
    }

    #[test]
    fn a_call_is_for_its_own_plugins_functions_in_its_instance() {
        let params = own().params(&call("acme-notes.check", None)).unwrap();
        assert_eq!(params["function"], json!("acme-notes.check"));
        assert_eq!((params["instance"].clone(), params["cwd"].clone()), (json!("main"), json!("/run/acme.notes/data")));
        assert!(params.get("session_id").is_none() && params.get("permission_rules").is_none());
        assert_eq!(params["timeout_ms"], json!(500));
        let with_session = own().params(&call("acme-notes.check", Some("s1"))).unwrap();
        assert_eq!(with_session["session_id"], json!("s1"));
        assert!(with_session.get("cwd").is_none(), "one of the two");
        // Another plugin's function, a command line, a nested name: refused.
        for function in ["xflow.check", "acme-notes.", "acme-notes.a.b", "acme-notes.Check", "acme-notes check", "check"] {
            let refused = own().params(&call(function, None)).unwrap_err();
            assert_eq!(refused.code, codes::REFUSED, "{function}");
        }
        // Another package's call is not this package's.
        let mut foreign = call("acme-notes.check", None);
        foreign.package = "acme.todo".into();
        assert_eq!(own().params(&foreign).unwrap_err().code, codes::REFUSED);
    }

    /// An engine that has one session in one space, and answers every call with `ok`.
    struct Fake {
        calls: std::sync::Mutex<Vec<(String, Value)>>,
    }

    #[async_trait::async_trait]
    impl Engine for Fake {
        async fn has_session(&self, space: &str, instance: &str, session: &str) -> bool {
            (space, instance, session) == ("acme.notes", "main", "mine")
        }
        async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
            self.calls.lock().unwrap().push((method.to_string(), params));
            Ok(json!({"ok": true, "value": "done"}))
        }
    }

    #[tokio::test]
    async fn a_session_of_another_space_is_refused_before_the_engine_is_asked() {
        let engine = Fake { calls: Default::default() };
        let agent = own();
        let done = agent.run_on(&engine, call("acme-notes.check", Some("mine"))).await.unwrap();
        assert_eq!(done, json!("done"));
        {
            let calls = engine.calls.lock().unwrap();
            assert_eq!(calls.len(), 1);
            assert_eq!((calls[0].0.as_str(), calls[0].1["session_id"].clone()), ("engine.plugin.call", json!("mine")));
            assert_eq!(calls[0].1["space"], json!("acme.notes"), "made from the space the session is in");
        }
        let refused = agent.run_on(&engine, call("acme-notes.check", Some("theirs"))).await.unwrap_err();
        assert_eq!(refused.code, codes::REFUSED);
        assert!(refused.message.contains("`theirs` is not a session of `acme.notes`'s own spaces"), "{}", refused.message);
        // Nor does a foreign function reach the engine, with a session or without.
        assert!(agent.run_on(&engine, call("xflow.check", Some("mine"))).await.is_err());
        assert_eq!(engine.calls.lock().unwrap().len(), 1, "only the first call reached the engine");
    }

    #[test]
    fn the_engines_answer_is_a_value_or_a_reason() {
        assert_eq!(answer(json!({"ok": true, "value": {"a": 1}, "logs": []})).unwrap(), json!({"a": 1}));
        assert_eq!(answer(json!({"ok": true})).unwrap(), Value::Null);
        let refused = answer(json!({"ok": false, "error": {"code": "refused", "message": "denied"}})).unwrap_err();
        assert_eq!((refused.code, refused.message.as_str()), (codes::REFUSED, "denied"));
        let failed = answer(json!({"ok": false, "error": {"code": "timeout", "message": "too slow"}})).unwrap_err();
        assert!(failed.message.contains("timeout: too slow"), "{}", failed.message);
        assert_eq!(answer(json!({"ok": false, "error": {"code": "invalid_input", "message": "n"}})).unwrap_err().code, codes::INVALID_PARAMS);
    }
}
