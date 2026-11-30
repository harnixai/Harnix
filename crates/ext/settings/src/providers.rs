//! Providers, written through the engine: `engine.config.setProvider` with `tier: "global"`, tried
//! first with `dry_run` and written only when the engine says the result routes.
//!
//! The engine writes the global tier's `settings.json` under its own directory lock. A provider
//! is an entry of the `providers` list there, and no key is ever in it: the engine takes a key
//! from the variable `api_key_env` names or from the product, which keeps them
//! ([`ProviderKeyring`]). What stays here is what the settings page promises beyond the engine's
//! patch:
//!
//! - **Which keys a page may write**: the ones in [`PROVIDER_KEYS`].
//! - **A key goes to the product's store, never to the engine**: the page may still send
//!   `api_key` with the rest; it is taken out of the patch, a text is saved and a blank or `null`
//!   is forgotten, and the engine is told to reload so it builds the provider's client with it.
//! - **Blank is "remove"**: a blank string or `null` gives the key up. The engine merges a patch
//!   key by key and would keep `""` as a value (an empty `base_url` is not "the default one"), so
//!   blank goes to it as `null`, which the engine reads as unset; `models`, a list there, as `[]`,
//!   which is the same "no filter".
//! - **There is always a default while there are providers**: the default is the first id of
//!   `model.order`, and a router with providers and no order has to guess. Deleting the default
//!   hands it to the first left; with no default (or one that is gone) the first becomes it. The
//!   engine changes `model.order` only when told, so it is told.
//! - **A key is never read back**: the engine answers `credential_present`, and the product's
//!   store says `key_saved`; nothing else about a key reaches the page ([`page_view`]), and
//!   [`redacted`] holds even if an engine let a key through.
//! - **A model is an id, or an object**: `{id, max_output?, context_window?, …}`, which the engine
//!   applies to that model's calls; the page edits the two numbers and keeps the rest.

use std::collections::BTreeSet;

use harnix_ext::{Rpc, RpcError};
use harnix_host_api::ProviderKeyring;
use serde_json::{json, Map, Value};

/// What the provider writes need of the engine: its calls, so a test can stand in for it.
#[async_trait::async_trait]
pub(crate) trait Engine: Send + Sync {
    async fn call(&self, method: &str, params: Value) -> Rpc<Value>;
}

#[async_trait::async_trait]
impl Engine for harnix_ext::Call {
    async fn call(&self, method: &str, params: Value) -> Rpc<Value> {
        harnix_ext::Call::call(self, method, params).await
    }
}

pub(crate) const PROVIDER_KEYS: &[&str] = &["vendor", "api", "base_url", "api_key_env", "models", "tiers", "quota"];

/// What a provider's `vendor` says of the endpoint: how thinking is switched, whether reasoning is
/// sent back, how effort is written.
pub(crate) const VENDORS: &[&str] = &["anthropic", "openai", "deepseek", "qwen", "vllm", "sglang", "generic"];

/// The protocols the page offers; the engine also takes ones a host registers.
pub(crate) const APIS: &[&str] = &["anthropic", "openai_chat", "openai_responses"];

const TIER_KEYS: &[&str] = &["strong", "balanced", "fast"];
const QUOTA_KEYS: &[&str] = &["day", "week", "month"];

/// What a provider's id may be: the engine ignores any other.
pub(crate) fn valid_provider_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-' | '_'))
}

/// What the page asked to do with the provider's key.
#[derive(Debug, PartialEq)]
pub(crate) enum KeyChange {
    Save(String),
    Forget,
}

/// The page's patch without `api_key`, and what it said of the key: `None` when it did not say
/// (an edit keeps the stored key).
pub(crate) fn split_key(config: &Value) -> Rpc<(Value, Option<KeyChange>)> {
    let Some(patch) = config.as_object() else {
        return Err(RpcError::invalid_params("config must be an object"));
    };
    let mut rest = patch.clone();
    let change = match rest.remove("api_key") {
        None => None,
        Some(Value::Null) => Some(KeyChange::Forget),
        Some(Value::String(key)) if key.trim().is_empty() => Some(KeyChange::Forget),
        Some(Value::String(key)) => Some(KeyChange::Save(key)),
        Some(_) => return Err(RpcError::invalid_params("config.api_key: text, or blank to forget it")),
    };
    Ok((Value::Object(rest), change))
}

