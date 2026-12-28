//! The checks and program steps plugins bring: a plugin's `[x-harnix-flows]` names the function
//! of its own that judges a gate or does a step, and the flow library reaches it as it reaches the
//! application's (`Gates`, `Programs`).
//!
//! ```toml
//! [x-harnix-flows]
//! dir = "flows"
//! [x-harnix-flows.gates]
//! lint = "acme.lint"                                          # the plugin's function, by call name
//! tests = { function = "acme.tests", runs_commands = true, timeout = "8m" }
//! [x-harnix-flows.steps]
//! publish = { function = "acme.publish", timeout = "5m" }
//! ```
//!
//! Each call is the engine's `plugin.call` with no session, in the directory the run works in: the
//! host's own call, so a session's asks count as answered and deny rules still refuse; a call that
//! would ask a person fails, saying why. A gate is called reading only (`writes: false`: what writes
//! through the file tools and every command that changes something fail) unless it says
//! `runs_commands` — a gate that runs the tests —, a step writing (`writes: true`: through the
//! file tools only what the function declares). Two minutes by default, at most ten.
//!
//! A gate is called as a command gate runs: off the network (`network: false`; the manifest has no
//! way to ask for it) and unable to read what the run's siblings and parent work in (`deny_read`,
//! the same list). What it may write is its own declaration's and the engine's permission rules;
//! `runs_commands` is the plugin's explicit asking for writes, and a plugin is installed on trust.
//! A step is not confined so: it is the plugin's own work (a publish needs the network).
//!
//! The application's own come first: a name its catalog lists is its `Gates` or `Programs`; one
//! only a plugin lists is the plugin's (the first by plugin name when two do, the other noted);
//! the rest goes to the application's when it gave one. The catalog definitions are validated
//! against lists both.

mod wasm;

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use serde::Deserialize;
use serde_json::{json, Value};

use super::exec::{call_id, CancelOnDrop, EngineCall};
use super::FLOW_INSTANCE;
use crate::kernel::def::FlowDef;
use crate::kernel::engine::Engine;
use crate::kernel::host::{Catalog, GateResult, Gates, Origin, Packs, PluginPack, Programs, Withheld};
use crate::kernel::parts::{GateDef, HookDef, PartKind, PolicyDef};
use crate::kernel::run::{RunRecord, StationStatus};

/// A gate's or a step's call, unless it says otherwise: the engine's own default.
pub const CALL_TIMEOUT_MS: u64 = 120_000;
/// The longest a plugin's function may be given: the engine's limit for a host's call.
pub const MAX_CALL_TIMEOUT_MS: u64 = 600_000;

/// What a gate or a step of the section names: a function's call name, or that with more.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub(crate) enum Target {
    Function(String),
    Full {
        function: String,
        /// A gate that runs commands that write (its tests): called writing.
        #[serde(default)]
        runs_commands: bool,
        /// `90s`, `5m`, `1h`; a bare number is minutes. At most ten minutes.
        #[serde(default)]
        timeout: Option<String>,
    },
}

impl Target {
    fn function(&self) -> &str {
        match self {
            Target::Function(f) | Target::Full { function: f, .. } => f,
        }
    }

    fn runs_commands(&self) -> bool {
        matches!(self, Target::Full { runs_commands: true, .. })
    }

    fn timeout_ms(&self) -> u64 {
        match self {
            Target::Full { timeout: Some(t), .. } => duration_ms(t).map_or(CALL_TIMEOUT_MS, |ms| ms.clamp(1, MAX_CALL_TIMEOUT_MS)),
            _ => CALL_TIMEOUT_MS,
        }
    }
}

