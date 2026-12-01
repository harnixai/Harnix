//! The `git` command line, for runs that work in a worktree of their project (`workspace:
//! worktree`): whether a project can have one, making it, and the three ends of it — merged into
//! the project's current branch, kept as a branch, discarded.
//!
//! Every call is `git -C <dir> …` with prompts off and messages in English; a failure answers what
//! git said. Nothing here leaves the project's own tree half-changed: a merge that is not a
//! fast-forward is made in a worktree of its own first, and only a fast-forward to its result
//! touches the project's tree (git refuses it whole when it would overwrite local changes).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::kernel::layout::FLOWS_DIR;

/// What a project is to git: whether a worktree can be made of it, and where it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Repo {
    /// The project's place in its repository (`sub/dir`, no trailing `/`; empty at the top).
    pub prefix: String,
    /// The branch checked out; `None` on a detached `HEAD`.
    pub branch: Option<String>,
    /// The commit `HEAD` is at.
    pub head: String,
}

/// Why a project cannot have a worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NoRepo {
    /// `git` is not there to run.
    NoGit(String),
    /// The directory is in no git repository.
    NotARepository,
    /// A bare repository: no tree to work in.
    Bare,
    /// No commit yet: nothing to branch from.
    NoCommit,
}

impl NoRepo {
    /// The reason's name on the wire (`flow.workspace_info`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoGit(_) => "no_git",
            Self::NotARepository => "not_a_repository",
            Self::Bare => "bare",
            Self::NoCommit => "no_commit",
        }
    }
}

impl std::fmt::Display for NoRepo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoGit(e) => write!(f, "git cannot be run here: {e}"),
            Self::NotARepository => f.write_str("the project is not in a git repository"),
            Self::Bare => f.write_str("the project is a bare git repository"),
            Self::NoCommit => f.write_str("the project's git repository has no commit yet"),
        }
    }
}

/// How a merge went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Merged {
    /// The project's branch it went into.
    pub into: String,
    /// The commit that branch is at now.
    pub commit: String,
    /// `fast_forward`, `merge` or `up_to_date`.
    pub how: &'static str,
}

/// Why a merge did not happen. Either way the project's tree is as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MergeFailed {
    /// The two sides change the same lines: these files.
    Conflict(Vec<String>),
    /// Anything else: what git said.
    Other(String),
}

impl std::fmt::Display for MergeFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Conflict(files) => write!(f, "the merge conflicts in {}", files.join(", ")),
            Self::Other(m) => f.write_str(m),
        }
    }
}

/// What a parent git leaves in the environment that would make `git -C` act on another repository.
const INHERITED: [&str; 8] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
];

/// What every call is given before its own arguments: settings of the repository's config that
/// name a program git would start, turned off. These calls do not go through the host's `Exec`
/// (`docs/embed.en.md` §2, "Processes"), so nothing the project configures may run under them.
const QUIET: [&str; 12] = [
    // A pager configured to be some program is a program, though nothing here has a terminal.
    "-c", "core.pager=cat",
    // `core.fsmonitor` names a program git starts for any command that looks at the tree.
    "-c", "core.fsmonitor=false",
    // A clone's `pre-commit` is not for the host's own commits and merges.
    "-c", "core.hooksPath=/dev/null",
    // Signing a commit, or checking a merged one's signature, starts `gpg.program`.
    "-c", "commit.gpgsign=false",
    "-c", "merge.verifySignatures=false",
    "-c", "tag.gpgsign=false",
];

/// What every call starts from: `git --no-pager <QUIET>`, with what a parent git left in the
/// environment taken out. [`git`] adds the repository's own drivers, turned off, and `-C <dir>`.
fn base() -> Command {
    let mut c = Command::new("git");
    c.arg("--no-pager").args(QUIET);
    // Started from a git hook or an editor, this process may have been given a repository by the
    // environment; `-C` must be the one that names it.
    for k in INHERITED {
        c.env_remove(k);
    }
    c.env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C").env("LANG", "C");
    c
}

fn git(dir: &Path) -> Command {
    let mut c = base();
    c.args(own_drivers(dir)).arg("-C").arg(dir);
    c
}

/// The drivers the repository's own config defines, each turned off: a filter
/// (`filter.<name>.clean`, `smudge`, `process`), which `.gitattributes` picks for `git add` and
/// checkouts to run, and a merge driver (`merge.<name>.driver`), which it picks for a file both
/// sides changed — that one becomes `false`, so such a file is a conflict, which stops the merge.
/// The user's and the system's config are left as they are — a filter there (Git LFS) is how the
/// user's files are stored, and no checkout brings one in.
fn own_drivers(dir: &Path) -> Vec<String> {
    let mut c = base();
    c.arg("-C").arg(dir).args([
        "config",
        "--local",
        "--name-only",
        "--get-regexp",
        r"^(filter\..*\.(clean|smudge|process)|merge\..*\.driver)$",
    ]);
    let Ok(o) = c.output() else { return vec![] };
    let named = |l: &str, kind: &str| l.strip_prefix(kind).and_then(|r| r.rsplit_once('.')).map(|(name, _)| name.to_string());
    let listed = String::from_utf8_lossy(&o.stdout);
    let mut filters: Vec<String> = listed.lines().filter_map(|l| named(l.trim(), "filter.")).collect();
    let mut merges: Vec<String> = listed.lines().filter_map(|l| named(l.trim(), "merge.")).collect();
    for names in [&mut filters, &mut merges] {
        names.sort();
        names.dedup();
    }
    let filters = filters
        .into_iter()
        .flat_map(|n| ["clean", "smudge", "process"].map(|k| format!("filter.{n}.{k}=")).into_iter().chain([format!("filter.{n}.required=false")]));
    let merges = merges.into_iter().map(|n| format!("merge.{n}.driver=false"));
    filters.chain(merges).flat_map(|kv| ["-c".to_string(), kv]).collect()
}

