//! The settings plane: read the three tiers, write fields into one tier.
//!
//! Both through the engine: `engine.config.get` reads a tier (redacted, with its revision), and
//! `engine.config.set` writes keys into one — under the tier's directory lock, checked by the
//! engine's own loader, all or nothing, with the engine re-reading what it wrote. What stays here is
//! what the settings page promises beyond that:
//!
//! - **A whitelist, not a passthrough.** Only the fields in the table ([`fields::FIELDS`]) can be
//!   written, each with a declared type that the value is checked against, and only into the
//!   tiers the field allows.
//! - **A revision.** `describe` says one for the tiers it read; a write that names it hands the
//!   engine the written tier's as `if_revision`, and is refused with `CONFLICT` when that tier
//!   changed since, so a page does not write over what it never saw.
//!
//! Providers are the engine's to write too: `engine.config.setProvider` takes the global tier and a
//! `dry_run`. Their keys are not: the product keeps them, and the engine asks it ([`providers`]).
//!
//! MCP servers are the page's too ([`mcp`]): added, changed, removed, switched off and signed in to,
//! in the tier chosen.

use std::path::{Path, PathBuf};

use harnix_ext::{caps, codes, Access, Call, Extension, ExtensionContext, Manifest, Registrar, Rpc, RpcError, MAIN_INSTANCE};
use harnix_host_api::{ProviderKeyStore, SettingsTiers};
use serde_json::{json, Map, Value};

mod fields;
mod mcp;
mod providers;
pub mod wire;

use fields::{Type, FIELDS, TIERS};

#[derive(Default)]
pub struct Settings;

#[async_trait::async_trait]
impl Extension for Settings {
    type Config = ();

    fn manifest(&self) -> Manifest {
        Manifest::new("settings", env!("CARGO_PKG_VERSION"))
            .title("Settings")
            .disclosure(
                "读写引擎的设置三层；写 provider 的端点，并替设备保存、清除 provider 的密钥（只存在产品的密钥库里，不进引擎设置）；替设备加、改、删、停用 MCP 服务器（能起子进程的工具）并登录远端的；\
                 读会话下一次请求里 MCP 的工具与指令",
            )
            // Reading the settings, reloading them, and — `harnix.instances.inheritProviders` —
            // handing a changed provider to the instances whose template inherits `main`'s.
            .requires([caps::ENGINE_CONFIG_READ, caps::ENGINE_CONFIG_WRITE])
            // A project's MCP servers and every sign-in go through the engine (`engine.mcp`); the MCP
            // part of a session's next call is read off `inspectContext` (`engine.inspect`). Without
            // them the MCP section lists and edits the global and scene tiers only.
            .optional([caps::ENGINE_MCP, caps::ENGINE_INSPECT])
    }

    fn register(&self, r: &mut Registrar<'_, ()>) {
        r.method("describe")
            .access(Access::device())
            .describe("every editable field, its effective value, and where each tier stands")
            .raw(|call, params| async move { describe(&call, params).await });
        // What is written into the engine's settings: where model traffic goes, what may run.
        r.method("set")
            .access(Access::device())
            .consequential()
            .describe("write one whitelisted field into one tier, through the engine")
            .raw(|call, params| async move { set(&call, params).await });
        r.method("write")
            .access(Access::device())
            .consequential()
            .describe("write several fields into one tier as one change, through the engine, checked whole and against a revision; `dry_run` only checks")
            .raw(|call, params| async move { write(&call, params).await });
        r.method("listModels")
            .access(Access::device())
            .describe("the models a provider's endpoint serves {provider?}, asked with the provider's own credentials; the default provider's when none is named")
            .raw(|call, params| async move { list_models(&call, params).await });
        r.method("setProvider")
            .access(Access::device())
            .consequential()
            .describe("add, edit or remove a provider in the global tier; its api_key, when sent, goes to the product's key store and never to the engine")
            .raw(|call, params| async move { set_provider(&call, params).await });
        mcp::register(r);
    }

    async fn start(&self, cx: ExtensionContext) -> anyhow::Result<()> {
        cx.provide(mcp::McpState::default());
        Ok(())
    }
}

