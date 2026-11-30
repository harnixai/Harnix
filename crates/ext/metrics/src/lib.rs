//! `metrics`: the usage ledger — what every turn and task used, kept on this machine and read back
//! as figures.
//!
//! Fed the hub's records (`sessions.observe`, [`ExtensionContext::turns`]), it splits each into
//! rows and appends them to a file a day in its own data directory, under the instance's state
//! directory and never in a project (`ledger.rs`). The rows hold names, counts, sizes and times:
//! nothing anyone said. They are kept `retention_days` (90) days; older files are deleted when it
//! starts and as days turn over. It is on unless `[ext.metrics] enabled = false`, and a person can
//! turn it off, change how long it keeps, and clear it from the settings (`metrics.configure`,
//! `metrics.clear`), which a file of its own (`settings.json`) keeps over the profile's.
//!
//! - `metrics.usage {days, tz_offset_min, by, by_sets?, filter?}` — totals and rows grouped by
//!   `day`, `model`, `provider`, `scene`, `space`, `project`, `origin`, `session` (`query.rs` says
//!   what is counted); `by_sets` asks for several such tables from one scan; `filter.session_ids`
//!   keeps to some sessions. The answers are `wire.rs`'s types.
//! - `metrics.tools {days, tz_offset_min, filter?}` — each tool's calls, failures and times.
//! - `metrics.status` — whether it records, how long it keeps, since when it has a record, its
//!   files, and the records the feed lost since the process started.
//! - `metrics.configure {enabled?, retention_days?, prices?}`, `metrics.clear {before?}`. `prices`
//!   (`price.rs`) is what the models cost per million tokens; the figures then carry `cost`, worked
//!   out as they are read, and none is built in.
//!
//! Each is a device's, for no session in particular. Deleting a session does not delete what the
//! ledger has of it; clearing does.

pub mod day;
pub mod ledger;
pub mod price;
pub mod query;
pub mod wire;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use harnix_ext::{caps, codes, Access, Extension, ExtensionContext, FeedItem, Manifest, Registrar, Rpc, RpcError, TurnFeed};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::ledger::{Ledger, Places, Row};
use crate::price::Prices;
use crate::query::{ToolsParams, UsageParams};

/// The extension's id: its methods are `metrics.*`.
pub const ID: &str = "metrics";

/// The longest a person may keep the ledger, in days.
pub const MAX_RETENTION_DAYS: u32 = 3650;

/// `[ext.metrics]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Whether it records. A person's choice in the settings is kept over it.
    pub enabled: bool,
    /// How many days of the ledger are kept, today among them.
    pub retention_days: u32,
    /// What the models cost, per million tokens, by `<model>` or `<provider>/<model>`; a person's
    /// choice in the settings is kept over it. None are built in.
    pub prices: Prices,
}

impl Default for Config {
    fn default() -> Self {
        Self { enabled: true, retention_days: 90, prices: Prices::default() }
    }
}

/// A person's choices, over the profile's: `settings.json` in the data directory.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Choices {
    #[serde(skip_serializing_if = "Option::is_none")]
    enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retention_days: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    prices: Option<Prices>,
}

/// `metrics.configure`: `null` gives a choice up, back to the profile's.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigureParams {
    #[serde(default, deserialize_with = "maybe")]
    enabled: Option<Option<bool>>,
    #[serde(default, deserialize_with = "maybe")]
    retention_days: Option<Option<u32>>,
    #[serde(default, deserialize_with = "maybe")]
    prices: Option<Option<Prices>>,
}

/// A field given as `null` (`Some(None)`) apart from one not given (`None`).
fn maybe<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClearParams {
    /// Ms since the epoch; none clears everything.
    before: Option<u64>,
}

/// What the methods answer from.
struct State {
    ledger: Arc<Ledger>,
    profile: Config,
    choices: Mutex<Choices>,
    choices_path: PathBuf,
    /// Records the feed lost since the process started.
    dropped: AtomicU64,
}

