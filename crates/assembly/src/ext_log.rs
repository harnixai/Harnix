//! Each extension's log: what this process logged as one extension's, the newest lines kept in a
//! ring bounded per extension and in all (`harnix.extensions.log`, which a device reads through `observability.extensions.log`).
//!
//! A line is an extension's when the event names it — the `extension` field (the host's lines
//! about it, and its process's stderr, `stream = "stderr"`), or `package` (a WebAssembly package's
//! log and its carrier's lines about it) — or when it was logged inside the span the host opens
//! around everything the extension is asked to do ([`harnix_kernel::EXTENSION_SPAN`]): a call, a
//! topic, its start and stop. Work an extension spawns itself is outside that span unless it
//! carries it along. Kept apart from the process's own log and its filter: `RUST_LOG` does not
//! decide what an extension's log holds.
//!
//! A line is keyed by the spans it was logged in ([`Keys`]): the method call (`call`), and for a
//! call of an extension's tool the session, its turn and the model's tool use (`session`, `turn`,
//! `tool_use`). Each key is the innermost span's that has it: a call one extension makes from its
//! tool into another is the other's call, still in the tool's turn.

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::sync::{Arc, LazyLock, Mutex};

use harnix_contract::wire::{ExtensionLog, ExtensionLogCount, ExtensionLogLine, ExtensionLogOrigin};
use harnix_contract::RpcError;
use harnix_kernel::{CallContext, Handler, Rpc, EXTENSION_SPAN};
use serde_json::Value;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id};
use tracing::{Event, Level, Metadata, Subscriber};
use tracing_subscriber::filter::{FilterFn, Filtered};
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::registry::LookupSpan;

/// Lines kept of one extension.
pub const PER_EXTENSION: usize = 500;
/// Lines kept in all: past it, the oldest of any extension goes first.
pub const TOTAL: usize = 4000;
/// Bytes kept of one line's message.
pub const LINE_BYTES: usize = 2048;
/// The most lines one read answers.
pub const READ_MAX: usize = 1000;
/// Lines one read answers when it names no `limit`.
const READ_DEFAULT: usize = 500;

/// This process's extension log: one for the process, as its log is.
pub(crate) static LOG: LazyLock<Arc<ExtLog>> = LazyLock::new(|| Arc::new(ExtLog::default()));

/// The ring.
#[derive(Default)]
pub(crate) struct ExtLog {
    ring: Mutex<Ring>,
    /// Where the lines are also written, when the profile says (`[diagnostics] log_dir`).
    sink: Mutex<Option<Sink>>,
}

/// How many days of files the sink keeps, today's among them.
pub const KEEP_DAYS: i64 = 7;

/// The extensions' log as files: `extensions-<YYYY-MM-DD>.log` (UTC), a JSON line each, the file
/// of a new day started as the day turns over and the ones past [`KEEP_DAYS`] deleted then.
struct Sink {
    dir: std::path::PathBuf,
    open: Option<(i64, std::fs::File)>,
}

impl Sink {
    fn write(&mut self, day: i64, line: &str) {
        use std::io::Write as _;
        if self.open.as_ref().is_none_or(|(d, _)| *d != day) {
            self.open = None;
            if std::fs::create_dir_all(&self.dir).is_err() {
                return;
            }
            prune(&self.dir, day);
            let path = self.dir.join(file_name(day));
            match std::fs::OpenOptions::new().create(true).append(true).open(path) {
                Ok(file) => self.open = Some((day, file)),
                Err(_) => return,
            }
        }
        if let Some((_, file)) = &mut self.open {
            // A write that fails is no reason to log about logging: the ring still has the line.
            let _ = writeln!(file, "{line}");
        }
    }
}

/// A day's file name, by the days since the epoch.
fn file_name(day: i64) -> String {
    let (y, m, d) = civil(day);
    format!("extensions-{y:04}-{m:02}-{d:02}.log")
}

