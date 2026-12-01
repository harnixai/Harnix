//! An archive checked after the fact (`harnix_flow::archive::verify`): a finished run's archive is
//! untouched → ok; a file edited, deleted or added, `record.json` rewritten, an archive from before
//! the listing existed. The ledger holds the digest of `record.json`, which the model cannot write.
#![cfg(feature = "runner")]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use harnix_flow::archive::{ledger_record, verify, RecordState};
use harnix_flow::runner::{CatalogPacks, Runner, RunnerConfig, ScriptedHost, Turn, TOOL_SUBMIT};
use harnix_flow::*;
use serde_json::{json, Value};

const T0: u64 = 1_794_787_200_000;

/// A bundle `dev` whose flow `work` hands in `report.md` and has it approved; in a worktree of the
/// project when `worktree`.
fn write_bundle(dir: &Path, worktree: bool) {
    let work = format!(
        "name: work\n{}stations:\n  - id: write\n    executor: {{kind: session}}\n    skill: write\n    output: {{type: object}}\n    deliverables:\n      - {{path: report.md, description: 报告}}\n    exit: [{{kind: output}}]\n",
        if worktree { "workspace: worktree\n" } else { "" }
    );
    let files: &[(&str, &str)] = &[
        ("bundle.yaml", "name: dev\ntitle: 开发\n"),
        ("work.yaml", &work),
        ("skills/write/SKILL.md", "---\nname: write\n---\n写报告。\n"),
    ];
    for (p, t) in files {
        let f = dir.join("dev").join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    }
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

struct Done {
    rn: Arc<Runner>,
    engine: Arc<Engine>,
    root: PathBuf,
    archive: PathBuf,
    run: String,
    _keep: Vec<tempfile::TempDir>,
}

/// Run `dev/work` to its end and return where it was archived.
async fn archived_run() -> Done {
    archived_run_in(None).await
}

/// [`archived_run`]; with `worktree`, in a worktree of the project (a git repository whose worktrees
/// are in its ignored `.wkts/`), the host naming its commits `Foo run`. The archive is then where
/// the run made it, in its worktree.
async fn archived_run_in(worktree: Option<()>) -> Done {
    let (packs_dir, data, project) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    write_bundle(packs_dir.path(), worktree.is_some());
    let root = project.path().canonicalize().unwrap();
    let host = ScriptedHost::new();
    host.main(vec![Turn::Runs]);
    let cfg = RunnerConfig {
        profiles: vec!["flow-harnix".into()],
        submit_profiles: ["flow-harnix".to_string()].into(),
        main_profile: Some("flow-harnix".into()),
        lease_ms: 60_000,
        tick_ms: 1000,
        ..Default::default()
    };
    let packs = CatalogPacks::over(&cfg, vec![], Arc::new(DirPacks::new([packs_dir.path()])));
    let layout = match worktree {
        None => ProjectLayout::new(".app", data.path().join("worktrees"), "app/flow"),
        Some(()) => {
            for args in [&["init", "-q", "-b", "main"][..], &["config", "user.name", "T"], &["config", "user.email", "t@example.com"], &["config", "commit.gpgsign", "false"]] {
                git(&root, args);
            }
            std::fs::write(root.join(".gitignore"), ".wkts/\n.app/\n").unwrap();
            git(&root, &["add", "-A"]);
            git(&root, &["commit", "-q", "-m", "first"]);
            ProjectLayout::new(".app", root.join(".wkts"), "app/flow").with_commit_word("Foo run")
        }
    }
    .with_artifacts_dir("work");
    packs.set_layout(layout.clone());
    let engine = Arc::new(
        Engine::new(Arc::new(MemStore::new()), Arc::new(packs))
            .with_clock(Arc::new(ManualClock::new(T0)))
            .with_lease_ms(60_000)
            .with_submit_scenes(cfg.profiles.clone())
            .with_main_scene("flow-harnix")
            .with_workspaces(data.path().join("workspaces"))
            .with_layout(layout),
    );
    let rn = Runner::new(engine.clone(), host.clone(), cfg);
    rn.start().await;

    let o = rn
        .start_run(CreateIn { flow: "dev/work".into(), subject: "s".into(), project_root: Some(root.to_string_lossy().into()), ..Default::default() }, Actor::device("d"))
        .await
        .unwrap();
    let run = o.value["run"].as_str().unwrap().to_string();
    rn.apply(o).await;
    let main = eventually("the main session opened", async || host.opened().into_iter().find(|s| s.main)).await;
    let sid = eventually("the session got its key", async || host.session_of(&main.key)).await;
    eventually("the task was sent", async || host.sent_to(&sid).into_iter().next()).await;

    let run_dir = PathBuf::from(engine.record(&run).await.unwrap().output_dir.unwrap());
    std::fs::write(run_dir.join("report.md"), "# 报告\n\n结论：可以发布。\n").unwrap();
    std::fs::create_dir_all(run_dir.join("data")).unwrap();
    let r = rn.tools().call(&sid, TOOL_SUBMIT, json!({"output": {}})).await;
    assert!(!r.is_error, "{}", r.text);
    let archive = eventually("the run was archived", async || {
        let base = run_dir.parent()?.parent()?.join("dev/archive");
        let a = std::fs::read_dir(&base).ok()?.flatten().map(|e| e.path()).find(|p| p.join("record.json").is_file())?;
        // The ledger is told after the archive is made.
        engine.record(&run).await.ok()?.archive.is_some().then_some(a)
    })
    .await;
    Done { rn, engine, root, archive, run, _keep: vec![packs_dir, data, project] }
}

async fn report(d: &Done) -> harnix_flow::archive::ArchiveReport {
    let ledger = ledger_record(&d.engine, &d.archive).await;
    assert_eq!(ledger.as_ref().map(|l| l.id.as_str()), Some(d.run.as_str()));
    verify(&d.archive, ledger.as_ref())
}

fn record_json(d: &Done) -> Value {
    serde_json::from_str(&std::fs::read_to_string(d.archive.join("record.json")).unwrap()).unwrap()
}

#[tokio::test]
async fn an_untouched_archive_is_ok_and_the_ledger_knows_it() {
    let d = archived_run().await;
    let rec = d.engine.record(&d.run).await.unwrap();
    let a = rec.archive.clone().unwrap();
    assert_eq!(Path::new(&a.dir), d.archive.strip_prefix(&d.root).unwrap(), "relative to the project");
    assert_eq!(a.record_sha256.len(), 64);

    let record = record_json(&d);
    assert_eq!(record["format"], 1);
    let files = record["files"].as_array().unwrap();
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!((files[0]["path"].as_str(), files[0]["size"].as_u64()), (Some("report.md"), Some("# 报告\n\n结论：可以发布。\n".len() as u64)));
    assert_eq!(files[0]["sha256"].as_str().unwrap().len(), 64);

    let r = report(&d).await;
    assert!(r.ok && !r.unlisted && r.record == RecordState::Matches, "{r:?}");
    assert_eq!(r.checked, 1);
    // Without the ledger the record is only unconfirmed.
    let r = verify(&d.archive, None);
    assert!(r.ok && r.record == RecordState::NoLedger, "{r:?}");
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// A run in a worktree inside the project, archived there and merged in: its record names no
/// worktree, its evidence is named as the archive holds it, and once merged the archive checks out
/// whole — files, evidence digests, the ledger's record — where the ledger says it is. Every commit
/// the run made starts with the host's word.
#[tokio::test]
async fn a_worktree_runs_archive_merged_into_the_project_checks_out_there() {
    if std::process::Command::new("git").arg("--version").output().is_err() {
        return;
    }
    let d = archived_run_in(Some(())).await;
    let start = git(&d.root, &["rev-parse", "main"]);
    let rec = d.engine.record(&d.run).await.unwrap();
    let wt = PathBuf::from(&rec.worktree.as_ref().unwrap().path);
    assert!(d.archive.starts_with(&wt), "{}", d.archive.display());
    let text = std::fs::read_to_string(d.archive.join("record.json")).unwrap();
    assert!(!text.contains(".wkts") && !text.contains("work/runs/"), "{text}");
    let record = record_json(&d);
    let evidence: Vec<&str> = record["stations"][0]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|c| c["evidence"].as_array().into_iter().flatten())
        .filter_map(|e| e["path"].as_str())
        .collect();
    assert_eq!(evidence, ["report.md"], "{record}");

    // Merged into the project: the archive is where the ledger says, in the project, and whole.
    d.rn.end_worktree(&d.run, WorktreeEnd::Merged, Actor::device("d")).await.unwrap();
    let rec = d.engine.record(&d.run).await.unwrap();
    let merged = d.root.join(&rec.archive.as_ref().unwrap().dir);
    assert!(merged.join("record.json").is_file(), "{}", merged.display());
    let ledger = ledger_record(&d.engine, &merged).await;
    let r = verify(&merged, ledger.as_ref());
    assert!(r.ok && !r.unlisted && r.record == RecordState::Matches, "{r:?}");
    assert!(r.evidence.is_empty() && r.unchecked.is_empty(), "every digest checked: {r:?}");

    let subjects = git(&d.root, &["log", "--format=%s", &format!("{start}..main")]);
    assert!(!subjects.is_empty());
    for s in subjects.lines() {
        assert!(s.starts_with("Foo run "), "{s:?}:\n{subjects}");
    }
}

/// A digest `record.json` quotes for a file the archive does not hold is said, not passed over: a
/// gate read the project beside the run's directory, or a path no archive has.
#[tokio::test]
async fn a_digest_of_a_file_the_archive_does_not_hold_is_reported_unchecked() {
    let d = archived_run().await;
    let mut record = record_json(&d);
    let checks = record["stations"][0]["checks"].as_array_mut().unwrap();
    checks.push(json!({"label": "reads", "evidence": [
        {"path": "src/lib.rs", "sha256": "0".repeat(64), "size": 1},
        {"path": "/etc/hosts", "sha256": "0".repeat(64), "size": 1},
    ]}));
    std::fs::write(d.archive.join("record.json"), serde_json::to_string_pretty(&record).unwrap()).unwrap();
    let r = verify(&d.archive, None);
    let unchecked: Vec<(&str, &str)> = r.unchecked.iter().map(|m| (m.path.as_str(), m.problem.as_str())).collect();
    assert_eq!(unchecked, [("src/lib.rs", "not_archived"), ("/etc/hosts", "outside")], "{r:?}");
    assert!(r.unchecked.iter().all(|m| m.by == "check write/reads"), "{r:?}");
    assert!(r.ok && r.evidence.is_empty(), "not a failure: {r:?}");
}

#[tokio::test]
async fn an_edited_deleted_or_added_file_is_reported() {
    let d = archived_run().await;
    let report_md = d.archive.join("report.md");
    let original = std::fs::read(&report_md).unwrap();

    std::fs::write(&report_md, "# 报告\n\n结论：不可以发布。\n").unwrap();
    let r = report(&d).await;
    assert!(!r.ok && r.changed == ["report.md"] && r.missing.is_empty() && r.extra.is_empty(), "{r:?}");
    // The record itself is untouched, so the evidence the gates read no longer matches either.
    assert!(r.evidence.iter().all(|e| e.path == "report.md" && e.problem == "changed"), "{r:?}");
    assert_eq!(r.record, RecordState::Matches);

    std::fs::write(&report_md, &original).unwrap();
    assert!(report(&d).await.ok);

    std::fs::remove_file(&report_md).unwrap();
    let r = report(&d).await;
    assert!(!r.ok && r.missing == ["report.md"] && r.changed.is_empty(), "{r:?}");
    std::fs::write(&report_md, &original).unwrap();

    std::fs::create_dir_all(d.archive.join("extra")).unwrap();
    std::fs::write(d.archive.join("extra/more.md"), "x").unwrap();
    let r = report(&d).await;
    assert!(!r.ok && r.extra == ["extra/more.md"], "{r:?}");
}

#[tokio::test]
async fn a_rewritten_record_differs_from_the_ledger() {
    let d = archived_run().await;
    let mut record = record_json(&d);
    record["title"] = json!("另一个标题");
    std::fs::write(d.archive.join("record.json"), serde_json::to_string_pretty(&record).unwrap()).unwrap();
    let r = report(&d).await;
    assert!(!r.ok && r.record == RecordState::Differs && r.changed.is_empty(), "{r:?}");
}

#[tokio::test]
async fn an_archive_from_before_the_listing_is_unlisted_but_its_digests_are_still_checked() {
    let d = archived_run().await;
    let mut record = record_json(&d);
    let object = record.as_object_mut().unwrap();
    object.remove("files");
    object.remove("format");
    // As the first archives were: evidence in a station's check, no listing, no ledger entry.
    let (sha, _) = harnix_flow::archive::hash_file(&d.archive.join("report.md")).unwrap();
    record["stations"] = json!([{"id": "write", "checks": [{"label": "deliverables", "evidence": [{"path": "report.md", "sha256": sha, "size": 1}]}]}]);
    std::fs::write(d.archive.join("record.json"), serde_json::to_string_pretty(&record).unwrap()).unwrap();
    let r = verify(&d.archive, None);
    assert!(r.ok && r.unlisted && r.record == RecordState::NoLedger && r.extra.is_empty(), "{r:?}");

    std::fs::write(d.archive.join("report.md"), "changed").unwrap();
    let r = verify(&d.archive, None);
    assert!(!r.ok && r.unlisted && r.evidence.len() == 1 && r.evidence[0].by == "check write/deliverables", "{r:?}");
}

/// Deleting an archived run takes its own directory away — the archive holds what it delivered —
/// and leaves the archive, and the rest of the bundle's data directory, as they are.
#[tokio::test]
async fn deleting_an_archived_run_takes_its_own_directory_and_leaves_its_archive() {
    let d = archived_run().await;
    let run_dir = d.root.join("work/runs").join(d.run.replace('.', "-"));
    let process = d.root.join(".app/runs").join(d.run.replace('.', "-"));
    assert!(process.join("archived.json").is_file());
    let before = std::fs::read(d.archive.join("record.json")).unwrap();
    let deleted = d.rn.delete_run(&d.run, Actor::device("d")).await.unwrap().runs.remove(0);
    assert!(deleted.deleted, "{deleted:?}");
    let whats = |items: &[runner::Item]| items.iter().map(|i| i.what.clone()).collect::<Vec<_>>();
    assert_eq!(whats(&deleted.removed), ["sessions", "process_dir", "run_dir", "record", "history"], "{deleted:?}");
    assert_eq!(whats(&deleted.kept), ["archive"], "{deleted:?}");
    assert_eq!(deleted.kept[0].path.as_deref().map(Path::new), Some(d.archive.as_path()));
    assert!(!run_dir.exists() && !process.exists());
    assert_eq!(std::fs::read(d.archive.join("record.json")).unwrap(), before, "the archive is untouched");
    assert!(d.archive.join("report.md").is_file());
    assert!(matches!(d.engine.get(&d.run).await, Err(FlowError::NotFound(_))));
}