pub(crate) fn require_str(params: &Value, key: &str) -> Rpc<String> {
    params
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| RpcError::invalid_params(format!("missing {key}")))
}

/// The instance whose settings these are.
fn main_engine(call: &Call) -> Rpc<harnix_ext::EngineView> {
    call.ext()
        .engine(MAIN_INSTANCE)
        .ok_or_else(|| RpcError::new(codes::INTERNAL_ERROR, "the engine has not started yet"))
}

/// The settings.json a tier writes to, if that tier exists here. The global and scene tiers are
/// under the engine's data root, which the host says; the project tier is the project's own.
pub(crate) fn tier_path(call: &Call, tier: &str, scene: Option<&str>, project_root: Option<&str>) -> Rpc<Option<PathBuf>> {
    let files = call.ext().service::<SettingsTiers>()?;
    let under_main = |path: Option<PathBuf>| {
        path.ok_or_else(|| RpcError::new(codes::INTERNAL_ERROR, "the engine has not started yet"))
    };
    Ok(match tier {
        "global" => Some(under_main(files.global(MAIN_INSTANCE))?),
        "scene" => match scene {
            Some(scene) => Some(under_main(files.scene(MAIN_INSTANCE, scene))?),
            None => None,
        },
        "project" => project_root.map(|p| call.ext().product().data_dir_of(Path::new(p)).join("settings.json")),
        _ => None,
    })
}

/// The scene a call is about: the one it names, else the engine's first active one.
///
/// `engine.config.get` needs a scene and refuses without one, and a write with no scene would
/// resolve no tier path. A settings page opened with no session is the ordinary case, and it used
/// to answer every field `null` — a write made and then read back as nothing.
pub(crate) fn scene_of(call: &Call, params: &Value) -> Rpc<Option<String>> {
    let default_scene = main_engine(call)?.active_scenes().first().cloned();
    Ok(params.get("scene").and_then(Value::as_str).map(str::to_string).or(default_scene))
}

/// The settings.json of every tier there is for this (scene, project), in [`TIERS`]' order.
fn tier_paths(call: &Call, scene: Option<&str>, project_root: Option<&str>) -> Rpc<Vec<Option<PathBuf>>> {
    TIERS.iter().map(|tier| tier_path(call, tier, scene, project_root)).collect()
}

/// A `project_root` is a project of this device: the one `harnix-app.projects.status` knows (added
/// here, or where a listed session runs). Anything else would have the engine write into any
/// directory that exists.
pub(crate) async fn known_project(engine: &dyn providers::Engine, project_root: Option<&str>) -> Rpc<()> {
    match project_root {
        Some(root) => engine.call("harnix-app.projects.status", json!({"project_root": root})).await.map(|_| ()),
        None => Ok(()),
    }
}

