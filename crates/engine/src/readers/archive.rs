//! Earlier runs of a session's recording, kept beside the current one.
//!
//! The engine starts a session's recording over when the process running it first calls the
//! model, so the run before a restart would be gone. Before a session is resumed, a recording the
//! engine now serving did not begin — its daemon restarted, with the product or alone — is moved to
//! `<root>/<session>.runs/<start>/`, `<start>` the milliseconds since the epoch the run began at
//! (`docs/harnix-app.md`, recordings). A recording is never followed through a link: one that is a
//! link is left where it is, and one removed goes alone.

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use harnix_engine_api::readers::{ReadError, RunEntry};
use serde_json::Value;

use super::calls::Kept;
use super::time;
use super::wire::{RowOutput, RowTiming, RunInfo, ToolRef};
use super::wire::{BlockSizeRow, Row, RowInput};

/// How many earlier runs of one session are kept, unless the profile says (`[recordings] keep_runs`).
pub const KEEP_RUNS: usize = 5;
/// How many bytes the recordings directory may hold before the oldest earlier runs go, unless the
/// profile says (`[recordings] max_mb`).
pub const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// The suffix of the directory a session's earlier runs are in.
const RUNS: &str = ".runs";
/// The file a recording is in.
const CALLS: &str = "calls.jsonl";

/// What is kept of earlier runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retention {
    pub keep_runs: usize,
    pub max_bytes: u64,
}

impl Default for Retention {
    fn default() -> Self {
        Self { keep_runs: KEEP_RUNS, max_bytes: MAX_BYTES }
    }
}

/// Whether `id` is one plain path segment: joined to a root, it cannot leave it, and it is not a
/// hidden name.
pub(crate) fn one_segment(id: &str) -> bool {
    !id.is_empty() && !id.starts_with('.') && !id.contains(['/', '\\', '\0'])
}

fn is_link(p: &Path) -> std::io::Result<bool> {
    fs::symlink_metadata(p).map(|m| m.file_type().is_symlink())
}

/// Remove `root/rel`, without following a link: a root that is itself a link holds nothing of
/// ours, an entry that is a link goes alone, and `remove_dir_all` removes a link inside one rather
/// than what it points at.
pub(crate) fn remove_entry(root: &Path, rel: &str) {
    match is_link(root) {
        Ok(false) => {}
        Ok(true) => return tracing::warn!(root = %root.display(), "recordings root is a link: nothing removed"),
        Err(_) => return,
    }
    remove_dir(&root.join(rel));
}

fn remove_dir(dir: &Path) {
    let result = match is_link(dir) {
        Ok(true) => fs::remove_file(dir),
        Ok(false) => fs::remove_dir_all(dir),
        Err(_) => return,
    };
    if let Err(e) = result {
        tracing::warn!(dir = %dir.display(), error = %e, "recording not removed");
    }
}

/// A session's recording and its earlier runs, removed.
pub(crate) fn remove_session(root: &Path, id: &str) {
    remove_entry(root, id);
    remove_entry(root, &format!("{id}{RUNS}"));
}

/// The directory a session's earlier runs are in, when it is one.
fn runs_dir(root: &Path, session: &str) -> Option<PathBuf> {
    if !one_segment(session) || is_link(root).unwrap_or(true) {
        return None;
    }
    let dir = root.join(format!("{session}{RUNS}"));
    matches!(fs::symlink_metadata(&dir), Ok(m) if m.is_dir()).then_some(dir)
}

/// The earlier runs of `session` under `root`: name and start, oldest first. A run that is a link,
/// or whose name is not a start, is not one.
fn runs_of(root: &Path, session: &str) -> Vec<(u64, String, PathBuf)> {
    let Some(dir) = runs_dir(root, session) else { return Vec::new() };
    let mut out: Vec<(u64, String, PathBuf)> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let start = name.split('-').next()?.parse::<u64>().ok()?;
            let path = e.path();
            matches!(fs::symlink_metadata(&path), Ok(m) if m.is_dir()).then_some((start, name, path))
        })
        .collect();
    out.sort();
    out
}

