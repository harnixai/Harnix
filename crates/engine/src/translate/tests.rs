#![cfg(test)]

use super::*;

#[test]
fn a_model_choice_names_only_what_it_changes() {
    let choice = ModelChoice { model: Some("m".into()), effort: Some(Some("high".into())), thinking: Some(None), ..Default::default() };
    assert_eq!(set_model_params("s", &choice), json!({"session_id": "s", "model": "m", "effort": "high", "thinking": null}));
    let provider = ModelChoice { provider: Some("p".into()), ..Default::default() };
    assert_eq!(set_model_params("s", &provider), json!({"session_id": "s", "provider": "p"}));
}

#[test]
fn a_frame_says_which_session_moved_and_whether_a_turn_began_or_ended() {
    let daemon = |kind: &str, session: Option<&str>| json!({"method": DAEMON_EVENT, "params": {"kind": kind, "session_id": session}});
    let session = |kind: &str| json!({"method": SESSION_EVENT, "params": {"session_id": "s", "event": {"kind": kind}}});
    assert_eq!(stir(&daemon("turn_started", Some("s"))), Some(("s".into(), Stir::TurnStarted)));
    assert_eq!(stir(&daemon("turn_completed", Some("s"))), Some(("s".into(), Stir::TurnEnded)));
    assert_eq!(stir(&daemon("session_created", Some("s"))), Some(("s".into(), Stir::Other)));
    assert_eq!(stir(&daemon("events_lagged", None)), Some((String::new(), Stir::Reconnect)));
    assert_eq!(stir(&daemon("session_created", None)), None, "no session named");
    assert_eq!(stir(&session("turn_complete")), Some(("s".into(), Stir::TurnEnded)));
    assert_eq!(stir(&session("error")), Some(("s".into(), Stir::TurnEnded)));
    assert_eq!(stir(&session("text_delta")), Some(("s".into(), Stir::Other)));
    assert_eq!(stir(&json!({"id": 3, "result": {}})), None);
}

fn session(event: Value) -> EngineEvent {
    event_of(json!({"jsonrpc": "2.0", "method": SESSION_EVENT, "params": {"session_id": "s", "turn_id": "t", "event": event}}))
}

fn event_of(frame: Value) -> EngineEvent {
    super::event(frame).expect("an event")
}

fn kind(e: EngineEvent) -> SessionEventKind {
    match e {
        EngineEvent::Session { kind, .. } => kind,
        other => panic!("not a session event: {other:?}"),
    }
}

#[test]
fn a_session_event_keeps_the_engines_value_and_says_what_it_is() {
    let e = session(json!({"kind": "text_delta", "text": "hel"}));
    let EngineEvent::Session { session, turn_id, kind, event } = e else { panic!() };
    assert_eq!((session.as_str(), turn_id.as_str()), ("s", "t"));
    assert_eq!(kind, SessionEventKind::Fragment(Fragment::new(Joins::Answer, "text", "hel")));
    assert_eq!(event, json!({"kind": "text_delta", "text": "hel"}));

    let args = kind_of(json!({"kind": "tool_args_delta", "id": "c", "partial_json": "{"}));
    assert_eq!(args, SessionEventKind::Fragment(Fragment::new(Joins::ToolArgs("c".into()), "partial_json", "{")));
    assert_eq!(
        kind_of(json!({"kind": "task_finished", "task": {"task_id": "k"}})),
        SessionEventKind::Task { task_id: "k".into(), started: false, session: None, live: false, ended: Some(TaskEnd::default()) }
    );
    assert_eq!(
        kind_of(json!({"kind": "task_started", "task": {"task_id": "k", "detail": {"agent_session_id": "sub"}}})),
        SessionEventKind::Task { task_id: "k".into(), started: true, session: Some("sub".into()), live: false, ended: None }
    );
    let member = json!({"kind": "task_started", "task": {"task_id": "member-1", "status": "idle"}});
    assert_eq!(
        kind_of(member),
        SessionEventKind::Task { task_id: "member-1".into(), started: true, session: None, live: false, ended: None }
    );
    let running = json!({"kind": "task_started", "task": {"task_id": "k", "status": "running"}});
    assert!(matches!(kind_of(running), SessionEventKind::Task { live: true, .. }));
    let updated = |status: &str| json!({"kind": "task_updated", "task": {"task_id": "k", "status": status}});
    assert_eq!(kind_of(updated("running")), SessionEventKind::TaskChanged { task_id: "k".into(), live: true });
    assert_eq!(kind_of(updated("idle")), SessionEventKind::TaskChanged { task_id: "k".into(), live: false });
    assert_eq!(kind_of(json!({"kind": "task_updated"})), SessionEventKind::Other);
    assert_eq!(kind_of(json!({"kind": "compact", "strategy": "MicroCompact", "trim": true})), SessionEventKind::Other);
    assert_eq!(
        kind_of(json!({"kind": "compact", "strategy": "Summary", "tokens_before": 9000, "tokens_after": 2000})),
        SessionEventKind::Compacted { tokens_before: Some(9000), tokens_after: Some(2000) }
    );
    assert_eq!(kind_of(json!({"kind": "assistant_message"})), SessionEventKind::Other);
    let extracted = json!({"kind": "memory_extracted", "turn_id": "t7", "outcome": "saved", "saved": 2,
        "usage": {"input_tokens": 900, "output_tokens": 40}, "served": {"provider": "p", "model": "m"}});
    assert_eq!(
        kind_of(extracted),
        SessionEventKind::MemoryExtracted {
            id: "memory:t7".into(),
            ended: TaskEnd::new("memory", "saved")
                .usage(json!({"input_tokens": 900, "output_tokens": 40}), None)
                .served(Some("p".into()), Some("m".into())),
        }
    );
}

