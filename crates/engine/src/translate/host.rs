use super::*;

/// One of the frames a connection's own tools and hooks are called by.
#[derive(Debug)]
pub(crate) enum HostFrame {
    ToolCall(HostToolCall),
    ToolCallResolved { call_id: String, withdrawn: bool },
    HookCall(HostHookCall),
    HookCallResolved { call_id: String },
}

/// A call of a tool a connection declared.
#[derive(Debug)]
pub(crate) struct HostToolCall {
    /// The root session: what the answer names.
    pub session: String,
    /// The root session's turn the call is part of; `None` while it is idle (a delegate still
    /// running) or from an engine that does not say.
    pub turn_id: Option<String>,
    pub call_id: String,
    pub tool_use_id: String,
    pub name: String,
    pub input: Value,
    /// The delegate's own session, when a delegate made the call.
    pub agent_session: Option<String>,
    /// The calling session's working directory: a delegate in a worktree works in that worktree.
    pub cwd: Option<PathBuf>,
    /// The calling session's depth: 0 for the root, one more for each delegate down.
    pub depth: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HookEvent {
    PreToolUse,
    UserPromptSubmit,
    Other(String),
}

/// A hook a connection registered, called.
#[derive(Debug)]
pub(crate) struct HostHookCall {
    /// The root session: what the answer names.
    pub session: String,
    pub turn_id: Option<String>,
    pub call_id: String,
    pub event: HookEvent,
    pub input: Value,
    pub agent_session: Option<String>,
    /// As in [`HostToolCall`]: the calling session's, the same as the input's own.
    pub cwd: Option<PathBuf>,
    pub depth: Option<u32>,
}

/// What a frame says of one session's activity, for a reader deciding whether to read again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stir {
    TurnStarted,
    TurnEnded,
    Other,
    Reconnect,
}

/// A frame an engine sent unasked, as far as it shows that a session moved: its session and what
/// it did. `events_lagged` says events were lost, so anything may have moved (`Reconnect`, with
/// no session). Read, not taken.
pub(crate) fn stir(frame: &Value) -> Option<(String, Stir)> {
    let params = frame.get("params")?;
    match frame.get("method").and_then(Value::as_str)? {
        DAEMON_EVENT => {
            let kind = params.get("kind").and_then(Value::as_str)?;
            if kind == EVENTS_LAGGED {
                return Some((String::new(), Stir::Reconnect));
            }
            let session = params.get("session_id").and_then(Value::as_str)?.to_string();
            let stir = match kind {
                TURN_STARTED => Stir::TurnStarted,
                TURN_COMPLETED => Stir::TurnEnded,
                _ => Stir::Other,
            };
            Some((session, stir))
        }
        SESSION_EVENT => {
            let session = params.get("session_id").and_then(Value::as_str)?.to_string();
            let stir = match params.pointer("/event/kind").and_then(Value::as_str) {
                Some(TURN_COMPLETE | "error") => Stir::TurnEnded,
                _ => Stir::Other,
            };
            Some((session, stir))
        }
        _ => None,
    }
}

/// The frame a host's tool or hook is called by, or taken back by; `None` for any other. Read,
/// not taken: a frame that is not this link's goes on to [`event`] as it is.
pub(crate) fn host_frame(frame: &Value) -> Option<HostFrame> {
    if frame.get("method").and_then(Value::as_str) != Some(SESSION_EVENT) {
        return None;
    }
    let params = frame.get("params")?;
    let event = params.get("event")?;
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let call_id = text(event, "call_id")?;
    let session = text(params, "session_id").unwrap_or_default();
    let agent_session = text(event, "agent_session_id");
    let cwd = text(event, "cwd").map(PathBuf::from);
    let depth = event.get("depth").and_then(Value::as_u64).map(|d| d as u32);
    match event.get("kind").and_then(Value::as_str)? {
        HOST_TOOL_CALL => Some(HostFrame::ToolCall(HostToolCall {
            session,
            turn_id: text(params, "turn_id"),
            call_id,
            tool_use_id: text(event, "tool_use_id").unwrap_or_default(),
            name: text(event, "name")?,
            input: event.get("input").cloned().unwrap_or(Value::Null),
            agent_session,
            cwd,
            depth,
        })),
        HOST_TOOL_CALL_RESOLVED => Some(HostFrame::ToolCallResolved {
            call_id,
            withdrawn: event.get("resolution").and_then(Value::as_str) == Some(WITHDRAWN),
        }),
        HOOK_CALL => Some(HostFrame::HookCall(HostHookCall {
            session,
            turn_id: text(params, "turn_id"),
            call_id,
            event: match text(event, "hook_event").as_deref() {
                Some(PRE_TOOL_USE) => HookEvent::PreToolUse,
                Some(USER_PROMPT_SUBMIT) => HookEvent::UserPromptSubmit,
                other => HookEvent::Other(other.unwrap_or_default().to_string()),
            },
            input: event.get("input").cloned().unwrap_or(Value::Null),
            agent_session,
            cwd,
            depth,
        })),
        HOOK_CALL_RESOLVED => Some(HostFrame::HookCallResolved { call_id }),
        _ => None,
    }
}

/// A tool, as a connection declares it: delegates have it too.
pub(crate) fn host_tool_decl(spec: &ToolSpec) -> Value {
    let mut description = match spec.documentation() {
        Some(doc) => format!("{}\n\n{doc}", spec.description()),
        None => spec.description().to_string(),
    };
    if description.len() > MAX_DESCRIPTION {
        let mut end = MAX_DESCRIPTION;
        while !description.is_char_boundary(end) {
            end -= 1;
        }
        description.truncate(end);
    }
    json!({
        "name": spec.name(),
        "description": description,
        "input_schema": spec.input_schema(),
        "read_only": spec.is_read_only(),
        "destructive": spec.is_destructive(),
        "concurrency_safe": spec.is_concurrency_safe(),
        "timeout_ms": spec
            .call_timeout()
            .map_or(HOST_TOOL_TIMEOUT_MS, |t| u64::try_from(t.as_millis()).unwrap_or(u64::MAX))
            .clamp(HOST_TOOL_MIN_TIMEOUT_MS, HOST_TOOL_TIMEOUT_MS),
        "subagents": true,
    })
}