/// The day (days since the epoch) a file name is of, if it is one of the sink's.
fn day_of_file(name: &str) -> Option<i64> {
    let date = name.strip_prefix("extensions-")?.strip_suffix(".log")?;
    let mut parts = date.split('-');
    let (y, m, d) = (parts.next()?.parse::<i64>().ok()?, parts.next()?.parse::<i64>().ok()?, parts.next()?.parse::<i64>().ok()?);
    (parts.next().is_none() && (1..=12).contains(&m) && (1..=31).contains(&d)).then(|| days_from_civil(y, m, d))
}

/// The sink's files older than [`KEEP_DAYS`] days before `today`, deleted; nothing else in the
/// directory is touched.
fn prune(dir: &std::path::Path, today: i64) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if day_of_file(&name.to_string_lossy()).is_some_and(|d| d <= today - KEEP_DAYS) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Year, month and day of a count of days since 1970-01-01 (the proleptic Gregorian calendar).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[derive(Default)]
struct Ring {
    /// The last `seq` given.
    last: u64,
    dropped: u64,
    total: usize,
    by: BTreeMap<String, VecDeque<ExtensionLogLine>>,
}

/// What a line is keyed by, from the spans it was logged in.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Keys {
    pub call_id: Option<String>,
    pub session_id: Option<String>,
    pub turn_id: Option<String>,
    pub tool_use_id: Option<String>,
}

impl Keys {
    /// What `outer` says that these do not: these are the inner span's.
    fn under(&mut self, outer: &Keys) {
        for (key, theirs) in [
            (&mut self.call_id, &outer.call_id),
            (&mut self.session_id, &outer.session_id),
            (&mut self.turn_id, &outer.turn_id),
            (&mut self.tool_use_id, &outer.tool_use_id),
        ] {
            if key.is_none() {
                key.clone_from(theirs);
            }
        }
    }
}

/// What one read asks for.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Query {
    pub extension: Option<String>,
    /// Only lines keyed by this session, and by this turn.
    pub session_id: Option<String>,
    pub turn_id: Option<String>,
    /// The least severe level wanted.
    pub level: Option<Level>,
    /// Only lines after this `seq`.
    pub after: u64,
    pub limit: usize,
}

impl ExtLog {
    /// One line of `extension`'s, cut to [`LINE_BYTES`]; the oldest let go past the bounds.
    #[cfg(test)]
    pub(crate) fn push(&self, extension: &str, level: Level, origin: ExtensionLogOrigin, target: &str, message: String) {
        self.push_keyed(extension, level, origin, target, message, Keys::default())
    }

    /// Also write what is logged from now on to `dir`, a file a day (`[diagnostics] log_dir`).
    pub(crate) fn to_dir(&self, dir: &std::path::Path) {
        *self.sink.lock().unwrap_or_else(|e| e.into_inner()) = Some(Sink { dir: dir.to_path_buf(), open: None });
    }

    /// One line of `extension`'s, keyed by `keys`.
    pub(crate) fn push_keyed(
        &self,
        extension: &str,
        level: Level,
        origin: ExtensionLogOrigin,
        target: &str,
        message: String,
        keys: Keys,
    ) {
        let mut ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        ring.last += 1;
        let line = ExtensionLogLine {
            seq: ring.last,
            at_ms: now_ms(),
            extension: extension.to_string(),
            level: level.as_str().to_ascii_lowercase(),
            origin,
            target: target.to_string(),
            message: cut(message),
            call_id: keys.call_id,
            session_id: keys.session_id,
            turn_id: keys.turn_id,
            tool_use_id: keys.tool_use_id,
        };
        self.write_out(&line);
        let lines = ring.by.entry(extension.to_string()).or_default();
        lines.push_back(line);
        let over = lines.len() > PER_EXTENSION;
        if over {
            lines.pop_front();
        }
        match over {
            true => ring.dropped += 1,
            false => ring.total += 1,
        }
        while ring.total > TOTAL {
            let oldest = ring
                .by
                .iter()
                .filter_map(|(id, lines)| lines.front().map(|l| (l.seq, id.clone())))
                .min()
                .map(|(_, id)| id);
            let Some(id) = oldest else { break };
            if let Some(lines) = ring.by.get_mut(&id) {
                lines.pop_front();
                if lines.is_empty() {
                    ring.by.remove(&id);
                }
            }
            ring.total -= 1;
            ring.dropped += 1;
        }
    }

