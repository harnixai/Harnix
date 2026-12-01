//! A run's places in its project: the output directory its deliverables go to, and the process
//! directory where the runner shows what the run is doing; and starting a run.
//!
//! ```text
//! <project>/flows/<flow>-<YYYYMMDD><NN>/   the output directory (the default template): the user's
//! <project>/<dir>/                        the project's data directory (Harnix: .harnix, shared with
//!                                         its engine: settings, agents, rules, memory, its own worktrees)
//!   .gitignore                            runs/, added on the first task unless the repository ignores
//!                                         the runs directory already (the engine adds its own lines)
//!   flows/                                the project's own flows, committed with it
//!   runs/<run>/                           (the runs directory: `ProjectLayout::runs`, `runs` unless
//!                                         the host says)
//!     task.json                           the run as it stands (its worktree's branch and end
//!                                         too), rewritten after each change
//!     flow.yaml                           the definition and the parts pinned when it started
//!     stations/<station>/                 output.json (one task) or <task>.json each,
//!                                         gate-<gate>.log, context.json (a command gate's)
//! <project>/<artifacts>/                  the directory of artifacts, when the host keeps one:
//!   .gitignore                            runs/, added on a bundle's first run
//!   runs/<run>/                           a bundle's run's own directory, its output directory
//!   <bundle>/                             the bundle's data, its archives
//! ```
//!
//! A worktree run's worktree is where the host's `ProjectLayout` says (`worktree.rs`) — out of the
//! project, or in it where git ignores it: its output directory is in there; its process directory
//! is not, it is the project's. Where all of
//! these are is the engine's `ProjectLayout`: without one, nothing is projected.
//!
//! The process directory is a projection: the store is what counts, and a projection that cannot
//! be written is logged and leaves the run as it was. A run of no project has the same layout
//! under its own directory.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};

use crate::kernel::def::{Work, DEFAULT_OUTPUT_DIR};
use crate::kernel::engine::{CreateIn, Engine, Prepared};
use crate::kernel::output::{has_seq, render, OutputVars};
use crate::kernel::run::{RunRecord, TaskStatus, Workspace, WorktreeRec};
use crate::kernel::host::Outcome;
use crate::kernel::layout::ProjectLayout;
use crate::kernel::run::Actor;
use crate::kernel::FlowError;

use super::Runner;

/// The highest `${seq}` looked for.
const MAX_SEQ: u32 = 999;

/// The local date of an instant, `YYYYMMDD`: what `${date}` is.
pub(crate) fn local_date(epoch_ms: u64) -> String {
    #[cfg(unix)]
    {
        let secs = (epoch_ms / 1000) as libc::time_t;
        // SAFETY: `tm` is plain data, zeroed, and filled by `localtime_r` alone; both pointers
        // live for the call.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        if !unsafe { libc::localtime_r(&secs, &mut tm) }.is_null() {
            return format!("{:04}{:02}{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday);
        }
    }
    crate::kernel::output::date_utc(epoch_ms)
}

/// Start a run as the runner does: who may; then — for a task — the project's trust heard (its own
/// flows are the project's packs, read only while it is trusted); then, in a worktree, its
/// worktree made (`worktree.rs`); then its output directory resolved and made in the workspace;
/// then the run, and what a new run needs on disk ([`made`]). What was made for a run that is then
/// not started is taken back.
pub(crate) async fn start(rn: &Arc<Runner>, mut input: CreateIn, by: Actor) -> crate::Result<Outcome> {
    let engine = rn.engine();
    engine.may_create(&input, &by)?;
    let root = root_of(&input);
    if let Some(root) = &root {
        super::trust::hear(rn, root).await;
        // In a project a name means the project's own flow: not run until it is trusted.
        super::trust::withheld(engine.packs_for(Some(root)).as_ref(), &input.flow)?;
    }
    // A bundle's name is the flow it routes to, before anything is made for that flow.
    let named = input.flow.clone();
    input = engine.resolve_start(input)?;
    if let Some(root) = root.as_ref().filter(|_| input.flow != named) {
        super::trust::withheld(engine.packs_for(Some(root)).as_ref(), &input.flow)?;
    }
    let mut prepared = Prepared::default();
    // The bundle's settings, read once here and pinned: before anything is made, so a file that
    // does not read refuses the start with nothing to take back. The project's root, not a
    // worktree's copy: what the project says now, committed or not, is what this run goes by.
    {
        let packs = engine.packs_for(root.as_deref());
        if let Some(bundle) = packs.flow(&input.flow).and_then(|(d, _)| d.bundle) {
            prepared.settings = crate::bundle::read_settings(packs.as_ref(), &bundle, root.as_deref().map(Path::new), engine.project_dir())
                .map_err(crate::kernel::FlowError::Invalid)?;
        }
    }
    if let Some(root) = &root {
        let def = engine.packs_for(Some(root)).flow(&input.flow).map(|(d, _)| d);
        let workspace = Workspace::chosen(input.workspace, def.as_ref().and_then(|d| d.workspace), Some(root));
        input.workspace = Some(workspace);
        if workspace == Workspace::Worktree && def.is_some() {
            let (id, w) = super::worktree::make(engine, root, &input.flow, None, None).await?;
            prepared = Prepared { base_commit: Some(w.base.clone()), id: Some(id), worktree: Some(w), ..prepared };
        } else if workspace.in_project() {
            // Where the run works is the project itself: what its `HEAD` is now.
            let dir = std::path::PathBuf::from(root);
            prepared.base_commit = tokio::task::spawn_blocking(move || super::git::head(&dir)).await.ok().flatten();
        }
    }
    let claimed = match prepare(engine, &mut input, prepared.worktree.as_ref()) {
        Ok(c) => c,
        Err(e) => {
            if let (Some(root), Some(w)) = (&root, &prepared.worktree) {
                super::worktree::unmake(engine, root, w).await;
            }
            return Err(e);
        }
    };
    let r = engine.create_prepared(input, by, prepared.clone()).await;
    match &r {
        Ok(o) => {
            if let Some(run) = o.value.get("run").and_then(Value::as_str) {
                made(engine, run).await;
            }
        }
        Err(_) => {
            if let Some(dir) = claimed {
                let _ = std::fs::remove_dir(dir);
            }
            if let (Some(root), Some(w)) = (&root, &prepared.worktree) {
                super::worktree::unmake(engine, root, w).await;
            }
        }
    }
    r
}

