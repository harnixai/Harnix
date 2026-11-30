//! The figures read from the ledger: `metrics.usage` (totals, and rows grouped by what was asked)
//! and `metrics.tools` (each tool's calls, failures and times).
//!
//! **What is counted.** A turn's usage is the engine's for the whole turn: its own calls, its side
//! calls, its sub-agents' (a background one's up to the turn's end). A task a tool call of a turn
//! started is in that turn's usage and is not counted again; a task no turn started (a sub-agent
//! the host started itself, the engine's memory extraction after a turn) is counted on its own,
//! as `tasks`.
//!
//! **By model or provider.** A turn's steps say which model and provider served each of its own
//! calls; what the turn used past its steps (side calls, sub-agents) is put under no model. So
//! grouped this way the rows still add up to the totals, and no row has a three-way split.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::day;
use crate::ledger::{Parts, Place, Row, TurnRow};
use crate::price::{Prices, Spend};
use harnix_ext::Tokens;
use crate::wire;

/// The most days a window may be.
pub const MAX_DAYS: u32 = 366;
const DEFAULT_DAYS: u32 = 30;
/// The furthest an offset from UTC goes, in minutes.
const MAX_OFFSET: i32 = 14 * 60;
/// The most tables one `usage` call may ask for in `by_sets`.
pub const MAX_BY_SETS: usize = 16;
/// The most sessions a filter may name.
pub const MAX_SESSION_IDS: usize = 5000;

fn default_days() -> u32 {
    DEFAULT_DAYS
}

/// What a row may be grouped by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "LedgerDim"))]
#[serde(rename_all = "snake_case")]
pub enum Dim {
    Day,
    Model,
    Provider,
    Scene,
    Space,
    Project,
    Origin,
    /// The session, as `<instance>/<session_id>`.
    Session,
}

impl Dim {
    fn name(self) -> &'static str {
        match self {
            Dim::Day => "day",
            Dim::Model => "model",
            Dim::Provider => "provider",
            Dim::Scene => "scene",
            Dim::Space => "space",
            Dim::Project => "project",
            Dim::Origin => "origin",
            Dim::Session => "session",
        }
    }

    fn splits(self) -> bool {
        matches!(self, Dim::Model | Dim::Provider)
    }
}

/// Only what matches every one given.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Filter {
    pub instance: Option<String>,
    pub session_id: Option<String>,
    pub space: Option<String>,
    pub scene: Option<String>,
    pub project: Option<String>,
    pub origin: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
    /// Only these sessions, each `<instance>/<session_id>` or a bare session id on any instance
    /// (at most [`MAX_SESSION_IDS`]; none given, none passes).
    pub session_ids: Option<BTreeSet<String>>,
}

impl Filter {
    fn splits(&self) -> bool {
        self.provider.is_some() || self.model.is_some()
    }

    /// Whether the filter is one a query may be made with.
    pub fn checked(&self) -> Result<(), String> {
        match &self.session_ids {
            Some(ids) if ids.len() > MAX_SESSION_IDS => Err(format!("`filter.session_ids` names at most {MAX_SESSION_IDS} sessions")),
            _ => Ok(()),
        }
    }

    fn one_of_sessions(&self, at: &Place) -> bool {
        self.session_ids
            .as_ref()
            .is_none_or(|ids| ids.contains(&at.session_id) || ids.contains(&session_key(at)))
    }

    fn passes(&self, atom: &Atom) -> bool {
        let at = &atom.at;
        let is = |want: &Option<String>, have: Option<&str>| want.as_deref().is_none_or(|w| have == Some(w));
        self.one_of_sessions(at)
            && is(&self.instance, Some(&at.instance))
            && is(&self.session_id, Some(&at.session_id))
            && is(&self.space, Some(&at.space))
            && is(&self.scene, at.scene.as_deref())
            && is(&self.project, at.project.as_deref())
            && is(&self.origin, at.origin.as_deref())
            && is(&self.provider, atom.provider)
            && is(&self.model, atom.model)
    }

    fn passes_place(&self, at: &Place) -> bool {
        let is = |want: &Option<String>, have: Option<&str>| want.as_deref().is_none_or(|w| have == Some(w));
        self.one_of_sessions(at)
            && is(&self.instance, Some(&at.instance))
            && is(&self.session_id, Some(&at.session_id))
            && is(&self.space, Some(&at.space))
            && is(&self.scene, at.scene.as_deref())
            && is(&self.project, at.project.as_deref())
            && is(&self.origin, at.origin.as_deref())
    }
}

/// `metrics.usage`'s params.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageParams {
    #[serde(default = "default_days")]
    pub days: u32,
    #[serde(default)]
    pub tz_offset_min: i32,
    #[serde(default)]
    pub by: Vec<Dim>,
    /// More tables from the same scan: each set grouped as `by` is, answered in `sets`.
    #[serde(default)]
    pub by_sets: Vec<Vec<Dim>>,
    #[serde(default)]
    pub filter: Filter,
}