    fn write_out(&self, line: &ExtensionLogLine) {
        let mut sink = self.sink.lock().unwrap_or_else(|e| e.into_inner());
        if let (Some(sink), Ok(text)) = (sink.as_mut(), serde_json::to_string(line)) {
            sink.write((line.at_ms / 86_400_000) as i64, &text);
        }
    }

    /// The lines `query` asks for, oldest first: the newest `limit` of those after its `after`.
    pub(crate) fn read(&self, query: &Query) -> ExtensionLog {
        let ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        let wanted = |line: &&ExtensionLogLine| {
            line.seq > query.after
                && query.session_id.as_ref().is_none_or(|s| line.session_id.as_ref() == Some(s))
                && query.turn_id.as_ref().is_none_or(|t| line.turn_id.as_ref() == Some(t))
                && query.level.is_none_or(|least| level_of(&line.level).is_some_and(|l| l <= least))
        };
        let mut lines: Vec<ExtensionLogLine> = match &query.extension {
            Some(id) => ring.by.get(id).into_iter().flatten().filter(wanted).cloned().collect(),
            None => ring.by.values().flatten().filter(wanted).cloned().collect(),
        };
        lines.sort_by_key(|l| l.seq);
        let limit = query.limit.clamp(1, READ_MAX);
        if lines.len() > limit {
            lines.drain(..lines.len() - limit);
        }
        ExtensionLog {
            lines,
            last: ring.last,
            extensions: ring.by.iter().map(|(id, lines)| ExtensionLogCount { extension: id.clone(), lines: lines.len() }).collect(),
            dropped: ring.dropped,
        }
    }
}

/// A read's parameters: `{extension?, session_id?, turn_id?, level?, after?, limit?}`.
pub(crate) fn query(params: &Value) -> Result<Query, RpcError> {
    let id = |key: &str, what: &str| match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(id)) if !id.is_empty() => Ok(Some(id.clone())),
        Some(_) => Err(RpcError::invalid_params(format!("`{key}` is {what}"))),
    };
    let extension = id("extension", "an extension's id")?;
    let session_id = id("session_id", "a session's id")?;
    let turn_id = id("turn_id", "a turn's id")?;
    let level = match params.get("level") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) => Some(
            level_of(name).ok_or_else(|| RpcError::invalid_params("`level` is one of error, warn, info, debug, trace"))?,
        ),
        Some(_) => return Err(RpcError::invalid_params("`level` is one of error, warn, info, debug, trace")),
    };
    let number = |key: &str| match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or_else(|| RpcError::invalid_params(format!("`{key}` is a whole number"))),
    };
    Ok(Query {
        extension,
        session_id,
        turn_id,
        level,
        after: number("after")?.unwrap_or(0),
        limit: number("limit")?.map_or(READ_DEFAULT, |n| n.min(READ_MAX as u64) as usize),
    })
}

fn level_of(name: &str) -> Option<Level> {
    name.parse().ok()
}

