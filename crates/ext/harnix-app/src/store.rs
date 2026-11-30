//! The Harnix app's own state, in its own directory (`ext/harnix-app/data/state.json`).
//!
//! Everything this file holds is something Agix does not have a concept of
//! — workspaces, archived rows, view preferences. It is never mixed into the
//! engine's root: that tree belongs to Agix and to whoever hand-edits it, and
//! a front end's bookkeeping has no business there. Deleting it loses grouping
//! and nothing else.
//!
//! One small JSON file, rewritten atomically on every change (temp + rename),
//! so a crash mid-write leaves the previous state rather than half of the new
//! one.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tracing::warn;

const STATE_VERSION: u32 = 1;

/// A project the user groups sessions under.
///
/// `path` is the project root a session's `project_root` matches; `None` is
/// the no-project group, which exists so no-project sessions can be ordered
/// and collapsed like any other.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Workspace {
    pub id: String,
    pub path: Option<String>,
    pub title: String,
    #[serde(default)]
    pub collapsed: bool,
    /// Manual session order inside this workspace; ids not listed fall to the
    /// end by recency.
    #[serde(default)]
    pub session_order: Vec<String>,
}

/// What this product notes about a session. Its title is not here: that is the engine's name for
/// it (`harnix.session.rename`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionMeta {
    #[serde(default)]
    pub archived: bool,
    /// The space the session was archived in, to look it up again under the same claim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<String>,
}

/// The key a session's note is kept under: its id on the main instance (what the file has always
/// held), `<instance>/<id>` on any other, so two instances' sessions never share a note.
pub fn session_key(instance: &str, session_id: &str) -> String {
    if instance == harnix_ext::MAIN_INSTANCE {
        session_id.to_string()
    } else {
        format!("{instance}/{session_id}")
    }
}

/// The instance and session id a [`session_key`] names.
pub fn split_key(key: &str) -> (&str, &str) {
    match key.split_once('/') {
        Some((instance, id)) => (instance, id),
        None => (harnix_ext::MAIN_INSTANCE, key),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnixState {
    pub version: u32,
    #[serde(default)]
    pub workspaces: Vec<Workspace>,
    #[serde(default)]
    pub sessions: HashMap<String, SessionMeta>,
    /// View preferences the browser owns but wants to survive a reload
    /// (grouping, sort mode, sidebar width).
    #[serde(default)]
    pub prefs: Map<String, Value>,
}

impl Default for HarnixState {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            workspaces: Vec::new(),
            sessions: HashMap::new(),
            prefs: Map::new(),
        }
    }
}

/// The state file plus its directory.
pub struct Store {
    file: PathBuf,
    state: HarnixState,
}

impl Store {
    /// Resolve the root and load what is there. A missing file is an empty
    /// state; an unparsable one is backed up and replaced, because refusing
    /// to start over a corrupt preferences file would be a worse trade than
    /// losing the grouping. One that cannot be *read* is an error: taken as
    /// empty, the next write would replace a file that was fine.
    pub fn open(root: PathBuf) -> anyhow::Result<Self> {
        std::fs::create_dir_all(&root)?;
        let file = root.join("state.json");
        let state = match std::fs::read(&file) {
            Ok(bytes) => match serde_json::from_slice::<HarnixState>(&bytes) {
                Ok(state) => state,
                Err(e) => {
                    let backup = file.with_extension("json.broken");
                    warn!(error = %e, backup = %backup.display(), "unreadable state file; starting fresh");
                    let _ = std::fs::rename(&file, &backup);
                    HarnixState::default()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => HarnixState::default(),
            Err(e) => anyhow::bail!("could not read {}: {e}", file.display()),
        };
        Ok(Self { file, state })
    }

    pub fn state(&self) -> &HarnixState {
        &self.state
    }

    /// Mutate and persist. The closure's return value is handed back, so a
    /// caller can build its response from the state it just wrote.
    pub fn update<T>(&mut self, f: impl FnOnce(&mut HarnixState) -> T) -> T {
        let out = f(&mut self.state);
        self.persist();
        out
    }

    fn persist(&self) {
        let Ok(json) = serde_json::to_vec_pretty(&self.state) else {
            return;
        };
        let temp = self.file.with_extension("json.tmp");
        if let Err(e) =
            std::fs::write(&temp, &json).and_then(|()| std::fs::rename(&temp, &self.file))
        {
            warn!(error = %e, "could not write the Harnix state file");
        }
    }

    /// The workspace a project root belongs to, if one is registered.
    pub fn workspace_for(&self, project_root: Option<&str>) -> Option<&Workspace> {
        self.state
            .workspaces
            .iter()
            .find(|w| w.path.as_deref() == project_root)
    }
}

pub fn new_workspace_id() -> String {
    format!("w-{}", uuid::Uuid::new_v4().simple())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_keyed_by_instance_and_main_keeps_the_plain_id() {
        assert_eq!(session_key("main", "abc"), "abc");
        assert_eq!(session_key("lab", "abc"), "lab/abc");
        assert_eq!(split_key("abc"), ("main", "abc"));
        assert_eq!(split_key("lab/abc"), ("lab", "abc"));
        assert_ne!(session_key("main", "abc"), session_key("lab", "abc"));
    }

    /// A state file that cannot be read stops the open, and is not replaced.
    #[test]
    fn an_unreadable_state_file_is_an_error_not_an_empty_state() {
        let dir = tempfile::tempdir().unwrap();
        // A directory where the file should be: a read that fails, as root or not.
        std::fs::create_dir(dir.path().join("state.json")).unwrap();
        assert!(Store::open(dir.path().to_path_buf()).is_err());
        assert!(dir.path().join("state.json").is_dir());

        let fresh = tempfile::tempdir().unwrap();
        let store = Store::open(fresh.path().to_path_buf()).expect("a missing file is an empty state");
        assert!(store.state().workspaces.is_empty());
    }
}