/// The patch as the engine takes it: only provider keys, a blank one given up. The engine merges a
/// patch key by key and reads the result back as its provider entry, where `models`, `tiers`,
/// `quota` and `vendor` are not optional: a blank `models` is `[]`, a blank `tiers` or `quota` each
/// of its fields `null`, and a blank `vendor` is left as it was; the rest are `null`.
pub(crate) fn engine_config(config: &Value) -> Rpc<Value> {
    let Some(patch) = config.as_object() else {
        return Err(RpcError::invalid_params("config must be an object"));
    };
    let mut out = Map::new();
    for (key, value) in patch {
        if !PROVIDER_KEYS.contains(&key.as_str()) {
            return Err(RpcError::invalid_params(format!("config.{key} is not a provider setting")));
        }
        let blank = value.is_null() || value.as_str().is_some_and(|s| s.trim().is_empty());
        let value = match (blank, key.as_str()) {
            (true, "models") => json!([]),
            (true, "tiers") => Value::Object(TIER_KEYS.iter().map(|k| (k.to_string(), Value::Null)).collect()),
            (true, "quota") => Value::Object(QUOTA_KEYS.iter().map(|k| (k.to_string(), Value::Null)).collect()),
            (true, "vendor") => continue,
            (true, _) => Value::Null,
            (false, "vendor") => one_of(key, value, VENDORS)?,
            (false, "api") => one_of(key, value, APIS)?,
            (false, "models") => {
                check_models(value)?;
                value.clone()
            }
            (false, "tiers") => tiers(value)?,
            (false, "quota") => quota(value)?,
            (false, _) => value.clone(),
        };
        out.insert(key.clone(), value);
    }
    Ok(Value::Object(out))
}

fn one_of(key: &str, value: &Value, options: &[&str]) -> Rpc<Value> {
    if value.as_str().is_some_and(|s| options.contains(&s)) {
        Ok(value.clone())
    } else {
        Err(RpcError::invalid_params(format!("config.{key}: one of {}", options.join(", "))))
    }
}

/// `tiers`: the model that fills each tier. `strong` is required, the others fall back to the
/// tier above on the engine's side; a blank one is sent as `null` so a merge gives it up.
fn tiers(value: &Value) -> Rpc<Value> {
    let Some(given) = value.as_object() else {
        return Err(RpcError::invalid_params("config.tiers: strong, and optionally balanced and fast"));
    };
    if let Some(extra) = given.keys().find(|k| !TIER_KEYS.contains(&k.as_str())) {
        return Err(RpcError::invalid_params(format!("config.tiers.{extra} is not a tier: strong, balanced or fast")));
    }
    let model = |key: &str| match given.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(m)) if m.trim().is_empty() => Ok(None),
        Some(Value::String(m)) => Ok(Some(m.trim().to_string())),
        Some(_) => Err(RpcError::invalid_params(format!("config.tiers.{key}: a model's id"))),
    };
    if model("strong")?.is_none() {
        return Err(RpcError::invalid_params("config.tiers.strong is required when tiers are given"));
    }
    let mut out = Map::new();
    for key in TIER_KEYS {
        out.insert((*key).to_string(), model(key)?.map_or(Value::Null, Value::String));
    }
    Ok(Value::Object(out))
}

/// `quota`: a whole number of tokens per day, week and month; a blank one is no limit for that
/// period.
fn quota(value: &Value) -> Rpc<Value> {
    let Some(given) = value.as_object() else {
        return Err(RpcError::invalid_params("config.quota: day, week and month, each a whole number of tokens"));
    };
    if let Some(extra) = given.keys().find(|k| !QUOTA_KEYS.contains(&k.as_str())) {
        return Err(RpcError::invalid_params(format!("config.quota.{extra} is not a period: day, week or month")));
    }
    let mut out = Map::new();
    for (key, n) in given {
        let blank = n.is_null() || n.as_str().is_some_and(|s| s.trim().is_empty());
        if !blank && n.as_u64().is_none() {
            return Err(RpcError::invalid_params(format!("config.quota.{key} is a whole number of tokens")));
        }
        out.insert(key.clone(), if blank { Value::Null } else { n.clone() });
    }
    Ok(Value::Object(out))
}

/// `engine.config.getProvider`'s answer with every provider's `api_key`, were one there, as the
/// page may see it: `***` and the last four characters at most.
pub(crate) fn redacted(mut answer: Value) -> Value {
    if let Some(providers) = answer.get_mut("providers").and_then(Value::as_array_mut) {
        for provider in providers {
            if let Some(key) = provider.get_mut("api_key") {
                *key = crate::fields::redact(key);
            }
        }
    }
    answer
}

/// The answer as the page gets it: redacted, and each provider says whether the product holds a
/// key for it (`key_saved`), next to the engine's own `credential_present`.
pub(crate) fn page_view(answer: Value, keys: Option<&dyn ProviderKeyring>) -> Value {
    let mut answer = redacted(answer);
    if let Some(providers) = answer.get_mut("providers").and_then(Value::as_array_mut) {
        for provider in providers {
            let saved = match (keys, provider.get("id").and_then(Value::as_str)) {
                (Some(keys), Some(id)) => keys.present(id),
                _ => false,
            };
            if let Some(provider) = provider.as_object_mut() {
                provider.insert("key_saved".into(), json!(saved));
            }
        }
    }
    answer
}

