//! A package on a real process (`harnix::testing::Kernel`), carried in this process: installed
//! from a file, registered as an extension by the component's registrar, switched off and on,
//! taken out — and one whose consent lists a first-party power, or whose agent side names an
//! instance there is none of, refused with nothing left behind.
//!
//! The packages here have no component (nothing to compile): what is exercised is the
//! component's records and methods and the host path a package takes, not its VM.

use std::path::{Path, PathBuf};

use harnix::{caps, codes, Subject};
use serde_json::{json, Value};

/// An unsigned package `id`, its consent listing `calls`, with a space and an interface file, and
/// `more` at the end of its manifest.
fn package(dir: &Path, id: &str, calls: &[&str], more: &str) -> PathBuf {
    let src = dir.join(format!("src-{id}"));
    std::fs::create_dir_all(src.join("ui")).unwrap();
    let calls = calls.iter().map(|c| format!("{c:?}")).collect::<Vec<_>>().join(", ");
    std::fs::write(
        src.join("harnix-ext.toml"),
        format!(
            "[extension]\nid = \"{id}\"\nversion = \"1.0.0\"\nharnix_api = 3\npublisher = \"acme\"\ntitle = \"Board\"\n\n\
             [capabilities]\ncalls = [{calls}]\n\n[[space]]\nid = \"{id}\"\n{more}"
        ),
    )
    .unwrap();
    std::fs::write(src.join("ui/page.html"), "<!doctype html>").unwrap();
    let out = dir.join(format!("{id}.hxext"));
    harnix_pkg::package::zip_dir(&src, &out).unwrap();
    out
}

/// The tests set the process's directory and state directory: one at a time.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// `installFile` the way it now goes: disclosed, then installed on consent to the digest it names.
async fn install_file<F, Fut>(call: F, path: &Path) -> Result<Value, harnix::RpcError>
where
    F: Fn(&'static str, Value) -> Fut,
    Fut: std::future::Future<Output = Result<Value, harnix::RpcError>>,
{
    let asked = call("packages.installFile", json!({"path": path})).await?;
    assert_eq!(asked["consent"], "required", "{asked}");
    let digest = asked["digest"].as_str().unwrap().to_string();
    call("packages.installFile", json!({"path": path, "consent": digest})).await
}

fn listed<'a>(list: &'a Value, id: &str) -> Option<&'a Value> {
    list["packages"].as_array()?.iter().find(|a| a["id"] == id)
}