/// What a line keeps of its message.
fn cut(mut message: String) -> String {
    if message.len() > LINE_BYTES {
        let mut at = LINE_BYTES;
        while !message.is_char_boundary(at) {
            at -= 1;
        }
        message.truncate(at);
        message.push('…');
    }
    message
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// `harnix.extensions.log`: the ring, read.
pub(crate) struct Read(pub Arc<ExtLog>);

#[async_trait::async_trait]
impl Handler for Read {
    async fn call(&self, _: CallContext, params: Value) -> Rpc<Value> {
        let query = query(&params)?;
        Ok(serde_json::to_value(self.0.read(&query)).unwrap_or(Value::Null))
    }
}

/* ── capture ────────────────────────────────────────────────────────────── */

/// What [`wanted`] is, as the filter holds it.
type Wanted = fn(&Metadata<'_>) -> bool;

/// The layer that fills the ring, with its own filter: the extension spans, and the events at
/// `info` and above — and any that names an extension, whatever its level.
pub(crate) fn layer<S>(log: Arc<ExtLog>) -> Filtered<Capture, FilterFn<Wanted>, S>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    Capture { log }.with_filter(FilterFn::new(wanted as Wanted))
}

fn wanted(meta: &Metadata<'_>) -> bool {
    if meta.is_span() {
        return meta.name() == EXTENSION_SPAN;
    }
    *meta.level() <= Level::INFO || meta.fields().field("extension").is_some() || meta.fields().field("package").is_some()
}

/// Fills the ring from what is logged.
pub(crate) struct Capture {
    log: Arc<ExtLog>,
}

/// The extension an [`EXTENSION_SPAN`] is about, and what it keys a line by, kept on the span.
struct Owner {
    extension: String,
    keys: Keys,
}

impl<S> Layer<S> for Capture
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        if attrs.metadata().name() != EXTENSION_SPAN {
            return;
        }
        let mut fields = SpanFields::default();
        attrs.record(&mut fields);
        if let (Some(extension), Some(span)) = (fields.extension, ctx.span(id)) {
            span.extensions_mut().insert(Owner { extension, keys: fields.keys });
        }
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        // The extension spans it was logged in, innermost first: the innermost is whose it is (a
        // call one extension makes into another is the other's while it answers), and each key
        // is the innermost's that has one.
        let mut within: Option<String> = None;
        let mut keys = Keys::default();
        if let Some(scope) = ctx.event_scope(event) {
            for span in scope {
                if let Some(owner) = span.extensions().get::<Owner>() {
                    within.get_or_insert_with(|| owner.extension.clone());
                    keys.under(&owner.keys);
                }
            }
        }
        let (owner, origin) = match (fields.extension.take(), fields.package.take(), within) {
            (Some(id), _, _) if fields.stderr => (id, ExtensionLogOrigin::Process),
            (Some(id), _, _) => (id, ExtensionLogOrigin::Host),
            (None, Some(package), _) => (package, ExtensionLogOrigin::Package),
            (None, None, Some(id)) => (id, ExtensionLogOrigin::Call),
            (None, None, None) => return,
        };
        let meta = event.metadata();
        self.log.push_keyed(&owner, *meta.level(), origin, meta.target(), fields.text(), keys);
    }
}

/// An extension span's fields: whose it is, and the keys it gives a line.
#[derive(Default)]
struct SpanFields {
    extension: Option<String>,
    keys: Keys,
}

impl SpanFields {
    fn put(&mut self, field: &Field, value: String) {
        let key = match field.name() {
            "extension" => &mut self.extension,
            "call" => &mut self.keys.call_id,
            "session" => &mut self.keys.session_id,
            "turn" => &mut self.keys.turn_id,
            "tool_use" => &mut self.keys.tool_use_id,
            _ => return,
        };
        if !value.is_empty() {
            *key = Some(value);
        }
    }
}

impl Visit for SpanFields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.put(field, value.to_string());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.put(field, format!("{value:?}"));
    }
}

/// An event's fields, as a line: the message, then the rest as `name=value`; the ones that say
/// whose it is taken out.
#[derive(Default)]
struct Fields {
    message: String,
    rest: String,
    extension: Option<String>,
    package: Option<String>,
    stderr: bool,
}

impl Fields {
    fn text(self) -> String {
        match (self.message.is_empty(), self.rest.is_empty()) {
            (_, true) => self.message,
            (true, false) => self.rest,
            (false, false) => format!("{} {}", self.message, self.rest),
        }
    }

