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
            .with_clock(Arc::new(ManualClock::new(T0)))
            .with_lease_ms(60_000)
            .with_submit_scenes(cfg.profiles.clone())
            .with_main_scene("flow-harnix")
            .with_guarded(cfg.guarded.clone())
            .with_workspaces(data.join("workspaces"))
            .with_layout(layout),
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
