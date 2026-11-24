//! Running a gate the kernel handed out: a `command` gate by the host's commands, a `host` one by
//! the host's checks.

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::dispatch::settle;
use super::host::{CommandRun, Commands};
use super::Runner;
use crate::kernel::engine::Engine;
use crate::kernel::host::{GateResult, Outcome};
use crate::kernel::parts::GateKind;
use crate::kernel::run::RunRecord;
use crate::kernel::FlowError;

/// A gate's work item: run it, and hand its result to the kernel.
pub(crate) async fn run_gate(rn: &Arc<Runner>, run: String, station: String, round: u32, gate: String) {
    let engine = rn.engine();
    let rec = match engine.record(&run).await {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!(run, error = %e, "gate not run");
            return;
        }
    };
    let result = match rec.parts.gates.get(&gate) {
        Some(g) if g.kind == GateKind::Command => {
            command_gate(rn.cfg.command_gates, rn.cfg.commands.as_ref(), engine, &rec, &station, g).await
        }
        Some(_) => match &rn.cfg.gates {
            Some(gs) => gs.run(&rec, &station, &gate).await,
            None => GateResult {
                pass: false,
                detail: format!("the host runs no checks: {gate} cannot run"),
            },
        },
        None => GateResult {
            pass: false,
            detail: format!("gate {gate} was not in the packs when the run started"),
        },
    };
    let r = offer_result(engine, rn.cancelled(), &run, &station, round, &gate, result).await;
    settle(rn, &run, "gate_result", r).await;
}

/// The first wait before a gate's result is offered again after a conflict; it doubles each time.
const OFFER_AGAIN_AFTER: Duration = Duration::from_millis(50);
/// The longest wait between two offers.
const OFFER_AGAIN_AT_MOST: Duration = Duration::from_secs(5);

/// Hand a gate's result to the kernel until it is taken. Each offer is a whole operation — the
/// run loaded afresh, the result applied, the commit retried on a conflict as every operation
/// is — so a run busy enough to outlast those retries only delays the result: it is offered
/// again after a wait that grows, for as long as the runner runs. A command may take minutes and
/// change things outside the run; running it again because one commit lost a race would be
/// wrong, and dropping its result would leave the station waiting for good.
///
/// Stopping is the one way out without an answer, and it loses nothing either: the gate is still
/// waiting in the run, and the next start runs it again (`recover`).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn offer_result(
    engine: &Engine,
    stopping: &CancellationToken,
    run: &str,
    station: &str,
    round: u32,
    gate: &str,
    result: GateResult,
) -> crate::Result<Outcome> {
    let mut wait = OFFER_AGAIN_AFTER;
    loop {
        match engine.gate_result(run, station, round, gate, result.clone()).await {
            Err(FlowError::Conflict(why)) => {
                tracing::warn!(run, station, gate, why, "a gate's result met conflicts; offered again");
                tokio::select! {
                    _ = tokio::time::sleep(wait) => {}
                    _ = stopping.cancelled() => {
                        tracing::warn!(run, station, gate, "a gate's result not recorded before stopping; the gate runs again at the next start");
                        return Err(FlowError::Conflict(why));
                    }
                }
                wait = (wait * 2).min(OFFER_AGAIN_AT_MOST);
            }
            r => return r,
        }
    }
}

