//! The `flow.*` methods of bundles: what bundles there are (`bundles`), running one's command as a
//! person (`command`), a project's checkup for them (`doctor`), and their runs' archives
//! (`archive.list`, `archive.verify`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use harnix_ext::{codes, Registrar, RpcError};
use serde::Deserialize;
use serde_json::{json, Value};

use super::methods::{engine, method, to_value, Answer};
use super::publish;
use super::rpc_error;
use super::state::Shared;
use crate::bundle::{self, BundleMeta, BUNDLE_FILE};
use crate::kernel::host::Packs;
use crate::kernel::run::{RunQuery, RunStatus};
use crate::kernel::validate::validate;
use crate::runner::{split_command, CommandBy, CommandCall, DoctorExec, DoctorFinding, DoctorLevel, DoctorReport};

#[derive(Deserialize, Default)]
#[serde(default)]
struct ProjectOpt {
    project: Option<String>,
}

#[derive(Deserialize)]
struct CommandIn {
    /// `bundle:command`, or the command's own name with `bundle` (or a `run` of the bundle).
    command: String,
    #[serde(default)]
    bundle: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    run: Option<String>,
    #[serde(default)]
    project_root: Option<String>,
}

#[derive(Deserialize)]
struct DoctorIn {
    project_root: String,
    #[serde(default)]
    bundle: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ArchiveListIn {
    project_root: Option<String>,
    flow: Option<String>,
}

#[derive(Deserialize)]
struct ArchiveIn {
    dir: String,
}

/// What a bundle is checked against: the application that runs it, Harnix at this version.
const APP: &str = "Harnix";

pub(crate) fn register<C>(m: &mut Registrar<'_, C>, sh: &Arc<Shared>, packs: &Arc<dyn Packs>) {
    method(
        m,
        sh,
        packs,
        "bundles",
        "the bundles on offer: {project?} → [{name, title, description, version?, flows: [{name, title, description}], commands: [{name, description, read_only: [first args that only read], help?}], start: {route?, triage?}, pace?, settings?: {file, defaults}, exec?: {network?, env?}, doctor?, requires?: {app?, flow_api?}, unmet: [what this Harnix does not meet], origin, source?, governed}]; project: as a task of that project sees them, its own over the rest",
        |sh, packs, _, p: ProjectOpt| async move {
            let packs = match p.project.as_deref().filter(|r| !r.trim().is_empty()) {
                Some(root) => sh.packs_in(Some(root)).await?,
                None => packs,
            };
            Ok(Value::Array(bundle_rows(packs.as_ref())))
        },
    );
    method(
        m,
        sh,
        packs,
        "command",
        "run a bundle's command as the person this Harnix serves: {command: bundle:name | name, bundle?, args?: [string], run?, project_root?} → {text, written: [paths relative to where it works]}; with run: the run's pinned command, writing the run's directory and the bundle's data; without: the bundle as the project (or the application) offers it now, writing the bundle's data only; args [\"help\"] says what it does without running it. A refusal or a failure is REFUSED with what it said",
        |sh, _, _, p: CommandIn| async move { command(&sh, p).await },
    );
    method(
        m,
        sh,
        packs,
        "doctor",
        "check what a project has prepared for its bundles: {project_root, bundle?} → {project_root, bundles: [{bundle, script?, findings: [{level: info|warn|error, message, path?, fix?}], log?}]}; each bundle's own findings — the project's trust, the switch for commands, what it requires of Harnix, its flows' problems — then what its doctor script said (it only reads)",
        |sh, _, _, p: DoctorIn| async move { doctor(&sh, p).await },
    );
    method(
        m,
        sh,
        packs,
        "archive.list",
        "the archives of runs that are over, newest first: {project_root?, flow?} → [{run, flow, title, status, finished_at, dir, path, record_sha256}]; dir as the run's ledger names it (relative to the project), path absolute",
        |sh, _, _, p: ArchiveListIn| async move { archive_list(&sh, p).await },
    );
    method(
        m,
        sh,
        packs,
        "archive.verify",
        "check an archive against its record and the run's ledger, changing nothing: {dir: absolute} → {dir, run?, ok, unlisted, missing, extra, changed, evidence: [{path, by, problem}], record: matches|differs|no_ledger, problems, checked}",
        |sh, _, _, p: ArchiveIn| async move {
            let dir = PathBuf::from(p.dir.trim());
            if !dir.is_absolute() || !dir.join(crate::archive::RECORD).is_file() {
                return Err(RpcError::invalid_params(format!("{} is not an archive: an absolute directory with {}", dir.display(), crate::archive::RECORD)));
            }
            let ledger = crate::archive::ledger_record(&*engine(&sh)?, &dir).await;
            let run = ledger.as_ref().map(|r| r.id.clone());
            let checked = dir.clone();
            let report = tokio::task::spawn_blocking(move || crate::archive::verify(&checked, ledger.as_ref()))
                .await
                .map_err(|e| RpcError::new(codes::INTERNAL_ERROR, e.to_string()))?;
            let mut v = to_value(report)?;
            v["dir"] = json!(dir);
            v["run"] = json!(run);
            Ok(v)
        },
    );
}

/// The bundles `packs` offers: every bundle one of its flows is of.
fn bundle_names(packs: &dyn Packs) -> BTreeSet<String> {
    packs.flows().iter().filter_map(|f| packs.flow(f).and_then(|(d, _)| d.bundle)).collect()
}

/// Its flows, in the order the bundle offers them.
fn bundle_flows(packs: &dyn Packs, name: &str, meta: &BundleMeta) -> Vec<String> {
    let mut flows: Vec<String> = packs.flows().into_iter().filter(|f| packs.flow(f).is_some_and(|(d, _)| d.bundle.as_deref() == Some(name))).collect();
    let rank = |f: &String| {
        let stem = bundle::split(f).map_or(bundle::MAIN_FLOW, |(_, s)| s);
        meta.flows.iter().position(|s| s == stem).unwrap_or(usize::MAX)
    };
    flows.sort_by_key(|f| (rank(f), f.clone()));
    flows
}

fn bundle_rows(packs: &dyn Packs) -> Vec<Value> {
    bundle_names(packs).iter().filter_map(|name| bundle_row(packs, name)).collect()
}

fn bundle_row(packs: &dyn Packs, name: &str) -> Option<Value> {
    let meta = BundleMeta::parse(&packs.bundle_file(name, BUNDLE_FILE)?).ok()?;
    let flows = bundle_flows(packs, name, &meta);
    let commands: Vec<Value> = meta
        .commands
        .0
        .iter()
        .map(|(c, decl)| {
            let help = packs.bundle_file(name, &format!("commands/{c}.js")).and_then(|src| bundle::command_help(&src));
            json!({"name": c, "description": decl.description, "read_only": decl.read_only, "help": help})
        })
        .collect();
    let first = flows.first().cloned().unwrap_or_default();
    let mut row = json!({
        "name": name,
        "title": meta.title,
        "description": meta.description,
        "flows": flows.iter().filter_map(|f| packs.flow(f).map(|(d, _)| json!({"name": f, "title": d.title, "description": d.description}))).collect::<Vec<_>>(),
        "commands": commands,
        "start": meta.start,
        "unmet": meta.requires.as_ref().map(|r| r.unmet(APP, env!("CARGO_PKG_VERSION"))).unwrap_or_default(),
        "origin": packs.origin(&first),
        "governed": flows.iter().any(|f| packs.governed(f)),
    });
    let set = |row: &mut Value, k: &str, v: Value| {
        if !v.is_null() {
            row[k] = v;
        }
    };
    if !meta.version.is_empty() {
        row["version"] = json!(meta.version);
    }
    set(&mut row, "pace", json!(meta.pace));
    set(&mut row, "settings", json!(meta.settings));
    set(&mut row, "exec", json!(meta.exec));
    set(&mut row, "doctor", json!(meta.doctor));
    set(&mut row, "requires", json!(meta.requires));
    set(&mut row, "source", json!(packs.source(&first)));
    Some(row)
}

fn refused(message: String) -> RpcError {
    RpcError::with_data(codes::REFUSED, message, json!({"flow": "command"}))
}

async fn command(sh: &Arc<Shared>, p: CommandIn) -> Answer {
    let rn = sh.runner()?;
    let engine = engine(sh)?;
    let run_bundle = match &p.run {
        Some(run) => engine.record(run).await.map_err(rpc_error)?.def.bundle,
        None => None,
    };
    let given = p.bundle.as_deref().filter(|b| !b.trim().is_empty()).or(run_bundle.as_deref());
    let (bundle, name) = match (p.command.split_once(':'), given) {
        (Some(_), _) | (None, None) => split_command(p.command.trim(), None),
        (None, Some(b)) => split_command(p.command.trim(), Some(b)),
    }
    .ok_or_else(|| RpcError::invalid_params(format!("`{}` is not a command: bundle:name, or name with a bundle or a run of one", p.command)))?;
    let project_root = match p.project_root.as_deref().filter(|r| !r.trim().is_empty()) {
        Some(root) => {
            let root = super::state::project_root(root).map_err(RpcError::invalid_params)?;
            sh.hear(&root).await;
            Some(PathBuf::from(root))
        }
        None => None,
    };
    let mut call = CommandCall::new(bundle, name, p.args, CommandBy::person(super::owner()));
    call.run = p.run.clone();
    call.project_root = project_root;
    let reply = rn.run_command(call).await.map_err(refused)?;
    if let Some(run) = &p.run {
        publish::publish(sh, &BTreeSet::from([run.clone()])).await;
    }
    Ok(json!({"text": reply.text, "written": reply.written}))
}

/// Why no process may start for `root`: the switch for commands, the project's trust.
fn exec_refused(command_gates: bool, trusted: bool) -> Option<String> {
    if !command_gates {
        return Some("commands are not turned on here (the application's switch for every process a project or a bundle defines)".into());
    }
    (!trusted).then(|| "the project is not trusted: what it asks to run does not run".to_string())
}

/// What a bundle's doctor is told besides its script: what is the host's to see.
fn host_findings(packs: &dyn Packs, name: &str, trusted: bool, command_gates: bool) -> Vec<DoctorFinding> {
    let finding = |level, message: String, fix: Option<&str>| DoctorFinding { level, message, path: None, fix: fix.map(String::from) };
    let mut out = vec![];
    if !trusted {
        out.push(finding(DoctorLevel::Warn, "the project is not trusted: its own flows are not read and nothing it defines runs".into(), Some("trust the project in Harnix")));
    }
    let Some(meta) = packs.bundle_file(name, BUNDLE_FILE).and_then(|t| BundleMeta::parse(&t).ok()) else {
        out.push(finding(DoctorLevel::Error, format!("bundle {name}'s {BUNDLE_FILE} does not read"), None));
        return out;
    };
    for unmet in meta.requires.as_ref().map(|r| r.unmet(APP, env!("CARGO_PKG_VERSION"))).unwrap_or_default() {
        out.push(finding(DoctorLevel::Error, unmet, Some("update Harnix")));
    }
    let runs_processes = !meta.commands.is_empty() || meta.doctor.is_some() || meta.exec.is_some();
    if runs_processes && !command_gates {
        out.push(finding(DoctorLevel::Info, "commands are off here: the bundle's command gates are errors and its scripts' flow.exec throws".into(), None));
    }
    for flow in bundle_flows(packs, name, &meta) {
        if let Some((def, _)) = packs.flow(&flow) {
            let problems = validate(&def, packs);
            if let Some(first) = problems.first() {
                out.push(finding(DoctorLevel::Error, format!("flow {flow} has {} problem(s): {}", problems.len(), first.message), None));
            }
        }
    }
    let withheld: BTreeMap<String, String> = packs
        .withheld_flows()
        .into_iter()
        .filter(|(f, _)| bundle::split(f).is_some_and(|(b, _)| b == name) || f == name)
        .map(|(f, w)| (f, format!("{w:?}")))
        .collect();
    for (flow, why) in withheld {
        out.push(finding(DoctorLevel::Warn, format!("flow {flow} is not offered here ({why})"), None));
    }
    out
}

async fn doctor(sh: &Arc<Shared>, p: DoctorIn) -> Answer {
    let root = super::state::project_root(&p.project_root).map_err(RpcError::invalid_params)?;
    let trusted = sh.hear(&root).await;
    let packs = sh.packs_in(Some(&root)).await?;
    let rn = sh.runner()?;
    let engine = engine(sh)?;
    let names: Vec<String> = match p.bundle.filter(|b| !b.trim().is_empty()) {
        Some(b) => vec![b],
        None => bundle_names(packs.as_ref()).into_iter().collect(),
    };
    let command_gates = rn.config().command_gates;
    let exec = rn.exec().cloned().map(|exec| DoctorExec {
        exec,
        refused: exec_refused(command_gates, trusted),
        env_deny: rn.config().env_deny.clone(),
    });
    let mut reports: Vec<DoctorReport> = vec![];
    for name in names {
        let mut findings = host_findings(packs.as_ref(), &name, trusted, command_gates);
        let mut report = match crate::runner::doctor_with(packs.as_ref(), engine.layout(), &name, Path::new(&root), exec.as_ref()).await {
            Ok(r) => r,
            Err(e) => {
                findings.push(DoctorFinding { level: DoctorLevel::Error, message: e, path: None, fix: None });
                DoctorReport { bundle: name.clone(), script: None, findings: vec![], log: String::new() }
            }
        };
        findings.append(&mut report.findings);
        report.findings = findings;
        reports.push(report);
    }
    Ok(json!({"project_root": root, "bundles": reports}))
}

async fn archive_list(sh: &Arc<Shared>, p: ArchiveListIn) -> Answer {
    let engine = engine(sh)?;
    let q = RunQuery {
        project: p.project_root.filter(|r| !r.trim().is_empty()),
        flow: p.flow.filter(|f| !f.trim().is_empty()),
        limit: Some(ARCHIVES_LOOKED_AT),
        ..Default::default()
    };
    let mut out = vec![];
    for s in engine.list(q).await.map_err(rpc_error)? {
        if s.status == RunStatus::Active {
            continue;
        }
        let Ok(rec) = engine.record(&s.id).await else { continue };
        let Some(a) = &rec.archive else { continue };
        let path = match (Path::new(&a.dir).is_absolute(), &rec.project_root) {
            (false, Some(root)) => Path::new(root).join(&a.dir),
            _ => PathBuf::from(&a.dir),
        };
        out.push(json!({
            "run": rec.id, "flow": rec.flow, "title": rec.title, "status": rec.status,
            "finished_at": rec.finished_at, "dir": a.dir, "path": path, "record_sha256": a.record_sha256,
        }));
    }
    Ok(Value::Array(out))
}

/// How many runs, newest first, an archive list looks through.
const ARCHIVES_LOOKED_AT: usize = 500;

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle_packs(dir: &Path) -> crate::DirPacks {
        let b = dir.join("demo");
        std::fs::create_dir_all(b.join("commands")).unwrap();
        std::fs::write(
            b.join("bundle.yaml"),
            "name: demo\ntitle: Demo\nflows: [quick, flow]\ncommands: {notes: {read_only: [list], description: the notes}}\nrequires: {flow_api: 99}\n",
        )
        .unwrap();
        std::fs::write(b.join("flow.yaml"), "name: demo\ntitle: Full\nstations: [{id: a, exit: [{kind: confirm}]}]").unwrap();
        std::fs::write(b.join("quick.yaml"), "name: quick\ntitle: Quick\nstations: [{id: a, exit: [{kind: confirm}]}]").unwrap();
        std::fs::write(b.join("commands/notes.js"), "// Keeps notes.\nexport default async function (input) { return 'ok' }\n").unwrap();
        crate::DirPacks::new([dir.to_path_buf()])
    }

