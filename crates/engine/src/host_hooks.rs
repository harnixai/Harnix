//! A hook a link registered, called: every provider's tool hooks before a tool call, every gate on
//! a message, answered with `session.respondHook`.
//!
//! The hook before a tool call comes before the engine checks the call or asks about it, so a hook
//! also sees calls that are refused after. What a hook adds reaches the model as a reminder before
//! its next step, once the call is let through.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Duration;

use futures::stream::{FuturesUnordered, StreamExt as _};
use futures::FutureExt as _;
use harnix_contract::wire::{HostDecision, HostDecisionKind, HostOutcome};
use harnix_engine_api::{Cancel, HookDecision, PromptDecision, PromptFacts, ToolCallFacts};
use harnix_engine_link::EngineEvent;
use tokio::sync::mpsc;

use crate::host::{HostSide, Wired};
use crate::translate::{self, HookEvent, HookVerdict, HostHookCall, MAX_CONTEXT};

/// How long one hook may take here: well inside the engine's 30 s for the call, so a hook that
/// hangs is taken as failed by the host (and the others' answers still go) rather than by the
/// engine's timeout, which would fail every one of them.
const HOOK_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) async fn run(host: Arc<HostSide>, wire: Arc<dyn Wired>, call: HostHookCall, cancel: Cancel, events: mpsc::Sender<EngineEvent>) {
    let (verdict, decisions) = match call.event {
        HookEvent::PreToolUse => before_tool(&host, &call, &cancel, HOOK_TIMEOUT).await,
        HookEvent::UserPromptSubmit => on_message(&host, &call, &cancel, HOOK_TIMEOUT).await,
        // Not registered for: let through.
        HookEvent::Other(_) => (HookVerdict::Proceed { context: None }, Vec::new()),
    };
    for decision in decisions {
        crate::host::announce(&events, &call.session, call.turn_id.as_deref().unwrap_or(""), decision);
    }
    // One that does not go fails as the hook says it fails (`on_error`) when the engine times it out.
    let _ = host.answer(&*wire, translate::SESSION_RESPOND_HOOK, translate::hook_answer(&call.session, &call.call_id, verdict)).await;
    host.done(&call.call_id);
}

/// Every provider's hooks, asked now — one switched off since has none — all at once, each for at
/// most `limit`: the first to block decides, and what the others add is joined in the order the
/// hooks are given. One that times out or panics has failed, which lets the call through
/// (`on_error: allow`). Also what each hook decided that mattered: a block, a note, a failure; one
/// that let the call through unchanged says nothing.
async fn before_tool(host: &HostSide, call: &HostHookCall, cancel: &Cancel, limit: Duration) -> (HookVerdict, Vec<HostDecision>) {
    let (tool, input, session, cwd) = translate::pre_tool_use(&call.input);
    // An engine that does not say how deep knows only whether a delegate made the call.
    let depth = call.depth.unwrap_or(call.agent_session.is_some() as u32);
    let facts = ToolCallFacts::new(&tool, input, cancel.clone())
        .with_session(session.as_deref().unwrap_or(&call.session), depth)
        .with_cwd(cwd.or_else(|| call.cwd.clone()).unwrap_or_default());
    let mut asked = FuturesUnordered::new();
    for (n, (provider, hook)) in host.providers().iter().flat_map(|p| p.hooks().into_iter().map(move |h| (p, h))).enumerate() {
        let (facts, tool) = (&facts, &tool);
        asked.push(async move {
            let started = std::time::Instant::now();
            let mut failed = None;
            let decision = match tokio::time::timeout(limit, AssertUnwindSafe(hook.before(facts)).catch_unwind()).await {
                Ok(Ok(decision)) => decision,
                Ok(Err(_)) => {
                    tracing::error!(instance = %host.instance(), extension = provider.name(), %tool, "a tool hook panicked; taken as failed, the call let through");
                    failed = Some("the hook panicked");
                    HookDecision::Proceed
                }
                Err(_) => {
                    tracing::error!(instance = %host.instance(), extension = provider.name(), %tool, "a tool hook did not answer in {}s; taken as failed, the call let through", limit.as_secs_f32());
                    failed = Some("the hook did not answer in time");
                    HookDecision::Proceed
                }
            };
            let ms = started.elapsed().as_millis() as u64;
            let said = |outcome| {
                let said = HostDecision::new(HostDecisionKind::Hook, provider.name(), outcome, ms);
                match call.input.get("tool_use_id").and_then(serde_json::Value::as_str) {
                    Some(id) => said.for_call(id),
                    None => said,
                }
            };
            let said = match (&decision, failed) {
                (_, Some(why)) => Some(said(HostOutcome::Timeout).because(why)),
                (HookDecision::Block(why), _) => Some(said(HostOutcome::Block).because(why)),
                (HookDecision::AddContext(note), _) if !note.trim().is_empty() => Some(said(HostOutcome::AddContext)),
                _ => None,
            };
            (n, decision, said)
        });
    }
    let mut notes = Vec::new();
    let mut decisions = Vec::new();
    loop {
        let next = tokio::select! {
            next = asked.next() => next,
            _ = cancel.cancelled() => return (HookVerdict::Proceed { context: None }, decisions),
        };
        let Some((n, decision, said)) = next else { break };
        decisions.extend(said);
        match decision {
            HookDecision::Block(why) => return (HookVerdict::Block(why), decisions),
            HookDecision::AddContext(note) if !note.trim().is_empty() => notes.push((n, note.trim().to_string())),
            _ => {}
        }
    }
    notes.sort_by_key(|(n, _)| *n);
    (HookVerdict::Proceed { context: joined(notes.into_iter().map(|(_, note)| note).collect()) }, decisions)
}