#[tokio::test]
async fn a_package_is_installed_registered_switched_and_taken_out() {
    let _one = ONE_AT_A_TIME.lock().await;
    let dir = tempfile::tempdir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    std::env::set_var("HARNIX_STATE_DIR", dir.path().join("state"));
    let app = harnix::App::builder()
        .extensions(harnix::first_party::standard_with(harnix::first_party::packages()));
    let kernel = harnix::testing::Kernel::start_with(app, dir.path(), Some("[ext.packages]\ndev = true\n"))
        .await
        .expect("the process starts");
    let status = kernel.extensions();
    let packages = status.iter().find(|s| s.id == "packages").expect("linked");
    assert!(packages.enabled, "{:?}", packages.reason);
    assert!(packages.granted.contains(&caps::EXTENSIONS_MANAGE.to_string()));
    let device = Subject::device("d");
    let call = |method: &'static str, params: Value| {
        let kernel = &kernel;
        let device = device.clone();
        async move { kernel.call(device, method, params).await }
    };

    // Installed from a file, unsigned (the profile's `dev`), and running: an extension like any.
    let board = package(dir.path(), "acme.board", &["harnix.session.create"], "");
    let installed = install_file(&call, &board).await.unwrap();
    assert_eq!((installed["id"].as_str(), installed["trust"].as_str()), (Some("acme.board"), Some("unsigned")));
    let list = call("packages.list", json!({})).await.unwrap();
    let entry = listed(&list, "acme.board").expect("listed");
    assert_eq!((entry["enabled"].as_bool(), entry["registered"].as_bool()), (Some(true), Some(true)), "{entry}");
    assert_eq!(list["runtime"]["carrier"], "wasm");
    let extensions = call("harnix.extensions", json!({})).await.unwrap();
    let ext = extensions["extensions"].as_array().unwrap().iter().find(|e| e["id"] == "acme.board").expect("an extension");
    assert_eq!((ext["trust"].as_str(), ext["carrier"].as_str(), ext["by"].as_str()), (Some("consent"), Some("wasm"), Some("packages")));
    let record = dir.path().join("state/ext/acme.board/install.json");
    assert!(record.exists() && dir.path().join("state/ext/acme.board/1.0.0/harnix-ext.toml").exists());

    // Off: withdrawn; on again: registered again. Twice is refused.
    call("packages.disable", json!({"id": "acme.board"})).await.unwrap();
    let list = call("packages.list", json!({})).await.unwrap();
    assert_eq!(listed(&list, "acme.board").unwrap()["registered"], false);
    call("packages.enable", json!({"id": "acme.board"})).await.unwrap();
    let list = call("packages.list", json!({})).await.unwrap();
    assert_eq!(listed(&list, "acme.board").unwrap()["registered"], true);
    let e = call("packages.installFile", json!({"path": board})).await.unwrap_err();
    assert_eq!(e.code, codes::REFUSED);

    // A consent that lists a first-party power (a session's context): refused at registration, and
    // nothing of it stays — no record, no directory, no extension.
    let borrower = package(dir.path(), "acme.borrow", &["observability.context"], "");
    let e = install_file(&call, &borrower).await.unwrap_err();
    assert_eq!(e.code, codes::REFUSED);
    assert!(e.message.contains("observability.context"), "{}", e.message);
    assert!(!dir.path().join("state/ext/acme.borrow").exists());
    assert!(listed(&call("packages.list", json!({})).await.unwrap(), "acme.borrow").is_none());

    // Its agent side named for an instance there is none of: refused on install, on either
    // carrier, before anything of it is unpacked.
    let nowhere = package(dir.path(), "acme.nowhere", &[], "\n[agent]\ninstall_into = [\"nowhere\"]\n");
    let e = install_file(&call, &nowhere).await.unwrap_err();
    assert_eq!(e.code, codes::REFUSED);
    assert!(e.message.contains("`nowhere`, and there is no such instance"), "{}", e.message);
    assert!(!dir.path().join("state/ext/acme.nowhere").exists());

    // Taken out: its directory, its record, its registration.
    let gone = call("packages.uninstall", json!({"id": "acme.board"})).await.unwrap();
    assert_eq!(gone["uninstalled"], true);
    assert!(!dir.path().join("state/ext/acme.board").exists());
    let list = call("packages.list", json!({})).await.unwrap();
    assert!(listed(&list, "acme.board").is_none());
    assert!(list["registered"].as_array().unwrap().is_empty(), "{list}");

    // Asked first, as from the store: disclosed and nothing installed; consent to another digest
    // is disclosed afresh; consent to this one installs it.
    let asked = call("packages.installFile", json!({"path": board, "ask": true})).await.unwrap();
    assert_eq!((asked["consent"].as_str(), asked["id"].as_str(), asked["changed"].as_bool()), (Some("required"), Some("acme.board"), Some(false)), "{asked}");
    assert!(asked["disclosure"]["lines"].is_array(), "{asked}");
    assert!(!record.exists());
    let stale = call("packages.installFile", json!({"path": board, "consent": "not-this"})).await.unwrap();
    assert_eq!((stale["consent"].as_str(), stale["changed"].as_bool()), (Some("required"), Some(true)), "{stale}");
    assert!(!record.exists());
    let digest = asked["digest"].as_str().unwrap();
    let installed = call("packages.installFile", json!({"path": board, "consent": digest})).await.unwrap();
    assert_eq!((installed["id"].as_str(), installed["source"].as_str()), (Some("acme.board"), Some("file")), "{installed}");
    assert!(record.exists());
    let e = call("packages.installFile", json!({"path": board, "ask": true, "replace": true})).await.unwrap_err();
    assert_eq!(e.code, codes::INVALID_PARAMS);
    kernel.shutdown().await;
}