/// A start's project, as the run will hold it: trimmed, without trailing `/`s; none for none.
fn root_of(input: &CreateIn) -> Option<String> {
    input
        .project_root
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(|r| crate::kernel::run::trim_root(r).to_string())
}

/// A start's output directory resolved and made, in place in `input`: the start's own template,
/// else its flow's, else the default; rendered against the flow, the date, the title and the
/// inputs. A task's is made in its project now (`${seq}` claimed there) — in a worktree run, at
/// the same place in its worktree — and is an absolute path; a run of no project's is left
/// relative, for the kernel to put under the run's own directory ([`made`] makes it). Returns the
/// directory made, to be taken back if the run is not.
///
/// A flow the packs do not have is the kernel's to refuse.
pub(crate) fn prepare(engine: &Engine, input: &mut CreateIn, worktree: Option<&WorktreeRec>) -> crate::Result<Option<PathBuf>> {
    let Some((def, _)) = engine.packs_for(input.project_root.as_deref()).flow(&input.flow) else {
        return Ok(None);
    };
    // A bundle's flow works in the run's own directory, known once the run has its id (the kernel
    // sets it).
    if def.bundle.is_some() && engine.layout().is_some_and(|l| l.artifacts.is_some()) {
        return Ok(None);
    }
    let template = input
        .output_dir
        .clone()
        .filter(|d| !d.trim().is_empty())
        .or_else(|| def.output_dir.clone())
        .unwrap_or_else(|| DEFAULT_OUTPUT_DIR.to_string());
    let inputs = def.apply_inputs(&input.inputs).unwrap_or_else(|_| input.inputs.clone());
    let date = local_date(engine.clock().now_ms());
    let vars = OutputVars {
        flow: &def.name,
        date: &date,
        title: input.title.as_deref().unwrap_or_default(),
        inputs: &inputs,
    };
    let root = root_of(input);
    let workspace = Workspace::chosen(input.workspace, def.workspace, root.as_deref());
    match (workspace.in_project(), root) {
        (true, Some(root)) => {
            // In a worktree: the same place relative to the project, in the worktree.
            let (base, template) = match worktree {
                Some(w) => (w.dir(), relative_in(Path::new(&root), &template).map_err(FlowError::Invalid)?),
                None => (PathBuf::from(&root), template),
            };
            let (dir, made) = claim(&base, &template, &vars).map_err(FlowError::Invalid)?;
            input.output_dir = Some(dir.to_string_lossy().into_owned());
            Ok(made)
        }
        _ => {
            if Path::new(&template).is_absolute() {
                return Err(FlowError::Invalid(format!(
                    "output_dir {template:?}: a run that works in a directory of its own takes a relative one"
                )));
            }
            // A directory of the run's own is new: nothing is numbered in it yet.
            let rel = render(&template, &vars, has_seq(&template).then_some(1))
                .map_err(|m| FlowError::Invalid(format!("output_dir: {m}")))?;
            input.output_dir = Some(rel);
            Ok(None)
        }
    }
}

/// After a run was made: its output directory where it does not exist yet (a run of no project's,
/// a bundle's run's own directory of artifacts), and the project's `.gitignore` lines
/// ([`ensure_gitignore`]). Neither failing undoes the run. A directory still relative is one the
/// run has no place for (no project, and the engine keeps no directories of runs' own): it is not
/// made, since made here it would land wherever this process happens to be working.
pub(crate) async fn made(engine: &Engine, run: &str) {
    let Ok(rec) = engine.record(run).await else { return };
    if let Some(dir) = rec.output_dir.as_deref().filter(|d| Path::new(d).is_absolute()) {
        if let Err(e) = std::fs::create_dir_all(dir) {
            tracing::warn!(run, dir, error = %e, "the run's output directory not made");
        }
    }
    if let (Some(root), Some(layout)) = (&rec.project_root, engine.layout()) {
        // A bundle's run works in its own directory of artifacts: the directory of artifacts is
        // made then, not for every run.
        let own_dir = engine.workspace_for(&rec).and_then(|b| layout.run_dir(&b, &rec.id));
        let own = own_dir.is_some_and(|d| rec.output_dir.as_deref().map(Path::new) == Some(d.as_path()));
        if let Err(e) = ensure_gitignore(Path::new(root), layout, own) {
            tracing::warn!(run, root, error = %e, "the project's .gitignore lines not written");
        }
    }
}

/// The output directory under `base` for `template`, made: `${seq}` one more than the highest
/// already there, claimed by making it (a start at the same moment takes the next). It must stay
/// inside `base`, links followed. An absolute template is taken as a path in `base`. Returns the
/// directory, and it again when this made it.
pub(crate) fn claim(base: &Path, template: &str, vars: &OutputVars) -> Result<(PathBuf, Option<PathBuf>), String> {
    let template = relative_in(base, template)?;
    let real_base = base
        .canonicalize()
        .map_err(|e| format!("the project {} cannot be read: {e}", base.display()))?;
    let at = |seq: Option<u32>| -> Result<PathBuf, String> {
        let rel = render(&template, vars, seq).map_err(|m| format!("output_dir: {m}"))?;
        let dir = base.join(rel);
        inside(&real_base, &dir)?;
        Ok(dir)
    };
    if !has_seq(&template) {
        let dir = at(None)?;
        let existed = dir.exists();
        std::fs::create_dir_all(&dir).map_err(|e| format!("output_dir {}: {e}", dir.display()))?;
        inside(&real_base, &dir)?;
        return Ok((dir.clone(), (!existed).then_some(dir)));
    }
    let mut seq = highest(&at)? + 1;
    while seq <= MAX_SEQ {
        let dir = at(Some(seq))?;
        if let Some(parent) = dir.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("output_dir {}: {e}", parent.display()))?;
        }
        match std::fs::create_dir(&dir) {
            Ok(()) => {
                if let Err(m) = inside(&real_base, &dir) {
                    let _ = std::fs::remove_dir(&dir);
                    return Err(m);
                }
                return Ok((dir.clone(), Some(dir)));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => seq += 1,
            Err(e) => return Err(format!("output_dir {}: {e}", dir.display())),
        }
    }
    Err(format!("output_dir {template:?}: every number up to {MAX_SEQ} is taken"))
}

