//! The runner end to end: a flow pack driven from start to finish by the real kernel over a memory
//! store, its sessions played by `ScriptedHost` — no model, no Harnix, no network. What the LIVE
//! flow specs see through a whole backend, here in a second.
#![cfg(feature = "runner")]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use harnix_flow::runner::{CatalogPacks, Decision, Runner, RunnerConfig, ScriptedHost, SessionHost, Turn, TOOL_SUBMIT};
use harnix_flow::*;
use serde_json::{json, Value};

const T0: u64 = 1_794_787_200_000;

/// The runner over the example pack (`packs/examples`), with `packs` over it when given.
fn runner(host: Arc<ScriptedHost>, extra: Option<MemPacks>, data: &Path) -> (Arc<Runner>, Arc<Engine>) {
    runner_with(host, extra, data, false)
}

/// [`runner`], the host starting sub-agents when `host_agents`.
fn runner_with(host: Arc<ScriptedHost>, extra: Option<MemPacks>, data: &Path, host_agents: bool) -> (Arc<Runner>, Arc<Engine>) {
    runner_on(host, extra, data, host_agents, Arc::new(ManualClock::new(T0)))
}

/// [`runner_with`], on the clock given.
fn runner_on(host: Arc<ScriptedHost>, extra: Option<MemPacks>, data: &Path, host_agents: bool, clock: Arc<ManualClock>) -> (Arc<Runner>, Arc<Engine>) {
    let cfg = RunnerConfig {
        profiles: vec!["flow-harnix".into(), "flow-code".into()],
        submit_profiles: ["flow-harnix".to_string(), "flow-code".to_string()].into(),
        main_profile: Some("flow-harnix".into()),
        project_profiles: ["flow-code".to_string()].into(),
        lease_ms: 60_000,
        tick_ms: 1000,
        ..Default::default()
    };
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("packs/examples");
    let mut dir = DirPacks::new([examples]);
    if let Some(extra) = extra {
        dir = dir.with_builtin(extra);
    }
    let packs = CatalogPacks::over(&cfg, vec![], Arc::new(dir));
    let layout = ProjectLayout::new(".harnix", data.join("worktrees"), "harnix/flow");
    packs.set_layout(layout.clone());
    let engine = Arc::new(
        Engine::new(Arc::new(MemStore::new()), Arc::new(packs))
            .with_clock(clock)
            .with_lease_ms(60_000)
            .with_submit_scenes(cfg.profiles.clone())
            .with_main_scene("flow-harnix")
            .with_guarded(cfg.guarded.clone())
            .with_workspaces(data.join("workspaces"))
            .with_layout(layout)
            .with_host_agents(host_agents),
    );
    (Runner::new(engine.clone(), host, cfg), engine)
}

/// Wait until `run` is over or waits for a person, and nothing of the runner's is in hand.
async fn settled(engine: &Engine, run: &str, status: RunStatus) -> RunRecord {
    let deadline = Duration::from_secs(600);
    let waited = tokio::time::timeout(deadline, async {
        loop {
            tokio::task::yield_now().await;
            tokio::time::sleep(Duration::from_millis(50)).await;
            let rec = engine.record(run).await.unwrap();
            if rec.status == status {
                return rec;
            }
        }
    })
    .await;
    match waited {
        Ok(rec) => rec,
        Err(_) => panic!("run {run} did not reach {status:?}: {:?}", engine.get(run).await.map(|v| v.record.phase())),
    }
}

async fn start(rn: &Arc<Runner>, flow: &str, project: Option<&Path>) -> String {
    let input = CreateIn {
        flow: flow.into(),
        subject: "the repo".into(),
        project_root: project.map(|p| p.to_string_lossy().into_owned()),
        ..Default::default()
    };
    let o = rn.start_run(input, Actor::device("d")).await.unwrap();
    let run = o.value["run"].as_str().unwrap().to_string();
    rn.apply(o).await;
    run
}