/// The bytes of the files under `dir`, links not followed (and not counted).
fn size_of(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => size_of(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// When the recording in `dir` began: its header's `created_at`, else when the file was last written.
fn started(dir: &Path) -> u64 {
    let file = dir.join(CALLS);
    let header = fs::File::open(&file).ok().and_then(|f| {
        let mut line = String::new();
        BufReader::new(f).read_line(&mut line).ok()?;
        let v: Value = serde_json::from_str(&line).ok()?;
        v.get("created_at").and_then(Value::as_u64)
    });
    header
        .or_else(|| {
            let modified = fs::metadata(&file).and_then(|m| m.modified()).ok()?;
            Some(modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64)
        })
        .unwrap_or(0)
}

/// Move the recording of `session` under `root` aside as one of its earlier runs, if it holds one
/// begun before `begun_before` (any, when `None`), and keep no more than `retention` allows. A
/// recording that is a link is left alone.
pub(crate) fn rotate(root: &Path, session: &str, retention: Retention, begun_before: Option<u64>) {
    if !one_segment(session) || is_link(root).unwrap_or(true) {
        return;
    }
    let dir = root.join(session);
    match fs::symlink_metadata(&dir) {
        Ok(m) if m.is_dir() && dir.join(CALLS).is_file() => {}
        _ => return,
    }
    let start = started(&dir);
    if begun_before.is_some_and(|before| start >= before) {
        return;
    }
    let runs = root.join(format!("{session}{RUNS}"));
    if is_link(&runs).unwrap_or(false) {
        return tracing::warn!(dir = %runs.display(), "the earlier runs' directory is a link: the recording is not moved");
    }
    if let Err(e) = fs::create_dir_all(&runs) {
        return tracing::warn!(dir = %runs.display(), error = %e, "the earlier runs' directory was not made");
    }
    let mut target = runs.join(start.to_string());
    for n in 1.. {
        if fs::symlink_metadata(&target).is_err() {
            break;
        }
        target = runs.join(format!("{start}-{n}"));
    }
    if let Err(e) = fs::rename(&dir, &target) {
        return tracing::warn!(dir = %dir.display(), error = %e, "the previous run's recording was not moved aside");
    }
    prune(root, session, retention);
}

/// The oldest earlier runs removed: those of `session` past `keep_runs`, then, while the whole root
/// holds more than `max_bytes`, the oldest of any session.
pub(crate) fn prune(root: &Path, session: &str, retention: Retention) {
    let runs = runs_of(root, session);
    let extra = runs.len().saturating_sub(retention.keep_runs);
    for (_, _, path) in runs.into_iter().take(extra) {
        remove_dir(&path);
    }
    let mut total = size_of(root);
    if total <= retention.max_bytes {
        return;
    }
    let mut all: Vec<(u64, PathBuf)> = Vec::new();
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let Some(name) = entry.file_name().into_string().ok() else { continue };
        if let Some(id) = name.strip_suffix(RUNS) {
            all.extend(runs_of(root, id).into_iter().map(|(start, _, path)| (start, path)));
        }
    }
    all.sort();
    for (_, path) in all {
        if total <= retention.max_bytes {
            break;
        }
        let size = size_of(&path);
        remove_dir(&path);
        total = total.saturating_sub(size);
    }
}

/// The earlier runs of `session`, newest first, in whichever of `roots` hold them.
pub(crate) fn list(roots: &[PathBuf], session: &str) -> Vec<RunEntry> {
    let mut out: Vec<RunEntry> = roots
        .iter()
        .flat_map(|root| runs_of(root, session))
        .map(|(start, name, path)| RunEntry::new(name, start, calls_in(&path.join(CALLS)), size_of(&path)))
        .collect();
    out.sort_by(|a, b| b.started_ms.cmp(&a.started_ms).then_with(|| b.name.cmp(&a.name)));
    out
}

fn calls_in(file: &Path) -> usize {
    let Ok(f) = fs::File::open(file) else { return 0 };
    BufReader::new(f).lines().map_while(Result::ok).filter(|l| l.contains("\"type\":\"call\"")).count()
}

/// Where the earlier run `name` of `session` is, if it is one: its name is one plain segment.
fn find(roots: &[PathBuf], session: &str, name: &str) -> Option<PathBuf> {
    if !one_segment(name) {
        return None;
    }
    roots.iter().filter_map(|root| runs_dir(root, session)).map(|d| d.join(name)).find(|p| matches!(fs::symlink_metadata(p), Ok(m) if m.is_dir()))
}

/// The calls of the earlier run `name` of the recording of `root_session`, read from its file as
/// far as the engine's own reading goes: what the rows show, not the requests in full.
pub(super) fn read(roots: &[PathBuf], root_session: &str, name: &str) -> Result<Kept, ReadError> {
    let dir = find(roots, root_session, name).ok_or_else(|| ReadError::Missing(format!("the session has no earlier run `{name}`")))?;
    let file = fs::File::open(dir.join(CALLS)).map_err(|e| ReadError::Unreadable(format!("the earlier run's recording does not open: {e}")))?;
    let start = name.split('-').next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let mut rows: Vec<Row> = Vec::new();
    let mut damaged = 0usize;
    let mut created = start;
    // The `call` line each row came from, by the call's `seq`.
    let mut at: std::collections::HashMap<u64, usize> = std::collections::HashMap::new();
    for line in BufReader::new(file).lines() {
        let Ok(line) = line else {
            damaged += 1;
            continue;
        };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            damaged += 1;
            continue;
        };
        match v["type"].as_str() {
            Some("recording") => created = v["created_at"].as_u64().unwrap_or(created),
            Some("call") => {
                let index = rows.len();
                at.insert(v["seq"].as_u64().unwrap_or(index as u64), index);
                rows.push(call_row(index, &v));
            }
            Some("chunk") => {
                if let Some(row) = v["call"].as_u64().and_then(|c| at.get(&c)).and_then(|i| rows.get_mut(*i)) {
                    chunk(row, &v["chunk"]);
                }
            }
            Some("text_chunks") => {
                if let Some(row) = v["call"].as_u64().and_then(|c| at.get(&c)).and_then(|i| rows.get_mut(*i)) {
                    row.output.chars += v["texts"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|t| t.chars().count()).sum::<usize>();
                }
            }
            Some("end") => {
                if let Some(row) = v["call"].as_u64().and_then(|c| at.get(&c)).and_then(|i| rows.get_mut(*i)) {
                    end(row, &v);
                }
            }
            _ => {}
        }
    }
    // A call with no end was cut off by the process going away.
    for row in &mut rows {
        if row.status.is_empty() {
            row.status = "unfinished".into();
        }
    }
    let run = RunInfo { created_at: rfc3339(created), generation: start };
    Ok(Kept::archived(run, rows, damaged))
}