/// `90s`, `5m`, `1h30m`, `2` (minutes) in milliseconds; `None` for anything else.
fn duration_ms(text: &str) -> Option<u64> {
    let t = text.trim();
    if let Ok(minutes) = t.parse::<u64>() {
        return minutes.checked_mul(60_000);
    }
    let (mut total, mut digits) = (0u64, String::new());
    for c in t.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        let unit = match c {
            'h' => 3_600_000,
            'm' => 60_000,
            's' => 1_000,
            _ => return None,
        };
        total = total.checked_add(digits.parse::<u64>().ok()?.checked_mul(unit)?)?;
        digits.clear();
    }
    (digits.is_empty() && total > 0).then_some(total)
}

/// One plugin's gates and steps, by the names definitions use.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Provided {
    pub gates: BTreeMap<String, Target>,
    pub steps: BTreeMap<String, Target>,
}

/// A name's function: whose, which, how it is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Call {
    pub plugin: String,
    pub function: String,
    pub writes: bool,
    /// A gate: called off the network, as a command gate runs.
    pub gate: bool,
    pub timeout_ms: u64,
}

/// Every enabled plugin's gates and steps: a name to the function of the first plugin, by name,
/// that offers it; a later one is noted in `shadowed`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PluginMap {
    pub gates: BTreeMap<String, Call>,
    pub steps: BTreeMap<String, Call>,
    /// Plugin → each name of its another plugin had first.
    pub shadowed: BTreeMap<String, Vec<String>>,
}

impl PluginMap {
    pub(crate) fn build(provided: &[(String, Provided)]) -> Self {
        let mut sorted: Vec<&(String, Provided)> = provided.iter().collect();
        sorted.sort_by(|a, b| a.0.cmp(&b.0));
        let mut m = PluginMap::default();
        for (plugin, p) in sorted {
            for (kind, from, into, writes) in [("gate", &p.gates, &mut m.gates, false), ("step", &p.steps, &mut m.steps, true)] {
                for (name, t) in from {
                    if let Some(first) = into.get(name) {
                        m.shadowed.entry(plugin.clone()).or_default().push(format!("{kind} `{name}` is plugin {}'s", first.plugin));
                        continue;
                    }
                    let call = Call {
                        plugin: plugin.clone(),
                        function: t.function().to_string(),
                        writes: writes || t.runs_commands(),
                        gate: kind == "gate",
                        timeout_ms: t.timeout_ms(),
                    };
                    into.insert(name.clone(), call);
                }
            }
        }
        for (plugin, names) in &m.shadowed {
            tracing::warn!(plugin, ?names, "a plugin's gates or steps are another's: the first by plugin name is called");
        }
        m
    }
}

/// The map, shared by the packs that list its names and the gates and steps that call it.
pub(crate) type SharedMap = Arc<RwLock<PluginMap>>;

fn read(map: &SharedMap) -> std::sync::RwLockReadGuard<'_, PluginMap> {
    map.read().unwrap_or_else(|p| p.into_inner())
}

/// The application's packs with the plugins' gates and steps in their catalog, so definitions
/// naming them validate. Everything else is the application's packs'.
pub(crate) struct PluginNames {
    inner: Arc<dyn Packs>,
    map: SharedMap,
}

impl PluginNames {
    pub(crate) fn new(inner: Arc<dyn Packs>, map: SharedMap) -> Self {
        Self { inner, map }
    }

    /// The application's own catalog, without the plugins'.
    pub(crate) fn own_catalog(&self) -> Catalog {
        self.inner.catalog()
    }
}

