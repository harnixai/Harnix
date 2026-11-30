//! The ledger: a JSON line per row, a file per UTC day (`YYYY-MM-DD.jsonl`), in the extension's
//! own data directory.
//!
//! A turn's record is split into a `turn` row (its totals, where it ran, who it was for), a `step`
//! row per model call (what it used, who served it), and a `tool` row per tool call (its name,
//! whether it failed, how long it took); a task's into a `task` row. Every row says where it ran,
//! so each is read on its own. `dropped` says how many records the feed lost. Nothing anyone said
//! is in any of them; a project is its path on this machine, which stays here.
//!
//! Rows are only ever appended; a file is rewritten only to clear what is before a time.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use harnix_ext::{SessionRecord, TaskRecord, TurnRecord};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::day;

/// Four counts of tokens, as the engine reports a call's usage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "LedgerTokens"))]
pub struct Tokens {
    #[serde(default, rename = "input_tokens")]
    pub input: u64,
    #[serde(default, rename = "output_tokens")]
    pub output: u64,
    #[serde(default, rename = "cache_read_input_tokens")]
    pub cache_read: u64,
    #[serde(default, rename = "cache_creation_input_tokens")]
    pub cache_write: u64,
}

impl Tokens {
    /// An engine usage value; anything it does not say is 0.
    pub fn of(usage: &Value) -> Self {
        let n = |k: &str| usage.get(k).and_then(Value::as_u64).unwrap_or(0);
        Self {
            input: n("input_tokens"),
            output: n("output_tokens"),
            cache_read: n("cache_read_input_tokens"),
            cache_write: n("cache_creation_input_tokens"),
        }
    }

    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }

    pub fn add(&mut self, other: &Tokens) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
    }

    /// What is left of `self` once `other` is taken out, never below 0.
    pub fn less(&self, other: &Tokens) -> Tokens {
        Tokens {
            input: self.input.saturating_sub(other.input),
            output: self.output.saturating_sub(other.output),
            cache_read: self.cache_read.saturating_sub(other.cache_read),
            cache_write: self.cache_write.saturating_sub(other.cache_write),
        }
    }

    pub fn is_zero(&self) -> bool {
        self.total() == 0
    }
}

/// A turn's usage split three ways, as the engine split it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parts {
    pub own: Tokens,
    pub side: Tokens,
    pub delegates: Tokens,
}

