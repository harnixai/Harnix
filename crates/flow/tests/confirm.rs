//! Confirmations that count votes (guide `confirm`): `min`, `distinct`, `reject`,
//! `not: [author]`, and what the run view says of them; and one approver deciding them all
//! (`Engine::with_one_approver`). Binding files is in the runner's tests
//! (`runner::checks`), where files are read.
#![cfg(feature = "runner")]

mod common;

use common::*;
use harnix_flow::*;
use serde_json::json;

fn person(id: &str) -> Actor {
    Actor::new("person", id)
}

fn flows() -> MemPacks {
    packs()
        .flow("name: two\nstations: [{id: a, exit: [{kind: confirm, min: 2}]}]")
        .flow("name: majority\nstations: [{id: a, exit: [{kind: confirm, min: 2, reject: majority}]}]")
        .flow("name: same\nstations: [{id: a, exit: [{kind: confirm, min: 2, distinct: false}]}]")
        .flow(
            "name: sod\nstations:\n  - {id: sign, executor: {kind: external, who: dev}, output: {type: object}, exit: [{kind: output}]}\n  - {id: ok, exit: [{kind: confirm, not: [author]}]}",
        )
}

async fn votes(h: &H, run: &str) -> (u32, u32, u32) {
    let v = h.eng.get(run).await.unwrap();
    let t = v.votes["a"][0];
    (t.approvals, t.rejections, t.min)
}

async fn status(h: &H, run: &str, station: &str) -> StationStatus {
    h.eng.get(run).await.unwrap().record.stations[station].status
}

#[tokio::test]
async fn one_rejection_stands_against_approvals_by_default() {
    let h = harness(flows());
    let (run, _) = start(&h, "two").await;
    assert_eq!(votes(&h, &run).await, (0, 0, 2));
    h.eng.confirm(&run, "a", true, None, person("ann")).await.unwrap();
    assert_eq!(status(&h, &run, "a").await, StationStatus::Working);
    let o = h.eng.confirm(&run, "a", false, Some("no tests"), person("bob")).await.unwrap();
    assert!(has(&o, "station.unmet:a"));
    let v = h.eng.get(&run).await.unwrap();
    assert_eq!(v.unmet["a"][0].detail, "rejected by person:bob: no tests");
    // a third approval does not outvote it; bob changing his mind does
    h.eng.confirm(&run, "a", true, None, person("cy")).await.unwrap();
    assert_eq!(status(&h, &run, "a").await, StationStatus::Unmet);
    assert_eq!(votes(&h, &run).await, (2, 1, 2));
    let o = h.eng.confirm(&run, "a", true, None, person("bob")).await.unwrap();
    assert!(has(&o, "run.finished"), "{:?}", kinds(&o));
}

#[tokio::test]
async fn under_majority_it_takes_as_many_rejections_as_approvals_needed() {
    let h = harness(flows());
    let (run, _) = start(&h, "majority").await;
    h.eng.confirm(&run, "a", false, Some("meh"), person("ann")).await.unwrap();
    assert_eq!(status(&h, &run, "a").await, StationStatus::Working);
    h.eng.confirm(&run, "a", false, Some("no"), person("bob")).await.unwrap();
    assert_eq!(status(&h, &run, "a").await, StationStatus::Unmet);
    let v = h.eng.get(&run).await.unwrap();
    assert_eq!(v.unmet["a"][0].detail, "2 of 2 rejections; rejected by person:bob: no");

    let (run, _) = start(&h, "majority").await;
    h.eng.confirm(&run, "a", false, None, person("ann")).await.unwrap();
    h.eng.confirm(&run, "a", true, None, person("bob")).await.unwrap();
    let v = h.eng.get(&run).await.unwrap();
    assert_eq!(v.unmet["a"][0].detail, "awaiting confirmation (1 of 2 approvals, 1 rejected)");
    let o = h.eng.confirm(&run, "a", true, None, person("cy")).await.unwrap();
    assert!(has(&o, "run.finished"));
}

