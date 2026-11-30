//! What a running turn came to, gathered from its events as they go by: the record an observer of
//! sessions is fed once the turn settles ([`TurnRecord`]).
//!
//! Only what the record holds is kept: names, counts, sizes and times. Nothing anyone said — no
//! text, no tool input or output — goes into it, so the record is as free of content as
//! `harnix.turn_settled`'s counts are. Each step and tool call is timed by the hub's clock, which
//! is the clock its watchers see them by.

use std::collections::HashMap;

use harnix_contract::wire::{CompactRecord, HostDecision, ProviderSwitch, StepRecord, ToolRecord, TurnErrorRecord, TurnRecord, STRUCTURED_MAX};
use harnix_contract::RpcError;
use harnix_engine_api::usage::tokens_of;
use harnix_engine_link::events::{Completion, SessionEventKind};
use serde_json::{Map, Value};

/// The running turn's record so far.
#[derive(Default)]
pub(crate) struct Tally {
    /// Who it is on behalf of (`TurnRecord::origin`): `None` for a turn the engine started.
    origin: Option<String>,
    steps: Vec<StepRecord>,
    /// The step being made: its number, when it first started, how many times it was sent.
    open_step: Option<(u64, u64, u32)>,
    tools: Vec<ToolRecord>,
    /// When each tool call without a result yet was made, by its id.
    tools_started: HashMap<String, u64>,
    /// What the turn's sub-agents did, by the session of each.
    delegate_steps: Vec<StepRecord>,
    delegate_open: HashMap<String, (u64, u64, u32)>,
    delegate_tools: Vec<ToolRecord>,
    /// What the link decided by itself.
    decisions: Vec<HostDecision>,
    /// A host tool's structured output that came before its call was heard: by the call's id.
    structured: HashMap<String, (Option<Value>, u64)>,
    compactions: Vec<CompactRecord>,
    switches: Vec<ProviderSwitch>,
    /// The kind of error a watcher was told the turn ended in.
    failed: Option<String>,
    /// Some of the turn went unheard.
    pub partial: bool,
}

/// Where the turn ran, as the hub knows it when it settles.
#[derive(Default)]
pub(crate) struct Place {
    pub space: String,
    pub scene_layer: Option<String>,
    pub project_root: Option<String>,
}

impl Tally {
    /// A turn begins, on behalf of `origin`.
    pub fn new(origin: Option<String>) -> Self {
        Self { origin, ..Self::default() }
    }

    /// One of the turn's events, heard at `now` (ms since the epoch).
    pub fn take(&mut self, kind: &SessionEventKind, now: u64) {
        match kind {
            SessionEventKind::StepStarted { .. }
            | SessionEventKind::StepEnded { .. }
            | SessionEventKind::ToolCall { .. }
            | SessionEventKind::ToolResult { .. } => self.take_work(kind, None, now),
            SessionEventKind::Delegate { agent_session, inner } => self.take_work(inner, Some(agent_session), now),
            SessionEventKind::HostDecided(decision) => {
                if self.decisions.len() < MAX_DECISIONS {
                    self.decisions.push(decision.clone());
                }
            }
            SessionEventKind::ToolStructured { id, structured, bytes } => {
                let tool = self.tools.iter_mut().chain(self.delegate_tools.iter_mut()).find(|t| t.id == *id);
                match tool {
                    Some(tool) => keep_structured(tool, structured.clone(), *bytes),
                    None if self.structured.len() < MAX_DECISIONS => {
                        self.structured.insert(id.clone(), (structured.clone(), *bytes));
                    }
                    None => {}
                }
            }
            SessionEventKind::Compacted { tokens_before, tokens_after } => {
                self.compactions.push(CompactRecord::new(*tokens_before, *tokens_after))
            }
            SessionEventKind::ProviderSwitched { from, to, task } => {
                self.switches.push(ProviderSwitch::new(from.clone(), to.clone(), task.clone()))
            }
            SessionEventKind::TurnFailed { kind } => self.failed = Some(kind.clone()),
            _ => {}
        }
    }