impl State {
    fn choices(&self) -> Choices {
        self.choices.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn enabled(&self) -> bool {
        self.choices().enabled.unwrap_or(self.profile.enabled)
    }

    fn retention_days(&self) -> u32 {
        self.choices().retention_days.unwrap_or(self.profile.retention_days).clamp(1, MAX_RETENTION_DAYS)
    }

    /// What the models cost: a person's, else the profile's.
    fn prices(&self) -> Prices {
        self.choices().prices.unwrap_or_else(|| self.profile.prices.clone())
    }

    fn expire(&self) {
        let removed = self.ledger.expire(day::day_of(now_ms(), 0), self.retention_days());
        if removed > 0 {
            tracing::info!(removed, "ledger files past their days deleted");
        }
    }

    fn status(&self) -> Value {
        let choices = self.choices();
        let (files, bytes) = self.ledger.size();
        let status = wire::Status {
            enabled: self.enabled(),
            retention_days: self.retention_days(),
            set: wire::Choice {
                enabled: choices.enabled.is_some(),
                retention_days: choices.retention_days.is_some(),
                prices: choices.prices.is_some(),
            },
            prices: self.prices().0,
            defaults: wire::Defaults { enabled: self.profile.enabled, retention_days: self.profile.retention_days },
            recorded_since_ms: self.ledger.since(),
            files: files as u64,
            bytes,
            dir: self.ledger.dir().display().to_string(),
            dropped: self.dropped.load(Ordering::Relaxed),
        };
        serde_json::to_value(status).unwrap_or(Value::Null)
    }

    /// `choices` written whole to a temporary file and renamed over `settings.json`, so a crash
    /// leaves the old one or the new one.
    fn save_choices(&self, choices: &Choices) -> std::io::Result<()> {
        use std::io::Write;
        let text = serde_json::to_vec_pretty(choices).map_err(std::io::Error::other)?;
        if let Some(dir) = self.choices_path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temp = self.choices_path.with_extension("json.tmp");
        {
            let mut file = std::fs::File::create(&temp)?;
            file.write_all(&text)?;
            file.sync_all()?;
        }
        std::fs::rename(&temp, &self.choices_path)
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn internal(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(codes::INTERNAL_ERROR, e.to_string())
}

/// The ledger's rows of the window, read off the runtime's threads.
async fn read_window(state: &State, since_ms: u64) -> Rpc<Vec<Row>> {
    let ledger = state.ledger.clone();
    tokio::task::spawn_blocking(move || ledger.read(since_ms, u64::MAX)).await.map_err(internal)
}

/// The `metrics` extension.
#[derive(Default)]
pub struct Metrics {
    writer: Mutex<Option<tokio::task::AbortHandle>>,
}

impl Metrics {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait::async_trait]
impl Extension for Metrics {
    type Config = Config;

    fn manifest(&self) -> Manifest {
        Manifest::new(ID, env!("CARGO_PKG_VERSION"))
            .title("Metrics")
            .disclosure(
                "用量记账：收到每个会话每一轮结束、每件任务完成时的记录，把工具名、次数、用量、耗时、模型与 provider、\
                 场景、项目路径写进本机 <状态目录>/ext/metrics/data/ 的按天文件，不含说了什么；留 retention_days 天，可关、可清",
            )
            .requires([caps::SESSIONS_OBSERVE])
    }

    fn register(&self, r: &mut Registrar<'_, Config>) {
        let device = Access::device;
        r.method("usage")
            .access(device())
            .describe("what turns and tasks used over the last `days` days (30; at most 366) at `tz_offset_min` east of UTC: totals with usage_breakdown's parts, and rows grouped `by` day, model, provider, scene, space, project, origin or session (`<instance>/<session_id>`); `by_sets` asks for several such tables at once, from one scan (at most 16; each in `sets`); `filter` by any of those but session, by instance or session_id, or to session_ids (at most 5000, each `<instance>/<session_id>` or bare)")
            .handler(|call, p: UsageParams| async move {
                let state = call.state::<State>()?;
                let (days, offset) = query::checked(p.days, p.tz_offset_min).map_err(RpcError::invalid_params)?;
                p.checked().map_err(RpcError::invalid_params)?;
                let (since, dates) = day::window(days, offset, now_ms());
                let rows = read_window(&state, since).await?;
                let mut answer = query::usage_priced(&rows, &p, &state.prices(), since, &dates);
                answer["enabled"] = json!(state.enabled());
                answer["recorded_since_ms"] = json!(state.ledger.since());
                Ok(answer)
            });
        r.method("tools")
            .access(device())
            .describe("each tool's calls, failures, p50 and p95 ms over the last `days` days, slowest first: {days, tz_offset_min, filter?}")
            .handler(|call, p: ToolsParams| async move {
                let state = call.state::<State>()?;
                let (days, offset) = query::checked(p.days, p.tz_offset_min).map_err(RpcError::invalid_params)?;
                p.filter.checked().map_err(RpcError::invalid_params)?;
                let (since, dates) = day::window(days, offset, now_ms());
                let rows = read_window(&state, since).await?;
                Ok(query::tools(&rows, &p, since, &dates))
            });
        r.method("status")
            .access(device())
            .describe("whether the ledger records, how many days it keeps, since when it has a record, its files and size, records lost since the process started")
            .handler(|call, _: Value| async move { Ok(call.state::<State>()?.status()) });
        r.method("configure")
            .access(device())
            .consequential()
            .describe("turn recording on or off, keep another number of days (1 to 3650), or give what the models cost per million tokens ({\"<model>\" or \"<provider>/<model>\": {input, output, cache_read, cache_write, currency?}}): {enabled?, retention_days?, prices?}; null goes back to the profile's")
            .handler(|call, p: ConfigureParams| async move {
                let state = call.state::<State>()?;
                if let Some(Some(days)) = p.retention_days {
                    if !(1..=MAX_RETENTION_DAYS).contains(&days) {
                        return Err(RpcError::invalid_params(format!("`retention_days` is 1 to {MAX_RETENTION_DAYS}")));
                    }
                }
                if let Some(Some(prices)) = &p.prices {
                    prices.checked().map_err(RpcError::invalid_params)?;
                }
                let choices = {
                    let mut choices = state.choices.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(enabled) = p.enabled {
                        choices.enabled = enabled;
                    }
                    if let Some(days) = p.retention_days {
                        choices.retention_days = days;
                    }
                    if let Some(prices) = p.prices {
                        choices.prices = prices;
                    }
                    choices.clone()
                };
                // Off the runtime's threads: it is file IO.
                let saver = state.clone();
                tokio::task::spawn_blocking(move || saver.save_choices(&choices)).await.map_err(internal)?.map_err(internal)?;
                let expirer = state.clone();
                tokio::task::spawn_blocking(move || expirer.expire()).await.map_err(internal)?;
                Ok(state.status())
            });
        r.method("clear")
            .access(device())
            .consequential()
            .describe("delete the ledger's rows before `before` (ms since the epoch), or all of them: {before?}")
            .handler(|call, p: ClearParams| async move {
                let state = call.state::<State>()?;
                let ledger = state.ledger.clone();
                let cleared = tokio::task::spawn_blocking(move || ledger.clear(p.before)).await.map_err(internal)?.map_err(internal)?;
                Ok(json!({"files": cleared.files, "rows": cleared.rows}))
            });
    }

    async fn start(&self, cx: ExtensionContext) -> anyhow::Result<()> {
        let profile: Config = cx.config()?;
        let feed = cx.turns().map_err(|e| anyhow::anyhow!("{}", e.message))?;
        let dir = cx.data_dir().to_path_buf();
        let choices_path = dir.join("settings.json");
        let choices = match std::fs::read(&choices_path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                tracing::warn!(path = %choices_path.display(), error = %e, "the ledger's settings do not read; the profile's are used");
                Choices::default()
            }),
            Err(_) => Choices::default(),
        };
        let state = Arc::new(State {
            ledger: Arc::new(Ledger::new(dir)),
            profile,
            choices: Mutex::new(choices),
            choices_path,
            dropped: AtomicU64::new(0),
        });
        state.expire();
        cx.provide_arc(state.clone());
        let task = tokio::spawn(write(feed, state));
        *self.writer.lock().unwrap_or_else(|e| e.into_inner()) = Some(task.abort_handle());
        Ok(())
    }

    async fn stop(&self) {
        if let Some(task) = self.writer.lock().unwrap_or_else(|e| e.into_inner()).take() {
            task.abort();
        }
    }
}

/// Every record the feed gives, split and appended while recording is on; what the feed lost, as
/// a row of its own. Files past their days go as the day turns over.
async fn write(mut feed: TurnFeed, state: Arc<State>) {
    let mut places = Places::default();
    let mut today = day::day_of(now_ms(), 0);
    while let Some(item) = feed.recv().await {
        let rows = match item {
            FeedItem::Record(record) => ledger::rows_of(&record, &mut places),
            FeedItem::Dropped(n) => {
                state.dropped.fetch_add(n, Ordering::Relaxed);
                tracing::warn!(dropped = n, "the ledger fell behind the hub's records: those turns are not in it");
                vec![Row::Dropped { ts: now_ms(), n }]
            }
            _ => continue,
        };
        if !state.enabled() {
            continue;
        }
        let ledger = state.ledger.clone();
        let written = tokio::task::spawn_blocking(move || ledger.append(&rows)).await;
        if let Ok(Err(e)) = written {
            tracing::warn!(error = %e, "ledger rows not written");
        }
        let now = day::day_of(now_ms(), 0);
        if now != today {
            today = now;
            state.expire();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices_are_the_persons_over_the_profiles_and_none_are_built_in() {
        assert!(State::for_test(Config::default()).prices().0.is_empty());
        let config: Config = serde_json::from_value(json!({"prices": {"m": {"input": 3.0, "output": 15.0}}})).unwrap();
        let state = State::for_test(config);
        assert_eq!(state.prices().0["m"].output, 15.0);
        let own: Prices = serde_json::from_value(json!({"m": {"input": 1.0, "currency": "CNY"}})).unwrap();
        state.choices.lock().unwrap().prices = Some(own);
        assert_eq!(state.prices().0["m"].currency(), "CNY");
        assert_eq!(state.status()["set"]["prices"], json!(true));
        assert_eq!(state.status()["prices"]["m"]["input"], json!(1.0));
        let p: ConfigureParams = serde_json::from_value(json!({"prices": null})).unwrap();
        assert!(matches!(p.prices, Some(None)));
        assert!(serde_json::from_value::<ConfigureParams>(json!({"prices": {"m": {"cost": 1}}})).is_err());
    }

    impl State {
        fn for_test(profile: Config) -> State {
            let dir = tempfile::tempdir().unwrap().keep();
            State {
                ledger: Arc::new(Ledger::new(&dir)),
                profile,
                choices: Mutex::new(Choices::default()),
                choices_path: dir.join("settings.json"),
                dropped: AtomicU64::new(0),
            }
        }
    }

    #[test]
    fn it_is_on_and_keeps_ninety_days_unless_told() {
        let config: Config = serde_json::from_value(json!({})).unwrap();
        assert!(config.enabled);
        assert_eq!(config.retention_days, 90);
        let config: Config = serde_json::from_value(json!({"enabled": false, "retention_days": 7})).unwrap();
        assert!(!config.enabled);
        assert!(serde_json::from_value::<Config>(json!({"keep": 1})).is_err());
        assert_eq!(Metrics::new().manifest().required(), [caps::SESSIONS_OBSERVE]);
    }

    #[test]
    fn a_choice_given_as_null_goes_back_to_the_profiles() {
        let p: ConfigureParams = serde_json::from_value(json!({"enabled": null, "retention_days": 30})).unwrap();
        assert_eq!((p.enabled, p.retention_days), (Some(None), Some(Some(30))));
        let p: ConfigureParams = serde_json::from_value(json!({})).unwrap();
        assert_eq!((p.enabled, p.retention_days), (None, None));
        let dir = tempfile::tempdir().unwrap();
        let state = State {
            ledger: Arc::new(Ledger::new(dir.path())),
            profile: Config::default(),
            choices: Mutex::new(Choices { enabled: Some(false), retention_days: Some(0), prices: None }),
            choices_path: dir.path().join("settings.json"),
            dropped: AtomicU64::new(0),
        };
        assert!(!state.enabled());
        assert_eq!(state.retention_days(), 1, "never under a day");
        let status = state.status();
        assert_eq!((status["set"]["enabled"].as_bool(), status["defaults"]["retention_days"].as_u64()), (Some(true), Some(90)));
        assert_eq!(status["recorded_since_ms"], Value::Null);
    }

    #[test]
    fn the_choices_are_written_whole_over_the_old_ones() {
        let dir = tempfile::tempdir().unwrap();
        let state = State {
            ledger: Arc::new(Ledger::new(dir.path())),
            profile: Config::default(),
            choices: Mutex::new(Choices::default()),
            choices_path: dir.path().join("sub").join("settings.json"),
            dropped: AtomicU64::new(0),
        };
        state.save_choices(&Choices { enabled: Some(false), retention_days: None, prices: None }).unwrap();
        state.save_choices(&Choices { enabled: None, retention_days: Some(7), prices: None }).unwrap();
        let back: Choices = serde_json::from_slice(&std::fs::read(&state.choices_path).unwrap()).unwrap();
        assert_eq!(back, Choices { enabled: None, retention_days: Some(7), prices: None });
        assert!(!state.choices_path.with_extension("json.tmp").exists(), "no temporary file is left");
    }
}
