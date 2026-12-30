//! The methods, each a function of the extension's state and its params.

use std::collections::BTreeMap;
use std::path::PathBuf;

use harnix_ext::{Call, Rpc, RpcError};
use harnix_host_api::StopReason;
use serde_json::{json, Value};

use crate::records::{self, internal, read_one, refuse_installed, write_one, STAGING};
use crate::{changed, id_param, lock, snapshot, starting, State};

/// Every method, and what it does.
pub(crate) const METHODS: &[(&str, &str)] = &[
    ("list", "every installed package, what its carrier says of it, and every extension registered while the process runs"),
    ("enable", "switch a package on and start it"),
    ("disable", "stop a package and switch it off"),
    ("installFile", "install a local .hxp: a signed one, or under dev an unsigned one, never a version the store has withdrawn; disclosed first and installed on consent to that digest; under dev `replace` puts it over the installed one of its id, unasked"),
    ("uninstall", "stop a package, take back what it put in place, delete its directory"),
    ("trustedPublishers", "the publishers the person trusted from the installer (a store's tier, revocable), and the packages installed on that trust"),
    ("untrustPublisher", "stop trusting a publisher the person trusted from the installer: its packages installed on that trust are switched off"),
    ("catalog", "what the store offers this Harnix, and what of it is installed"),
    ("install", "install from the store: disclosed first, installed on consent to that digest"),
    ("update", "move a package to another of the store's versions, keeping its data"),
    ("clearData", "delete what a package keeps, restarting it from nothing if it runs"),
];

/// Answer `name`. A method that may have changed the list pushes it.
pub(crate) async fn answer(name: &'static str, call: Call, params: Value) -> Rpc<Value> {
    let state = call.state::<State>()?;
    let id = params.get("id").and_then(Value::as_str).map(str::to_string);
    let answer = match name {
        "list" => return Ok(snapshot::snapshot(&state, true).await),
        "catalog" => return catalog(&state).await,
        "enable" => switch(&state, params, true).await,
        "disable" => switch(&state, params, false).await,
        "installFile" => install_file(&state, params).await,
        "uninstall" => uninstall(&state, params).await,
        "install" => from_store(&state, params, false).await,
        "update" => from_store(&state, params, true).await,
        "clearData" => clear(&state, params).await,
        "trustedPublishers" => return Ok(trusted_publishers(&state)),
        "untrustPublisher" => untrust(&state, params).await,
        other => Err(RpcError::not_found(format!("`packages.{other}` is not a method"))),
    };
    changed(&state, id.as_deref()).await;
    answer
}

/// `packages.installFile {path, replace?, ask?, consent?}`. The way `install` goes: the first call
/// answers the disclosure and its digest and installs nothing, the same call with
/// `consent: <digest>` installs exactly that file, or is disclosed afresh if it changed since
/// (`ask` only says so on the first call). Only `replace`, the developer's reinstall under `dev`,
/// installs at once. A version the store has withdrawn is not installed from a file either.
async fn install_file(state: &State, params: Value) -> Rpc<Value> {
    let path = params
        .get("path")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .ok_or_else(|| RpcError::invalid_params("missing path"))?;
    let replace = params.get("replace").and_then(Value::as_bool) == Some(true);
    let consent = params.get("consent").and_then(Value::as_str);
    let trust_publisher = params.get("trust_publisher").and_then(Value::as_bool) == Some(true);
    // Asked unless it is the developer's reinstall: the server holds the consent, not the page.
    let ask = !replace;
    if replace && (consent.is_some() || params.get("ask").and_then(Value::as_bool) == Some(true)) {
        return Err(RpcError::invalid_params("`replace` is not asked: it is the developer's reinstall"));
    }
    if replace && !state.dev {
        return Err(RpcError::refused(
            "`replace` puts a package over the installed one of its id, and needs \
             `[ext.packages] dev = true`: that is for developing a package; a release moves with \
             `packages.update`",
        ));
    }
    let _serial = state.serial.lock().await;
    // Read once: verifying, digesting and unpacking all work on this copy, not on a path that
    // someone else can swap in between.
    let (staging, path) = stage_file(&state.dir, &path)?;
    let outcome = install_staged(state, path, replace, ask, consent, trust_publisher).await;
    let _ = std::fs::remove_dir_all(&staging);
    outcome
}