/// Every editable field, its effective value, and where each tier stands.
async fn describe(call: &Call, params: Value) -> Rpc<Value> {
    let scene = scene_of(call, &params)?;
    let project_root = params.get("project_root").and_then(Value::as_str).map(str::to_string);
    known_project(call, project_root.as_deref()).await?;
    let paths = tier_paths(call, scene.as_deref(), project_root.as_deref())?;

    let mut raw = Map::new();
    let mut revisions = Map::new();
    let mut problems: Vec<Value> = Vec::new();
    for tier in TIERS {
        let mut request = locate(scene.as_deref(), project_root.as_deref());
        request["tier"] = json!(tier);
        // A tier that genuinely has no file answers `null`; a call that *failed* is a different
        // thing and is reported rather than flattened into the same answer. The two used to be
        // indistinguishable, which is how a page of nulls looked like an empty configuration
        // instead of a broken request.
        let settings = match call.call("engine.config.get", request).await {
            Ok(value) => {
                // Each tier's settings and its revision come in the one answer: what a write
                // compares against is what was shown.
                if let Some(revision) = value.get("revision").filter(|r| r.is_string()) {
                    revisions.insert((*tier).to_string(), revision.clone());
                }
                value.get("settings").cloned().unwrap_or(Value::Null)
            }
            Err(e) => {
                tracing::warn!(tier, error = %e.message, "settings tier could not be read");
                problems.push(json!({"tier": tier, "error": e.message}));
                Value::Null
            }
        };
        raw.insert((*tier).to_string(), settings);
    }

    let mut effective_request = locate(scene.as_deref(), project_root.as_deref());
    effective_request["tier"] = json!("effective");
    // What the engine runs with: its layers merged, and what an untrusted project may not loosen
    // already taken off. Re-read for this (project, scene) by `set` before it is asked.
    let effective = match call.call("engine.config.get", effective_request).await {
        Ok(value) => value.get("settings").cloned(),
        Err(e) => {
            tracing::warn!(error = %e.message, "the effective settings could not be read");
            problems.push(json!({"tier": "effective", "error": e.message}));
            None
        }
    };

    // The providers of this (project, scene), as the models section lists them.
    let keys = call.ext().service::<ProviderKeyStore>().ok();
    let providers = providers::page_view(
        call.call("engine.config.getProvider", locate(scene.as_deref(), project_root.as_deref())).await.unwrap_or(json!({})),
        keys.as_deref(),
    );

    let fields: Vec<Value> = FIELDS
        .iter()
        .map(|field| {
            let per_tier: Map<String, Value> = TIERS
                .iter()
                .map(|tier| {
                    let value = raw
                        .get(*tier)
                        .and_then(|settings| dig(settings, field.key))
                        .cloned()
                        .unwrap_or(Value::Null);
                    ((*tier).to_string(), value)
                })
                .collect();
            let engine = engine_value(field, effective.as_ref());
            field_view(field, per_tier, engine.as_ref())
        })
        .collect();

    let shown = |path: &Option<PathBuf>| path.as_ref().map(|p| p.display().to_string());

    Ok(json!({
        "fields": fields,
        "scene": scene,
        // What `write` compares against: each tier's revision, as the engine said it with the values.
        "revision": revision_token(&revisions),
        // Empty in the ordinary case. Not empty means a tier could not be read, and the page can
        // say so instead of showing its nulls as if they were the configuration.
        "problems": problems,
        "paths": {
            "global": shown(&paths[0]),
            "scene": shown(&paths[1]),
            "project": shown(&paths[2]),
        },
        "providers": providers,
    }))
}

/// The `scene` / `project_root` an engine call is located by, each only when there is one: the
/// engine refuses `null` for either.
pub(crate) fn locate(scene: Option<&str>, project_root: Option<&str>) -> Value {
    let mut at = json!({});
    if let Some(scene) = scene {
        at["scene"] = json!(scene);
    }
    if let Some(root) = project_root {
        at["project_root"] = json!(root);
    }
    at
}

/// A field's value in the engine's effective settings (`None`: they could not be read). The engine
/// leaves out a list it has no entries of, so an additive field it does not name has none: an
/// untrusted project's only `allow` rule, withheld, leaves no `permissions.allow` at all.
fn engine_value(field: &fields::Field, effective: Option<&Value>) -> Option<Value> {
    let settings = effective?;
    match dig(settings, field.key) {
        Some(value) => Some(value.clone()),
        None if field.additive => Some(json!([])),
        None => None,
    }
}

