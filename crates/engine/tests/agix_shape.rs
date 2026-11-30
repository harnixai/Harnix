//! What Harnix reads of the locked Agix, checked against Agix's own schema
//! (`agix/docs/schemas/rpc.schema.json`): the methods it calls, the fields of the answers it reads
//! and of the params it sends, the event kinds it takes. A Harnix release locks one Agix, so when
//! the lock moves this is the test that goes red first, before a LIVE spec does.
//!
//! The schema types methods and a few shapes. A session's events are named there but not typed
//! (their fields are in `docs/daemon_rpc_protocol.md` only), so event fields are in [`UNVERIFIED`]
//! with where they are read; the table is a statement of what is depended on, not a way to make
//! the test pass: a row is never dropped for failing.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Ty {
    Str,
    Bool,
    /// A whole number (`integer` in the schema).
    Int,
    Obj,
    Arr,
    /// It must be there; its shape is the engine's own.
    Any,
}

#[derive(Clone, Copy)]
enum Side {
    Params,
    Result,
}

/// One field a method's params or answer must have: a path of names, `[]` for the items of an array.
struct Need {
    method: &'static str,
    side: Side,
    path: &'static str,
    ty: Ty,
    /// Who depends on it.
    user: &'static str,
}

use Side::{Params, Result as Answer};
use Ty::{Any, Arr, Bool, Int, Obj, Str};

const fn need(method: &'static str, side: Side, path: &'static str, ty: Ty, user: &'static str) -> Need {
    Need { method, side, path, ty, user }
}

const CALLS: &str = "readers/wire.rs (CallList, Row)";
const CALL: &str = "readers/wire.rs (Detail)";

