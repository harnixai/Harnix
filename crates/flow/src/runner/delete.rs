//! Deleting a run that is over, with what it left ([`Runner::delete_run`](super::Runner::delete_run)).
//!
//! The kernel marks the run and every run under it first (`Engine::mark_deleted`), so nothing
//! else is done with them; then, a run at a time and children first, the runner takes away what
//! the run left — what it holds for the run in memory, the run's sessions (the host's, through
//! `SessionHost::run_deleted`), its process directory, its own directory in the project's
//! directory of artifacts (`<artifacts>/runs/<run>/`), its own directory when it had no project,
//! its worktree and branch when nothing would be lost (a child's of its own, and the branch a
//! child's end kept, among them) — and the kernel forgets the record last (`Engine::forget`). A
//! step that fails leaves the record marked: deleting it again goes on from where it stopped,
//! each step finding done what was done.
//!
//! Output directories are the run's deliverables and are never taken away — but a run's own
//! directory once the run is archived: the archive holds what it delivered then. Archives, in the
//! bundle's data directory, are never touched; nor is a run deleted while that directory is being
//! written (a command, an archive: `data_lock`).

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
    /// Left on purpose, each with why: deliverables, an archive, a worktree holding work.
    pub kept: Vec<Item>,
    /// Not taken away though it should have been, each with why.
    pub failed: Vec<Item>,
}