/// `installFile {replace}`: refused without `dev`; with it, the installed package of that id is
/// replaced the update's way, its data kept, and a version that is not new is replaced too.
#[tokio::test]
async fn replace_needs_dev_and_keeps_the_data() {
    let _one = ONE_AT_A_TIME.lock().await;
    for dev in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_current_dir(dir.path()).unwrap();
        std::env::set_var("HARNIX_STATE_DIR", dir.path().join("state"));
        let app = harnix::App::builder()
            .extensions(harnix::first_party::standard_with(harnix::first_party::packages()));
        let profile = format!("[ext.packages]\ndev = {dev}\n");
        let kernel = harnix::testing::Kernel::start_with(app, dir.path(), Some(&profile)).await.expect("starts");
        let device = Subject::device("d");
        let call = |method: &'static str, params: Value| {
            let kernel = &kernel;
            let device = device.clone();
            async move { kernel.call(device, method, params).await }
        };
        let board = package(dir.path(), "acme.board", &[], "");
        if !dev {
            let e = call("packages.installFile", json!({"path": board, "replace": true})).await.unwrap_err();
            assert_eq!(e.code, codes::REFUSED);
            assert!(e.message.contains("dev = true"), "{}", e.message);
            assert!(!dir.path().join("state/ext/acme.board").exists());
            kernel.shutdown().await;
            continue;
        }
        // Not installed yet: `replace` installs.
        call("packages.installFile", json!({"path": board, "replace": true})).await.unwrap();
        let data = dir.path().join("state/ext/acme.board/run/data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("keep.txt"), "kept").unwrap();
        // Without `replace`, a second install is still refused.
        let e = call("packages.installFile", json!({"path": board})).await.unwrap_err();
        assert_eq!(e.code, codes::REFUSED);
        // The same version over itself.
        let again = call("packages.installFile", json!({"path": board, "replace": true})).await.unwrap();
        assert_eq!((again["id"].as_str(), again["version"].as_str(), again["source"].as_str()), (Some("acme.board"), Some("1.0.0"), Some("file")), "{again}");
        assert_eq!(std::fs::read_to_string(data.join("keep.txt")).unwrap(), "kept");
        assert!(dir.path().join("state/ext/acme.board/1.0.0/harnix-ext.toml").exists());
        assert!(!dir.path().join("state/ext/acme.board/1.0.0.replaced").exists());
        // Another version: the old one's files go.
        let src = dir.path().join("src-acme.board/harnix-ext.toml");
        let manifest = std::fs::read_to_string(&src).unwrap().replace("1.0.0", "1.1.0");
        std::fs::write(&src, manifest).unwrap();
        let next = dir.path().join("next.hxext");
        harnix_pkg::package::zip_dir(&dir.path().join("src-acme.board"), &next).unwrap();
        let moved = call("packages.installFile", json!({"path": next, "replace": true})).await.unwrap();
        assert_eq!(moved["version"], "1.1.0");
        assert!(!dir.path().join("state/ext/acme.board/1.0.0").exists());
        assert_eq!(std::fs::read_to_string(data.join("keep.txt")).unwrap(), "kept");
        let list = call("packages.list", json!({})).await.unwrap();
        let entry = listed(&list, "acme.board").expect("listed");
        assert_eq!((entry["version"].as_str(), entry["enabled"].as_bool()), (Some("1.1.0"), Some(true)), "{entry}");
        kernel.shutdown().await;
    }
}

