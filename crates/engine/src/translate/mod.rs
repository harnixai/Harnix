//! Agix's JSON-RPC, in the engine interface's terms: the one place that knows what Agix calls its
//! methods and its events.
//!
//! A link speaks Agix's protocol underneath — a call into an engine in this process, or a line
//! on a daemon's socket — and the hub sees only [`EngineOps`] and [`EngineEvent`]. Every name the
//! hub would otherwise have had to spell is a constant here, and `crates/harnix/tests/layering.rs`
//! reads them to check that the hub spells none of them.


mod events;
mod host;
mod limits;
mod names;
mod ops;
mod permits;
mod setup;
mod tests;

pub use names::{HOST_EXEC, MCP_CALL, REQUIRED_CAPABILITIES};

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use harnix_contract::wire::{ModelChoice, RemovedTurn, RewindParams, RewindResult, RewindScope, RewindTo, RewoundConversation, RewoundFiles};
use harnix_contract::wire::{HookRow, HookSource, SessionHooks, SessionSkills, ShadowedSkill, SkillDirRow, SkillRow, SkillTier, SkillUserTier};
use harnix_contract::RpcError;
use harnix_engine_link::events::{Completion, DaemonEventKind, EngineEvent, FileWrite, Fragment, Joins, Prompt, SessionEventKind, TaskEnd, Waiting};
use harnix_engine_link::ops::{codes, Answer, EngineOps, Entry, HistoryPage, Message, PermissionModeChoice, Said, SessionCreated, SessionInfo, SessionSetup, Subscribed, Tasks, TurnInput};
use harnix_engine_api::{Delivery, ToolError, ToolOutput, ToolSpec};
use serde_json::{json, Value};

pub(crate) use events::*;
pub(crate) use host::*;
pub(crate) use limits::*;
pub(crate) use names::*;
pub(crate) use ops::*;
pub(crate) use permits::*;
use setup::*;
