//! What the Harnix app's methods answer, as types. The interface's declarations of them are
//! generated from these (`crates/harnix/tests/ts_export.rs`, `docs/testing.md` §10); the methods
//! build their answers from them, so the declaration and the wire cannot part. The trust status
//! is the engine's with this extension's additions, so it is declared here and held to what
//! `trust::described` builds by a test.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub use crate::store::Workspace;

/// What the product notes about one session (`workspaces.list`'s `sessions`).
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SessionNote {
    pub archived: bool,
}

/// `workspaces.list`'s answer: the groups, the view preferences and the per-session notes.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct WorkspacesList {
    pub workspaces: Vec<Workspace>,
    #[cfg_attr(feature = "ts", ts(type = "Record<string, unknown>"))]
    pub prefs: Map<String, Value>,
    /// By session key: its id on the main instance, `<instance>/<id>` elsewhere.
    pub sessions: BTreeMap<String, SessionNote>,
}

/// One key of a project's settings that waits on trust.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TrustItem {
    pub key: String,
    /// hooks · mcp · permissions · sandbox · models · telemetry · plugins · agents · skills · other
    pub category: String,
    /// The one thing the key names (an MCP server, an agent type, a rule), when it names one.
    pub name: Option<String>,
}

/// A project's trust (`projects.status`, `projects.trust`, `sessions.projectStatus` and the
/// `harnix-app.trust` topic's rows).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TrustStatus {
    pub project_root: Option<String>,
    /// `none`: the directory has no project settings of its own.
    #[cfg_attr(feature = "ts", ts(type = "\"trusted\" | \"untrusted\" | \"none\""))]
    pub trust: String,
    /// Who decided: `host` (trusted from here), `user` (an entry in the global settings), `default`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub trust_source: Option<String>,
    /// The global settings' entry that trusts it, when one does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub matched: Option<String>,
    /// Every key that waits on trust, whether or not it is withheld now.
    pub items: Vec<TrustItem>,
    /// The kinds among `items`, in the order a page lists them.
    pub categories: Vec<String>,
    /// What is not in force now: `items` while untrusted, nothing otherwise.
    pub withheld: Vec<TrustItem>,
    /// Of `sessions.projectStatus`: the session asked about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub session_id: Option<String>,
}

/// One hit of the transcript search.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "AppSearchHit"))]
pub struct SearchHit {
    pub session_id: String,
    /// The engine's name for the session.
    pub name: Option<String>,
    pub role: String,
    pub snippet: String,
    /// RFC 3339.
    pub ts: String,
    pub seq: Option<usize>,
}

/// `search`'s answer.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "AppSearchResult"))]
pub struct SearchResult {
    pub hits: Vec<SearchHit>,
    pub scanned: usize,
    /// A bound cut the search short.
    pub truncated: bool,
}

/// One file of the `@` menu.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct MentionFile {
    pub path: String,
    pub size: u64,
}

/// `files`' answer: the files of a project that match.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct MentionFiles {
    pub project_root: String,
    pub files: Vec<MentionFile>,
}

/// One directory the picker lists.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct DirEntry {
    pub name: String,
    pub hidden: bool,
}

/// One step of the path to the directory listed.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Breadcrumb {
    pub name: String,
    pub path: String,
}

/// `listDirectory`'s answer.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct DirListing {
    pub path: String,
    pub home: String,
    pub projects_root: String,
    pub entries: Vec<DirEntry>,
    pub breadcrumbs: Vec<Breadcrumb>,
}

/// A project that has sessions.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RecentProject {
    pub project_root: String,
    /// RFC 3339; empty when the engine did not say.
    pub last_active: String,
}

/// `recentProjects`' answer.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RecentProjects {
    pub cwd: Option<String>,
    pub projects_root: String,
    pub projects: Vec<RecentProject>,
}

/// One row of a project's file tree.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TreeEntry {
    pub name: String,
    /// Relative to the project root.
    pub path: String,
    pub dir: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub link: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub size: Option<u64>,
}

/// `files.list`'s answer.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TreeListing {
    pub root: String,
    pub path: String,
    pub entries: Vec<TreeEntry>,
    /// What the ignore rules and the heavy directories left out.
    pub hidden: usize,
    pub truncated: bool,
}

/// `files.read`'s answer: a file as a preview takes it.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FileRead {
    Text { path: String, size: u64, text: String },
    Image { path: String, size: u64, mime: String, data: String },
    Binary { path: String, size: u64 },
    TooLarge { path: String, size: u64 },
}