/// `installFile` without `ask` is still asked: the disclosure comes back, and only the same call
/// with its digest installs.
#[tokio::test]
async fn a_file_is_not_installed_without_consent_to_its_digest() {
    let _one = ONE_AT_A_TIME.lock().await;
    let dir = tempfile::tempdir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    std::env::set_var("HARNIX_STATE_DIR", dir.path().join("state"));
    let app = harnix::App::builder()
        .extensions(harnix::first_party::standard_with(harnix::first_party::packages()));
    let profile = format!("[ext.packages]\ndev = true\nstore = \"file://{}/none/index.json\"\n", dir.path().display());
    let kernel = harnix::testing::Kernel::start_with(app, dir.path(), Some(&profile)).await.expect("starts");
    let device = Subject::device("d");
    let call = |method: &'static str, params: Value| {
        let kernel = &kernel;
        let device = device.clone();
        async move { kernel.call(device, method, params).await }
    };
    let board = package(dir.path(), "acme.board", &[], "");
    let record = dir.path().join("state/ext/acme.board/install.json");
    let asked = call("packages.installFile", json!({"path": board})).await.unwrap();
    assert_eq!(asked["consent"], "required", "{asked}");
    assert!(!record.exists());
    // Consent to something else, or `ask: false`, is no consent.
    let stale = call("packages.installFile", json!({"path": board, "consent": "not-this", "ask": false})).await.unwrap();
    assert_eq!((stale["consent"].as_str(), stale["changed"].as_bool()), (Some("required"), Some(true)), "{stale}");
    let no_ask = call("packages.installFile", json!({"path": board, "ask": false})).await.unwrap();
    assert_eq!(no_ask["consent"], "required", "{no_ask}");
    assert!(!record.exists());
    // A store that cannot be reached does not stop it.
    let digest = asked["digest"].as_str().unwrap();
    call("packages.installFile", json!({"path": board, "consent": digest})).await.unwrap();
    assert!(record.exists());
    kernel.shutdown().await;
}

/// An unsigned package from a file needs `dev`, consent or not.
#[tokio::test]
async fn an_unsigned_file_needs_dev_even_with_consent() {
    let _one = ONE_AT_A_TIME.lock().await;
    let dir = tempfile::tempdir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    std::env::set_var("HARNIX_STATE_DIR", dir.path().join("state"));
    let app = harnix::App::builder()
        .extensions(harnix::first_party::standard_with(harnix::first_party::packages()));
    let kernel = harnix::testing::Kernel::start_with(app, dir.path(), Some("[ext.packages]\ndev = false\n"))
        .await
        .expect("starts");
    let device = Subject::device("d");
    let call = |method: &'static str, params: Value| {
        let kernel = &kernel;
        let device = device.clone();
        async move { kernel.call(device, method, params).await }
    };
    let board = package(dir.path(), "acme.board", &[], "");
    for params in [json!({"path": board}), json!({"path": board, "ask": true}), json!({"path": board, "consent": "any"})] {
        let e = call("packages.installFile", params).await.unwrap_err();
        assert_eq!(e.code, codes::REFUSED);
        assert!(e.message.contains("dev = true"), "{}", e.message);
    }
    assert!(!dir.path().join("state/ext/acme.board").exists());
    kernel.shutdown().await;
}