/// What a turn's record is made of, read off the frames that carry it.
#[test]
fn a_steps_tasks_and_ends_points_are_read_off_their_frames() {
    assert_eq!(kind_of(json!({"kind": "step_start", "step": 1})), SessionEventKind::StepStarted { step: 1 });
    let usage = json!({"input_tokens": 10, "output_tokens": 2});
    assert_eq!(
        kind_of(json!({"kind": "step_end", "step": 1, "stop_reason": "tool_use", "tool_calls": 1, "usage": usage, "seq": 4,
            "served": {"provider": "deepseek", "model": "flash"}})),
        SessionEventKind::StepEnded { step: 1, usage: usage.clone(), provider: Some("deepseek".into()), model: Some("flash".into()) }
    );
    assert_eq!(
        kind_of(json!({"kind": "step_end", "step": 0, "usage": usage})),
        SessionEventKind::StepEnded { step: 0, usage: usage.clone(), provider: None, model: None }
    );
    assert_eq!(
        kind_of(json!({"kind": "provider_switched", "from": "a", "to": "b", "reason": [], "task": "main"})),
        SessionEventKind::ProviderSwitched { from: Some("a".into()), to: Some("b".into()), task: Some("main".into()) }
    );
    assert_eq!(
        kind_of(json!({"kind": "error", "code": "rate_limited", "message": "rate_limited: slow down", "retryable": true})),
        SessionEventKind::TurnFailed { kind: "rate_limited".into() }
    );
    let finished = json!({"kind": "task_finished", "task": {"task_id": "k", "kind": "agent", "status": "done",
        "started_ms": 1000, "ended_ms": 4500, "usage": usage,
        "detail": {"agent_session_id": "sub", "tool_use_id": "tu1", "provider": "deepseek", "model": "flash", "description": "secret"}}});
    let SessionEventKind::Task { ended: Some(end), session, .. } = kind_of(finished) else { panic!() };
    assert_eq!(session.as_deref(), Some("sub"));
    assert_eq!(
        end,
        TaskEnd::new("agent", "done")
            .usage(usage.clone(), Some(3500))
            .started_by(Some("tu1".into()))
            .served(Some("deepseek".into()), Some("flash".into()))
    );
    let complete = json!({"kind": "turn_complete", "stop_reason": "end_turn", "api_calls": 2, "tool_calls": 1, "seq": 14,
        "usage": usage, "usage_breakdown": {"own": usage, "side": {}, "delegates": {}},
        "context": {"tokens": 120000, "compact_threshold": 150000, "window": 200000}, "persisted": true});
    let SessionEventKind::TurnComplete(c) = kind_of(complete) else { panic!() };
    assert_eq!((c.api_calls, c.tool_calls, c.context_tokens), (Some(2), Some(1), Some(120000)));
    assert_eq!(c.usage_breakdown, Some(json!({"own": usage, "side": {}, "delegates": {}})));
    let SessionEventKind::TurnComplete(bare) = kind_of(json!({"kind": "turn_complete", "stop_reason": "end_turn"})) else { panic!() };
    assert_eq!((bare.usage_breakdown, bare.api_calls, bare.context_tokens), (None, None, None));
}

fn kind_of(event: Value) -> SessionEventKind {
    kind(session(event))
}

#[test]
fn the_files_a_tool_result_wrote_are_read_off_it_and_off_a_sub_agents() {
    let change = json!({"path": "/w/src/a.rs", "op": "modify", "before_hash": "sha256:1", "after_hash": "sha256:2",
        "before_bytes": 10, "after_bytes": 12, "added": 3, "removed": 1,
        "unified_diff": "--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1 +1 @@\n-a\n+b\n", "truncated": false, "omitted": null});
    let created = json!({"path": "/w/big.bin", "op": "create", "before_hash": null, "after_hash": null, "before_bytes": null,
        "after_bytes": 99, "added": 0, "removed": 0, "unified_diff": null, "truncated": false, "omitted": "binary"});
    let result = json!({"kind": "tool_result", "id": "u", "name": "Write", "content": "ok", "is_error": false, "file_changes": [change, created]});
    let SessionEventKind::ToolResult { id, is_error, wrote } = kind_of(result.clone()) else { panic!() };
    assert_eq!((id.as_str(), is_error, wrote.len()), ("u", false, 2));
    assert_eq!(
        wrote[0],
        FileWrite::new("/w/src/a.rs", false)
            .lines(3, 1)
            .bytes(Some(12))
            .diff(Some("--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1 +1 @@\n-a\n+b\n".into()), false, None)
    );
    assert_eq!(wrote[1], FileWrite::new("/w/big.bin", true).bytes(Some(99)).diff(None, false, Some("binary".into())));
    // A tool that writes nothing says nothing.
    let plain = kind_of(json!({"kind": "tool_result", "id": "v", "content": "x"}));
    assert_eq!(plain, SessionEventKind::ToolResult { id: "v".into(), is_error: false, wrote: Vec::new() });
    // A sub-agent's: its session with the call or result, and nothing for the rest of its stream.
    let nested = kind_of(json!({"kind": "subagent_progress", "agent_session_id": "sub", "event": result}));
    assert!(matches!(&nested, SessionEventKind::Delegate { agent_session, inner }
        if agent_session == "sub" && matches!(&**inner, SessionEventKind::ToolResult { wrote, .. } if wrote.len() == 2)));
    assert_eq!(kind_of(json!({"kind": "subagent_progress", "agent_session_id": "sub", "event": {"kind": "text_delta", "text": "x"}})), SessionEventKind::Other);
    assert_eq!(kind_of(json!({"kind": "subagent_progress", "event": {"kind": "tool_result", "id": "w"}})), SessionEventKind::Other, "no session to tell it by");
}

/// A sub-agent's steps and tool calls are told by its session.
#[test]
fn a_sub_agents_steps_and_tool_calls_are_told_by_its_session() {
    let sub = |event: Value| kind_of(json!({"kind": "subagent_progress", "agent_session_id": "sub", "event": event}));
    let delegate = |inner: SessionEventKind| SessionEventKind::Delegate { agent_session: "sub".into(), inner: Box::new(inner) };
    assert_eq!(sub(json!({"kind": "step_start", "step": 2})), delegate(SessionEventKind::StepStarted { step: 2 }));
    assert_eq!(sub(json!({"kind": "tool_use", "id": "t", "name": "Grep"})), delegate(SessionEventKind::ToolCall { id: "t".into(), name: "Grep".into() }));
    assert_eq!(
        sub(json!({"kind": "tool_result", "id": "t", "is_error": true})),
        delegate(SessionEventKind::ToolResult { id: "t".into(), is_error: true, wrote: Vec::new() })
    );
    assert!(matches!(sub(json!({"kind": "step_end", "step": 2, "usage": {}})), SessionEventKind::Delegate { .. }));
}