    fn put(&mut self, field: &Field, value: String) {
        match field.name() {
            "message" => self.message = value,
            "extension" => self.extension = Some(value),
            "package" => self.package = Some(value),
            "stream" => self.stderr = value == "stderr",
            // Whose process it was: the line is the extension's whatever its pid.
            "pid" => {}
            name => {
                if !self.rest.is_empty() {
                    self.rest.push(' ');
                }
                let _ = write!(self.rest, "{name}={value}");
            }
        }
    }
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.put(field, value.to_string());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.put(field, format!("{value:?}"));
    }
}

#[cfg(test)]
mod tests {
    use tracing_subscriber::layer::SubscriberExt;

    use super::*;

    fn push(log: &ExtLog, ext: &str, n: usize) {
        for i in 0..n {
            log.push(ext, Level::INFO, ExtensionLogOrigin::Call, "t", format!("{ext} {i}"));
        }
    }

    fn all() -> Query {
        Query { limit: READ_MAX, ..Query::default() }
    }

    #[test]
    fn one_extension_keeps_its_newest_lines() {
        let log = ExtLog::default();
        push(&log, "chatty", PER_EXTENSION + 7);
        let read = log.read(&all());
        assert_eq!(read.extensions, [ExtensionLogCount { extension: "chatty".into(), lines: PER_EXTENSION }]);
        assert_eq!(read.dropped, 7);
        assert_eq!(read.last, (PER_EXTENSION + 7) as u64);
        let first = log.read(&Query { limit: 1, extension: Some("chatty".into()), ..Query::default() });
        assert_eq!(first.lines[0].message, format!("chatty {}", PER_EXTENSION + 6), "the newest of what is asked");
    }

    #[test]
    fn past_the_total_the_oldest_of_any_extension_goes_first() {
        let log = ExtLog::default();
        push(&log, "early", 10);
        let others = TOTAL / PER_EXTENSION;
        for n in 0..others {
            push(&log, &format!("x{n:02}"), PER_EXTENSION);
        }
        let read = log.read(&all());
        let total: usize = read.extensions.iter().map(|c| c.lines).sum();
        assert_eq!(total, TOTAL);
        assert!(read.extensions.iter().all(|c| c.extension != "early"), "the oldest lines were the early extension's");
        assert_eq!(read.dropped, 10);
    }

    #[test]
    fn a_read_filters_by_extension_level_and_seq() {
        let log = ExtLog::default();
        log.push("a", Level::ERROR, ExtensionLogOrigin::Host, "t", "a broke".into());
        log.push("b", Level::DEBUG, ExtensionLogOrigin::Package, "t", "b detail".into());
        log.push("a", Level::INFO, ExtensionLogOrigin::Call, "t", "a fine".into());
        let messages = |q: Query| log.read(&q).lines.into_iter().map(|l| l.message).collect::<Vec<_>>();
        assert_eq!(messages(all()), ["a broke", "b detail", "a fine"]);
        assert_eq!(messages(Query { extension: Some("a".into()), ..all() }), ["a broke", "a fine"]);
        assert_eq!(messages(Query { level: Some(Level::WARN), ..all() }), ["a broke"]);
        assert_eq!(messages(Query { level: Some(Level::INFO), ..all() }), ["a broke", "a fine"]);
        assert_eq!(messages(Query { after: 2, ..all() }), ["a fine"]);
        assert!(messages(Query { extension: Some("nobody".into()), ..all() }).is_empty());
        assert_eq!(log.read(&all()).lines[0].level, "error");
    }

