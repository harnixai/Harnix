//! What `metrics.usage`, `metrics.tools` and `metrics.status` answer, as types. The interface's
//! declarations of them are generated from these (`crates/harnix/tests/ts_export.rs`,
//! `docs/testing.md` §10); the methods build their answers from them, so the declaration and the
//! wire cannot part.

use std::collections::BTreeMap;

use serde::Serialize;

use harnix_ext::Tokens;
use crate::query::Dim;

/// `metrics.usage`'s answer.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "LedgerUsage"))]
pub struct UsageAnswer {
    pub since_ms: u64,
    /// Each day of the window, oldest first.
    pub days: Vec<String>,
    /// The `by` asked for.
    pub by: Vec<Dim>,
    pub totals: Figures,
    /// Grouped by `by`.
    pub groups: Vec<Group>,
    /// One entry per `by_sets` asked for, in order: several tables from one scan.
    pub sets: Vec<GroupSet>,
    /// Records the feed lost in the window.
    pub dropped: u64,
    /// Whether the ledger records.
    pub enabled: bool,
    /// When the oldest row kept was written; `null` when there is none.
    pub recorded_since_ms: Option<u64>,
}

/// One table of a `by_sets` answer.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "LedgerGroupSet"))]
pub struct GroupSet {
    pub by: Vec<Dim>,
    pub groups: Vec<Group>,
}

/// What a set of turns and tasks came to.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "LedgerFigures"))]
pub struct Figures {
    pub turns: u64,
    pub sessions: u64,
    pub tasks: u64,
    pub api_calls: u64,
    pub tool_calls: u64,
    pub errors: u64,
    pub partial: u64,
    pub usage: Tokens,
    pub total_tokens: u64,
    pub model_ms: u64,
    /// What the tokens cost by currency, at the prices a person gave; absent when no model of
    /// them has a price.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cost: Option<Cost>,
    /// Absent when the figures are split by model or provider.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub breakdown: Option<Parts>,
}

/// What tokens cost: by currency, and how many tokens no price covered (so the amount is a
/// floor when it is not 0).
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "LedgerCost"))]
pub struct Cost {
    pub amounts: BTreeMap<String, f64>,
    pub unpriced_tokens: u64,
}

/// One part of a turn's usage, and the others the ledger adds.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "LedgerParts"))]
pub struct Parts {
    pub own: Tokens,
    pub side: Tokens,
    pub delegates: Tokens,
    /// Of turns the engine did not split.
    pub unsplit: Tokens,
    /// Of sub-agents no turn started (the host's own).
    pub tasks: Tokens,
}

/// A group: the values it is for, by dimension (`null` for none), and its figures.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "LedgerGroup"))]
pub struct Group {
    pub key: BTreeMap<String, Option<String>>,
    #[serde(flatten)]
    pub figures: Figures,
    /// Of a table by session: the turn with the most tokens in the session, where its rows lead to.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub peak_turn: Option<String>,
}

/// `metrics.tools`'s answer.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "LedgerTools"))]
pub struct ToolsAnswer {
    pub since_ms: u64,
    pub days: Vec<String>,
    /// Slowest (by p95) first.
    pub tools: Vec<Tool>,
}

/// One tool's calls, failures and times.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "LedgerTool"))]
pub struct Tool {
    pub name: String,
    pub calls: u64,
    pub errors: u64,
    pub unanswered: u64,
    pub error_rate: f64,
    pub p50_ms: Option<u64>,
    pub p95_ms: Option<u64>,
    pub max_ms: Option<u64>,
    pub total_ms: u64,
}

/// `metrics.status`'s answer (and `metrics.configure`'s).
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "LedgerStatus"))]
pub struct Status {
    pub enabled: bool,
    pub retention_days: u32,
    /// Which choices a person made, over the profile's.
    pub set: Choice,
    pub defaults: Defaults,
    pub recorded_since_ms: Option<u64>,
    pub files: u64,
    pub bytes: u64,
    pub dir: String,
    pub dropped: u64,
    /// What the models cost, as it is in force.
    pub prices: BTreeMap<String, crate::price::Price>,
}

/// `set`: whether each choice is a person's.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "LedgerStatusSet"))]
pub struct Choice {
    pub enabled: bool,
    pub retention_days: bool,
    pub prices: bool,
}

/// The profile's values.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "LedgerStatusDefaults"))]
pub struct Defaults {
    pub enabled: bool,
    pub retention_days: u32,
}