/// Where a row's turn or task ran, and who it was for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub instance: String,
    pub session_id: String,
    pub space: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnRow {
    /// When it settled.
    pub ts: u64,
    #[serde(flatten)]
    pub at: Place,
    pub turn_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initiator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_calls: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<u64>,
    pub usage: Tokens,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breakdown: Option<Parts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
    #[serde(default)]
    pub compactions: u32,
    #[serde(default)]
    pub provider_switches: u32,
    /// The error's kind, or its code, for a turn that failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StepRow {
    /// When its turn settled.
    pub ts: u64,
    #[serde(flatten)]
    pub at: Place,
    pub turn_id: String,
    pub step: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    pub attempts: u32,
    pub usage: Tokens,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolRow {
    /// When its turn settled.
    pub ts: u64,
    #[serde(flatten)]
    pub at: Place,
    pub turn_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_error: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskRow {
    /// When it finished.
    pub ts: u64,
    #[serde(flatten)]
    pub at: Place,
    pub task_id: String,
    pub kind: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_session: Option<String>,
    /// A tool call of a turn started it: what it used while that turn ran is in the turn's usage.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_turn: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub usage: Tokens,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
}

/// One line of the ledger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "row", rename_all = "snake_case")]
pub enum Row {
    Turn(TurnRow),
    Step(StepRow),
    Tool(ToolRow),
    Task(TaskRow),
    /// The feed lost this many records here.
    Dropped { ts: u64, n: u64 },
}

impl Row {
    pub fn ts(&self) -> u64 {
        match self {
            Row::Turn(r) => r.ts,
            Row::Step(r) => r.ts,
            Row::Tool(r) => r.ts,
            Row::Task(r) => r.ts,
            Row::Dropped { ts, .. } => *ts,
        }
    }
}

/// Where each session's turns last ran: what a task of it, whose record does not say, is put under.
#[derive(Default)]
pub struct Places(HashMap<(String, String), Place>);

/// How many sessions' places are kept before they are forgotten all at once.
const PLACES_KEPT: usize = 4096;

impl Places {
    fn of_turn(&mut self, turn: &TurnRecord) -> Place {
        let place = Place {
            instance: turn.instance.clone(),
            session_id: turn.session_id.clone(),
            space: turn.space.clone(),
            scene: turn.scene_layer.clone(),
            project: turn.project_root.clone(),
            origin: turn.origin.clone(),
        };
        if self.0.len() >= PLACES_KEPT {
            self.0.clear();
        }
        self.0.insert((turn.instance.clone(), turn.session_id.clone()), place.clone());
        place
    }

    fn of_task(&self, task: &TaskRecord) -> Place {
        match self.0.get(&(task.instance.clone(), task.session_id.clone())) {
            Some(place) => Place { space: task.space.clone(), ..place.clone() },
            None => Place {
                instance: task.instance.clone(),
                session_id: task.session_id.clone(),
                space: task.space.clone(),
                ..Place::default()
            },
        }
    }
}

/// The rows a record is split into.
pub fn rows_of(record: &SessionRecord, places: &mut Places) -> Vec<Row> {
    match record {
        SessionRecord::Turn(turn) => turn_rows(turn, places),
        SessionRecord::Task(task) => vec![Row::Task(TaskRow {
            ts: task.ended_ms,
            at: places.of_task(task),
            task_id: task.task_id.clone(),
            kind: task.kind.clone(),
            status: task.status.clone(),
            agent_session: task.agent_session.clone(),
            in_turn: task.tool_use_id.is_some(),
            provider: task.provider.clone(),
            model: task.model.clone(),
            usage: Tokens::of(&task.usage),
            ms: task.ms,
        })],
        _ => Vec::new(),
    }
}

fn turn_rows(turn: &TurnRecord, places: &mut Places) -> Vec<Row> {
    let at = places.of_turn(turn);
    let ts = turn.ended_ms;
    let breakdown = turn.usage_breakdown.as_ref().filter(|b| b.is_object()).map(|b| Parts {
        own: Tokens::of(&b["own"]),
        side: Tokens::of(&b["side"]),
        delegates: Tokens::of(&b["delegates"]),
    });
    let error = turn.error.as_ref().map(|e| match (&e.kind, e.code) {
        (Some(kind), _) => kind.clone(),
        (None, Some(code)) => code.to_string(),
        (None, None) => "error".to_string(),
    });
    let mut rows = vec![Row::Turn(TurnRow {
        ts,
        at: at.clone(),
        turn_id: turn.turn_id.clone(),
        started_ms: turn.started_ms,
        initiator: turn.initiator.clone(),
        stop_reason: turn.stop_reason.clone(),
        api_calls: turn.api_calls,
        tool_calls: turn.tool_calls,
        usage: Tokens::of(&turn.usage),
        breakdown,
        context_tokens: turn.context_tokens,
        compactions: turn.compactions.len() as u32,
        provider_switches: turn.provider_switches.len() as u32,
        error,
        partial: turn.partial,
    })];
    rows.extend(turn.steps.iter().map(|step| {
        Row::Step(StepRow {
            ts,
            at: at.clone(),
            turn_id: turn.turn_id.clone(),
            step: step.step,
            ms: step.ms,
            attempts: step.attempts,
            usage: Tokens::of(&step.usage),
            provider: step.provider.clone(),
            model: step.model.clone(),
        })
    }));
    rows.extend(turn.tools.iter().map(|tool| {
        Row::Tool(ToolRow {
            ts,
            at: at.clone(),
            turn_id: turn.turn_id.clone(),
            name: tool.name.clone(),
            is_error: tool.is_error,
            ms: tool.ms,
        })
    }));
    rows
}

fn last_byte(path: &Path) -> Option<u8> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = fs::File::open(path).ok()?;
    file.seek(SeekFrom::End(-1)).ok()?;
    let mut byte = [0u8; 1];
    file.read_exact(&mut byte).ok()?;
    Some(byte[0])
}

/// The ledger's files, and the one lock that appending and rewriting them take.
pub struct Ledger {
    dir: PathBuf,
    lock: Mutex<()>,
    /// Each file's parsed rows, kept while its size and modification time stay: the home page asks
    /// for several tables over the same files.
    parsed: Mutex<HashMap<PathBuf, Parsed>>,
    /// Files parsed from disk since this ledger was made.
    parses: std::sync::atomic::AtomicU64,
}

struct Parsed {
    modified: Option<std::time::SystemTime>,
    len: u64,
    rows: std::sync::Arc<Vec<Row>>,
}

/// What [`Ledger::clear`] took out.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Cleared {
    pub files: usize,
    pub rows: usize,
}