#[tokio::test]
async fn without_distinct_one_person_may_vote_twice() {
    let h = harness(flows());
    let (run, _) = start(&h, "two").await;
    h.eng.confirm(&run, "a", true, None, person("ann")).await.unwrap();
    h.eng.confirm(&run, "a", true, None, person("ann")).await.unwrap();
    assert_eq!(votes(&h, &run).await, (1, 0, 2));
    let (run, _) = start(&h, "same").await;
    h.eng.confirm(&run, "a", true, None, person("ann")).await.unwrap();
    let o = h.eng.confirm(&run, "a", true, None, person("ann")).await.unwrap();
    assert!(has(&o, "run.finished"));
}

#[tokio::test]
async fn whoever_delivered_may_not_confirm_where_the_exit_says_not_author() {
    let h = harness(flows());
    let (run, _) = start(&h, "sod").await;
    let dev = person("dev");
    let c = h.eng.claim(&run, "sign", "sign", dev.clone(), 1000).await.unwrap();
    let token = c.value["token"].as_str().unwrap().to_string();
    h.eng.submit(&run, "sign", "sign", &token, json!({}), dev.clone()).await.unwrap();
    let e = h.eng.confirm(&run, "ok", true, None, dev).await.unwrap_err();
    let FlowError::Denied(why) = &e else { panic!("{e:?}") };
    assert!(why.contains("handed in sign/sign"), "{why}");
    // nor the one who started the run
    let e = h.eng.confirm(&run, "ok", true, None, me()).await.unwrap_err();
    assert!(e.to_string().contains("started the run"), "{e}");
    // someone else may
    let o = h.eng.confirm(&run, "ok", true, None, person("rev")).await.unwrap();
    assert!(has(&o, "run.finished"));
}

/// One approver: a person's one approval passes an exit whatever its counting fields say, a
/// rejection rejects it, the author may vote; the votes are on record and the view says one is
/// needed. Off, the same flows count as they say (the tests above).
#[tokio::test]
async fn with_one_approver_one_confirmation_by_the_person_decides() {
    let mut h = harness(flows());
    h.eng = h.eng.with_one_approver(true);
    assert!(h.eng.one_approver());
    let (run, _) = start(&h, "two").await;
    let v = h.eng.get(&run).await.unwrap();
    assert!(v.one_approver);
    assert_eq!(votes(&h, &run).await, (0, 0, 1));
    let o = h.eng.confirm(&run, "a", true, None, person("user")).await.unwrap();
    assert!(has(&o, "run.finished"), "{:?}", kinds(&o));
    let rec = h.eng.record(&run).await.unwrap();
    assert_eq!(rec.stations["a"].confirms.len(), 1, "the vote is on record");
    assert_eq!(rec.stations["a"].confirms[0].by, person("user"));

    // a rejection rejects, under majority too
    let (run, _) = start(&h, "majority").await;
    h.eng.confirm(&run, "a", false, Some("no"), person("user")).await.unwrap();
    assert_eq!(status(&h, &run, "a").await, StationStatus::Unmet);
    assert_eq!(h.eng.get(&run).await.unwrap().unmet["a"][0].detail, "rejected by person:user: no");

    // not: [author] keeps no one out: the one who started the run decides it
    let (run, _) = start(&h, "sod").await;
    let dev = person("dev");
    let c = h.eng.claim(&run, "sign", "sign", dev.clone(), 1000).await.unwrap();
    let token = c.value["token"].as_str().unwrap().to_string();
    h.eng.submit(&run, "sign", "sign", &token, json!({}), dev.clone()).await.unwrap();
    let o = h.eng.confirm(&run, "ok", true, None, me()).await.unwrap();
    assert!(has(&o, "run.finished"));

    // models still do not decide
    let (run, _) = start(&h, "two").await;
    assert!(matches!(h.eng.confirm(&run, "a", true, None, Actor::agent("main/s1")).await, Err(FlowError::Denied(_))));

    // off, the same flow counts two
    let h = harness(flows());
    assert!(!h.eng.one_approver());
    let (run, _) = start(&h, "two").await;
    assert!(!h.eng.get(&run).await.unwrap().one_approver);
    h.eng.confirm(&run, "a", true, None, person("user")).await.unwrap();
    assert_eq!(votes(&h, &run).await, (1, 0, 2));
}