    #[test]
    fn a_read_filters_by_session_and_turn() {
        let log = ExtLog::default();
        let keyed = |session: &str, turn: Option<&str>| Keys {
            session_id: Some(session.into()),
            turn_id: turn.map(str::to_string),
            ..Keys::default()
        };
        log.push_keyed("a", Level::INFO, ExtensionLogOrigin::Call, "t", "s1 t1".into(), keyed("s1", Some("t1")));
        log.push_keyed("a", Level::INFO, ExtensionLogOrigin::Call, "t", "s1 t2".into(), keyed("s1", Some("t2")));
        log.push_keyed("a", Level::INFO, ExtensionLogOrigin::Call, "t", "s2 idle".into(), keyed("s2", None));
        log.push("a", Level::INFO, ExtensionLogOrigin::Call, "t", "nobody's".into());
        let messages = |q: Query| log.read(&q).lines.into_iter().map(|l| l.message).collect::<Vec<_>>();
        assert_eq!(messages(Query { session_id: Some("s1".into()), ..all() }), ["s1 t1", "s1 t2"]);
        assert_eq!(messages(Query { turn_id: Some("t2".into()), ..all() }), ["s1 t2"]);
        assert_eq!(messages(Query { session_id: Some("s2".into()), turn_id: Some("t1".into()), ..all() }), Vec::<String>::new());
        // What a line is not keyed by is left out of it on the wire.
        let wire = serde_json::to_value(&log.read(&all()).lines[3]).unwrap();
        assert!(wire.get("session_id").is_none() && wire.get("call_id").is_none(), "{wire}");
    }

    /// Each key of a line is the innermost span's that has one: a call an extension's tool makes
    /// into another extension is the other's call, in the tool's session and turn.
    #[test]
    fn a_line_is_keyed_by_the_innermost_span_with_each_key() {
        let log = Arc::new(ExtLog::default());
        let subscriber = tracing_subscriber::registry().with(layer(log.clone()));
        tracing::subscriber::with_default(subscriber, || {
            let tool = tracing::info_span!(EXTENSION_SPAN, extension = "acme", session = "s", turn = "t", tool_use = "u");
            let _t = tool.enter();
            tracing::info!("in the tool");
            {
                let call = tracing::info_span!(EXTENSION_SPAN, extension = "settings", call = %7);
                let _c = call.enter();
                tracing::info!("settings answers");
                let again = tracing::info_span!(EXTENSION_SPAN, extension = "flow", call = %9);
                let _a = again.enter();
                tracing::info!(extension = "flow", "the host on flow");
            }
        });
        let keys = |l: &ExtensionLogLine| {
            (l.extension.clone(), l.call_id.clone(), l.session_id.clone(), l.turn_id.clone(), l.tool_use_id.clone())
        };
        let some = |s: &str| Some(s.to_string());
        let lines: Vec<_> = log.read(&all()).lines.iter().map(keys).collect();
        assert_eq!(
            lines,
            [
                ("acme".into(), None, some("s"), some("t"), some("u")),
                ("settings".into(), some("7"), some("s"), some("t"), some("u")),
                ("flow".into(), some("9"), some("s"), some("t"), some("u")),
            ]
        );
    }

    #[test]
    fn a_long_line_is_cut_on_a_character() {
        let log = ExtLog::default();
        log.push("a", Level::INFO, ExtensionLogOrigin::Call, "t", "é".repeat(LINE_BYTES));
        let message = &log.read(&all()).lines[0].message;
        assert!(message.len() <= LINE_BYTES + '…'.len_utf8() && message.ends_with('…'));
    }

    #[test]
    fn the_parameters_are_checked() {
        let q = query(&serde_json::json!({"extension": "a", "level": "warn", "after": 3, "limit": 5000})).unwrap();
        assert_eq!(q, Query { extension: Some("a".into()), level: Some(Level::WARN), after: 3, limit: READ_MAX, ..Query::default() });
        let q = query(&serde_json::json!({"session_id": "s", "turn_id": "t"})).unwrap();
        assert_eq!((q.session_id.as_deref(), q.turn_id.as_deref()), (Some("s"), Some("t")));
        assert!(query(&serde_json::json!({"turn_id": 7})).is_err());
        assert_eq!(query(&serde_json::json!({})).unwrap().limit, READ_DEFAULT);
        assert!(query(&serde_json::json!({"level": "loud"})).is_err());
        assert!(query(&serde_json::json!({"after": -1})).is_err());
        assert!(query(&serde_json::json!({"extension": 3})).is_err());
    }