#[test]
fn a_question_says_what_it_waits_for() {
    let asked = |e: Value| match kind_of(e) {
        SessionEventKind::Asked(p) => p,
        other => panic!("{other:?}"),
    };
    let p = asked(json!({"kind": "prompt", "prompt_id": "p", "tool_use_id": "u", "tool_name": "Bash"}));
    assert_eq!((p.prompt_id.as_deref(), p.tool_use_id.as_deref(), p.waiting), (Some("p"), Some("u"), Waiting::Approval));
    assert_eq!(asked(json!({"kind": "prompt", "prompt_type": "question"})).waiting, Waiting::Answer);
    assert_eq!(asked(json!({"kind": "prompt", "prompt_type": "mcp_elicitation"})).waiting, Waiting::Answer);
    assert_eq!(asked(json!({"kind": "prompt", "tool_name": "ExitPlanMode"})).waiting, Waiting::Plan);
    assert_eq!(
        kind_of(json!({"kind": "prompt_resolved", "prompt_id": "p", "resolution": "withdrawn", "reason": "timed_out"})),
        SessionEventKind::AskResolved { prompt_id: "p".into(), answered: false }
    );
    assert_eq!(
        kind_of(json!({"kind": "prompt_resolved", "prompt_id": "p", "resolution": "answered"})),
        SessionEventKind::AskResolved { prompt_id: "p".into(), answered: true }
    );
    assert_eq!(kind_of(json!({"kind": "prompt_resolved"})), SessionEventKind::Other);
}

#[test]
fn a_dropped_subscription_and_the_engines_own_events_are_told_apart() {
    assert!(matches!(
        session(json!({"kind": "subscription_dropped"})),
        EngineEvent::SubscriptionDropped { session } if session == "s"
    ));
    let daemon = |p: Value| match event_of(json!({"jsonrpc": "2.0", "method": DAEMON_EVENT, "params": p})) {
        EngineEvent::Daemon { kind, .. } => kind,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        daemon(json!({"kind": "turn_completed", "session_id": "s", "turn_id": "t", "initiator": "schedule"})),
        DaemonEventKind::TurnCompleted { session: "s".into(), turn_id: "t".into(), initiator: json!("schedule") }
    );
    assert_eq!(
        daemon(json!({"kind": "session_deleted", "session_id": "s"})),
        DaemonEventKind::SessionsChanged { session: Some("s".into()), ended: true }
    );
    assert_eq!(daemon(json!({"kind": "events_lagged"})), DaemonEventKind::Lagged);
    assert_eq!(
        daemon(json!({"kind": "mcp_connect_failed", "server": "x", "error": "e"})),
        DaemonEventKind::McpServer { server: "x".into(), failed: true }
    );
    assert_eq!(
        daemon(json!({"kind": "mcp_connected", "server": "x"})),
        DaemonEventKind::McpServer { server: "x".into(), failed: false }
    );
    assert!(super::event(json!({"jsonrpc": "2.0", "id": 3, "result": {}})).is_none(), "a reply is no event");
}

#[test]
fn a_completion_is_the_points_a_caller_acts_on() {
    let SessionEventKind::TurnComplete(c) = kind_of(json!({
        "kind": "turn_complete", "stop_reason": "end_turn", "usage": {"input_tokens": 1},
        "structured_output": null, "message": "said",
    })) else {
        panic!()
    };
    assert_eq!(c.stop_reason, json!("end_turn"));
    assert_eq!(c.structured_output, None, "null is not an output");
    assert_eq!(c.message, Some(json!("said")));
}

#[test]
fn a_host_frame_is_one_of_four_and_anything_else_is_not() {
    let frame = |event: Value| json!({"jsonrpc": "2.0", "method": SESSION_EVENT, "params": {"session_id": "s", "turn_id": "t", "event": event}});
    let Some(HostFrame::ToolCall(call)) = host_frame(&frame(json!({
        "kind": "host_tool_call", "call_id": "c", "tool_use_id": "u", "name": "n", "input": {"a": 1}, "agent_session_id": "sub",
        "cwd": "/w/.harnix/worktrees/x", "depth": 2,
    }))) else {
        panic!()
    };
    assert_eq!((call.session.as_str(), call.call_id.as_str(), call.name.as_str()), ("s", "c", "n"));
    assert_eq!(call.turn_id.as_deref(), Some("t"));
    // A call made while the root session is idle names no turn.
    let idle = json!({"jsonrpc": "2.0", "method": SESSION_EVENT, "params": {"session_id": "s", "turn_id": null, "event": {"kind": "host_tool_call", "call_id": "c", "name": "n"}}});
    let Some(HostFrame::ToolCall(idle)) = host_frame(&idle) else { panic!() };
    assert_eq!(idle.turn_id, None);
    assert_eq!((call.input.clone(), call.agent_session.as_deref()), (json!({"a": 1}), Some("sub")));
    assert_eq!((call.cwd.as_deref(), call.depth), (Some(std::path::Path::new("/w/.harnix/worktrees/x")), Some(2)));
    assert!(matches!(
        host_frame(&frame(json!({"kind": "host_tool_call_resolved", "call_id": "c", "resolution": "withdrawn"}))),
        Some(HostFrame::ToolCallResolved { withdrawn: true, .. })
    ));
    assert!(matches!(
        host_frame(&frame(json!({"kind": "host_tool_call_resolved", "call_id": "c", "resolution": "answered"}))),
        Some(HostFrame::ToolCallResolved { withdrawn: false, .. })
    ));
    let Some(HostFrame::HookCall(hook)) = host_frame(&frame(json!({"kind": "hook_call", "call_id": "h", "hook_event": "UserPromptSubmit", "input": {}}))) else {
        panic!()
    };
    assert_eq!((hook.event, hook.turn_id.as_deref()), (HookEvent::UserPromptSubmit, Some("t")));
    // An older engine's frame says neither.
    assert_eq!((hook.cwd, hook.depth), (None, None));
    let Some(HostFrame::HookCall(hook)) =
        host_frame(&frame(json!({"kind": "hook_call", "call_id": "h", "hook_event": "PreToolUse", "input": {}, "cwd": "/w", "depth": 1})))
    else {
        panic!()
    };
    assert_eq!((hook.cwd, hook.depth), (Some(PathBuf::from("/w")), Some(1)));
    assert!(matches!(host_frame(&frame(json!({"kind": "hook_call_resolved", "call_id": "h"}))), Some(HostFrame::HookCallResolved { .. })));
    assert!(host_frame(&frame(json!({"kind": "text_delta", "text": "x"}))).is_none());
    assert!(host_frame(&json!({"jsonrpc": "2.0", "method": DAEMON_EVENT, "params": {"event": {"kind": "hook_call", "call_id": "h"}}})).is_none());
}