/// One field as the page gets it: its declaration, then where it stands. `effective` is the
/// engine's value (`None`: it could not be asked, and the files' highest tier stands in). `source`
/// is the highest tier that wrote the field; `withheld` says the project tier wrote a value the
/// engine does not use, which is what an untrusted project's looser setting looks like; `invalid`
/// names the tiers whose value the field does not accept (written by hand), and why.
///
/// An additive field's value is every tier's entries together, so the project tier's is withheld when
/// an entry of it is not among the engine's (an untrusted project's `allow` rules are dropped).
fn field_view(field: &fields::Field, mut per_tier: Map<String, Value>, engine: Option<&Value>) -> Value {
    let invalid: Map<String, Value> = per_tier
        .iter()
        .filter(|(_, value)| !value.is_null())
        // A value shown and not written has nothing to be wrong about.
        .filter(|_| !matches!(field.ty, Type::Json | Type::Counts))
        .filter_map(|(tier, value)| fields::check(field.ty, value).err().map(|why| (tier.clone(), json!(why))))
        .collect();
    let written = TIERS
        .iter()
        .rev()
        .find_map(|tier| per_tier.get(*tier).filter(|value| !value.is_null()).map(|value| (*tier, value.clone())));
    let source = written.as_ref().map_or(Value::Null, |(tier, _)| json!(tier));
    let mut effective = match engine {
        Some(value) => value.clone(),
        None if field.additive => {
            let rows: Vec<Value> = TIERS
                .iter()
                .filter_map(|tier| per_tier.get(*tier).and_then(Value::as_array))
                .flatten()
                .cloned()
                .collect();
            if rows.is_empty() && written.is_none() { Value::Null } else { Value::Array(rows) }
        }
        None => written.map_or(Value::Null, |(_, value)| value),
    };
    let project = per_tier.get("project").filter(|value| !value.is_null());
    let withheld = engine.is_some()
        && project.is_some_and(|value| match (field.additive, value.as_array()) {
            (true, Some(rows)) => {
                let taken = effective.as_array().map(Vec::as_slice).unwrap_or_default();
                rows.iter().any(|row| !taken.contains(row))
            }
            _ => *value != effective,
        });
    effective = fields::shown(field.ty, &effective);
    for value in per_tier.values_mut() {
        *value = fields::shown(field.ty, value);
    }
    let mut view = fields::declaration(field);
    view.insert("effective".into(), effective);
    view.insert("source".into(), source);
    view.insert("withheld".into(), json!(withheld));
    view.insert("tiers".into(), Value::Object(per_tier));
    if !invalid.is_empty() {
        view.insert("invalid".into(), Value::Object(invalid));
    }
    Value::Object(view)
}

/// Write one whitelisted field into one tier.
///
/// A `null` value removes the key, which is how a tier gives a setting back to the tier below it.
async fn set(call: &Call, params: Value) -> Rpc<Value> {
    let key = require_str(&params, "key")?;
    let value = params.get("value").cloned().unwrap_or(Value::Null);
    let mut changes = Map::new();
    changes.insert(key, value);
    apply(call, params, changes, None).await
}

/// Write several fields into one tier as one change: every value is checked first, and nothing is
/// written unless all of them are accepted. With `revision` (what `describe` said), refused with
/// `CONFLICT` when the tier written changed since. With `dry_run`, the engine checks the change and
/// writes nothing: what it would refuse is in the answer's `rejected`.
async fn write(call: &Call, params: Value) -> Rpc<Value> {
    let Some(changes) = params.get("changes").and_then(Value::as_object).cloned() else {
        return Err(RpcError::invalid_params("missing changes: an object of key → value"));
    };
    let revision = params.get("revision").and_then(Value::as_str).map(str::to_string);
    apply(call, params, changes, revision).await
}

async fn apply(call: &Call, params: Value, changes: Map<String, Value>, revision: Option<String>) -> Rpc<Value> {
    let tier = require_str(&params, "tier")?;
    let scene = scene_of(call, &params)?;
    let project_root = params.get("project_root").and_then(Value::as_str);
    known_project(call, project_root).await?;

    if !TIERS.contains(&tier.as_str()) {
        return Err(RpcError::invalid_params(format!("`{tier}` is not a tier: global, scene or project")));
    }
    check_changes(&tier, &changes)?;
    if (tier == "scene" && scene.is_none()) || (tier == "project" && project_root.is_none()) {
        return Err(RpcError::new(codes::INVALID_PARAMS, format!("no `{tier}` tier for this session")));
    }
    let dry_run = params.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
    let mut request = locate(scene.as_deref(), project_root);
    request["tier"] = json!(tier);
    request["changes"] = Value::Object(changes);
    if dry_run {
        request["dry_run"] = json!(true);
    }
    if let Some(token) = &revision {
        match tier_revision(token, &tier) {
            Ok(Some(expected)) => request["if_revision"] = json!(expected),
            // The page did not read this tier: there is nothing it could have written over.
            Ok(None) => {}
            Err(()) => return Err(conflict(call, scene.as_deref(), project_root).await),
        }
    }
    let written = match call.call("engine.config.set", request).await {
        Ok(written) => written,
        Err(e) if e.code == SETTINGS_CONFLICT => return Err(conflict(call, scene.as_deref(), project_root).await),
        Err(e) => return Err(refused_by_key(e)),
    };

    let mut described = describe(call, params.clone()).await?;
    if let Some(object) = described.as_object_mut() {
        object.insert("written".into(), written.get("written_to").cloned().unwrap_or(Value::Null));
        // The engine re-reads what it wrote as part of the write.
        object.insert("reloaded".into(), json!(!dry_run));
        if dry_run {
            object.insert("dry_run".into(), json!(true));
            object.insert("rejected".into(), written.get("rejected").cloned().unwrap_or(json!([])));
        }
        if let Some(overridden) = written.get("overridden").filter(|o| o.as_array().is_some_and(|a| !a.is_empty())) {
            object.insert("overridden".into(), overridden.clone());
        }
    }
    Ok(described)
}