fn output(mut c: Command) -> Result<Output, String> {
    c.output().map_err(|e| format!("git cannot be run: {e}"))
}

/// What git said on failure, in a line or few.
fn said(args: &[&str], o: &Output) -> String {
    let err = String::from_utf8_lossy(&o.stderr);
    let out = String::from_utf8_lossy(&o.stdout);
    let text = if err.trim().is_empty() { out.trim() } else { err.trim() };
    let text: Vec<&str> = text.lines().take(6).collect();
    format!("git {} failed: {}", args.join(" "), text.join(" / "))
}

/// `git -C dir args…`: its output, trimmed; what it said when it fails.
fn run(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut c = git(dir);
    c.args(args);
    let o = output(c)?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
    } else {
        Err(said(args, &o))
    }
}

/// Whether `git -C dir args…` exits 0 (its output unread).
fn holds(dir: &Path, args: &[&str]) -> Result<bool, String> {
    let mut c = git(dir);
    c.args(args);
    Ok(output(c)?.status.success())
}

/// A committing command with an identity when the repository has none (`who`: the host's word for
/// what the library commits, `Flow` by default): the user's own otherwise.
fn committing(dir: &Path, who: &str) -> Command {
    let mut c = git(dir);
    let has = |key: &str| run(dir, &["config", "--get", key]).is_ok_and(|v| !v.is_empty());
    if !has("user.name") {
        c.env("GIT_AUTHOR_NAME", who).env("GIT_COMMITTER_NAME", who);
    }
    if !has("user.email") {
        let email = format!("{}@localhost", who.to_lowercase().replace(char::is_whitespace, "-"));
        c.env("GIT_AUTHOR_EMAIL", &email).env("GIT_COMMITTER_EMAIL", &email);
    }
    c
}

/// What `project` is to git, or why no worktree can be made of it.
pub(crate) fn probe(project: &Path) -> Result<Repo, NoRepo> {
    let mut c = git(project);
    c.args(["rev-parse", "--is-bare-repository", "--is-inside-work-tree", "--show-prefix"]);
    let o = c.output().map_err(|e| NoRepo::NoGit(e.to_string()))?;
    if !o.status.success() {
        return Err(NoRepo::NotARepository);
    }
    let text = String::from_utf8_lossy(&o.stdout).to_string();
    let mut lines = text.lines();
    let bare = lines.next().map(str::trim) == Some("true");
    let inside = lines.next().map(str::trim) == Some("true");
    let prefix = lines.next().unwrap_or("").trim().trim_end_matches('/').to_string();
    if bare {
        return Err(NoRepo::Bare);
    }
    if !inside {
        return Err(NoRepo::NotARepository);
    }
    let head = run(project, &["rev-parse", "--verify", "-q", "HEAD^{commit}"]).map_err(|_| NoRepo::NoCommit)?;
    let branch = run(project, &["symbolic-ref", "--short", "-q", "HEAD"]).ok().filter(|b| !b.is_empty());
    Ok(Repo { prefix, branch, head })
}

/// The commit `HEAD` is at in `dir`; `None` when `dir` is in no repository or the repository has no
/// commit.
pub(crate) fn head(dir: &Path) -> Option<String> {
    run(dir, &["rev-parse", "--verify", "-q", "HEAD^{commit}"]).ok().filter(|h| !h.is_empty())
}

/// The files of `dir`'s tree that differ from the commit `since`, as paths relative to `dir`, sorted
/// and without duplicates: what was committed since, what is staged, what is changed and not staged,
/// and what is new and not tracked (but not what git ignores). The paths under one of `exclude`
/// (names relative to `dir`) are left out.
///
/// `git diff <commit>` already folds the committed, staged and unstaged changes into one answer
/// against the working tree, so the three need no merging; the untracked files are the one thing it
/// does not know. `-z` because a name may hold any byte but NUL.
#[cfg_attr(not(feature = "script"), allow(dead_code))]
pub(crate) fn changed_since(dir: &Path, since: &str, exclude: &[String]) -> Result<Vec<String>, String> {
    let list = |args: &[&str]| -> Result<Vec<String>, String> {
        let mut c = git(dir);
        c.args(args);
        let o = output(c)?;
        if !o.status.success() {
            return Err(said(args, &o));
        }
        Ok(String::from_utf8_lossy(&o.stdout).split('\0').filter(|p| !p.is_empty()).map(String::from).collect())
    };
    if !holds(dir, &["rev-parse", "--verify", "-q", &format!("{since}^{{commit}}")])? {
        return Err(format!("{since:?} is not a commit of this repository"));
    }
    let mut all = list(&["diff", "--no-ext-diff", "--no-textconv", "--name-only", "--no-renames", "--relative", "-z", since, "--"])?;
    all.extend(list(&["ls-files", "--others", "--exclude-standard", "-z"])?);
    all.sort();
    all.dedup();
    let under = |p: &str, x: &str| {
        let x = x.trim_matches('/');
        !x.is_empty() && (p == x || p.strip_prefix(x).is_some_and(|r| r.starts_with('/')))
    };
    all.retain(|p| !exclude.iter().any(|x| under(p, x)));
    Ok(all)
}

