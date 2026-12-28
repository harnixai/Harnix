//! Grants are scoped to a live installation and project. Neither a transport id nor a
//! project path is authority: every call is checked against the router's subject.
use crate::{
    records::{internal, is_package_id, read_one},
    starting, State,
};
use harnix_ext::{Call, ExtId, Rpc, RpcError};
use harnix_host_api::StopReason;
use harnix_pkg::{acquire::manifest_in, signature::sha256};
use harnix_sidecar::{Launch, Session};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};
use tokio::sync::Mutex;
use uuid::Uuid;

pub struct Manager {
    epochs: Mutex<BTreeMap<String, u64>>,
    grants: Mutex<BTreeMap<String, Grant>>,
    unrestricted: bool,
}
struct Grant {
    owner: String,
    program: String,
    project: PathBuf,
    identity: (u64, u64),
    digest: String,
    unrestricted: bool,
    running: Option<Running>,
}
struct Running {
    handle: String,
    session: Session,
    relay: tokio::task::JoinHandle<()>,
    lost: Arc<AtomicU64>,
}
impl Grant {
    async fn close(&mut self) {
        if let Some(r) = self.running.take() {
            r.relay.abort();
            let _ = r.relay.await;
            r.session.close().await;
        }
    }
}
impl Manager {
    pub fn new(unrestricted: bool) -> Self {
        Self {
            grants: Mutex::default(),
            unrestricted,
            epochs: Mutex::default(),
        }
    }
    pub async fn stop(&self, owner: Option<&str>) {
        let mut grants = self.grants.lock().await;
        let mut closing = tokio::task::JoinSet::new();
        for (_, mut g) in grants.extract_if(.., |_, g| owner.is_none_or(|o| o == g.owner)) {
            closing.spawn(async move { g.close().await });
        }
        while closing.join_next().await.is_some() {}
    }
}
impl State {
    pub async fn stop_package(&self, id: &ExtId, reason: StopReason) {
        *self.sidecars.epochs.lock().await.entry(id.to_string()).or_default() += 1;
        self.sidecars.stop(Some(id.as_str())).await;
        self.carrier.stop(id, reason).await;
    }
}
fn deny(why: &str) -> RpcError {
    RpcError::refused(why)
}
fn arg<'a>(p: &'a Value, key: &str) -> Rpc<&'a str> {
    p[key]
        .as_str()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| RpcError::invalid_params(format!("missing {key}")))
}
fn identity(path: &PathBuf) -> Rpc<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = fs::metadata(path).map_err(internal)?;
        if m.is_dir() && path.canonicalize().map_err(internal)? == *path {
            return Ok((m.dev(), m.ino()));
        }
    }
    Err(deny("invalid project directory"))
}
fn program(state: &State, owner: &str, name: &str, digest: &str) -> Rpc<(PathBuf, bool, bool)> {
    if !is_package_id(owner) {
        return Err(deny("invalid app id"));
    }
    let record = read_one(&state.dir, owner)?;
    if !record.enabled || record.revoked.is_some() {
        return Err(deny("inactive app"));
    }
    let installed = starting::installed(state, &record, None)?;
    let root = installed.pkg_dir();
    let manifest = manifest_in(root)?;
    let sc = manifest
        .sidecars
        .iter()
        .find(|s| s.id == name)
        .ok_or_else(|| deny("unknown sidecar"))?;
    let target = sc.current().ok_or_else(|| deny("unsupported platform"))?;
    let path = root.join(&target.path);
    if target.sha256 != digest
        || path.canonicalize().map_err(internal)?
            != root.canonicalize().map_err(internal)?.join(&target.path)
        || sha256(&fs::read(&path).map_err(internal)?) != digest
    {
        return Err(deny("sidecar changed"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let meta = path.symlink_metadata().map_err(internal)?;
        if !meta.is_file() || meta.nlink() != 1 {
            return Err(deny("expected regular program"));
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).map_err(internal)?;
    }
    Ok((
        path.canonicalize().map_err(internal)?,
        sc.project == "read-write",
        sc.mode == "persistent",
    ))
}
fn list(grants: &BTreeMap<String, Grant>, owner: &str) -> Value {
    Value::Array(grants.iter().filter(|(_,g)|g.owner==owner).map(|(id,g)|json!({
        "grant":id,"program":g.program,"project":g.project,"sha256":g.digest,"unrestricted":g.unrestricted,
        "handle":g.running.as_ref().map(|r|&r.handle)
    })).collect())
}
pub async fn grant(call: Call, p: Value) -> Rpc<Value> {
    let state = call.state::<State>()?;
    let owner = arg(&p, "id")?;
    let action = arg(&p, "action")?;
    // Each program's settings row reads this concurrently. The grants mutex
    // protects the entire snapshot, which touches no installation files.
    if action == "list" {
        let grants = state.sidecars.grants.lock().await;
        return Ok(json!({"grants":list(&grants,owner),"allowUnrestricted":state.sidecars.unrestricted}));
    }
    let _guard = state
        .serial
        .try_lock()
        .map_err(|_| deny("installation busy"))?;
    let mut grants = state.sidecars.grants.lock().await;
    match action {
        "revoke" => {
            let key = arg(&p, "grant")?;
            if !grants.get(key).is_some_and(|g| g.owner == owner) {
                return Err(deny("unknown grant"));
            }
            if let Some(mut g) = grants.remove(key) {
                g.close().await
            }
            Ok(json!({"revoked":true}))
        }
        "authorize" => {
            let unrestricted = p["unrestricted"] == true;
            if unrestricted && !state.sidecars.unrestricted {
                return Err(deny("unrestricted execution disabled"));
            }
            let name = arg(&p, "program")?;
            let digest = arg(&p, "sha256")?;
            let path = PathBuf::from(arg(&p, "project")?);
            if !path.is_absolute() {
                return Err(deny("expected absolute project directory"));
            }
            let project = path.canonicalize().map_err(internal)?;
            let data = state.dir.canonicalize().map_err(internal)?;
            let data = data.parent().unwrap_or(&data);
            if project.parent().is_none() || project.starts_with(data) || data.starts_with(&project)
            {
                return Err(deny("project overlaps host data"));
            }
            if grants.len() >= 64
                || grants
                    .values()
                    .any(|g| g.owner == owner && g.program == name && g.project == project)
            {
                return Err(deny("duplicate grant or grant limit"));
            }
            program(&state, owner, name, digest)?;
            let key = Uuid::new_v4().to_string();
            tracing::info!(owner, name, digest, unrestricted, "sidecar authorized");
            grants.insert(
                key.clone(),
                Grant {
                    owner: owner.into(),
                    program: name.into(),
                    identity: identity(&project)?,
                    project,
                    digest: digest.into(),
                    unrestricted,
                    running: None,
                },
            );
            Ok(json!({"grant":key}))
        }
        _ => Err(deny("unknown grant action")),
    }
}
pub async fn call(call: Call, p: Value) -> Rpc<Value> {
    let state = call.state::<State>()?;
    let owner = call
        .subject()
        .extension_id()
        .ok_or_else(|| deny("app required"))?
        .clone();
    let action = arg(&p, "action")?;
    let mut grants = state.sidecars.grants.lock().await;
    if action == "list" {
        return Ok(list(&grants, owner.as_str()));
    }
    let key = arg(&p, "grant")?.to_owned();
    let g = grants
        .get_mut(&key)
        .filter(|g| g.owner == owner.as_str())
        .ok_or_else(|| deny("unknown grant"))?;
    let opening = matches!(action, "open" | "run");
    if opening {
        let _guard = state
            .serial
            .try_lock()
            .map_err(|_| deny("installation busy"))?;
        if g.running.is_some() {
            return Err(deny("already open"));
        }
        let (executable, writable, persistent) = program(&state, &g.owner, &g.program, &g.digest)?;
        if persistent != (action == "open") || identity(&g.project)? != g.identity {
            return Err(deny("wrong mode or changed project"));
        }
        let handle = Uuid::new_v4().to_string();
        let (session, mut events) = Session::launch(
            Launch {
                executable,
                writable,
                persistent,
                project: g.project.clone(),
                unrestricted: g.unrestricted,
                label: format!("{}/{}", g.owner, g.program),
            },
            &p,
        )
        .map_err(RpcError::refused)?;
        let carrier = state.carrier.clone();
        let token = handle.clone();
        let name = g.program.clone();
        let grant = key.clone();
        let lost = Arc::new(AtomicU64::default());
        let errors = lost.clone();
        let relay = tokio::spawn(async move {
            while let Some(mut msg) = events.recv().await {
                msg.value["handle"] = json!(token);
                msg.value["program"] = json!(name);
                msg.value["grant"] = json!(grant);
                if carrier.sidecar_event(&owner, msg.value).await.is_err() {
                    errors.fetch_add(1, Ordering::Relaxed);
                }
            }
        });
        g.running = Some(Running {
            handle,
            session,
            relay,
            lost,
        });
    }
    let running = g.running.as_ref().ok_or_else(|| deny("closed"))?;
    if !opening && arg(&p, "handle")? != running.handle {
        return Err(deny("stale handle"));
    }
    if action == "close" {
        g.close().await;
        return Ok(json!({"closed":true}));
    }
    let handle = running.handle.clone();
    let client = running.session.client();
    let errors = running.lost.clone();
    drop(grants);
    if action == "run" {
        // An interrupted caller must not leave the project permanently busy.
        return tokio::spawn(async move {
            let result = client.call("invoke", p).await.map_err(RpcError::refused);
            if let Some(g) = state.sidecars.grants.lock().await.get_mut(&key) {
                if g.running.as_ref().is_some_and(|r| r.handle == handle) {
                    g.close().await;
                }
            }
            result
        }).await.map_err(internal)?;
    }
    let op = match action {
        "open" => "status",

        op => op,
    };
    let params = if action=="open" {json!({})} else {p.clone()};
    let result = client.call(op, params).await.map_err(RpcError::refused);
    let mut value = result?;
    if action == "open" || (op == "status" && p.get("request").is_none()) {
        value["handle"] = json!(handle);
        value["deliveryErrors"] = json!(errors.load(Ordering::Relaxed));
    }
    Ok(value)
}

/// Only native Flow can resolve these bindings. Never hold the install or grant
/// locks while entering a guest (it may itself need packages.sidecar).
pub async fn flow(call: Call, p: Value) -> Rpc<Value> {
    let state = call.state::<State>()?;
    let owner = arg(&p, "app")?;
    let method = arg(&p, "method")?;
    let role = arg(&p, "role")?;
    if !is_package_id(owner) || !matches!(role, "flow_gate" | "flow_step") {
        return Err(deny("invalid Flow binding"));
    }
    let _guard = state.serial.lock().await;
    let record = read_one(&state.dir, owner)?;
    if !record.enabled || record.revoked.is_some() {
        return Err(deny("inactive app"));
    }
    let root = state.package_dir(owner).join(&record.version);
    if p["verify"] == true {
        starting::installed(&state, &record, None)?;
    }
    let manifest = manifest_in(&root)?;
    let export = manifest.methods.iter()
        .find(|m| m.name == method && m.subject.names() == [role])
        .ok_or_else(|| deny("undeclared Flow method"))?;
    let grant = if let Some(name) = &export.flow_sidecar {
        let project = PathBuf::from(arg(&p, "project")?).canonicalize().map_err(internal)?;
        let inode = identity(&project)?;
        let target = manifest.sidecars.iter().find(|s| &s.id == name)
            .and_then(|s| s.current()).ok_or_else(|| deny("unsupported sidecar"))?;
        let grants = state.sidecars.grants.lock().await;
        Some(grants.iter().find(|(_, g)| g.owner == owner && &g.program == name
            && g.project == project && g.identity == inode && g.digest == target.sha256)
            .ok_or_else(|| deny("Flow sidecar needs project authorization"))?.0.clone())
    } else {
        None
    };
    let epoch = state.sidecars.epochs.lock().await.get(owner).copied().unwrap_or_default();
    Ok(json!({"version":record.version, "manifest":starting::manifest_digest(&root)?,
        "epoch":epoch, "grant":grant}))
}
