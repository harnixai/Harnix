//! The inbox belongs to this host profile. Devices see the shared list, guests
//! only their own rows. The topic is an invalidation, never a copy of the list.
use super::{
    lock,
    records::{internal, is_package_id, read_all, read_one},
    starting, State,
};
use harnix_ext::{Call, Rpc, RpcError};
use harnix_pkg::acquire::manifest_in;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    sync::Mutex,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

pub const CHANGED: &str = "inbox.changed";
pub type Rate = Mutex<BTreeMap<String, (Instant, u32)>>;
const FILE: &str = "inbox.json";
const ACTIVE: usize = 100;
const MAX_KEYS: usize = 4096;
type Rows = BTreeMap<String, Entry>;

#[derive(Serialize, Deserialize)]
struct Entry {
    revision: u64,
    // Terminal keys survive reconnect and restart without keeping business data.
    item: Option<Value>,
}
fn deny(message: &str) -> RpcError {
    RpcError::refused(message)
}
fn text<'a>(p: &'a Value, k: &str, max: usize) -> Rpc<&'a str> {
    p[k].as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= max && !s.chars().any(char::is_control))
        .ok_or_else(|| RpcError::invalid_params(format!("invalid {k}")))
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn expired(v: &Value) -> bool {
    v["expires_at"].as_u64().is_some_and(|t| t <= now())
}
fn key(p: &Value) -> Rpc<String> {
    let id = text(p, "id", 128)?;
    if !p["project_root"].is_null() {
        text(p, "project_root", 2048)?;
    }
    Ok(json!([p["project_root"], id]).to_string())
}
fn load(s: &State, owner: &str) -> Rpc<Rows> {
    match fs::read(s.package_dir(owner).join(FILE)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(internal),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Rows::new()),
        Err(e) => Err(internal(e)),
    }
}
pub fn clear(s: &State, owner: &str) -> std::io::Result<()> {
    match fs::remove_file(s.package_dir(owner).join(FILE)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
fn save(s: &State, owner: &str, rows: &Rows) -> Rpc<()> {
    let path = s.package_dir(owner).join(FILE);
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_vec(rows).map_err(internal)?).map_err(internal)?;
    fs::rename(tmp, path).map_err(internal)
}
pub async fn notify(s: &State) {
    let _ =
        s.cx.topics()
            .publish(
                CHANGED,
                json!({}),
                &json!({"nonce":uuid::Uuid::new_v4().to_string()}),
            )
            .await;
}

fn active(s: &State, owner: &str) -> Rpc<harnix_pkg::manifest::Manifest> {
    if !is_package_id(owner) {
        return Err(deny("app required"));
    }
    let r = read_one(&s.dir, owner)?;
    if !r.enabled || r.revoked.is_some() || lock(&s.failed).contains_key(owner) {
        return Err(deny("inactive app"));
    }
    let root = s.package_dir(owner).join(r.version);
    if r.digest.as_deref() != Some(starting::manifest_digest(&root)?.as_str()) {
        return Err(deny("app changed"));
    }
    manifest_in(&root)
}
fn target(m: &harnix_pkg::manifest::Manifest, p: &Value) -> bool {
    m.capabilities
        .calls
        .iter()
        .any(|name| name == "packages.inbox.upsert")
        && m.surfaces.iter().any(|d| {
            d.point == "space"
                && d.page.is_some()
                && d.center.as_deref() != Some("chat")
                && d.space.as_deref().is_some_and(|id| p["space"] == id)
        })
}

#[derive(PartialEq)]
enum Visibility {
    Visible,
    Hidden,
    Ended,
}
use Visibility::*;

async fn visibility(s: &State, owner: &str, p: &Value) -> Visibility {
    if expired(p) {
        return Ended;
    }
    if let Some(root) = p["project_root"].as_str() {
        if std::path::Path::new(root).canonicalize().ok().as_deref()
            != Some(std::path::Path::new(root))
        {
            return Hidden;
        }
        let status =
            s.cx.call(
                "harnix-app.projects.status",
                json!({"instance":"main","project_root":root}),
            )
            .await;
        if !status.is_ok_and(|v| v["trust"] == "trusted") {
            return Hidden;
        }
    }
    if let Some(run) = p["run"].as_str() {
        let binding = s.cx.call("flow.inboxBinding", json!({"run":run})).await;
        if matches!(binding, Ok(Value::Null)) {
            return Ended;
        }
        if !binding.is_ok_and(|v| v["owner"] == owner && v["project_root"] == p["project_root"]) {
            return Hidden;
        }
    }
    Visible
}

fn update(rows: &mut Rows, p: &Value, upsert: bool) -> Rpc<bool> {
    let key = key(p)?;
    let revision = p["revision"]
        .as_u64()
        .filter(|r| (1..=9_007_199_254_740_991).contains(r))
        .ok_or_else(|| deny("invalid revision"))?;
    for row in rows.values_mut() {
        if row.item.as_ref().is_some_and(expired) {
            row.item = None
        }
    }
    if let Some(old) = rows.get(&key) {
        if old.revision >= revision || old.item.is_none() {
            return Ok(false);
        }
        if upsert && old.item.as_ref().is_some_and(|v| v["run"] != p["run"]) {
            return Err(deny("run binding cannot change"));
        }
    } else if rows.len() >= MAX_KEYS
        || (upsert && rows.values().filter(|x| x.item.is_some()).count() >= ACTIVE)
    {
        return Err(deny("inbox quota reached"));
    }
    rows.insert(
        key,
        Entry {
            revision,
            item: upsert.then(|| p.clone()),
        },
    );
    Ok(true)
}

pub async fn write(call: Call, p: Value, action: &str) -> Rpc<Value> {
    let s = call.state::<State>()?;
    let owner = call
        .subject()
        .extension_id()
        .ok_or_else(|| deny("app required"))?
        .to_string();
    if !is_package_id(&owner) {
        return Err(deny("app required"));
    }
    let upsert = action == "upsert";
    key(&p)?;
    if upsert {
        text(&p, "title", 240)?;
        text(&p, "space", 200)?;
        if !p["run"].is_null() {
            text(&p, "run", 128)?;
        }
        if !p["location"].is_object()
            || p["location"].to_string().len() > 16384
            || !matches!(p["level"], Value::Null) && p["level"] != "warning" && p["level"] != "info"
            || !p["expires_at"].is_null() && !p["expires_at"].is_u64()
        {
            return Err(deny("invalid inbox item"));
        }
        if visibility(&s, &owner, &p).await != Visible {
            return Err(deny("inactive run, expired item or untrusted project"));
        }
    }
    let applied = {
        // Never wait behind an upgrade that is draining this very guest.
        let _guard = s.serial.try_lock().map_err(|_| deny("installation busy"))?;
        let m = active(&s, &owner)?;
        if upsert && !target(&m, &p) {
            return Err(deny("expected the app's own main space"));
        }
        let clean = json!({
            "token": uuid::Uuid::new_v4().to_string(),
            "owner": owner, "id": p["id"], "revision": p["revision"],
            "space": p["space"], "location": p["location"],
            "title": p["title"], "level": p["level"],
            "project_root": p["project_root"], "run": p["run"], "expires_at": p["expires_at"]
        });
        let mut rows = load(&s, &owner)?;
        if upsert || !rows.contains_key(&key(&p)?) {
            let mut rates = lock(&s.inbox_rate);
            rates.retain(|_, (at, _)| at.elapsed().as_secs() < 60);
            let (_, count) = rates.entry(owner.clone()).or_insert((Instant::now(), 0));
            if *count >= 60 {
                return Err(deny("inbox rate limit"));
            }
            *count += 1;
        }
        let applied = update(&mut rows, &clean, upsert)?;
        if applied {
            save(&s, &owner, &rows)?
        }
        applied
    };
    if applied {
        notify(&s).await;
    }
    Ok(json!({"applied":applied}))
}

pub async fn list(call: Call, p: Value) -> Rpc<Value> {
    let s = call.state::<State>()?;
    let owners = if let Some(id) = call.subject().extension_id() {
        vec![id.to_string()]
    } else if call.device().is_some() {
        if let Some(owner) = p["owner"].as_str() {
            vec![owner.to_string()]
        } else {
            read_all(&s.dir).0.into_iter().map(|r| r.id).collect()
        }
    } else {
        return Err(deny("device or app required"));
    };
    let mut items = Vec::new();
    for owner in owners {
        if !is_package_id(&owner) || !s.package_dir(&owner).join(FILE).is_file() {
            continue;
        }
        let Ok(m) = active(&s, &owner) else { continue };
        let rows = load(&s, &owner)?;
        let mut found = vec![];
        let mut ended = vec![];
        for row in rows.into_values() {
            if let Some(item) = row.item {
                if target(&m, &item) {
                    match visibility(&s, &owner, &item).await {
                        Visible => found.push(item),
                        Ended => ended.push(item),
                        Hidden => (),
                    }
                }
            }
        }
        // Only an explicit end or expiry retires the key. A transient
        // authorization or transport failure merely hides the row.
        if !ended.is_empty() {
            if let Ok(_guard) = s.serial.try_lock() {
                let mut latest = load(&s, &owner)?;
                let mut dirty = false;
                for item in ended {
                    if let Some(row) = latest.get_mut(&key(&item)?) {
                        if row.item.as_ref() == Some(&item) {
                            row.item = None;
                            dirty = true;
                        }
                    }
                }
                if dirty {
                    save(&s, &owner, &latest)?;
                }
            }
        }
        // Revocation, uninstall or resolution may have raced the checks.
        if let Ok(current) = active(&s, &owner) {
            let latest = load(&s, &owner)?;
            for item in found {
                if target(&current, &item)
                    && !expired(&item)
                    && latest.get(&key(&item)?).and_then(|r| r.item.as_ref()) == Some(&item)
                {
                    items.push(item)
                }
            }
        }
    }
    Ok(json!({"items":items}))
}
pub async fn open(call: Call, p: Value) -> Rpc<Value> {
    let s = call.state::<State>()?;
    let owner = text(&p, "owner", 64)?;
    let k = key(&p)?;
    active(&s, owner)?;
    let item = load(&s, owner)?
        .remove(&k)
        .and_then(|r| r.item)
        .ok_or_else(|| deny("item no longer pending"))?;
    if item["revision"] != p["revision"]
        || item["token"] != p["token"]
        || visibility(&s, owner, &item).await != Visible
        || !target(&active(&s, owner)?, &item)
        || load(&s, owner)?.get(&k).and_then(|r| r.item.as_ref()) != Some(&item)
    {
        return Err(deny("stale or unauthorized item"));
    }
    Ok(item)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revisions_and_terminal_keys_are_project_local() {
        let mut rows = Rows::new();
        let mut p = json!({"id":"x","revision":2,"project_root":"/a","run":"r"});
        assert!(update(&mut rows, &p, true).unwrap());
        assert!(!update(&mut rows, &p, true).unwrap());
        p["revision"] = json!(1);
        assert!(!update(&mut rows, &p, false).unwrap());
        p["revision"] = json!(3);
        p["run"] = json!("other");
        assert!(update(&mut rows, &p, true).is_err());
        assert!(update(&mut rows, &p, false).unwrap());
        p["revision"] = json!(4);
        assert!(!update(&mut rows, &p, true).unwrap());
        p["project_root"] = json!("/b");
        assert!(update(&mut rows, &p, true).unwrap());
        p["project_root"] = json!("/c");
        assert!(update(&mut rows, &p, false).unwrap());
        p["revision"] = json!(5);
        assert!(!update(&mut rows, &p, true).unwrap());
    }

    #[test]
    fn quota_blocks_new_items_but_allows_completion_and_expiry() {
        let mut rows = Rows::new();
        let item = |id: usize| json!({"id":id.to_string(),"revision":1});
        for id in 0..ACTIVE {
            assert!(update(&mut rows, &item(id), true).unwrap());
        }
        assert!(update(&mut rows, &item(ACTIVE), true).is_err());
        assert!(update(&mut rows, &json!({"id":"0","revision":2}), false).unwrap());
        assert!(update(&mut rows, &item(ACTIVE), true).unwrap());
        rows.get_mut(&key(&item(1)).unwrap())
            .unwrap()
            .item
            .as_mut()
            .unwrap()["expires_at"] = json!(1);
        assert!(update(&mut rows, &item(ACTIVE + 1), true).unwrap());
        assert!(!update(&mut rows, &json!({"id":"1","revision":2}), true).unwrap());
    }
}