impl Packs for PluginNames {
    fn flows(&self) -> Vec<String> {
        self.inner.flows()
    }
    fn flow(&self, name: &str) -> Option<(FlowDef, String)> {
        self.inner.flow(name)
    }
    fn catalog(&self) -> Catalog {
        let mut c = self.inner.catalog();
        let m = read(&self.map);
        c.gates.extend(m.gates.keys().cloned());
        c.steps.extend(m.steps.keys().cloned());
        c
    }
    fn flow_text(&self, name: &str) -> Option<String> {
        self.inner.flow_text(name)
    }
    fn part(&self, kind: PartKind, name: &str) -> Option<(String, String)> {
        self.inner.part(kind, name)
    }
    fn parts(&self, kind: PartKind) -> Vec<String> {
        self.inner.parts(kind)
    }
    fn skill(&self, name: &str) -> Option<(String, String)> {
        self.inner.skill(name)
    }
    fn rule(&self, name: &str) -> Option<(String, String)> {
        self.inner.rule(name)
    }
    fn policy(&self, name: &str) -> Option<PolicyDef> {
        self.inner.policy(name)
    }
    fn gate(&self, name: &str) -> Option<GateDef> {
        self.inner.gate(name)
    }
    fn hook(&self, name: &str) -> Option<HookDef> {
        self.inner.hook(name)
    }
    fn hooks(&self) -> Vec<HookDef> {
        self.inner.hooks()
    }
    fn bundle_file(&self, bundle: &str, rel: &str) -> Option<String> {
        self.inner.bundle_file(bundle, rel)
    }
    fn writable(&self) -> bool {
        self.inner.writable()
    }
    fn origin(&self, flow: &str) -> Origin {
        self.inner.origin(flow)
    }
    fn part_origin(&self, kind: PartKind, name: &str) -> Origin {
        self.inner.part_origin(kind, name)
    }
    fn source(&self, flow: &str) -> Option<String> {
        self.inner.source(flow)
    }
    fn part_source(&self, kind: PartKind, name: &str) -> Option<String> {
        self.inner.part_source(kind, name)
    }
    fn save_flow(&self, yaml: &str) -> Result<String, String> {
        self.inner.save_flow(yaml)
    }
    fn delete_flow(&self, name: &str) -> Result<(), String> {
        self.inner.delete_flow(name)
    }
    fn save_part(&self, kind: PartKind, name: &str, text: &str) -> Result<String, String> {
        self.inner.save_part(kind, name, text)
    }
    fn delete_part(&self, kind: PartKind, name: &str) -> Result<(), String> {
        self.inner.delete_part(kind, name)
    }
    fn project(&self, root: &str) -> Option<Arc<dyn Packs>> {
        self.inner.project(root)
    }
    fn set_plugins(&self, plugins: Vec<PluginPack>) {
        self.inner.set_plugins(plugins)
    }
    fn withheld_flows(&self) -> Vec<(String, Withheld)> {
        self.inner.withheld_flows()
    }
    fn governed(&self, flow: &str) -> bool {
        self.inner.governed(flow)
    }
    fn governed_part(&self, kind: PartKind, name: &str) -> bool {
        self.inner.governed_part(kind, name)
    }
}

/// What the gates and steps share: the engine to call, the map, the application's own catalog,
/// the kernel for where a run works.
pub(crate) struct PluginCalls {
    engine: Arc<dyn EngineCall>,
    map: SharedMap,
    /// The application's packs under the names: what its own catalog lists. Set when it gave packs.
    own: RwLock<Option<Arc<PluginNames>>>,
    kernel: Kernel,
}

/// The kernel, once it is there.
pub(crate) type Kernel = Box<dyn Fn() -> Option<Arc<Engine>> + Send + Sync>;

impl PluginCalls {
    pub(crate) fn new(engine: Arc<dyn EngineCall>, map: SharedMap, kernel: Kernel) -> Arc<Self> {
        Arc::new(Self { engine, map, own: RwLock::new(None), kernel })
    }

    pub(crate) fn set_own(&self, names: Arc<PluginNames>) {
        *self.own.write().unwrap_or_else(|p| p.into_inner()) = Some(names);
    }

    fn own_catalog(&self) -> Catalog {
        self.own.read().unwrap_or_else(|p| p.into_inner()).as_ref().map(|n| n.own_catalog()).unwrap_or_default()
    }

    /// Where the run works: its workspace, else its project.
    fn cwd(&self, run: &RunRecord) -> Option<String> {
        (self.kernel)()
            .and_then(|e| e.workspace_for(run))
            .map(|p| p.to_string_lossy().into_owned())
            .or_else(|| run.project_root.clone())
    }