/// Run a `command` gate where the run works, through the host's [`Commands`]: in its `cwd`
/// (references resolved; a relative one under the run's workspace), else the run's workspace;
/// passes on exit status 0. Refused unless the host turned command gates on (`allowed`), and
/// failed when it runs no commands.
///
/// The run reaches the command in its environment, never in the command line — `FLOW_RUN`,
/// `FLOW_STATION`, `FLOW_WORKSPACE` (the project, or the run's own directory),
/// `FLOW_CONTEXT_FILE` (the reference context as JSON, `context.json` of the station in the run's
/// process directory) and, when it is small, `FLOW_CONTEXT` itself. The end of its output is the
/// result, and what the host handed back of it is kept beside the context as `gate-<gate>.log`.
pub(crate) async fn command_gate(
    allowed: bool,
    commands: Option<&Arc<dyn Commands>>,
    engine: &Engine,
    rec: &RunRecord,
    station: &str,
    g: &crate::GateDef,
) -> GateResult {
    let fail = |detail: String| GateResult { pass: false, detail };
    if !allowed {
        return fail(format!("command gates are not turned on here: {} cannot run", g.name));
    }
    let Some(commands) = commands else {
        return fail(format!("the host runs no commands: {} cannot run", g.name));
    };
    let Some(command) = g.command.clone().filter(|c| !c.trim().is_empty()) else {
        return fail(format!("gate {} has no command", g.name));
    };
    let (Some(ws), Some(station_dir)) = (engine.workspace_for(rec), super::project::station_dir(engine, rec, station)) else {
        return fail(format!("gate {}: the run has no workspace", g.name));
    };
    let ctx = crate::kernel::refs::context_in(rec, None, None, ws.to_str());
    let cwd = match &g.cwd {
        Some(c) => match crate::kernel::refs::resolve_str(c, &ctx) {
            Value::String(s) if !s.is_empty() => {
                let p = std::path::PathBuf::from(&s);
                if p.is_absolute() {
                    p
                } else {
                    ws.join(p)
                }
            }
            _ => return fail(format!("gate {}: cwd {c} resolves to nothing", g.name)),
        },
        None => ws.clone(),
    };
    let context = ctx.to_string();
    let context_file = station_dir.join("context.json");
    let written = std::fs::create_dir_all(&cwd)
        .and_then(|_| std::fs::create_dir_all(&station_dir))
        .and_then(|_| std::fs::write(&context_file, &context));
    if let Err(e) = written {
        return fail(format!("gate {}: {}: {e}", g.name, cwd.display()));
    }
    let path = |p: &std::path::Path| p.to_string_lossy().into_owned();
    let mut env = vec![
        ("FLOW_RUN".to_string(), rec.id.clone()),
        ("FLOW_STATION".to_string(), station.to_string()),
        ("FLOW_WORKSPACE".to_string(), path(&ws)),
        ("FLOW_CONTEXT_FILE".to_string(), path(&context_file)),
    ];
    if context.len() <= GATE_CONTEXT_INLINE {
        env.push(("FLOW_CONTEXT".to_string(), context));
    }
    let seconds = g.timeout_seconds();
    let done = commands
        .run(CommandRun {
            run: rec.id.clone(),
            station: station.to_string(),
            gate: g.name.clone(),
            command: command.clone(),
            cwd,
            env,
            timeout: Duration::from_secs(seconds),
            project_root: rec.project_root.as_deref().map(std::path::PathBuf::from),
        })
        .await;
    // The host's note goes after what the runner says, on a line of its own.
    let noted = |detail: String| match done.note.as_deref().filter(|n| !n.is_empty()) {
        Some(note) if detail.is_empty() => note.to_string(),
        Some(note) => format!("{detail}\n{note}"),
        None => detail,
    };
    if let Some(e) = &done.error {
        return fail(noted(format!("`{command}` did not run: {e}")));
    }
    let log = station_dir.join(format!("gate-{}.log", g.name));
    if let Err(e) = std::fs::write(&log, &done.output) {
        tracing::warn!(run = rec.id, gate = g.name, error = %e, "a gate's log not written");
    }
    let tail: String = {
        let chars: Vec<char> = done.output.trim().chars().collect();
        chars[chars.len().saturating_sub(GATE_OUTPUT_KEPT)..].iter().collect()
    };
    if done.timed_out {
        return fail(noted(format!("`{command}` ran longer than {seconds}s")));
    }
    match done.exit {
        Some(0) => GateResult { pass: true, detail: noted(tail) },
        code => fail(noted(format!(
            "`{command}` exited with {}{}",
            code.map_or("a signal".to_string(), |c| c.to_string()),
            if tail.is_empty() { String::new() } else { format!(": {tail}") }
        ))),
    }
}

/// The largest context also given inline (`FLOW_CONTEXT`); a larger one only by its file.
const GATE_CONTEXT_INLINE: usize = 32 * 1024;

