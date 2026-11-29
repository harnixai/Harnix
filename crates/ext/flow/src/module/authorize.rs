//! Who makes a flow's person-only decisions in Harnix: the default authorizer
//! ([`HarnixAuthorizer`]) and the person a decision is recorded as ([`person`]).
//!
//! Confirming, rejecting, forcing and releasing a station are a person's: the library refuses them
//! to any actor that is not one, and this says so in Harnix's words — a conversation is told to
//! leave it to the user in the flow space. A confirmation `via: mcp` is its approval system's
//! alone. Everything else is allowed: the methods are the devices', the tools the conversations',
//! each already scoped where it is offered.
//!
//! **The user.** One Harnix process serves one person, on however many devices they paired
//! (`docs/concept_and_architecture.md` §6.3), and Harnix does not tell people apart: whoever decides
//! in the flow space is the user, recorded as `Actor::person("user")` — not the account the process
//! runs under, not the device. So a confirmation's `who` names no one Harnix checks, and with one
//! approver (the default, `FlowBuilder::one_approver`) one confirmation by the user passes the exit
//! whatever its `min`, `not` or `separate` say. Approval by several people is an outside approval
//! (`via: mcp`). The device that called is in the audit of the call.

use crate::kernel::def::{ConfirmVia, ExitCond};
use crate::kernel::host::{Authorizer, Op};
use crate::kernel::run::{Actor, RunRecord};

/// The person every decision made in Harnix is: the user.
pub const USER: &str = "user";

/// A person's decision made in the flow space, as the run records it.
pub fn person() -> Actor {
    Actor::person(USER)
}

/// Harnix's authorizer: person-only decisions, `via: mcp` left to its approval system.
#[derive(Debug, Default, Clone, Copy)]
pub struct HarnixAuthorizer;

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
        let Op::Confirm { station, .. } = op else {
            return Ok(());
        };
        if let Some(server) = run.and_then(|r| mcp_only(r, station)) {
            return Err(format!(
                "station {station} is decided in {server}'s approval, not here: it is recorded once {server} decides"
            ));
        }
        Ok(())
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

    async fn run_in(root: &std::path::Path, flow: &str) -> RunRecord {
        let packs = std::sync::Arc::new(crate::MemPacks::new().flow(flow));
        let engine = crate::Engine::new(std::sync::Arc::new(crate::MemStore::new()), packs);
        let input = crate::CreateIn { flow: "f".into(), subject: "s".into(), project_root: Some(root.to_string_lossy().into_owned()), ..Default::default() };
        let o = engine.create(input, Actor::device("d")).await.unwrap();
        engine.record(o.value["run"].as_str().unwrap()).await.unwrap()
    }

    #[test]
    fn only_a_person_confirms_forces_or_releases() {
        let a = HarnixAuthorizer;
        let conversation = Actor::new(crate::author::CONVERSATION_KIND, "main/s1");
        for op in [confirm(None), Op::Force { station: "x".into() }, Op::Release { station: "x".into() }] {
            let e = a.check(&op, &conversation, None).unwrap_err();
            assert!(e.contains("no tool call makes it") && e.contains("flow space"), "{e}");
            assert!(a.check(&op, &Actor::agent("main/s2"), None).is_err());
            assert!(a.check(&op, &person(), None).is_ok());
            assert!(a.check(&op, &Actor::device("laptop"), None).is_ok());
        }
        assert!(a.check(&Op::Pause, &conversation, None).is_ok(), "the rest is not a person's alone");
    }

    #[tokio::test]
    async fn a_role_names_no_one_harnix_checks() {
        let root = tempfile::tempdir().unwrap();
        let rec = run_in(root.path(), "name: f\nstations: [{id: review, exit: [{kind: confirm, who: reviewer}]}]").await;
        assert!(HarnixAuthorizer.check(&confirm(Some("reviewer")), &person(), Some(&rec)).is_ok());
    }

    #[tokio::test]
    async fn a_station_confirmed_only_outside_is_not_confirmed_here() {
        let root = tempfile::tempdir().unwrap();
        let flow = "name: f\nstations: [{id: review, exit: [{kind: confirm, via: mcp, mcp: {server: desk, request: {tool: open}, status: {tool: get}, decision: {path: s, approved: [Y], rejected: [N]}}}]}]";
        let rec = run_in(root.path(), flow).await;
        let e = HarnixAuthorizer.check(&confirm(None), &person(), Some(&rec)).unwrap_err();
        assert!(e.contains("desk's approval"), "{e}");
    }

    #[test]
    fn the_person_is_the_user() {
        assert_eq!(person(), Actor::person("user"));
        assert_eq!(person().kind, crate::kernel::run::PERSON_KIND);
    }
}