/// The example pack from start to finish: the main Agent reviews in the run's main session, a
/// person sends it back once and then approves. What the host is asked for is in the flow's own
/// words; the run is told over.
#[tokio::test(start_paused = true)]
async fn the_example_pack_runs_from_start_to_finish_in_the_main_session() {
    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    host.main(vec![
        Turn::Ends { output: Some(json!({"summary": "one thing", "findings": [{"severity": "low", "text": "a typo"}]})) },
        Turn::Ends { output: Some(json!({"summary": "two things", "findings": []})) },
    ]);
    let (rn, engine) = runner(host.clone(), None, data.path());
    rn.start().await;
    let run = start(&rn, "example-review", None).await;

    // The main session: opened under the run's main key, titled after the run, asking about the
    // guarded tools and what the policy names.
    let rec = settled(&engine, &run, RunStatus::Active).await;
    let waiting = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let v = engine.get(&run).await.unwrap();
            if v.record.stations.get("approve").is_some_and(|s| s.status == StationStatus::Working) {
                return v.record;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the review handed in and approve waits");
    let main = host.opened().into_iter().find(|s| s.main).expect("the main session was opened");
    assert_eq!(main.key, format!("flow:{run}#@main"));
    assert_eq!(main.profile, "flow-harnix");
    assert_eq!(main.delivery, Delivery::FlowSubmit);
    assert!(main.title.as_deref().unwrap().contains(&run), "{:?}", main.title);
    assert!(main.asks.iter().any(|a| a == "Write") && main.asks.iter().any(|a| a == "Bash"), "{:?}", main.asks);
    assert_eq!(main.tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["flow_state", TOOL_SUBMIT, "flow_propose", "flow_command"]);
    let main_id = host.session_of(&main.key).unwrap();
    assert_eq!(rec.main_session(), Some(main_id.as_str()));
    // The task's message: the protocol layer, the rule, the skill.
    let sent = host.sent_to(&main_id);
    assert_eq!(sent.len(), 1, "{sent:#?}");
    assert!(sent[0].contains("review-honest") && sent[0].contains("flow_submit"), "{}", sent[0]);
    assert_eq!(waiting.stations["review"].status, StationStatus::Passed);
    assert_eq!(waiting.stations["review"].task("review").unwrap().output.as_ref().unwrap()["summary"], "one thing");
    // The hand-in came from the main session's turn, and its history says which; what the
    // runner did before any turn says none.
    let history = engine.history(&run).await.unwrap();
    let submitted = history.iter().find(|h| h.op == "submit").expect("a submit entry");
    assert!(submitted.turn.as_deref().is_some_and(|t| !t.is_empty()), "{submitted:?}");
    assert!(history.iter().filter(|h| h.seq > submitted.seq && h.turn.is_some()).all(|h| h.turn == submitted.turn));
    assert!(history.iter().filter(|h| h.op == "create" || h.op == "attach_main").all(|h| h.turn.is_none()), "{history:#?}");
    assert!(history.iter().all(|h| h.agent_task.is_none() && h.agent_session.is_none()));

    // A person sends it back: the main session is told again, then approves.
    let by = Actor::device("d");
    rn.settle(engine.confirm(&run, "approve", false, Some("look again"), by.clone()).await).await.unwrap();
    rn.settle(engine.rework(&run, "review", None, "look again", by.clone()).await).await.unwrap();
    let again = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if host.sent_to(&main_id).len() == 2 && engine.record(&run).await.unwrap().stations["review"].status == StationStatus::Passed {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    assert!(again.is_ok(), "the second round handed in");
    rn.settle(engine.confirm(&run, "approve", true, None, by).await).await.unwrap();
    let done = settled(&engine, &run, RunStatus::Finished).await;
    assert_eq!(done.stations["review"].round, 2);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(host.over(), [run.as_str()], "the host hears the run is over");
    assert!(rn.stop(Duration::from_secs(5)).await);
}

/// A station with a session of its own, judged call by call: a write the policy denies is refused
/// with the policy's reason, the turn ends with nothing, the session is nudged and hands in.
#[tokio::test(start_paused = true)]
async fn a_stations_own_session_is_judged_call_by_call_and_nudged() {
    let data = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    host.station(
        "fix",
        vec![
            Turn::Asks {
                tool: "Write".into(),
                paths: vec![project.path().join("src/a.rs").to_string_lossy().into_owned()],
                input: Value::Null,
                then: Box::new(Turn::Ends { output: Some(json!({"changed": ["src/a.rs"]})) }),
            },
            Turn::Ends { output: Some(json!({"changed": []})) },
        ],
    );
    host.trust(project.path(), true);
    let extra = MemPacks::new().skill("fix", "Fix it.").flow(
        "{name: own, stations: [{id: fix, executor: {kind: session, scene: flow-code, session: new}, skill: fix, \
         policies: [read-only], output: {type: object, required: [changed]}, exit: [{kind: output}]}, {id: done, exit: [{kind: confirm}]}]}",
    );
    let (rn, engine) = runner(host.clone(), Some(extra), data.path());
    rn.start().await;
    let run = start(&rn, "own", Some(project.path())).await;
    let waiting = tokio::time::timeout(Duration::from_secs(120), async {
        loop {
            let rec = engine.record(&run).await.unwrap();
            if rec.stations["fix"].status == StationStatus::Passed {
                return rec;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the station passed");
    let own = host.opened().into_iter().find(|s| !s.main).expect("a session of the station's own");
    assert!(own.key.starts_with(&format!("flow:{run}/fix/fix@")), "{}", own.key);
    // A submit profile: the session hands in with `flow_submit`, and is given no output schema.
    assert_eq!((own.profile.as_str(), own.delivery), ("flow-code", Delivery::FlowSubmit));
    assert_eq!(own.project_root.as_deref(), Some(project.path()));
    assert!(own.output_schema.is_none());
    // The write was refused with the policy's words; the turn ended with nothing; the nudge.
    let answers = host.answers();
    assert_eq!(answers.len(), 1, "{answers:?}");
    let Decision::Deny { reason } = &answers[0].2 else { panic!("{answers:?}") };
    assert!(reason.contains("changes nothing"), "{reason}");
    let id = host.session_of(&own.key).unwrap();
    let sent = host.sent_to(&id);
    assert_eq!(sent.len(), 2, "{sent:#?}");
    assert!(sent[1].starts_with("Your flow task is not handed in yet"), "{}", sent[1]);
    assert_eq!(waiting.stations["fix"].task("fix").unwrap().output, Some(json!({"changed": []})));
    // The task's session is recorded on the run, and the process directory is in the project.
    assert_eq!(waiting.stations["fix"].task("fix").unwrap().session.as_deref(), Some(id.as_str()));
    assert!(project.path().join(".harnix/runs").join(&run).join("task.json").is_file());
    assert!(rn.stop(Duration::from_secs(5)).await);
}

/// The runner restarted while a task's session was idle: the next runner finds the session the
/// record names, takes the task up under the same claim, and nudges it rather than telling it
/// everything again.
#[tokio::test(start_paused = true)]
async fn a_restart_takes_up_the_work_in_the_sessions_the_records_name() {
    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    host.station("a", vec![Turn::Runs, Turn::Ends { output: Some(json!({"n": 1})) }]);
    let extra = MemPacks::new().skill("do", "Do it.").flow(
        "{name: f, stations: [{id: a, executor: {kind: session, scene: flow-harnix, session: new}, skill: do, \
         output: {type: object, required: [n]}, exit: [{kind: output}]}, {id: b, exit: [{kind: confirm}]}]}",
    );
    let (rn, engine) = runner(host.clone(), Some(extra), data.path());
    rn.start().await;
    let run = start(&rn, "f", None).await;
    let own_key = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if let Some(s) = host.opened().into_iter().find(|s| !s.main) {
                if host.sent_to(&host.session_of(&s.key).unwrap()).len() == 1 {
                    return s.key;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the task was sent");
    let id = host.session_of(&own_key).unwrap();
    // The first runner stops while the turn runs; the turn ends while nobody watches.
    assert!(rn.stop(Duration::from_secs(5)).await);
    host.interrupt(&id).await.unwrap();
    assert!(host.interrupts().len() == 1);
    assert_eq!(engine.record(&run).await.unwrap().stations["a"].task("a").unwrap().status, TaskStatus::Claimed);

    // A second runner over the same store and host: the claim is still the dispatcher's.
    let again = Runner::new(engine.clone(), host.clone(), RunnerConfig { lease_ms: 60_000, ..Default::default() });
    again.start().await;
    let done = tokio::time::timeout(Duration::from_secs(120), async {
        loop {
            let rec = engine.record(&run).await.unwrap();
            if rec.stations["a"].status == StationStatus::Passed {
                return rec;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the task passed after the restart");
    let sent = host.sent_to(&id);
    assert_eq!(sent.len(), 2, "{sent:#?}");
    assert!(sent[1].starts_with("Your flow task is not handed in yet"), "nudged, not told again: {}", sent[1]);
    assert_eq!(host.opened().iter().filter(|s| !s.main).count(), 1, "no second session was opened");
    assert_eq!(done.stations["a"].task("a").unwrap().output, Some(json!({"n": 1})));
    assert!(again.stop(Duration::from_secs(5)).await);
}

/// The last task hands in mid-turn in the main session: the run is over then, and the session is
/// stopped and closed — after its turn has settled and been counted, the turn's tokens come with
/// its settlement (the engine's settle a moment after the interrupt). Closed at once, the last
/// station of every run counted nothing.
#[tokio::test(start_paused = true)]
async fn the_turn_a_run_ends_in_is_counted_before_its_session_is_closed() {
    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    host.main(vec![Turn::Runs]);
    let mut spent = Usage::of_turn(&json!({"input_tokens": 40, "output_tokens": 7}));
    spent.by_model.insert("m-1".into(), Tokens { input_tokens: 40, output_tokens: 7, ..Default::default() });
    host.interrupted_turns_spend(spent);
    let extra = MemPacks::new().skill("do", "Do it.").flow(
        "{name: f, stations: [{id: a, executor: {kind: session}, skill: do, output: {type: object}, exit: [{kind: output}]}]}",
    );
    let (rn, engine) = runner(host.clone(), Some(extra), data.path());
    rn.start().await;
    let run = start(&rn, "f", None).await;
    let sid = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if let Some(m) = host.opened().into_iter().find(|s| s.main) {
                if let Some(id) = host.session_of(&m.key).filter(|id| !host.sent_to(id).is_empty()) {
                    return id;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the task was sent");
    let r = rn.tools().call(&sid, TOOL_SUBMIT, json!({"output": {}})).await;
    assert!(!r.is_error, "{}", r.text);
    settled(&engine, &run, RunStatus::Finished).await;
    let usage = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let u = engine.record(&run).await.unwrap().stations["a"].usage();
            if u.turns > 0 {
                return u;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the turn's tokens were counted on the task");
    assert_eq!((usage.input_tokens, usage.by_model["m-1"].output_tokens), (40, 7));
    assert_eq!(host.interrupts(), std::slice::from_ref(&sid));
    tokio::time::timeout(Duration::from_secs(60), async {
        while host.lookup(&sid).await.unwrap().is_some() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("closed after");
    assert!(rn.stop(Duration::from_secs(5)).await);
}

/// A host that cannot open a session fails the attempt with why, and the run says so.
#[tokio::test(start_paused = true)]
async fn a_session_the_host_refuses_fails_the_attempt_with_why() {
    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    host.refuse(Some("no such profile here"));
    let extra = MemPacks::new().skill("do", "Do it.").flow(
        "{name: f, stations: [{id: a, executor: {kind: session, scene: flow-harnix, session: new}, skill: do, \
         output: {type: object}, exit: [{kind: output}]}]}",
    );
    let (rn, engine) = runner(host.clone(), Some(extra), data.path());
    rn.start().await;
    let run = start(&rn, "f", None).await;
    let rec = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let rec = engine.record(&run).await.unwrap();
            if rec.stations["a"].task("a").unwrap().status == TaskStatus::Failed {
                return rec;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the attempt failed");
    let error = rec.stations["a"].task("a").unwrap().error.clone().unwrap();
    assert!(error.contains("no session: refused: no such profile here"), "{error}");
    assert!(rn.stop(Duration::from_secs(5)).await);
}

/// A run started on a plugin's flow runs on once the plugin is gone (uninstalled: its directory
/// taken away): it pinned the definition and the plugin's policy when it started. The flow is no
/// longer offered.
#[tokio::test(start_paused = true)]
async fn a_run_of_a_plugins_flow_outlives_the_plugin() {
    let data = tempfile::tempdir().unwrap();
    let plugin = data.path().join("plugins/acme");
    std::fs::create_dir_all(plugin.join("flows")).unwrap();
    std::fs::create_dir_all(plugin.join("policies")).unwrap();
    std::fs::write(
        plugin.join("flows/plugged.yaml"),
        "name: plugged\nstations:\n  - {id: review, executor: {kind: session}, skill: review, policies: [acme-only], output: {type: object}, exit: [{kind: output}]}\n  - {id: approve, exit: [{kind: confirm}], rework_to: [review]}\n",
    )
    .unwrap();
    std::fs::write(
        plugin.join("policies/acme-only.yaml"),
        "name: acme-only\npermissions: [{effect: deny, tools: [WebFetch], message: not in acme's runs}]\n",
    )
    .unwrap();
    let host = ScriptedHost::new();
    host.main(vec![Turn::Ends { output: Some(json!({"first": true})) }, Turn::Ends { output: Some(json!({"again": true})) }]);
    let cfg = RunnerConfig {
        profiles: vec!["flow-harnix".into()],
        submit_profiles: ["flow-harnix".to_string()].into(),
        main_profile: Some("flow-harnix".into()),
        lease_ms: 60_000,
        tick_ms: 1000,
        ..Default::default()
    };
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("packs/examples");
    let with_plugin = DirPacks::new([examples]).with_plugin("acme", &plugin);
    assert_eq!((with_plugin.origin("plugged"), with_plugin.source("plugged").as_deref()), (Origin::Plugin, Some("acme")));
    let packs = Arc::new(CatalogPacks::over(&cfg, vec![], Arc::new(with_plugin)));
    let engine = Arc::new(
        Engine::new(Arc::new(MemStore::new()), packs.clone())
            .with_clock(Arc::new(ManualClock::new(T0)))
            .with_lease_ms(60_000)
            .with_submit_scenes(cfg.profiles.clone())
            .with_main_scene("flow-harnix")
            .with_workspaces(data.path().join("workspaces")),
    );
    let rn = Runner::new(engine.clone(), host.clone(), cfg);
    rn.start().await;
    let run = start(&rn, "plugged", None).await;
    let reviewed = |n: usize| {
        let engine = engine.clone();
        let run = run.clone();
        async move {
            tokio::time::timeout(Duration::from_secs(60), async {
                loop {
                    let rec = engine.record(&run).await.unwrap();
                    let review = &rec.stations["review"];
                    if review.round as usize >= n && review.status == StationStatus::Passed
                        && rec.stations.get("approve").is_some_and(|s| s.status == StationStatus::Working)
                    {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            })
            .await
            .expect("the review handed in and approve waits")
        }
    };
    reviewed(1).await;

    // The host replaces the plugin layer while the packs are in use, through the catalog's packs.
    engine.packs().set_plugins(vec![]);
    assert!(!engine.packs().flows().contains(&"plugged".to_string()));
    engine.packs().set_plugins(vec![PluginPack::new("acme", &plugin)]);
    assert_eq!(engine.packs().source("plugged").as_deref(), Some("acme"));

    // The plugin goes.
    std::fs::remove_dir_all(&plugin).unwrap();
    assert!(!engine.packs().flows().contains(&"plugged".to_string()));
    assert!(wire::defs_list(engine.packs().as_ref()).iter().all(|d| d.name != "plugged"));
    let rec = engine.record(&run).await.unwrap();
    assert_eq!(rec.def.name, "plugged");
    assert!(rec.parts.policies.contains_key("acme-only"), "pinned when it started");

    // It runs on: sent back, handed in again under the pinned policy, approved.
    let by = Actor::device("d");
    rn.settle(engine.confirm(&run, "approve", false, Some("again"), by.clone()).await).await.unwrap();
    rn.settle(engine.rework(&run, "review", None, "again", by.clone()).await).await.unwrap();
    reviewed(2).await;
    let main = host.opened().into_iter().find(|s| s.main).unwrap();
    assert!(main.asks.iter().any(|a| a == "WebFetch"), "{:?}", main.asks);
    rn.settle(engine.confirm(&run, "approve", true, None, by).await).await.unwrap();
    let done = settled(&engine, &run, RunStatus::Finished).await;
    assert_eq!(done.stations["review"].task("review").unwrap().output.as_ref().unwrap()["again"], true);
}

/// A run of no project's on an engine that keeps no directories of runs' own has nowhere to put
/// its output directory: it stays a relative name and nothing is made for it — not under whatever
/// directory this process works in.
#[tokio::test(start_paused = true)]
async fn a_run_with_no_place_of_its_own_makes_no_directory_where_the_process_works() {
    let host = ScriptedHost::new();
    let cfg = RunnerConfig { main_profile: Some("flow-harnix".into()), tick_ms: 1000, ..Default::default() };
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("packs/examples");
    let packs = CatalogPacks::over(&cfg, vec![], Arc::new(DirPacks::new([examples])));
    let engine = Arc::new(
        Engine::new(Arc::new(MemStore::new()), Arc::new(packs))
            .with_clock(Arc::new(ManualClock::new(T0)))
            .with_main_scene("flow-harnix"),
    );
    let rn = Runner::new(engine.clone(), host, cfg);
    let run = start(&rn, "example-review", None).await;
    let dir = engine.record(&run).await.unwrap().output_dir.expect("an output directory named");
    assert!(Path::new(&dir).is_relative(), "{dir}");
    assert!(!std::env::current_dir().unwrap().join(&dir).exists(), "{dir} made where the process works");
}

/// The main session's id, once the runner opened it.
async fn main_of(engine: &Engine, run: &str) -> String {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if let Some(s) = engine.record(run).await.unwrap().main_session() {
                return s.to_string();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the main session was opened")
}

fn whats(items: &[runner::Item]) -> Vec<&str> {
    items.iter().map(|i| i.what.as_str()).collect()
}

/// A task that is over is deleted with what it left but its deliverables. A step that fails —
/// its process directory cannot be removed — leaves the run marked and says so; deleting it again
/// goes on from there.
#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn a_deletion_that_fails_half_way_goes_on_when_asked_again() {
    use std::os::unix::fs::PermissionsExt;
    let data = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    let plain = MemPacks::new().flow("name: plain\nstations: [{id: a, exit: [{kind: confirm}]}]");
    let (rn, engine) = runner(host.clone(), Some(plain), data.path());
    rn.start().await;
    let run = start(&rn, "plain", Some(project.path())).await;
    let main = main_of(&engine, &run).await;

    // Still going: refused, nothing done.
    let e = rn.delete_run(&run, Actor::device("d")).await.unwrap_err();
    assert!(e.to_string().contains("is active"), "{e}");
    assert!(host.deleted().is_empty());

    rn.settle(engine.cancel(&run, "not needed", Actor::device("d")).await).await.unwrap();
    let rec = engine.record(&run).await.unwrap();
    let runs = project.path().join(".harnix/runs");
    let process = runs.join(&run);
    let output = std::path::PathBuf::from(rec.output_dir.clone().unwrap());
    assert!(process.join("task.json").is_file() && output.is_dir());
    std::fs::write(output.join("report.md"), "done\n").unwrap();

    std::fs::set_permissions(&runs, std::fs::Permissions::from_mode(0o555)).unwrap();
    let first = rn.delete_run(&run, Actor::device("d")).await.unwrap();
    std::fs::set_permissions(&runs, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(first.runs.len(), 1);
    let d = &first.runs[0];
    assert_eq!((d.run.as_str(), d.deleted), (run.as_str(), false));
    assert_eq!(whats(&d.removed), ["sessions"]);
    assert_eq!(whats(&d.failed), ["process_dir"]);
    assert_eq!(whats(&d.kept), ["output_dir"]);
    assert_eq!(host.deleted(), [(run.clone(), vec![main.clone()])]);
    // Marked: out of the list, still read, nothing else done with it.
    assert!(engine.list(RunQuery::default()).await.unwrap().is_empty());
    assert!(engine.record(&run).await.unwrap().deleting.is_some());

    let mut events = rn.events();
    let again = rn.delete_run(&run, Actor::device("d")).await.unwrap();
    let d = &again.runs[0];
    assert!(d.deleted && d.failed.is_empty(), "{d:?}");
    assert_eq!(whats(&d.removed), ["sessions", "process_dir", "record", "history"]);
    assert_eq!(d.kept[0].path.as_deref(), Some(output.to_str().unwrap()));
    assert_eq!(d.kept[0].why.as_deref(), Some("deliverables are kept"));
    assert!(!process.exists() && output.is_dir(), "the deliverables stay in the project");
    assert!(matches!(engine.get(&run).await, Err(FlowError::NotFound(_))));
    assert_eq!(events.recv().await.unwrap().kind, "run.deleted");
    let v = serde_json::to_value(&again).unwrap();
    assert_eq!(v["runs"][0]["removed"][1], json!({"what": "process_dir", "path": process.to_string_lossy()}));
}

/// A run of no project works in a directory of its own: taken away with it, unless its
/// deliverables are in there.
#[tokio::test(start_paused = true)]
async fn a_run_of_no_projects_own_directory_goes_unless_it_holds_its_deliverables() {
    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    let plain = MemPacks::new().flow("name: plain\nstations: [{id: a, exit: [{kind: confirm}]}]");
    let (rn, engine) = runner(host.clone(), Some(plain), data.path());
    rn.start().await;
    let by = || Actor::device("d");

    let empty = start(&rn, "plain", None).await;
    main_of(&engine, &empty).await;
    rn.settle(engine.cancel(&empty, "x", by()).await).await.unwrap();
    let ws = engine.workspace(&empty).unwrap();
    assert!(ws.join(".harnix/runs").join(&empty).is_dir());
    let d = rn.delete_run(&empty, by()).await.unwrap().runs.remove(0);
    assert!(d.deleted, "{d:?}");
    assert_eq!(whats(&d.removed), ["sessions", "process_dir", "workspace", "record", "history"]);
    assert!(d.kept.is_empty() && !ws.exists());

    let full = start(&rn, "plain", None).await;
    main_of(&engine, &full).await;
    rn.settle(engine.cancel(&full, "x", by()).await).await.unwrap();
    let out = std::path::PathBuf::from(engine.record(&full).await.unwrap().output_dir.unwrap());
    std::fs::write(out.join("report.md"), "done\n").unwrap();
    let d = rn.delete_run(&full, by()).await.unwrap().runs.remove(0);
    assert!(d.deleted, "{d:?}");
    assert_eq!(whats(&d.kept), ["workspace", "output_dir"]);
    assert!(d.kept[0].why.as_deref().unwrap().contains("deliverables"));
    assert!(out.join("report.md").is_file());
}

/// An output directory with nothing in it is no deliverable: it goes with its run, where one with
/// files stays.
#[tokio::test(start_paused = true)]
async fn an_empty_output_directory_goes_with_its_run() {
    let data = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let plain = MemPacks::new().flow("name: plain\nstations: [{id: a, exit: [{kind: confirm}]}]");
    let (rn, engine) = runner(ScriptedHost::new(), Some(plain), data.path());
    rn.start().await;
    let run = start(&rn, "plain", Some(project.path())).await;
    main_of(&engine, &run).await;
    rn.settle(engine.cancel(&run, "x", Actor::device("d")).await).await.unwrap();
    let output = std::path::PathBuf::from(engine.record(&run).await.unwrap().output_dir.unwrap());
    assert!(output.is_dir());
    let d = rn.delete_run(&run, Actor::device("d")).await.unwrap().runs.remove(0);
    assert!(d.deleted && d.kept.is_empty(), "{d:?}");
    assert!(whats(&d.removed).contains(&"output_dir") && !output.exists(), "{d:?}");
}

// ── sub-agents the host starts ──────────────────────────────────────────────────────────────

/// A sub-agent station over the items, then a person.
const FAN: &str = "{name: fan, inputs: {items: {schema: {type: array}}}, stations: [\
    {id: check, foreach: '${inputs.items}', executor: {kind: agent, agent_type: reviewer, model: small}, skill: report, \
     permissions: [{effect: allow, tools: [Write]}], output: {type: object, required: [ok]}, exit: [{kind: output}]},\
    {id: sign, exit: [{kind: confirm}]}]}";

fn fan_packs() -> MemPacks {
    MemPacks::new().skill("report", "Report what you found.").flow(FAN)
}

async fn start_fan(rn: &Arc<Runner>, items: Value) -> String {
    let input = CreateIn { flow: "fan".into(), subject: "the repo".into(), inputs: json!({"items": items}), ..Default::default() };
    let o = rn.start_run(input, Actor::device("d")).await.unwrap();
    let run = o.value["run"].as_str().unwrap().to_string();
    rn.apply(o).await;
    run
}

/// Wait until `ok` holds, the clock running.
async fn until<F: Fn() -> bool>(what: &str, ok: F) {
    tokio::time::timeout(Duration::from_secs(600), async {
        while !ok() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what}"));
}

async fn station_is(engine: &Engine, run: &str, station: &str, status: StationStatus) -> RunRecord {
    let deadline = tokio::time::timeout(Duration::from_secs(600), async {
        loop {
            let rec = engine.record(run).await.unwrap();
            if rec.stations.get(station).is_some_and(|s| s.status == status) {
                return rec;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
    deadline.await.unwrap_or_else(|_| panic!("station {station} of {run} never {status:?}"))
}

/// The host starts each item's sub-agent under the run's main session, at most `agents_per_run`
/// at once; none takes a turn of the main session, and each hands in by structured output, its
/// task's delivery naming it.
#[tokio::test(start_paused = true)]
async fn sub_agents_the_host_starts_run_side_by_side_at_most_so_many_at_once() {
    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    host.agent("check", vec![runner::AgentScript::Runs, runner::AgentScript::Runs, runner::AgentScript::Runs]);
    let written = MemPacks::new().skill("report", "Report what you found.").flow(&FAN.replace("skill: report,", "skill: report, writes: ['notes/${item}.md'],"));
    let (rn, engine) = runner_with(host.clone(), Some(written), data.path(), true);
    rn.set_agents_per_run(2);
    rn.start().await;
    let run = start_fan(&rn, json!(["a", "b", "c"])).await;
    until("two sub-agents started", || host.agents_running() == 2).await;
    tokio::time::sleep(Duration::from_secs(90)).await;
    assert_eq!(host.agents_started().len(), 2, "the third waits for a slot, its claim renewed");
    let rec = engine.record(&run).await.unwrap();
    assert!(rec.stations["check"].tasks.iter().all(|t| t.status == TaskStatus::Claimed), "{:?}", rec.stations["check"].tasks);

    let main = main_of(&engine, &run).await;
    assert!(host.sent_to(&main).is_empty(), "no turn of the main session");
    let spec = &host.agents_started()[0];
    assert_eq!(spec.parent, main);
    assert!(spec.tag.starts_with(&format!("flow:{run}/check/")) && spec.tag.contains('@'), "{}", spec.tag);
    assert_eq!(spec.agent_type.as_deref(), Some("reviewer"));
    assert_eq!(spec.model.as_deref(), Some("small"));
    assert_eq!(spec.disallowed_tools, [TOOL_SUBMIT]);
    assert_eq!(spec.output_schema, Some(json!({"type": "object", "required": ["ok"]})));
    let writes = spec.writes.as_ref().expect("the station's writes");
    assert!(writes.globs.len() == 1 && writes.globs[0].starts_with("notes/") && writes.globs[0].ends_with(".md"), "{writes:?}");
    assert!(spec.deny_read.is_empty(), "a run of no worktree is kept from nothing");
    assert!(spec.prompt.contains("You are a sub-agent of this run's main agent") && spec.prompt.contains("Report what you found."), "{}", spec.prompt);
    // Its own session is the task's, recorded on it.
    let first = host.agents_now()[0].clone();
    let task_of = |rec: &RunRecord| rec.stations["check"].tasks.iter().find(|t| t.session == first.agent).cloned();
    assert!(task_of(&rec).is_some(), "{:?}", rec.stations["check"].tasks);

    // One is over: the third takes its slot.
    host.finish_agent(&first.task, Some(json!({"ok": true})));
    until("the third started", || host.agents_started().len() == 3).await;
    assert_eq!(host.agents_running(), 2);
    for t in host.agents_now().into_iter().filter(|t| !t.status.is_over()) {
        host.finish_agent(&t.task, Some(json!({"ok": true})));
    }
    let rec = station_is(&engine, &run, "sign", StationStatus::Working).await;
    assert!(rec.stations["check"].tasks.iter().all(|t| t.output == Some(json!({"ok": true})) && t.attempt == 1));
    // Each task's output came from its sub-agent: the host's task and its own session.
    for t in &rec.stations["check"].tasks {
        let a = t.delivery.as_ref().and_then(|d| d.agent.clone()).expect("the sub-agent it came from");
        let started = host.agents_now().into_iter().find(|s| s.task == a.task).expect("one the host started");
        assert_eq!((a.session.as_ref(), t.session.as_ref()), (started.agent.as_ref(), started.agent.as_ref()));
        assert!(rec.sessions().contains(t.session.as_ref().unwrap()), "the run's sessions name it");
    }
    let agents = rn.agents_of(&run);
    assert_eq!(agents.len(), 3, "{agents:#?}");
    assert!(agents.iter().all(|a| a["status"] == "done" && a["flow"]["station"] == "check" && a["agent_type"] == "reviewer"), "{agents:#?}");
    assert!(rn.stop(Duration::from_secs(5)).await);
}

/// A busy host is asked again later, which is no failed attempt; the sub-agent's question is
/// judged by its task's permissions; what it spent is counted on its task.
#[tokio::test(start_paused = true)]
async fn a_busy_host_is_asked_again_and_a_sub_agents_question_is_judged_by_its_task() {
    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    let usage = Usage { input_tokens: 120, output_tokens: 30, ..Default::default() };
    host.agent(
        "check",
        vec![
            runner::AgentScript::Busy,
            runner::AgentScript::Busy,
            runner::AgentScript::Asks {
                tool: "Write".into(),
                paths: vec![],
                input: json!({"file_path": "notes.md"}),
                then: Box::new(runner::AgentScript::Hands { output: json!({"ok": true}), usage: Some(usage) }),
            },
        ],
    );
    let (rn, engine) = runner_with(host.clone(), Some(fan_packs()), data.path(), true);
    rn.start().await;
    let run = start_fan(&rn, json!(["a"])).await;
    let rec = station_is(&engine, &run, "sign", StationStatus::Working).await;
    let t = &rec.stations["check"].tasks[0];
    assert_eq!((t.attempt, t.output.clone()), (1, Some(json!({"ok": true}))), "busy twice, then started: one attempt");
    assert_eq!(t.usage.input_tokens, 120);
    assert_eq!(t.usage.output_tokens, 30);
    assert_eq!(host.agents_started().len(), 3);
    let main = main_of(&engine, &run).await;
    let answers = host.answers();
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert_eq!((answers[0].0.as_str(), &answers[0].2), (main.as_str(), &Decision::Allow), "on the parent session");
    assert!(rn.stop(Duration::from_secs(5)).await);
}

/// What a sub-agent the host starts spends is its task's, counted once when it is over (not as
/// it goes); a turn of the main session meanwhile is the run's other turns', the engine not
/// counting the sub-agent in it — nothing counted twice.
#[tokio::test(start_paused = true)]
async fn a_sub_agents_usage_and_the_main_sessions_turns_are_each_counted_once() {
    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    host.agent("check", vec![runner::AgentScript::Runs]);
    let (rn, engine) = runner_with(host.clone(), Some(fan_packs()), data.path(), true);
    rn.start().await;
    let run = start_fan(&rn, json!(["a"])).await;
    until("the sub-agent started", || host.agents_running() == 1).await;
    let task = host.agents_now()[0].task.clone();
    let main = main_of(&engine, &run).await;
    let so_far = Usage { input_tokens: 100, output_tokens: 20, cache_creation_input_tokens: 5, ..Default::default() };
    host.spend_agent(&task, so_far);
    // A person talks to the main Agent while the sub-agent works.
    let person = Usage { input_tokens: 40, output_tokens: 8, cache_read_input_tokens: 300, turns: 1, ..Default::default() };
    host.push(&main, runner::Frame::TurnStarted { turn: "p1".into(), text: "How is it going?".into() });
    host.push(&main, runner::Frame::TurnSettled { turn: "p1".into(), end: runner::TurnEnd::Done, output: None, usage: Some(person.clone()) });
    let whole = Usage {
        input_tokens: 260,
        output_tokens: 70,
        cache_read_input_tokens: 1000,
        cache_creation_input_tokens: 9,
        ..Default::default()
    };
    host.spend_agent(&task, whole.clone());
    host.finish_agent(&task, Some(json!({"ok": true})));
    let rec = station_is(&engine, &run, "sign", StationStatus::Working).await;
    let t = &rec.stations["check"].tasks[0];
    assert_eq!(t.usage, whole, "the sub-agent's whole, once");
    assert_eq!(rec.usage_other, person, "the person's turn, on the run");
    let mut sum = whole;
    sum.add(&person);
    assert_eq!(rec.usage(), sum);
    assert_eq!(t.usage.budgeted(), 260 + 9 + 70, "a cache read is not budgeted");
    assert!(host.sent_to(&main).is_empty(), "no turn of the main session for the task");
    assert!(rn.stop(Duration::from_secs(5)).await);
}

/// A session of a task's own is opened with its station's budget, for its engine to hold it to
/// (the same for every attempt, so a session opened again is opened alike); a sub-agent is started
/// with what the task's attempts so far left of it.
#[tokio::test(start_paused = true)]
async fn the_host_is_told_the_stations_budget() {
    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    host.station("a", vec![Turn::Ends { output: Some(json!({"n": 1})) }]);
    let extra = MemPacks::new().skill("do", "Do it.").flow(
        "{name: f, token_budget: 5000, stations: [{id: a, executor: {kind: session, scene: flow-harnix, session: new}, skill: do, \
         token_budget: 300, output: {type: object, required: [n]}, exit: [{kind: output}]}, {id: b, exit: [{kind: confirm}]}]}",
    );
    let (rn, engine) = runner(host.clone(), Some(extra), data.path());
    rn.start().await;
    let run = start(&rn, "f", None).await;
    station_is(&engine, &run, "b", StationStatus::Working).await;
    let opened = host.opened();
    assert_eq!(opened.iter().find(|s| !s.main).map(|s| s.token_budget), Some(Some(300)), "{opened:#?}");
    assert!(opened.iter().filter(|s| s.main).all(|s| s.token_budget.is_none()), "the run's budget is the kernel's to hold");
    assert!(rn.stop(Duration::from_secs(5)).await);

    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    let spent = Usage { input_tokens: 120, cache_read_input_tokens: 900, ..Default::default() };
    host.agent(
        "check",
        vec![
            runner::AgentScript::Hands { output: json!({"nothing": 1}), usage: Some(spent) },
            runner::AgentScript::Hands { output: json!({"ok": true}), usage: None },
        ],
    );
    let budgeted = MemPacks::new().skill("report", "Report what you found.").flow(&FAN.replace("skill: report,", "skill: report, token_budget: 300,"));
    let (rn, engine) = runner_with(host.clone(), Some(budgeted), data.path(), true);
    rn.start().await;
    let run = start_fan(&rn, json!(["a"])).await;
    station_is(&engine, &run, "sign", StationStatus::Working).await;
    let budgets: Vec<Option<u64>> = host.agents_started().iter().map(|s| s.token_budget).collect();
    assert_eq!(budgets, [Some(300), Some(180)], "what the first left");
    assert!(rn.stop(Duration::from_secs(5)).await);
}

/// A sub-agent the engine stopped at its token budget fails the task for good, retries or not.
#[tokio::test(start_paused = true)]
async fn a_sub_agent_stopped_at_its_budget_fails_the_task_with_no_retry() {
    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    host.agent("check", vec![runner::AgentScript::Fails { error: "budget_exceeded: the task's token budget of 300 is used up".into() }]);
    let packs = MemPacks::new().skill("report", "Report what you found.").flow(&FAN.replace("skill: report,", "skill: report, retry: {max: 2},"));
    let (rn, engine) = runner_with(host.clone(), Some(packs), data.path(), true);
    rn.start().await;
    let run = start_fan(&rn, json!(["a"])).await;
    until("the sub-agent started", || !host.agents_started().is_empty()).await;
    tokio::time::sleep(Duration::from_secs(120)).await;
    let rec = engine.record(&run).await.unwrap();
    let task = &rec.stations["check"].tasks[0];
    assert_eq!(task.status, TaskStatus::Failed, "{task:?}");
    assert!(task.error.as_deref().unwrap_or_default().contains("budget_exceeded"), "{task:?}");
    assert_eq!(host.agents_started().len(), 1, "no attempt after it");
    assert!(rn.stop(Duration::from_secs(5)).await);
}

/// An output the flow does not take starts another sub-agent with what was wrong; a second one
/// that is right passes.
#[tokio::test(start_paused = true)]
async fn a_sub_agents_output_the_flow_refuses_is_fixed_by_another() {
    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    host.agent(
        "check",
        vec![
            runner::AgentScript::Hands { output: json!({"nothing": 1}), usage: None },
            runner::AgentScript::Hands { output: json!({"ok": true}), usage: None },
        ],
    );
    let (rn, engine) = runner_with(host.clone(), Some(fan_packs()), data.path(), true);
    rn.start().await;
    let run = start_fan(&rn, json!(["a"])).await;
    let rec = station_is(&engine, &run, "sign", StationStatus::Working).await;
    assert_eq!(rec.stations["check"].tasks[0].attempt, 1);
    let started = host.agents_started();
    assert_eq!(started.len(), 2);
    assert_eq!(started[0].tag, started[1].tag, "the same claim's");
    let p = &started[1].prompt;
    assert!(p.starts_with(&started[0].prompt), "the task as before");
    assert!(p.contains("\"nothing\": 1") && p.contains("The flow did not take it"), "{p}");
    assert!(rn.stop(Duration::from_secs(5)).await);
}

/// A sub-agent that ends without handing anything in is followed by another told so; one that
/// hands in passes. Past the corrections, the task fails.
#[tokio::test(start_paused = true)]
async fn a_sub_agent_that_hands_nothing_in_is_followed_by_another_told_so() {
    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    host.agent("check", vec![runner::AgentScript::Ends, runner::AgentScript::Hands { output: json!({"ok": true}), usage: None }]);
    let (rn, engine) = runner_with(host.clone(), Some(fan_packs()), data.path(), true);
    rn.start().await;
    let run = start_fan(&rn, json!(["a"])).await;
    let rec = station_is(&engine, &run, "sign", StationStatus::Working).await;
    assert_eq!(rec.stations["check"].tasks[0].attempt, 1);
    let started = host.agents_started();
    assert_eq!(started.len(), 2);
    assert_eq!(started[0].tag, started[1].tag, "the same claim's");
    assert!(started[1].prompt.starts_with(&started[0].prompt), "the task as before");
    assert!(started[1].prompt.contains("ended without handing anything in"), "{}", started[1].prompt);
    assert!(rn.stop(Duration::from_secs(5)).await);
}

/// After a restart the claim's sub-agent is asked for by its tag: one over is taken as it ended,
/// one still running is waited for, one the host no longer knows is started again — all under the
/// same claims.
#[tokio::test(start_paused = true)]
async fn a_restart_finds_each_claims_sub_agent_by_its_tag() {
    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    host.agent("check", vec![runner::AgentScript::Runs, runner::AgentScript::Runs, runner::AgentScript::Runs]);
    let (rn, engine) = runner_with(host.clone(), Some(fan_packs()), data.path(), true);
    rn.start().await;
    let run = start_fan(&rn, json!(["a", "b", "c"])).await;
    until("three sub-agents started", || host.agents_running() == 3).await;
    assert!(rn.stop(Duration::from_secs(5)).await);
    let tasks = host.agents_now();
    // While nobody watches: one is over, one runs on, the host forgets the third.
    host.finish_agent(&tasks[0].task, Some(json!({"ok": true})));
    host.forget_agent(&tasks[2].task);
    let before = engine.record(&run).await.unwrap();
    let tokens: Vec<String> = before.stations["check"].tasks.iter().map(|t| t.lease.clone().unwrap().token).collect();

    let again = Runner::new(engine.clone(), host.clone(), RunnerConfig { lease_ms: 60_000, ..Default::default() });
    again.start().await;
    until("the forgotten one started again", || host.agents_started().len() == 4).await;
    let restarted = host.agents_started()[3].clone();
    assert_eq!(restarted.tag, host.agents_started()[2].tag, "under the same claim");
    tokio::time::sleep(Duration::from_secs(5)).await;
    let rec = engine.record(&run).await.unwrap();
    let done: Vec<&TaskRec> = rec.stations["check"].tasks.iter().filter(|t| t.status == TaskStatus::Submitted).collect();
    assert_eq!(done.len(), 1, "the one over was taken: {:?}", rec.stations["check"].tasks);
    assert_eq!(host.agents_started().len(), 4, "the one running was not started again");
    for t in host.agents_now().into_iter().filter(|t| !t.status.is_over()) {
        host.finish_agent(&t.task, Some(json!({"ok": true})));
    }
    let rec = station_is(&engine, &run, "sign", StationStatus::Working).await;
    let after: Vec<u32> = rec.stations["check"].tasks.iter().map(|t| t.attempt).collect();
    assert_eq!(after, [1, 1, 1], "no attempt failed");
    assert_eq!(tokens.len(), 3);
    assert!(again.stop(Duration::from_secs(5)).await);
}

/// A run cancelled while its sub-agent works stops it, and what it spent until then is counted on
/// its task.
#[tokio::test(start_paused = true)]
async fn cancelling_a_run_stops_its_sub_agents() {
    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    host.agent("check", vec![runner::AgentScript::Runs]);
    let (rn, engine) = runner_with(host.clone(), Some(fan_packs()), data.path(), true);
    rn.start().await;
    let run = start_fan(&rn, json!(["a"])).await;
    until("the sub-agent started", || host.agents_running() == 1).await;
    let spent = Usage { input_tokens: 30, output_tokens: 4, ..Default::default() };
    host.spend_agent(&host.agents_now()[0].task, spent.clone());
    let o = engine.cancel(&run, "enough", Actor::device("d")).await.unwrap();
    rn.apply(o).await;
    until("the sub-agent was stopped", || !host.agent_stops().is_empty()).await;
    let main = main_of(&engine, &run).await;
    assert_eq!(host.agent_stops(), [(main, host.agents_now()[0].task.clone())]);
    assert_eq!(host.agents_running(), 0);
    let mut counted = Usage::default();
    for _ in 0..50 {
        counted = engine.record(&run).await.unwrap().stations["check"].tasks[0].usage.clone();
        if !counted.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(counted, spent, "once, on its task");
    assert!(rn.stop(Duration::from_secs(5)).await);
}

/// A host that starts no sub-agents under an engine built to have it start them fails the task
/// and says why.
#[tokio::test(start_paused = true)]
async fn a_host_that_starts_no_sub_agents_fails_the_task_with_why() {
    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    let (rn, engine) = runner_with(host.clone(), Some(fan_packs()), data.path(), true);
    rn.start().await;
    let run = start_fan(&rn, json!(["a"])).await;
    let failed = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let rec = engine.record(&run).await.unwrap();
            if let Some(e) = rec.stations["check"].tasks[0].error.clone() {
                return e;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the task failed");
    assert!(failed.contains("starts no sub-agents"), "{failed}");
    assert!(host.agents_started().is_empty());
    assert!(rn.stop(Duration::from_secs(5)).await);
}

/// Frames of the parent were dropped: the task waiting for its sub-agent asks the host, and one
/// the host no longer knows is started again under the same claim.
#[tokio::test(start_paused = true)]
async fn after_dropped_frames_the_host_is_asked_for_the_sub_agent() {
    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    host.agent("check", vec![runner::AgentScript::Runs, runner::AgentScript::Hands { output: json!({"ok": true}), usage: None }]);
    let (rn, engine) = runner_with(host.clone(), Some(fan_packs()), data.path(), true);
    rn.start().await;
    let run = start_fan(&rn, json!(["a"])).await;
    until("the sub-agent started", || host.agents_running() == 1).await;
    let main = main_of(&engine, &run).await;
    host.forget_agent(&host.agents_now()[0].task);
    host.push(&main, runner::Frame::Lagged);
    let rec = station_is(&engine, &run, "sign", StationStatus::Working).await;
    assert_eq!(rec.stations["check"].tasks[0].attempt, 1);
    let started = host.agents_started();
    assert_eq!((started.len(), started[0].tag == started[1].tag), (2, true));
    assert!(rn.stop(Duration::from_secs(5)).await);
}

/// The machine was off for longer than a lease: the claims the dispatcher held when the last
/// runner stopped are its own still, taken up again and not failed with "the lease ran out".
#[tokio::test(start_paused = true)]
async fn a_restart_after_longer_than_the_lease_takes_the_claims_up_instead_of_failing_them() {
    let data = tempfile::tempdir().unwrap();
    let host = ScriptedHost::new();
    host.station("a", vec![Turn::Runs, Turn::Ends { output: Some(json!({"n": 1})) }]);
    let extra = MemPacks::new().skill("do", "Do it.").flow(
        "{name: f, stations: [{id: a, executor: {kind: session, scene: flow-harnix, session: new}, skill: do, \
         output: {type: object, required: [n]}, exit: [{kind: output}]}, {id: b, exit: [{kind: confirm}]}]}",
    );
    let clock = Arc::new(ManualClock::new(T0));
    let (rn, engine) = runner_on(host.clone(), Some(extra), data.path(), false, clock.clone());
    rn.start().await;
    let run = start(&rn, "f", None).await;
    let own_key = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if let Some(s) = host.opened().into_iter().find(|s| !s.main) {
                if host.sent_to(&host.session_of(&s.key).unwrap()).len() == 1 {
                    return s.key;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the task was sent");
    let id = host.session_of(&own_key).unwrap();
    assert!(rn.stop(Duration::from_secs(5)).await);
    host.interrupt(&id).await.unwrap();
    // Fifteen minutes with nothing running: the lease is long out.
    clock.advance(15 * 60 * 1000);

    let again = Runner::new(engine.clone(), host.clone(), RunnerConfig { lease_ms: 60_000, tick_ms: 1000, ..Default::default() });
    again.start().await;
    let done = tokio::time::timeout(Duration::from_secs(120), async {
        loop {
            let rec = engine.record(&run).await.unwrap();
            let t = rec.stations["a"].task("a").unwrap();
            assert_ne!(t.status, TaskStatus::Failed, "failed: {:?}", t.error);
            if rec.stations["a"].status == StationStatus::Passed {
                return rec;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the task passed after the restart");
    assert_eq!(done.stations["a"].task("a").unwrap().output, Some(json!({"n": 1})));
    assert!(again.stop(Duration::from_secs(5)).await);
}
