use super::*;

/// A frame a host tool's permission ask is judged from: a call of a tool and its end — a
/// delegate's mirrored in its progress — a permission ask about one, and an ask resolved.
#[derive(Debug, PartialEq)]
pub(crate) enum PermitFrame {
    ToolUse { session: String, id: String, name: String, input: Value },
    ToolResult { session: String, id: String },
    Asked { session: String, tool_name: String, tool_use_id: String },
    Resolved { prompt_id: String },
}

/// The [`PermitFrame`] `frame` is, if any.
pub(crate) fn permit_frame(frame: &Value) -> Option<PermitFrame> {
    if frame.get("method").and_then(Value::as_str) != Some(SESSION_EVENT) {
        return None;
    }
    let params = frame.get("params")?;
    let session = params.get("session_id").and_then(Value::as_str)?.to_string();
    let mut event = params.get("event")?;
    let nested = event.get("kind").and_then(Value::as_str) == Some(SUBAGENT_PROGRESS);
    if nested {
        event = event.get("event")?;
    }
    let text = |k: &str| event.get(k).and_then(Value::as_str).map(str::to_string);
    match event.get("kind").and_then(Value::as_str)? {
        TOOL_USE => Some(PermitFrame::ToolUse {
            session,
            id: text("id")?,
            name: text("name")?,
            input: event.get("input").cloned().unwrap_or(Value::Null),
        }),
        TOOL_RESULT => Some(PermitFrame::ToolResult { session, id: text("id")? }),
        // A delegate's ask is the root session's own frame, not mirrored.
        PROMPT if !nested => {
            if text("prompt_type").is_some_and(|t| t != PERMISSION) {
                return None;
            }
            Some(PermitFrame::Asked { session, tool_name: text("tool_name")?, tool_use_id: text("tool_use_id")? })
        }
        PROMPT_RESOLVED if !nested => Some(PermitFrame::Resolved { prompt_id: text("prompt_id")? }),
        _ => None,
    }
}

/// The ask a frame is.
pub(crate) fn prompt_id(frame: &Value) -> Option<String> {
    frame.pointer("/params/event/prompt_id").and_then(Value::as_str).map(str::to_string)
}

/// An ask, with the tool's own question beside the engine's line.
pub(crate) fn with_tool_question(frame: &mut Value, question: &str) {
    if let Some(Value::Object(event)) = frame.pointer_mut("/params/event") {
        event.insert("tool_question".into(), json!(question));
    }
}

/// The answer to a permission ask: permitted, or refused with why.
pub(crate) fn permit_answer(session: &str, prompt_id: &str, decision: Result<(), String>) -> Value {
    let decision = match decision {
        Ok(()) => json!({"type": "permit"}),
        Err(why) => json!({"type": "deny", "reason": why}),
    };
    json!({"session_id": session, "prompt_id": prompt_id, "prompt_type": PERMISSION, "decision": decision})
}