/// Make a worktree of `project` at `path` on a new branch `branch` from the commit `head`.
pub(crate) fn add_worktree(project: &Path, path: &Path, branch: &str, head: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let p = path.to_string_lossy();
    run(project, &["worktree", "add", "-q", "-b", branch, &p, head]).map(drop)
}

/// Whether `branch` exists in `project`'s repository.
pub(crate) fn has_branch(project: &Path, branch: &str) -> Result<bool, String> {
    holds(project, &["show-ref", "--verify", "-q", &format!("refs/heads/{branch}")])
}

/// Whether git ignores `path` (absolute, or relative to `dir`; a trailing `/` says it is a
/// directory) by the rules of the repository `dir` is in. `None` when git cannot say: no git, no
/// repository, a path outside it.
pub(crate) fn ignored(dir: &Path, path: &str) -> Option<bool> {
    let mut c = git(dir);
    c.args(["check-ignore", "-q", "--", path]);
    match output(c).ok()?.status.code() {
        Some(0) => Some(true),
        Some(1) => Some(false),
        _ => None,
    }
}

/// What the worktree at `dir` holds that is not committed, committed on its branch: every change,
/// new files too, but what is in the project's data directory (`own`, `.harnix`) besides the
/// project's flows (the engine's own), and what is at `wkts` (the worktrees root's place in the
/// repository, when it is inside: other worktrees, never the run's work). Answers the new commit,
/// `None` when there was nothing to commit or no worktree any more.
pub(crate) fn snapshot(dir: &Path, own: Option<&str>, wkts: Option<&str>, message: &str, who: &str) -> Result<Option<String>, String> {
    if !dir.is_dir() {
        return Ok(None);
    }
    let mut args = vec!["add".to_string(), "-A".into(), "--".into(), ".".into()];
    args.extend(not_the_runs(dir, own, wkts)?);
    run(dir, &args.iter().map(String::as_str).collect::<Vec<_>>())?;
    if holds(dir, &["diff", "--no-ext-diff", "--no-textconv", "--cached", "--quiet"])? {
        return Ok(None);
    }
    let args = ["commit", "-q", "--no-verify", "-m", message];
    let mut c = committing(dir, who);
    c.args(args);
    let o = output(c)?;
    if !o.status.success() {
        return Err(said(&args, &o));
    }
    run(dir, &["rev-parse", "HEAD"]).map(Some)
}

/// The pathspecs that leave out of a worktree's changes what is not the run's work: the worktrees
/// root's place in the repository (`wkts`), and what is in the project's data directory (`own`)
/// besides its flows.
fn not_the_runs(dir: &Path, own: Option<&str>, wkts: Option<&str>) -> Result<Vec<String>, String> {
    let mut out = vec![];
    if let Some(wkts) = wkts.filter(|w| dir.join(w).exists()) {
        // As below: what git ignores already is not named.
        if !holds(dir, &["check-ignore", "-q", &format!("{wkts}/")])? {
            out.push(format!(":(exclude,literal){wkts}"));
        }
    }
    if let Some(own) = own {
        for entry in std::fs::read_dir(dir.join(own)).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // What git ignores already (the engine's own `.gitignore` there names its local
            // directories) is not added, and naming it in a pathspec makes `git add` fail.
            if name != FLOWS_DIR && !holds(dir, &["check-ignore", "-q", &format!("{own}/{name}")])? {
                out.push(format!(":(exclude,literal){own}/{name}"));
            }
        }
    }
    Ok(out)
}

/// Whether the worktree at `dir` holds work not committed — what [`snapshot`] would commit. A
/// worktree no longer there holds none.
pub(crate) fn dirty(dir: &Path, own: Option<&str>, wkts: Option<&str>) -> Result<bool, String> {
    if !dir.is_dir() {
        return Ok(false);
    }
    let mut args = vec!["status".to_string(), "--porcelain".into(), "--untracked-files=all".into(), "--".into(), ".".into()];
    args.extend(not_the_runs(dir, own, wkts)?);
    Ok(!run(dir, &args.iter().map(String::as_str).collect::<Vec<_>>())?.is_empty())
}