/// A private copy of the package file at `from`, made in one read: the staging directory and the copy.
fn stage_file(state_dir: &std::path::Path, from: &std::path::Path) -> Result<(PathBuf, PathBuf), RpcError> {
    let bytes = std::fs::read(from).map_err(|e| RpcError::refused(format!("{}: {e}", from.display())))?;
    let staging = state_dir.join(STAGING).join(uuid::Uuid::new_v4().simple().to_string());
    std::fs::create_dir_all(&staging).map_err(|e| internal(format!("{}: {e}", staging.display())))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o700));
    }
    let name = from.file_name().and_then(|n| n.to_str()).unwrap_or("package.hxp");
    let copy = staging.join(name);
    if let Err(e) = std::fs::write(&copy, bytes) {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(internal(format!("{}: {e}", copy.display())));
    }
    Ok((staging, copy))
}

/// A product's pinned files use the same admission as interactive installs. A receipt
/// outside the app survives uninstall, so a restart cannot silently reinstall it.
pub(crate) async fn preinstall(state: &State, file: &std::path::Path, digest: &str) -> Rpc<()> {
    if !file.is_absolute() || digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(RpcError::invalid_params("preinstall requires an absolute path and sha256"));
    }
    let receipt = state.cx.data_dir().join(format!("preinstalled-{digest}"));
    if receipt.exists() { return Ok(()); }
    let _serial = state.serial.lock().await;
    let (staging, path) = stage_file(&state.dir, file)?;
    let outcome = async {
        if harnix_pkg::signature::sha256(&std::fs::read(&path).map_err(internal)?) != digest {
            return Err(RpcError::refused("preinstall digest mismatch"));
        }
        let disclosed = state.admission().disclose(&path, None, &state.carrier.fingerprint())?;
        if disclosed.offer.is_some() || !disclosed.trust.signed() {
            return Err(RpcError::refused("preinstall requires a trusted signature"));
        }
        if !state.package_dir(&disclosed.id).exists() {
            refuse_withdrawn(state, &disclosed.id, &disclosed.version)?;
            starting::install(state, &path, &disclosed, "preinstall").await?;
        }
        std::fs::create_dir_all(state.cx.data_dir()).map_err(internal)?;
        std::fs::write(receipt, disclosed.id).map_err(internal)
    }.await;
    let _ = std::fs::remove_dir_all(staging);
    outcome
}