pub(crate) fn host_tools_params(decls: Vec<Value>) -> Value {
    json!({"host_tools": decls})
}

/// The tool names a `daemon.setHostTools` answer took.
pub(crate) fn adopted_tools(answer: &Value) -> Vec<String> {
    answer
        .get("host_tools")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|n| n.as_str().map(str::to_string))
        .collect()
}

/// What a `daemon.setHostTools` or `daemon.setHooks` answer refused: the entry's name when it
/// has one, and why.
pub(crate) fn refused(answer: &Value) -> Vec<(Option<String>, String)> {
    answer
        .get("refused")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|r| {
            let name = r.get("name").and_then(Value::as_str).map(str::to_string);
            let error = r.get("error").and_then(Value::as_str).unwrap_or("refused").to_string();
            (name, error)
        })
        .collect()
}

/// The hooks a connection registers: one before every tool call, which lets the call through
/// when it fails, and one on every message, which stops the message when it fails — a gate that
/// did not answer has not let anything through.
pub(crate) fn hooks_params(tool_hooks: bool, gates: bool) -> Value {
    let mut hooks = Vec::new();
    if tool_hooks {
        hooks.push(json!({"events": [PRE_TOOL_USE], "tools": ["*"], "timeout_ms": HOST_HOOK_TIMEOUT_MS, "on_error": "allow"}));
    }
    if gates {
        hooks.push(json!({"events": [USER_PROMPT_SUBMIT], "timeout_ms": HOST_HOOK_TIMEOUT_MS, "on_error": "block"}));
    }
    json!({"hooks": hooks})
}

/// The hooks [`hooks_params`] registers, one per event, as a link reports them.
pub(crate) fn registered_hooks(tool_hooks: bool, gates: bool) -> Vec<harnix_engine_link::HostHook> {
    let params = hooks_params(tool_hooks, gates);
    let mut out = Vec::new();
    for hook in params["hooks"].as_array().into_iter().flatten() {
        let tools: Vec<String> = hook["tools"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
        let on_error = hook["on_error"].as_str().unwrap_or("allow");
        for event in hook["events"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            out.push(harnix_engine_link::HostHook::new(event, tools.clone(), on_error));
        }
    }
    out
}

/// A tool's answer, as the engine reads it. A tool that failed, ran: only a call that could not
/// be made is an `error`, which also stops the calls running beside it. Structured content has
/// nowhere to go and is left out: a value's text is in the content already. An answer that ends
/// the turn says so (`end_turn`), with what the turn's end says when there is something.
pub(crate) fn tool_answer(session: &str, call_id: &str, out: Result<ToolOutput, ToolError>) -> Value {
    let mut answer = json!({"session_id": session, "call_id": call_id});
    let (key, value) = match out {
        Ok(out) => {
            let mut result = json!({"content": out.content(), "is_error": out.is_error()});
            if out.ends_turn() {
                result["end_turn"] = json!(true);
                if let Some(message) = out.end_message() {
                    result["end_message"] = json!(message);
                }
            }
            ("result", result)
        }
        Err(ToolError::Failed(m)) => ("result", json!({"content": m, "is_error": true})),
        Err(ToolError::Cancelled) => ("error", json!({"message": "cancelled"})),
        Err(ToolError::NotFound(m)) => ("error", json!({"message": m})),
        Err(other) => ("result", json!({"content": other.to_string(), "is_error": true})),
    };
    answer[key] = value;
    answer
}

pub(crate) fn tool_progress(session: &str, call_id: &str, message: &str) -> Value {
    json!({"session_id": session, "call_id": call_id, "message": message})
}

/// What a connection's hook decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HookVerdict {
    Proceed { context: Option<String> },
    Block(String),
}

pub(crate) fn hook_answer(session: &str, call_id: &str, verdict: HookVerdict) -> Value {
    let mut answer = json!({"session_id": session, "call_id": call_id});
    match verdict {
        HookVerdict::Block(message) => {
            answer["decision"] = json!("block");
            if !message.is_empty() {
                answer["message"] = json!(message);
            }
        }
        HookVerdict::Proceed { context } => {
            answer["decision"] = json!("proceed");
            if let Some(context) = context {
                answer["additional_context"] = json!(context);
            }
        }
    }
    answer
}

/// A tool hook's input: the tool, its input, the session that called it and where it works.
pub(crate) fn pre_tool_use(input: &Value) -> (String, Value, Option<String>, Option<PathBuf>) {
    let text = |k: &str| input.get(k).and_then(Value::as_str).map(str::to_string);
    (
        text("tool_name").unwrap_or_default(),
        input.get("tool_input").cloned().unwrap_or(Value::Null),
        text("session_id"),
        text("cwd").map(PathBuf::from),
    )
}

/// A prompt hook's input: the message, how it is delivered, and the session it is for.
pub(crate) fn user_prompt(input: &Value) -> (String, Delivery, Option<String>) {
    let text = |k: &str| input.get(k).and_then(Value::as_str).map(str::to_string);
    let delivery = match text("delivery").as_deref() {
        // Spelled here, not as a constant: the hub has the word for its own steering.
        Some("steer") => Delivery::Steer,
        _ => Delivery::Turn,
    };
    (text("user_prompt").unwrap_or_default(), delivery, text("session_id"))
}