/// The highest `${seq}` already there: every number to 99 looked at, and on from there while they
/// are taken.
fn highest(at: &impl Fn(Option<u32>) -> Result<PathBuf, String>) -> Result<u32, String> {
    let mut top = 0;
    for n in 1..=MAX_SEQ {
        let taken = at(Some(n))?.exists();
        if taken {
            top = n;
        } else if n > 99 {
            break;
        }
    }
    Ok(top)
}

/// A template as a path relative to `base`: an absolute one must be in it.
fn relative_in(base: &Path, template: &str) -> Result<String, String> {
    if !Path::new(template).is_absolute() {
        return Ok(template.to_string());
    }
    let norm = crate::kernel::parts::normalize(template, None);
    let root = crate::kernel::parts::normalize(&base.to_string_lossy(), None);
    match norm.strip_prefix(&format!("{}/", root.trim_end_matches('/'))) {
        Some(rel) if !rel.is_empty() => Ok(rel.to_string()),
        _ => Err(format!("output_dir {template:?} is not inside the project {}", base.display())),
    }
}

/// That `dir` is inside `real_base` (canonical), as far as it exists: its nearest existing ancestor,
/// links followed, is `real_base` or under it.
fn inside(real_base: &Path, dir: &Path) -> Result<(), String> {
    let mut at = Some(dir);
    while let Some(p) = at {
        if let Ok(real) = p.canonicalize() {
            return if real.starts_with(real_base) {
                Ok(())
            } else {
                Err(format!("output_dir {} leads outside the project", dir.display()))
            };
        }
        at = p.parent();
    }
    Err(format!("output_dir {} leads outside the project", dir.display()))
}

/// Keep the runner's process directories out of the project's repository: they are not the
/// project's. The project's own flows (`flows/`) are, to commit; the rest of the data directory is
/// whoever shares it's, who keeps their own lines.
///
/// Nothing is written when the repository's rules ignore the runs directory already (it is under
/// the engine's `state/`, say; `git check-ignore`). Otherwise `<project>/<dir>/.gitignore` gets the
/// runs directory's line (`runs/` by default), written when there is none, added to one that is
/// there, the rest of it untouched. A data directory that is a link, or leads out of the project,
/// is not written in, nor a `.gitignore` that is a link (a cloned repository may point either
/// anywhere): the file is opened without following links.
///
/// `own`: the run has its own directory in the directory of artifacts (a bundle's): its `runs/`
/// is ignored too, in `<artifacts>/.gitignore` — the bundle's data beside it is the project's to
/// commit or not. With the process directories there ([`ProjectLayout::process_in_artifacts`])
/// that line is the only one, for every run, and the data directory is not written in.
pub(crate) fn ensure_gitignore(project: &Path, layout: &ProjectLayout, own: bool) -> std::io::Result<()> {
    if layout.artifacts.is_some() && (own || layout.process_in_artifacts) {
        ignore_own_dirs(project, layout)?;
        if layout.process_in_artifacts {
            return Ok(());
        }
    }
    let dir = layout.data_dir(project);
    std::fs::create_dir_all(&dir)?;
    let own_dir = dir.symlink_metadata().is_ok_and(|m| m.is_dir());
    let inside = match (dir.canonicalize(), project.canonicalize()) {
        (Ok(d), Ok(p)) => d.starts_with(p),
        _ => false,
    };
    if !own_dir || !inside {
        return Err(std::io::Error::other(format!(
            "{} is a link or leads out of the project: left alone",
            dir.display()
        )));
    }
    // Relative to the project: git says nothing of an absolute path spelled other than it knows
    // the repository's (a link on the way, `/var` and `/private/var`).
    if super::git::ignored(project, &runs_rel(layout)) == Some(true) {
        return Ok(());
    }
    append_line(&dir.join(".gitignore"), &format!("{}/", layout.runs))
}

/// What the library writes in `project` that its repository must not take in, each relative to the
/// project with whether git ignores it there (`None`: not a repository, or git could not say): the
/// runs' process directories (`<dir>/<runs>/`, or `<artifacts>/runs/` where the host puts them
/// there), and the bundles' runs' own directories (`<artifacts>/runs/`) when there is a directory of
/// artifacts. A host's checkup tells a person about one that is not ignored — a task writes the
/// line on its first start ([`ensure_gitignore`]), so one missing after that was taken out.
pub fn ignored_places(project: &Path, layout: &ProjectLayout) -> Vec<(String, Option<bool>)> {
    let mut places = vec![];
    if !layout.process_in_artifacts || layout.artifacts.is_none() {
        places.push(runs_rel(layout));
    }
    if let Some(a) = &layout.artifacts {
        places.push(format!("{}/{}/", a.trim_end_matches('/'), crate::kernel::layout::ARTIFACT_RUNS));
    }
    places.into_iter().map(|rel| {
        let ignored = super::git::ignored(project, &rel);
        (rel, ignored)
    }).collect()
}

/// The process directories' place, relative to the project: `<dir>/<runs>/`.
pub(crate) fn runs_rel(layout: &ProjectLayout) -> String {
    format!("{}/{}/", layout.dir.trim_end_matches('/'), layout.runs)
}