    /// Who a line is, by the span it was logged in or the field that names it; a line of nobody's
    /// is not kept, nor one below `info` that names nobody.
    #[test]
    fn each_line_goes_to_the_extension_it_is_about() {
        let log = Arc::new(ExtLog::default());
        let subscriber = tracing_subscriber::registry().with(layer(log.clone()));
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!("nobody's");
            let outer = tracing::info_span!(EXTENSION_SPAN, extension = %"flow");
            let _o = outer.enter();
            tracing::info!(step = 2, "flow answers");
            tracing::debug!("flow's detail, below what is kept");
            {
                let inner = tracing::info_span!(EXTENSION_SPAN, extension = "settings");
                let _i = inner.enter();
                tracing::warn!("settings answers flow's call");
            }
            tracing::info!(extension = "acme.proc", stream = "stderr", pid = 7, "from its stderr");
            tracing::debug!(package = "acme.wasm", "a package's own debug line");
            tracing::error!(extension = "acme.proc", "the host on it");
        });
        let lines = log.read(&all()).lines;
        let seen: Vec<(&str, ExtensionLogOrigin, &str)> =
            lines.iter().map(|l| (l.extension.as_str(), l.origin, l.message.as_str())).collect();
        assert_eq!(
            seen,
            [
                ("flow", ExtensionLogOrigin::Call, "flow answers step=2"),
                ("settings", ExtensionLogOrigin::Call, "settings answers flow's call"),
                ("acme.proc", ExtensionLogOrigin::Process, "from its stderr"),
                ("acme.wasm", ExtensionLogOrigin::Package, "a package's own debug line"),
                ("acme.proc", ExtensionLogOrigin::Host, "the host on it"),
            ]
        );
        assert_eq!(lines[3].level, "debug");
    }

    #[test]
    fn the_calendar_names_days_as_files() {
        assert_eq!(file_name(0), "extensions-1970-01-01.log");
        assert_eq!(file_name(19_782), "extensions-2024-02-29.log");
        for day in [0, 59, 60, 365, 19_782, 20_421] {
            assert_eq!(day_of_file(&file_name(day)), Some(day), "{day}");
        }
        assert_eq!(day_of_file("extensions-2024-13-01.log"), None);
        assert_eq!(day_of_file("notes.txt"), None);
    }

    /// A file a day, and the days past the seventh deleted as the next one starts, other files left alone.
    #[test]
    fn the_file_log_rolls_each_day_and_keeps_seven() {
        let dir = tempfile::tempdir().unwrap();
        let mut sink = Sink { dir: dir.path().join("logs"), open: None };
        std::fs::create_dir_all(&sink.dir).unwrap();
        std::fs::write(sink.dir.join("keep.txt"), "x").unwrap();
        for day in 100..=110 {
            sink.write(day, &format!("line of {day}"));
            sink.write(day, &format!("second of {day}"));
        }
        let mut names: Vec<String> = std::fs::read_dir(&sink.dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        let mut want: Vec<String> = (104..=110).map(file_name).collect();
        want.push("keep.txt".into());
        want.sort();
        assert_eq!(names, want);
        let today = std::fs::read_to_string(sink.dir.join(file_name(110))).unwrap();
        assert_eq!(today, "line of 110\nsecond of 110\n");
    }

    #[test]
    fn a_log_with_a_directory_writes_its_lines_there_and_one_without_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let log = ExtLog::default();
        push(&log, "flow", 1);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        log.to_dir(&dir.path().join("sub"));
        log.push("flow", Level::WARN, ExtensionLogOrigin::Host, "t", "went wrong".into());
        let files: Vec<_> = std::fs::read_dir(dir.path().join("sub")).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(files.len(), 1);
        let text = std::fs::read_to_string(&files[0]).unwrap();
        let line: Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!((line["extension"].as_str(), line["level"].as_str(), line["message"].as_str()), (Some("flow"), Some("warn"), Some("went wrong")));
    }
}