/// The fields read of answers and sent in params.
const FIELDS: &[Need] = &[
    // The recording's list.
    need("session.calls", Params, "/session_id", Str, CALLS),
    need("session.calls", Params, "/from", Int, CALLS),
    need("session.calls", Params, "/limit", Int, CALLS),
    need("session.calls", Params, "/generation", Int, CALLS),
    need("session.calls", Answer, "/recording/created_at", Str, CALLS),
    need("session.calls", Answer, "/recording/generation", Int, CALLS),
    need("session.calls", Answer, "/calls", Arr, CALLS),
    need("session.calls", Answer, "/next", Int, CALLS),
    need("session.calls", Answer, "/total", Int, CALLS),
    need("session.calls", Answer, "/damaged", Int, CALLS),
    need("session.calls", Answer, "/calls/[]/index", Int, CALLS),
    need("session.calls", Answer, "/calls/[]/session_id", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/parent_session_id", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/agent_type", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/turn_id", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/turn", Int, CALLS),
    need("session.calls", Answer, "/calls/[]/step", Int, CALLS),
    need("session.calls", Answer, "/calls/[]/purpose", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/ts", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/provider", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/model", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/status", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/stop_reason", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/usage", Obj, "readers/wire.rs Row.usage -> engine-api tokens_of"),
    need("session.calls", Answer, "/calls/[]/usage/input_tokens", Int, "engine-api usage::tokens_of"),
    need("session.calls", Answer, "/calls/[]/usage/output_tokens", Int, "engine-api usage::tokens_of"),
    need("session.calls", Answer, "/calls/[]/usage/cache_read_input_tokens", Int, "engine-api usage::tokens_of"),
    need("session.calls", Answer, "/calls/[]/usage/cache_creation_input_tokens", Int, "engine-api usage::tokens_of"),
    need("session.calls", Answer, "/calls/[]/error", Obj, CALLS),
    need("session.calls", Answer, "/calls/[]/timing/sent_at", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/timing/ttft_ms", Int, CALLS),
    need("session.calls", Answer, "/calls/[]/timing/duration_ms", Int, CALLS),
    need("session.calls", Answer, "/calls/[]/input/system", Arr, CALLS),
    need("session.calls", Answer, "/calls/[]/input/system/[]/source", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/input/system/[]/chars", Int, CALLS),
    need("session.calls", Answer, "/calls/[]/input/system/[]/digest", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/input/tools", Int, CALLS),
    need("session.calls", Answer, "/calls/[]/input/tools_digest", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/input/messages", Int, CALLS),
    need("session.calls", Answer, "/calls/[]/output/chars", Int, CALLS),
    need("session.calls", Answer, "/calls/[]/output/text_preview", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/output/thinking_chars", Int, CALLS),
    need("session.calls", Answer, "/calls/[]/output/tool_uses", Arr, CALLS),
    need("session.calls", Answer, "/calls/[]/output/tool_uses/[]/id", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/output/tool_uses/[]/name", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/output/tool_uses/[]/input_preview", Str, CALLS),
    need("session.calls", Answer, "/calls/[]/output/tool_uses/[]/result_is_error", Bool, CALLS),
    // One call in full.
    need("session.call", Params, "/session_id", Str, CALL),
    need("session.call", Params, "/index", Int, CALL),
    need("session.call", Params, "/generation", Int, CALL),
    need("session.call", Answer, "/request/system", Arr, CALL),
    need("session.call", Answer, "/request/tools", Any, CALL),
    need("session.call", Answer, "/request/messages", Arr, CALL),
    need("session.call", Answer, "/request/max_tokens", Int, CALL),
    need("session.call", Answer, "/request/thinking", Any, CALL),
    need("session.call", Answer, "/request/effort", Any, CALL),
    need("session.call", Answer, "/response/status", Str, CALL),
    need("session.call", Answer, "/response/text", Str, CALL),
    need("session.call", Answer, "/response/thinking_chars", Int, CALL),
    need("session.call", Answer, "/response/tool_uses", Arr, CALL),
    need("session.call", Answer, "/response/stop_reason", Str, CALL),
    need("session.call", Answer, "/response/usage", Obj, CALL),
    need("session.call", Answer, "/response/duration_ms", Int, CALL),
    need("session.call", Answer, "/response/error", Obj, CALL),
    need("session.callBlob", Params, "/blob", Str, "readers/trace.rs"),
    need("session.callBlob", Answer, "/value", Any, "readers/wire.rs (Blob)"),
    // Search.
    need("session.search", Answer, "/hits", Arr, "readers/wire.rs (SearchAnswer)"),
    need("session.search", Answer, "/hits/[]/session_id", Str, "readers/wire.rs (HitRow)"),
    need("session.search", Answer, "/hits/[]/seq", Int, "readers/wire.rs (HitRow)"),
    need("session.search", Answer, "/hits/[]/origin", Str, "readers/wire.rs (HitRow)"),
    need("session.search", Answer, "/hits/[]/ts", Str, "readers/wire.rs (HitRow)"),
    need("session.search", Answer, "/hits/[]/snippet", Str, "readers/wire.rs (HitRow)"),
    need("session.search", Answer, "/scanned", Int, "readers/wire.rs (SearchAnswer)"),
    need("session.search", Answer, "/truncated", Bool, "readers/wire.rs (SearchAnswer)"),
    // A session.
    need("session.get", Answer, "/session_kind", Str, "readers/wire.rs (Lineage); ext/flow module/host.rs"),
    need("session.get", Answer, "/parent_session_id", Str, "readers/wire.rs (Lineage)"),
    need("session.get", Answer, "/project_root", Str, "translate.rs; ext/flow module/host.rs"),
    need("session.get", Answer, "/scene", Str, "translate.rs; ext/flow module/host.rs"),
    need("session.get", Answer, "/turn_state", Str, "ext/flow module/host.rs"),
    need("session.subscribe", Answer, "/last_seq", Int, "translate.rs (Subscribed)"),
    need("session.subscribe", Answer, "/pending_prompts", Arr, "translate.rs (Subscribed)"),
    need("session.list", Answer, "/sessions", Arr, "translate.rs"),
    need("session.history", Answer, "/total", Int, "translate.rs (HistoryPage)"),
    need("session.history", Answer, "/messages", Arr, "translate.rs (HistoryPage)"),
    need("session.history", Answer, "/messages/[]/role", Str, "translate.rs (Said)"),
    need("session.history", Answer, "/messages/[]/seq", Int, "translate.rs (HistoryPage)"),
    need("session.tasks", Answer, "/tasks", Arr, "translate.rs; ext/flow module/host.rs"),
    need("session.tasks", Answer, "/tasks/[]/task_id", Str, "translate.rs; ext/flow module/host.rs"),
    need("session.tasks", Answer, "/tasks/[]/status", Str, "translate.rs; ext/flow module/host.rs"),
    need("session.tasks", Answer, "/tasks/[]/kind", Str, "ext/flow module/host.rs"),
    need("session.tasks", Answer, "/tasks/[]/usage", Obj, "ext/flow module/host.rs (Tokens)"),
    need("session.tasks", Answer, "/tasks/[]/started_ms", Int, "ext/flow module/host.rs"),
    need("session.checkpoints", Answer, "/turns", Arr, "translate.rs"),
    need("session.checkpoints", Answer, "/turns/[]/turn_id", Str, "translate.rs"),
    need("session.startAgent", Answer, "/task_id", Str, "ext/flow module/host.rs"),
    need("session.startAgent", Answer, "/agent_session_id", Str, "ext/flow module/host.rs"),
    need("session.delete", Params, "/dry_run", Bool, "replay_link.rs"),
    need("session.delete", Answer, "/sidechain_ids", Arr, "replay_link.rs; ext/flow module/host.rs"),
    need("session.create", Answer, "/session_id", Str, "replay_link.rs"),
    need("session.rewind", Answer, "/rewind_id", Str, "translate.rs"),
    need("session.rewind", Answer, "/dry_run", Bool, "translate.rs"),
    need("session.rewind", Answer, "/fork_session_id", Str, "translate.rs"),
    need("session.rewind", Answer, "/conversation", Obj, "translate.rs"),
    need("session.rewind", Answer, "/files", Any, "translate.rs"),
    // The project, its settings, what is installed.
    need("project.status", Answer, "/trust", Str, "translate.rs; ext/flow module/host.rs"),
    need("project.status", Answer, "/requires_trust", Arr, "translate.rs"),
    need("config.get", Answer, "/settings", Any, "translate.rs; replay_link.rs"),
    need("mcp.status", Answer, "/servers", Arr, "translate.rs"),
    need("mcp.status", Answer, "/servers/[]/name", Str, "translate.rs"),
    need("mcp.status", Answer, "/servers/[]/state", Str, "translate.rs"),
    need("mcp.status", Answer, "/servers/[]/error", Str, "translate.rs"),
    need("plugin.list", Answer, "/plugins", Arr, "translate.rs"),
    need("plugin.list", Answer, "/plugins/[]/name", Str, "translate.rs"),
    need("plugin.list", Answer, "/plugins/[]/enabled", Bool, "translate.rs"),
    need("plugin.list", Answer, "/plugins/[]/skills", Arr, "translate.rs"),
    need("plugin.list", Answer, "/plugins/[]/root", Str, "translate.rs"),
    need("commands.list", Answer, "/commands", Arr, "translate.rs"),
    need("commands.list", Answer, "/commands/[]/name", Str, "translate.rs"),
    need("commands.list", Answer, "/commands/[]/kind", Str, "translate.rs"),
    need("commands.list", Answer, "/commands/[]/source", Str, "translate.rs"),
    need("commands.list", Answer, "/commands/[]/description", Str, "translate.rs"),
    need("daemon.ping", Answer, "/capabilities", Arr, "translate.rs (REQUIRED_CAPABILITIES)"),
    need("daemon.ping", Answer, "/protocol_version", Int, "build.rs; daemon_link.rs"),
];

/// The methods Harnix calls by a name spelled out in its own code (the pass-through rows are read
/// from `PASSTHROUGH`, not listed here).
const METHODS: &[(&str, &str)] = &[
    ("session.create", "translate.rs"),
    ("session.get", "translate.rs"),
    ("session.list", "translate.rs"),
    ("session.subscribe", "translate.rs"),
    ("session.resume", "translate.rs"),
    ("session.history", "translate.rs"),
    ("session.tasks", "translate.rs"),
    ("session.run_turn", "translate.rs"),
    ("session.interrupt", "translate.rs"),
    ("session.rename", "translate.rs"),
    ("session.setModel", "translate.rs"),
    ("session.setPrompt", "translate.rs"),
    ("session.setSkillDirs", "translate.rs"),
    ("session.setPermissionMode", "translate.rs"),
    ("session.close", "translate.rs"),
    ("session.delete", "translate.rs"),
    ("session.fork", "translate.rs"),
    ("session.appendEntry", "translate.rs"),
    ("session.respondToPrompt", "translate.rs"),
    ("session.respondToolCall", "translate.rs"),
    ("session.reportToolProgress", "translate.rs"),
    ("session.respondHook", "translate.rs"),
    ("session.calls", "translate.rs; readers"),
    ("session.call", "translate.rs; readers"),
    ("session.callBlob", "translate.rs; readers"),
    ("session.search", "translate.rs; readers"),
    ("session.rewind", "translate.rs"),
    ("session.checkpoints", "translate.rs"),
    ("session.startAgent", "daemon_link.rs; ext/flow"),
    ("config.reload", "translate.rs"),
    ("config.get", "translate.rs"),
    ("config.getProvider", "translate.rs"),
    ("commands.list", "translate.rs"),
    ("project.status", "translate.rs"),
    ("plugin.list", "translate.rs"),
    ("plugin.call", "translate.rs"),
    ("mcp.status", "translate.rs"),
    ("mcp.callTool", "translate.rs (MCP_CALL_TOOL)"),
    ("exec.run", "translate.rs (HOST_EXEC)"),
    ("daemon.ping", "translate.rs; daemon_link.rs"),
    ("daemon.subscribeEvents", "translate.rs"),
    ("daemon.setHostTools", "translate.rs"),
    ("daemon.setHooks", "translate.rs"),
];

/// The kinds of `session.event` Harnix takes, and where.
const SESSION_EVENT_KINDS: &[(&str, &str)] = &[
    ("text_delta", "translate.rs"),
    ("thinking_delta", "translate.rs"),
    ("tool_args_delta", "translate.rs"),
    ("tool_use", "translate.rs; ext/flow"),
    ("tool_result", "translate.rs"),
    ("prompt", "translate.rs; ext/flow"),
    ("prompt_resolved", "translate.rs"),
    ("subagent_progress", "translate.rs; ext/flow"),
    ("goal_changed", "translate.rs"),
    ("permission_mode_changed", "translate.rs"),
    ("team_progress", "translate.rs"),
    ("task_started", "translate.rs; ext/flow"),
    ("task_updated", "translate.rs; ext/flow"),
    ("task_finished", "translate.rs; ext/flow"),
    ("compact", "translate.rs"),
    ("step_start", "translate.rs"),
    ("step_end", "translate.rs; ext/flow"),
    ("memory_extracted", "translate.rs"),
    ("provider_switched", "translate.rs"),
    ("turn_complete", "translate.rs"),
    ("error", "translate.rs"),
    ("rewound", "translate.rs"),
    ("subscription_dropped", "translate.rs"),
    ("host_tool_call", "translate.rs"),
    ("host_tool_call_resolved", "translate.rs"),
    ("hook_call", "translate.rs"),
    ("hook_call_resolved", "translate.rs"),
];

/// The kinds of `daemon.event` Harnix takes.
const DAEMON_EVENT_KINDS: &[(&str, &str)] = &[
    ("turn_started", "translate.rs"),
    ("turn_completed", "translate.rs"),
    ("session_created", "translate.rs"),
    ("session_resumed", "translate.rs"),
    ("session_evicted", "translate.rs"),
    ("session_closed", "translate.rs"),
    ("session_deleted", "translate.rs"),
    ("mcp_connected", "translate.rs"),
    ("mcp_connect_failed", "translate.rs"),
    ("events_lagged", "translate.rs"),
];

/// Depended on, and not in the schema: the schema names a session's events and does not type
/// them, and says nothing of the values of free strings. Each is read where the second column
/// says, from the protocol document's event table (`daemon_rpc_protocol.md` §7).
const UNVERIFIED: &[(&str, &str)] = &[
    ("session.event turn_complete: stop_reason, usage, usage_breakdown, api_calls, tool_calls, context_tokens, structured_output, message", "translate.rs (Completion); hub/tally.rs"),
    ("session.event step_start / step_end: step, usage, served.provider, served.model", "translate.rs; hub/tally.rs; ext/flow module/host.rs"),
    ("session.event task_started / task_updated / task_finished: task.{task_id, kind, status, usage, detail.tag, detail.agent_session_id, detail.model, structured_output, error}", "translate.rs; ext/flow module/host.rs"),
    ("session.event subagent_progress: agent_session_id, parent_tool_use_id, agent_type, event.{kind, usage, served, input}", "translate.rs; ext/flow module/host.rs"),
    ("session.event tool_use / tool_result: id, name, is_error, file_changes[].{path, op, after_bytes, unified_diff, truncated, omitted}", "translate.rs"),
    ("session.event prompt / prompt_resolved: prompt_id, prompt_type (\"permission\"), tool_use_id, resolution (\"answered\"), paths", "translate.rs; ext/flow module/host.rs"),
    ("session.event host_tool_call / hook_call: call_id, tool_use_id, name, input, hook_event (\"PreToolUse\", \"UserPromptSubmit\"), resolution (\"withdrawn\"), cwd, depth, agent_session_id", "translate.rs"),
    ("session.event compact: trim, tokens_before, tokens_after; goal_changed: goal; permission_mode_changed: mode; rewound: seq; error: code", "translate.rs"),
    ("daemon.event turn_started / turn_completed: session_id, turn_id, initiator; mcp_connect_failed: server, error", "translate.rs"),
    ("session.get: options_differ, detail.* of a task (inspect)", "ext/flow module/host.rs"),
    ("task `kind` value \"agent\", task `status` values running / waiting / pending", "translate.rs; ext/flow module/host.rs"),
];

/// Pass-through rows that name a method the locked Agix does not have. Each is refused to every
/// caller but the kernel, so none reaches the engine; the row is stale, and when `rows.rs` drops
/// it this list is the next thing to go (`the_stale_rows_are_still_stale`).
const STALE_ROWS: &[&str] = &["engine.config.update"];

fn load() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../agix/docs/schemas/rpc.schema.json");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e} (is the agix submodule checked out?)", path.display()));
    serde_json::from_str(&text).expect("the schema is JSON")
}

/// A schema node with `$ref`s followed and `anyOf` / `oneOf` / `allOf` opened: the shapes it may be.
fn shapes<'a>(root: &'a Value, node: &'a Value, out: &mut Vec<&'a Value>, depth: usize) {
    if depth > 24 {
        return;
    }
    if let Some(target) = node.get("$ref").and_then(Value::as_str) {
        let name = target.strip_prefix("#/$defs/").unwrap_or_else(|| panic!("a $ref this test does not follow: {target}"));
        shapes(root, &root["$defs"][name], out, depth + 1);
        return;
    }
    let mut branched = false;
    for key in ["anyOf", "oneOf", "allOf"] {
        if let Some(list) = node.get(key).and_then(Value::as_array) {
            branched = true;
            for one in list {
                shapes(root, one, out, depth + 1);
            }
        }
    }
    if !branched || node.get("properties").is_some() || node.get("type").is_some() {
        out.push(node);
    }
}

fn types_of(node: &Value) -> Vec<&str> {
    match node.get("type") {
        Some(Value::String(t)) => vec![t.as_str()],
        Some(Value::Array(list)) => list.iter().filter_map(Value::as_str).collect(),
        _ if node.get("enum").is_some() || node.get("const").is_some() => vec!["string"],
        _ => Vec::new(),
    }
}

/// Where `path` leads from `top`: the shapes found there, or why not.
fn walk<'a>(root: &'a Value, top: &'a Value, path: &str) -> Result<Vec<&'a Value>, String> {
    let mut here = Vec::new();
    shapes(root, top, &mut here, 0);
    for seg in path.split('/').filter(|s| !s.is_empty()) {
        let mut next: Vec<&Value> = Vec::new();
        for node in &here {
            if seg == "[]" {
                if let Some(items) = node.get("items") {
                    shapes(root, items, &mut next, 0);
                }
            } else if let Some(field) = node.get("properties").and_then(|p| p.get(seg)) {
                shapes(root, field, &mut next, 0);
            }
        }
        if next.is_empty() {
            return Err(format!("nothing named `{seg}`"));
        }
        here = next;
    }
    Ok(here)
}

fn holds(found: &[&Value], ty: Ty) -> bool {
    if ty == Ty::Any {
        return true;
    }
    let want = match ty {
        Ty::Str => "string",
        Ty::Bool => "boolean",
        Ty::Int => "integer",
        Ty::Obj => "object",
        Ty::Arr => "array",
        Ty::Any => unreachable!(),
    };
    found.iter().any(|n| {
        let types = types_of(n);
        types.contains(&want) || (want == "integer" && types.contains(&"number")) || (want == "object" && n.get("properties").is_some())
    })
}

fn side_of<'a>(schema: &'a Value, method: &str, side: Side) -> Result<&'a Value, String> {
    let entry = schema["methods"].get(method).ok_or_else(|| format!("no method `{method}`"))?;
    let key = match side {
        Side::Params => "params",
        Side::Result => "result",
    };
    entry.get(key).ok_or_else(|| format!("`{method}` has no {key}"))
}