/// A version the store has withdrawn, in the catalog seen when it was opened, is not installed from a
/// file either; before it was opened, nothing is asked.
#[tokio::test]
async fn a_file_the_store_has_withdrawn_is_not_installed() {
    let _one = ONE_AT_A_TIME.lock().await;
    let dir = tempfile::tempdir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    std::env::set_var("HARNIX_STATE_DIR", dir.path().join("state"));
    let (key, seed) = harnix_pkg::signature::SecretKey::generate().unwrap();
    let _ = seed;
    let mut index = json!({
        "format": harnix_pkg::store::INDEX_FORMAT,
        "expires": "2099-01-01T00:00:00Z",
        "packages": [{
            "id": "acme.board", "publisher": "acme", "min_version": "2.0.0",
            "versions": [{"version": "1.0.0", "harnix_api": 3, "artifacts": {}}]
        }]
    });
    harnix_pkg::store::sign_catalog(&mut index, &key).unwrap();
    std::fs::create_dir_all(dir.path().join("store")).unwrap();
    std::fs::write(dir.path().join("store/index.json"), index.to_string()).unwrap();
    let app = harnix::App::builder()
        .extensions(harnix::first_party::standard_with(harnix::first_party::packages().store_keys([key.public().hex()])));
    let profile = format!("[ext.packages]\ndev = true\nstore = \"file://{}/store/index.json\"\n", dir.path().display());
    let kernel = harnix::testing::Kernel::start_with(app, dir.path(), Some(&profile)).await.expect("starts");
    let device = Subject::device("d");
    let call = |method: &'static str, params: Value| {
        let kernel = &kernel;
        let device = device.clone();
        async move { kernel.call(device, method, params).await }
    };
    let board = package(dir.path(), "acme.board", &[], "");
    // Installing from a file asks the store nothing: with no catalog seen, the one the store has
    // (which withdraws this version) is not read, and the file goes in.
    let unchecked = install_file(&call, &board).await.unwrap();
    assert_eq!(unchecked["id"], "acme.board");
    call("packages.uninstall", json!({"id": "acme.board"})).await.unwrap();
    // Once the user has opened the store, what it showed is what a file is held to.
    call("packages.catalog", json!({})).await.unwrap();
    for params in [json!({"path": board}), json!({"path": board, "replace": true})] {
        let e = call("packages.installFile", params).await.unwrap_err();
        assert_eq!(e.code, codes::REFUSED);
        assert!(e.message.contains("the store supports `acme.board` from 2.0.0 on"), "{}", e.message);
    }
    assert!(!dir.path().join("state/ext/acme.board").exists());
    kernel.shutdown().await;
}

/// The newest catalog believed from a store is kept in the user's state: after a restart, an older
/// copy of the store's catalog is refused.
#[tokio::test]
async fn an_older_catalog_is_refused_after_a_restart() {
    let _one = ONE_AT_A_TIME.lock().await;
    let dir = tempfile::tempdir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    std::env::set_var("HARNIX_STATE_DIR", dir.path().join("state"));
    let (key, _seed) = harnix_pkg::signature::SecretKey::generate().unwrap();
    std::fs::create_dir_all(dir.path().join("store")).unwrap();
    let serve = |sequence: u64| {
        let mut index = json!({
            "format": harnix_pkg::store::INDEX_FORMAT,
            "sequence": sequence,
            "expires": "2099-01-01T00:00:00Z",
            "packages": []
        });
        harnix_pkg::store::sign_catalog(&mut index, &key).unwrap();
        std::fs::write(dir.path().join("store/index.json"), index.to_string()).unwrap();
    };
    let profile = format!("[ext.packages]\nstore = \"file://{}/store/index.json\"\n", dir.path().display());
    let start = || async {
        let app = harnix::App::builder()
            .extensions(harnix::first_party::standard_with(harnix::first_party::packages().store_keys([key.public().hex()])));
        harnix::testing::Kernel::start_with(app, dir.path(), Some(&profile)).await.expect("starts")
    };
    let device = Subject::device("d");

    serve(5);
    let kernel = start().await;
    kernel.call(device.clone(), "packages.catalog", json!({})).await.unwrap();
    kernel.shutdown().await;
    assert!(dir.path().join("state/ext/packages/data/store-sequence.json").exists());

    serve(4);
    let kernel = start().await;
    let e = kernel.call(device.clone(), "packages.catalog", json!({})).await.unwrap_err();
    assert_eq!(e.code, codes::REFUSED);
    assert!(e.message.contains("store catalog older than one already seen"), "{}", e.message);
    // Installing from it is refused the same way.
    let e = kernel.call(device.clone(), "packages.install", json!({"id": "acme.board"})).await.unwrap_err();
    assert!(e.message.contains("older than one already seen"), "{}", e.message);
    serve(6);
    kernel.call(device, "packages.catalog", json!({})).await.unwrap();
    kernel.shutdown().await;
}