struct Quiet(ToolSpec);

#[async_trait::async_trait]
impl harnix_engine_api::Tool for Quiet {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }
    async fn call(&self, _: harnix_engine_api::ToolCx, _: Value) -> Result<ToolOutput, ToolError> {
        Ok(ToolOutput::text(""))
    }
}

fn layer(scene: harnix_engine_api::SceneLayer) -> harnix_engine_link::ExpandedScene {
    let id = scene.id().to_string();
    harnix_engine_link::SceneLayers::new(&[scene]).unwrap().get(&id).cloned().unwrap()
}

#[test]
fn a_session_is_created_on_its_layers_base_with_what_the_layer_adds() {
    use harnix_engine_api::{PromptText, SceneBase, SceneLayer};
    let tool = std::sync::Arc::new(Quiet(ToolSpec::new("Probe", "p", json!({"type": "object"}))));
    let probe = layer(
        SceneLayer::new("probe", SceneBase::builtin("harnix"))
            .prompt(PromptText::plain("one"))
            .prompt(PromptText::plain("two"))
            .prompts_from("harnix:probe")
            .tool(tool.clone())
            .auto_name(false),
    );
    let setup = SessionSetup::new().scene(Some(probe));
    let sent = set_up(json!({"scene": "probe", "options": {"model": "m"}}), &setup);
    assert_eq!(sent["scene"], "harnix");
    let options = &sent["options"];
    assert_eq!((&options["model"], &options["attended"], &options["auto_name"]), (&json!("m"), &json!(true), &json!(false)));
    assert_eq!(options["settings"]["prompt"], json!({"append": [{"name": "harnix:probe", "text": "one"}, {"name": "harnix:probe.2", "text": "two"}]}));
    assert_eq!(options["host_tools"][0]["name"], "Probe");
    assert!(options["host_tools"][0].get("permit").is_none(), "an attended one's tool is asked about");
    assert!(options.get("skill_dirs").is_none());

    let quiet = layer(SceneLayer::new("quiet", SceneBase::builtin("code")).tool(tool).interactive(false));
    // The caller's own session settings are kept beside what the layer adds; an unattended
    // layer's tools allow themselves, not through the session's settings.
    let caller = json!({"permissions": {"deny": ["Probe"]}});
    let sent = set_up(json!({"options": {"settings": caller}}), &SessionSetup::new().scene(Some(quiet)));
    assert_eq!((&sent["scene"], &sent["options"]["attended"]), (&json!("code"), &json!(false)));
    assert_eq!(sent["options"]["settings"], json!({"permissions": {"deny": ["Probe"]}}));
    assert_eq!(sent["options"]["host_tools"][0]["permit"], "allow");
    assert!(sent["options"].get("auto_name").is_none());

    let plain = set_up(Value::Null, &SessionSetup::new().skill_dirs(vec![PathBuf::from("/s/a")]));
    assert_eq!(plain, json!({"options": {"attended": true, "skill_dirs": [{"path": "/s/a"}]}}));
}

#[test]
fn a_client_is_told_the_models_and_nothing_of_how_they_are_reached() {
    let answer = json!({
        "order": ["acme", "bare"],
        "providers": [
            {"id": "acme", "api": "openai_chat", "base_url": "https://acme.invalid/v1", "tiers": {"strong": "m-1", "fast": "m-0"}, "models": ["m-2", {"id": "m-3", "max_output": 8192}], "credential_present": true},
            {"id": "bare", "api": "anthropic", "builtin": true},
        ],
    });
    assert_eq!(
        serde_json::to_value(model_choices(&answer)).unwrap(),
        json!({
            "default_provider": "acme",
            "providers": {
                "acme": {"default_model": "m-1", "models": ["m-2", "m-3", "m-1", "m-0"], "credential_present": true},
                "bare": {"default_model": null, "models": [], "credential_present": false},
            },
        })
    );
}

#[test]
fn a_persons_session_takes_questions_and_forms_unless_nobody_attends_it() {
    use harnix_engine_api::{SceneBase, SceneLayer};
    let sent = set_up(Value::Null, &SessionSetup::new().person(true));
    assert_eq!(sent["options"]["prompt_types"], json!(["permission", "question", "mcp_elicitation"]));
    assert!(set_up(Value::Null, &SessionSetup::new()).pointer("/options/prompt_types").is_none(), "an extension's");
    let quiet = layer(SceneLayer::new("quiet", SceneBase::builtin("code")).interactive(false));
    let sent = set_up(Value::Null, &SessionSetup::new().scene(Some(quiet)).person(true));
    assert!(sent.pointer("/options/prompt_types").is_none(), "an unattended one's");
}

#[tokio::test]
async fn an_answer_reaches_the_engine_in_its_shape() {
    struct Echo;
    #[async_trait::async_trait]
    impl Rpc for Echo {
        async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
            Ok(json!({"method": method, "params": params}))
        }
    }
    let ops = AgixOps(Arc::new(Echo));
    let sent = |params: Value| {
        let ops = &ops;
        async move { ops.respond(params).await.unwrap() }
    };
    let decision = json!({"session_id": "s", "prompt_id": "p", "decision": {"type": "permit"}});
    assert_eq!(sent(decision.clone()).await, json!({"method": "session.respondToPrompt", "params": decision}));
    let declined = sent(json!({"session_id": "s", "prompt_id": "p", "prompt_type": "question", "answer": {"type": "decline"}})).await;
    assert_eq!(declined["params"]["answer"], json!({"type": "decline", "reason": "declined"}));
    let said = sent(json!({"prompt_type": "question", "answer": {"type": "decline", "reason": "later"}})).await;
    assert_eq!(said["params"]["answer"]["reason"], "later");
    let form = sent(json!({"prompt_type": "mcp_elicitation", "answer": {"type": "decline", "reason": "no"}})).await;
    assert_eq!(form["params"]["answer"], json!({"type": "decline"}));
    let accepted = sent(json!({"prompt_type": "mcp_elicitation", "answer": {"type": "accept", "content": {"n": 1}}})).await;
    assert_eq!(accepted["params"]["answer"], json!({"type": "accept", "content": {"n": 1}}));
}

