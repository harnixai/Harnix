//! xforge in a project that has prepared nothing for it (its README.md §0): no governance file, no
//! principles, no `verify.sh`, no baselines — only a git repository with one commit. A start that
//! names the bundle with a low risk goes to quick and works at its first station on the bundle's
//! defaults; the project's verification, not written yet, is said and does not hold the work up;
//! solid stops at its first station saying what the project must declare for two lines; the doctor
//! finds nothing wrong, only what is missing and how to add it. No model.
#![cfg(feature = "script")]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use harnix_flow::runner::{doctor, CatalogPacks, CommandBy, CommandCall, DoctorLevel, Runner, RunnerConfig, ScriptedHost, Turn};
use harnix_flow::*;
use serde_json::json;

fn packs() -> DirPacks {
    let catalog = MemPacks::new().scene("code").main_scene("code").submit_scene("code").command_gates().catalog();
    DirPacks::new([Path::new(env!("CARGO_MANIFEST_DIR")).join("packs")]).with_catalog(catalog)
}

fn sh(dir: &Path, cmd: &str) {
    let o = std::process::Command::new("sh").arg("-c").arg(cmd).current_dir(dir).output().unwrap();
    assert!(o.status.success(), "{cmd}: {}", String::from_utf8_lossy(&o.stderr));
}

/// A project of one file and one commit.
fn fresh() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    sh(d.path(), "printf '# app\\n' > README.md && git init -q -b main && git add -A && git -c user.email=x@y -c user.name=x commit -qm init");
    d
}

fn layout(wkts: &Path) -> ProjectLayout {
    ProjectLayout::new(".proj", wkts, "proj/flow").with_artifacts_dir("xforge")
}

struct Rig {
    rn: Arc<Runner>,
    engine: Arc<Engine>,
    host: Arc<ScriptedHost>,
    root: PathBuf,
    _dirs: [tempfile::TempDir; 2],
}

async fn rig() -> Rig {
    let (project, wkts) = (fresh(), tempfile::tempdir().unwrap());
    let root = std::fs::canonicalize(project.path()).unwrap();
    let cfg = RunnerConfig {
        command_gates: true,
        exec: Some(Arc::new(PlainExec)),
        profiles: vec!["code".into()],
        main_profile: Some("code".into()),
        submit_profiles: ["code".to_string()].into(),
        lease_ms: 60_000,
        tick_ms: 1000,
        ..Default::default()
    };
    let layout = layout(&std::fs::canonicalize(wkts.path()).unwrap());
    let packs = Arc::new(CatalogPacks::over(&cfg, vec![], Arc::new(packs())));
    packs.set_layout(layout.clone());
    let engine = Arc::new(
        Engine::new(Arc::new(MemStore::new()), packs)
            .with_lease_ms(60_000)
            .with_submit_scenes(["code"])
            .with_main_scene("code")
            .with_layout(layout),
    );
    let host = ScriptedHost::new();
    host.main(vec![Turn::Runs]);
    host.trust(&root, true);
    let rn = Runner::new(engine.clone(), host.clone(), cfg);
    rn.set_trust(&root, true);
    rn.start().await;
    Rig { rn, engine, host, root, _dirs: [project, wkts] }
}

impl Rig {
    async fn start(&self, flow: &str, risk: &str) -> String {
        let input = CreateIn {
            flow: flow.into(),
            subject: "加一个 truncate".into(),
            inputs: json!({"title": "truncate", "risk": risk}),
            project_root: Some(self.root.to_string_lossy().into_owned()),
            ..Default::default()
        };
        let o = self.rn.start_run(input, Actor::person("owner")).await.unwrap_or_else(|e| panic!("{flow}: {e}"));
        let run = o.value["run"].as_str().unwrap().to_string();
        self.rn.apply(o).await;
        run
    }
}

async fn eventually<T>(what: &str, mut f: impl AsyncFnMut() -> Option<T>) -> T {
    let r = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let Some(v) = f().await {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await;
    r.unwrap_or_else(|_| panic!("{what} did not happen"))
}

#[tokio::test]
async fn a_low_risk_change_goes_to_quick_and_works_at_the_proposal_on_the_defaults() {
    let r = rig().await;
    let run = r.start("xforge", "low").await;
    let rec = r.engine.record(&run).await.unwrap();
    assert_eq!(rec.flow, "xforge/quick", "routed by risk");
    let s = rec.parts.settings.as_ref().unwrap();
    assert_eq!(s["governance"], json!({"spec": true, "interface": false}), "no governance file: the bundle's defaults");
    assert_eq!(s["review"]["separate"], json!(false));
    let host = &r.host;
    let told = eventually("the proposal's task sent", async || host.sent().into_iter().map(|(_, t)| t).find(|t| t.contains("proposal.md"))).await;
    assert!(told.contains("xspec"), "the proposal is told of the bundle's commands: {told}");
    let engine = &r.engine;
    let st = eventually("the proposal worked at", async || {
        let rec = engine.record(&run).await.ok()?;
        (rec.stations["propose"].status == StationStatus::Working).then_some(rec)
    })
    .await;
    assert_eq!(st.status, RunStatus::Active);
    // An empty spec baseline is no error: the proposal starts one (`xspec init`).
    let mut c = CommandCall::new("xforge", "xspec", vec!["list".into()], CommandBy::person("owner"));
    c.project_root = Some(r.root.clone());
    r.rn.run_command(c).await.unwrap_or_else(|e| panic!("xspec list in a fresh project: {e}"));
}

#[tokio::test]
async fn solid_stops_at_its_first_station_saying_what_two_lines_need() {
    let r = rig().await;
    let run = r.start("xforge/solid", "medium").await;
    let engine = &r.engine;
    let rec = eventually("the lines judged", async || {
        let rec = engine.record(&run).await.ok()?;
        rec.stations["lines"].checks.iter().any(|c| c.status != CheckStatus::Wait).then_some(rec)
    })
    .await;
    let lines = &rec.stations["lines"];
    assert_ne!(lines.status, StationStatus::Passed, "{lines:?}");
    let said = serde_json::to_string(lines).unwrap();
    assert!(said.contains("verify 菜单要声明一项 blackbox") && said.contains(".proj/governance/xforge.yaml"), "{said}");
    assert!(rec.stations["propose"].status == StationStatus::Pending, "nothing is asked of a model before it is declared");
}

#[tokio::test]
async fn the_doctor_finds_nothing_wrong_only_what_is_missing() {
    let p = fresh();
    let wkts = tempfile::tempdir().unwrap();
    let r = doctor(&packs(), Some(&layout(wkts.path())), "xforge", p.path()).await.unwrap();
    let at = |level: DoctorLevel| r.findings.iter().filter(|f| f.level == level).map(|f| f.message.clone()).collect::<Vec<_>>();
    assert!(at(DoctorLevel::Error).is_empty(), "{r:?}");
    let warns = at(DoctorLevel::Warn).join("\n");
    for missing in [".proj/governance/verify.sh", "verify.blackbox", ".proj/governance/constitution.yaml"] {
        assert!(warns.contains(missing), "{missing}: {warns}");
    }
    assert!(r.findings.iter().filter(|f| f.level == DoctorLevel::Warn).all(|f| f.fix.is_some()), "each says how: {r:?}");
    assert!(at(DoctorLevel::Info).join("\n").contains("xspec init"), "{r:?}");
}