    /// A bundle is listed with its flows in its order, its commands and what it needs that this
    /// Harnix does not have.
    #[test]
    fn a_bundle_is_listed_with_its_flows_commands_and_what_it_needs() {
        let dir = tempfile::tempdir().unwrap();
        let packs = bundle_packs(dir.path());
        let rows = bundle_rows(&packs);
        assert_eq!(rows.len(), 1, "{rows:?}");
        let row = &rows[0];
        assert_eq!((row["name"].as_str(), row["title"].as_str()), (Some("demo"), Some("Demo")));
        let flows: Vec<&str> = row["flows"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
        assert_eq!(flows, ["demo/quick", "demo"], "in the bundle's order");
        assert_eq!(row["commands"][0]["name"], "notes");
        assert_eq!(row["commands"][0]["read_only"], json!(["list"]));
        assert!(row["unmet"][0].as_str().unwrap().contains("flow API 99"), "{row}");
        let found = host_findings(&packs, "demo", false, false);
        assert!(found.iter().any(|f| f.level == DoctorLevel::Warn && f.message.contains("not trusted")));
        assert!(found.iter().any(|f| f.level == DoctorLevel::Error && f.message.contains("flow API 99")));
        assert!(found.iter().any(|f| f.level == DoctorLevel::Info && f.message.contains("commands are off")));
    }

    #[test]
    fn no_process_starts_with_commands_off_or_in_a_project_not_trusted() {
        assert!(exec_refused(false, true).unwrap().contains("not turned on"));
        assert!(exec_refused(true, false).unwrap().contains("not trusted"));
        assert_eq!(exec_refused(true, true), None);
    }
}
