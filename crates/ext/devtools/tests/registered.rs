//! The developer tools on a real process (`harnix::testing::Kernel`): linked by the product, and
//! there only when the profile says `[dev] devtools = true`.

use harnix::{caps, Subject};
use serde_json::{json, Value};

/// The tests set the process's directory and state directory: one at a time.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn product() -> harnix::AppBuilder {
    harnix::App::builder().extensions(harnix::first_party::standard()).devtools(harnix::first_party::devtools())
}

async fn start(dir: &std::path::Path, profile: Option<&str>) -> harnix::testing::Kernel {
    std::env::set_current_dir(dir).unwrap();
    std::env::set_var("HARNIX_STATE_DIR", dir.join("state"));
    harnix::testing::Kernel::start_with(product(), dir, profile).await.expect("the process starts")
}

#[tokio::test]
async fn without_the_dev_switch_there_is_no_devtools_at_all() {
    let _one = ONE_AT_A_TIME.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let kernel = start(dir.path(), Some("[dev]\ndevtools = false\n")).await;
    assert!(kernel.extensions().iter().all(|s| s.id != "devtools"), "not registered, not even switched off");
    assert!(kernel.extensions().iter().any(|s| s.id == "metrics"), "the others are");
    let err = kernel.call(Subject::device("d"), "devtools.turns", json!({})).await.unwrap_err();
    assert!(err.message.contains("devtools.turns"), "{err:?}");
    let spaces = kernel.call(Subject::device("d"), "harnix.spaces.list", json!({})).await.unwrap();
    assert!(!spaces.to_string().contains("\"devtools\""), "{spaces}");
    // Nobody can send a recorded call again: no method of devtools' does it, no extension holds the
    // capability, and a device is refused the engine's own row.
    let rerun = json!({"session_id": "S", "index": 0});
    assert!(kernel.call(Subject::device("d"), "devtools.rerun", rerun.clone()).await.is_err());
    assert!(kernel.extensions().iter().all(|s| !s.granted.contains(&caps::RECORDINGS_RERUN.to_string())), "nobody holds recordings.rerun");
    let err = kernel.call(Subject::device("d"), "engine.session.rerunCall", rerun).await.unwrap_err();
    assert!(err.message.contains("not reachable by a device"), "{err:?}");
    kernel.shutdown().await;
}

#[tokio::test]
async fn under_the_dev_switch_it_answers_in_its_shapes() {
    let _one = ONE_AT_A_TIME.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let kernel = start(dir.path(), Some("[dev]\ndevtools = true\n")).await;
    let status = kernel.extensions();
    let devtools = status.iter().find(|s| s.id == "devtools").expect("registered");
    assert!(devtools.enabled, "{:?}", devtools.reason);
    for cap in [caps::ENGINE_INSPECT, caps::ENGINE_FUNCTIONS, caps::SESSIONS_OBSERVE, caps::RECORDINGS_RERUN] {
        assert!(devtools.granted.contains(&cap.to_string()), "{cap}");
    }
    let device = Subject::device("d");
    let call = |method: &'static str, params: Value| {
        let kernel = &kernel;
        let device = device.clone();
        async move { kernel.call(device, method, params).await }
    };

    let spaces = call("harnix.spaces.list", json!({})).await.unwrap();
    let row = spaces["spaces"].as_array().unwrap().iter().find(|s| s["id"] == "devtools").expect("its space");
    assert_eq!(row["cross_space"], true, "{row}");

    let turns = call("devtools.turns", json!({})).await.unwrap();
    assert_eq!((turns["records"].as_array().map(Vec::len), turns["next"].as_u64(), turns["dropped"].as_u64()), (Some(0), Some(0), Some(0)), "{turns}");
    let watched = call("devtools.watched", json!({})).await.unwrap();
    assert_eq!(watched["watched"], json!([]));

    // A call the engine would not take is refused before it is sent.
    let err = call("devtools.call", json!({"function": "check"})).await.unwrap_err();
    assert!(err.message.contains("<plugin>.<name>"), "{err:?}");
    // A rerun the engine would not take is refused before it is sent; a device still does not reach
    // the engine's row itself.
    let err = call("devtools.rerun", json!({"session_id": "S", "index": 0, "edits": "drop all"})).await.unwrap_err();
    assert!(err.message.contains("edits"), "{err:?}");
    assert!(call("engine.session.rerunCall", json!({"session_id": "S", "index": 0})).await.is_err());
    // A session there is none of cannot be watched.
    assert!(call("devtools.frames", json!({"session_id": "nobody"})).await.is_err());
    assert_eq!(call("devtools.watched", json!({})).await.unwrap()["watched"], json!([]));

    // A session there is: watched from the first read, its frames read on with the cursor.
    let created = call("harnix.session.create", json!({})).await.unwrap();
    let session = created["session_id"].as_str().expect("a session").to_string();
    let frames = call("devtools.frames", json!({"session_id": session})).await.unwrap();
    assert_eq!(frames["watch"]["session_id"], session.as_str(), "{frames}");
    assert!(frames["frames"].is_array() && frames["next"].is_u64() && frames["turns"].is_array(), "{frames}");
    let next = frames["next"].as_u64().unwrap();
    let again = call("devtools.frames", json!({"session_id": session, "after": next})).await.unwrap();
    assert_eq!((again["skipped"].as_u64(), again["next"].as_u64()), (Some(0), Some(next)), "{again}");
    let watched = call("devtools.watched", json!({})).await.unwrap();
    assert_eq!(watched["watched"].as_array().map(Vec::len), Some(1), "{watched}");
    assert_eq!(call("devtools.unwatch", json!({"session_id": session})).await.unwrap()["unwatched"], true);
    assert_eq!(call("devtools.watched", json!({})).await.unwrap()["watched"], json!([]));
    kernel.shutdown().await;
}