/// Every gate, one after the other, each for at most `limit`: the first that blocks decides. A
/// gate that times out or panics has failed, which blocks the message (`on_error: block`). The
/// engine giving the call up (`cancel`) ends it: nobody reads the answer. Also what a gate that
/// blocked or failed decided.
async fn on_message(host: &HostSide, call: &HostHookCall, cancel: &Cancel, limit: Duration) -> (HookVerdict, Vec<HostDecision>) {
    let (content, delivery, session) = translate::user_prompt(&call.input);
    let facts = PromptFacts::new(session.as_deref().unwrap_or(&call.session), call.turn_id.as_deref().unwrap_or(""), &content, delivery);
    for (n, gate) in host.gates().iter().enumerate() {
        let started = std::time::Instant::now();
        // A gate has no name of its own: it is told by its place.
        let asked = tokio::time::timeout(limit, AssertUnwindSafe(gate.inspect(&facts)).catch_unwind());
        let decision = tokio::select! {
            decision = asked => decision,
            _ = cancel.cancelled() => return (HookVerdict::Proceed { context: None }, Vec::new()),
        };
        let mut failed = None;
        let decision = match decision {
            Ok(Ok(decision)) => decision,
            Ok(Err(_)) => {
                tracing::error!(instance = %host.instance(), gate = n, session = facts.session_id(), "a prompt gate panicked; taken as failed, the message blocked");
                failed = Some("the gate panicked");
                PromptDecision::Block("a check on messages failed; the host's log says where".into())
            }
            Err(_) => {
                tracing::error!(instance = %host.instance(), gate = n, session = facts.session_id(), "a prompt gate did not answer in {}s; taken as failed, the message blocked", limit.as_secs_f32());
                failed = Some("the gate did not answer in time");
                PromptDecision::Block("a check on messages did not answer in time; the host's log says where".into())
            }
        };
        if let PromptDecision::Block(message) = decision {
            let outcome = if failed.is_some() { HostOutcome::Timeout } else { HostOutcome::Block };
            let said = HostDecision::new(HostDecisionKind::Gate, format!("gate#{n}"), outcome, started.elapsed().as_millis() as u64);
            return (HookVerdict::Block(message.clone()), vec![said.because(failed.unwrap_or(&message))]);
        }
    }
    (HookVerdict::Proceed { context: None }, Vec::new())
}

