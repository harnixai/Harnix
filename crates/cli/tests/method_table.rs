//! The route table the Harnix app serves, pinned: every method, topic and route, who owns it and
//! who may reach it. `tests/live/api/method-table.spec.ts` reads the same file from
//! a running process.
//!
//! A change here is a change of what a client may call: `HARNIX_UPDATE_SNAPSHOTS=1` writes the
//! new table, and the commit says why.
#![cfg(all(feature = "flow", feature = "schedule", feature = "wasm", feature = "devtools"))]

use std::path::{Path, PathBuf};

use serde_json::Value;

fn snapshot_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../harnix/tests/method-table.snap.json")
}

/// What this binary assembles in its default build: Harnix's extensions, the flow module, the
/// schedules and `packages`, each granted what `main` grants it, the composer's model switch, and
/// the developer tools.
fn the_harnix_app() -> harnix::AppBuilder {
    let set = harnix::first_party::standard_with_flow(harnix::first_party::Flow::builder().build())
        .with(harnix::first_party::Schedules::new(), harnix::first_party::SCHEDULE_GRANTS)
        .with(harnix::first_party::packages(), harnix::first_party::PACKAGES_GRANTS);
    // The developer tools are linked and, under a profile that writes nothing, not registered: no
    // row of theirs is in the table.
    harnix::App::builder().extensions(set).model_switch(true).devtools(harnix::first_party::devtools())
}

#[test]
fn the_harnix_apps_route_table_is_the_snapshot() {
    let actual = harnix::testing::describe(the_harnix_app()).expect("the Harnix app registers");
    let path = snapshot_path();
    if std::env::var("HARNIX_UPDATE_SNAPSHOTS").as_deref() == Ok("1") {
        std::fs::write(&path, serde_json::to_string_pretty(&actual).unwrap() + "\n").unwrap();
        return;
    }
    let kept: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(
        actual == kept,
        "{} differs; if the change is intended: HARNIX_UPDATE_SNAPSHOTS=1, and say why in the commit",
        path.display()
    );
}

/// The calls kept in a session's timeline when they are let through, not only when refused: each
/// row's declarer says so (`Access::consequential`), and this is the whole set the Harnix app has.
/// A row added to it, or taken out, is a decision about what the record shows.
#[test]
fn what_is_kept_in_the_timeline_is_what_changes_the_process_or_reads_a_sessions_inside() {
    let table = harnix::testing::describe(the_harnix_app()).expect("the Harnix app registers");
    let kept: Vec<&str> = table["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["access"]["consequential"] == Value::Bool(true))
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    let lifecycle = ["install", "uninstall", "enable", "disable", "reload"];
    let mut expected: Vec<String> = vec![
        "devices.pair.begin", "devices.pair.complete", "devices.revoke",
        "settings.set", "settings.write", "settings.setProvider",
        "harnix.session.delete", "harnix.diagnostics.bundle",
        "harnix.instances.create", "harnix.instances.stop", "harnix.instances.restart", "harnix.instances.inheritProviders",
        "harnix-app.projects.trust",
        "engine.config.set", "engine.config.update", "engine.config.setProvider", "engine.config.reload",
        "engine.project.trust",
        "engine.plugin.call",
        "engine.exec.run",
        "engine.mcp.callTool",
        "engine.session.startAgent",
        "metrics.configure", "metrics.clear",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    expected.extend(lifecycle.iter().map(|c| format!("plugins.{c}")));
    expected.extend(lifecycle.iter().map(|c| format!("engine.plugin.{c}")));
    expected.extend(["enable", "disable", "install", "installFile", "update", "uninstall", "clearData", "untrustPublisher", "sidecarGrant"].map(|c| format!("packages.{c}")));
    // Every read of a session's inside, and of this process.
    expected.extend(
        table["rows"].as_array().unwrap().iter().filter(|r| r["kind"] == "method").filter_map(|r| r["name"].as_str()).filter(|n| n.starts_with("observability.")).map(String::from),
    );
    let mut expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    expected.sort();
    expected.dedup();
    let mut kept = kept;
    kept.sort();
    assert_eq!(kept, expected);
}