/// The engine's code for a write whose `if_revision` is not the tier's any more (daemon protocol §9).
const SETTINGS_CONFLICT: i32 = -32028;

/// `CONFLICT`, with the revision to write against now: every tier read again.
async fn conflict(call: &Call, scene: Option<&str>, project_root: Option<&str>) -> RpcError {
    let mut revisions = Map::new();
    for tier in TIERS {
        let mut request = locate(scene, project_root);
        request["tier"] = json!(tier);
        if let Some(revision) = call.call("engine.config.get", request).await.ok().and_then(|v| v.get("revision").cloned()).filter(Value::is_string) {
            revisions.insert((*tier).to_string(), revision);
        }
    }
    RpcError::with_data(
        codes::CONFLICT,
        "the settings changed since they were read: read them again",
        json!({"revision": revision_token(&revisions)}),
    )
}

/// The engine's refusal of keys (`data.rejected`: `{key, kind, reason}` each) as the page marks
/// refused values (`data.errors`: `{key, message}` each), the rest of it as it was; any other error
/// as it came.
fn refused_by_key(mut e: RpcError) -> RpcError {
    let errors: Option<Vec<Value>> = e.data.as_ref().and_then(|d| d.get("rejected")).and_then(Value::as_array).map(|rejected| {
        rejected
            .iter()
            .map(|r| {
                let key = r.get("key").and_then(Value::as_str).unwrap_or_default();
                let reason = r.get("reason").and_then(Value::as_str).or_else(|| r.get("kind").and_then(Value::as_str)).unwrap_or("refused");
                json!({"key": key, "message": format!("`{key}`: {reason}")})
            })
            .collect()
    });
    if let (Some(errors), Some(Value::Object(data))) = (errors, e.data.as_mut()) {
        data.insert("errors".into(), json!(errors));
    }
    e
}

/// The revision `describe` says: each tier's, as the engine gave it, in one token the page hands
/// back unread.
fn revision_token(revisions: &Map<String, Value>) -> String {
    Value::Object(revisions.clone()).to_string()
}

/// The written tier's revision in a token `describe` said; `Ok(None)` when it read no revision for
/// that tier, `Err` when the token is not one it says.
fn tier_revision(token: &str, tier: &str) -> Result<Option<String>, ()> {
    let revisions: Map<String, Value> = serde_json::from_str(token).map_err(|_| ())?;
    match revisions.get(tier) {
        None => Ok(None),
        Some(Value::String(revision)) => Ok(Some(revision.clone())),
        Some(_) => Err(()),
    }
}

/// Every change checked against the table, all of them at once: refused with each one that is
/// not accepted named in `data.errors`, so a form can mark them all and not only the first.
fn check_changes(tier: &str, changes: &Map<String, Value>) -> Rpc<()> {
    let mut errors: Vec<(String, String)> = Vec::new();
    for (key, value) in changes {
        let Some(field) = fields::find(key) else {
            errors.push((key.clone(), format!("`{key}` is not an editable setting")));
            continue;
        };
        if !field.tiers.contains(&tier) {
            errors.push((key.clone(), format!("`{key}` is not set in the `{tier}` tier")));
            continue;
        }
        if value.is_null() {
            continue;
        }
        if let Err(why) = fields::check(field.ty, value) {
            errors.push((key.clone(), format!("`{key}` does not accept that value: {why}")));
        }
    }
    if errors.is_empty() {
        return Ok(());
    }
    let message = errors.iter().map(|(_, m)| m.as_str()).collect::<Vec<_>>().join("; ");
    let data: Vec<Value> = errors.iter().map(|(key, message)| json!({"key": key, "message": message})).collect();
    Err(RpcError::with_data(codes::INVALID_PARAMS, message, json!({"errors": data})))
}

