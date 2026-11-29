//! Outside approvals (`confirm` exits `via: mcp`): the MCP tools that open an approval request and
//! read it, called through the engine's `mcp.callTool` (`engine.mcp.callTool`, capability
//! `engine.mcp.call`).
//!
//! The extension connects to no MCP server itself: the servers' configuration, their sign-in, the
//! MCP policy and the project's trust are the engine's, and a connection of its own would need them
//! all again and go round the policy. The call carries no session: it is the host's own, a
//! session's asks count as answered, deny rules and plan mode still refuse it. It is made for the
//! run's project in the scene a run's main session opens on, so it reaches the servers that
//! session would. An engine without the method makes every approval an `error` saying so.

use std::sync::Arc;

use harnix_ext::{codes, RpcError};
use serde_json::{json, Value};

use super::exec::{call_id, ByContext, CancelOnDrop, EngineCall};
use super::state::Shared;
use super::FLOW_INSTANCE;
use crate::kernel::host::Approvals;
use crate::kernel::run::RunRecord;

/// How long one call may take: opening a request and reading one are quick.
const CALL_TIMEOUT_MS: u64 = 60_000;

/// The engine's code for a server that cannot be called now; `data` is `{server, state, error?}`.
const MCP_SERVER_UNAVAILABLE: i32 = -32029;

pub(crate) struct HarnixApprovals {
    engine: Arc<dyn EngineCall>,
    /// The scene the call is made in: a run's main session's, when the extension has one.
    scene: Option<String>,
}

impl HarnixApprovals {
    pub(crate) fn new(sh: Arc<Shared>) -> Self {
        let scene = sh.cfg.main_scene.clone();
        Self { engine: Arc::new(ByContext(sh)), scene }
    }

    #[cfg(test)]
    fn over(engine: Arc<dyn EngineCall>, scene: Option<&str>) -> Self {
        Self { engine, scene: scene.map(String::from) }
    }
}

#[async_trait::async_trait]
impl Approvals for HarnixApprovals {
    async fn call(&self, run: &RunRecord, server: &str, tool: &str, arguments: &Value) -> Result<Value, String> {
        let run_id = call_id("approval");
        let mut params = json!({
            "instance": FLOW_INSTANCE, "server": server, "tool": tool, "arguments": arguments,
            "timeout_ms": CALL_TIMEOUT_MS, "run_id": run_id,
        });
        // A run of no project is called for the engine's own project.
        if let Some(root) = &run.project_root {
            params["project_root"] = json!(root);
        }
        if let Some(scene) = &self.scene {
            params["scene"] = json!(scene);
        }
        let mut armed = CancelOnDrop::new(self.engine.clone(), "engine.mcp.cancel", run_id);
        let got = self.engine.call("engine.mcp.callTool", params).await;
        armed.disarm();
        let r = got.map_err(|e| call_error(server, tool, &e))?;
        read_result(server, tool, &r)
    }
}

/// A call that did not happen, said for a person: no such method, a server that cannot be called
/// now (and what to do about it), or something else.
fn call_error(server: &str, tool: &str, e: &RpcError) -> String {
    match e.code {
        codes::METHOD_NOT_FOUND => "the engine calls no MCP tool for the host here (it has no mcp.callTool)".to_string(),
        codes::REFUSED => format!("mcp.callTool {server}/{tool}: {} (the flow extension needs engine.mcp.call)", e.message),
        MCP_SERVER_UNAVAILABLE => {
            let data = e.data.clone().unwrap_or(Value::Null);
            let state = data["state"].as_str().unwrap_or("unavailable");
            let more = data["error"].as_str().map(|m| format!(": {m}")).unwrap_or_default();
            let hint = match state {
                "untrusted" => " (trust the project)",
                "auth_required" => " (sign in to it first)",
                "disabled" | "denied" => " (it is turned off, or the MCP policy denies it)",
                "connecting" | "not_started" => " (it is not connected yet: run the station's checks again in a moment)",
                _ => "",
            };
            format!("MCP server {server} cannot be called now: {state}{hint}{more}")
        }
        _ => format!("mcp.callTool {server}/{tool}: {}", e.message),
    }
}

