//! Starting a process for a project or a bundle: the one
//! way the library does it. Command gates, the runs of a plan and `flow.exec` build an
//! [`ExecRequest`] — the profile fixed by where the call comes from — and hand it to the host's
//! [`Exec`] through [`run_audited`], which records what ran: a line of the run's history in a run,
//! a line of the log outside one. Never what it printed: output is the caller's to keep or not.
//!
//! Without an `Exec` from the host no process starts: command gates and a plan's runs are errors,
//! `flow.exec` is not offered. The library's own backend, a plain child process, is
//! [`super::PlainExec`] (feature `plain-exec`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};

use crate::kernel::engine::Engine;
use crate::kernel::host::{Exec, ExecError, ExecOutcome, ExecProfile, ExecRequest};
use crate::kernel::run::RunRecord;

/// Where the record of a process goes, and what it was for (`gate semgrep`, `flow.exec in
/// commands/xreport.js`).
#[derive(Clone)]
pub(crate) struct Audit {
    /// In a run: its history. `None`: the log.
    pub run: Option<(Arc<Engine>, String)>,
    pub station: Option<String>,
    pub task: Option<String>,
    pub what: String,
}

impl Audit {
    /// Into the log: a call outside any run (a trial, a doctor, a command run for a person).
    pub fn log(what: impl Into<String>) -> Self {
        Self { run: None, station: None, task: None, what: what.into() }
    }

    /// Into the history of `run`.
    pub fn run(engine: Arc<Engine>, run: impl Into<String>, station: Option<&str>, task: Option<&str>, what: impl Into<String>) -> Self {
        Self { run: Some((engine, run.into())), station: station.map(String::from), task: task.map(String::from), what: what.into() }
    }

    /// The same place, for something else.
    #[cfg_attr(not(feature = "script"), allow(dead_code))]
    pub fn for_(&self, what: impl Into<String>) -> Self {
        Self { what: what.into(), ..self.clone() }
    }
}

/// What the record of a process says of a request and how it ended (`what`: what it was for): the
/// program and its arguments, where, under what, how it ended, what the backend enforced. Not what
/// it printed. A host that starts processes of its own records them in the same shape.
pub fn exec_record(what: &str, req: &ExecRequest, got: &Result<ExecOutcome, ExecError>) -> Value {
    let mut line = json!({
        "for": what,
        "argv": req.argv,
        "cwd": req.cwd.to_string_lossy(),
        "profile": req.profile,
        "network": req.network,
    });
    if !req.deny_read.is_empty() {
        line["deny_read"] = json!(req.deny_read);
    }
    match got {
        Ok(o) => {
            line["code"] = json!(o.code);
            if o.signal.is_some() {
                line["signal"] = json!(o.signal);
            }
            if o.timed_out {
                line["timed_out"] = json!(true);
            }
            if o.truncated {
                line["truncated"] = json!(true);
            }
            line["ms"] = json!(o.ms);
            line["enforced"] = json!(o.enforced);
        }
        Err(e) => line["error"] = json!(e.to_string()),
    }
    line
}

/// Run `req` through `exec` and record it where `audit` says. A record that cannot be written is
/// a warning, never the process's failure: it has run by then.
pub(crate) async fn run_audited(exec: &dyn Exec, mut req: ExecRequest, audit: &Audit) -> Result<ExecOutcome, ExecError> {
    if let Some((engine, run)) = &audit.run {
        // Here, not at each caller: every process of a run passes through this one place.
        if let Ok(rec) = engine.record(run).await {
            req.deny_read.extend(super::fork::deny_read(engine, &rec).await);
        }
    }
    let got = exec.run(req.clone()).await;
    let line = exec_record(&audit.what, &req, &got);
    match &audit.run {
        Some((engine, run)) => {
            if let Err(e) = engine.note_exec(run, audit.station.as_deref(), audit.task.as_deref(), line.clone()).await {
                tracing::warn!(run, error = %e, exec = %line, "a process's record not written to its run");
            }
        }
        None => tracing::info!(target: "flow::exec", exec = %line, "process run"),
    }
    got
}

/// The environment a process of a project or a bundle gets: none of this process's but the basics,
/// then what `wanted` names (a name may end in `*`) less what the application denies.
pub(crate) fn passed_env(wanted: &[String], deny: &[String]) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let mut out: Vec<(std::ffi::OsString, std::ffi::OsString)> =
        BASE_ENV.iter().filter_map(|k| std::env::var_os(k).map(|v| ((*k).into(), v))).collect();
    out.extend(named_env(wanted, deny, std::env::vars_os()));
    out
}

/// Whether the variable `name` matches one pattern: `P*` a prefix, `*S` a suffix, `*M*` a part, else
/// the name itself; `fold` ignores case.
fn env_pattern(pattern: &str, name: &str, fold: bool) -> bool {
    let (p, n) = if fold { (pattern.to_ascii_uppercase(), name.to_ascii_uppercase()) } else { (pattern.to_string(), name.to_string()) };
    match (p.strip_prefix('*'), p.strip_suffix('*')) {
        (Some(rest), Some(_)) if p.len() > 1 => n.contains(rest.strip_suffix('*').unwrap_or(rest)),
        (Some(suffix), _) => n.ends_with(suffix),
        (None, Some(prefix)) => n.starts_with(prefix),
        (None, None) => p == n,
    }
}