async fn install_staged(
    state: &State,
    path: PathBuf,
    replace: bool,
    ask: bool,
    consent: Option<&str>,
    trust_publisher: bool,
) -> Rpc<Value> {
    let fingerprint = state.carrier.fingerprint();
    let disclosed = state.admission().disclose(&path, None, &fingerprint)?;
    if !disclosed.trust.signed() && !state.dev {
        return Err(RpcError::refused(
            "the package is unsigned, and installing an unsigned package from a file needs \
             `[ext.packages] dev = true`: that is for developing a package, not for installing one",
        ));
    }
    refuse_withdrawn(state, &disclosed.id, &disclosed.version)?;
    if replace {
        if let Ok(record) = read_one(&state.dir, &disclosed.id) {
            // The update's way: the data and the record's consent stay, the version is swapped.
            let package_dir = state.package_dir(&record.id);
            let disclosed = state
                .admission()
                .disclose(&path, Some((record.version.as_str(), package_dir.as_path())), &fingerprint)?;
            return starting::update(state, &record, &path, &disclosed, true).await;
        }
    }
    refuse_installed(&state.dir, &disclosed.id)?;
    // A publisher nobody else vouches for: the person may trust it, here, with the consent to the
    // disclosure — the disclosure is of the package as it would be then (a store's tier). Nothing
    // is installed, and nothing is trusted, without both.
    if let Some(offer) = &disclosed.offer {
        if !ask {
            return Err(RpcError::refused(format!(
                "the publisher `{}` is not trusted here, and `replace` is not asked: trust it by installing the file",
                offer.publisher
            )));
        }
        if consent == Some(disclosed.digest.as_str()) {
            if !trust_publisher {
                return Err(RpcError::refused(format!(
                    "`{}` is signed by the publisher `{}` (key {}), whom nobody here trusts: it is installed only if you trust \
                     that publisher (`trust_publisher`)",
                    disclosed.id,
                    offer.publisher,
                    offer.key.hex()
                )));
            }
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
            let added = state.user_trust.add(&offer.publisher, &offer.key, now).map_err(internal)?;
            let installed = starting::install(state, &path, &disclosed, "file").await;
            if installed.is_err() && added {
                // The trust was for this package: one that did not install leaves none behind.
                let _ = state.user_trust.remove(&offer.publisher, &offer.key.hex());
            }
            return installed;
        }
    }
    let needs_consent = disclosed.needs_consent || disclosed.offer.is_some();
    if ask && needs_consent && consent != Some(disclosed.digest.as_str()) {
        // Disclosed, and nothing done: the same call with the digest goes ahead.
        return Ok(json!({
            "id": disclosed.id,
            "version": disclosed.version,
            "consent": "required",
            "digest": disclosed.digest,
            "disclosure": disclosed.disclosure,
            // A digest that was passed and is not this one was consent to something else.
            "changed": consent.is_some(),
        }));
    }
    starting::install(state, &path, &disclosed, "file").await
}

/// Whether the store could not be reached or has nothing at its address — as against one that
/// answered and whose catalog did not check out (a signature that does not verify, one that has
/// expired), which is the person's to be told.
fn store_not_there(message: &str) -> bool {
    message.contains("the store did not answer") || message.contains("the store answered")
}

/// `packages.trustedPublishers`: `{publishers: [{publisher, key, at_ms, packages: [id…]}]}` — the
/// packages are those installed on that trust.
fn trusted_publishers(state: &State) -> Value {
    let (records, _) = records::read_all(&state.dir);
    let publishers: Vec<Value> = state
        .user_trust
        .list()
        .into_iter()
        .map(|e| {
            let packages: Vec<&str> = records
                .iter()
                .filter(|r| r.via_user() && r.id.split('.').next() == Some(e.publisher.as_str()))
                .map(|r| r.id.as_str())
                .collect();
            json!({"publisher": e.publisher, "key": e.key, "at_ms": e.at_ms, "packages": packages})
        })
        .collect();
    json!({"publishers": publishers})
}

/// `packages.untrustPublisher {publisher, key}`: the person's trust revoked, and every package
/// installed on it switched off (and stopped) — they would not start again anyway.
async fn untrust(state: &State, params: Value) -> Rpc<Value> {
    let field = |name: &str| {
        params
            .get(name)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| RpcError::invalid_params(format!("missing {name}")))
    };
    let (publisher, key) = (field("publisher")?, field("key")?);
    let _serial = state.serial.lock().await;
    if !state.user_trust.remove(&publisher, &key).map_err(internal)? {
        return Err(RpcError::invalid_params(format!("the publisher `{publisher}` with that key is not one you trusted")));
    }
    let (records, _) = records::read_all(&state.dir);
    let mut switched_off = Vec::new();
    for mut record in records {
        if !record.via_user() || record.id.split('.').next() != Some(publisher.as_str()) {
            continue;
        }
        // Still trusted another way (the same publisher's other key, the profile's): it stays.
        if state.admission().admit_root(&state.package_dir(&record.id).join(&record.version), &harnix_pkg::acquire::manifest_in(&state.package_dir(&record.id).join(&record.version))?).is_ok() {
            continue;
        }
        if let Ok(ext) = harnix_ext::ExtId::package(&record.id) {
            state.stop_package(&ext, StopReason::Disabled).await;
        }
        record.enabled = false;
        record.reason = Some(format!("its publisher `{publisher}` is no longer trusted"));
        write_one(&state.dir, &record)?;
        lock(&state.failed).remove(&record.id);
        switched_off.push(record.id);
    }
    Ok(json!({"publisher": publisher, "key": key, "switched_off": switched_off}))
}