    /// A model call or a tool call of the turn's own (`agent` is `None`) or of a sub-agent's.
    fn take_work(&mut self, kind: &SessionEventKind, agent: Option<&String>, now: u64) {
        match kind {
            SessionEventKind::StepStarted { step } => {
                let open = match agent {
                    Some(a) => self.delegate_open.entry(a.clone()).or_insert((*step, now, 0)),
                    None => self.open_step.get_or_insert((*step, now, 0)),
                };
                if open.0 == *step {
                    open.2 += 1;
                } else {
                    *open = (*step, now, 1);
                }
            }
            SessionEventKind::StepEnded { step, usage, provider, model } => {
                let mut record = StepRecord::new(*step);
                let open = match agent {
                    Some(a) => self.delegate_open.remove(a),
                    None => self.open_step.take(),
                };
                if let Some((open, started, attempts)) = open {
                    if open == *step {
                        record.ms = Some(now.saturating_sub(started));
                        record.attempts = attempts;
                    }
                }
                record.usage = tokens_of(usage);
                record.usage_raw = kept_raw(usage);
                record.provider = provider.clone();
                record.model = model.clone();
                match agent {
                    Some(a) => {
                        record.agent_session_id = Some(a.clone());
                        self.delegate_steps.push(record);
                    }
                    None => self.steps.push(record),
                }
            }
            SessionEventKind::ToolCall { id, name } => {
                let list = if agent.is_some() { &mut self.delegate_tools } else { &mut self.tools };
                if !list.iter().any(|t| t.id == *id) {
                    let mut tool = ToolRecord::new(id.as_str(), name.as_str());
                    tool.agent_session_id = agent.cloned();
                    if let Some((structured, bytes)) = self.structured.remove(id) {
                        keep_structured(&mut tool, structured, bytes);
                    }
                    list.push(tool);
                    self.tools_started.insert(id.clone(), now);
                }
            }
            SessionEventKind::ToolResult { id, is_error, .. } => {
                let list = if agent.is_some() { &mut self.delegate_tools } else { &mut self.tools };
                if let Some(tool) = list.iter_mut().find(|t| t.id == *id) {
                    tool.is_error = Some(*is_error);
                    tool.ms = self.tools_started.remove(id).map(|started| now.saturating_sub(started));
                }
            }
            _ => {}
        }
    }

    /// The turn settled: its record. `completion` is how the engine said it ended, when it did;
    /// `outcome` is what the turn's settling had of it — `run_turn`'s answer or error, or what the
    /// hub found when it did not drive it.
    #[allow(clippy::too_many_arguments)]
    pub fn finish(
        self,
        key: (&str, &str, &str),
        place: Place,
        started_ms: Option<u64>,
        ended_ms: u64,
        completion: Option<&Completion>,
        outcome: &Result<Value, RpcError>,
    ) -> TurnRecord {
        let (instance, session_id, turn_id) = key;
        let mut record = TurnRecord::new(instance, session_id, turn_id);
        record.space = place.space;
        record.scene_layer = place.scene_layer;
        record.project_root = place.project_root;
        record.origin = self.origin;
        record.started_ms = started_ms;
        record.ended_ms = ended_ms;
        match completion {
            Some(c) => {
                record.stop_reason = c.stop_reason.as_str().map(str::to_string);
                record.api_calls = c.api_calls;
                record.tool_calls = c.tool_calls;
                record.usage = tokens_of(&c.usage);
                record.usage_raw = kept_raw(&c.usage);
                record.usage_breakdown = c.usage_breakdown.clone();
                record.context_tokens = c.context_tokens;
            }
            // What the calls that were heard used, which is what an unfinished turn cost.
            None => {
                record.usage = self.steps.iter().filter_map(|s| s.usage).reduce(|mut sum, u| {
                    sum.add(&u);
                    sum
                });
                record.usage_raw = kept_raw(&summed(self.steps.iter().filter_map(|s| s.usage_raw.as_ref())));
            }
        }
        record.error = match outcome {
            Err(e) => Some(TurnErrorRecord::new(
                Some(e.code),
                e.data.as_ref().and_then(|d| d.get("kind")).and_then(Value::as_str).map(str::to_string),
            )),
            Ok(_) => self.failed.map(|kind| TurnErrorRecord::new(None, Some(kind))),
        };
        let said = |k: &str| outcome.as_ref().ok().and_then(|v| v.get(k));
        record.initiator = said("initiator").and_then(Value::as_str).map(str::to_string);
        record.partial = self.partial || said("recovered").and_then(Value::as_bool) == Some(true);
        record.steps = self.steps;
        record.tools = self.tools;
        record.delegate_steps = self.delegate_steps;
        record.delegate_tools = self.delegate_tools;
        record.decisions = self.decisions;
        record.compactions = self.compactions;
        record.provider_switches = self.switches;
        record
    }
}

/// The most decisions, and structured outputs waiting for their call, one turn keeps.
const MAX_DECISIONS: usize = 512;