#[tokio::test]
async fn set_prompt_sends_only_what_it_was_given() {
    struct Echo;
    #[async_trait::async_trait]
    impl Rpc for Echo {
        async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
            Ok(json!({"method": method, "params": params}))
        }
    }
    let ops = AgixOps(Arc::new(Echo));
    let blocks = harnix_engine_link::append_blocks(None, Some("a"));
    let sent = ops.set_prompt("s", Some(Some(blocks)), None).await.unwrap();
    assert_eq!(sent, json!({"method": "session.setPrompt", "params": {"session_id": "s", "append": [{"name": "session", "text": "a"}]}}));
    let sent = ops.set_prompt("s", Some(None), Some(Some("o".into()))).await.unwrap();
    assert_eq!(sent["params"], json!({"session_id": "s", "append": null, "override": "o"}));
}

/// A permission mode is set by name and answered with the mode the session is in, the one
/// asked for and whether the settings narrowed it; only `session.resume` reads which mode a
/// session is in, for one of the scene and project the hub knows it by.
#[tokio::test]
async fn a_permission_mode_is_set_and_read_in_the_engines_terms() {
    struct Engine(std::sync::Mutex<Vec<(String, Value)>>);
    #[async_trait::async_trait]
    impl Rpc for Engine {
        async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
            self.0.lock().unwrap().push((method.to_string(), params.clone()));
            Ok(match method {
                SESSION_SET_PERMISSION_MODE => json!({"session_id": "s", "mode": "default", "requested": "bypassPermissions", "clamped": true}),
                SESSION_RESUME => json!({"session_id": "s", "status": "already_active", "permission": {"mode": "plan", "prompts": true}}),
                _ => json!({}),
            })
        }
    }
    let engine = Arc::new(Engine(Default::default()));
    let ops = AgixOps(engine.clone());
    let set = ops.set_permission_mode("s", "bypassPermissions").await.unwrap();
    assert_eq!(set, PermissionModeChoice::new("default", "bypassPermissions", true));
    let info = SessionInfo::new(json!({"session_id": "s", "scene": "code", "project_root": "/p"}));
    assert_eq!(ops.permission_mode("s", &info).await.unwrap().as_deref(), Some("plan"));
    let calls = engine.0.lock().unwrap().clone();
    assert_eq!(calls[0], ("session.setPermissionMode".to_string(), json!({"session_id": "s", "mode": "bypassPermissions"})));
    assert_eq!(calls[1].0, "session.resume");
    assert_eq!(calls[1].1, json!({"session_id": "s", "scene": "code", "project_root": "/p", "options": {"attended": true}}));

    assert_eq!(permission_mode_choice(&json!({"mode": "plan"}), "plan").unwrap(), PermissionModeChoice::new("plan", "plan", false));
    assert!(permission_mode_choice(&json!({}), "plan").is_err(), "no mode said");
}

/// A change of a session's permission mode, by its host or by the model's plan mode, is the
/// mode it is in now; one that names none is nothing the hub acts on.
#[test]
fn a_permission_mode_frame_is_the_mode_the_session_is_in() {
    for source in ["host", "model"] {
        let frame = session(json!({"kind": "permission_mode_changed", "mode": "plan", "source": source}));
        assert_eq!(kind(frame), SessionEventKind::PermissionModeChanged { mode: "plan".into() });
    }
    assert_eq!(kind(session(json!({"kind": "permission_mode_changed"}))), SessionEventKind::Other);
}

fn ask(to: RewindTo) -> RewindParams {
    serde_json::from_value(json!({"session_id": "s", "to": to})).unwrap()
}

#[test]
fn a_rewind_names_one_target_and_always_its_scope() {
    let mut dry = ask(RewindTo::Turn("t1".into()));
    dry.dry_run = true;
    let sent = rewind_params("s", &dry).unwrap();
    assert_eq!(
        sent,
        json!({"session_id": "s", "to_turn": "t1", "scope": "both", "dry_run": true, "fork_first": false, "force": false, "allow_partial": false})
    );
    assert_eq!(rewind_params("s", &ask(RewindTo::Start)).unwrap()["to_start"], true);
    let call = rewind_params("s", &ask(RewindTo::ToolUse("u1".into()))).unwrap();
    assert_eq!((&call["to_tool_use"], &call["scope"]), (&json!("u1"), &json!("files")), "a tool use takes the files alone");
    let mut conversation = ask(RewindTo::Start);
    conversation.scope = Some(RewindScope::Conversation);
    assert_eq!(rewind_params("s", &conversation).unwrap()["scope"], "conversation");
    assert!(rewind_params("s", &ask(RewindTo::BeforeTurn("t2".into()))).is_err(), "the hub resolves it first");
}