    /// What a function is given: the run, the station, each station's output so far, where the run
    /// works, its project and the project's directory of artifacts (what a check of "what changed"
    /// leaves out).
    fn input(&self, run: &RunRecord, station: &str) -> Value {
        let outputs: serde_json::Map<String, Value> = run
            .def
            .stations
            .iter()
            .map(|s| (s.id.clone(), crate::kernel::refs::station_output(&run.def, run, &s.id)))
            .collect();
        json!({
            "run": run.id,
            "flow": run.flow,
            "station": station,
            "inputs": run.inputs,
            "outputs": outputs,
            "workspace": self.cwd(run),
            "project_root": run.project_root,
            "artifacts_dir": (self.kernel)().and_then(|e| e.layout().and_then(|l| l.artifacts.clone())),
        })
    }

    /// One call of `call`'s function: its value, or why there is none.
    async fn call(&self, call: &Call, input: Value, cwd: Option<String>, run: &RunRecord) -> Result<Value, String> {
        let Some(cwd) = cwd else {
            return Err(format!("{}: the run works in no directory to call it in", call.function));
        };
        let run_id = call_id("plugin");
        let mut params = json!({
            "instance": FLOW_INSTANCE, "function": call.function, "input": input, "cwd": cwd,
            "writes": call.writes, "timeout_ms": call.timeout_ms, "run_id": run_id,
        });
        if call.gate {
            params["network"] = json!(false);
        }
        if let Some(e) = (self.kernel)() {
            let deny = crate::runner::run_deny_read(&e, run).await;
            if !deny.is_empty() {
                params["deny_read"] = json!(deny);
            }
        }
        let mut armed = CancelOnDrop::new(self.engine.clone(), "engine.plugin.cancel", run_id);
        let got = self.engine.call("engine.plugin.call", params).await;
        armed.disarm();
        let r = got.map_err(|e| format!("plugin {}'s {}: {}", call.plugin, call.function, e.message))?;
        if r["ok"] == true {
            return Ok(r["value"].clone());
        }
        Err(format!(
            "plugin {}'s {}: {}: {}",
            call.plugin,
            call.function,
            r["error"]["code"].as_str().unwrap_or("failed"),
            r["error"]["message"].as_str().unwrap_or_default()
        ))
    }

    fn gate(&self, name: &str) -> Option<Call> {
        read(&self.map).gates.get(name).cloned()
    }

    fn step(&self, name: &str) -> Option<Call> {
        read(&self.map).steps.get(name).cloned()
    }
}

/// Who judges a gate: the application's when its catalog lists it, a plugin's when one does, the
/// application's for the rest.
enum Judge {
    App,
    Plugin(Call),
    Nobody,
}

/// The application's gates and the plugins', as one.
pub(crate) struct HarnixGates {
    pub(crate) app: Option<Arc<dyn Gates>>,
    pub(crate) plugins: Arc<PluginCalls>,
}

impl HarnixGates {
    fn judge(&self, gate: &str) -> Judge {
        if self.app.is_some() && self.plugins.own_catalog().gates.contains(gate) {
            return Judge::App;
        }
        match (self.plugins.gate(gate), &self.app) {
            (Some(call), _) => Judge::Plugin(call),
            (None, Some(_)) => Judge::App,
            (None, None) => Judge::Nobody,
        }
    }

    async fn by_plugin(&self, call: Call, run: &RunRecord, input: Value) -> GateResult {
        // A gate that did not get to judge (no plugin, the call failed or ran out of time) is an
        // error: nothing the station could fix, so it is not reworked by itself.
        match self.plugins.call(&call, input, self.plugins.cwd(run), run).await {
            Ok(v) => serde_json::from_value::<GateResult>(v.clone()).unwrap_or_else(|_| {
                GateResult::errored(format!(
                    "{} answered {v}, not a gate's result ({{verdict, summary, findings}} or {{pass, detail}})",
                    call.function
                ))
            }),
            Err(e) => {
                tracing::warn!(run = %run.id, "{e}");
                GateResult::errored(e)
            }
        }
    }
}