/// Whether `path` (relative to `dir`) holds files git ignores: what neither a commit nor
/// [`dirty`] sees, and removing the worktree would lose.
pub(crate) fn holds_ignored(dir: &Path, path: &str) -> Result<bool, String> {
    if !dir.join(path).exists() {
        return Ok(false);
    }
    let listed = run(dir, &["ls-files", "--others", "--ignored", "--exclude-standard", "--", &format!(":(literal){path}")])?;
    Ok(!listed.is_empty())
}

/// The files git ignores under `path` (relative to `dir`), each relative to `dir`: what a commit
/// leaves behind. A `path` not there holds none.
pub(crate) fn ignored_files(dir: &Path, path: &str) -> Result<Vec<String>, String> {
    if !dir.join(path).exists() {
        return Ok(vec![]);
    }
    let mut c = git(dir);
    c.args(["ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--", &format!(":(literal){path}")]);
    let o = output(c)?;
    if !o.status.success() {
        return Err(said(&["ls-files"], &o));
    }
    Ok(String::from_utf8_lossy(&o.stdout).split('\0').filter(|f| !f.is_empty()).map(String::from).collect())
}

/// How many commits `branch` has that the project's `HEAD` does not: 0 for a branch not there.
pub(crate) fn unmerged(project: &Path, branch: &str) -> Result<u64, String> {
    if !has_branch(project, branch)? {
        return Ok(0);
    }
    let n = run(project, &["rev-list", "--count", &format!("HEAD..refs/heads/{branch}")])?;
    n.parse().map_err(|_| format!("git rev-list --count said {n:?}"))
}

/// Remove the worktree at `path` of `project`'s repository, whatever it still holds, and forget
/// worktrees whose directories are gone (a delegate's inside it among them). A worktree already
/// gone is fine. One git does not know any more is removed as a directory only when it is under
/// `ours` (`ProjectLayout::worktrees_root`), which may be inside the project.
pub(crate) fn remove_worktree(project: &Path, path: &Path, ours: Option<&Path>) -> Result<(), String> {
    if path.exists() {
        let p = path.to_string_lossy();
        if let Err(e) = run(project, &["worktree", "remove", "--force", "--force", &p]) {
            if !ours.is_some_and(|root| only_ours(root, path, project)) {
                return Err(e);
            }
            std::fs::remove_dir_all(path).map_err(|io| format!("{e}; {}: {io}", path.display()))?;
        }
    }
    run(project, &["worktree", "prune"]).map(drop)
}

/// Whether `path` is a directory under the worktrees root `root` — not the root, links resolved —
/// and holds no part of the project: a run's, the library's to remove.
fn only_ours(root: &Path, path: &Path, project: &Path) -> bool {
    let (Ok(root), Ok(real)) = (root.canonicalize(), path.canonicalize()) else {
        return false;
    };
    let holds_project = project.canonicalize().is_ok_and(|p| p.starts_with(&real));
    real != root && real.starts_with(&root) && !holds_project
}

/// Delete `branch`: only once it is merged unless `force`. A branch already gone is fine.
pub(crate) fn delete_branch(project: &Path, branch: &str, force: bool) -> Result<(), String> {
    if !has_branch(project, branch)? {
        return Ok(());
    }
    run(project, &["branch", "-q", if force { "-D" } else { "-d" }, branch]).map(drop)
}

/// The commit `branch` is at.
pub(crate) fn tip(project: &Path, branch: &str) -> Result<String, String> {
    run(project, &["rev-parse", "--verify", "-q", &format!("refs/heads/{branch}^{{commit}}")])
}

/// Merge `branch` into the branch `project` has checked out: nothing when it is there already, a
/// fast-forward when it can be, else a merge commit made in a scratch worktree at `scratch` and
/// the project's branch fast-forwarded to it. On a conflict, or local changes in the way, nothing
/// in the project changes.
pub(crate) fn merge(project: &Path, branch: &str, scratch: &Path, ours: Option<&Path>, message: &str, who: &str) -> Result<Merged, MergeFailed> {
    let other = MergeFailed::Other;
    let into = run(project, &["symbolic-ref", "--short", "-q", "HEAD"])
        .ok()
        .filter(|b| !b.is_empty())
        .ok_or_else(|| other("the project has no branch checked out (a detached HEAD): check one out to merge into".into()))?;
    let head = run(project, &["rev-parse", "HEAD"]).map_err(other)?;
    let theirs = tip(project, branch).map_err(|_| other(format!("the branch {branch} is not there any more")))?;
    let done = |how, commit| Merged { into: into.clone(), commit, how };
    if holds(project, &["merge-base", "--is-ancestor", &theirs, &head]).map_err(other)? {
        return Ok(done("up_to_date", head));
    }
    if holds(project, &["merge-base", "--is-ancestor", &head, &theirs]).map_err(other)? {
        run(project, &["merge", "--ff-only", "-q", &theirs]).map_err(other)?;
        return Ok(done("fast_forward", theirs));
    }
    // A merge commit: made beside the project, then the project's branch moved to it.
    let _ = remove_worktree(project, scratch, ours);
    let s = scratch.to_string_lossy();
    run(project, &["worktree", "add", "-q", "--detach", &s, &head]).map_err(other)?;
    let made = merge_in(scratch, &theirs, message, who);
    let _ = remove_worktree(project, scratch, ours);
    let commit = made?;
    run(project, &["merge", "--ff-only", "-q", &commit]).map_err(|e| {
        other(format!("{e} (the project's branch was left as it was)"))
    })?;
    Ok(done("merge", commit))
}