/// Refuse a version the store has withdrawn (revoked, or older than its `min_version`), as far as
/// the catalog seen when the store was last opened says. Installing a file sends no request of
/// its own: the store is the one default address, used when the user opens it.
fn refuse_withdrawn(state: &State, id: &str, version: &str) -> Result<(), RpcError> {
    let seen = lock(&state.store_seen).clone();
    let Some(seen) = seen else {
        tracing::debug!(package = %id, "no store catalog seen: revocations are not checked for a file");
        return Ok(());
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let live = seen["expires"].as_str().and_then(|e| harnix_pkg::store::parse_utc(e).ok()).is_some_and(|at| at > now);
    if !live {
        tracing::debug!(package = %id, "the store catalog seen has expired: revocations are not checked for a file");
        return Ok(());
    }
    let Some(package) = seen["packages"].as_array().into_iter().flatten().find(|p| p["id"].as_str() == Some(id)) else {
        return Ok(());
    };
    let listed = package["versions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|v| v["version"].as_str() == Some(version))
        .and_then(|v| v["revoked"].as_str());
    let below = package["min_version"].as_str().is_some_and(|min| {
        harnix_pkg::store::compare_versions(version, min) == std::cmp::Ordering::Less
    });
    match listed {
        Some(why) => Err(RpcError::refused(format!("`{id}` {version} is withdrawn: {why}"))),
        None if below => Err(RpcError::refused(format!(
            "`{id}` {version} is withdrawn: the store supports `{id}` from {} on",
            package["min_version"].as_str().unwrap_or_default()
        ))),
        None => Ok(()),
    }
}

/// `packages.catalog`.
async fn catalog(state: &State) -> Rpc<Value> {
    let (installed, _) = records::read_all(&state.dir);
    let versions: BTreeMap<String, String> = installed.iter().map(|r| (r.id.clone(), r.version.clone())).collect();
    let catalog = harnix_pkg::acquire::catalog(
        state.store.as_deref(),
        &state.admission.keys,
        Some(&state.store_sequence()),
        &state.carrier.fingerprint(),
        &versions,
    )
    .await;
    let catalog = match catalog {
        Ok(catalog) => catalog,
        // A store that is not there (not set up yet, no network) is not a failure to show as one:
        // the answer says so, and the interface says the store is coming.
        Err(e) if store_not_there(&e.message) => {
            return Ok(json!({
                "unavailable": true,
                "reason": e.message,
                "store": state.store.as_deref().unwrap_or(harnix_pkg::store::DEFAULT_STORE),
                "packages": [],
            }))
        }
        Err(e) => return Err(e),
    };
    // Kept for as long as it is believed: what a file is checked against, without asking again.
    *lock(&state.store_seen) = Some(catalog.clone());
    // What the store says of a version installed here stays with its record: the list shows it
    // without asking the store.
    let _serial = state.serial.lock().await;
    for package in catalog["packages"].as_array().into_iter().flatten() {
        let (Some(id), Some(version)) = (package["id"].as_str(), package["installed"].as_str()) else {
            continue;
        };
        let revoked = package["installed_revoked"].as_str().map(str::to_string);
        match read_one(&state.dir, id) {
            Ok(mut record) if record.version == version && record.revoked != revoked => {
                if let Some(why) = &revoked {
                    tracing::warn!(package = %id, %version, reason = %why, "the store has withdrawn an installed version");
                }
                record.revoked = revoked;
                write_one(&state.dir, &record)?;
            }
            _ => {}
        }
    }
    Ok(catalog)
}

/// `packages.install` and, `updating`, `packages.update`.
async fn from_store(state: &State, params: Value, updating: bool) -> Rpc<Value> {
    let id = id_param(&params)?;
    if !records::is_package_id(&id) {
        return Err(RpcError::invalid_params(format!("`{id}` is not a package id")));
    }
    let version = params.get("version").and_then(Value::as_str);
    let consent = params.get("consent").and_then(Value::as_str);
    let allow_downgrade = params.get("allow_downgrade").and_then(Value::as_bool) == Some(true);
    let _serial = state.serial.lock().await;
    let installed = read_one(&state.dir, &id).ok();
    match (&installed, updating) {
        (Some(record), false) => {
            return Err(RpcError::refused(format!(
                "`{id}` {} is installed already; `packages.update` moves it to another version",
                record.version
            )))
        }
        (None, true) => return Err(RpcError::invalid_params(format!("no package `{id}` is installed"))),
        _ => {}
    }
    if installed.is_none() && state.package_dir(&id).exists() {
        refuse_installed(&state.dir, &id)?;
    }
    let staging = state.dir.join(STAGING).join(uuid::Uuid::new_v4().simple().to_string());
    let fingerprint = state.carrier.fingerprint();
    let outcome = async {
        let package = harnix_pkg::acquire::fetch(
            state.store.as_deref(),
            &state.admission.keys,
            Some(&state.store_sequence()),
            &id,
            version,
            &fingerprint,
            &staging,
        )
        .await?;
        let package_dir = state.package_dir(&id);
        let disclosed = state.admission().disclose(
            &package,
            installed.as_ref().map(|r| (r.version.as_str(), package_dir.as_path())),
            &fingerprint,
        )?;
        if disclosed.id != id {
            return Err(RpcError::refused(format!("the store's package for `{id}` is the package `{}`", disclosed.id)));
        }
        if let Some(record) = &installed {
            // Without a version asked for, an update goes forward or nowhere.
            let behind = version.is_none() && disclosed.downgrade;
            if record.version == disclosed.version || behind {
                return Ok(json!({"id": id, "version": record.version, "latest": disclosed.version, "up_to_date": true}));
            }
            // Back to an older version only when that is what was asked for: whoever serves the
            // store cannot make an update one.
            if disclosed.downgrade && !allow_downgrade {
                return Err(RpcError::refused(format!(
                    "`{id}` {} is older than the installed {}: going back to it is asked for with \
                     `allow_downgrade: true`",
                    disclosed.version, record.version
                )));
            }
        }
        let consented = consent == Some(disclosed.digest.as_str());
        if disclosed.needs_consent && !consented {
            // Disclosed, and nothing done: the same call with the digest goes ahead.
            return Ok(json!({
                "id": id,
                "version": disclosed.version,
                "consent": "required",
                "digest": disclosed.digest,
                "disclosure": disclosed.disclosure,
                // A digest that was passed and is not this one was consent to something else.
                "changed": consent.is_some(),
            }));
        }
        match &installed {
            None => starting::install(state, &package, &disclosed, "store").await,
            Some(record) => starting::update(state, record, &package, &disclosed, false).await,
        }
    }
    .await;
    let _ = std::fs::remove_dir_all(&staging);
    outcome
}

/// `packages.enable` and, not `enabled`, `packages.disable`.
async fn switch(state: &State, params: Value, enabled: bool) -> Rpc<Value> {
    let id = id_param(&params)?;
    let _serial = state.serial.lock().await;
    let mut record = read_one(&state.dir, &id)?;
    record.enabled = enabled;
    write_one(&state.dir, &record)?;
    let ext = harnix_ext::ExtId::package(&id).map_err(|e| RpcError::invalid_params(e.to_string()))?;
    let mut started = Value::Null;
    if enabled {
        // One set aside, or whose start failed, starts again from nothing: what was running of it
        // goes first, or its carrier would answer with it as it is.
        if matches!(state.carrier.status(&ext).await["state"].as_str(), Some("faulted" | "failed")) {
            state.stop_package(&ext, StopReason::Disabled).await;
        }
        match starting::start(state, &record).await {
            Ok(summary) => started = summary,
            Err(e) => {
                // What was asked for did not happen: it stays as it was.
                record.enabled = false;
                write_one(&state.dir, &record)?;
                return Err(e);
            }
        }
    } else {
        state.stop_package(&ext, StopReason::Disabled).await;
        lock(&state.failed).remove(&id);
    }
    let registered = state.host.registrar().registered().iter().any(|s| s.id() == id);
    Ok(json!({
        "id": id,
        "enabled": enabled,
        "registered": registered,
        "runtime": crate::status(state, &ext).await,
        "started": started,
    }))
}

/// `packages.clearData {id}`.
async fn clear(state: &State, params: Value) -> Rpc<Value> {
    let id = id_param(&params)?;
    let _serial = state.serial.lock().await;
    let record = read_one(&state.dir, &id)?;
    let ext = harnix_ext::ExtId::package(&id).map_err(|e| RpcError::invalid_params(e.to_string()))?;
    let run_dir = state.run_dir(&id);
    let status = state.carrier.status(&ext).await;
    // What the list said it keeps, counted the same way.
    let before = snapshot::kept_bytes(&status, &run_dir);
    // Stopped around it: a backend's memory, or a store it has open, would outlive the files
    // otherwise.
    let running = record.enabled && status["state"] != json!("stopped");
    if running {
        state.stop_package(&ext, StopReason::Disabled).await;
    }
    let cleared = records::clear_data(&run_dir).and_then(|_| super::inbox::clear(state, &id));
    let mut started = Value::Null;
    if running {
        started = match starting::start(state, &record).await {
            Ok(summary) => summary,
            // Cleared, and not running: said, and the list says why.
            Err(e) => json!({"error": e.message}),
        };
    }
    cleared.map_err(|e| internal(format!("{}: {e}", run_dir.display())))?;
    let after = snapshot::kept_bytes(&state.carrier.status(&ext).await, &run_dir);
    tracing::info!(package = %id, bytes = ?before, "package data cleared");
    Ok(json!({"id": id, "cleared_bytes": before, "data_bytes": after, "restarted": running, "started": started}))
}

/// `packages.uninstall {id}`.
async fn uninstall(state: &State, params: Value) -> Rpc<Value> {
    let id = id_param(&params)?;
    let _serial = state.serial.lock().await;
    let record = read_one(&state.dir, &id)?;
    let ext = harnix_ext::ExtId::package(&id).map_err(|e| RpcError::invalid_params(e.to_string()))?;
    state.stop_package(&ext, StopReason::Uninstalled).await;
    let removed = state.carrier.unplace(&state.cx, &starting::recorded(state, &record)?).await?;
    let package_dir = state.package_dir(&id);
    std::fs::remove_dir_all(&package_dir).map_err(|e| internal(format!("{}: {e}", package_dir.display())))?;
    lock(&state.failed).remove(&id);
    tracing::info!(package = %id, "package uninstalled");
    Ok(json!({"id": id, "uninstalled": true, "removed": removed}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_store_that_is_not_there_is_told_apart_from_a_catalog_that_does_not_check_out() {
        for gone in [
            "the store did not answer (https://store.harnix.dev/index.json): error sending request",
            "the store answered 404 Not Found for https://store.harnix.dev/index.json",
        ] {
            assert!(store_not_there(gone), "{gone}");
        }
        for checked in ["the catalog's signature does not verify", "the catalog expired at 2026-01-01T00:00:00Z", "`acme.x` is withdrawn: revoked"] {
            assert!(!store_not_there(checked), "{checked}");
        }
    }

    #[test]
    fn a_package_file_is_copied_once_and_the_copy_is_what_is_used() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("a.hxp");
        std::fs::write(&source, b"verified").unwrap();
        let (staging, copy) = stage_file(&dir.path().join("state"), &source).unwrap();
        // The source is swapped after the copy: the copy is the file that was read.
        std::fs::write(&source, b"swapped").unwrap();
        assert_eq!(std::fs::read(&copy).unwrap(), b"verified");
        assert!(copy.starts_with(dir.path().join("state").join(STAGING)));
        assert!(copy.starts_with(&staging));
        assert!(stage_file(&dir.path().join("state"), &dir.path().join("none")).is_err());
    }
}