/// What a provider's `models` may be: each entry a model's id, or an object with its id and, when
/// given, a whole number of tokens for `max_output` and `context_window`; other keys of an object
/// are the engine's to read.
fn check_models(models: &Value) -> Rpc<()> {
    let wrong = |i: usize, why: &str| RpcError::invalid_params(format!("config.models[{i}]: {why}"));
    let Some(entries) = models.as_array() else {
        return Err(RpcError::invalid_params("config.models: a list of models"));
    };
    for (i, entry) in entries.iter().enumerate() {
        match entry {
            Value::String(id) if !id.trim().is_empty() => {}
            Value::Object(model) => {
                if !model.get("id").and_then(Value::as_str).is_some_and(|id| !id.trim().is_empty()) {
                    return Err(wrong(i, "an object names its model's `id`"));
                }
                for key in ["max_output", "context_window"] {
                    if model.get(key).is_some_and(|n| !n.is_null() && !n.as_u64().is_some_and(|n| n > 0)) {
                        return Err(wrong(i, &format!("`{key}` is a whole number of tokens")));
                    }
                }
            }
            _ => return Err(wrong(i, "a model's id, or an object with its `id`")),
        }
    }
    Ok(())
}

/// The provider a call names none of goes to, by `engine.config.getProvider`'s answer: the first of
/// the routing order, else the only one.
pub(crate) fn default_of(configured: &Value) -> Option<String> {
    if let Some(id) = configured.get("order").and_then(Value::as_array).and_then(|o| o.first()).and_then(Value::as_str) {
        return Some(id.to_string());
    }
    match configured.get("providers").and_then(Value::as_array)?.as_slice() {
        [only] => only.get("id").and_then(Value::as_str).map(str::to_string),
        _ => None,
    }
}

/// The `model.order` to write with this change, if any: with `asked`, which must be configured
/// once the change is made, that id first and the others after it; else, when the change takes the
/// current default away or there is none, the order left, or the first provider left when that is
/// empty. `None` when the current order stands. An empty list is "no order": write `null`.
pub(crate) fn order_after(
    configured: &BTreeSet<String>,
    current: &[String],
    provider_id: &str,
    delete: bool,
    adds: bool,
    asked: Option<&str>,
) -> Rpc<Option<Vec<String>>> {
    let mut after = configured.clone();
    if delete {
        after.remove(provider_id);
    } else if adds {
        after.insert(provider_id.to_string());
    }
    // An id the engine no longer has cannot stay in the order: it refuses to route one.
    let kept: Vec<String> = current.iter().filter(|id| !(delete && id.as_str() == provider_id)).cloned().collect();
    if let Some(id) = asked {
        if !after.contains(id) {
            return Err(RpcError::invalid_params(format!("default_provider `{id}` is not configured")));
        }
        let mut order = vec![id.to_string()];
        order.extend(kept.into_iter().filter(|k| k != id));
        return Ok((order != current).then_some(order));
    }
    if kept.is_empty() {
        return Ok(match after.into_iter().next() {
            Some(first) => Some(vec![first]),
            None => (!current.is_empty()).then(Vec::new),
        });
    }
    Ok((kept.len() != current.len()).then_some(kept))
}

/// The authority of an endpoint's URL (`host:port`, lowercase, no credentials): what a key is
/// sent to. A blank or missing URL is the vendor's own endpoint, which is `None`.
fn endpoint_host(url: Option<&str>) -> Option<String> {
    let url = url?.trim();
    if url.is_empty() {
        return None;
    }
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    Some(authority.rsplit('@').next().unwrap_or("").to_ascii_lowercase())
}