/// `metrics.tools`'s params.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolsParams {
    #[serde(default = "default_days")]
    pub days: u32,
    #[serde(default)]
    pub tz_offset_min: i32,
    #[serde(default)]
    pub filter: Filter,
}

impl UsageParams {
    /// Whether the call is one a query may be made with.
    pub fn checked(&self) -> Result<(), String> {
        if self.by_sets.len() > MAX_BY_SETS {
            return Err(format!("`by_sets` is at most {MAX_BY_SETS} tables"));
        }
        self.filter.checked()
    }
}

/// The window's days and offset, checked.
pub fn checked(days: u32, offset: i32) -> Result<(u32, i32), String> {
    if !(1..=MAX_DAYS).contains(&days) {
        return Err(format!("`days` is 1 to {MAX_DAYS}"));
    }
    if !(-MAX_OFFSET..=MAX_OFFSET).contains(&offset) {
        return Err(format!("`tz_offset_min` is -{MAX_OFFSET} to {MAX_OFFSET}"));
    }
    Ok((days, offset))
}

/// One share of what was used, with where it belongs.
struct Atom<'a> {
    at: &'a Place,
    day: i64,
    turn: Option<&'a str>,
    provider: Option<&'a str>,
    model: Option<&'a str>,
    tokens: Tokens,
    api_calls: u64,
    tool_calls: u64,
    model_ms: u64,
    errors: u64,
    partial: u64,
    /// The turn's three-way split, the whole of it (a turn's atom when the turn is not split).
    parts: Option<Parts>,
    /// Used by a task no turn started.
    task: bool,
    /// What its tokens cost, by what priced them.
    spend: Spend,
}

/// What a set of atoms came to.
#[derive(Default)]
struct Figures {
    turns: BTreeSet<(String, String, String)>,
    sessions: BTreeSet<(String, String)>,
    tasks: u64,
    tokens: Tokens,
    api_calls: u64,
    tool_calls: u64,
    model_ms: u64,
    errors: u64,
    partial: u64,
    own: Tokens,
    side: Tokens,
    delegates: Tokens,
    /// Of turns the engine did not split.
    unsplit: Tokens,
    of_tasks: Tokens,
    split: bool,
    spend: Spend,
    /// The turn with the most tokens in it: its total and id.
    peak: Option<(u64, String)>,
}

impl Figures {
    fn add(&mut self, atom: &Atom<'_>) {
        let session = (atom.at.instance.clone(), atom.at.session_id.clone());
        if let Some(turn) = atom.turn {
            self.turns.insert((session.0.clone(), session.1.clone(), turn.to_string()));
        }
        self.sessions.insert(session);
        self.tokens.add(&atom.tokens);
        self.api_calls += atom.api_calls;
        self.tool_calls += atom.tool_calls;
        self.model_ms += atom.model_ms;
        self.errors += atom.errors;
        self.partial += atom.partial;
        self.spend.add(&atom.spend);
        if let Some(turn) = atom.turn {
            let size = atom.tokens.total();
            if self.peak.as_ref().is_none_or(|(most, _)| size > *most) {
                self.peak = Some((size, turn.to_string()));
            }
        }
        if atom.task {
            self.tasks += 1;
            self.of_tasks.add(&atom.tokens);
        } else if let Some(parts) = &atom.parts {
            self.own.add(&parts.own);
            self.side.add(&parts.side);
            self.delegates.add(&parts.delegates);
        } else if atom.turn.is_some() && !self.split {
            self.unsplit.add(&atom.tokens);
        }
    }

    fn wire(&self) -> wire::Figures {
        wire::Figures {
            turns: self.turns.len() as u64,
            sessions: self.sessions.len() as u64,
            tasks: self.tasks,
            api_calls: self.api_calls,
            tool_calls: self.tool_calls,
            errors: self.errors,
            partial: self.partial,
            usage: self.tokens,
            total_tokens: self.tokens.total(),
            model_ms: self.model_ms,
            cost: (!self.spend.amounts.is_empty())
                .then(|| wire::Cost { amounts: self.spend.amounts.clone(), unpriced_tokens: self.spend.unpriced }),
            breakdown: (!self.split).then_some(wire::Parts {
                own: self.own,
                side: self.side,
                delegates: self.delegates,
                unsplit: self.unsplit,
                tasks: self.of_tasks,
            }),
        }
    }
}

fn step_index(rows: &[Row]) -> HashMap<(&str, &str, &str), Vec<&crate::ledger::StepRow>> {
    let mut steps: HashMap<(&str, &str, &str), Vec<&crate::ledger::StepRow>> = HashMap::new();
    for row in rows {
        if let Row::Step(step) = row {
            steps.entry((&step.at.instance, &step.at.session_id, &step.turn_id)).or_default().push(step);
        }
    }
    steps
}