/// A tool's structured output as its record keeps it: whole when it fits, else only its size.
fn keep_structured(tool: &mut ToolRecord, structured: Option<Value>, bytes: u64) {
    tool.structured_bytes = Some(bytes);
    tool.structured = structured.filter(|_| bytes as usize <= STRUCTURED_MAX);
}

/// An engine usage object kept as it came; nothing when it said none.
fn kept_raw(usage: &Value) -> Option<Value> {
    (!usage.is_null()).then(|| usage.clone())
}

/// Usages added up key by key; `Null` when there are none.
fn summed<'a>(usages: impl Iterator<Item = &'a Value>) -> Value {
    let mut sum = Map::new();
    let mut any = false;
    for usage in usages {
        let Some(fields) = usage.as_object() else { continue };
        any = true;
        for (k, v) in fields {
            if let Some(n) = v.as_u64() {
                let total = sum.get(k).and_then(Value::as_u64).unwrap_or(0) + n;
                sum.insert(k.clone(), Value::from(total));
            }
        }
    }
    if any {
        Value::Object(sum)
    } else {
        Value::Null
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use harnix_contract::Tokens;
    use harnix_engine_link::events::{Fragment, Joins};
    use serde_json::json;

    const KEY: (&str, &str, &str) = ("main", "s", "t1");

    fn run(tally: &mut Tally, events: &[(u64, SessionEventKind)]) {
        for (at, kind) in events {
            tally.take(kind, *at);
        }
    }

    fn step_end(step: u64, input: u64) -> SessionEventKind {
        SessionEventKind::StepEnded {
            step,
            usage: json!({"input_tokens": input, "output_tokens": 1}),
            provider: Some("deepseek".into()),
            model: Some("flash".into()),
        }
    }

    fn tool(id: &str, name: &str) -> SessionEventKind {
        SessionEventKind::ToolCall { id: id.into(), name: name.into() }
    }

    fn result(id: &str, is_error: bool) -> SessionEventKind {
        SessionEventKind::ToolResult { id: id.into(), is_error, wrote: Vec::new() }
    }

    fn place() -> Place {
        Place { space: "chat".into(), scene_layer: Some("flow-author".into()), project_root: Some("/w".into()) }
    }

    /// A turn that went well: its steps timed, a resent step counted once with its attempts, two
    /// tools run side by side each timed from its own call, and the engine's totals.
    #[test]
    fn a_completed_turn_has_its_steps_tools_and_totals() {
        let mut tally = Tally::new(Some("device".into()));
        run(
            &mut tally,
            &[
                (100, SessionEventKind::StepStarted { step: 0 }),
                (110, SessionEventKind::Fragment(Fragment::new(Joins::Answer, "text", "void"))),
                (150, SessionEventKind::StepStarted { step: 0 }),
                (180, tool("a", "Read")),
                (190, tool("b", "Grep")),
                (200, result("b", false)),
                (260, result("a", true)),
                (300, step_end(0, 10)),
                (300, SessionEventKind::ProviderSwitched { from: Some("x".into()), to: Some("deepseek".into()), task: Some("main".into()) }),
                (310, SessionEventKind::StepStarted { step: 1 }),
                (320, SessionEventKind::Compacted { tokens_before: Some(9000), tokens_after: Some(2000) }),
                (400, step_end(1, 20)),
            ],
        );
        let usage = json!({"input_tokens": 30, "output_tokens": 2});
        let complete = Completion::new(json!("end_turn"), usage.clone())
            .with_counts(Some(2), Some(2))
            .with_usage_breakdown(Some(json!({"own": usage, "side": {}, "delegates": {}})))
            .with_context_tokens(Some(1200));
        let record = tally.finish(KEY, place(), Some(90), 410, Some(&complete), &Ok(json!({"name": null})));

        assert_eq!((record.instance.as_str(), record.session_id.as_str(), record.turn_id.as_str()), KEY);
        assert_eq!((record.space.as_str(), record.scene_layer.as_deref(), record.project_root.as_deref()), ("chat", Some("flow-author"), Some("/w")));
        assert_eq!(record.origin.as_deref(), Some("device"));
        assert_eq!((record.started_ms, record.ended_ms), (Some(90), 410));
        assert_eq!(record.stop_reason.as_deref(), Some("end_turn"));
        assert_eq!((record.api_calls, record.tool_calls, record.context_tokens), (Some(2), Some(2), Some(1200)));
        assert_eq!(record.usage, Some(Tokens { input: 30, output: 2, ..Tokens::default() }));
        assert_eq!(record.usage_raw, Some(usage));
        assert!(record.usage_breakdown.is_some());
        let steps: Vec<_> = record.steps.iter().map(|s| (s.step, s.ms, s.attempts, s.provider.as_deref())).collect();
        assert_eq!(steps, [(0, Some(200), 2, Some("deepseek")), (1, Some(90), 1, Some("deepseek"))]);
        let tools: Vec<_> = record.tools.iter().map(|t| (t.name.as_str(), t.is_error, t.ms)).collect();
        assert_eq!(tools, [("Read", Some(true), Some(80)), ("Grep", Some(false), Some(10))]);
        assert_eq!(record.compactions, [CompactRecord::new(Some(9000), Some(2000))]);
        assert_eq!(record.provider_switches.len(), 1);
        assert_eq!((&record.error, record.partial, &record.initiator), (&None, false, &None));

        // Nothing anyone said is in it.
        let written = serde_json::to_string(&record).unwrap();
        assert!(!written.contains("void"));
    }

    /// A turn that failed before it completed: no completion, so its usage is what the calls that
    /// were heard used; its error's code and kind, not its message; a tool without a result.
    #[test]
    fn a_failed_turn_without_a_completion_has_its_error_and_what_it_spent() {
        let mut tally = Tally::new(Some("ext:acme.notes".into()));
        run(
            &mut tally,
            &[
                (0, SessionEventKind::StepStarted { step: 0 }),
                (10, tool("a", "Bash")),
                (50, step_end(0, 7)),
                (60, SessionEventKind::StepStarted { step: 1 }),
            ],
        );
        let mut error = RpcError::new(-32010, "overloaded: the provider is busy");
        error.data = Some(json!({"kind": "overloaded", "retryable": true}));
        let record = tally.finish(KEY, place(), Some(0), 70, None, &Err(error));
        assert_eq!(record.stop_reason, None);
        assert_eq!(record.usage, Some(Tokens { input: 7, output: 1, ..Tokens::default() }));
        assert_eq!(record.usage_raw, Some(json!({"input_tokens": 7, "output_tokens": 1})));
        assert_eq!(record.error, Some(TurnErrorRecord::new(Some(-32010), Some("overloaded".into()))));
        assert_eq!(record.steps.len(), 1, "a step that never ended is not one");
        assert_eq!((record.tools[0].is_error, record.tools[0].ms), (None, None));
        assert!(!serde_json::to_string(&record).unwrap().contains("busy"));

        // One the hub did not drive is told of its failure as a watcher.
        let mut tally = Tally::new(None);
        tally.take(&SessionEventKind::TurnFailed { kind: "rate_limited".into() }, 5);
        let record = tally.finish(KEY, place(), None, 9, None, &Ok(json!({"initiator": "schedule"})));
        assert_eq!(record.error, Some(TurnErrorRecord::new(None, Some("rate_limited".into()))));
        assert_eq!((record.origin, record.initiator.as_deref()), (None, Some("schedule")));
        assert_eq!((record.usage, record.usage_raw), (None, None));
    }

    /// A turn whose link went away, or that was found over afterwards, says the record is short.
    #[test]
    fn a_turn_not_heard_whole_is_partial() {
        let mut tally = Tally::new(Some("device".into()));
        tally.take(&SessionEventKind::StepStarted { step: 0 }, 0);
        tally.partial = true;
        let record = tally.finish(KEY, place(), Some(0), 9, None, &Ok(json!({"recovered": true})));
        assert!(record.partial);
        assert!(serde_json::to_value(&record).unwrap()["partial"].as_bool().unwrap());

        let found = Tally::new(None).finish(KEY, place(), None, 9, None, &Ok(json!({"recovered": true})));
        assert!(found.partial, "settled by a resync");
        let whole = Tally::new(None).finish(KEY, place(), None, 9, None, &Ok(json!({})));
        assert!(!whole.partial);
        assert!(serde_json::to_value(&whole).unwrap().get("partial").is_none());
    }

    /// A step whose start went unheard has no time; one end for a step started under another
    /// number does not take that start.
    #[test]
    fn a_step_is_timed_only_from_its_own_start() {
        let mut tally = Tally::new(None);
        run(&mut tally, &[(0, step_end(0, 1)), (10, SessionEventKind::StepStarted { step: 2 }), (30, step_end(1, 1))]);
        let record = tally.finish(KEY, Place::default(), None, 40, None, &Ok(Value::Null));
        let steps: Vec<_> = record.steps.iter().map(|s| (s.step, s.ms)).collect();
        assert_eq!(steps, [(0, None), (1, None)]);
    }

    fn delegate(agent: &str, inner: SessionEventKind) -> SessionEventKind {
        SessionEventKind::Delegate { agent_session: agent.into(), inner: Box::new(inner) }
    }

    /// A sub-agent's steps and tools are in the record with the session that made them, apart from
    /// the turn's own, whose steps are what its usage sums.
    #[test]
    fn a_sub_agents_steps_and_tools_are_in_the_record_by_its_session() {
        let mut tally = Tally::new(None);
        run(
            &mut tally,
            &[
                (100, SessionEventKind::StepStarted { step: 0 }),
                (110, delegate("sub", SessionEventKind::StepStarted { step: 0 })),
                (120, delegate("sub", tool("w", "Grep"))),
                (150, delegate("sub", result("w", false))),
                (170, delegate("sub", step_end(0, 7))),
                (180, delegate("other", SessionEventKind::StepStarted { step: 0 })),
                (190, delegate("other", step_end(0, 3))),
                (200, step_end(0, 10)),
            ],
        );
        let record = tally.finish(KEY, place(), None, 210, None, &Ok(json!({})));
        assert_eq!(record.steps.len(), 1);
        assert_eq!(record.steps[0].agent_session_id, None);
        let steps: Vec<_> = record.delegate_steps.iter().map(|s| (s.agent_session_id.as_deref(), s.ms, s.usage.map(|u| u.input))).collect();
        assert_eq!(steps, [(Some("sub"), Some(60), Some(7)), (Some("other"), Some(10), Some(3))]);
        assert!(record.tools.is_empty());
        let tools: Vec<_> = record.delegate_tools.iter().map(|t| (t.agent_session_id.as_deref(), t.name.as_str(), t.is_error, t.ms)).collect();
        assert_eq!(tools, [(Some("sub"), "Grep", Some(false), Some(30))]);
        assert_eq!(record.usage.map(|u| u.input), Some(10), "the turn's own steps only: the engine's total has the sub-agents' already");
    }

    /// A tool's structured output is kept with its call when it is small, and only its size when
    /// it is past the limit; one told before its call was heard waits for it.
    #[test]
    fn a_tools_structured_output_is_kept_with_a_limit() {
        let mut tally = Tally::new(None);
        let big = (STRUCTURED_MAX + 1) as u64;
        run(
            &mut tally,
            &[
                (1, SessionEventKind::ToolStructured { id: "early".into(), structured: Some(json!({"a": 1})), bytes: 7 }),
                (2, tool("early", "flow_gate_try")),
                (3, tool("small", "Host")),
                (4, SessionEventKind::ToolStructured { id: "small".into(), structured: Some(json!([1, 2])), bytes: 5 }),
                (5, tool("huge", "Host")),
                (6, SessionEventKind::ToolStructured { id: "huge".into(), structured: Some(json!("x")), bytes: big }),
                (7, delegate("sub", tool("deep", "Host"))),
                (8, SessionEventKind::ToolStructured { id: "deep".into(), structured: Some(json!(1)), bytes: 1 }),
            ],
        );
        let record = tally.finish(KEY, place(), None, 9, None, &Ok(json!({})));
        let got: Vec<_> = record.tools.iter().map(|t| (t.id.as_str(), t.structured.clone(), t.structured_bytes)).collect();
        assert_eq!(
            got,
            [("early", Some(json!({"a": 1})), Some(7)), ("small", Some(json!([1, 2])), Some(5)), ("huge", None, Some(big))]
        );
        assert_eq!(record.delegate_tools[0].structured, Some(json!(1)));
    }

    /// What the link decided in the turn is in its record, in order.
    #[test]
    fn the_links_decisions_are_in_the_record() {
        use harnix_contract::wire::{HostDecisionKind as K, HostOutcome as O};
        let mut tally = Tally::new(None);
        let said = [
            HostDecision::new(K::Permit, "flow", O::Allow, 1).for_call("u1"),
            HostDecision::new(K::Hook, "guard", O::Block, 12).for_call("u2").because("not here"),
            HostDecision::new(K::Gate, "gate#0", O::Timeout, 10_000),
            HostDecision::new(K::NotHere, "link", O::Deny, 0).for_call("u3"),
        ];
        for (i, d) in said.iter().enumerate() {
            tally.take(&SessionEventKind::HostDecided(d.clone()), i as u64);
        }
        let record = tally.finish(KEY, place(), None, 9, None, &Ok(json!({})));
        assert_eq!(record.decisions, said);
        let reason = HostDecision::new(K::Hook, "g", O::Block, 0).because(&"y".repeat(500));
        assert_eq!(reason.reason.unwrap().chars().count(), harnix_contract::wire::DECISION_REASON_MAX);
    }
}