/// A publisher nobody trusts, whose signature is true: the installer offers to trust it, nothing is
/// installed or trusted without the person's consent to that disclosure and the tick, what is
/// installed is a store's tier, and revoking the trust switches it off.
#[tokio::test]
async fn a_stranger_whose_signature_is_true_is_installed_only_when_the_person_trusts_him() {
    let _one = ONE_AT_A_TIME.lock().await;
    let dir = tempfile::tempdir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    std::env::set_var("HARNIX_STATE_DIR", dir.path().join("state"));
    let app = harnix::App::builder()
        .extensions(harnix::first_party::standard_with(harnix::first_party::packages()));
    // No `dev`: an unsigned package would be refused, and so is a signed one nobody trusts.
    let kernel = harnix::testing::Kernel::start_with(app, dir.path(), None).await.expect("the process starts");
    let device = Subject::device("d");
    let call = |method: &'static str, params: Value| {
        let kernel = &kernel;
        let device = device.clone();
        async move { kernel.call(device, method, params).await }
    };

    let plain = package(dir.path(), "acme.stranger", &[], "");
    let (secret, _) = harnix_pkg::signature::SecretKey::generate().unwrap();
    let signed = dir.path().join("acme.stranger.signed.hxext");
    harnix_pkg::publish::sign(&plain, &secret, &signed).unwrap();
    let key = secret.public().hex();
    let record = dir.path().join("state/ext/acme.stranger/install.json");
    let trust = |list: &Value| list["publishers"].as_array().unwrap().clone();

    // Disclosed with the offer, as the package would be once trusted: a store's tier. Nothing is
    // installed, nothing trusted.
    let asked = call("packages.installFile", json!({"path": signed})).await.unwrap();
    assert_eq!(asked["consent"], "required", "{asked}");
    assert_eq!(asked["disclosure"]["trust"], "store");
    assert_eq!(asked["disclosure"]["trust_offer"], json!({"publisher": "acme", "key": key}));
    let digest = asked["digest"].as_str().unwrap().to_string();
    assert!(!record.exists());
    assert!(trust(&call("packages.trustedPublishers", json!({})).await.unwrap()).is_empty());

    // Consent to the digest without the tick: refused, and nothing trusted.
    let e = call("packages.installFile", json!({"path": signed, "consent": digest})).await.unwrap_err();
    assert_eq!(e.code, codes::REFUSED);
    assert!(e.message.contains("trust_publisher") && e.message.contains(&key), "{}", e.message);
    assert!(!record.exists());
    assert!(trust(&call("packages.trustedPublishers", json!({})).await.unwrap()).is_empty());
    // The tick without consent to this digest is disclosed afresh, not installed.
    let again = call("packages.installFile", json!({"path": signed, "consent": "not-this", "trust_publisher": true})).await.unwrap();
    assert_eq!((again["consent"].as_str(), again["changed"].as_bool()), (Some("required"), Some(true)));
    assert!(!record.exists());
    assert!(trust(&call("packages.trustedPublishers", json!({})).await.unwrap()).is_empty());
    // A stranger's file with nothing wrong with its signature but a changed file is not offered.
    let unsigned = call("packages.installFile", json!({"path": plain})).await.unwrap_err();
    assert_eq!(unsigned.code, codes::REFUSED, "an unsigned file needs dev");

    // Both: installed at a store's tier, and trusted.
    let installed = call("packages.installFile", json!({"path": signed, "consent": digest, "trust_publisher": true})).await.unwrap();
    assert_eq!((installed["id"].as_str(), installed["trust"].as_str()), (Some("acme.stranger"), Some("store")), "{installed}");
    let trusted = trust(&call("packages.trustedPublishers", json!({})).await.unwrap());
    assert_eq!(trusted.len(), 1);
    assert_eq!((trusted[0]["publisher"].as_str(), trusted[0]["key"].as_str()), (Some("acme"), Some(key.as_str())));
    assert_eq!(trusted[0]["packages"], json!(["acme.stranger"]));
    assert!(dir.path().join("state/ext/packages/data/user-trust.json").exists());
    let list = call("packages.list", json!({})).await.unwrap();
    assert_eq!(listed(&list, "acme.stranger").unwrap()["registered"], true);

    // Revoked: the packages installed on that trust are switched off, with why.
    let e = call("packages.untrustPublisher", json!({"publisher": "acme", "key": "00".repeat(32)})).await.unwrap_err();
    assert_eq!(e.code, codes::INVALID_PARAMS, "a key the person never trusted");
    let revoked = call("packages.untrustPublisher", json!({"publisher": "acme", "key": key})).await.unwrap();
    assert_eq!(revoked["switched_off"], json!(["acme.stranger"]));
    assert!(trust(&call("packages.trustedPublishers", json!({})).await.unwrap()).is_empty());
    let list = call("packages.list", json!({})).await.unwrap();
    let entry = listed(&list, "acme.stranger").unwrap();
    assert_eq!((entry["enabled"].as_bool(), entry["registered"].as_bool()), (Some(false), Some(false)), "{entry}");
    // It does not start again on the strength of what was revoked.
    let e = call("packages.enable", json!({"id": "acme.stranger"})).await.unwrap_err();
    assert!(e.message.contains("not one the profile trusts"), "{}", e.message);
    kernel.shutdown().await;
}

