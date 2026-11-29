//! `${project_dir}`: the project's data directory by the name the host lays it out under
//! (`ProjectLayout::dir`), so that one bundle finds the project's files there in any application —
//! a settings file `${project_dir}/governance/<name>.yaml`, a gate's parameters, a command gate's
//! `FLOW_PROJECT_DIR`, a script's `flow.project.dir`, a skill's text.
#![cfg(feature = "runner")]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use harnix_flow::bundle::{SettingsDecl, PROJECT_DIR_REF};
use harnix_flow::runner::{CatalogPacks, CommandBy, CommandCall, Runner, RunnerConfig, ScriptedHost, Turn};
use harnix_flow::*;
use serde_json::{json, Value};

const BUNDLE: &str = "name: gov
settings:
  file: ${project_dir}/governance/gov.yaml
  defaults: {checks: {on: false}}
commands: [where]
";

/// Two gates look where the project's files are; then a session reads its skill.
const FLOW: &str = "name: look
stations:
  - id: check
    exit:
      - {kind: gate, gate: sees}
      - {kind: gate, gate: shell}
  - {id: write, executor: {kind: session}, skill: write, output: {type: object}, exit: [{kind: output}]}
";

const SEES: &str = "name: sees
kind: script
script: sees
params: {file: '${project_dir}/governance/gov.yaml'}
";

const SEES_JS: &str = r#"export default function (input, flow) {
  const got = { dir: flow.project.dir, input: input.project_dir, param: input.params.file, on: flow.settings.checks.on,
    read: flow.read.yaml(`${flow.project.dir}/governance/gov.yaml`) };
  const ok = got.dir === ".app" && got.input === ".app" && got.param === ".app/governance/gov.yaml" && got.on === true && got.read !== null;
  return { verdict: ok ? "pass" : "fail", summary: JSON.stringify(got) };
}
"#;

const SHELL: &str = r#"name: shell
kind: command
command: 'test "$FLOW_PROJECT_DIR" = .app && test -f "$FLOW_WORKSPACE/$FLOW_PROJECT_DIR/governance/gov.yaml"'
"#;

const SKILL: &str = "---\nname: write\ndescription: write\n---\nThe rules are in `${project_dir}/governance/gov.yaml`.\n";

fn write_bundle(dir: &Path) {
    for (p, t) in [
        ("bundle.yaml", BUNDLE),
        ("look.yaml", FLOW),
        ("gates/sees.yaml", SEES),
        ("scripts/sees.js", SEES_JS),
        ("gates/shell.yaml", SHELL),
        ("skills/write/SKILL.md", SKILL),
        ("commands/where.js", "export default function (input, flow) { return { dir: flow.project.dir, settings: flow.settings }; }\n"),
    ] {
        let f = dir.join("gov").join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    }
}

struct Rig {
    rn: Arc<Runner>,
    host: Arc<ScriptedHost>,
    engine: Arc<Engine>,
    root: PathBuf,
    _dirs: Vec<tempfile::TempDir>,
}

async fn rig() -> Rig {
    let (packs_dir, data, project) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    write_bundle(packs_dir.path());
    let root = project.path().canonicalize().unwrap();
    let gov = root.join(".app/governance/gov.yaml");
    std::fs::create_dir_all(gov.parent().unwrap()).unwrap();
    std::fs::write(&gov, "checks: {on: true}\n").unwrap();
    let host = ScriptedHost::new();
    host.main(vec![Turn::Runs]);
    host.trust(&root, true);
    let cfg = RunnerConfig {
        profiles: vec!["flow-harnix".into()],
        submit_profiles: ["flow-harnix".to_string()].into(),
        main_profile: Some("flow-harnix".into()),
        lease_ms: 60_000,
        tick_ms: 1000,
        command_gates: true,
        exec: Some(Arc::new(PlainExec)),
        ..Default::default()
    };
    cfg.trust.set(&root.to_string_lossy(), true);
    let packs = CatalogPacks::over(&cfg, vec![], Arc::new(DirPacks::new([packs_dir.path()])));
    let layout = ProjectLayout::new(".app", data.path().join("worktrees"), "app/flow").with_artifacts_dir("work");
    packs.set_layout(layout.clone());
    let engine = Arc::new(
        Engine::new(Arc::new(MemStore::new()), Arc::new(packs))
            .with_lease_ms(60_000)
            .with_submit_scenes(cfg.profiles.clone())
            .with_main_scene("flow-harnix")
            .with_workspaces(data.path().join("workspaces"))
            .with_layout(layout),
    );
    let rn = Runner::new(engine.clone(), host.clone(), cfg);
    rn.start().await;
    Rig { rn, host, engine, root, _dirs: vec![packs_dir, data, project] }
}