#[test]
fn a_rewinds_answer_gives_each_removed_turn_its_text() {
    let answer = json!({
        "session_id": "s", "rewind_id": "r1", "dry_run": true, "scope": "both",
        "cut": {"to_turn": "t1", "to_tool_use": null, "to_start": false},
        "conversation": {"messages_before": 6, "messages_after": 2, "removed_turns": [
            {"turn_id": "t2", "prompt": [{"type": "text", "text": "fix a"}, {"type": "image"}, {"type": "text", "text": "and b"}]}
        ]},
        "files": {"restored": [{"path": "a.rs", "to": "file", "sha256": "x", "outside_project": false, "unverified": false}],
                  "skipped": [{"path": "b.rs", "issue": "modified", "detail": "changed", "overridable_by": "force"}],
                  "overwrote_external": []},
        "fork_session_id": null
    });
    let mut dry = ask(RewindTo::Turn("t1".into()));
    dry.dry_run = true;
    let got = rewound("s", &dry, &answer);
    assert_eq!((got.rewind_id.as_str(), got.dry_run, got.scope), ("r1", true, RewindScope::Both));
    let conversation = got.conversation.unwrap();
    assert_eq!((conversation.messages_before, conversation.messages_after), (6, 2));
    assert_eq!(conversation.removed_turns, [RemovedTurn { turn_id: "t2".into(), prompt: "fix a\nand b".into() }]);
    let files = got.files.unwrap();
    assert_eq!((files.restored[0].path.as_str(), files.restored[0].to.as_str()), ("a.rs", "file"));
    assert_eq!((files.skipped[0].issue.as_str(), files.skipped[0].overridable_by.as_str()), ("modified", "force"));
    let files_only = rewound("s", &ask(RewindTo::ToolUse("u".into())), &json!({"rewind_id": "r2", "conversation": null, "files": {"restored": [], "skipped": [], "overwrote_external": []}, "fork_session_id": "s2"}));
    assert!(files_only.conversation.is_none());
    assert_eq!(files_only.fork_session_id.as_deref(), Some("s2"));
}

#[test]
fn a_rewound_frame_says_how_long_the_conversation_is_now() {
    let e = session(json!({"kind": "rewound", "rewind_id": "r", "scope": "both", "seq": 4, "files_restored": [], "files_skipped": [], "overwrote_external": []}));
    assert_eq!(kind(e), SessionEventKind::Rewound { messages: 4 });
}

#[test]
fn the_frames_a_permission_is_judged_from_are_read() {
    let frame = |event: Value| json!({"jsonrpc": "2.0", "method": SESSION_EVENT, "params": {"session_id": "s", "event": event}});
    assert_eq!(
        permit_frame(&frame(json!({"kind": "tool_use", "id": "u", "name": "T", "input": {"a": 1}}))),
        Some(PermitFrame::ToolUse { session: "s".into(), id: "u".into(), name: "T".into(), input: json!({"a": 1}) })
    );
    let nested = frame(json!({"kind": "subagent_progress", "event": {"kind": "tool_result", "id": "v"}}));
    assert_eq!(permit_frame(&nested), Some(PermitFrame::ToolResult { session: "s".into(), id: "v".into() }));
    let ask = frame(json!({"kind": "prompt", "prompt_type": "permission", "prompt_id": "p", "tool_name": "T", "tool_use_id": "u", "message": "Allow?"}));
    assert_eq!(permit_frame(&ask), Some(PermitFrame::Asked { session: "s".into(), tool_name: "T".into(), tool_use_id: "u".into() }));
    assert_eq!(prompt_id(&ask).as_deref(), Some("p"));
    assert!(permit_frame(&frame(json!({"kind": "prompt", "prompt_type": "question", "prompt_id": "p", "tool_use_id": "u"}))).is_none());
    assert!(permit_frame(&frame(json!({"kind": "text_delta", "text": "x"}))).is_none());
    let mut asked = ask.clone();
    with_tool_question(&mut asked, "Really?");
    assert_eq!((&asked["params"]["event"]["tool_question"], &asked["params"]["event"]["message"]), (&json!("Really?"), &json!("Allow?")));
    assert_eq!(permit_answer("s", "p", Err("no".into()))["decision"], json!({"type": "deny", "reason": "no"}));
}

#[test]
fn a_tools_answer_is_a_result_unless_it_could_not_run() {
    let answer = |out| tool_answer("s", "c", out);
    let ok = answer(Ok(ToolOutput::json(json!({"a": 1}))));
    assert_eq!(ok["result"]["is_error"], false);
    assert!(ok["result"]["content"].as_str().unwrap().contains("\"a\""));
    assert_eq!((&ok["session_id"], &ok["call_id"]), (&json!("s"), &json!("c")));
    assert_eq!(answer(Ok(ToolOutput::error("no")))["result"], json!({"content": "no", "is_error": true}));
    assert_eq!(answer(Err(ToolError::Failed("f".into())))["result"], json!({"content": "f", "is_error": true}));
    assert_eq!(answer(Err(ToolError::Cancelled))["error"], json!({"message": "cancelled"}));
    assert_eq!(answer(Err(ToolError::NotFound("gone".into())))["error"], json!({"message": "gone"}));
}

/// An answer that ends the turn says so, with its words when it has some; an answer that
/// does not says nothing of it.
#[test]
fn an_answer_that_ends_the_turn_says_so() {
    let answer = |out| tool_answer("s", "c", Ok(out))["result"].clone();
    assert_eq!(
        answer(ToolOutput::text("handed in").ending_turn(Some("Submitted".into()))),
        json!({"content": "handed in", "is_error": false, "end_turn": true, "end_message": "Submitted"})
    );
    assert_eq!(answer(ToolOutput::error("no").ending_turn(None)), json!({"content": "no", "is_error": true, "end_turn": true}));
    assert_eq!(answer(ToolOutput::text("ok")), json!({"content": "ok", "is_error": false}));
}

/// A call that times itself is waited for as long as it asked, at most the engine's most, and
/// a margin; one that gives no limit, the engine's default.
#[test]
fn a_call_that_times_itself_is_waited_for_its_own_limit() {
    use std::time::Duration;
    assert_eq!(own_deadline(EXEC_RUN, &json!({"timeout_ms": 1_500_000})), Some(Duration::from_millis(1_530_000)));
    assert_eq!(own_deadline(EXEC_RUN, &json!({})), Some(Duration::from_millis(90_000)));
    assert_eq!(own_deadline(PLUGIN_CALL, &json!({"timeout_ms": 9_000_000})), Some(Duration::from_millis(630_000)));
    assert_eq!(own_deadline(MCP_CALL_TOOL, &json!({"timeout_ms": "soon"})), Some(Duration::from_millis(150_000)));
    assert_eq!(own_deadline(SESSION_GET, &json!({"timeout_ms": 1})), None);
    assert!(!REQUIRED_CAPABILITIES.contains(&HOST_EXEC), "a spawned or attached daemon never has it");
}