/// The atoms of the rows: a turn whole, or — `split` — its steps and what it used past them; each
/// task no turn started.
fn atoms<'a>(rows: &'a [Row], offset: i32, split: bool, prices: &Prices) -> Vec<Atom<'a>> {
    let steps = step_index(rows);
    let mut atoms = Vec::new();
    for row in rows {
        match row {
            Row::Turn(turn) => {
                let own = steps.get(&(turn.at.instance.as_str(), turn.at.session_id.as_str(), turn.turn_id.as_str()));
                turn_atoms(turn, own.map(Vec::as_slice).unwrap_or(&[]), offset, split, prices, &mut atoms);
            }
            Row::Task(task) if !task.in_turn => atoms.push(Atom {
                at: &task.at,
                day: day::day_of(task.ts, offset),
                turn: None,
                provider: task.provider.as_deref(),
                model: task.model.as_deref(),
                tokens: task.usage,
                api_calls: 0,
                tool_calls: 0,
                model_ms: 0,
                errors: 0,
                partial: 0,
                parts: None,
                task: true,
                spend: Spend::of(prices, task.provider.as_deref(), task.model.as_deref(), &task.usage),
            }),
            _ => {}
        }
    }
    atoms
}

fn turn_atoms<'a>(turn: &'a TurnRow, steps: &[&'a crate::ledger::StepRow], offset: i32, split: bool, prices: &Prices, atoms: &mut Vec<Atom<'a>>) {
    let day = day::day_of(turn.ts, offset);
    let base = |tokens: Tokens| Atom {
        at: &turn.at,
        day,
        turn: Some(turn.turn_id.as_str()),
        provider: None,
        model: None,
        tokens,
        api_calls: 0,
        tool_calls: 0,
        model_ms: 0,
        errors: 0,
        partial: 0,
        parts: None,
        task: false,
        spend: Spend::default(),
    };
    let step_spend = |step: &crate::ledger::StepRow| Spend::of(prices, step.provider.as_deref(), step.model.as_deref(), &step.usage);
    let model_ms: u64 = steps.iter().filter_map(|s| s.ms).sum();
    let api_calls = turn.api_calls.unwrap_or(steps.len() as u64);
    let (errors, partial) = (u64::from(turn.error.is_some()), u64::from(turn.partial));
    if !split {
        // What the steps cost, and the rest of the turn's usage (side calls, sub-agents) unpriced.
        let mut spend = Spend::default();
        let mut heard = Tokens::default();
        for step in steps {
            spend.add(&step_spend(step));
            heard.add(&step.usage);
        }
        spend.unpriced += turn.usage.less(&heard).total();
        atoms.push(Atom {
            spend,
            api_calls,
            tool_calls: turn.tool_calls.unwrap_or(0),
            model_ms,
            errors,
            partial,
            parts: turn.breakdown,
            ..base(turn.usage)
        });
        return;
    }
    let mut heard = Tokens::default();
    let first = atoms.len();
    for step in steps {
        heard.add(&step.usage);
        atoms.push(Atom {
            provider: step.provider.as_deref(),
            model: step.model.as_deref(),
            spend: step_spend(step),
            api_calls: 1,
            model_ms: step.ms.unwrap_or(0),
            ..base(step.usage)
        });
    }
    let rest = turn.usage.less(&heard);
    let rest_calls = api_calls.saturating_sub(steps.len() as u64);
    if !rest.is_zero() || rest_calls > 0 || atoms.len() == first {
        let spend = Spend { unpriced: rest.total(), ..Spend::default() };
        atoms.push(Atom { api_calls: rest_calls, spend, ..base(rest) });
    }
    // The turn's own counts go with its last share.
    let last = atoms.last_mut().expect("a turn has a share");
    last.tool_calls = turn.tool_calls.unwrap_or(0);
    last.errors = errors;
    last.partial = partial;
}

/// A session's place as one key: `<instance>/<session_id>`, the way a host names its sessions.
fn session_key(at: &Place) -> String {
    format!("{}/{}", at.instance, at.session_id)
}

fn dim_value(atom: &Atom<'_>, dim: Dim) -> Option<String> {
    let text = |v: Option<&str>| v.map(str::to_string);
    match dim {
        Dim::Day => Some(day::date(atom.day)),
        Dim::Model => text(atom.model),
        Dim::Provider => text(atom.provider),
        Dim::Scene => text(atom.at.scene.as_deref()),
        Dim::Space => Some(atom.at.space.clone()),
        Dim::Project => text(atom.at.project.as_deref()),
        Dim::Origin => text(atom.at.origin.as_deref()),
        Dim::Session => Some(session_key(atom.at)),
    }
}

/// The groups of `atoms` by `by`, each with its figures.
/// A group's values by dimension name.
type Key = BTreeMap<String, Option<String>>;

