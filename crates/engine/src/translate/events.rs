use super::*;

/// The Agix method a row of the hub's passes through to: its name without the `engine.` the
/// kernel's names put in front of the engine's.
pub(super) fn agix_method(row: &str) -> &str {
    row.strip_prefix("engine.").unwrap_or(row)
}

/// One frame an engine sent unasked, as the hub reads it; `None` for one that is not an event.
pub(crate) fn event(frame: Value) -> Option<EngineEvent> {
    let Value::Object(mut frame) = frame else { return None };
    let params = frame.remove("params").unwrap_or(Value::Null);
    match frame.get("method").and_then(Value::as_str) {
        Some(SESSION_EVENT) => session_event(params),
        Some(DAEMON_EVENT) => Some(daemon_event(params)),
        _ => None,
    }
}

/// Whether a task row is work in progress: a standing member between two messages is `idle`.
pub(super) fn task_is_live(task: &Value) -> bool {
    matches!(task.get("status").and_then(Value::as_str), Some("running" | "waiting" | "pending"))
}

pub(super) fn session_event(mut params: Value) -> Option<EngineEvent> {
    let session = params.get("session_id").and_then(Value::as_str)?.to_string();
    let event = params.get_mut("event").map(Value::take).unwrap_or(Value::Null);
    let kind_name = event.get("kind").and_then(Value::as_str).unwrap_or("");
    if kind_name == SUBSCRIPTION_DROPPED {
        return Some(EngineEvent::SubscriptionDropped { session });
    }
    let turn_id = params.get("turn_id").and_then(Value::as_str).unwrap_or("").to_string();
    let kind = session_kind(kind_name, &event);
    Some(EngineEvent::Session { session, turn_id, kind, event })
}

/// What of a session event the hub acts on, by the event's own `kind` word.
fn session_kind(kind_name: &str, event: &Value) -> SessionEventKind {
    let field = |k: &str| event.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    match kind_name {
        TEXT_DELTA => SessionEventKind::Fragment(Fragment::new(Joins::Answer, "text", field("text"))),
        THINKING_DELTA => SessionEventKind::Fragment(Fragment::new(Joins::Thinking, "text", field("text"))),
        TOOL_ARGS_DELTA => {
            SessionEventKind::Fragment(Fragment::new(Joins::ToolArgs(field("id")), "partial_json", field("partial_json")))
        }
        TOOL_USE => SessionEventKind::ToolCall { id: field("id"), name: field("name") },
        TOOL_RESULT => SessionEventKind::ToolResult {
            id: field("id"),
            is_error: event.get("is_error").and_then(Value::as_bool).unwrap_or(false),
            wrote: file_writes(event),
        },
        // A sub-agent's steps and tool calls are the turn's too, told apart by its session.
        SUBAGENT_PROGRESS => delegate_kind(event),
        PROMPT => SessionEventKind::Asked(prompt(event.clone())),
        PROMPT_RESOLVED => match event.get("prompt_id").and_then(Value::as_str) {
            Some(id) => SessionEventKind::AskResolved {
                prompt_id: id.to_string(),
                answered: event.get("resolution").and_then(Value::as_str) == Some("answered"),
            },
            None => SessionEventKind::Other,
        },
        GOAL_CHANGED => SessionEventKind::GoalChanged { goal: event.get("goal").cloned().unwrap_or(Value::Null) },
        PERMISSION_MODE_CHANGED => match event.get("mode").and_then(Value::as_str) {
            Some(mode) => SessionEventKind::PermissionModeChanged { mode: mode.to_string() },
            None => SessionEventKind::Other,
        },
        TEAM_PROGRESS => match event.get("team_id").and_then(Value::as_str) {
            Some(team) => SessionEventKind::TeamProgress { team_id: team.to_string() },
            None => SessionEventKind::Other,
        },
        TASK_STARTED | TASK_FINISHED => {
            let task = event.get("task");
            match task.and_then(|t| t.get("task_id")).and_then(Value::as_str) {
                Some(id) => SessionEventKind::Task {
                    task_id: id.to_string(),
                    started: kind_name == TASK_STARTED,
                    live: kind_name == TASK_STARTED && task.is_some_and(task_is_live),
                    session: task
                        .and_then(|t| t.pointer("/detail/agent_session_id"))
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    ended: (kind_name == TASK_FINISHED).then(|| task_end(task.unwrap_or(&Value::Null))),
                },
                None => SessionEventKind::Other,
            }
        }
        TASK_UPDATED => match event.pointer("/task/task_id").and_then(Value::as_str) {
            Some(id) => SessionEventKind::TaskChanged {
                task_id: id.to_string(),
                live: event.get("task").is_some_and(task_is_live),
            },
            None => SessionEventKind::Other,
        },
        // A trim swaps old tool results for a placeholder and keeps every message: the
        // transcript is not shorter for it.
        COMPACT if event.get("trim").and_then(Value::as_bool) == Some(true) => SessionEventKind::Other,
        COMPACT => SessionEventKind::Compacted {
            tokens_before: event.get("tokens_before").and_then(Value::as_u64),
            tokens_after: event.get("tokens_after").and_then(Value::as_u64),
        },
        STEP_START => match event.get("step").and_then(Value::as_u64) {
            Some(step) => SessionEventKind::StepStarted { step },
            None => SessionEventKind::Other,
        },
        STEP_END => match event.get("step").and_then(Value::as_u64) {
            Some(step) => {
                let served = |k: &str| event.get("served").and_then(|s| s.get(k)).and_then(Value::as_str).map(str::to_string);
                SessionEventKind::StepEnded {
                    step,
                    usage: event.get("usage").cloned().unwrap_or(Value::Null),
                    provider: served("provider"),
                    model: served("model"),
                }
            }
            None => SessionEventKind::Other,
        },
        // Between two turns, more often than not: the frame names no turn, the event the one it
        // followed.
        MEMORY_EXTRACTED => {
            let served = |k: &str| event.get("served").and_then(|s| s.get(k)).and_then(Value::as_str).map(str::to_string);
            SessionEventKind::MemoryExtracted {
                id: format!("{MEMORY_TASK}:{}", field("turn_id")),
                ended: TaskEnd::new(MEMORY_TASK, field("outcome"))
                    .usage(event.get("usage").cloned().unwrap_or(Value::Null), None)
                    .served(served("provider"), served("model")),
            }
        }
        PROVIDER_SWITCHED => {
            let named = |k: &str| event.get(k).and_then(Value::as_str).map(str::to_string);
            SessionEventKind::ProviderSwitched { from: named("from"), to: named("to"), task: named("task") }
        }
        // A turn ended in an error: told only to the subscribers that did not start it. Spelled
        // here, not as a name of its own: `error` is a plain word everywhere else.
        "error" => SessionEventKind::TurnFailed { kind: field("code") },
        REWOUND => SessionEventKind::Rewound { messages: event.get("seq").and_then(Value::as_u64).unwrap_or(0) },
        TURN_COMPLETE => SessionEventKind::TurnComplete(completion(event)),
        _ => SessionEventKind::Other,
    }
}