/// `<artifacts>/runs/` ignored by `<project>/<artifacts>/.gitignore`, unless the repository's rules
/// ignore it already; the directory of artifacts made for it.
fn ignore_own_dirs(project: &Path, layout: &ProjectLayout) -> std::io::Result<()> {
    let Some(a) = &layout.artifacts else { return Ok(()) };
    let rel = format!("{}/{}/", a.trim_end_matches('/'), crate::kernel::layout::ARTIFACT_RUNS);
    if super::git::ignored(project, &rel) == Some(true) {
        return Ok(());
    }
    let dir = project.join(a);
    std::fs::create_dir_all(&dir)?;
    append_line(&dir.join(".gitignore"), &format!("{}/", crate::kernel::layout::ARTIFACT_RUNS))
}

/// `line` at the end of the file at `path` unless one of its lines is it already; the file made
/// when there is none. Never through a link.
fn append_line(path: &Path, line: &str) -> std::io::Result<()> {
    use std::io::{Read, Write};
    if path.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(std::io::Error::other(format!("{} is a link: left alone", path.display())));
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true).append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW);
    let mut file = options.open(path)?;
    let mut had = String::new();
    file.read_to_string(&mut had)?;
    if had.lines().map(str::trim).any(|l| l == line) {
        return Ok(());
    }
    let mut added = String::new();
    if !had.is_empty() && !had.ends_with('\n') {
        added.push('\n');
    }
    added.push_str(line);
    added.push('\n');
    file.write_all(added.as_bytes())
}

/// Where the runner shows what a run is doing: `<project>/<dir>/<runs>/<run>/` — the project's
/// own, a worktree's run's too — or the same under a run of no project's own directory
/// (`_run/` in the run's own directory of artifacts when the host puts it there).
pub(crate) fn process_dir(engine: &Engine, rec: &RunRecord) -> Option<PathBuf> {
    let base = match &rec.project_root {
        Some(root) => PathBuf::from(root),
        None => engine.workspace(&rec.id)?,
    };
    Some(engine.layout()?.process_dir(&base, &rec.id))
}

/// What a run's sessions must not write with their file tools: its process directory (the
/// projection; `_run/` in its own directory when the host puts it there) and its bundle's data
/// directory (written by the bundle's commands and the archive alone) — but the places runs work
/// in, which a data directory named as its bundle holds (`xforge/runs/`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct KeptFromWrites {
    /// Absolute, sorted.
    pub dirs: Vec<PathBuf>,
    /// Inside one of `dirs`, still the run's to write: the artifacts' `runs/`, the run's own
    /// directory. A directory of `dirs` inside one of these is kept all the same (`_run/`).
    pub except: Vec<PathBuf>,
}

impl KeptFromWrites {
    pub(crate) fn is_empty(&self) -> bool {
        self.dirs.is_empty()
    }

    /// The same as deny rules can say it, for the host (a deny beats any allow): each directory
    /// as it is, but one that holds a place a run writes in is named by what it holds now and its
    /// `archive/`, those places left out.
    pub(crate) fn for_host(&self) -> Vec<PathBuf> {
        let mut out = vec![];
        for d in &self.dirs {
            if !self.except.iter().any(|e| e.starts_with(d) && e != d) {
                out.push(d.clone());
                continue;
            }
            let mut held: Vec<PathBuf> = std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect();
            held.push(d.join("archive"));
            out.extend(held.into_iter().filter(|p| !self.except.iter().any(|e| e.starts_with(p) || p.starts_with(e))));
        }
        out.sort();
        out.dedup();
        out
    }

    /// As strings, for judging a call's paths.
    pub(crate) fn as_strings(&self) -> (Vec<String>, Vec<String>) {
        let s = |v: &[PathBuf]| v.iter().filter_map(|p| p.to_str().map(String::from)).collect();
        (s(&self.dirs), s(&self.except))
    }
}

/// What `rec`'s sessions are kept from writing ([`KeptFromWrites`]).
pub(crate) fn kept_from_writes(engine: &Engine, rec: &RunRecord) -> KeptFromWrites {
    let mut dirs: Vec<PathBuf> = process_dir(engine, rec).into_iter().collect();
    if engine.layout().is_some_and(|l| l.process_in_artifacts) {
        dirs.extend(rec.output_dir.as_deref().map(|d| Path::new(d).join(crate::kernel::layout::PROCESS_DIR)));
    }
    dirs.extend(rec.data_dir.as_deref().map(PathBuf::from));
    dirs.sort();
    dirs.dedup();
    let mut except: Vec<PathBuf> = rec.output_dir.as_deref().map(PathBuf::from).into_iter().collect();
    if let (Some(l), Some(base)) = (engine.layout(), engine.workspace_for(rec)) {
        except.extend(l.artifacts_dir(&base).map(|a| a.join(crate::kernel::layout::ARTIFACT_RUNS)));
    }
    except.sort();
    except.dedup();
    KeptFromWrites { dirs, except }
}

/// A station's directory in the process directory.
pub(crate) fn station_dir(engine: &Engine, rec: &RunRecord, station: &str) -> Option<PathBuf> {
    Some(process_dir(engine, rec)?.join("stations").join(file_name(station)))
}

/// A name as one file name: what a path cannot hold made `-`, never `.` or `..`.
pub(crate) fn file_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '-' })
        .collect();
    if s.is_empty() || s.chars().all(|c| c == '.') {
        "-".repeat(s.len().max(1))
    } else {
        s
    }
}

/// Write the run's projection into its process directory, after a change. A failure is logged.
/// What archiving the run just made, for the ledger (`Engine::note_archive`).
pub(crate) fn project_run(engine: &Engine, rec: &RunRecord) -> Option<crate::kernel::run::ArchiveRef> {
    let dir = process_dir(engine, rec)?;
    if let Err(e) = write_projection(&dir, rec) {
        tracing::warn!(run = rec.id, dir = %dir.display(), error = %e, "the run's process directory not written");
    }
    super::archive::archive(engine, rec, &dir)
}