/// Add, edit or remove a provider in the global tier, through the engine; its key goes to the
/// product's store.
async fn set_provider(call: &Call, params: Value) -> Rpc<Value> {
    let scene = scene_of(call, &params)?;
    let keys = call.ext().service::<ProviderKeyStore>()?;
    providers::set_provider(call, &*keys, scene.as_deref(), &params).await
}

/// The models a provider's endpoint serves (`engine.config.listModels`): the engine asks it with
/// the provider's credentials and base URL, and nothing about them comes back. With no provider
/// named, the default one's — or the only one's.
async fn list_models(call: &Call, params: Value) -> Rpc<Value> {
    let scene = scene_of(call, &params)?;
    let project_root = params.get("project_root").and_then(Value::as_str);
    known_project(call, project_root).await?;
    let at = locate(scene.as_deref(), project_root);
    let provider = match params.get("provider").and_then(Value::as_str).filter(|p| !p.trim().is_empty()) {
        Some(provider) => provider.to_string(),
        None => {
            let configured = call.call("engine.config.getProvider", at.clone()).await?;
            providers::default_of(&configured).ok_or_else(|| RpcError::invalid_params("no provider named, and no default provider configured"))?
        }
    };
    let mut request = at;
    request["provider"] = json!(provider);
    let listed = call.call("engine.config.listModels", request).await?;
    Ok(json!({
        "provider": provider,
        "models": listed.get("models").cloned().unwrap_or(json!([])),
        "truncated": listed.get("truncated").cloned().unwrap_or(json!(false)),
    }))
}