/// Add, edit or remove a provider in the global tier; `scene` is the one the global tier is read
/// through (`engine.config.get` asks for one).
pub(crate) async fn set_provider(engine: &dyn Engine, keys: &dyn ProviderKeyring, scene: Option<&str>, params: &Value) -> Rpc<Value> {
    let provider_id = params
        .get("provider_id")
        .and_then(Value::as_str)
        .ok_or_else(|| RpcError::invalid_params("missing provider_id"))?;
    if !valid_provider_id(provider_id) {
        return Err(RpcError::invalid_params("provider_id: lowercase letters, digits, `-` and `_`, up to 64"));
    }
    let delete = params.get("delete").and_then(Value::as_bool).unwrap_or(false);
    let (config, key) = match params.get("config").filter(|_| !delete) {
        Some(config) => {
            let (patch, key) = split_key(config)?;
            (Some(engine_config(&patch)?), key)
        }
        None => (None, None),
    };
    let has_patch = config.as_ref().and_then(Value::as_object).is_some_and(|c| !c.is_empty());

    // What the global tier has now: its own file, not the merged view, since that is the one
    // written.
    let mut read = json!({"tier": "global"});
    if let Some(scene) = scene {
        read["scene"] = json!(scene);
    }
    let global = engine.call("engine.config.get", read).await?;
    let settings = global.get("settings").cloned().unwrap_or(Value::Null);
    let configured: BTreeSet<String> = settings
        .get("providers")
        .and_then(Value::as_array)
        .map(|p| p.iter().filter_map(|e| e.get("id")?.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let current: Vec<String> = settings
        .get("model")
        .and_then(|m| m.get("order"))
        .and_then(Value::as_array)
        .map(|o| o.iter().filter_map(|id| id.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let new_provider = !configured.contains(provider_id);
    // A saved key goes wherever `base_url` points: sending it somewhere else is a decision.
    if let (Some(config), None, false) = (config.as_ref().filter(|_| !delete), &key, new_provider) {
        let keep_key = params.get("keep_key").and_then(Value::as_bool).unwrap_or(false);
        if config.get("base_url").is_some() && !keep_key && keys.present(provider_id) {
            let before = settings
                .get("providers")
                .and_then(Value::as_array)
                .and_then(|p| p.iter().find(|e| e.get("id").and_then(Value::as_str) == Some(provider_id)))
                .and_then(|e| e.get("base_url"))
                .and_then(Value::as_str);
            if endpoint_host(before) != endpoint_host(config.get("base_url").and_then(Value::as_str)) {
                return Err(RpcError::invalid_params(
                    "base_url: the saved key would be sent to a different host; enter the key again, or pass keep_key: true to keep it",
                ));
            }
        }
    }
    let order = order_after(
        &configured,
        &current,
        provider_id,
        delete,
        config.is_some(),
        params.get("default_provider").and_then(Value::as_str),
    )?;
    let set_order = |order: Vec<String>| {
        let mut request = json!({"tier": "global", "changes": {"model.order": if order.is_empty() { Value::Null } else { json!(order) }}});
        if let Some(scene) = scene {
            request["scene"] = json!(scene);
        }
        request
    };
    let keep = |e: String| RpcError::new(harnix_ext::codes::INTERNAL_ERROR, format!("the provider's key was not saved: {e}"));

    // The engine asks the product for the key when it builds the provider's client, and the dry
    // run builds it. A provider that has a key keeps it until the dry run passes (the store cannot
    // give a key back); one that has none gets the new key first and loses it again if refused.
    let had_key = keys.present(provider_id);
    let early_key = !had_key || !has_patch;
    if let (Some(KeyChange::Save(text)), true) = (&key, early_key && !delete) {
        keys.set(provider_id, Some(text)).map_err(keep)?;
    }
    let mut written = Value::Null;
    let mut wrote_since_key = false;
    if delete {
        // Out of the order first: the engine refuses to route an id it does not have.
        if let Some(order) = order {
            engine.call("engine.config.set", set_order(order)).await?;
        }
        let request = json!({"tier": "global", "provider_id": provider_id, "delete": true, "dry_run": false});
        written = engine.call("engine.config.setProvider", request).await?;
        keys.set(provider_id, None).map_err(keep)?;
    } else {
        if has_patch {
            let mut request = json!({"tier": "global", "provider_id": provider_id});
            if let Some(config) = config {
                request["config"] = config;
            }
            // Tried first: the engine merges the change with every tier, builds the clients, and
            // refuses what would not route, having written nothing.
            let mut dry = request.clone();
            dry["dry_run"] = json!(true);
            if let Err(refused) = engine.call("engine.config.setProvider", dry).await {
                // A key saved for a provider that had none would be left behind.
                if !had_key && matches!(key, Some(KeyChange::Save(_))) {
                    let _ = keys.set(provider_id, None);
                }
                return Err(refused);
            }
            if let (Some(KeyChange::Save(text)), false) = (&key, early_key) {
                keys.set(provider_id, Some(text)).map_err(keep)?;
            }
            request["dry_run"] = json!(false);
            written = engine.call("engine.config.setProvider", request).await?;
            wrote_since_key = true;
        }
        if let Some(order) = order {
            engine.call("engine.config.set", set_order(order)).await?;
            wrote_since_key = true;
        }
        if key == Some(KeyChange::Forget) {
            keys.set(provider_id, None).map_err(keep)?;
            wrote_since_key = false;
        }
        // The engine re-reads its settings after each write above; a key alone changes none.
        if key.is_some() && !wrote_since_key {
            engine.call("engine.config.reload", json!({})).await?;
        }
    }

    let providers = page_view(engine.call("engine.config.getProvider", json!({})).await.unwrap_or(json!({})), Some(keys));
    // And to every instance whose template inherits `main`'s providers.
    let inherited = match engine.call("harnix.instances.inheritProviders", json!({})).await {
        Ok(answer) => answer.get("reloaded").cloned().unwrap_or(json!([])),
        Err(e) => {
            tracing::warn!(error = %e.message, "the instances inheriting providers were not updated");
            json!([])
        }
    };
    Ok(json!({
        "written": written.get("written_to").cloned().unwrap_or(Value::Null),
        // The engine re-reads its own settings as part of the write.
        "reloaded": true,
        "routing": written.get("routing").cloned().unwrap_or(Value::Null),
        "reloaded_instances": inherited,
        "providers": providers,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    /// An engine that answers from what it is given and remembers what it was asked.
    struct Fake {
        global: Value,
        refuse_dry_run: Option<&'static str>,
        calls: Mutex<Vec<(String, Value)>>,
    }

    impl Fake {
        fn new(global: Value) -> Self {
            Fake { global, refuse_dry_run: None, calls: Mutex::new(Vec::new()) }
        }
        fn writes(&self) -> Vec<Value> {
            let calls = self.calls.lock().unwrap();
            calls.iter().filter(|(m, _)| m == "engine.config.setProvider").map(|(_, p)| p.clone()).collect()
        }
        fn asked(&self, method: &str) -> Vec<Value> {
            self.calls.lock().unwrap().iter().filter(|(m, _)| m == method).map(|(_, p)| p.clone()).collect()
        }
        fn methods(&self) -> Vec<String> {
            self.calls.lock().unwrap().iter().map(|(m, _)| m.clone()).collect()
        }
    }

    #[async_trait::async_trait]
    impl Engine for Fake {
        async fn call(&self, method: &str, params: Value) -> Rpc<Value> {
            self.calls.lock().unwrap().push((method.to_string(), params.clone()));
            match method {
                "engine.config.get" => Ok(json!({"tier": "global", "settings": self.global})),
                "engine.config.setProvider" if params["dry_run"] == json!(true) => match self.refuse_dry_run {
                    Some(why) => Err(RpcError::invalid_params(why)),
                    None => Ok(json!({"dry_run": true, "written_to": "/g/settings.json", "routing": {"ok": true}})),
                },
                "engine.config.setProvider" => {
                    Ok(json!({"dry_run": false, "written_to": "/g/settings.json", "routing": {"ok": true}}))
                }
                "engine.config.set" => Ok(json!({"written_to": "/g/settings.json"})),
                "engine.config.reload" => Ok(json!({})),
                "engine.config.getProvider" => Ok(json!({"providers": [{"id": "a", "credential_present": true}], "order": ["a"], "tasks": {}})),
                "harnix.instances.inheritProviders" => Ok(json!({"reloaded": ["heir"]})),
                other => panic!("not an engine call here: {other}"),
            }
        }
    }

    /// The product's key store, in memory.
    #[derive(Default)]
    struct Keys(Mutex<BTreeMap<String, String>>);

    impl ProviderKeyring for Keys {
        fn set(&self, provider: &str, key: Option<&str>) -> Result<(), String> {
            let mut keys = self.0.lock().unwrap();
            match key.filter(|k| !k.trim().is_empty()) {
                Some(key) => keys.insert(provider.to_string(), key.to_string()),
                None => keys.remove(provider),
            };
            Ok(())
        }
        fn present(&self, provider: &str) -> bool {
            self.0.lock().unwrap().contains_key(provider)
        }
    }

    fn global(providers: &[&str], order: &[&str]) -> Value {
        json!({"providers": providers.iter().map(|id| json!({"id": id})).collect::<Vec<_>>(), "model": {"order": order}})
    }

    #[tokio::test]
    async fn a_provider_is_tried_then_written_into_the_global_tier() {
        let engine = Fake::new(Value::Null);
        let keys = Keys::default();
        let params = json!({"provider_id": "a", "config": {"vendor": "anthropic", "api": "anthropic", "tiers": {"strong": "m"}}});
        let answer = set_provider(&engine, &keys, Some("code"), &params).await.unwrap();
        let writes = engine.writes();
        assert_eq!(writes.len(), 2);
        assert_eq!((&writes[0]["dry_run"], &writes[1]["dry_run"]), (&json!(true), &json!(false)));
        for write in &writes {
            assert_eq!(write["tier"], json!("global"));
            assert_eq!(write["config"]["tiers"], json!({"strong": "m", "balanced": null, "fast": null}));
        }
        // The first provider is the default: the first of the order, written through `engine.config.set`.
        let order = engine.asked("engine.config.set");
        assert_eq!(order, [json!({"tier": "global", "scene": "code", "changes": {"model.order": ["a"]}})]);
        assert_eq!(answer["written"], json!("/g/settings.json"));
        assert_eq!(answer["reloaded_instances"], json!(["heir"]));
        // The global tier was read through a scene: the engine asks for one.
        let calls = engine.calls.lock().unwrap();
        assert_eq!(calls[0], ("engine.config.get".to_string(), json!({"tier": "global", "scene": "code"})));
    }

    #[tokio::test]
    async fn a_key_goes_to_the_store_and_never_to_the_engine() {
        let engine = Fake::new(Value::Null);
        let keys = Keys::default();
        let params = json!({"provider_id": "a", "config": {"api": "anthropic", "api_key": "sk-secret"}});
        let answer = set_provider(&engine, &keys, None, &params).await.unwrap();
        assert!(keys.present("a"));
        assert_eq!(keys.0.lock().unwrap()["a"], "sk-secret");
        for (method, sent) in engine.calls.lock().unwrap().iter() {
            assert!(!sent.to_string().contains("sk-secret"), "{method} was sent the key");
            assert!(sent.get("config").is_none_or(|c| c.get("api_key").is_none()), "{method}");
        }
        // The page is told a key is saved, not what it is.
        assert_eq!(answer["providers"]["providers"][0]["key_saved"], json!(true));
        assert!(!answer.to_string().contains("sk-secret"));

        // Blank forgets it, and the engine is told to build the client again.
        let before = engine.methods().len();
        set_provider(&engine, &keys, None, &json!({"provider_id": "a", "config": {"api_key": ""}})).await.unwrap();
        assert!(!keys.present("a"));
        assert_eq!(engine.methods()[before..].iter().filter(|m| *m == "engine.config.reload").count(), 1);
        assert!(engine.writes().len() == 2, "a key alone writes no provider settings");
    }

    #[tokio::test]
    async fn a_key_for_a_provider_the_dry_run_refused_is_not_kept() {
        let mut engine = Fake::new(Value::Null);
        engine.refuse_dry_run = Some("provider 'b': openai_chat needs base_url");
        let keys = Keys::default();
        let e = set_provider(&engine, &keys, None, &json!({"provider_id": "b", "config": {"api": "openai_chat", "api_key": "k"}})).await.unwrap_err();
        assert!(e.message.contains("base_url"));
        assert!(!keys.present("b"));
        assert!(engine.asked("engine.config.set").is_empty());
    }

    #[tokio::test]
    async fn a_refused_dry_run_leaves_the_key_the_provider_had() {
        let mut engine = Fake::new(global(&["a"], &["a"]));
        engine.refuse_dry_run = Some("provider 'a': openai_chat needs base_url");
        let keys = Keys::default();
        keys.set("a", Some("old")).unwrap();
        let params = json!({"provider_id": "a", "config": {"api": "openai_chat", "api_key": "new"}});
        assert!(set_provider(&engine, &keys, None, &params).await.is_err());
        assert_eq!(keys.0.lock().unwrap()["a"], "old");
        // Passing, the new key is saved, and before the engine writes.
        let engine = Fake::new(global(&["a"], &["a"]));
        set_provider(&engine, &keys, None, &params).await.unwrap();
        assert_eq!(keys.0.lock().unwrap()["a"], "new");
    }

    fn with_endpoint(url: &str) -> Value {
        json!({"providers": [{"id": "a", "base_url": url}], "model": {"order": ["a"]}})
    }

    #[tokio::test]
    async fn a_saved_key_is_not_sent_to_a_new_host_unless_asked() {
        let keys = Keys::default();
        keys.set("a", Some("k")).unwrap();
        let moved = |extra: Value| {
            let mut p = json!({"provider_id": "a", "config": {"base_url": "https://other.example/v1"}});
            if let Some(m) = extra.as_object() {
                for (k, v) in m {
                    if k == "api_key" { p["config"][k] = v.clone() } else { p[k] = v.clone() }
                }
            }
            p
        };
        let engine = Fake::new(with_endpoint("https://api.a.com/v1"));
        let e = set_provider(&engine, &keys, None, &moved(json!({}))).await.unwrap_err();
        assert!(e.message.contains("keep_key"), "{}", e.message);
        assert!(engine.writes().is_empty());
        for extra in [json!({"keep_key": true}), json!({"api_key": "fresh"})] {
            let engine = Fake::new(with_endpoint("https://api.a.com/v1"));
            set_provider(&engine, &keys, None, &moved(extra)).await.unwrap();
            assert_eq!(engine.writes().len(), 2);
        }
        // The same host under another path, or a provider with no saved key, is not a move.
        let engine = Fake::new(with_endpoint("https://API.a.com/v1"));
        let same = json!({"provider_id": "a", "config": {"base_url": "https://api.a.com/v2"}});
        set_provider(&engine, &keys, None, &same).await.unwrap();
        let engine = Fake::new(with_endpoint("https://api.a.com/v1"));
        set_provider(&engine, &Keys::default(), None, &moved(json!({}))).await.unwrap();
    }

    #[tokio::test]
    async fn what_the_dry_run_refuses_is_not_written() {
        let mut engine = Fake::new(global(&["a"], &["a"]));
        engine.refuse_dry_run = Some("provider 'b': unrecognized api 'gemini'");
        let e = set_provider(&engine, &Keys::default(), None, &json!({"provider_id": "b", "config": {"api": "openai_chat"}})).await.unwrap_err();
        assert!(e.message.contains("api"), "{}", e.message);
        let writes = engine.writes();
        assert_eq!(writes.len(), 1, "written after a refused dry run");
        assert_eq!(writes[0]["dry_run"], json!(true));
        // The current default stands, so no order was written.
        assert!(engine.asked("engine.config.set").is_empty());
    }

    #[tokio::test]
    async fn deleting_the_default_hands_it_on_before_the_provider_goes_and_forgets_its_key() {
        let engine = Fake::new(global(&["a", "b"], &["b", "a"]));
        let keys = Keys::default();
        keys.set("b", Some("k")).unwrap();
        set_provider(&engine, &keys, None, &json!({"provider_id": "b", "delete": true})).await.unwrap();
        let writes = engine.writes();
        assert_eq!(writes.len(), 1, "a delete is not tried first");
        assert_eq!((&writes[0]["delete"], &writes[0]["dry_run"]), (&json!(true), &json!(false)));
        assert!(writes[0].get("config").is_none());
        assert_eq!(engine.asked("engine.config.set"), [json!({"tier": "global", "changes": {"model.order": ["a"]}})]);
        let methods = engine.methods();
        let at = |m: &str| methods.iter().position(|x| x == m).unwrap();
        assert!(at("engine.config.set") < at("engine.config.setProvider"), "the order is mended before the provider goes");
        assert!(!keys.present("b"));
    }

    #[tokio::test]
    async fn making_a_provider_the_default_puts_it_first_in_the_order() {
        let engine = Fake::new(global(&["a", "b"], &["a", "b"]));
        set_provider(&engine, &Keys::default(), None, &json!({"provider_id": "b", "default_provider": "b"})).await.unwrap();
        assert!(engine.writes().is_empty(), "no provider setting changed");
        assert_eq!(engine.asked("engine.config.set"), [json!({"tier": "global", "changes": {"model.order": ["b", "a"]}})]);
    }

    #[tokio::test]
    async fn a_default_that_is_not_configured_is_refused_before_the_engine_is_asked() {
        let engine = Fake::new(global(&["a"], &[]));
        let keys = Keys::default();
        let e = set_provider(&engine, &keys, None, &json!({"provider_id": "a", "default_provider": "zz"})).await.unwrap_err();
        assert!(e.message.contains("zz"));
        assert!(engine.writes().is_empty());
        assert!(set_provider(&engine, &keys, None, &json!({"provider_id": "a b"})).await.is_err());
        assert!(set_provider(&engine, &keys, None, &json!({"provider_id": "A"})).await.is_err(), "an id is lowercase");
        let e = set_provider(&engine, &keys, None, &json!({"provider_id": "a", "config": {"shell": "x"}})).await.unwrap_err();
        assert!(e.message.contains("config.shell"));
        let e = set_provider(&engine, &keys, None, &json!({"provider_id": "a", "config": {"api_type": "anthropic"}})).await.unwrap_err();
        assert!(e.message.contains("config.api_type"), "the 0.3 name is not a setting");
    }

    #[test]
    fn a_provider_id_is_lowercase_letters_digits_dashes_and_underscores() {
        for good in ["a", "deepseek", "my-llm_2", &"x".repeat(64)] {
            assert!(valid_provider_id(good), "{good}");
        }
        for bad in ["", "A", "a.b", "a b", "ü", &"x".repeat(65)] {
            assert!(!valid_provider_id(bad), "{bad}");
        }
    }

    #[test]
    fn blank_goes_to_the_engine_as_unset() {
        let config = engine_config(&json!({"api": "anthropic", "base_url": "  ", "api_key_env": null, "models": null, "vendor": "deepseek", "tiers": null, "quota": ""})).unwrap();
        assert_eq!(
            config,
            json!({
                "api": "anthropic", "base_url": null, "api_key_env": null, "models": [], "vendor": "deepseek",
                "tiers": {"strong": null, "balanced": null, "fast": null},
                "quota": {"day": null, "week": null, "month": null},
            })
        );
        assert_eq!(engine_config(&json!({"vendor": ""})).unwrap(), json!({}), "a blank vendor is left as it was");
        // A key left out is not in the patch, which is how an edit keeps what is there.
        assert!(config.get("api_key").is_none());
    }

    #[test]
    fn vendor_and_api_are_the_engines_names() {
        for vendor in VENDORS {
            assert!(engine_config(&json!({"vendor": vendor})).is_ok(), "{vendor}");
        }
        for api in APIS {
            assert!(engine_config(&json!({"api": api})).is_ok(), "{api}");
        }
        assert!(engine_config(&json!({"vendor": "gemini"})).unwrap_err().message.contains("deepseek"));
        assert!(engine_config(&json!({"api": "openai_compatible"})).unwrap_err().message.contains("openai_chat"));
        for gone in ["api_type", "default_model", "thinking_toggle", "reasoning_passback"] {
            assert!(engine_config(&json!({gone: "x"})).is_err(), "{gone}");
        }
    }

    #[test]
    fn tiers_need_a_strong_model_and_quota_whole_numbers() {
        let config = engine_config(&json!({"tiers": {"strong": "big", "fast": " small "}, "quota": {"day": 5_000_000, "week": null}})).unwrap();
        assert_eq!(config["tiers"], json!({"strong": "big", "balanced": null, "fast": "small"}));
        assert_eq!(config["quota"], json!({"day": 5_000_000, "week": null}));
        assert!(engine_config(&json!({"tiers": {"fast": "small"}})).unwrap_err().message.contains("strong"));
        assert!(engine_config(&json!({"tiers": {"strong": "a", "weak": "b"}})).is_err());
        assert!(engine_config(&json!({"tiers": "a"})).is_err());
        assert!(engine_config(&json!({"quota": {"day": 1.5}})).is_err());
        assert!(engine_config(&json!({"quota": {"year": 1}})).is_err());
    }

    #[test]
    fn the_key_is_split_off_the_patch() {
        let (rest, key) = split_key(&json!({"api": "anthropic", "api_key": "k"})).unwrap();
        assert_eq!((rest, key), (json!({"api": "anthropic"}), Some(KeyChange::Save("k".into()))));
        assert_eq!(split_key(&json!({"api_key": null})).unwrap().1, Some(KeyChange::Forget));
        assert_eq!(split_key(&json!({"api_key": "  "})).unwrap().1, Some(KeyChange::Forget));
        assert_eq!(split_key(&json!({"api": "anthropic"})).unwrap().1, None);
        assert!(split_key(&json!({"api_key": 3})).is_err());
    }

    #[test]
    fn nothing_but_whether_a_key_is_saved_goes_to_the_page() {
        let keys = Keys::default();
        keys.set("env", Some("k")).unwrap();
        let answer = page_view(
            json!({"providers": [
                {"id": "whole", "api_key": "sk-0123456789abcd", "api_key_env": "DEEPSEEK_API_KEY"},
                {"id": "short", "api_key": "abc"},
                {"id": "env", "api_key_env": "OPENAI_API_KEY", "credential_present": true},
            ], "order": ["whole"]}),
            Some(&keys),
        );
        let providers = &answer["providers"];
        assert_eq!(providers[0]["api_key"], json!("***abcd"));
        assert_eq!(providers[1]["api_key"], json!("***"));
        assert_eq!((&providers[0]["key_saved"], &providers[2]["key_saved"]), (&json!(false), &json!(true)));
        // The name of the variable is not a secret: the page says where the key comes from.
        assert_eq!(providers[2]["api_key_env"], json!("OPENAI_API_KEY"));
        assert_eq!(providers[2]["credential_present"], json!(true));
        assert_eq!(answer["order"], json!(["whole"]));
        assert!(!answer.to_string().contains("0123456789"));
        // No store to ask: nothing is claimed saved.
        assert_eq!(page_view(json!({"providers": [{"id": "x"}]}), None)["providers"][0]["key_saved"], json!(false));
    }

    #[test]
    fn a_model_is_an_id_or_an_object_with_its_id_and_its_limits() {
        let models = json!(["a", {"id": "b", "max_output": 8192, "context_window": 128000, "reasoning_levels": ["low"]}, {"id": "c", "max_output": null}]);
        assert_eq!(engine_config(&json!({"models": models.clone()})).unwrap(), json!({"models": models}));
        for (bad, why) in [
            (json!([" "]), "an object with its `id`"),
            (json!([{"max_output": 1}]), "names its model's `id`"),
            (json!([{"id": "b", "max_output": 0}]), "`max_output` is a whole number"),
            (json!([{"id": "b", "context_window": "big"}]), "`context_window` is a whole number"),
            (json!([3]), "an object with its `id`"),
            (json!("a, b"), "a list of models"),
        ] {
            let e = engine_config(&json!({"models": bad})).unwrap_err();
            assert!(e.message.contains(why), "{}", e.message);
        }
    }

    #[test]
    fn a_call_naming_no_provider_goes_to_the_first_of_the_order_or_the_only_one() {
        assert_eq!(default_of(&json!({"providers": [{"id": "a"}, {"id": "b"}], "order": ["b", "a"]})).as_deref(), Some("b"));
        assert_eq!(default_of(&json!({"providers": [{"id": "a"}], "order": []})).as_deref(), Some("a"));
        assert_eq!(default_of(&json!({"providers": [{"id": "a"}, {"id": "b"}]})), None);
        assert_eq!(default_of(&json!({})), None);
    }

    #[test]
    fn there_is_a_default_while_there_are_providers() {
        let ids = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>();
        let order = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // The first one added is the default.
        assert_eq!(order_after(&ids(&[]), &[], "a", false, true, None).unwrap(), Some(order(&["a"])));
        // An edit leaves the order where it is.
        assert_eq!(order_after(&ids(&["a", "b"]), &order(&["a", "b"]), "b", false, true, None).unwrap(), None);
        // No order yet, providers there: the first becomes the default.
        assert_eq!(order_after(&ids(&["a", "b"]), &[], "b", false, true, None).unwrap(), Some(order(&["a"])));
        // A deleted default leaves the rest of the order, in its order.
        assert_eq!(order_after(&ids(&["a", "b", "c"]), &order(&["b", "c", "a"]), "b", true, false, None).unwrap(), Some(order(&["c", "a"])));
        // A deleted one that was not first leaves the default alone but still leaves the order.
        assert_eq!(order_after(&ids(&["a", "b"]), &order(&["a", "b"]), "b", true, false, None).unwrap(), Some(order(&["a"])));
        // Its order emptied by the delete, the first left is the default.
        assert_eq!(order_after(&ids(&["a", "b"]), &order(&["b"]), "b", true, false, None).unwrap(), Some(order(&["a"])));
        // The last one deleted leaves nothing to name: the order is given up.
        assert_eq!(order_after(&ids(&["a"]), &order(&["a"]), "a", true, false, None).unwrap(), Some(vec![]));
        assert_eq!(order_after(&ids(&["a"]), &[], "a", true, false, None).unwrap(), None);
        // Asking for one that is being deleted is refused.
        assert!(order_after(&ids(&["a", "b"]), &order(&["a"]), "b", true, false, Some("b")).is_err());
        // Making one the default without a config: it must be there already, and goes first.
        assert_eq!(order_after(&ids(&["a", "b"]), &order(&["a", "b"]), "b", false, false, Some("b")).unwrap(), Some(order(&["b", "a"])));
        assert_eq!(order_after(&ids(&["a", "b"]), &order(&["a", "b"]), "a", false, false, Some("a")).unwrap(), None);
        assert!(order_after(&ids(&["a"]), &order(&["a"]), "c", false, false, Some("c")).is_err());
    }
}