/// A project can come from a clone that planted a link where the host writes: the directories the
/// run's own (`<run>`, `runs`, the host's data directory) and the files in them are written only
/// where they are not links.
fn refuse_links(dir: &Path) -> std::io::Result<()> {
    for d in dir.ancestors().take(3) {
        if std::fs::symlink_metadata(d).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("{} is a symbolic link: the run is not projected through it", d.display()),
            ));
        }
    }
    Ok(())
}

fn write_projection(dir: &Path, rec: &RunRecord) -> std::io::Result<()> {
    refuse_links(dir)?;
    std::fs::create_dir_all(dir)?;
    refuse_links(dir)?;
    write_if_changed(&dir.join("task.json"), &pretty(&task_json(rec)))?;
    let pinned = dir.join("flow.yaml");
    if !pinned.exists() && !is_link(&pinned) {
        std::fs::write(&pinned, flow_yaml(rec))?;
    }
    for s in &rec.def.stations {
        let Some(r) = rec.stations.get(&s.id) else { continue };
        let one = matches!(s.work(), Work::One(_));
        for t in &r.tasks {
            let (TaskStatus::Submitted, Some(output)) = (t.status, &t.output) else { continue };
            let sdir = dir.join("stations").join(file_name(&s.id));
            if is_link(&dir.join("stations")) || is_link(&sdir) {
                return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, format!("{} is a symbolic link", sdir.display())));
            }
            std::fs::create_dir_all(&sdir)?;
            let name = if one { "output.json".to_string() } else { format!("{}.json", file_name(&t.id)) };
            write_if_changed(&sdir.join(name), &pretty(output))?;
        }
    }
    Ok(())
}

/// What `task.json` holds: the run as a person or a tool reading the project would want it.
fn task_json(rec: &RunRecord) -> Value {
    let stations: Vec<Value> = rec
        .def
        .stations
        .iter()
        .filter_map(|s| {
            let r = rec.stations.get(&s.id)?;
            Some(json!({
                "id": s.id,
                "title": s.title,
                "status": r.status,
                "round": r.round,
                "tasks": r.tasks.iter().map(|t| json!({
                    "id": t.id, "status": t.status, "attempt": t.attempt, "error": t.error,
                })).collect::<Vec<_>>(),
                "checks": r.checks.iter().filter(|c| c.round == r.round).map(|c| json!({
                    "kind": c.kind, "label": c.label, "status": c.status, "detail": c.detail,
                })).collect::<Vec<_>>(),
                "usage": r.usage(),
            }))
        })
        .collect();
    json!({
        "run": rec.id,
        "flow": rec.flow,
        "title": rec.title,
        "subject": rec.subject,
        "inputs": rec.inputs,
        "trigger": rec.trigger,
        "status": rec.status,
        "phase": rec.phase(),
        "created_at": rec.created_at,
        "finished_at": rec.finished_at,
        "project_root": rec.project_root,
        "workspace": rec.workspace,
        "output_dir": rec.output_dir,
        "worktree": rec.worktree,
        "stations": stations,
        "usage": rec.usage(),
    })
}

/// What `flow.yaml` holds: the definition the run started from, with its digest and the policies
/// and gates pinned with it.
fn flow_yaml(rec: &RunRecord) -> String {
    let doc = json!({
        "run": rec.id,
        "digest": rec.def_digest,
        "definition": rec.def,
        "parts": rec.parts,
    });
    serde_yaml::to_string(&doc).unwrap_or_default()
}

fn pretty(v: &Value) -> String {
    let mut s = serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string());
    s.push('\n');
    s
}

/// A file written only when what it holds would change.
fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

fn write_if_changed(path: &Path, text: &str) -> std::io::Result<()> {
    if is_link(path) {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, format!("{} is a symbolic link", path.display())));
    }
    if std::fs::read_to_string(path).is_ok_and(|had| had == text) {
        return Ok(());
    }
    std::fs::write(path, text)
}