/// A sub-agent's progress: the nested event when it is a step or a tool call, with the session
/// that made it; anything else it streams is not kept.
fn delegate_kind(event: &Value) -> SessionEventKind {
    let (Some(nested), Some(agent)) = (event.get("event"), event.get("agent_session_id").and_then(Value::as_str)) else {
        return SessionEventKind::Other;
    };
    match nested.get("kind").and_then(Value::as_str) {
        Some(name @ (TOOL_USE | TOOL_RESULT | STEP_START | STEP_END)) => {
            SessionEventKind::Delegate { agent_session: agent.to_string(), inner: Box::new(session_kind(name, nested)) }
        }
        _ => SessionEventKind::Other,
    }
}

/// The files a tool result says its call wrote; none when it says nothing.
pub(super) fn file_writes(result: &Value) -> Vec<FileWrite> {
    let Some(changes) = result.get(FILE_CHANGES).and_then(Value::as_array) else { return Vec::new() };
    changes
        .iter()
        .filter_map(|c| {
            let path = c.get("path").and_then(Value::as_str)?;
            let text = |k: &str| c.get(k).and_then(Value::as_str).map(str::to_string);
            let count = |k: &str| c.get(k).and_then(Value::as_u64).unwrap_or(0);
            Some(
                FileWrite::new(path, c.get("op").and_then(Value::as_str) == Some("create"))
                    .lines(count("added"), count("removed"))
                    .bytes(c.get("after_bytes").and_then(Value::as_u64))
                    .diff(text("unified_diff"), c.get("truncated").and_then(Value::as_bool).unwrap_or(false), text("omitted")),
            )
        })
        .collect()
}