/// Read a dotted path out of a settings document.
fn dig<'a>(document: &'a Value, key: &str) -> Option<&'a Value> {
    let mut cursor = document;
    for segment in key.split('.') {
        cursor = cursor.get(segment)?;
    }
    Some(cursor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_is_the_engines_value_and_says_when_the_project_tier_was_not_taken() {
        let field = fields::find("permissions.mode").unwrap();
        let tiers = |global: Value, project: Value| {
            let mut m = Map::new();
            m.insert("global".into(), global);
            m.insert("scene".into(), Value::Null);
            m.insert("project".into(), project);
            m
        };
        // Nothing written: the engine's default shows, from no tier.
        let unset = field_view(field, tiers(Value::Null, Value::Null), Some(&json!("default")));
        assert_eq!((&unset["effective"], &unset["source"], &unset["withheld"]), (&json!("default"), &Value::Null, &json!(false)));
        // The project wrote it and the engine took it.
        let taken = field_view(field, tiers(json!("a"), json!("b")), Some(&json!("b")));
        assert_eq!((&taken["source"], &taken["withheld"]), (&json!("project"), &json!(false)));
        // The project wrote it and the engine did not.
        let withheld = field_view(field, tiers(json!("a"), json!("b")), Some(&json!("a")));
        assert_eq!((&withheld["effective"], &withheld["source"], &withheld["withheld"]), (&json!("a"), &json!("project"), &json!(true)));
        // The engine could not be asked: the files stand in, and nothing is called withheld.
        let blind = field_view(field, tiers(json!("a"), json!("b")), None);
        assert_eq!((&blind["effective"], &blind["withheld"]), (&json!("b"), &json!(false)));
    }

    #[test]
    fn every_change_that_is_not_accepted_is_named_and_none_is_written() {
        let mut changes = Map::new();
        changes.insert("model.max_tokens".into(), json!("many"));
        changes.insert("make.believe".into(), json!(1));
        changes.insert("memory.enabled".into(), json!(false));
        changes.insert("permissions.mode".into(), Value::Null);
        let e = check_changes("global", &changes).unwrap_err();
        assert_eq!(e.code, codes::INVALID_PARAMS);
        let errors = e.data.as_ref().unwrap()["errors"].as_array().unwrap().clone();
        let keys: Vec<&str> = errors.iter().map(|e| e["key"].as_str().unwrap()).collect();
        assert_eq!(keys, ["make.believe", "model.max_tokens"]);
        assert!(e.message.contains("is not an editable setting") && e.message.contains("does not accept that value"));
        changes.remove("make.believe");
        changes.insert("model.max_tokens".into(), json!(4000));
        assert!(check_changes("project", &changes).is_ok());
    }

    #[test]
    fn a_write_names_the_revision_of_the_tier_it_writes() {
        let mut revisions = Map::new();
        revisions.insert("global".into(), json!("r1:9f2c"));
        revisions.insert("project".into(), json!("r1:0a1b"));
        let token = revision_token(&revisions);
        assert_eq!(tier_revision(&token, "global"), Ok(Some("r1:9f2c".into())));
        assert_eq!(tier_revision(&token, "project"), Ok(Some("r1:0a1b".into())));
        // A tier that was not read: nothing to compare against.
        assert_eq!(tier_revision(&token, "scene"), Ok(None));
        // Not a token `describe` says: the page reads the settings again.
        assert!(tier_revision("0123456789abcdef", "global").is_err());
        assert!(tier_revision(r#"{"global": 3}"#, "global").is_err());
    }

    #[test]
    fn what_the_engine_refused_is_named_by_key_and_the_rest_kept() {
        let refused = RpcError::with_data(
            codes::INVALID_PARAMS,
            "1 key rejected",
            json!({"rejected": [{"key": "permissions.mode", "kind": "invalid_value", "reason": "`yolo` is not a mode"}, {"key": "x", "kind": "unknown_key"}]}),
        );
        let e = refused_by_key(refused);
        assert_eq!(e.code, codes::INVALID_PARAMS);
        let data = e.data.unwrap();
        assert_eq!(data["errors"], json!([{"key": "permissions.mode", "message": "`permissions.mode`: `yolo` is not a mode"}, {"key": "x", "message": "`x`: unknown_key"}]));
        assert_eq!(data["rejected"].as_array().unwrap().len(), 2);
        // Any other refusal goes on as it came: a locked tier, a project that is not there.
        let locked = refused_by_key(RpcError::new(-32026, "the settings directory /x is locked by another process; nothing was written"));
        assert_eq!((locked.code, locked.data.is_none()), (-32026, true));
    }

    #[test]
    fn a_value_written_by_hand_that_the_field_does_not_accept_is_said() {
        let field = fields::find("model.max_tokens").unwrap();
        let mut tiers = Map::new();
        tiers.insert("global".into(), json!(4000));
        tiers.insert("scene".into(), json!("lots"));
        tiers.insert("project".into(), Value::Null);
        let view = field_view(field, tiers, Some(&json!(4000)));
        assert_eq!(view["type"], json!("number"));
        assert!(view["invalid"]["scene"].as_str().unwrap().contains("whole number"));
        assert!(view["invalid"].get("global").is_none());
    }

    #[test]
    fn an_engine_call_is_located_only_by_what_there_is() {
        assert_eq!(locate(None, None), json!({}));
        assert_eq!(locate(Some("code"), Some("/p")), json!({"scene": "code", "project_root": "/p"}));
    }

    #[test]
    fn an_advanced_value_is_shown_with_its_source_and_nothing_is_wrong_with_it() {
        let field = fields::find("hooks").unwrap();
        let mut tiers = Map::new();
        tiers.insert("global".into(), json!({"PreToolUse": [{"type": "command", "command": "secret-tool"}]}));
        tiers.insert("scene".into(), Value::Null);
        tiers.insert("project".into(), Value::Null);
        let view = field_view(field, tiers, Some(&json!({"PreToolUse": [{"type": "command", "command": "secret-tool"}]})));
        assert_eq!((&view["effective"], &view["source"]), (&json!({"PreToolUse": 1}), &json!("global")));
        assert!(view.get("invalid").is_none());
        assert!(!view.to_string().contains("secret-tool"));
        // Not written from the page, whatever tier is asked.
        let mut changes = Map::new();
        changes.insert("team".into(), json!({"enabled": true}));
        assert!(check_changes("global", &changes).is_err());
        changes.clear();
        changes.insert("telemetry.enabled".into(), json!(true));
        assert!(check_changes("global", &changes).is_ok());
        assert!(check_changes("project", &changes).is_err(), "a project has no say in telemetry");
    }

    #[test]
    fn an_additive_field_is_every_tier_s_rules_and_withheld_when_a_project_rule_is_dropped() {
        let field = fields::find("permissions.allow").unwrap();
        let deny = json!("Bash(rm:*)");
        let allow = json!("Bash(ls)");
        let tiers = |global: Value, project: Value| {
            let mut m = Map::new();
            m.insert("global".into(), global);
            m.insert("scene".into(), Value::Null);
            m.insert("project".into(), project);
            m
        };
        // Trusted: the engine has both tiers' rules, and nothing is withheld.
        let both = json!([deny.clone(), allow.clone()]);
        let view = field_view(field, tiers(json!([deny.clone()]), json!([allow.clone()])), Some(&both));
        assert_eq!((&view["effective"], &view["source"], &view["withheld"]), (&both, &json!("project"), &json!(false)));
        assert_eq!(view["tiers"]["global"], json!([deny.clone()]), "a tier's own rules are what it edits");
        // Untrusted: the project's allow is not among the engine's.
        let view = field_view(field, tiers(json!([deny.clone()]), json!([allow.clone()])), Some(&json!([deny.clone()])));
        assert_eq!(view["withheld"], json!(true));
        // Untrusted with no other rules: the engine names no rules at all, which is none of them.
        let engine = engine_value(field, Some(&json!({"permissions": {"mode": "default"}})));
        let view = field_view(field, tiers(Value::Null, json!([allow.clone()])), engine.as_ref());
        assert_eq!((&view["effective"], &view["withheld"]), (&json!([]), &json!(true)));
        assert_eq!(engine_value(fields::find("permissions.mode").unwrap(), Some(&json!({}))), None);
        // The engine could not be asked: the tiers' rules together stand in.
        let view = field_view(field, tiers(json!([deny.clone()]), json!([allow.clone()])), None);
        assert_eq!((&view["effective"], &view["withheld"]), (&both, &json!(false)));
        let view = field_view(field, tiers(Value::Null, Value::Null), None);
        assert_eq!(view["effective"], Value::Null);
    }

    #[test]
    fn a_permission_rule_the_engine_could_not_match_is_refused_by_key() {
        let mut changes = Map::new();
        changes.insert("permissions.deny".into(), json!(["Read(~/.ssh/**)", "mcp__x__*"]));
        changes.insert("permissions.allow".into(), json!(["Bash(git status:*)"]));
        let e = check_changes("global", &changes).unwrap_err();
        let errors = e.data.as_ref().unwrap()["errors"].as_array().unwrap().clone();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0]["key"], json!("permissions.deny"));
        assert!(e.message.contains("wildcard"), "{}", e.message);
    }

    struct Apps(Option<&'static str>);

    #[async_trait::async_trait]
    impl providers::Engine for Apps {
        async fn call(&self, method: &str, params: Value) -> Rpc<Value> {
            assert_eq!(method, "harnix-app.projects.status");
            assert_eq!(params, json!({"project_root": "/p"}));
            match self.0 {
                Some(why) => Err(RpcError::refused(why)),
                None => Ok(json!({})),
            }
        }
    }

    #[tokio::test]
    async fn a_project_root_must_be_a_project_of_this_device() {
        assert!(known_project(&Apps(None), Some("/p")).await.is_ok());
        let e = known_project(&Apps(Some("`/p` is not a project here")), Some("/p")).await.unwrap_err();
        assert!(e.message.contains("not a project"));
        // No project asked for: nothing to ask (the engine call would panic here).
        assert!(known_project(&Apps(Some("x")), None).await.is_ok());
    }
}