#[async_trait::async_trait]
impl Gates for HarnixGates {
    async fn run(&self, run: &RunRecord, station: &str, gate: &str) -> GateResult {
        if gate.starts_with("wasm:") {
            return self.plugins.wasm_gate(gate, run, station, None).await;
        }
        match self.judge(gate) {
            Judge::App => self.app.as_ref().expect("judged the application's").run(run, station, gate).await,
            Judge::Plugin(call) => {
                let mut input = self.plugins.input(run, station);
                input["gate"] = json!(gate);
                self.by_plugin(call, run, input).await
            }
            Judge::Nobody => GateResult::errored(format!("no enabled plugin provides the gate `{gate}`, and the application has none")),
        }
    }

    async fn run_for_task(&self, run: &RunRecord, station: &str, task: &str, item: Option<&Value>, gate: &str) -> GateResult {
        if gate.starts_with("wasm:") {
            return self.plugins.wasm_gate(gate, run, station, Some(task)).await;
        }
        match self.judge(gate) {
            Judge::App => self.app.as_ref().expect("judged the application's").run_for_task(run, station, task, item, gate).await,
            Judge::Plugin(call) => {
                let mut input = self.plugins.input(run, station);
                input["gate"] = json!(gate);
                input["task"] = json!(task);
                input["item"] = item.cloned().unwrap_or(Value::Null);
                self.by_plugin(call, run, input).await
            }
            Judge::Nobody => GateResult::errored(format!("no enabled plugin provides the gate `{gate}`, and the application has none")),
        }
    }
}

/// The application's program steps and the plugins', as one.
pub(crate) struct HarnixPrograms {
    pub(crate) app: Option<Arc<dyn Programs>>,
    pub(crate) plugins: Arc<PluginCalls>,
}

#[async_trait::async_trait]
impl Programs for HarnixPrograms {
    async fn run_at(&self, step: &str, run: &RunRecord, station: &str, task: &str, item: Option<&Value>) -> Result<Value, String> {
        if step.starts_with("wasm:") {
            return self.plugins.wasm(step, "flow_step", run, station, Some(task)).await.map(|(result, _)| result);
        }
        self.run(step, run, item).await
    }

