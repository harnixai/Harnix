//! Deleting a run that is over, with what it left ([`Runner::delete_run`](super::Runner::delete_run)).
//!
//! The kernel marks the run and every run under it first (`Engine::mark_deleted`), so nothing
//! else is done with them; then, a run at a time and children first, the runner takes away what
//! the run left — what it holds for the run in memory, the run's sessions (the host's, through
//! `SessionHost::run_deleted`), its process directory, its own directory when it had no project,
//! its worktree and branch when nothing would be lost — and the kernel forgets the record last
//! (`Engine::forget`). A step that fails leaves the record marked: deleting it again goes on from
//! where it stopped, each step finding done what was done. Output directories are the run's
//! deliverables, and are never taken away.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::host::{HostError, SessionId};
use super::worktree::Tidied;
use super::Runner;
use crate::kernel::engine::Engine;
use crate::kernel::run::{Actor, RunRecord};

/// What deleting a run did: the run and each run under it, children first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Deleted {
    pub runs: Vec<DeletedRun>,
}

/// What deleting one run did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct DeletedRun {
    pub run: String,
    /// Its record is gone: everything else was taken away or is in `kept`. False when something
    /// in `failed` stopped it — the run stays marked, and deleting it again goes on.
    pub deleted: bool,
    pub removed: Vec<Item>,
    /// Left on purpose, each with why: deliverables, a worktree holding work.
    pub kept: Vec<Item>,
    /// Not taken away though it should have been, each with why.
    pub failed: Vec<Item>,
}

/// One thing a run left. `what`: `record`, `history`, `sessions`, `process_dir`, `workspace` (a
/// run of no project's own directory), `worktree`, `branch`, `output_dir`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Item {
    pub what: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

impl Item {
    fn new(what: &str) -> Self {
        Self { what: what.into(), path: None, branch: None, why: None }
    }

    fn at(what: &str, path: &Path) -> Self {
        Self { path: Some(path.to_string_lossy().into_owned()), ..Self::new(what) }
    }

    fn because(mut self, why: impl Into<String>) -> Self {
        self.why = Some(why.into());
        self
    }
}

pub(crate) async fn delete(rn: &Arc<Runner>, run: &str, by: Actor) -> crate::Result<Deleted> {
    let engine = rn.engine().clone();
    let marked = engine.mark_deleted(run, by).await?;
    let order: Vec<String> = marked.value["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(String::from)
        .collect();
    let mut out = Deleted::default();
    for id in &order {
        out.runs.push(delete_one(rn, &engine, id).await);
    }
    rn.changed(order.into_iter().collect(), true).await;
    Ok(out)
}

/// Take away what one marked run left, then its record.
async fn delete_one(rn: &Arc<Runner>, engine: &Arc<Engine>, id: &str) -> DeletedRun {
    let mut d = DeletedRun { run: id.to_string(), ..Default::default() };
    let rec = match engine.record(id).await {
        Ok(rec) => rec,
        // Gone already: forgotten by a deletion that got that far.
        Err(crate::FlowError::NotFound(_)) => {
            d.deleted = true;
            return d;
        }
        Err(e) => {
            d.failed.push(Item::new("record").because(e.to_string()));
            return d;
        }
    };

    rn.state.forget_run(id);
    rn.host().run_over(id).await;

    let sessions = sessions_of(&rec);
    if !sessions.is_empty() {
        match rn.host().run_deleted(id, &sessions).await {
            Ok(()) | Err(HostError::Gone(_)) => d.removed.push(Item::new("sessions")),
            Err(e) => d.failed.push(Item::new("sessions").because(e.to_string())),
        }
    }

    if let Some(dir) = super::project::process_dir(engine, &rec) {
        let runs = rec
            .project_root
            .as_deref()
            .map(PathBuf::from)
            .or_else(|| engine.workspace(id))
            .zip(engine.layout())
            .map(|(base, l)| l.runs_dir(&base));
        remove_dir(&mut d, "process_dir", &dir, runs.as_deref(), None);
    }

    if !rec.workspace.in_project() || rec.project_root.is_none() {
        if let Some(ws) = engine.workspace(id) {
            let holds = rec.output_dir.as_deref().map(Path::new).filter(|o| o.starts_with(&ws) && !empty(o));
            remove_dir(&mut d, "workspace", &ws, ws.parent(), holds);
        }
    }

    match super::worktree::tidy(engine, &rec).await {
        Tidied::Nothing => {}
        Tidied::Removed { worktree, branch } => {
            if let Some(p) = worktree {
                d.removed.push(Item::at("worktree", Path::new(&p)));
            }
            if let Some(b) = branch {
                d.removed.push(Item { branch: Some(b), ..Item::new("branch") });
            }
        }
        Tidied::Kept { worktree, branch, why } => d.kept.push(worktree_item(worktree, branch).because(why)),
        Tidied::Failed { worktree, branch, why } => d.failed.push(worktree_item(worktree, branch).because(why)),
    }

    if let Some(o) = rec.output_dir.as_deref().map(Path::new).filter(|o| o.exists()) {
        d.kept.push(Item::at("output_dir", o).because("deliverables are kept"));
    }

    if d.failed.is_empty() {
        match engine.forget(id).await {
            Ok(o) => {
                d.deleted = true;
                d.removed.push(Item::new("record"));
                d.removed.push(Item::new("history"));
                for e in &o.events {
                    let _ = rn.events.send(e.clone());
                }
                super::hooks::notify_with(rn, &o.events, Some(&rec)).await;
            }
            Err(e) => d.failed.push(Item::new("record").because(e.to_string())),
        }
    }
    d
}

/// Every session the run had: its main one, those shared by key, and each task's own.
fn sessions_of(rec: &RunRecord) -> Vec<SessionId> {
    let mut all: BTreeSet<SessionId> = rec.session_keys.values().map(|b| b.id.clone()).collect();
    all.extend(rec.stations.values().flat_map(|s| &s.tasks).filter_map(|t| t.session.clone()));
    all.into_iter().collect()
}

fn worktree_item(worktree: Option<String>, branch: String) -> Item {
    let what = if worktree.is_some() { "worktree" } else { "branch" };
    Item { path: worktree, branch: Some(branch).filter(|b| !b.is_empty()), ..Item::new(what) }
}

/// Whether a directory holds nothing (one not there holds nothing either).
fn empty(dir: &Path) -> bool {
    std::fs::read_dir(dir).map_or(true, |mut d| d.next().is_none())
}

/// Remove `dir`, a run's own: only a directory right under `parent` (links resolved), never a link
/// itself, and not while it holds `deliverables`. One not there is nothing to do.
fn remove_dir(d: &mut DeletedRun, what: &str, dir: &Path, parent: Option<&Path>, deliverables: Option<&Path>) {
    let Ok(meta) = dir.symlink_metadata() else { return };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        d.kept.push(Item::at(what, dir).because("not a directory of the run's own: a link, or a file"));
        return;
    }
    let under = parent.and_then(|p| p.canonicalize().ok()).is_some_and(|p| {
        dir.canonicalize().ok().and_then(|real| real.parent().map(|r| r == p)).unwrap_or(false)
    });
    if !under {
        d.kept.push(Item::at(what, dir).because("not where the library keeps it"));
        return;
    }
    if let Some(o) = deliverables {
        d.kept.push(Item::at(what, dir).because(format!("it holds the run's deliverables ({})", o.display())));
        return;
    }
    match std::fs::remove_dir_all(dir) {
        Ok(()) => d.removed.push(Item::at(what, dir)),
        Err(e) => d.failed.push(Item::at(what, dir).because(e.to_string())),
    }
}