fn call_row(index: usize, v: &Value) -> Row {
    let ts = v["ts"].as_u64().unwrap_or(0);
    let digests = |key: &str| -> Vec<BlockSizeRow> {
        v[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|d| BlockSizeRow { source: None, chars: None, digest: Some(d.to_string()) })
            .collect()
    };
    Row {
        index,
        session_id: v["session_id"].as_str().unwrap_or_default().to_string(),
        parent_session_id: v["parent_session_id"].as_str().map(str::to_string),
        agent_type: v["agent_type"].as_str().map(str::to_string),
        turn_id: v["turn_id"].as_str().map(str::to_string),
        turn: v["turn"].as_u64().unwrap_or(0) as u32,
        step: v["step"].as_u64().unwrap_or(0) as u32,
        purpose: v["purpose"].as_str().map(str::to_string),
        ts: rfc3339(ts),
        provider: v["provider"].as_str().unwrap_or_default().to_string(),
        model: v["params"]["model"].as_str().unwrap_or_default().to_string(),
        input: RowInput {
            system: digests("system"),
            tools: None,
            tools_digest: v["tools"].as_str().map(str::to_string),
            messages: v["messages"].as_array().map_or(0, Vec::len),
        },
        output: RowOutput::default(),
        status: String::new(),
        stop_reason: None,
        usage: None,
        timing: RowTiming { sent_at: rfc3339(ts), ttft_ms: None, duration_ms: None },
        error: None,
    }
}

fn chunk(row: &mut Row, c: &Value) {
    match c["kind"].as_str() {
        Some("tool_use") => row.output.tool_uses.push(ToolRef {
            id: c["id"].as_str().unwrap_or_default().to_string(),
            name: c["name"].as_str().unwrap_or_default().to_string(),
            input_preview: Some(preview(&c["input"])).filter(|p| p != "null"),
            result_is_error: None,
        }),
        Some("text_delta") => row.output.chars += c["text"].as_str().map_or(0, |t| t.chars().count()),
        _ => {}
    }
}

fn end(row: &mut Row, v: &Value) {
    let outcome = &v["outcome"];
    row.status = outcome["status"].as_str().unwrap_or("ok").to_string();
    if row.status == "error" {
        row.error = Some(outcome.clone());
    }
    row.stop_reason = v["stop_reason"].as_str().map(str::to_string);
    row.usage = Some(v["usage"].clone()).filter(|u| !u.is_null());
    row.timing.duration_ms = v["duration_ms"].as_u64();
}

/// A tool call's input as compact JSON, cut at 200 characters.
fn preview(input: &Value) -> String {
    let text = input.to_string();
    if text.chars().count() <= 200 {
        return text;
    }
    let mut cut: String = text.chars().take(200).collect();
    cut.push('…');
    cut
}

/// `ms` as `YYYY-MM-DDTHH:MM:SS.mmmZ`.
fn rfc3339(ms: u64) -> String {
    let secs = ms / 1000;
    let (days, rest) = ((secs / 86_400) as i64, secs % 86_400);
    format!("{}T{:02}:{:02}:{:02}.{:03}Z", time::date_of(days), rest / 3600, rest % 3600 / 60, rest % 60, ms % 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_written_as_the_engine_would() {
        let at = time::ms("2026-11-29T10:15:30.123Z").unwrap();
        assert_eq!(rfc3339(at), "2026-11-29T10:15:30.123Z");
    }
}