/// Whether the host's deny list names the variable `name`, in whatever case it is spelled: a deny
/// list that a lowercase name gets round keeps nothing.
pub fn env_denied(deny: &[String], name: &str) -> bool {
    deny.iter().any(|d| env_pattern(d, name, true))
}

/// The variables of `from` that `wanted` names, less those `deny` names. A name ending in `*` is a
/// prefix, one starting with `*` a suffix: a host denies `*_API_KEY` whoever's key it is.
pub(crate) fn named_env(
    wanted: &[String],
    deny: &[String],
    from: impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let named = |list: &[String], k: &str| list.iter().any(|w| env_pattern(w, k, false));
    let denied = |k: &str| env_denied(deny, k);
    from.filter(|(k, _)| {
        let k = k.to_string_lossy();
        named(wanted, &k) && !denied(&k)
    })
    .collect()
}

/// What a process of a project or a bundle keeps of this one's environment.
pub(crate) const BASE_ENV: &[&str] = &["PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "LC_CTYPE", "TMPDIR", "TERM", "SHELL"];

/// `dir` as a directory a profile names: canonical where it exists, so a backend compares like
/// with like.
#[cfg_attr(not(feature = "script"), allow(dead_code))]
pub(crate) fn writable_dir(dir: &Path) -> PathBuf {
    std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())
}

/// The profile of a call that may write: these directories, those that are given.
#[cfg_attr(not(feature = "script"), allow(dead_code))]
pub(crate) fn workspace_profile(dirs: impl IntoIterator<Item = PathBuf>) -> ExecProfile {
    let mut writable: Vec<PathBuf> = dirs.into_iter().map(|d| writable_dir(&d)).collect();
    writable.sort();
    writable.dedup();
    ExecProfile::Workspace { writable }
}

/// Where a call of a command for run `rec` may write, as a profile: the run's directory, its
/// bundle's data directory, and — for a station's task — the directories its `writes` name (the
/// part of each glob before its first wildcard: a backend grants directories, the glob itself is
/// the writer's and the session's to hold to).
#[cfg_attr(not(feature = "script"), allow(dead_code))]
pub(crate) fn command_profile(rec: &RunRecord, ws: &Path, station: Option<&str>, task: Option<&str>) -> ExecProfile {
    let mut dirs: Vec<PathBuf> = [&rec.output_dir, &rec.data_dir].into_iter().flatten().map(PathBuf::from).collect();
    if let Some(st) = station.and_then(|s| rec.def.station(s)).filter(|st| !st.writes.is_empty()) {
        let item = task.and_then(|t| rec.stations.get(&st.id)?.tasks.iter().find(|x| x.id == t)?.item.as_ref());
        let ctx = crate::kernel::refs::context_in(rec, item, task, ws.to_str());
        let scope = crate::kernel::parts::resolve_writes(&st.writes, &ctx, rec.output_dir.as_deref());
        for g in scope.globs {
            let fixed: Vec<&str> = g.split('/').take_while(|c| !c.contains(['*', '?', '[', '{'])).collect();
            let p = PathBuf::from(fixed.join("/"));
            dirs.push(if p.is_absolute() { p } else { ws.join(p) });
        }
    }
    workspace_profile(dirs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_is_what_is_named_less_what_is_denied() {
        let from = || {
            [("CI_A", "1"), ("CI_KEY", "2"), ("OTHER", "3"), ("X_API_KEY", "4")]
                .into_iter()
                .map(|(k, v)| (std::ffi::OsString::from(k), std::ffi::OsString::from(v)))
        };
        let got = named_env(&["CI_*".into(), "X_API_KEY".into()], &["*_API_KEY".into(), "CI_KEY".into()], from());
        assert_eq!(got, vec![("CI_A".into(), "1".into())]);
    }

    #[test]
    fn a_deny_list_matches_in_any_case_and_a_pattern_may_name_a_part() {
        let deny: Vec<String> = ["*_KEY", "AWS_*", "*_CREDENTIAL*"].iter().map(|s| s.to_string()).collect();
        for name in ["anthropic_api_key", "MY_Key", "aws_secret_access_key", "AWS_PROFILE", "DB_CREDENTIALS", "x_credential"] {
            assert!(env_denied(&deny, name), "{name}");
        }
        for name in ["PATH", "KEYBOARD", "AWSOME", "CREDENTIAL"] {
            assert!(!env_denied(&deny, name), "{name}");
        }
        let from = [("gh_token", "1"), ("CI_A", "2")].into_iter().map(|(k, v)| (std::ffi::OsString::from(k), std::ffi::OsString::from(v)));
        let got = named_env(&["gh_token".into(), "CI_*".into()], &["GH_*".into()], from);
        assert_eq!(got, vec![("CI_A".into(), "2".into())], "a denial comes before a naming");
    }
}