/// With one approver a timeout still fails a confirmation nobody made.
#[tokio::test]
async fn with_one_approver_a_timeout_still_holds() {
    let mut h = harness(packs().flow("name: late\nstations: [{id: a, exit: [{kind: confirm, min: 2, timeout: 1h}]}]"));
    h.eng = h.eng.with_one_approver(true);
    let (run, _) = start(&h, "late").await;
    h.clock.advance(2 * 3_600_000);
    h.eng.tick().await.unwrap();
    let v = h.eng.get(&run).await.unwrap();
    assert_eq!(v.unmet["a"][0].detail, "no decision within 1h", "{:?}", v.unmet);
}

#[tokio::test]
async fn the_new_fields_are_validated() {
    let p = packs();
    let problems = |exit: &str| -> Vec<String> {
        validate_yaml(&format!("name: f\nstations: [{{id: a, exit: [{exit}]}}]"), &p).iter().map(ToString::to_string).collect()
    };
    assert_eq!(problems("{kind: confirm, min: 2, distinct: false, reject: majority, not: [author], binds: [deliverables, 'docs/*.md']}"), Vec::<String>::new());
    assert_eq!(problems("{kind: confirm, binds: deliverables}"), Vec::<String>::new());
    assert!(problems("{kind: confirm, min: 0}")[0].contains("at least 1"));
    assert!(problems("{kind: confirm, not: [owner]}")[0].contains("only author"));
    assert!(problems("{kind: confirm, binds: ['../secrets']}")[0].contains("no `..`"));
    assert!(problems("{kind: confirm, binds: ['${inputs.dir}/x']}")[0].contains("output_dir, data_dir and workspace"));
    // an unknown word is a parse error, not a silent default
    assert!(!problems("{kind: confirm, reject: all}").is_empty());
    // an outside approval is one decision
    let mcp = "via: mcp, mcp: {server: desk, request: {tool: open}, status: {tool: get}, decision: {path: s, approved: [Y], rejected: [N]}}";
    assert_eq!(problems(&format!("{{kind: confirm, {mcp}}}")), Vec::<String>::new());
    assert!(problems(&format!("{{kind: confirm, min: 2, {mcp}}}"))[0].contains("one decision"));
}

/// Confirming, forcing and releasing are a person's alone: `person` and `device` are one, and no
/// other kind is — a conversation acting for one, a session, the kernel, a host's own.
#[tokio::test]
async fn only_a_person_confirms_forces_or_releases() {
    assert!(Actor::person("ann").is_person() && Actor::device("d1").is_person());
    let not_people = [
        Actor::new("conversation", "main/s1"),
        Actor::agent("s1"),
        Actor::flow("auto"),
        Actor::new("extension", "schedule"),
        Actor::new("user", "ann"),
    ];
    let h = harness(flows().flow("name: held\nstations: [{id: a, hold: true, exit: [{kind: confirm}]}]"));
    let (run, _) = start(&h, "two").await;
    let (held, _) = start(&h, "held").await;
    for by in &not_people {
        assert!(!by.is_person(), "{by}");
        for e in [
            h.eng.confirm(&run, "a", true, None, by.clone()).await.unwrap_err(),
            h.eng.force(&run, "a", "in a hurry", by.clone()).await.unwrap_err(),
            h.eng.release(&held, "a", by.clone()).await.unwrap_err(),
        ] {
            assert!(matches!(&e, FlowError::Denied(m) if m.contains("not a person")), "{by}: {e}");
        }
    }
    assert_eq!(votes(&h, &run).await, (0, 0, 2));
    assert_eq!(status(&h, &held, "a").await, StationStatus::Held);
    h.eng.release(&held, "a", Actor::device("d1")).await.unwrap();
    h.eng.confirm(&run, "a", true, None, Actor::device("d1")).await.unwrap();
    h.eng.force(&run, "a", "in a hurry", Actor::person("ann")).await.unwrap();
    assert_eq!(status(&h, &run, "a").await, StationStatus::Passed);
}