/// One thing a run left. `what`: `record`, `history`, `sessions`, `process_dir`, `run_dir` (its
/// own directory in the project's directory of artifacts), `workspace` (a run of no project's own
/// directory), `worktree`, `branch`, `output_dir`, `archive`, `data_dir` (the bundle's, while it
/// is being written).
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

    // The bundle's data directory is written one at a time (its commands, its archive): what the
    // run left is not taken away while it is, nor is anything archived meanwhile.
    let _data = match rec.data_dir.as_deref().filter(|_| rec.def.bundle.is_some()) {
        Some(dir) => match super::data_lock(Path::new(dir)).try_lock_owned() {
            Ok(held) => Some(held),
            Err(_) => {
                d.failed.push(
                    Item::at("data_dir", Path::new(dir))
                        .because("the bundle's data directory is being written (a command, an archive): delete again once it is done"),
                );
                return d;
            }
        },
        None => None,
    };

    rn.state.forget_run(id);
    rn.host().run_over(id).await;

    // Its main one, those shared by key, and each task's own.
    let sessions: Vec<SessionId> = rec.sessions();
    if !sessions.is_empty() {
        match rn.host().run_deleted(id, &sessions).await {
            Ok(()) | Err(HostError::Gone(_)) => d.removed.push(Item::new("sessions")),
            Err(e) => d.failed.push(Item::new("sessions").because(e.to_string())),
        }
    }

    let process = super::project::process_dir(engine, &rec);
    let archive = archived(&rec, process.as_deref());
    // The run's own directory in the directory of artifacts, where it works: the archive holds
    // what lasts of it once there is one.
    let own_here = engine.workspace_for(&rec).zip(engine.layout()).and_then(|(b, l)| l.run_dir(&b, id));
    let deliverables = rec
        .output_dir
        .as_deref()
        .map(PathBuf::from)
        .filter(|o| !(archive.is_some() && own_here.as_deref() == Some(o.as_path())));
    // A directory holding them is kept; one they leave empty is not.
    let holding = |dir: &Path| deliverables.as_deref().filter(|o| o.starts_with(dir) && !empty(o));

    // In the project (or a run of no project's own directory): `<runs>/<run>/`, or `_run/` in the
    // run's own directory of artifacts when the host puts it there; then that directory unless it
    // holds the deliverables.
    let base = rec.project_root.as_deref().map(PathBuf::from).or_else(|| engine.workspace(id));
    let own = base.as_deref().zip(engine.layout()).and_then(|(b, l)| l.run_dir(b, id));
    if let Some(dir) = &process {
        let parent = match &own {
            Some(own) if dir.starts_with(own) => Some(own.clone()),
            _ => base.as_deref().zip(engine.layout()).map(|(b, l)| l.runs_dir(b)),
        };
        remove_dir(&mut d, "process_dir", dir, parent.as_deref(), None);
    }
    if let Some(own) = own.filter(|o| o.exists()) {
        remove_dir(&mut d, "run_dir", &own, own.parent(), holding(&own));
    }

    if !rec.workspace.in_project() || rec.project_root.is_none() {
        if let Some(ws) = engine.workspace(id) {
            let holds = holding(&ws);
            // The bundle's data directory of a run of no project is in it, its archives with it.
            let data = rec.data_dir.as_deref().map(Path::new).filter(|o| o.starts_with(&ws) && !empty(o));
            match (holds, data) {
                (None, Some(data)) => d.kept.push(
                    Item::at("workspace", &ws).because(format!("it holds the bundle's data directory ({})", data.display())),
                ),
                _ => remove_dir(&mut d, "workspace", &ws, ws.parent(), holds),
            }
        }
    }

    match super::worktree::tidy(engine, &rec, deliverables.as_deref()).await {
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

    if let Some(o) = deliverables.as_deref().filter(|o| o.exists()) {
        // One with nothing in it (a run that delivered nothing) is no deliverable to keep.
        let empty = std::fs::read_dir(o).is_ok_and(|mut e| e.next().is_none());
        match empty.then(|| std::fs::remove_dir(o)) {
            Some(Ok(())) => d.removed.push(Item::at("output_dir", o)),
            _ => d.kept.push(Item::at("output_dir", o).because("deliverables are kept")),
        }
    }
    if let Some(a) = archive {
        d.kept.push(Item::at("archive", &a).because("archives are kept"));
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

/// Where the run was archived, if it was: as its process directory notes it (`archived.json`),
/// else as the ledger does (relative to the project, as it records it).
fn archived(rec: &RunRecord, process: Option<&Path>) -> Option<PathBuf> {
    process.and_then(super::archive::archived_to).or_else(|| {
        let a = rec.archive.as_ref()?;
        let dir = Path::new(&a.dir);
        Some(match &rec.project_root {
            Some(root) if dir.is_relative() => Path::new(root).join(dir),
            _ => dir.to_path_buf(),
        })
    })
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::engine::CreateIn;
    use crate::runner::ScriptedHost;
    use crate::{DirPacks, MemStore, ProjectLayout};

    fn whats(items: &[Item]) -> Vec<&str> {
        items.iter().map(|i| i.what.as_str()).collect()
    }

    /// Not while the bundle's data directory is being written: the run stays marked, and is
    /// deleted once it is not. Not archived, its own directory holds what it delivered: kept.
    #[tokio::test]
    async fn a_bundles_run_waits_for_its_data_directory_and_keeps_what_it_delivered_unarchived() {
        let (packs, data, project) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for (p, t) in [("bundle.yaml", "name: dev\n"), ("work.yaml", "name: work\nstations: [{id: a, exit: [{kind: confirm}]}]\n")] {
            let f = packs.path().join("dev").join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, t).unwrap();
        }
        let layout = ProjectLayout::new(".app", data.path().join("worktrees"), "app/flow").with_artifacts_dir("work");
        let engine = Arc::new(
            Engine::new(Arc::new(MemStore::new()), Arc::new(DirPacks::new([packs.path()])))
                .with_workspaces(data.path().join("workspaces"))
                .with_layout(layout),
        );
        let rn = Runner::for_tests(engine.clone(), ScriptedHost::new());
        let by = || Actor::device("d");
        let root = project.path().canonicalize().unwrap();
        let start = CreateIn { flow: "dev/work".into(), subject: "s".into(), project_root: Some(root.to_string_lossy().into()), ..Default::default() };
        let run = engine.create(start, by()).await.unwrap().value["run"].as_str().unwrap().to_string();
        engine.cancel(&run, "not needed", by()).await.unwrap();
        let rec = engine.record(&run).await.unwrap();
        let (own, data_dir) = (PathBuf::from(rec.output_dir.unwrap()), PathBuf::from(rec.data_dir.unwrap()));
        assert_eq!(own, root.join("work/runs").join(run.replace('.', "-")));
        // Its process directory is the project's data directory's, not in its own.
        let process = root.join(".app/runs").join(run.replace('.', "-"));
        std::fs::create_dir_all(&process).unwrap();
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("report.md"), "r\n").unwrap();

        let held = super::super::data_lock(&data_dir).lock_owned().await;
        let d = rn.delete_run(&run, by()).await.unwrap().runs.remove(0);
        assert!(!d.deleted && d.removed.is_empty(), "{d:?}");
        assert_eq!(whats(&d.failed), ["data_dir"]);
        assert!(engine.record(&run).await.unwrap().deleting.is_some() && process.is_dir());
        drop(held);

        let d = rn.delete_run(&run, by()).await.unwrap().runs.remove(0);
        assert!(d.deleted, "{d:?}");
        assert_eq!(whats(&d.removed), ["process_dir", "record", "history"]);
        assert_eq!(whats(&d.kept), ["run_dir", "output_dir"]);
        assert!(d.kept[0].why.as_deref().unwrap().contains("deliverables"));
        assert!(own.join("report.md").is_file() && !process.exists());
    }
}