/// The methods Harnix calls exist.
#[test]
fn every_method_harnix_calls_is_in_the_schema() {
    let schema = load();
    let methods = schema["methods"].as_object().expect("methods");
    let mut missing = Vec::new();
    for (name, user) in METHODS {
        if !methods.contains_key(*name) {
            missing.push(format!("{name} ({user})"));
        }
    }
    for row in harnix_engine::PASSTHROUGH {
        let name = row.name.strip_prefix("engine.").unwrap_or(row.name);
        if !methods.contains_key(name) && !STALE_ROWS.contains(&row.name) {
            missing.push(format!("{} (rows.rs)", row.name));
        }
    }
    assert!(missing.is_empty(), "the locked Agix has no method: {missing:#?}");
}

/// A stale row that is gone from the table, or whose method Agix has come to have, is taken off the list.
#[test]
fn the_stale_rows_are_still_stale() {
    let schema = load();
    for name in STALE_ROWS {
        assert!(harnix_engine::PASSTHROUGH.iter().any(|r| r.name == *name), "{name} is no longer a row: take it off STALE_ROWS");
        assert!(schema["methods"].get(name.strip_prefix("engine.").unwrap()).is_none(), "{name} is in the schema now: take it off STALE_ROWS");
    }
}

/// The fields Harnix reads and sends are in the answers and params the schema declares, as the type it expects.
#[test]
fn every_field_harnix_reads_is_in_the_schema_with_its_type() {
    let schema = load();
    let mut wrong = Vec::new();
    for n in FIELDS {
        let outcome = side_of(&schema, n.method, n.side).and_then(|top| walk(&schema, top, n.path));
        match outcome {
            Err(why) => wrong.push(format!("{} {}: {why} ({})", n.method, n.path, n.user)),
            Ok(found) if !holds(&found, n.ty) => {
                let seen: Vec<_> = found.iter().flat_map(|f| types_of(f)).collect();
                wrong.push(format!("{} {}: expected {:?}, the schema says {seen:?} ({})", n.method, n.path, n.ty, n.user))
            }
            Ok(_) => {}
        }
    }
    assert!(wrong.is_empty(), "the locked Agix's schema disagrees with what Harnix reads: {wrong:#?}");
}