/// A store that is not there answers `packages.catalog` with `unavailable`, not an error: the
/// interface says the store is coming rather than showing a network failure.
#[tokio::test]
async fn a_store_that_is_not_there_is_an_answer_and_not_a_failure() {
    let _one = ONE_AT_A_TIME.lock().await;
    let dir = tempfile::tempdir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    std::env::set_var("HARNIX_STATE_DIR", dir.path().join("state"));
    let app = harnix::App::builder()
        .extensions(harnix::first_party::standard_with(harnix::first_party::packages()));
    // Nothing listens on port 1.
    let profile = "[ext.packages]\nstore = \"https://127.0.0.1:1/index.json\"\n";
    let kernel = harnix::testing::Kernel::start_with(app, dir.path(), Some(profile)).await.expect("the process starts");
    let catalog = kernel.call(Subject::device("d"), "packages.catalog", json!({})).await.unwrap();
    assert_eq!(catalog["unavailable"], true, "{catalog}");
    assert_eq!(catalog["store"], "https://127.0.0.1:1/index.json");
    assert_eq!(catalog["packages"], json!([]));
    assert!(catalog["reason"].as_str().unwrap().contains("the store did not answer"), "{catalog}");
    kernel.shutdown().await;
}

#[test]
fn the_carriers_prompt_gate_is_the_main_instances_and_a_gate_with_no_package_up_lets_words_by() {
    use harnix::ext::{ErasedExtension, ExtId};
    use harnix::engine::{Delivery, PromptDecision, PromptFacts};
    let descriptor = harnix::first_party::packages().register(&ExtId::native("packages").unwrap(), &Value::Null).unwrap();
    let gates = descriptor.engine().expect("packages gives the main instance an engine contribution").prompt_gates();
    assert_eq!(gates.len(), 1, "the carrier's prompt gate is registered on the main engine");
    let said = PromptFacts::new("s1", "t1", "hello", Delivery::Turn);
    let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
    assert_eq!(runtime.block_on(gates[0].inspect(&said)), PromptDecision::Proceed, "no package asked: the words go by");
    assert!(descriptor.engine_everywhere().is_some_and(|e| e.prompt_gates().is_empty()), "gates are the main instance's only");
}