#[test]
fn a_declared_tool_carries_its_doc_cut_at_a_character() {
    let spec = ToolSpec::new("t", "short", json!({"type": "object"})).doc("long").read_only();
    let decl = host_tool_decl(&spec);
    assert_eq!(decl["description"], "short\n\nlong");
    assert_eq!((&decl["read_only"], &decl["concurrency_safe"], &decl["destructive"]), (&json!(true), &json!(false), &json!(false)));
    let wide = ToolSpec::new("t", &"é".repeat(5000), json!({"type": "object"}));
    let cut = host_tool_decl(&wide)["description"].as_str().unwrap().to_string();
    assert!(cut.len() <= 8192 && cut.chars().all(|c| c == 'é'));
}

#[test]
fn a_declared_tool_waits_as_long_as_it_says_within_what_agix_takes() {
    let plain = ToolSpec::new("t", "d", json!({"type": "object"}));
    assert_eq!(host_tool_decl(&plain)["timeout_ms"], 1_860_000);
    let short = plain.clone().timeout(std::time::Duration::from_secs(90));
    assert_eq!(host_tool_decl(&short)["timeout_ms"], 90_000);
    // A command gate's try (up to 1800 s, and its own time to finish) fits.
    let gate = plain.clone().timeout(std::time::Duration::from_secs(1830));
    assert_eq!(host_tool_decl(&gate)["timeout_ms"], 1_830_000);
    // Agix refuses every declared tool for one outside 1000..=1860000: held to it instead.
    let slow = plain.clone().timeout(std::time::Duration::from_secs(3600));
    assert_eq!(host_tool_decl(&slow)["timeout_ms"], 1_860_000);
    let instant = plain.timeout(std::time::Duration::from_millis(10));
    assert_eq!(host_tool_decl(&instant)["timeout_ms"], 1_000);
}

#[test]
fn the_hooks_are_one_before_tools_and_one_on_messages() {
    assert_eq!(hooks_params(false, false), json!({"hooks": []}));
    let both = hooks_params(true, true);
    assert_eq!(both["hooks"][0]["on_error"], "allow");
    assert_eq!(both["hooks"][1]["events"], json!(["UserPromptSubmit"]));
    assert_eq!(hooks_params(false, true)["hooks"].as_array().unwrap().len(), 1);
    assert_eq!(hook_answer("s", "h", HookVerdict::Block(String::new())), json!({"session_id": "s", "call_id": "h", "decision": "block"}));
}

#[test]
fn the_registered_hooks_are_reported_as_registered() {
    assert!(registered_hooks(false, false).is_empty());
    let both = registered_hooks(true, true);
    assert_eq!(both.len(), 2);
    assert_eq!((both[0].event.as_str(), both[0].tools.clone(), both[0].on_error.as_str()), ("PreToolUse", vec!["*".to_string()], "allow"));
    assert_eq!((both[1].event.as_str(), both[1].tools.is_empty(), both[1].on_error.as_str()), ("UserPromptSubmit", true, "block"));
}

#[test]
fn a_hooks_input_is_read_for_what_it_asks() {
    let (tool, input, session, cwd) = pre_tool_use(&json!({"tool_name": "Bash", "tool_input": {"c": 1}, "session_id": "s", "cwd": "/w"}));
    assert_eq!((tool.as_str(), input, session.as_deref(), cwd), ("Bash", json!({"c": 1}), Some("s"), Some(PathBuf::from("/w"))));
    assert_eq!(user_prompt(&json!({"user_prompt": "hi", "delivery": "steer"})).1, Delivery::Steer);
    assert_eq!(user_prompt(&json!({"user_prompt": "hi"})).1, Delivery::Turn);
}

mod seen_tests {
    use harnix_contract::wire::HOOK_MATCHER_CHARS;

    use super::*;

    #[test]
    fn each_skill_says_its_tier_and_where_it_was_read() {
        let session = json!({
            "project_root": "/p",
            "skill_dirs": [{"path": "/state/ext/acme.notes/skills", "state": "ok", "skills": ["tour"], "shadowed": [{"skill": "x", "by": "user", "path": "/u"}]}],
        });
        let commands = json!({"commands": [
            {"name": "tour", "description": "a tour", "kind": "prompt", "source": "host"},
            {"name": "deploy", "description": "ship it", "kind": "prompt", "source": "project"},
            {"name": "lint", "description": "", "kind": "prompt", "source": "project"},
            {"name": "board", "description": "", "kind": "prompt", "source": "plugin"},
            {"name": "mine", "description": "", "kind": "prompt", "source": "user", "tier": "global", "dir": "/e/skills/mine"},
            {"name": "ours", "description": "", "kind": "prompt", "source": "user", "tier": "scene", "dir": "/e/scenes/code/skills/ours"},
            {"name": "clear", "description": "", "kind": "local", "source": "builtin"},
            {"name": "srv:ask", "description": "", "kind": "mcp-prompt", "source": "mcp"},
        ]});
        let status = json!({"trust": "untrusted", "requires_trust": ["skills/deploy", "hooks"]});
        let plugins = json!({"plugins": [
            {"name": "off", "enabled": false, "root": "/off", "skills": ["board"]},
            {"name": "boards", "enabled": true, "root": "/plug/boards", "skills": ["board"]},
        ]});
        let out = skills_of(&session, Some(&commands), Some(&status), Some(&plugins));
        assert!(out.listed);
        assert_eq!(out.trust.as_deref(), Some("untrusted"));
        let names: Vec<(&str, SkillTier)> = out.skills.iter().map(|s| (s.name.as_str(), s.tier)).collect();
        assert_eq!(
            names,
            [("tour", SkillTier::Space), ("deploy", SkillTier::Project), ("lint", SkillTier::Project), ("board", SkillTier::Plugin), ("mine", SkillTier::User), ("ours", SkillTier::User)]
        );
        assert_eq!((out.skills[0].dir.as_deref(), out.skills[0].package.as_deref()), (Some("/state/ext/acme.notes/skills"), None));
        assert_eq!(out.skills[1].dir.as_deref(), Some("/p/.agents/skills"));
        assert!(out.skills[1].withheld, "a project skill the engine holds back until trust");
        assert!(!out.skills[2].withheld);
        assert_eq!((out.skills[3].plugin.as_deref(), out.skills[3].dir.as_deref()), (Some("boards"), Some("/plug/boards")));
        let user: Vec<(Option<SkillUserTier>, Option<&str>)> = out.skills[4..].iter().map(|s| (s.user_tier, s.dir.as_deref())).collect();
        assert_eq!(user, [(Some(SkillUserTier::Global), Some("/e/skills")), (Some(SkillUserTier::Scene), Some("/e/scenes/code/skills"))]);
        assert_eq!(out.skills[0].user_tier, None, "only a user tier's skill says which");
        assert_eq!(out.dirs[0].shadowed, vec![ShadowedSkill { skill: "x".into(), by: "user".into() }]);
    }