/// The notes as one, cut at the most one hook may add.
fn joined(notes: Vec<String>) -> Option<String> {
    if notes.is_empty() {
        return None;
    }
    let all = notes.join("\n\n");
    if all.chars().count() <= MAX_CONTEXT {
        return Some(all);
    }
    let mut cut: String = all.chars().take(MAX_CONTEXT - 1).collect();
    cut.push('…');
    Some(cut)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use harnix_engine_api::{EngineContribution, PromptGate, ToolHook, ToolProvider};
    use serde_json::json;

    use super::*;
    use crate::host::Chains;
    use crate::translate::HookEvent;

    struct Hangs;

    #[async_trait::async_trait]
    impl ToolHook for Hangs {
        async fn before(&self, _: &ToolCallFacts) -> HookDecision {
            std::future::pending().await
        }
    }

    struct Says(HookDecision);

    #[async_trait::async_trait]
    impl ToolHook for Says {
        async fn before(&self, _: &ToolCallFacts) -> HookDecision {
            self.0.clone()
        }
    }

    struct Hooks(Vec<Arc<dyn ToolHook>>);

    impl ToolProvider for Hooks {
        fn name(&self) -> &str {
            "hooks"
        }
        fn tools(&self) -> Vec<Arc<dyn harnix_engine_api::Tool>> {
            Vec::new()
        }
        fn hooks(&self) -> Vec<Arc<dyn ToolHook>> {
            self.0.clone()
        }
    }

    struct GateHangs;

    #[async_trait::async_trait]
    impl PromptGate for GateHangs {
        async fn inspect(&self, _: &PromptFacts) -> PromptDecision {
            std::future::pending().await
        }
    }

    fn call(event: HookEvent, input: serde_json::Value) -> HostHookCall {
        HostHookCall { session: "s1".into(), turn_id: None, call_id: "c".into(), event, input, agent_session: None, cwd: None, depth: None }
    }

    fn tool_input() -> serde_json::Value {
        json!({"hook_event_name": "PreToolUse", "session_id": "s1", "cwd": "/w", "tool_name": "Bash", "tool_input": {}})
    }

    /// A hook that never answers fails on its own limit (the call goes through), and one that
    /// blocks decides without waiting for it.
    #[tokio::test]
    async fn a_hook_that_hangs_is_timed_out_and_a_block_does_not_wait_for_it() {
        let limit = Duration::from_millis(300);
        let host = |hooks: Vec<Arc<dyn ToolHook>>| {
            let mut contrib = EngineContribution::new();
            contrib.provider(Arc::new(Hooks(hooks)));
            HostSide::new("main", Chains::default(), &contrib).unwrap()
        };
        let cancel = Cancel::new();
        let started = Instant::now();
        let alone = host(vec![Arc::new(Hangs), Arc::new(Says(HookDecision::AddContext("note".into())))]);
        let (verdict, _) = before_tool(&alone, &call(HookEvent::PreToolUse, tool_input()), &cancel, limit).await;
        assert!(matches!(&verdict, HookVerdict::Proceed { context: Some(c) } if c == "note"), "{verdict:?}");
        assert!(started.elapsed() >= limit);

        let started = Instant::now();
        let blocked = host(vec![Arc::new(Hangs), Arc::new(Says(HookDecision::Block("no".into())))]);
        let (verdict, _) = before_tool(&blocked, &call(HookEvent::PreToolUse, tool_input()), &cancel, Duration::from_secs(30)).await;
        assert!(matches!(&verdict, HookVerdict::Block(why) if why == "no"));
        assert!(started.elapsed() < Duration::from_secs(5), "the block waited for the hook that hangs");
    }

    /// A gate that never answers blocks the message after its limit; the engine giving the call
    /// up ends the wait.
    #[tokio::test]
    async fn a_gate_that_hangs_blocks_after_its_limit_and_stops_on_cancel() {
        let mut contrib = EngineContribution::new();
        contrib.prompt_gate(Arc::new(GateHangs));
        let host = HostSide::new("main", Chains::default(), &contrib).unwrap();
        let said = json!({"hook_event_name": "UserPromptSubmit", "session_id": "s1", "user_prompt": "hi", "delivery": "turn"});
        let cancel = Cancel::new();
        let (verdict, _) = on_message(&host, &call(HookEvent::UserPromptSubmit, said.clone()), &cancel, Duration::from_millis(200)).await;
        assert!(matches!(verdict, HookVerdict::Block(_)));

        let gone = Cancel::new();
        let stopper = gone.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            stopper.cancel();
        });
        let (verdict, _) = on_message(&host, &call(HookEvent::UserPromptSubmit, said), &gone, Duration::from_secs(30)).await;
        assert!(matches!(verdict, HookVerdict::Proceed { .. }));
    }

    use super::joined;

    #[test]
    fn notes_are_joined_and_cut_at_what_one_hook_may_add() {
        assert_eq!(joined(vec![]), None);
        assert_eq!(joined(vec!["a".into(), "b".into()]).as_deref(), Some("a\n\nb"));
        let long = joined(vec!["x".repeat(20_000)]).unwrap();
        assert_eq!(long.chars().count(), 10_000);
        assert!(long.ends_with('…'));
    }
}