fn grouped(atoms: &[Atom<'_>], by: &[Dim], split: bool, pass: &dyn Fn(&Atom<'_>) -> bool) -> Vec<wire::Group> {
    if by.is_empty() {
        return Vec::new();
    }
    let mut groups: BTreeMap<Vec<String>, (Key, Figures)> = BTreeMap::new();
    for atom in atoms.iter().filter(|a| pass(a)) {
        let key: Key = by.iter().map(|d| (d.name().to_string(), dim_value(atom, *d))).collect();
        // Ordered as the key's values by dimension name, `null` last.
        let sort: Vec<String> =
            key.values().map(|v| v.as_ref().map_or("null".to_string(), |v| Value::from(v.as_str()).to_string())).collect();
        groups.entry(sort).or_insert_with(|| (key, Figures { split, ..Figures::default() })).1.add(atom);
    }
    let by_session = by.contains(&Dim::Session);
    groups
        .into_values()
        .map(|(key, figures)| {
            let peak_turn = if by_session { figures.peak.as_ref().map(|(_, turn)| turn.clone()) } else { None };
            wire::Group { key, figures: figures.wire(), peak_turn }
        })
        .collect()
}

/// `metrics.usage` over `rows`, the ledger's rows from the window's start on. Every table asked
/// for (`by` and each of `by_sets`) comes from the same atoms.
pub fn usage(rows: &[Row], params: &UsageParams, since_ms: u64, days: &[String]) -> Value {
    usage_priced(rows, params, &Prices::default(), since_ms, days)
}

/// [`usage`] with what the models cost: each figure then says what its tokens came to.
pub fn usage_priced(rows: &[Row], params: &UsageParams, prices: &Prices, since_ms: u64, days: &[String]) -> Value {
    let offset = params.tz_offset_min;
    let mut by: Vec<Dim> = params.by.clone();
    by.dedup();
    let in_window = |a: &Atom<'_>| params.filter.passes(a);

    let totals_split = params.filter.splits();
    let mut totals = Figures { split: totals_split, ..Figures::default() };
    let whole = atoms(rows, offset, totals_split, prices);
    for atom in whole.iter().filter(|a| in_window(a)) {
        totals.add(atom);
    }

    // The atoms a table is made of: whole turns, or their steps when it is by model or provider.
    let mut by_split: HashMap<bool, Vec<Atom<'_>>> = HashMap::new();
    by_split.insert(totals_split, whole);
    let mut table = |by: &[Dim]| -> Vec<wire::Group> {
        let split = totals_split || by.iter().any(|d| d.splits());
        let atoms = by_split.entry(split).or_insert_with(|| atoms(rows, offset, split, prices));
        grouped(atoms, by, split, &in_window)
    };
    let groups = table(&by);
    let sets = params
        .by_sets
        .iter()
        .map(|set| {
            let mut set = set.clone();
            set.dedup();
            wire::GroupSet { groups: table(&set), by: set }
        })
        .collect();

    let dropped: u64 = rows.iter().filter_map(|r| if let Row::Dropped { n, .. } = r { Some(*n) } else { None }).sum();
    let answer = wire::UsageAnswer {
        since_ms,
        days: days.to_vec(),
        by,
        totals: totals.wire(),
        groups,
        sets,
        dropped,
        enabled: true,
        recorded_since_ms: None,
    };
    serde_json::to_value(answer).unwrap_or(Value::Null)
}

/// The value at the fraction `p` of sorted `values`, by nearest rank.
fn percentile(sorted: &[u64], p: f64) -> Option<u64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = (p * sorted.len() as f64).ceil() as usize;
    Some(sorted[rank.clamp(1, sorted.len()) - 1])
}

