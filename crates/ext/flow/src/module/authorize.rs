//! Who makes a flow's person-only decisions in Harnix: the default authorizer
//! ([`HarnixAuthorizer`]) and the person a device's decision is recorded as ([`person`]).
//!
//! Confirming, rejecting, forcing and releasing a station are a person's: the library refuses them
//! to any actor that is not one, and this says so in Harnix's words — a conversation is told to
//! leave it to the user in the flow space. A confirmation whose `who` names a role is the people
//! the project's `roles.yaml` (in its data directory: `.harnix/roles.yaml`) lists for that role; a
//! role it does not list, and a run of no project, is anyone's. A confirmation `via: mcp` is its
//! approval system's alone. Everything else is allowed: the methods are the devices', the tools
//! the conversations', each already scoped where it is offered.
//!
//! **Votes.** One Harnix process serves one person, on however many devices they paired
//! (`docs/concept_and_architecture.md` §6.3); a device record names a device, not anyone else. So a
//! decision made on any device is that person's: it is recorded as `Actor::person(<owner>)`, the
//! owner being the account the process runs under, and a confirmation that counts distinct people
//! counts them once however many devices they used. Approval by several people is an outside
//! approval (`via: mcp`). The device that called is in the audit of the call.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::kernel::def::{ConfirmVia, ExitCond};
use crate::kernel::host::{Authorizer, Op};
use crate::kernel::run::{Actor, RunRecord};

/// The file of roles in a project's data directory.
pub const ROLES_FILE: &str = "roles.yaml";

/// The person every device of this process is: the account it runs under, by name.
pub fn owner() -> String {
    #[cfg(unix)]
    {
        if let Some(name) = unix_user() {
            return name;
        }
    }
    ["USER", "USERNAME", "LOGNAME"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()))
        .unwrap_or_else(|| "owner".to_string())
}

#[cfg(unix)]
fn unix_user() -> Option<String> {
    // SAFETY: getpwuid_r writes into the buffers given, which outlive the call; the name is copied
    // out before they go.
    unsafe {
        let uid = libc::geteuid();
        let mut pwd: libc::passwd = std::mem::zeroed();
        let mut buf = vec![0 as libc::c_char; 4096];
        let mut out: *mut libc::passwd = std::ptr::null_mut();
        let rc = libc::getpwuid_r(uid, &mut pwd, buf.as_mut_ptr(), buf.len(), &mut out);
        if rc != 0 || out.is_null() || pwd.pw_name.is_null() {
            return None;
        }
        let name = std::ffi::CStr::from_ptr(pwd.pw_name).to_string_lossy().into_owned();
        (!name.is_empty()).then_some(name)
    }
}

/// A person's decision made on a device, as the run records it.
pub fn person() -> Actor {
    Actor::person(owner())
}

/// Harnix's authorizer: person-only decisions, roles from the project, `via: mcp` left to its
/// approval system.
pub struct HarnixAuthorizer {
    /// The project's data directory, relative to its root (`.harnix`).
    project_dir: String,
}

impl HarnixAuthorizer {
    pub fn new(project_dir: impl Into<String>) -> Self {
        Self { project_dir: project_dir.into() }
    }

    fn roles_file(&self, root: &str) -> PathBuf {
        Path::new(root).join(&self.project_dir).join(ROLES_FILE)
    }

    /// The project's roles: role → the people who may confirm for it. None readable: none.
    fn roles(&self, root: &str) -> BTreeMap<String, Vec<String>> {
        let file = self.roles_file(root);
        let Ok(text) = std::fs::read_to_string(&file) else {
            return BTreeMap::new();
        };
        serde_yaml::from_str(&text).unwrap_or_else(|e| {
            tracing::warn!(file = %file.display(), error = %e, "roles not read: every role is anyone's");
            BTreeMap::new()
        })
    }
}

impl Authorizer for HarnixAuthorizer {
    fn check(&self, op: &Op, by: &Actor, run: Option<&RunRecord>) -> Result<(), String> {
        let what = match op {
            Op::Confirm { .. } => "confirming or rejecting a station",
            Op::Force { .. } => "forcing a station past its conditions",
            Op::Release { .. } => "releasing a held station",
            _ => return Ok(()),
        };
        if !by.is_person() {
            return Err(format!(
                "{what} is a person's decision and no tool call makes it: tell the user it waits, and \
                 that they decide it in the flow space (the run's station, or the card in its session)"
            ));
        }
        let Op::Confirm { station, who, .. } = op else {
            return Ok(());
        };
        if let Some(server) = run.and_then(|r| mcp_only(r, station)) {
            return Err(format!(
                "station {station} is decided in {server}'s approval, not here: it is recorded once {server} decides"
            ));
        }
        let (Some(role), Some(root)) = (who.as_deref(), run.and_then(|r| r.project_root.as_deref())) else {
            return Ok(());
        };
        let roles = self.roles(root);
        match roles.get(role).filter(|people| !people.is_empty()) {
            Some(people) if !people.contains(&by.id) => Err(format!(
                "station {station} is confirmed by {role} ({}, as {} lists them), and you are {}: it needs \
                 one of them — a flow asks people outside this Harnix with `via: mcp`",
                people.join(", "),
                self.roles_file(root).display(),
                by.id
            )),
            _ => Ok(()),
        }
    }
}