async fn eventually<T>(what: &str, mut f: impl AsyncFnMut() -> Option<T>) -> T {
    let r = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Some(v) = f().await {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    r.unwrap_or_else(|_| panic!("{what} did not happen"))
}

#[tokio::test]
async fn the_bundle_finds_the_projects_files_under_the_name_the_host_gives_its_directory() {
    let r = rig().await;
    let input = CreateIn { flow: "gov/look".into(), subject: "s".into(), project_root: Some(r.root.to_string_lossy().into_owned()), ..Default::default() };
    let o = r.rn.start_run(input, Actor::device("d")).await.unwrap();
    let run = o.value["run"].as_str().unwrap().to_string();
    r.rn.apply(o).await;
    // The settings file, under the host's directory.
    assert_eq!(r.engine.record(&run).await.unwrap().parts.settings.unwrap(), json!({"checks": {"on": true}}));
    // The script gate (`flow.project.dir`, `input.project_dir`, a parameter) and the command gate
    // (`FLOW_PROJECT_DIR`) both pass.
    let engine = &r.engine;
    let rec = eventually("the gates judged", async || {
        let rec = engine.record(&run).await.ok()?;
        (rec.stations["check"].status != StationStatus::Working).then_some(rec)
    })
    .await;
    assert_eq!(rec.stations["check"].status, StationStatus::Passed, "{:#?}", rec.stations["check"]);
    // The skill's text, put in.
    let host = &r.host;
    let told = eventually("the skill sent", async || host.sent().into_iter().map(|(_, t)| t).find(|t| t.contains("The rules are in"))).await;
    assert!(told.contains("The rules are in `.app/governance/gov.yaml`."), "{told}");

    // A command outside a run sees the same.
    let mut c = CommandCall::new("gov", "where", vec!["go".into()], CommandBy::person("me"));
    c.project_root = Some(r.root.clone());
    let got: Value = serde_json::from_str(&r.rn.run_command(c).await.unwrap().text).unwrap();
    assert_eq!(got, json!({"dir": ".app", "settings": {"checks": {"on": true}}}));
}

#[test]
fn a_settings_files_path_may_start_at_the_project_directory_and_refer_to_nothing_else() {
    let d = |file: &str| SettingsDecl { file: file.into(), defaults: Value::Null };
    assert_eq!(PROJECT_DIR_REF, "${project_dir}");
    let gov = d("${project_dir}/governance/x.yaml");
    assert!(gov.problems().is_empty(), "{:?}", gov.problems());
    assert_eq!(gov.path(Some(".codix")).unwrap(), ".codix/governance/x.yaml");
    assert!(gov.path(None).unwrap_err().contains("no project directory"));
    // A plain path is as it was, with or without a layout.
    assert_eq!(d("rules/x.yaml").path(None).unwrap(), "rules/x.yaml");
    assert_eq!(d("rules/x.yaml").path(Some(".app")).unwrap(), "rules/x.yaml");
    // No other reference, and nothing outside the project.
    assert!(d("${output_dir}/x.yaml").problems()[0].contains("the only reference"));
    assert!(d("${project_dir}/../x.yaml").problems()[0].contains("inside the project"));
    assert!(d("${project_dir}/x.yaml").path(Some("..")).is_err(), "a host's name that leads out is no path either");
    // Read where the host's directory is; no file, the defaults.
    let p = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(p.path().join(".app/governance")).unwrap();
    std::fs::write(p.path().join(".app/governance/x.yaml"), "a: 1\n").unwrap();
    assert_eq!(gov.read(Some(p.path()), Some(".app")).unwrap(), json!({"a": 1}));
    assert_eq!(gov.read(Some(p.path()), Some(".other")).unwrap(), json!({}));
    assert_eq!(gov.read(None, None).unwrap(), json!({}), "a run of no project has the defaults");
}