/// Put a station's deliverables' skeletons (its bundle's `templates/`) into the run's directory,
/// each where no file is yet: a rework keeps what was written. A skeleton without the mark gets it
/// at the top, so a station is not met while one is left as it was.
pub(crate) fn place_templates(rec: &RunRecord, packs: &dyn crate::kernel::host::Packs, station: &str) {
    let (Some(bundle), Some(dir)) = (&rec.def.bundle, &rec.output_dir) else { return };
    let Some(st) = rec.def.stations.iter().find(|s| s.id == station) else { return };
    for d in &st.deliverables {
        let Some(t) = &d.template else { continue };
        let dest = Path::new(dir).join(&d.path);
        if dest.exists() {
            continue;
        }
        let Some(text) = packs.bundle_file(bundle, &format!("templates/{t}")) else {
            tracing::warn!(run = rec.id, template = t, "the deliverable's template is not in the bundle");
            continue;
        };
        let text = if text.contains(crate::bundle::TEMPLATE_MARK) { text } else { format!("{}\n{text}", crate::bundle::TEMPLATE_MARK) };
        let made = dest.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&dest, text));
        if let Err(e) = made {
            tracing::warn!(run = rec.id, path = %dest.display(), error = %e, "the deliverable's template not put in place");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::ScriptedHost;
    use crate::ProjectLayout;

    fn layout(data: &Path) -> ProjectLayout {
        ProjectLayout::new(".harnix", data.join("worktrees"), "harnix/flow")
    }

    /// The host is told what the run keeps from its sessions' writes as deny rules can say it: a
    /// data directory that holds the runs by what it holds, the runs left out.
    #[test]
    fn a_data_directory_holding_the_runs_is_named_to_the_host_by_what_it_holds() {
        let d = tempfile::tempdir().unwrap();
        let x = d.path().join("xforge");
        for sub in ["runs/r-1", "specs"] {
            std::fs::create_dir_all(x.join(sub)).unwrap();
        }
        std::fs::write(x.join(".gitignore"), "runs/\n").unwrap();
        let process = d.path().join(".harnix/runs/r-1");
        let kept = KeptFromWrites { dirs: vec![process.clone(), x.clone()], except: vec![x.join("runs"), x.join("runs/r-1")] };
        assert_eq!(kept.for_host(), [process.clone(), x.join(".gitignore"), x.join("archive"), x.join("specs")]);
        let apart = KeptFromWrites { dirs: vec![process.clone(), d.path().join("harnix/dev")], except: vec![d.path().join("harnix/runs")] };
        assert_eq!(apart.for_host(), apart.dirs);
    }

    fn vars<'a>(inputs: &'a Value) -> OutputVars<'a> {
        OutputVars { flow: "review", date: "20261116", title: "", inputs }
    }

    #[test]
    fn a_link_planted_where_the_host_writes_is_not_written_through() {
        let p = tempfile::tempdir().unwrap();
        let victim = p.path().join("victim.txt");
        std::fs::write(&victim, "mine").unwrap();
        let runs = p.path().join(".harnix/runs");
        std::fs::create_dir_all(&runs).unwrap();
        // The run's directory is a link elsewhere.
        std::os::unix::fs::symlink(p.path(), runs.join("r-1")).unwrap();
        assert!(refuse_links(&runs.join("r-1")).is_err());
        // A file in it is a link to a file of the user's.
        let dir = runs.join("r-2");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(refuse_links(&dir).is_ok());
        std::os::unix::fs::symlink(&victim, dir.join("task.json")).unwrap();
        assert!(write_if_changed(&dir.join("task.json"), "{}").is_err());
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "mine");
    }

    #[test]
    fn seq_is_one_more_than_the_highest_already_there() {
        let p = tempfile::tempdir().unwrap();
        let none = json!({});
        let (a, made) = claim(p.path(), DEFAULT_OUTPUT_DIR, &vars(&none)).unwrap();
        assert_eq!(a, p.path().join("flows/review-2026111601"));
        assert_eq!(made.as_deref(), Some(a.as_path()));
        assert!(a.is_dir());
        let (b, _) = claim(p.path(), DEFAULT_OUTPUT_DIR, &vars(&none)).unwrap();
        assert_eq!(b, p.path().join("flows/review-2026111602"));
        // The highest counts, not the first gap.
        std::fs::create_dir_all(p.path().join("flows/review-2026111607")).unwrap();
        let (c, _) = claim(p.path(), DEFAULT_OUTPUT_DIR, &vars(&none)).unwrap();
        assert_eq!(c, p.path().join("flows/review-2026111608"));
        // Another flow, another day: numbered on its own.
        let other = OutputVars { flow: "other", ..vars(&none) };
        assert!(claim(p.path(), DEFAULT_OUTPUT_DIR, &other).unwrap().0.ends_with("flows/other-2026111601"));
    }

    #[test]
    fn a_directory_without_a_number_is_taken_as_it_is() {
        let p = tempfile::tempdir().unwrap();
        let inputs = json!({"mode": "auto"});
        let (a, made) = claim(p.path(), "out/${inputs.mode}", &vars(&inputs)).unwrap();
        assert_eq!((a.clone(), made.is_some()), (p.path().join("out/auto"), true));
        let (b, made) = claim(p.path(), "out/${inputs.mode}", &vars(&inputs)).unwrap();
        assert_eq!((b, made), (a, None), "there already: not made again, not taken back");
        // An absolute path inside the project is a path in it.
        let abs = format!("{}/abs/${{date}}", p.path().display());
        assert_eq!(claim(p.path(), &abs, &vars(&inputs)).unwrap().0, p.path().join("abs/20261116"));
    }

    #[test]
    fn nothing_leads_outside_the_project() {
        let p = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let none = json!({"x": "../.."});
        for t in ["../x", "a/../../x", "/etc/out", "out/${inputs.x}/../../.."] {
            assert!(claim(p.path(), t, &vars(&none)).is_err(), "{t}");
        }
        // A value with `..` stays one name inside.
        assert!(claim(p.path(), "out/${inputs.x}", &vars(&none)).unwrap().0.starts_with(p.path()));
        // A link out of the project is not followed out.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.path(), p.path().join("link")).unwrap();
            let e = claim(p.path(), "link/${date}${seq}", &vars(&none)).unwrap_err();
            assert!(e.contains("outside the project"), "{e}");
            assert!(std::fs::read_dir(outside.path()).unwrap().next().is_none(), "nothing made out there");
        }
    }

    #[test]
    fn the_gitignore_is_written_once_and_never_clobbered() {
        let p = tempfile::tempdir().unwrap();
        let layout = layout(p.path());
        ensure_gitignore(p.path(), &layout, false).unwrap();
        let file = p.path().join(".harnix/.gitignore");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "runs/\n");
        ensure_gitignore(p.path(), &layout, false).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "runs/\n");
        std::fs::write(&file, "# mine\nsettings.local.json").unwrap();
        ensure_gitignore(p.path(), &layout, false).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# mine\nsettings.local.json\nruns/\n");
    }

    #[cfg(unix)]
    #[test]
    fn a_gitignore_or_data_directory_that_is_a_link_is_left_alone() {
        let p = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let theirs = elsewhere.path().join("theirs");
        std::fs::write(&theirs, "# not the project's\n").unwrap();
        std::fs::create_dir_all(p.path().join(".harnix")).unwrap();
        std::os::unix::fs::symlink(&theirs, p.path().join(".harnix/.gitignore")).unwrap();
        assert!(ensure_gitignore(p.path(), &layout(p.path()), false).is_err());
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "# not the project's\n");
        assert!(p.path().join(".harnix/.gitignore").symlink_metadata().unwrap().file_type().is_symlink());
        // A data directory that is a link, out of the project or not, is not written in.
        let q = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), q.path().join(".harnix")).unwrap();
        assert!(ensure_gitignore(q.path(), &layout(q.path()), false).is_err());
        assert!(!elsewhere.path().join(".gitignore").exists());
    }

    #[test]
    fn the_places_a_repository_must_ignore_are_asked_of_git() {
        if !crate::runner::git::tests::have_git() {
            return;
        }
        let r = crate::runner::git::tests::repo();
        let p = r.path();
        let l = layout(p).with_artifacts_dir("out");
        assert_eq!(ignored_places(p, &l), [(".harnix/runs/".to_string(), Some(false)), ("out/runs/".to_string(), Some(false))]);
        ensure_gitignore(p, &l, true).unwrap();
        assert_eq!(ignored_places(p, &l), [(".harnix/runs/".to_string(), Some(true)), ("out/runs/".to_string(), Some(true))]);
        let all_there = l.with_process_in_artifacts(true);
        assert_eq!(ignored_places(p, &all_there), [("out/runs/".to_string(), Some(true))]);
        let plain = tempfile::tempdir().unwrap();
        assert_eq!(ignored_places(plain.path(), &layout(plain.path())), [(".harnix/runs/".to_string(), None)], "not a repository");
    }

    #[test]
    fn a_runs_directory_the_repository_ignores_already_adds_no_line() {
        if !crate::runner::git::tests::have_git() {
            return;
        }
        let r = crate::runner::git::tests::repo();
        let p = r.path();
        // As Agix keeps it: the engine's `.gitignore` names its `state/`, and the host's runs are in it.
        std::fs::create_dir_all(p.join(".codix")).unwrap();
        std::fs::write(p.join(".codix/.gitignore"), "state/\nsettings.local.json\n").unwrap();
        let codix = ProjectLayout::new(".codix", p.join(".wkts"), "codix/flow").with_runs_dir("state/codix/runs");
        ensure_gitignore(p, &codix, false).unwrap();
        assert_eq!(std::fs::read_to_string(p.join(".codix/.gitignore")).unwrap(), "state/\nsettings.local.json\n");
        // Ignored by the repository's own rules: the same.
        std::fs::write(p.join(".gitignore"), ".harnix/runs/\n").unwrap();
        ensure_gitignore(p, &layout(p), false).unwrap();
        assert!(!p.join(".harnix/.gitignore").exists());
        // Not ignored: the line it needs, its own path, the rest of the file untouched.
        std::fs::write(p.join(".codix/.gitignore"), "settings.local.json").unwrap();
        ensure_gitignore(p, &codix, false).unwrap();
        assert_eq!(std::fs::read_to_string(p.join(".codix/.gitignore")).unwrap(), "settings.local.json\nstate/codix/runs/\n");
        let o = std::process::Command::new("git").arg("-C").arg(p).args(["check-ignore", "-q", ".codix/state/codix/runs/x/task.json"]).status().unwrap();
        assert!(o.success(), "the line written keeps the runs out");
        ensure_gitignore(p, &codix, false).unwrap();
        assert_eq!(std::fs::read_to_string(p.join(".codix/.gitignore")).unwrap(), "settings.local.json\nstate/codix/runs/\n");
    }

    /// The project's own flows are where the packs read them: in its data directory, shared with
    /// whoever else uses it; its worktrees are where the host says, on branches of its own.
    #[test]
    fn the_projects_flows_are_in_the_directory_it_shares() {
        let root = Path::new("/p");
        let layout = layout(Path::new("/state/ext/flow/data"));
        assert_eq!(crate::packs::project_pack_dir(root, &layout), Path::new("/p/.harnix/flows"));
        assert_eq!(layout.worktree_dir("f-1"), Path::new("/state/ext/flow/data/worktrees/f-1"));
        assert_eq!(layout.worktree_branch("f-1"), "harnix/flow/f-1");
    }

    #[tokio::test]
    async fn a_task_starts_with_its_output_directory_and_its_process_directory_follows_each_change() {
        use crate::{CreateIn, ManualClock, MemPacks, MemStore};
        let project = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let packs = MemPacks::new().flow(
            "{name: two, inputs: {area: {schema: {type: string}, default: core}}, stations: [\
             {id: one, executor: {kind: external}, output: {type: object}, exit: [{kind: output}]}, \
             {id: many, tasks: [{id: x, executor: {kind: external}}, {id: y, executor: {kind: external}}], output: {type: object}, exit: [{kind: output}]}]}",
        );
        let engine = Arc::new(
            Engine::new(Arc::new(MemStore::new()), Arc::new(packs))
                .with_clock(Arc::new(ManualClock::new(1_794_787_200_000)))
                .with_workspaces(data.path().join("workspaces"))
                // A directory of artifacts is a bundle's: a task of another flow makes nothing there.
                .with_layout(layout(data.path()).with_artifacts_dir("arts")),
        );
        let rn = Runner::for_tests(engine.clone(), ScriptedHost::new());
        let root = project.path().to_string_lossy().into_owned();
        let by = Actor::device("d");
        let started = |output_dir: Option<&str>| CreateIn {
            flow: "two".into(),
            subject: "s".into(),
            project_root: Some(root.clone()),
            output_dir: output_dir.map(String::from),
            ..Default::default()
        };
        let run = start(&rn, started(None), by.clone()).await.unwrap().value["run"].as_str().unwrap().to_string();
        let rec = engine.record(&run).await.unwrap();
        let date = local_date(1_794_787_200_000);
        let out = project.path().join(format!("flows/two-{date}01"));
        assert_eq!(rec.output_dir.as_deref(), Some(out.to_str().unwrap()));
        assert!(out.is_dir());
        assert_eq!(std::fs::read_to_string(project.path().join(".harnix/.gitignore")).unwrap(), "runs/\n");
        // The next task of the flow that day takes the next number; one of its own template, its own.
        let second = start(&rn, started(None), by.clone()).await.unwrap().value["run"].as_str().unwrap().to_string();
        assert!(engine.record(&second).await.unwrap().output_dir.unwrap().ends_with(&format!("two-{date}02")));
        let own = start(&rn, started(Some("out/${inputs.area}")), by.clone()).await.unwrap().value["run"].as_str().unwrap().to_string();
        assert_eq!(engine.record(&own).await.unwrap().output_dir, Some(format!("{root}/out/core")));
        // Outside the project: refused, nothing started, nothing made.
        for bad in ["../elsewhere", "/tmp/elsewhere"] {
            let e = start(&rn, started(Some(bad)), by.clone()).await.unwrap_err();
            assert_eq!(e.code(), "invalid", "{bad}: {e}");
        }
        assert_eq!(engine.list(Default::default()).await.unwrap().len(), 3);
        // A flow that cannot start takes back the directory it was given.
        let mut refused = started(None);
        refused.inputs = json!({"area": 1});
        assert!(start(&rn, refused, by.clone()).await.is_err());
        assert!(!project.path().join(format!("flows/two-{date}03")).exists());
        assert_eq!(std::fs::read_dir(project.path().join("flows")).unwrap().count(), 2);

        // The projection, after each change.
        let rec = engine.record(&run).await.unwrap();
        project_run(&engine, &rec);
        let dir = project.path().join(".harnix/runs").join(&run);
        let task: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("task.json")).unwrap()).unwrap();
        assert_eq!((task["flow"].as_str(), task["output_dir"].as_str()), (Some("two"), out.to_str()));
        assert_eq!(task["stations"][0]["status"], "working");
        assert_eq!(task["trigger"]["kind"], "manual");
        let pinned: Value = serde_yaml::from_str(&std::fs::read_to_string(dir.join("flow.yaml")).unwrap()).unwrap();
        assert_eq!(pinned["definition"]["name"], "two");
        assert_eq!(pinned["digest"], rec.def_digest.as_str());
        let token = engine.claim(&run, "one", "one", by.clone(), 60_000).await.unwrap().value["token"].as_str().unwrap().to_string();
        engine.submit(&run, "one", "one", &token, json!({"done": 1}), by.clone()).await.unwrap();
        for t in ["x", "y"] {
            let token = engine.claim(&run, "many", t, by.clone(), 60_000).await.unwrap().value["token"].as_str().unwrap().to_string();
            engine.submit(&run, "many", t, &token, json!({"task": t}), by.clone()).await.unwrap();
        }
        let rec = engine.record(&run).await.unwrap();
        project_run(&engine, &rec);
        let read = |p: &str| serde_json::from_str::<Value>(&std::fs::read_to_string(dir.join(p)).unwrap()).unwrap();
        assert_eq!(read("stations/one/output.json"), json!({"done": 1}));
        assert_eq!(read("stations/many/x.json"), json!({"task": "x"}));
        assert_eq!(read("stations/many/y.json"), json!({"task": "y"}));
        assert_eq!(read("task.json")["status"], "finished");
        // Nothing else of the module's in the project.
        let mut top: Vec<String> = std::fs::read_dir(project.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        top.sort();
        assert_eq!(top, [".harnix", "flows", "out"]);
    }

    #[tokio::test]
    async fn a_run_of_no_project_delivers_under_its_own_directory() {
        use crate::{CreateIn, ManualClock, MemPacks, MemStore};
        let data = tempfile::tempdir().unwrap();
        let packs = MemPacks::new().flow("{name: solo, stations: [{id: a, exit: [{kind: confirm}]}]}");
        let engine = Arc::new(
            Engine::new(Arc::new(MemStore::new()), Arc::new(packs))
                .with_clock(Arc::new(ManualClock::new(1_794_787_200_000)))
                .with_workspaces(data.path().join("workspaces"))
                .with_layout(layout(data.path())),
        );
        let rn = Runner::for_tests(engine.clone(), ScriptedHost::new());
        let input = CreateIn { flow: "solo".into(), subject: "s".into(), ..Default::default() };
        let run = start(&rn, input, Actor::device("d")).await.unwrap().value["run"].as_str().unwrap().to_string();
        let rec = engine.record(&run).await.unwrap();
        let own = engine.workspace(&run).unwrap();
        let out = own.join(format!("flows/solo-{}01", local_date(1_794_787_200_000)));
        assert_eq!(rec.output_dir.as_deref(), Some(out.to_str().unwrap()));
        assert!(out.is_dir());
        project_run(&engine, &rec);
        assert!(own.join(".harnix/runs").join(&run).join("task.json").is_file());
        // Where the host says the runs go, there too.
        let elsewhere = Engine::new(Arc::new(MemStore::new()), Arc::new(MemPacks::new()))
            .with_workspaces(data.path().join("workspaces"))
            .with_layout(layout(data.path()).with_runs_dir("state/app/runs"));
        assert_eq!(process_dir(&elsewhere, &rec), Some(own.join(".harnix/state/app/runs").join(&run)));
        assert_eq!(station_dir(&elsewhere, &rec, "a"), Some(own.join(".harnix/state/app/runs").join(&run).join("stations/a")));
        let absolute = CreateIn { flow: "solo".into(), subject: "s".into(), output_dir: Some("/tmp/x".into()), ..Default::default() };
        assert_eq!(start(&rn, absolute, Actor::device("d")).await.unwrap_err().code(), "invalid");
    }

    #[test]
    fn a_local_date_is_eight_digits() {
        let d = local_date(1_794_787_200_000);
        assert_eq!(d.len(), 8);
        assert!(d.starts_with("2026111"), "{d}");
    }

    #[test]
    fn a_name_is_one_file_name() {
        assert_eq!(file_name("src/a.rs"), "src-a.rs");
        assert_eq!(file_name(".."), "--");
        assert_eq!(file_name("ok_1"), "ok_1");
    }
}