/// The approval system a station's confirmations all go to, when every one of them is `via: mcp`.
fn mcp_only(rec: &RunRecord, station: &str) -> Option<String> {
    let def = rec.def.station(station)?;
    let confirms: Vec<&ExitCond> = def.exit.iter().filter(|e| matches!(e, ExitCond::Confirm { .. })).collect();
    let servers: Vec<String> = confirms
        .iter()
        .filter_map(|e| match e {
            ExitCond::Confirm { via: Some(ConfirmVia::Mcp), mcp, .. } => {
                Some(mcp.as_ref().map_or_else(|| "the outside system".to_string(), |m| m.server.clone()))
            }
            _ => None,
        })
        .collect();
    (!confirms.is_empty() && servers.len() == confirms.len()).then(|| servers.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn confirm(who: Option<&str>) -> Op {
        Op::Confirm { station: "review".into(), pass: true, who: who.map(String::from) }
    }

    async fn run_in(root: &Path, flow: &str) -> RunRecord {
        let packs = std::sync::Arc::new(crate::MemPacks::new().flow(flow));
        let engine = crate::Engine::new(std::sync::Arc::new(crate::MemStore::new()), packs);
        let input = crate::CreateIn { flow: "f".into(), subject: "s".into(), project_root: Some(root.to_string_lossy().into_owned()), ..Default::default() };
        let o = engine.create(input, Actor::device("d")).await.unwrap();
        engine.record(o.value["run"].as_str().unwrap()).await.unwrap()
    }

    #[test]
    fn only_a_person_confirms_forces_or_releases() {
        let a = HarnixAuthorizer::new(".harnix");
        let conversation = Actor::new(crate::author::CONVERSATION_KIND, "main/s1");
        for op in [confirm(None), Op::Force { station: "x".into() }, Op::Release { station: "x".into() }] {
            let e = a.check(&op, &conversation, None).unwrap_err();
            assert!(e.contains("no tool call makes it") && e.contains("flow space"), "{e}");
            assert!(a.check(&op, &Actor::agent("main/s2"), None).is_err());
            assert!(a.check(&op, &Actor::person("alice"), None).is_ok());
            assert!(a.check(&op, &Actor::device("laptop"), None).is_ok());
        }
        assert!(a.check(&Op::Pause, &conversation, None).is_ok(), "the rest is not a person's alone");
    }

    #[tokio::test]
    async fn a_role_is_confirmed_by_the_people_the_project_lists_for_it() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join(".harnix")).unwrap();
        std::fs::write(root.path().join(".harnix/roles.yaml"), "reviewer: [alice, bob]\n").unwrap();
        let rec = run_in(root.path(), "name: f\nstations: [{id: review, exit: [{kind: confirm, who: reviewer}]}]").await;
        let a = HarnixAuthorizer::new(".harnix");
        assert!(a.check(&confirm(Some("reviewer")), &Actor::person("bob"), Some(&rec)).is_ok());
        let e = a.check(&confirm(Some("reviewer")), &Actor::person("carol"), Some(&rec)).unwrap_err();
        assert!(e.contains("reviewer (alice, bob") && e.contains("via: mcp") && e.contains("roles.yaml"), "{e}");
        assert!(a.check(&confirm(Some("owner")), &Actor::person("carol"), Some(&rec)).is_ok(), "a role not listed: anyone");
        assert!(a.check(&confirm(Some("reviewer")), &Actor::person("carol"), None).is_ok(), "no run, no project: anyone");
    }

    #[tokio::test]
    async fn a_station_confirmed_only_outside_is_not_confirmed_here() {
        let root = tempfile::tempdir().unwrap();
        let flow = "name: f\nstations: [{id: review, exit: [{kind: confirm, via: mcp, mcp: {server: desk, request: {tool: open}, status: {tool: get}, decision: {path: s, approved: [Y], rejected: [N]}}}]}]";
        let rec = run_in(root.path(), flow).await;
        let e = HarnixAuthorizer::new(".harnix").check(&confirm(None), &Actor::person("alice"), Some(&rec)).unwrap_err();
        assert!(e.contains("desk's approval"), "{e}");
    }

    #[test]
    fn the_owner_is_someone() {
        assert!(!owner().is_empty());
        assert_eq!(person().kind, crate::kernel::run::PERSON_KIND);
    }
}