    async fn run(&self, step: &str, run: &RunRecord, item: Option<&Value>) -> Result<Value, String> {
        let own = self.app.is_some() && self.plugins.own_catalog().steps.contains(step);
        let call = if own { None } else { self.plugins.step(step) };
        let Some(call) = call else {
            return match &self.app {
                Some(app) => app.run(step, run, item).await,
                None => Err(format!("no enabled plugin provides the step `{step}`, and the application has none")),
            };
        };
        // The station working: a program task's.
        let station = run
            .stations
            .iter()
            .find(|(_, s)| s.status == StationStatus::Working)
            .map(|(id, _)| id.clone())
            .unwrap_or_default();
        let mut input = self.plugins.input(run, &station);
        input["step"] = json!(step);
        input["item"] = item.cloned().unwrap_or(Value::Null);
        self.plugins.call(&call, input, self.plugins.cwd(run), run).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use harnix_ext::RpcError;
    use std::sync::Mutex;

    #[test]
    fn a_timeout_is_read_in_minutes_seconds_and_hours_and_capped() {
        assert_eq!(duration_ms("90s"), Some(90_000));
        assert_eq!(duration_ms("5m"), Some(300_000));
        assert_eq!(duration_ms("1h30m"), Some(5_400_000));
        assert_eq!(duration_ms("2"), Some(120_000));
        assert_eq!(duration_ms("soon"), None);
        assert_eq!(duration_ms("5x"), None);
        let t = |s: &str| Target::Full { function: "a.b".into(), runs_commands: false, timeout: Some(s.into()) }.timeout_ms();
        assert_eq!(t("8m"), 480_000);
        assert_eq!(t("2h"), MAX_CALL_TIMEOUT_MS, "at most the engine's limit");
        assert_eq!(t("whenever"), CALL_TIMEOUT_MS);
        assert_eq!(duration_ms("99999999999999999999"), None, "too large for a number");
        assert_eq!(duration_ms("18446744073709551615"), None, "minutes that overflow milliseconds");
        assert_eq!(duration_ms("18446744073709551615h"), None, "hours that overflow");
        assert_eq!(t("18446744073709551615"), CALL_TIMEOUT_MS);
    }

    #[test]
    fn the_first_plugin_by_name_has_a_name_and_a_later_one_is_noted() {
        let gate = |f: &str| Target::Function(f.into());
        let a = Provided { gates: [("lint".to_string(), gate("a.lint"))].into(), steps: [("ship".to_string(), gate("a.ship"))].into() };
        let b = Provided {
            gates: [
                ("lint".to_string(), gate("b.lint")),
                ("tests".to_string(), Target::Full { function: "b.tests".into(), runs_commands: true, timeout: Some("8m".into()) }),
            ]
            .into(),
            steps: BTreeMap::new(),
        };
        let m = PluginMap::build(&[("bee".into(), b), ("ace".into(), a)]);
        assert_eq!(m.gates["lint"].plugin, "ace");
        assert_eq!((m.gates["lint"].writes, m.gates["lint"].timeout_ms), (false, CALL_TIMEOUT_MS), "a gate reads");
        assert_eq!((m.gates["tests"].writes, m.gates["tests"].timeout_ms), (true, 480_000), "unless it runs commands");
        assert!(m.steps["ship"].writes, "a step writes");
        assert_eq!(m.shadowed["bee"], ["gate `lint` is plugin ace's"]);
    }

    /// An engine that answers `plugin.call` with `answer`, keeping what it was asked.
    struct Fake {
        calls: Mutex<Vec<(String, Value)>>,
        answer: Value,
    }

    #[async_trait::async_trait]
    impl EngineCall for Fake {
        async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
            self.calls.lock().unwrap().push((method.into(), params));
            Ok(self.answer.clone())
        }
    }

    struct AppGates;

    #[async_trait::async_trait]
    impl Gates for AppGates {
        async fn run(&self, _: &RunRecord, _: &str, gate: &str) -> GateResult {
            GateResult::passed(format!("the application judged {gate}"))
        }
    }

    /// A run of a one-station flow in `project`, as the kernel makes it.
    async fn record(project: &std::path::Path) -> RunRecord {
        let packs = Arc::new(crate::MemPacks::new().flow("name: f\nstations: [{id: a, exit: [{kind: confirm}]}]"));
        let engine = Engine::new(Arc::new(crate::MemStore::new()), packs);
        let input = crate::CreateIn {
            flow: "f".into(),
            subject: "s".into(),
            project_root: Some(project.to_string_lossy().into_owned()),
            ..Default::default()
        };
        let o = engine.create(input, crate::Actor::device("d")).await.unwrap();
        engine.record(o.value["run"].as_str().unwrap()).await.unwrap()
    }

