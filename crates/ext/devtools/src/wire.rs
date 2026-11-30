//! What `devtools.frames`, `devtools.watched`, `devtools.unwatch` and `devtools.turns` answer, as
//! types. The interface's declarations of them are generated from these
//! (`crates/harnix/tests/ts_export.rs`, `docs/testing.md` §10); the watch row and the answers'
//! fields are built from them, so the declaration and the wire cannot part. The entries in the
//! rings stay JSON (the ring numbers them as they are pushed); their shape is declared here and
//! held to the code that builds them by a test.

use serde::Serialize;
use serde_json::Value;

/// One frame as the ring keeps it: when it came, what it is, and the frame whole; `n` is the ring's.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct FrameEntry {
    pub n: u64,
    pub at_ms: u64,
    pub method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub seq: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub turn_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub kind: Option<String>,
    /// Of a `devtools.lagged` entry: the last seq heard before the tap fell behind.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub last_seq: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "unknown"))]
    pub frame: Option<Value>,
}

/// A session being watched: how much of its frames is kept.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "WatchRow"))]
pub struct Watch {
    pub instance: String,
    pub session_id: String,
    pub since_ms: u64,
    pub frames: u64,
    /// The `n` of the newest frame kept.
    pub last: u64,
    /// How many times the tap fell behind and caught up.
    pub lagged: u64,
    pub ended: bool,
}

/// `devtools.frames`' answer.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct FramesRead {
    #[cfg_attr(feature = "ts", ts(type = "Array<FrameEntry>"))]
    pub frames: Vec<Value>,
    pub next: u64,
    pub skipped: u64,
    pub more: bool,
    /// The turns its frames named, in the order first heard.
    pub turns: Vec<String>,
    pub watch: Watch,
}

/// `devtools.watched`'s answer.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct WatchedRead {
    pub watched: Vec<Watch>,
    pub max: usize,
    pub kept: usize,
}

/// `devtools.unwatch`'s answer.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Unwatched {
    pub unwatched: bool,
}

/// One record as the ring keeps it: when it came, and the hub's record whole.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RecordEntry {
    pub n: u64,
    pub at_ms: u64,
    #[cfg_attr(feature = "ts", ts(type = "SessionRecord"))]
    pub record: Value,
}

/// `devtools.turns`' answer.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RecordsRead {
    #[cfg_attr(feature = "ts", ts(type = "Array<RecordEntry>"))]
    pub records: Vec<Value>,
    pub next: u64,
    pub skipped: u64,
    pub more: bool,
    pub dropped: u64,
}

/// What the `turns` topic pushes: the newest records, with no `skipped` or `more`.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RecordsPushed {
    #[cfg_attr(feature = "ts", ts(type = "Array<RecordEntry>"))]
    pub records: Vec<Value>,
    pub next: u64,
    pub dropped: u64,
}