/// `metrics.tools` over `rows`: each tool's calls, failures and times, slowest (by p95) first.
pub fn tools(rows: &[Row], params: &ToolsParams, since_ms: u64, days: &[String]) -> Value {
    #[derive(Default)]
    struct Tool {
        calls: u64,
        errors: u64,
        unanswered: u64,
        ms: Vec<u64>,
    }
    let mut by_name: BTreeMap<&str, Tool> = BTreeMap::new();
    for row in rows {
        let Row::Tool(call) = row else { continue };
        if !params.filter.passes_place(&call.at) || params.filter.splits() {
            continue;
        }
        let tool = by_name.entry(call.name.as_str()).or_default();
        tool.calls += 1;
        match call.is_error {
            Some(true) => tool.errors += 1,
            Some(false) => {}
            None => tool.unanswered += 1,
        }
        tool.ms.extend(call.ms);
    }
    let mut out: Vec<(Option<u64>, wire::Tool)> = by_name
        .into_iter()
        .map(|(name, mut tool)| {
            tool.ms.sort_unstable();
            let (p50, p95) = (percentile(&tool.ms, 0.50), percentile(&tool.ms, 0.95));
            let row = wire::Tool {
                name: name.to_string(),
                calls: tool.calls,
                errors: tool.errors,
                unanswered: tool.unanswered,
                error_rate: tool.errors as f64 / tool.calls as f64,
                p50_ms: p50,
                p95_ms: p95,
                max_ms: tool.ms.last().copied(),
                total_ms: tool.ms.iter().sum::<u64>(),
            };
            (p95, row)
        })
        .collect();
    out.sort_by_key(|row| std::cmp::Reverse(row.0));
    let answer = wire::ToolsAnswer { since_ms, days: days.to_vec(), tools: out.into_iter().map(|(_, row)| row).collect() };
    serde_json::to_value(answer).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use harnix_ext::{SessionRecord, StepRecord, TaskRecord, ToolRecord};
    use serde_json::json;

    use super::*;
    use crate::ledger::tests::{turn, DAY};
    use crate::ledger::{rows_of, Places};

    fn params(by: &[Dim], filter: Filter) -> UsageParams {
        UsageParams { days: 30, tz_offset_min: 0, by: by.to_vec(), by_sets: Vec::new(), filter }
    }

    fn step(n: u64, model: &str, provider: &str, input: u64, ms: u64) -> StepRecord {
        let mut step = StepRecord::new(n);
        step.usage = Some(Tokens { input, ..Tokens::default() });
        step.model = Some(model.into());
        step.provider = Some(provider.into());
        step.ms = Some(ms);
        step
    }

    /// Two turns of two sessions and projects, a sub-agent the host started, and one a tool call
    /// started.
    fn ledger() -> Vec<Row> {
        let mut places = Places::default();
        let mut rows = Vec::new();
        let mut a = turn("s1", "t1", 10 * DAY + 3_600_000);
        a.space = "flow".into();
        a.project_root = Some("/p/one".into());
        a.origin = Some("ext:flow".into());
        a.scene_layer = Some("code".into());
        a.usage = Some(Tokens { input: 100, output: 10, ..Tokens::default() });
        a.usage_breakdown = Some(json!({"own": {"input_tokens": 70, "output_tokens": 10}, "side": {"input_tokens": 10}, "delegates": {"input_tokens": 20}}));
        a.api_calls = Some(3);
        a.tool_calls = Some(1);
        a.steps = vec![step(0, "m1", "anthropic", 40, 500), step(1, "m2", "deepseek", 30, 300)];
        let mut tool = ToolRecord::new("u1", "Bash");
        tool.ms = Some(1200);
        tool.is_error = Some(true);
        a.tools.push(tool);
        rows.extend(rows_of(&SessionRecord::Turn(a), &mut places));

        let mut b = turn("s2", "t2", 11 * DAY + 60_000);
        b.project_root = Some("/p/two".into());
        b.origin = Some("device".into());
        b.usage = Some(Tokens { input: 50, cache_read: 500, ..Tokens::default() });
        let mut only = step(0, "m1", "anthropic", 50, 900);
        only.usage.as_mut().unwrap().cache_read = 500;
        b.steps = vec![only];
        b.error = Some(harnix_ext::TurnErrorRecord::new(None, Some("overloaded".into())));
        b.partial = true;
        for (i, ms) in [10, 20, 30, 40].into_iter().enumerate() {
            let mut tool = ToolRecord::new(format!("r{i}"), "Read");
            tool.ms = Some(ms);
            tool.is_error = Some(false);
            b.tools.push(tool);
        }
        rows.extend(rows_of(&SessionRecord::Turn(b), &mut places));

        let mut host = TaskRecord::new("main", "s1", "k1");
        host.space = "flow".into();
        host.usage = Some(Tokens { output: 7, ..Tokens::default() });
        host.model = Some("m3".into());
        host.ended_ms = 11 * DAY + 120_000;
        rows.extend(rows_of(&SessionRecord::Task(host), &mut places));
        let mut in_turn = TaskRecord::new("main", "s1", "k2");
        in_turn.space = "flow".into();
        in_turn.usage = Some(Tokens { output: 1000, ..Tokens::default() });
        in_turn.tool_use_id = Some("u9".into());
        in_turn.ended_ms = 11 * DAY + 130_000;
        rows.extend(rows_of(&SessionRecord::Task(in_turn), &mut places));
        rows.push(Row::Dropped { ts: 11 * DAY + 1, n: 4 });
        rows
    }

    fn group(answer: &Value, key: Value) -> &Value {
        answer["groups"].as_array().unwrap().iter().find(|g| g["key"] == key).unwrap_or_else(|| panic!("no {key} in {answer:#}"))
    }

    #[test]
    fn totals_count_each_turn_once_and_a_task_only_when_no_turn_holds_it() {
        let rows = ledger();
        let answer = usage(&rows, &params(&[], Filter::default()), 0, &[]);
        let totals = &answer["totals"];
        // 110 + 550 of turns, 7 of the host's sub-agent; the tool call's task is in its turn.
        assert_eq!(totals["total_tokens"], 667);
        assert_eq!((totals["turns"].as_u64(), totals["sessions"].as_u64(), totals["tasks"].as_u64()), (Some(2), Some(2), Some(1)));
        assert_eq!((totals["api_calls"].as_u64(), totals["tool_calls"].as_u64()), (Some(4), Some(1)));
        assert_eq!((totals["errors"].as_u64(), totals["partial"].as_u64(), totals["model_ms"].as_u64()), (Some(1), Some(1), Some(1700)));
        let b = &totals["breakdown"];
        assert_eq!((b["own"]["input_tokens"].as_u64(), b["side"]["input_tokens"].as_u64(), b["delegates"]["input_tokens"].as_u64()), (Some(70), Some(10), Some(20)));
        assert_eq!(b["unsplit"]["cache_read_input_tokens"], 500, "the turn the engine did not split");
        assert_eq!(b["tasks"]["output_tokens"], 7);
        assert_eq!(answer["dropped"], 4);
        assert!(answer["groups"].as_array().unwrap().is_empty());
    }

    /// The engine's memory extraction after a turn is a task no turn started: counted on its own,
    /// under the model that served it.
    #[test]
    fn a_memory_extraction_is_counted_on_its_own() {
        let mut rows = ledger();
        let mut places = Places::default();
        rows_of(&SessionRecord::Turn(turn("s1", "t1", 10 * DAY + 3_600_000)), &mut places);
        let mut memory = TaskRecord::new("main", "s1", "memory:t1");
        memory.kind = "memory".into();
        memory.status = "saved".into();
        memory.usage = Some(Tokens { input: 300, output: 20, ..Tokens::default() });
        memory.model = Some("m1".into());
        memory.ended_ms = 10 * DAY + 3_700_000;
        rows.extend(rows_of(&SessionRecord::Task(memory), &mut places));
        let answer = usage(&rows, &params(&[Dim::Model], Filter::default()), 0, &[]);
        assert_eq!(answer["totals"]["total_tokens"], 667 + 320);
        assert_eq!(answer["totals"]["tasks"], 2);
        assert_eq!(group(&answer, json!({"model": "m1"}))["total_tokens"], 40 + 550 + 320);
    }

    #[test]
    fn grouped_by_model_the_rows_add_up_to_the_totals() {
        let rows = ledger();
        let answer = usage(&rows, &params(&[Dim::Model], Filter::default()), 0, &[]);
        assert_eq!(group(&answer, json!({"model": "m1"}))["total_tokens"], 40 + 550);
        assert_eq!(group(&answer, json!({"model": "m2"}))["total_tokens"], 30);
        assert_eq!(group(&answer, json!({"model": "m3"}))["tasks"], 1);
        // What the first turn used past its steps (110 - 70): side calls and sub-agents.
        let none = group(&answer, json!({"model": null}));
        assert_eq!((none["total_tokens"].as_u64(), none["api_calls"].as_u64()), (Some(40), Some(1)));
        assert!(none.get("breakdown").is_none(), "no three-way split by model");
        let sum: u64 = answer["groups"].as_array().unwrap().iter().map(|g| g["total_tokens"].as_u64().unwrap()).sum();
        assert_eq!(sum, answer["totals"]["total_tokens"].as_u64().unwrap());
        // A turn is counted in each model's row it touched, once.
        assert_eq!(group(&answer, json!({"model": "m1"}))["turns"], 2);

        let answer = usage(&rows, &params(&[Dim::Provider, Dim::Space], Filter::default()), 0, &[]);
        assert_eq!(group(&answer, json!({"provider": "anthropic", "space": "sessions"}))["total_tokens"], 550);
        assert_eq!(group(&answer, json!({"provider": "deepseek", "space": "flow"}))["model_ms"], 300);
    }

    #[test]
    fn grouped_by_where_it_ran_and_filtered() {
        let rows = ledger();
        let answer = usage(&rows, &params(&[Dim::Project, Dim::Origin, Dim::Scene], Filter::default()), 0, &[]);
        let one = group(&answer, json!({"project": "/p/one", "origin": "ext:flow", "scene": "code"}));
        // The host's sub-agent is put where its session's turns ran.
        assert_eq!((one["total_tokens"].as_u64(), one["tasks"].as_u64()), (Some(117), Some(1)));
        assert_eq!(one["breakdown"]["delegates"]["input_tokens"], 20);
        assert_eq!(group(&answer, json!({"project": "/p/two", "origin": "device", "scene": null}))["total_tokens"], 550);

        let flow = Filter { space: Some("flow".into()), ..Filter::default() };
        let answer = usage(&rows, &params(&[Dim::Origin], flow), 0, &[]);
        assert_eq!(answer["totals"]["total_tokens"], 117);
        assert_eq!(answer["groups"].as_array().unwrap().len(), 1);

        let m1 = Filter { model: Some("m1".into()), ..Filter::default() };
        let answer = usage(&rows, &params(&[], m1), 0, &[]);
        assert_eq!(answer["totals"]["total_tokens"], 590);
        assert!(answer["totals"].get("breakdown").is_none());
    }

    #[test]
    fn grouped_by_session_and_filtered_to_some() {
        let rows = ledger();
        let answer = usage(&rows, &params(&[Dim::Session], Filter::default()), 0, &[]);
        // The host's sub-agent is counted under the session it was started under.
        let s1 = group(&answer, json!({"session": "main/s1"}));
        assert_eq!((s1["total_tokens"].as_u64(), s1["turns"].as_u64(), s1["tasks"].as_u64()), (Some(117), Some(1), Some(1)));
        assert_eq!(group(&answer, json!({"session": "main/s2"}))["total_tokens"], 550);

        // Named whole or bare; one named that has nothing is not a row.
        let some = |ids: &[&str]| Filter { session_ids: Some(ids.iter().map(|s| s.to_string()).collect()), ..Filter::default() };
        let answer = usage(&rows, &params(&[Dim::Session], some(&["main/s1", "gone"])), 0, &[]);
        assert_eq!(answer["totals"]["total_tokens"], 117);
        assert_eq!(answer["groups"].as_array().unwrap().len(), 1);
        let answer = usage(&rows, &params(&[], some(&["s2"])), 0, &[]);
        assert_eq!(answer["totals"]["total_tokens"], 550);
        let answer = usage(&rows, &params(&[], some(&["other/s2"])), 0, &[]);
        assert_eq!(answer["totals"]["total_tokens"], 0);
        let answer = usage(&rows, &params(&[], some(&[])), 0, &[]);
        assert_eq!(answer["totals"]["turns"], 0, "an empty list names no session");

        // The tools of those sessions only.
        let answer = tools(&rows, &ToolsParams { days: 30, tz_offset_min: 0, filter: some(&["main/s2"]) }, 0, &[]);
        assert_eq!(answer["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect::<Vec<_>>(), ["Read"]);

        let many: Vec<String> = (0..=MAX_SESSION_IDS).map(|i| format!("s{i}")).collect();
        assert!(some(&many.iter().map(String::as_str).collect::<Vec<_>>()).checked().is_err());
        assert!(some(&["main/s1"]).checked().is_ok());
        let wire: UsageParams = serde_json::from_value(json!({"by": ["session"], "filter": {"session_ids": ["main/s1"]}})).unwrap();
        assert_eq!(wire.by, [Dim::Session]);
    }

    #[test]
    fn days_are_the_callers_days() {
        let rows = ledger();
        // The first turn settled at 01:00 UTC on day 10: still day 9 two hours west of UTC.
        let west = UsageParams { tz_offset_min: -120, ..params(&[Dim::Day], Filter::default()) };
        let answer = usage(&rows, &west, 0, &[]);
        assert_eq!(group(&answer, json!({"day": day::date(9)}))["turns"], 1);
        assert_eq!(group(&answer, json!({"day": day::date(10)}))["turns"], 1, "the second, at 00:01 on day 11 UTC");
        let utc = usage(&rows, &params(&[Dim::Day], Filter::default()), 0, &[]);
        assert_eq!(group(&utc, json!({"day": day::date(10)}))["total_tokens"], 110);
        assert_eq!(group(&utc, json!({"day": day::date(11)}))["total_tokens"], 557);
    }

    #[test]
    fn tools_say_their_calls_failures_and_times_slowest_first() {
        let rows = ledger();
        let answer = tools(&rows, &ToolsParams { days: 30, tz_offset_min: 0, filter: Filter::default() }, 0, &[]);
        let listed = answer["tools"].as_array().unwrap();
        assert_eq!(listed[0]["name"], "Bash");
        assert_eq!((listed[0]["errors"].as_u64(), listed[0]["error_rate"].as_f64()), (Some(1), Some(1.0)));
        let read = &listed[1];
        assert_eq!((read["calls"].as_u64(), read["p50_ms"].as_u64(), read["p95_ms"].as_u64(), read["max_ms"].as_u64()), (Some(4), Some(20), Some(40), Some(40)));
        assert_eq!(read["error_rate"], 0.0);
        let only_two = Filter { project: Some("/p/two".into()), ..Filter::default() };
        let answer = tools(&rows, &ToolsParams { days: 30, tz_offset_min: 0, filter: only_two }, 0, &[]);
        assert_eq!(answer["tools"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn several_tables_come_from_one_call_and_equal_what_separate_calls_give() {
        let rows = ledger();
        let sets: Vec<Vec<Dim>> = vec![vec![Dim::Day], vec![Dim::Model], vec![Dim::Project, Dim::Scene]];
        let many = usage(&rows, &UsageParams { by_sets: sets.clone(), ..params(&[], Filter::default()) }, 0, &[]);
        let listed = many["sets"].as_array().unwrap();
        assert_eq!(listed.len(), 3);
        for (set, got) in sets.iter().zip(listed) {
            let alone = usage(&rows, &params(set, Filter::default()), 0, &[]);
            assert_eq!(got["groups"], alone["groups"], "{set:?}");
            assert_eq!(got["by"], json!(set));
        }
        assert_eq!(many["groups"], json!([]));
        assert_eq!(many["totals"], usage(&rows, &params(&[], Filter::default()), 0, &[])["totals"]);
        // The by-model table splits turns; the by-day one does not, in the same call.
        assert!(listed[0]["groups"][0].get("breakdown").is_some());
        assert!(listed[1]["groups"][0].get("breakdown").is_none());
        let too_many = UsageParams { by_sets: vec![vec![Dim::Day]; MAX_BY_SETS + 1], ..params(&[], Filter::default()) };
        assert!(too_many.checked().is_err());
    }

    #[test]
    fn the_answers_carry_exactly_the_fields_the_declared_types_do() {
        let rows = ledger();
        let answer = usage(&rows, &params(&[Dim::Day], Filter::default()), 0, &["d".into()]);
        let mut top: Vec<&str> = answer.as_object().unwrap().keys().map(String::as_str).collect();
        top.sort_unstable();
        assert_eq!(top, ["by", "days", "dropped", "enabled", "groups", "recorded_since_ms", "sets", "since_ms", "totals"]);
        let mut group: Vec<&str> = answer["groups"][0].as_object().unwrap().keys().map(String::as_str).collect();
        group.sort_unstable();
        assert_eq!(
            group,
            ["api_calls", "breakdown", "errors", "key", "model_ms", "partial", "sessions", "tasks", "tool_calls", "total_tokens", "turns", "usage"]
        );
        let answer = tools(&rows, &ToolsParams { days: 30, tz_offset_min: 0, filter: Filter::default() }, 0, &[]);
        let mut tool: Vec<&str> = answer["tools"][0].as_object().unwrap().keys().map(String::as_str).collect();
        tool.sort_unstable();
        assert_eq!(tool, ["calls", "error_rate", "errors", "max_ms", "name", "p50_ms", "p95_ms", "total_ms", "unanswered"]);
    }

    fn priced() -> Prices {
        serde_json::from_value(json!({
            "m1": {"input": 10.0},
            "deepseek/m2": {"input": 20.0, "currency": "CNY"}
        }))
        .unwrap()
    }

    #[test]
    fn a_model_with_a_price_has_a_cost_and_one_without_has_none() {
        let rows = ledger();
        let plain = usage(&rows, &params(&[Dim::Model], Filter::default()), 0, &[]);
        assert!(plain["totals"].get("cost").is_none(), "no prices, no cost");
        let answer = usage_priced(&rows, &params(&[Dim::Model], Filter::default()), &priced(), 0, &[]);
        let cost = &answer["totals"]["cost"];
        assert!((cost["amounts"]["USD"].as_f64().unwrap() - 0.0009).abs() < 1e-12, "{cost}");
        assert!((cost["amounts"]["CNY"].as_f64().unwrap() - 0.0006).abs() < 1e-12, "{cost}");
        // Turn a's 40 tokens past its steps, and the host task's 7 on m3: no price covers them.
        assert_eq!(cost["unpriced_tokens"], json!(47));
        let m1 = group(&answer, json!({"model": "m1"}));
        assert!((m1["cost"]["amounts"]["USD"].as_f64().unwrap() - 0.0009).abs() < 1e-12);
        assert!(group(&answer, json!({"model": "m3"})).get("cost").is_none(), "unpriced shows no figure");
    }

    #[test]
    fn the_cost_is_the_same_whatever_the_table_is_by() {
        let rows = ledger();
        let by_day = usage_priced(&rows, &params(&[Dim::Day], Filter::default()), &priced(), 0, &[]);
        let sum = |key: &str| -> f64 { by_day["groups"].as_array().unwrap().iter().filter_map(|g| g["cost"]["amounts"][key].as_f64()).sum() };
        assert!((sum("USD") - 0.0009).abs() < 1e-12 && (sum("CNY") - 0.0006).abs() < 1e-12);
    }

    #[test]
    fn a_table_by_session_says_which_turn_was_the_heaviest() {
        let rows = ledger();
        let answer = usage(&rows, &params(&[Dim::Session], Filter::default()), 0, &[]);
        assert_eq!(group(&answer, json!({"session": "main/s1"}))["peak_turn"], json!("t1"));
        assert_eq!(group(&answer, json!({"session": "main/s2"}))["peak_turn"], json!("t2"));
        let by_day = usage(&rows, &params(&[Dim::Day], Filter::default()), 0, &[]);
        assert!(by_day["groups"][0].get("peak_turn").is_none());
    }

    #[test]
    fn a_window_is_checked() {
        assert!(checked(0, 0).is_err() && checked(367, 0).is_err() && checked(30, 900).is_err());
        assert_eq!(checked(90, -480), Ok((90, -480)));
        assert_eq!(percentile(&[], 0.5), None);
        assert_eq!(percentile(&[5], 0.95), Some(5));
    }
}