pub(super) fn daemon_event(params: Value) -> EngineEvent {
    let field = |k: &str| params.get(k).and_then(Value::as_str).map(str::to_string);
    let session = field("session_id");
    let turn_id = field("turn_id").unwrap_or_default();
    let kind = match (params.get("kind").and_then(Value::as_str).unwrap_or(""), session) {
        (TURN_STARTED, Some(session)) => DaemonEventKind::TurnStarted { session, turn_id },
        (TURN_COMPLETED, Some(session)) => DaemonEventKind::TurnCompleted {
            session,
            turn_id,
            initiator: params.get("initiator").cloned().unwrap_or(Value::Null),
        },
        (SESSION_CREATED | SESSION_RESUMED, session) => DaemonEventKind::SessionsChanged { session, ended: false },
        (SESSION_EVICTED | SESSION_CLOSED | SESSION_DELETED, session) => {
            DaemonEventKind::SessionsChanged { session, ended: true }
        }
        (EVENTS_LAGGED, _) => DaemonEventKind::Lagged,
        (kind @ (MCP_CONNECT_FAILED | MCP_CONNECTED), _) => match field("server") {
            Some(server) => DaemonEventKind::McpServer { server, failed: kind == MCP_CONNECT_FAILED },
            None => DaemonEventKind::Other,
        },
        _ => DaemonEventKind::Other,
    };
    EngineEvent::Daemon { kind, event: params }
}

/// Whether an engine's build has the module that answers `mcp.status`.
pub(crate) fn has_mcp(modules: &[String]) -> bool {
    modules.iter().any(|m| m == MCP_MODULE)
}

/// The server a frame says failed to connect, when it is the engine's own event for that.
pub(crate) fn mcp_failed_server(frame: &Value) -> Option<&str> {
    if frame.get("method").and_then(Value::as_str) != Some(DAEMON_EVENT) {
        return None;
    }
    let params = frame.get("params")?;
    if params.get("kind").and_then(Value::as_str) != Some(MCP_CONNECT_FAILED) {
        return None;
    }
    params.get("server").and_then(Value::as_str)
}

/// The failures an `mcp.status` answer lists, as the events the engine would have sent when they
/// happened: `(server, event)`.
pub(crate) fn mcp_failures(status: &Value) -> Vec<(String, EngineEvent)> {
    let servers = status.get("servers").and_then(Value::as_array).into_iter().flatten();
    servers
        .filter(|s| s.get("state").and_then(Value::as_str) == Some("failed"))
        .filter_map(|s| {
            let name = s.get("name").and_then(Value::as_str)?;
            let error = s.get("error").and_then(Value::as_str).unwrap_or("connect failed");
            let params = json!({"kind": MCP_CONNECT_FAILED, "server": name, "error": error});
            Some((name.to_string(), event(json!({"method": DAEMON_EVENT, "params": params}))?))
        })
        .collect()
}

/// A question as the engine put it, with what it waits for.
pub(super) fn prompt(value: Value) -> Prompt {
    let field = |k: &str| value.get(k).and_then(Value::as_str).map(str::to_string);
    let waiting = match (field("prompt_type").as_deref(), field("tool_name").as_deref()) {
        (Some(QUESTION | MCP_ELICITATION), _) => Waiting::Answer,
        (_, Some(PLAN_TOOL)) => Waiting::Plan,
        _ => Waiting::Approval,
    };
    let (prompt_id, tool_use_id) = (field("prompt_id"), field("tool_use_id"));
    Prompt::new(value, prompt_id, tool_use_id, waiting)
}

pub(super) fn completion(event: &Value) -> Completion {
    let present = |k: &str| event.get(k).filter(|v| !v.is_null()).cloned();
    let count = |k: &str| event.get(k).and_then(Value::as_u64);
    Completion::new(
        event.get("stop_reason").cloned().unwrap_or(Value::Null),
        event.get("usage").cloned().unwrap_or(Value::Null),
    )
    .with_usage_breakdown(present("usage_breakdown"))
    .with_counts(count("api_calls"), count("tool_calls"))
    .with_context_tokens(event.pointer("/context/tokens").and_then(Value::as_u64))
    .with_structured_output(present("structured_output"))
    .with_message(present("message"))
}

/// How a finished task came out, off its row (`session.tasks`' shape).
pub(super) fn task_end(task: &Value) -> TaskEnd {
    let text = |v: Option<&Value>| v.and_then(Value::as_str).map(str::to_string);
    let ms = |k: &str| task.get(k).and_then(Value::as_u64);
    let ran = match (ms("started_ms"), ms("ended_ms")) {
        (Some(start), Some(end)) => Some(end.saturating_sub(start)),
        _ => None,
    };
    TaskEnd::new(text(task.get("kind")).unwrap_or_default(), text(task.get("status")).unwrap_or_default())
        .usage(task.get("usage").cloned().unwrap_or(Value::Null), ran)
        .started_by(text(task.pointer("/detail/tool_use_id")))
        .served(text(task.pointer("/detail/provider")), text(task.pointer("/detail/model")))
}

/// The text of one transcript message, whether its content is a string or blocks.
pub(super) fn message_text(message: &Value) -> String {
    match message.get("content") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// The project a session's `session.get` says it works in; empty for one with none.
pub(crate) fn project_root(answer: &Value) -> PathBuf {
    answer.get("project_root").and_then(Value::as_str).map(PathBuf::from).unwrap_or_default()
}