    /// A name the application's catalog lists is the application's; one only a plugin offers goes
    /// to the plugin's function in the directory the run works in, reading; its answer is the
    /// gate's result, and anything else an error.
    #[tokio::test]
    async fn the_applications_gates_come_first_and_the_rest_are_the_plugins() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Arc::new(Fake { calls: Mutex::default(), answer: json!({"ok": true, "value": {"verdict": "fail", "summary": "2 lint errors"}}) });
        let map: SharedMap = Arc::default();
        *map.write().unwrap() = PluginMap::build(&[("acme".into(), Provided {
            gates: [("lint".to_string(), Target::Function("acme.lint".into())), ("own".to_string(), Target::Function("acme.own".into()))].into(),
            steps: BTreeMap::new(),
        })]);
        let calls = PluginCalls::new(fake.clone(), map.clone(), Box::new(|| None));
        let app_packs: Arc<dyn Packs> = Arc::new(crate::MemPacks::new().check("own"));
        let names = Arc::new(PluginNames::new(app_packs, map.clone()));
        calls.set_own(names.clone());
        assert!(names.catalog().gates.contains("lint") && names.catalog().gates.contains("own"), "both validate");
        let gates = HarnixGates { app: Some(Arc::new(AppGates)), plugins: calls.clone() };
        let rec = record(dir.path()).await;
        let own = gates.run(&rec, "a", "own").await;
        assert_eq!((own.is_pass(), own.summary.as_str()), (true, "the application judged own"));
        let lint = gates.run(&rec, "a", "lint").await;
        assert_eq!((lint.verdict, lint.summary.as_str()), (crate::GateVerdict::Fail, "2 lint errors"));
        {
            let calls = fake.calls.lock().unwrap();
            assert_eq!(calls.len(), 1, "the application's gate called no plugin");
            let (method, p) = &calls[0];
            assert_eq!(method, "engine.plugin.call");
            assert_eq!((p["function"].as_str(), p["writes"].as_bool(), p["timeout_ms"].as_u64()), (Some("acme.lint"), Some(false), Some(CALL_TIMEOUT_MS)));
            assert_eq!(p["network"].as_bool(), Some(false), "a gate is off the network, as a command gate is");
            assert_eq!(p["cwd"].as_str(), Some(dir.path().to_str().unwrap()));
            assert_eq!((p["input"]["gate"].as_str(), p["input"]["station"].as_str(), p["input"]["run"].as_str()), (Some("lint"), Some("a"), Some("f-1")));
            assert!(p["run_id"].as_str().unwrap().starts_with("flow.plugin-"));
        }
        // No application's gates: a name nobody offers is an error, not a pass.
        let alone = HarnixGates { app: None, plugins: calls };
        assert_eq!(alone.run(&rec, "a", "nowhere").await.verdict, crate::GateVerdict::Error);
    }

    #[tokio::test]
    async fn a_failed_call_or_an_answer_that_is_no_result_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let rec = record(dir.path()).await;
        let map: SharedMap = Arc::default();
        *map.write().unwrap() = PluginMap::build(&[("acme".into(), Provided { gates: [("lint".to_string(), Target::Function("acme.lint".into()))].into(), steps: [("ship".to_string(), Target::Function("acme.ship".into()))].into() })]);
        for (answer, says) in [
            (json!({"ok": false, "error": {"code": "refused", "message": "deny rule"}}), "refused: deny rule"),
            (json!({"ok": true, "value": 42}), "not a gate's result"),
        ] {
            let fake = Arc::new(Fake { calls: Mutex::default(), answer });
            let gates = HarnixGates { app: None, plugins: PluginCalls::new(fake, map.clone(), Box::new(|| None)) };
            let r = gates.run(&rec, "a", "lint").await;
            assert!(r.verdict == crate::GateVerdict::Error && r.summary.contains(says), "{}", r.summary);
        }
        let fake = Arc::new(Fake { calls: Mutex::default(), answer: json!({"ok": true, "value": {"shipped": true}}) });
        let steps = HarnixPrograms { app: None, plugins: PluginCalls::new(fake.clone(), map, Box::new(|| None)) };
        assert_eq!(steps.run("ship", &rec, Some(&json!({"n": 1}))).await.unwrap(), json!({"shipped": true}));
        let p = fake.calls.lock().unwrap()[0].1.clone();
        assert_eq!((p["writes"].as_bool(), p["input"]["step"].as_str(), &p["input"]["item"]), (Some(true), Some("ship"), &json!({"n": 1})));
        assert!(p.get("network").is_none(), "a step is the plugin's own work: its network is not cut");
        assert!(steps.run("nowhere", &rec, None).await.unwrap_err().contains("no enabled plugin"));
    }
}