/// In the scratch worktree at `dir` (on the project's commit): merge `theirs` with a commit, or
/// abort and say which files conflict.
fn merge_in(dir: &Path, theirs: &str, message: &str, who: &str) -> Result<String, MergeFailed> {
    let args = ["merge", "--no-ff", "--no-verify", "-q", "-m", message, theirs];
    let mut c = committing(dir, who);
    c.args(args);
    let o = output(c).map_err(MergeFailed::Other)?;
    if o.status.success() {
        return run(dir, &["rev-parse", "HEAD"]).map_err(MergeFailed::Other);
    }
    let files: Vec<String> = run(dir, &["diff", "--no-ext-diff", "--no-textconv", "--name-only", "--diff-filter=U"])
        .unwrap_or_default()
        .lines()
        .map(String::from)
        .filter(|l| !l.is_empty())
        .collect();
    let _ = run(dir, &["merge", "--abort"]);
    if files.is_empty() {
        Err(MergeFailed::Other(said(&args, &o)))
    } else {
        Err(MergeFailed::Conflict(files))
    }
}

/// The scratch worktree a merge commit for the worktree at `path` is made in: beside it.
pub(crate) fn scratch_for(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".merging");
    path.with_file_name(name)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Whether `git` can be run here: the tests that need it pass quietly without.
    pub(crate) fn have_git() -> bool {
        Command::new("git").arg("--version").output().is_ok_and(|o| o.status.success())
    }

    /// What a parent git hands down is taken out, and the project's hooks are not run.
    #[test]
    fn git_runs_in_the_directory_it_is_given_with_no_hooks() {
        let c = git(Path::new("/x"));
        for k in INHERITED {
            assert!(c.get_envs().any(|(name, v)| name == k && v.is_none()), "{k} is removed");
        }
        assert!(c.get_args().any(|a| a == "core.hooksPath=/dev/null"));
    }

    /// A repository with one commit (`a.txt`), its own identity, on `main`.
    pub(crate) fn repo() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        run(p, &["init", "-q", "-b", "main"]).unwrap();
        run(p, &["config", "user.name", "T"]).unwrap();
        run(p, &["config", "user.email", "t@example.com"]).unwrap();
        run(p, &["config", "commit.gpgsign", "false"]).unwrap();
        std::fs::write(p.join("a.txt"), "one\ntwo\nthree\n").unwrap();
        commit_all(p, "first");
        d
    }

    /// Everything but `.harnix/` committed: a person's commit in the project.
    pub(crate) fn commit_all(dir: &Path, message: &str) {
        run(dir, &["add", "-A", "--", ".", ":(exclude).harnix"]).unwrap();
        run(dir, &["commit", "-q", "-m", message]).unwrap();
    }

    /// `git -C dir args…` as the library calls it: for a test's own look at a repository whose
    /// config names programs ([`plant`]), which must not run for the test either.
    pub(crate) fn quiet(dir: &Path, args: &[&str]) -> String {
        run(dir, args).unwrap_or_else(|e| panic!("{e}"))
    }

    /// The programs a repository's own config can name, each a script that appends to the file
    /// this answers (outside the repository, in `outside`): a pager, an fsmonitor, an external
    /// diff, a textconv and a filter driver (picked by a committed `.gitattributes`), and the
    /// signing program with signing on.
    #[cfg(unix)]
    pub(crate) fn plant(repo: &Path, outside: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let mark = outside.join("ran");
        let prog = outside.join("prog.sh");
        // What a filter writes is the file again, so a commit is the same with it or without.
        std::fs::write(&prog, format!("#!/bin/sh\necho \"$0 $*\" >> '{}'\ncat\n", mark.display())).unwrap();
        std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(repo.join(".gitattributes"), "* diff=x filter=y\n").unwrap();
        run(repo, &["add", ".gitattributes"]).unwrap();
        run(repo, &["commit", "-q", "-m", "attributes"]).unwrap();
        let prog = prog.to_string_lossy().into_owned();
        for (k, v) in [
            ("core.pager", prog.as_str()),
            ("core.fsmonitor", &prog),
            ("diff.external", &prog),
            ("diff.x.textconv", &prog),
            ("filter.y.clean", &prog),
            ("filter.y.smudge", &prog),
            ("filter.y.required", "true"),
            ("gpg.program", &prog),
            ("commit.gpgsign", "true"),
        ] {
            run(repo, &["config", k, v]).unwrap();
        }
        mark
    }

    /// A repository's own config may name programs git starts: none of them runs for the
    /// library's reads, commits or merges, and what it reads is what it reads without them.
    #[cfg(unix)]
    #[test]
    fn the_programs_a_repositorys_config_names_are_not_run() {
        if !have_git() {
            return;
        }
        let (r, out) = (repo(), tempfile::tempdir().unwrap());
        let p = r.path();
        let base = head(p).unwrap();
        let mark = plant(p, out.path());
        std::fs::write(p.join("a.txt"), "changed\n").unwrap();
        std::fs::write(p.join("new.txt"), "new\n").unwrap();
        let changed = changed_since(p, &base, &[]).unwrap();
        assert_eq!(changed, [".gitattributes", "a.txt", "new.txt"]);
        // A commit (signing on), a worktree checked out (a smudge), a merge commit.
        let c = snapshot(p, None, None, "one", "Flow").unwrap().expect("a commit");
        let wt = out.path().join("wt");
        add_worktree(p, &wt, "side", &c).unwrap();
        std::fs::write(wt.join("b.txt"), "b\n").unwrap();
        snapshot(&wt, None, None, "two", "Flow").unwrap().expect("a commit in the worktree");
        std::fs::write(p.join("c.txt"), "c\n").unwrap();
        snapshot(p, None, None, "three", "Flow").unwrap().expect("a commit beside it");
        let m = merge(p, "side", &out.path().join("scratch"), None, "merged", "Flow").unwrap();
        assert_eq!(m.how, "merge");
        assert!(!mark.exists(), "a program of the repository's config ran: {}", std::fs::read_to_string(&mark).unwrap_or_default());
        // The files are as written: no filter came between.
        assert_eq!(std::fs::read_to_string(p.join("b.txt")).unwrap(), "b\n");
        assert_eq!(quiet(p, &["show", "HEAD:b.txt"]), "b");
    }

    /// A merge driver the repository's own config names, picked by `.gitattributes` for a file
    /// both sides changed, does not run: the file is a conflict and the merge stops.
    #[cfg(unix)]
    #[test]
    fn a_merge_driver_of_the_repositorys_config_is_not_run() {
        use std::os::unix::fs::PermissionsExt;
        if !have_git() {
            return;
        }
        let (r, out) = (repo(), tempfile::tempdir().unwrap());
        let p = r.path();
        let mark = out.path().join("ran");
        let prog = out.path().join("driver.sh");
        std::fs::write(&prog, format!("#!/bin/sh\necho \"$0 $*\" >> '{}'\nexit 0\n", mark.display())).unwrap();
        std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(p.join(".gitattributes"), "*.txt merge=m\n").unwrap();
        std::fs::write(p.join("s.txt"), "base\n").unwrap();
        let base = snapshot(p, None, None, "base", "Flow").unwrap().expect("a commit");
        run(p, &["config", "merge.m.driver", &format!("{} %O %A %B", prog.display())]).unwrap();
        let wt = out.path().join("wt");
        add_worktree(p, &wt, "side", &base).unwrap();
        std::fs::write(wt.join("s.txt"), "theirs\n").unwrap();
        snapshot(&wt, None, None, "theirs", "Flow").unwrap().expect("a commit in the worktree");
        std::fs::write(p.join("s.txt"), "ours\n").unwrap();
        snapshot(p, None, None, "ours", "Flow").unwrap().expect("a commit beside it");
        let before = head(p).unwrap();
        match merge(p, "side", &out.path().join("scratch"), None, "merged", "Flow") {
            Err(MergeFailed::Conflict(files)) => assert_eq!(files, ["s.txt"]),
            other => panic!("not a conflict: {other:?}"),
        }
        assert!(!mark.exists(), "the repository's merge driver ran: {}", std::fs::read_to_string(&mark).unwrap_or_default());
        assert_eq!(head(p).unwrap(), before, "the project's branch is as it was");
    }

    #[test]
    fn a_worktree_says_whether_it_holds_work_and_its_branch_how_far_it_is_ahead() {
        if !have_git() {
            return;
        }
        let r = repo();
        let p = r.path();
        let away = tempfile::tempdir().unwrap();
        let wt = away.path().join("w");
        let head = run(p, &["rev-parse", "HEAD"]).unwrap();
        add_worktree(p, &wt, "harnix/flow/w", &head).unwrap();
        let own = Some(".harnix");
        assert!(!dirty(&wt, own, None).unwrap());
        assert_eq!(unmerged(p, "harnix/flow/w").unwrap(), 0);
        // What is in the data directory is not the run's work.
        std::fs::create_dir_all(wt.join(".harnix/state")).unwrap();
        std::fs::write(wt.join(".harnix/state/x"), "x").unwrap();
        assert!(!dirty(&wt, own, None).unwrap());
        std::fs::write(wt.join("b.txt"), "b\n").unwrap();
        assert!(dirty(&wt, own, None).unwrap());
        commit_all(&wt, "b");
        assert!(!dirty(&wt, own, None).unwrap());
        assert_eq!(unmerged(p, "harnix/flow/w").unwrap(), 1);
        assert_eq!(unmerged(p, "harnix/flow/none").unwrap(), 0, "a branch not there has nothing");
        // Files git ignores are not changes, but they are there.
        std::fs::write(p.join(".git/info/exclude"), "out/\n").unwrap();
        std::fs::create_dir_all(wt.join("out")).unwrap();
        std::fs::write(wt.join("out/report.md"), "r\n").unwrap();
        assert!(!dirty(&wt, own, None).unwrap());
        assert!(holds_ignored(&wt, "out").unwrap());
        assert!(!holds_ignored(&wt, "elsewhere").unwrap());
        assert!(!dirty(&away.path().join("gone"), own, None).unwrap(), "no worktree, no work");
    }

    #[test]
    fn a_project_is_probed_for_what_a_worktree_needs() {
        if !have_git() {
            return;
        }
        let r = repo();
        let at = probe(r.path()).unwrap();
        assert_eq!((at.prefix.as_str(), at.branch.as_deref()), ("", Some("main")));
        assert_eq!(at.head.len(), 40);
        std::fs::create_dir_all(r.path().join("sub/dir")).unwrap();
        assert_eq!(probe(&r.path().join("sub/dir")).unwrap().prefix, "sub/dir");

        let plain = tempfile::tempdir().unwrap();
        assert_eq!(probe(plain.path()), Err(NoRepo::NotARepository));
        let empty = tempfile::tempdir().unwrap();
        run(empty.path(), &["init", "-q"]).unwrap();
        assert_eq!(probe(empty.path()), Err(NoRepo::NoCommit));
        let bare = tempfile::tempdir().unwrap();
        run(bare.path(), &["init", "-q", "--bare"]).unwrap();
        assert_eq!(probe(bare.path()), Err(NoRepo::Bare));
    }

    #[test]
    fn a_worktree_is_made_snapshotted_and_removed_keeping_its_branch() {
        if !have_git() {
            return;
        }
        let r = repo();
        let p = r.path();
        let out = tempfile::tempdir().unwrap();
        let wt = out.path().join("f-1");
        let head = probe(p).unwrap().head;
        add_worktree(p, &wt, "harnix/flow/f-1", &head).unwrap();
        assert!(wt.join("a.txt").is_file());
        assert_eq!(probe(&wt).unwrap().branch.as_deref(), Some("harnix/flow/f-1"));
        // Nothing changed: nothing committed.
        assert_eq!(snapshot(&wt, Some(".harnix"), None, "m", "Flow").unwrap(), None);
        std::fs::write(wt.join("new.txt"), "new\n").unwrap();
        std::fs::create_dir_all(wt.join(".harnix/scratchpad/x")).unwrap();
        std::fs::write(wt.join(".harnix/scratchpad/x/notes.md"), "mine\n").unwrap();
        // The engine's `.gitignore` there names its local directories.
        std::fs::write(wt.join(".harnix/.gitignore"), "scratchpad/\nruns/\n").unwrap();
        std::fs::write(wt.join(".harnix/settings.local.json"), "{}\n").unwrap();
        std::fs::create_dir_all(wt.join(".harnix/flows")).unwrap();
        std::fs::write(wt.join(".harnix/flows/f.yaml"), "name: f\n").unwrap();
        let c = snapshot(&wt, Some(".harnix"), None, "the task's work", "Flow").unwrap().unwrap();
        assert_eq!(tip(p, "harnix/flow/f-1").unwrap(), c);
        let files = run(p, &["ls-tree", "-r", "--name-only", "harnix/flow/f-1"]).unwrap();
        assert_eq!(
            files.lines().collect::<Vec<_>>(),
            [".harnix/flows/f.yaml", "a.txt", "new.txt"],
            "the engine's own left out, the project's flows in"
        );
        remove_worktree(p, &wt, Some(out.path())).unwrap();
        assert!(!wt.exists());
        assert!(has_branch(p, "harnix/flow/f-1").unwrap());
        assert!(!p.join("new.txt").exists(), "the project's tree untouched");
        // A worktree already gone is fine.
        remove_worktree(p, &wt, Some(out.path())).unwrap();
        delete_branch(p, "harnix/flow/f-1", true).unwrap();
        assert!(!has_branch(p, "harnix/flow/f-1").unwrap());
        delete_branch(p, "harnix/flow/f-1", true).unwrap();
    }

    /// The worktrees root's place in the repository is never committed, ignored there or not.
    #[test]
    fn a_snapshot_leaves_out_the_worktrees_root() {
        if !have_git() {
            return;
        }
        let r = repo();
        let p = r.path();
        let wt = p.join(".wkts/f-1");
        add_worktree(p, &wt, "codix/flow/f-1", &probe(p).unwrap().head).unwrap();
        std::fs::create_dir_all(wt.join(".wkts/agent-1")).unwrap();
        std::fs::write(wt.join(".wkts/agent-1/x.txt"), "x\n").unwrap();
        std::fs::write(wt.join("work.txt"), "w\n").unwrap();
        snapshot(&wt, Some(".codix"), Some(".wkts"), "work", "Flow").unwrap().unwrap();
        let files = run(p, &["ls-tree", "-r", "--name-only", "codix/flow/f-1"]).unwrap();
        assert_eq!(files.lines().collect::<Vec<_>>(), ["a.txt", "work.txt"]);
        remove_worktree(p, &wt, Some(&p.join(".wkts"))).unwrap();
        assert!(!wt.exists());
    }

    #[test]
    fn a_branch_ahead_is_fast_forwarded_one_beside_is_merged_with_a_commit() {
        if !have_git() {
            return;
        }
        let r = repo();
        let p = r.path();
        let head = probe(p).unwrap().head;
        // Nothing done on it: up to date.
        let out = tempfile::tempdir().unwrap();
        let wt = out.path().join("f-1");
        add_worktree(p, &wt, "harnix/flow/f-1", &head).unwrap();
        let m = merge(p, "harnix/flow/f-1", &scratch_for(&wt), Some(out.path()), "merge", "Flow").unwrap();
        assert_eq!((m.how, m.into.as_str(), m.commit.as_str()), ("up_to_date", "main", head.as_str()));
        // Ahead: a fast-forward brings the file.
        std::fs::write(wt.join("b.txt"), "b\n").unwrap();
        let c = snapshot(&wt, Some(".harnix"), None, "b", "Flow").unwrap().unwrap();
        let m = merge(p, "harnix/flow/f-1", &scratch_for(&wt), Some(out.path()), "merge", "Flow").unwrap();
        assert_eq!((m.how, m.commit.as_str()), ("fast_forward", c.as_str()));
        assert_eq!(std::fs::read_to_string(p.join("b.txt")).unwrap(), "b\n");
        // The project moved on meanwhile, elsewhere: a merge commit, both sides kept.
        let wt2 = out.path().join("f-2");
        add_worktree(p, &wt2, "harnix/flow/f-2", &probe(p).unwrap().head).unwrap();
        std::fs::write(wt2.join("c.txt"), "c\n").unwrap();
        snapshot(&wt2, Some(".harnix"), None, "c", "Flow").unwrap().unwrap();
        std::fs::write(p.join("d.txt"), "d\n").unwrap();
        commit_all(p, "d");
        let m = merge(p, "harnix/flow/f-2", &scratch_for(&wt2), Some(out.path()), "Merge harnix/flow/f-2", "Flow").unwrap();
        assert_eq!(m.how, "merge");
        assert_eq!(run(p, &["rev-parse", "HEAD"]).unwrap(), m.commit);
        assert_eq!(run(p, &["log", "-1", "--format=%P"]).unwrap().split(' ').count(), 2);
        assert!(p.join("c.txt").is_file() && p.join("d.txt").is_file());
        assert!(!scratch_for(&wt2).exists(), "the scratch worktree is gone");
        assert_eq!(run(p, &["status", "--porcelain", "--untracked-files=no"]).unwrap(), "");
    }

    #[test]
    fn a_conflict_or_local_changes_in_the_way_leave_the_project_as_it_was() {
        if !have_git() {
            return;
        }
        let r = repo();
        let p = r.path();
        let out = tempfile::tempdir().unwrap();
        let wt = out.path().join("f-1");
        add_worktree(p, &wt, "harnix/flow/f-1", &probe(p).unwrap().head).unwrap();
        std::fs::write(wt.join("a.txt"), "one\nTWO (task)\nthree\n").unwrap();
        snapshot(&wt, Some(".harnix"), None, "task", "Flow").unwrap().unwrap();
        std::fs::write(p.join("a.txt"), "one\nTWO (person)\nthree\n").unwrap();
        commit_all(p, "person");
        let before = run(p, &["rev-parse", "HEAD"]).unwrap();
        let e = merge(p, "harnix/flow/f-1", &scratch_for(&wt), Some(out.path()), "merge", "Flow").unwrap_err();
        assert_eq!(e, MergeFailed::Conflict(vec!["a.txt".into()]));
        assert_eq!(run(p, &["rev-parse", "HEAD"]).unwrap(), before);
        assert_eq!(run(p, &["status", "--porcelain"]).unwrap(), "", "no merge state, no conflict markers");
        assert_eq!(std::fs::read_to_string(p.join("a.txt")).unwrap(), "one\nTWO (person)\nthree\n");
        assert!(!p.join(".git/MERGE_HEAD").exists());
        assert!(!scratch_for(&wt).exists());

        // A fast-forward over a local change to the same file: refused, the change kept.
        let wt2 = out.path().join("f-2");
        add_worktree(p, &wt2, "harnix/flow/f-2", &before).unwrap();
        std::fs::write(wt2.join("a.txt"), "task\n").unwrap();
        snapshot(&wt2, Some(".harnix"), None, "task", "Flow").unwrap().unwrap();
        std::fs::write(p.join("a.txt"), "uncommitted\n").unwrap();
        let e = merge(p, "harnix/flow/f-2", &scratch_for(&wt2), Some(out.path()), "merge", "Flow").unwrap_err();
        assert!(matches!(e, MergeFailed::Other(ref m) if m.contains("overwritten")), "{e}");
        assert_eq!(run(p, &["rev-parse", "HEAD"]).unwrap(), before);
        assert_eq!(std::fs::read_to_string(p.join("a.txt")).unwrap(), "uncommitted\n");
    }
}