    #[test]
    fn a_built_in_skill_keeps_the_engines_descriptions_in_both_languages() {
        let commands = json!({"commands": [
            {"name": "simplify", "description": "reviews", "descriptions": {"en": "reviews", "zh-CN": "审查"}, "kind": "prompt", "source": "builtin"},
            {"name": "mine", "description": "own", "kind": "prompt", "source": "user", "tier": "global"},
        ]});
        let out = skills_of(&json!({}), Some(&commands), None, None);
        let said = out.skills[0].descriptions.as_ref().expect("the engine's two versions arrive");
        assert_eq!((said["en"].as_str(), said["zh-CN"].as_str()), ("reviews", "审查"));
        assert_eq!(out.skills[1].descriptions, None);
    }

    #[test]
    fn a_trusted_project_holds_nothing_back_and_a_session_on_disk_lists_nothing() {
        let session = json!({"project_root": "/p", "skill_dirs": [{"path": "/elsewhere"}]});
        let commands = json!({"commands": [{"name": "deploy", "kind": "prompt", "source": "project"}]});
        let status = json!({"trust": "trusted", "requires_trust": ["skills/deploy"]});
        assert!(!skills_of(&session, Some(&commands), Some(&status), None).skills[0].withheld);
        let on_disk = skills_of(&session, None, None, None);
        assert!(!on_disk.listed && on_disk.skills.is_empty());
        assert_eq!(on_disk.dirs[0].state, None);
    }

    fn tier(source: HookSource, hooks: Value) -> (HookSource, Option<Value>) {
        (source, Some(json!({"hooks": hooks})))
    }

    #[test]
    fn a_hook_is_shown_by_its_kind_and_matcher_and_never_by_what_it_runs() {
        let global = tier(
            HookSource::Global,
            json!({"PreToolUse": [
                {"type": "command", "command": "secret-cmd --token=abc", "if": "Bash(git push:*)", "on_error": "block"},
                {"type": "http", "url": "https://user:pw@hooks.example.com/x", "headers": {"authorization": "Bearer xyz"}},
                {"type": "prompt", "prompt": "a private prompt"},
                {"type": "agent", "if": "  "},
                {"type": "teleport"},
            ]}),
        );
        let (rows, unread) = hooks_of(&[global], None);
        assert!(unread.is_empty());
        let kinds: Vec<&str> = rows.iter().map(|r| r.kind.as_str()).collect();
        assert_eq!(kinds, ["command", "http", "prompt", "agent", "other"]);
        assert_eq!(rows[0].label, "command · Bash(git push:*)");
        assert_eq!(rows[0].on_error.as_deref(), Some("block"));
        assert_eq!((rows[1].label.as_str(), rows[3].matcher.clone()), ("http", None));
        let text = serde_json::to_string(&rows).unwrap();
        for secret in ["secret-cmd", "abc", "user:pw", "hooks.example.com", "Bearer", "xyz", "private prompt"] {
            assert!(!text.contains(secret), "{secret} leaked: {text}");
        }
    }

    #[test]
    fn a_long_matcher_is_cut() {
        let long = "x".repeat(200);
        let (rows, _) = hooks_of(&[tier(HookSource::Global, json!({"Stop": [{"type": "command", "if": long}]}))], None);
        let matcher = rows[0].matcher.clone().unwrap();
        assert_eq!(matcher.chars().count(), HOOK_MATCHER_CHARS + 1);
        assert!(matcher.ends_with('…'));
    }

    #[test]
    fn the_highest_tier_with_an_event_replaces_the_lower_ones_and_an_untrusted_project_counts_for_nothing() {
        let tiers = [
            tier(HookSource::Global, json!({"PreToolUse": [{"type": "command"}], "Stop": [{"type": "command"}]})),
            tier(HookSource::Scene, json!({"PreToolUse": [{"type": "http"}]})),
            tier(HookSource::Project, json!({"Stop": [{"type": "prompt"}], "SessionEnd": [{"type": "command"}]})),
        ];
        let find = |rows: &[HookRow], event: &str, source: HookSource| rows.iter().find(|r| r.event == event && r.source == source).cloned().unwrap();

        let (rows, _) = hooks_of(&tiers, Some("untrusted"));
        let pre = find(&rows, "PreToolUse", HookSource::Global);
        assert_eq!((pre.in_force, pre.replaced_by), (false, Some(HookSource::Scene)));
        assert!(find(&rows, "PreToolUse", HookSource::Scene).in_force);
        // The project's `Stop` does not replace the global one while it is held back.
        let stop = find(&rows, "Stop", HookSource::Global);
        assert_eq!((stop.in_force, stop.replaced_by), (true, None));
        let held = find(&rows, "Stop", HookSource::Project);
        assert_eq!((held.in_force, held.withheld, held.replaced_by), (false, true, None));

        let (rows, _) = hooks_of(&tiers, Some("trusted"));
        let stop = find(&rows, "Stop", HookSource::Global);
        assert_eq!((stop.in_force, stop.replaced_by), (false, Some(HookSource::Project)));
        assert!(find(&rows, "Stop", HookSource::Project).in_force);
        assert!(find(&rows, "SessionEnd", HookSource::Project).in_force);
    }

    #[test]
    fn a_tier_not_read_is_named() {
        let (rows, unread) = hooks_of(&[(HookSource::Global, None), tier(HookSource::Scene, json!({}))], None);
        assert_eq!(unread, [HookSource::Global]);
        assert!(rows.is_empty());
    }
}