/// The event kinds Harnix takes are named in the schema.
#[test]
fn every_event_kind_harnix_takes_is_named_in_the_schema() {
    let schema = load();
    let kinds = |notification: &str| -> BTreeSet<String> {
        schema["notifications"][notification]["kinds"].as_object().unwrap_or_else(|| panic!("no kinds of {notification}")).keys().cloned().collect()
    };
    let (session, daemon) = (kinds("session.event"), kinds("daemon.event"));
    let mut missing = Vec::new();
    for (kind, user) in SESSION_EVENT_KINDS {
        if !session.contains(*kind) {
            missing.push(format!("session.event {kind} ({user})"));
        }
    }
    for (kind, user) in DAEMON_EVENT_KINDS {
        if !daemon.contains(*kind) {
            missing.push(format!("daemon.event {kind} ({user})"));
        }
    }
    assert!(missing.is_empty(), "the locked Agix names no such event kind: {missing:#?}");
}

/// The capabilities Harnix requires of the engine are written in its protocol document (the
/// schema does not list them).
#[test]
fn every_required_capability_is_in_the_protocol_document() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../agix/docs/daemon_rpc_protocol.md");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let missing: Vec<_> = harnix_engine::REQUIRED_CAPABILITIES.iter().filter(|c| !text.contains(**c)).collect();
    assert!(missing.is_empty(), "the protocol document does not name: {missing:?}");
}

/// A table that lists nothing checks nothing, and the unverified part is named, not forgotten.
#[test]
fn the_table_has_its_rows_and_says_what_it_cannot_check() {
    assert!(FIELDS.len() > 100 && METHODS.len() > 30 && !UNVERIFIED.is_empty());
    let unique: BTreeSet<_> = FIELDS.iter().map(|n| (n.method, n.path, matches!(n.side, Side::Params))).collect();
    assert_eq!(unique.len(), FIELDS.len(), "a field is listed twice");
}