impl Ledger {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into(), lock: Mutex::new(()), parsed: Mutex::new(HashMap::new()), parses: std::sync::atomic::AtomicU64::new(0) }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, day: i64) -> PathBuf {
        self.dir.join(format!("{}.jsonl", day::date(day)))
    }

    fn held(&self) -> std::sync::MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Append rows, each to the file of its UTC day.
    pub fn append(&self, rows: &[Row]) -> std::io::Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let _held = self.held();
        fs::create_dir_all(&self.dir)?;
        let mut by_day: Vec<(i64, String)> = Vec::new();
        for row in rows {
            let line = serde_json::to_string(row).map_err(std::io::Error::other)?;
            let day = day::day_of(row.ts(), 0);
            match by_day.iter_mut().find(|(d, _)| *d == day) {
                Some((_, text)) => {
                    text.push_str(&line);
                    text.push('\n');
                }
                None => by_day.push((day, format!("{line}\n"))),
            }
        }
        for (day, text) in by_day {
            let path = self.path(day);
            // A line a crash left half written ends where this one starts.
            let broken = last_byte(&path).is_some_and(|b| b != b'\n');
            let mut file = OpenOptions::new().create(true).append(true).open(path)?;
            if broken {
                file.write_all(b"\n")?;
            }
            file.write_all(text.as_bytes())?;
        }
        Ok(())
    }

    /// The ledger's files by their day, oldest first.
    pub fn files(&self) -> Vec<(i64, PathBuf)> {
        let Ok(entries) = fs::read_dir(&self.dir) else { return Vec::new() };
        let mut files: Vec<(i64, PathBuf)> = entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let day = day::parse(name.strip_suffix(".jsonl")?)?;
                Some((day, e.path()))
            })
            .collect();
        files.sort();
        files
    }

    /// Every row from `since_ms` to `until_ms`, both included, oldest file first. A line that does
    /// not read (one being written, one from another version) is passed over. A file read before
    /// and not changed since is not parsed again.
    pub fn read(&self, since_ms: u64, until_ms: u64) -> Vec<Row> {
        let (first, last) = (day::day_of(since_ms, 0), day::day_of(until_ms, 0));
        let mut rows = Vec::new();
        let files = self.files();
        for (_, path) in files.iter().filter(|(d, _)| (first..=last).contains(d)) {
            let Some(parsed) = self.parsed_rows(path) else { continue };
            rows.extend(parsed.iter().filter(|row| (since_ms..=until_ms).contains(&row.ts())).cloned());
        }
        // Files that are gone are not kept.
        let mut cache = self.parsed.lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() > files.len() {
            cache.retain(|path, _| files.iter().any(|(_, p)| p == path));
        }
        rows
    }

    fn parsed_rows(&self, path: &Path) -> Option<std::sync::Arc<Vec<Row>>> {
        let meta = fs::metadata(path).ok()?;
        let (modified, len) = (meta.modified().ok(), meta.len());
        {
            let cache = self.parsed.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(hit) = cache.get(path).filter(|p| p.len == len && p.modified == modified && modified.is_some()) {
                return Some(hit.rows.clone());
            }
        }
        let file = fs::File::open(path).ok()?;
        self.parses.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut rows = Vec::new();
        for line in BufReader::new(file).lines() {
            let Ok(line) = line else { break };
            if let Ok(row) = serde_json::from_str::<Row>(&line) {
                rows.push(row);
            }
        }
        let rows = std::sync::Arc::new(rows);
        self.parsed.lock().unwrap_or_else(|e| e.into_inner()).insert(path.to_path_buf(), Parsed { modified, len, rows: rows.clone() });
        Some(rows)
    }

    /// How many files have been parsed from disk, as opposed to answered from what was kept.
    pub fn files_parsed(&self) -> u64 {
        self.parses.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// When the oldest row kept was written: since when the ledger has a record.
    pub fn since(&self) -> Option<u64> {
        let (_, path) = self.files().into_iter().next()?;
        let file = fs::File::open(path).ok()?;
        BufReader::new(file)
            .lines()
            .map_while(Result::ok)
            .find_map(|line| serde_json::from_str::<Row>(&line).ok())
            .map(|row| row.ts())
    }

    /// How many files, and how many bytes in all.
    pub fn size(&self) -> (usize, u64) {
        let files = self.files();
        let bytes = files.iter().filter_map(|(_, p)| fs::metadata(p).ok()).map(|m| m.len()).sum();
        (files.len(), bytes)
    }

    /// Delete the files of the days before the last `keep_days` UTC days up to `today`.
    pub fn expire(&self, today: i64, keep_days: u32) -> usize {
        let _held = self.held();
        let oldest = today - keep_days.max(1) as i64 + 1;
        let mut removed = 0;
        for (_, path) in self.files().into_iter().filter(|(d, _)| *d < oldest) {
            match fs::remove_file(&path) {
                Ok(()) => removed += 1,
                Err(e) => tracing::warn!(path = %path.display(), error = %e, "an expired ledger file was not deleted"),
            }
        }
        removed
    }

    /// Delete every row before `before` (ms since the epoch), or every row when none is given.
    pub fn clear(&self, before: Option<u64>) -> std::io::Result<Cleared> {
        let _held = self.held();
        let mut cleared = Cleared::default();
        let cut = before.map(|ms| day::day_of(ms, 0));
        for (day, path) in self.files() {
            match cut {
                Some(cut) if day > cut => continue,
                Some(cut) if day == cut => {
                    let before = before.unwrap_or(0);
                    let text = fs::read_to_string(&path)?;
                    let (mut kept, mut gone) = (String::new(), 0);
                    for line in text.lines() {
                        match serde_json::from_str::<Row>(line) {
                            Ok(row) if row.ts() < before => gone += 1,
                            _ => {
                                kept.push_str(line);
                                kept.push('\n');
                            }
                        }
                    }
                    cleared.rows += gone;
                    if kept.is_empty() {
                        fs::remove_file(&path)?;
                        cleared.files += 1;
                    } else if gone > 0 {
                        let next = path.with_extension("jsonl.next");
                        fs::write(&next, kept)?;
                        fs::rename(&next, &path)?;
                    }
                }
                _ => {
                    cleared.rows += fs::read_to_string(&path).map(|t| t.lines().count()).unwrap_or(0);
                    fs::remove_file(&path)?;
                    cleared.files += 1;
                }
            }
        }
        Ok(cleared)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use harnix_ext::{StepRecord, ToolRecord};
    use serde_json::json;

    use super::*;

    pub(crate) const DAY: u64 = day::DAY_MS as u64;

    pub(crate) fn turn(session: &str, turn: &str, ended_ms: u64) -> TurnRecord {
        let mut record = TurnRecord::new("main", session, turn);
        record.space = "sessions".into();
        record.ended_ms = ended_ms;
        record.started_ms = Some(ended_ms - 1000);
        record
    }

    #[test]
    fn a_turn_is_split_into_its_turn_steps_and_tools() {
        let mut record = turn("s1", "t1", 5 * DAY + 10);
        record.project_root = Some("/home/me/repo".into());
        record.origin = Some("device".into());
        record.usage = json!({"input_tokens": 10, "output_tokens": 4, "cache_read_input_tokens": 100});
        record.usage_breakdown = Some(json!({"own": {"input_tokens": 8}, "side": {"input_tokens": 2}, "delegates": {}}));
        record.api_calls = Some(2);
        let mut step = StepRecord::new(0);
        step.usage = json!({"input_tokens": 8, "output_tokens": 4});
        step.model = Some("m1".into());
        step.ms = Some(700);
        record.steps.push(step);
        let mut tool = ToolRecord::new("u1", "Read");
        tool.ms = Some(30);
        tool.is_error = Some(false);
        record.tools.push(tool);
        let mut places = Places::default();
        let rows = rows_of(&SessionRecord::Turn(record), &mut places);
        assert_eq!(rows.len(), 3);
        let Row::Turn(t) = &rows[0] else { panic!("{rows:?}") };
        assert_eq!((t.usage.total(), t.at.project.as_deref(), t.breakdown.unwrap().side.input), (114, Some("/home/me/repo"), 2));
        let line = serde_json::to_value(&rows[1]).unwrap();
        assert_eq!(line["row"], "step");
        assert_eq!((line["model"].as_str(), line["session_id"].as_str(), line["ts"].as_u64()), (Some("m1"), Some("s1"), Some(5 * DAY + 10)));
        assert!(matches!(&rows[2], Row::Tool(r) if r.name == "Read" && r.ms == Some(30)));

        // A task of the session is put where its turns ran.
        let mut task = TaskRecord::new("main", "s1", "k1");
        task.space = "sessions".into();
        task.usage = json!({"output_tokens": 5});
        task.ended_ms = 5 * DAY + 20;
        let rows = rows_of(&SessionRecord::Task(task), &mut places);
        let Row::Task(k) = &rows[0] else { panic!() };
        assert_eq!((k.at.project.as_deref(), k.in_turn, k.usage.output), (Some("/home/me/repo"), false, 5));
    }

    #[test]
    fn rows_go_to_their_days_file_and_are_read_back_in_a_window() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::new(dir.path().join("ledger"));
        assert_eq!(ledger.since(), None);
        let rows = [Row::Dropped { ts: 3 * DAY + 5, n: 2 }, Row::Dropped { ts: 4 * DAY, n: 1 }, Row::Dropped { ts: 4 * DAY + 9, n: 3 }];
        ledger.append(&rows).unwrap();
        let names: Vec<String> = ledger.files().iter().map(|(_, p)| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["1970-01-04.jsonl", "1970-01-05.jsonl"]);
        assert_eq!(ledger.read(0, u64::MAX), rows);
        assert_eq!(ledger.read(4 * DAY + 1, 5 * DAY), rows[2..]);
        assert_eq!(ledger.since(), Some(3 * DAY + 5));
        // A line half written is passed over.
        fs::OpenOptions::new().append(true).open(&ledger.files()[1].1).unwrap().write_all(b"{\"row\":\"dro").unwrap();
        assert_eq!(ledger.read(0, u64::MAX).len(), 3);
        // And the next row is a line of its own.
        ledger.append(&[Row::Dropped { ts: 4 * DAY + 10, n: 1 }]).unwrap();
        assert_eq!(ledger.read(0, u64::MAX).len(), 4);
    }

    #[test]
    fn expiry_keeps_the_last_days_and_clear_takes_out_what_is_before() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::new(dir.path());
        let rows: Vec<Row> = (0..6).map(|d| Row::Dropped { ts: d * DAY + 100, n: 1 }).collect();
        ledger.append(&rows).unwrap();
        // Keeping 4 days up to day 5: days 2..=5.
        assert_eq!(ledger.expire(5, 4), 2);
        assert_eq!(ledger.files().iter().map(|(d, _)| *d).collect::<Vec<_>>(), [2, 3, 4, 5]);
        ledger.append(&[Row::Dropped { ts: 3 * DAY + 200, n: 1 }]).unwrap();
        // Before day 3 at 150 ms: day 2 whole, and day 3's first row.
        assert_eq!(ledger.clear(Some(3 * DAY + 150)).unwrap(), Cleared { files: 1, rows: 2 });
        assert_eq!(ledger.read(0, u64::MAX).iter().map(Row::ts).collect::<Vec<_>>(), [3 * DAY + 200, 4 * DAY + 100, 5 * DAY + 100]);
        assert_eq!(ledger.clear(None).unwrap(), Cleared { files: 3, rows: 3 });
        assert!(ledger.files().is_empty());
        assert_eq!(ledger.size(), (0, 0));
    }

    #[test]
    fn a_file_read_before_and_unchanged_is_not_parsed_again() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::new(dir.path());
        let mut places = Places::default();
        ledger.append(&rows_of(&SessionRecord::Turn(turn("s1", "t1", 5 * DAY + 1000)), &mut places)).unwrap();
        ledger.append(&rows_of(&SessionRecord::Turn(turn("s1", "t2", 6 * DAY + 1000)), &mut places)).unwrap();
        let first = ledger.read(0, u64::MAX);
        assert_eq!(ledger.files_parsed(), 2);
        assert_eq!(ledger.read(0, u64::MAX), first);
        assert_eq!(ledger.files_parsed(), 2, "six queries over the same files read them once");
        // Appended to: that file is read again, the other is not.
        ledger.append(&rows_of(&SessionRecord::Turn(turn("s1", "t3", 6 * DAY + 2000)), &mut places)).unwrap();
        assert!(ledger.read(0, u64::MAX).len() > first.len());
        assert_eq!(ledger.files_parsed(), 3);
        // Cleared: what is gone is gone.
        ledger.clear(None).unwrap();
        assert!(ledger.read(0, u64::MAX).is_empty());
    }
}