/// `mcp.callTool`'s `{ok, structured?, text, is_error}` as the tool's result: its structured content,
/// else its text read as JSON when it is, else the text. The tool's own error is `Err`. `ok: false`
/// after the server got the call says so: it may have acted (opened the request) without the answer
/// coming back, and a person should look there before running the checks again.
fn read_result(server: &str, tool: &str, r: &Value) -> Result<Value, String> {
    let text = r["text"].as_str().unwrap_or_default();
    if r["ok"] == false {
        let why = r["error"]["message"].as_str().unwrap_or(text);
        let code = r["error"]["code"].as_str().unwrap_or("failed");
        let reached = if r["reached_server"] == true {
            "; the server got the call and may have acted on it: look there before running the checks again"
        } else {
            ""
        };
        return Err(format!("{server}/{tool}: {code}: {why}{reached}"));
    }
    if r["is_error"] == true {
        return Err(format!("{server}/{tool}: {text}"));
    }
    if let Some(v) = r.get("structured").filter(|v| !v.is_null()) {
        return Ok(v.clone());
    }
    Ok(serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_string())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn a_tools_result_is_its_structured_content_else_its_text() {
        let r = |v: Value| read_result("s", "t", &v);
        assert_eq!(r(json!({"ok": true, "structured": {"id": "A-1"}, "text": "x"})).unwrap(), json!({"id": "A-1"}));
        assert_eq!(r(json!({"ok": true, "text": "{\"state\":\"APPROVED\"}"})).unwrap(), json!({"state": "APPROVED"}));
        assert_eq!(r(json!({"ok": true, "text": "done"})).unwrap(), json!("done"));
        assert_eq!(r(json!({"ok": true, "is_error": true, "text": "no such request"})).unwrap_err(), "s/t: no such request");
        let e = r(json!({"ok": false, "reached_server": true, "error": {"code": "timeout", "message": "took too long"}})).unwrap_err();
        assert!(e.starts_with("s/t: timeout: took too long") && e.contains("may have acted"), "{e}");
    }

    #[test]
    fn a_call_that_did_not_happen_says_why() {
        assert!(call_error("s", "t", &RpcError::new(codes::METHOD_NOT_FOUND, "no")).contains("no mcp.callTool"));
        let off = RpcError::with_data(MCP_SERVER_UNAVAILABLE, "x", json!({"server": "s", "state": "untrusted"}));
        assert_eq!(call_error("s", "t", &off), "MCP server s cannot be called now: untrusted (trust the project)");
        assert!(call_error("s", "t", &RpcError::new(codes::REFUSED, "not granted")).contains("engine.mcp.call"));
    }

    struct Fake(Mutex<Vec<(String, Value)>>);

    #[async_trait::async_trait]
    impl EngineCall for Fake {
        async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
            self.0.lock().unwrap().push((method.into(), params));
            Ok(json!({"ok": true, "is_error": false, "text": "", "structured": {"id": "A-17"}}))
        }
    }

    /// The call is the engine's `mcp.callTool` for the run's project, in the main session's scene,
    /// its own run id on the shared connection.
    #[tokio::test]
    async fn an_approval_is_asked_for_through_the_engine_for_the_runs_project() {
        let fake = Arc::new(Fake(Mutex::default()));
        let a = HarnixApprovals::over(fake.clone(), Some("flow-harnix"));
        let packs = Arc::new(crate::MemPacks::new().flow("name: f\nstations: [{id: a, exit: [{kind: confirm}]}]"));
        let engine = crate::Engine::new(Arc::new(crate::MemStore::new()), packs);
        let dir = tempfile::tempdir().unwrap();
        let input = crate::CreateIn { flow: "f".into(), subject: "s".into(), project_root: Some(dir.path().to_string_lossy().into_owned()), ..Default::default() };
        let o = engine.create(input, crate::Actor::device("d")).await.unwrap();
        let rec = engine.record(o.value["run"].as_str().unwrap()).await.unwrap();
        let got = a.call(&rec, "feishu", "approval_create", &json!({"title": "ship"})).await.unwrap();
        assert_eq!(got, json!({"id": "A-17"}));
        let calls = fake.0.lock().unwrap();
        let (method, p) = &calls[0];
        assert_eq!(method, "engine.mcp.callTool");
        assert_eq!((p["server"].as_str(), p["tool"].as_str(), p["scene"].as_str()), (Some("feishu"), Some("approval_create"), Some("flow-harnix")));
        assert_eq!(p["project_root"].as_str(), Some(dir.path().to_str().unwrap()));
        assert_eq!((p["arguments"]["title"].as_str(), p["timeout_ms"].as_u64()), (Some("ship"), Some(CALL_TIMEOUT_MS)));
        assert!(p["run_id"].as_str().unwrap().starts_with("flow.approval-"));
    }
}