/// How much of a command gate's output its result keeps (the end of it).
const GATE_OUTPUT_KEPT: usize = 2000;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::host::{Gates, RunStore, StoreError, WorkItem};
    use crate::kernel::run::{Actor, CheckStatus, StationStatus};
    use crate::runner::{CommandResult, RunnerConfig, ScriptedHost};
    use crate::{CreateIn, Hooked, ManualClock, MemPacks, MemStore, ProjectLayout};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A store whose next `n` commits conflict, `n` being what the counter holds.
    fn flaky() -> (Arc<Hooked<MemStore>>, Arc<AtomicUsize>) {
        let conflicts = Arc::new(AtomicUsize::new(0));
        let left = conflicts.clone();
        let store = Hooked::new(MemStore::new()).check_commits(move |_| {
            match left.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)) {
                Ok(_) => Err(StoreError::Conflict("injected".into())),
                Err(_) => Ok(()),
            }
        });
        (Arc::new(store), conflicts)
    }

    /// The host's checks: every one passes.
    struct Passes;

    #[async_trait::async_trait]
    impl Gates for Passes {
        async fn run(&self, _: &RunRecord, _: &str, gate: &str) -> GateResult {
            GateResult {
                pass: true,
                detail: format!("{gate} passed"),
            }
        }
    }

    /// A run whose first station waits for gate `gate`, and the runner it runs in.
    struct Gated {
        rn: Arc<Runner>,
        engine: Arc<Engine>,
        run: String,
        work: WorkItem,
        _ws: tempfile::TempDir,
    }

    impl Gated {
        async fn new(gate_def: &str, store: Arc<dyn RunStore>, configure: impl FnOnce(&mut RunnerConfig)) -> Self {
            let name = serde_yaml::from_str::<Value>(gate_def).unwrap()["name"].as_str().unwrap().to_string();
            let packs = MemPacks::new()
                .command_gates()
                .check("lint")
                .gate_def(gate_def)
                .flow(&format!(
                    "{{name: g, stations: [{{id: a, exit: [{{kind: gate, gate: {name}}}]}}, {{id: b, exit: [{{kind: confirm}}]}}]}}"
                ));
            let ws = tempfile::tempdir().unwrap();
            let engine = Arc::new(
                Engine::new(store, Arc::new(packs))
                    .with_clock(Arc::new(ManualClock::new(1_000_000)))
                    .with_workspaces(ws.path())
                    .with_layout(ProjectLayout::new(".harnix", ws.path().join("worktrees"), "harnix/flow")),
            );
            let mut cfg = RunnerConfig { lease_ms: 60_000, guarded: vec![], ..Default::default() };
            configure(&mut cfg);
            let rn = Runner::for_tests_with(engine.clone(), ScriptedHost::new(), cfg);
            let o = engine
                .create(
                    CreateIn {
                        flow: "g".into(),
                        subject: "s".into(),
                        ..Default::default()
                    },
                    Actor::device("d"),
                )
                .await
                .unwrap();
            let run = o.value["run"].as_str().unwrap().to_string();
            let work = o
                .work
                .into_iter()
                .find(|w| matches!(w, WorkItem::Gate { .. }))
                .expect("the gate is handed out");
            Gated { rn, engine, run, work, _ws: ws }
        }
        async fn run_it(&self) {
            let WorkItem::Gate { run, station, round, gate } = self.work.clone() else {
                unreachable!()
            };
            run_gate(&self.rn, run, station, round, gate).await;
        }
        /// The station's status and its gate check's.
        async fn judged(&self) -> (StationStatus, CheckStatus, String) {
            let rec = self.engine.record(&self.run).await.unwrap();
            let st = &rec.stations["a"];
            let c = st.checks.iter().find(|c| c.kind == "gate").unwrap();
            (st.status, c.status, c.detail.clone())
        }
    }

    /// The host's commands, answering as told and keeping what they were asked to run.
    struct Told {
        asked: std::sync::Mutex<Vec<CommandRun>>,
        answer: CommandResult,
    }

    impl Told {
        fn new(answer: CommandResult) -> Arc<Self> {
            Arc::new(Self { asked: Default::default(), answer })
        }
        fn asked(&self) -> Vec<CommandRun> {
            self.asked.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl Commands for Told {
        async fn run(&self, c: CommandRun) -> CommandResult {
            self.asked.lock().unwrap().push(c);
            self.answer.clone()
        }
    }

    fn exited(code: i32, output: &str) -> CommandResult {
        CommandResult { exit: Some(code), output: output.into(), ..Default::default() }
    }

    /// Command gates on, run by `commands`.
    fn by(commands: &Arc<Told>) -> impl FnOnce(&mut RunnerConfig) {
        let commands: Arc<dyn Commands> = commands.clone();
        move |cfg| {
            cfg.command_gates = true;
            cfg.commands = Some(commands);
        }
    }

    /// The host is asked to run the command where the run works, with the run in its environment;
    /// what it printed is the station's log and the end of it the detail.
    #[tokio::test]
    async fn a_command_gate_passes_on_status_0_where_the_run_works() {
        let told = Told::new(exited(0, "built\n"));
        let g = Gated::new("{name: build, kind: command, command: 'make build', timeout_seconds: 30}", Arc::new(MemStore::new()), by(&told)).await;
        g.run_it().await;
        let (station, check, detail) = g.judged().await;
        assert_eq!((station, check), (StationStatus::Passed, CheckStatus::Pass), "{detail}");
        assert_eq!(detail, "built");
        let asked = told.asked();
        assert_eq!(asked.len(), 1);
        let c = &asked[0];
        assert_eq!((c.run.as_str(), c.station.as_str(), c.gate.as_str(), c.command.as_str()), (g.run.as_str(), "a", "build", "make build"));
        assert_eq!(c.timeout, Duration::from_secs(30));
        let ws = g._ws.path().join(&g.run);
        assert_eq!(c.cwd, ws, "the run's workspace");
        let env: std::collections::BTreeMap<&str, &str> = c.env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(env.keys().copied().collect::<Vec<_>>(), ["FLOW_CONTEXT", "FLOW_CONTEXT_FILE", "FLOW_RUN", "FLOW_STATION", "FLOW_WORKSPACE"]);
        assert_eq!((env["FLOW_RUN"], env["FLOW_STATION"]), (g.run.as_str(), "a"));
        assert_eq!(env["FLOW_WORKSPACE"], ws.to_string_lossy());
        // The context it reads and what it printed, in the station's process directory.
        let dir = ws.join(".harnix/runs").join(&g.run).join("stations/a");
        assert_eq!(env["FLOW_CONTEXT_FILE"], dir.join("context.json").to_string_lossy());
        let context: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("context.json")).unwrap()).unwrap();
        assert_eq!(context["run"], g.run.as_str());
        assert_eq!(serde_json::from_str::<Value>(env["FLOW_CONTEXT"]).unwrap(), context);
        assert_eq!(std::fs::read_to_string(dir.join("gate-build.log")).unwrap(), "built\n");
        assert!(!ws.join(".flow").exists());
    }

    /// A relative `cwd` is under the run's workspace, and made.
    #[tokio::test]
    async fn a_command_gates_cwd_is_under_the_runs_workspace() {
        let told = Told::new(exited(0, ""));
        let g = Gated::new("{name: build, kind: command, command: 'true', cwd: sub/dir}", Arc::new(MemStore::new()), by(&told)).await;
        g.run_it().await;
        let cwd = told.asked()[0].cwd.clone();
        assert_eq!(cwd, g._ws.path().join(&g.run).join("sub/dir"));
        assert!(cwd.is_dir());
    }

    #[tokio::test]
    async fn a_command_gate_fails_on_any_other_status_with_the_end_of_its_output() {
        let told = Told::new(exited(3, "nope\n"));
        let g = Gated::new("{name: build, kind: command, command: 'exit 3'}", Arc::new(MemStore::new()), by(&told)).await;
        g.run_it().await;
        let (station, check, detail) = g.judged().await;
        assert_eq!(check, CheckStatus::Fail);
        assert_ne!(station, StationStatus::Passed);
        assert!(detail.contains("exited with 3: nope"), "{detail}");
        let signal = Told::new(CommandResult { exit: None, ..Default::default() });
        let g = Gated::new("{name: build, kind: command, command: 'x'}", Arc::new(MemStore::new()), by(&signal)).await;
        g.run_it().await;
        assert!(g.judged().await.2.contains("exited with a signal"));
    }

    #[tokio::test]
    async fn a_command_gate_runs_only_where_command_gates_are_turned_on() {
        let told = Told::new(exited(0, ""));
        let commands: Arc<dyn Commands> = told.clone();
        let g = Gated::new("{name: build, kind: command, command: 'true'}", Arc::new(MemStore::new()), |cfg| cfg.commands = Some(commands)).await;
        g.run_it().await;
        let (_, check, detail) = g.judged().await;
        assert_eq!(check, CheckStatus::Fail);
        assert!(detail.contains("command gates are not turned on here"), "{detail}");
        assert!(told.asked().is_empty());
    }

    #[tokio::test]
    async fn a_command_gate_fails_where_the_host_runs_no_commands() {
        let g = Gated::new("{name: build, kind: command, command: 'true'}", Arc::new(MemStore::new()), |cfg| cfg.command_gates = true).await;
        g.run_it().await;
        let (_, check, detail) = g.judged().await;
        assert_eq!(check, CheckStatus::Fail);
        assert!(detail.contains("the host runs no commands: build cannot run"), "{detail}");
    }

    #[tokio::test]
    async fn a_command_that_ran_out_of_time_or_did_not_run_fails_with_the_hosts_note() {
        let late = Told::new(CommandResult { timed_out: true, note: Some("ran here".into()), ..Default::default() });
        let g = Gated::new("{name: build, kind: command, command: 'sleep 30', timeout_seconds: 1}", Arc::new(MemStore::new()), by(&late)).await;
        g.run_it().await;
        let (_, check, detail) = g.judged().await;
        assert_eq!(check, CheckStatus::Fail);
        assert_eq!(detail, "`sleep 30` ran longer than 1s\nran here");
        let lost = Told::new(CommandResult { error: Some("refused".into()), ..Default::default() });
        let g = Gated::new("{name: build, kind: command, command: 'x'}", Arc::new(MemStore::new()), by(&lost)).await;
        g.run_it().await;
        assert_eq!(g.judged().await.2, "`x` did not run: refused");
        let noted = Told::new(CommandResult { exit: Some(0), note: Some("ran here".into()), ..Default::default() });
        let g = Gated::new("{name: build, kind: command, command: 'true'}", Arc::new(MemStore::new()), by(&noted)).await;
        g.run_it().await;
        let (_, check, detail) = g.judged().await;
        assert_eq!((check, detail.as_str()), (CheckStatus::Pass, "ran here"));
    }

    /// More conflicts than one operation retries: the result is offered again, not dropped.
    #[tokio::test(start_paused = true)]
    async fn a_gates_result_outlasts_more_conflicts_than_one_commit_retries() {
        let (store, conflicts) = flaky();
        let g = Gated::new("{name: lint, kind: host}", store.clone(), |cfg| cfg.gates = Some(Arc::new(Passes))).await;
        conflicts.store(3 * crate::DEFAULT_RETRIES - 1, Ordering::SeqCst);
        g.run_it().await;
        assert_eq!(conflicts.load(Ordering::SeqCst), 0);
        let (station, check, _) = g.judged().await;
        assert_eq!((station, check), (StationStatus::Passed, CheckStatus::Pass));
    }

    /// Stopping while the result still meets conflicts: the gate is still waiting, and the next
    /// start hands it out again.
    #[tokio::test(start_paused = true)]
    async fn a_gates_result_not_recorded_before_stopping_runs_again_at_the_next_start() {
        let (store, conflicts) = flaky();
        let g = Gated::new("{name: lint, kind: host}", store.clone(), |cfg| cfg.gates = Some(Arc::new(Passes))).await;
        conflicts.store(usize::MAX, Ordering::SeqCst);
        let stop = async {
            tokio::time::sleep(Duration::from_secs(60)).await;
            g.rn.cancelled().cancel();
        };
        tokio::join!(g.run_it(), stop);
        conflicts.store(0, Ordering::SeqCst);
        let (_, check, _) = g.judged().await;
        assert_eq!(check, CheckStatus::Wait);
        let rec = g.engine.record(&g.run).await.unwrap();
        let again = g.engine.dispatched_work(&rec, g.engine.clock().now_ms());
        assert_eq!(again, vec![g.work.clone()]);
    }
}
