//! The engine's settings files, where Harnix has to write them: the one place outside the engine
//! that knows their names, their shape and how the engine locks them.
//!
//! Most of what Harnix asks of an engine's settings goes over the protocol (`config.*`). What is
//! here is written before an engine starts, or into an engine that runs somewhere else and reads
//! its files from this disk: Harnix's own defaults ([`telemetry_off`]), what an instance needs of
//! its host ([`command_sandbox`], [`engine_reaps`]), the providers a template's instance takes
//! from `main` ([`inherit_providers`]), and once, the move of a file written for an engine before
//! 0.4 to the keys this one reads ([`migrate`]).
//!
//! A tier is a directory: `settings.json`, and `settings.local.json` beside it. Every write is
//! under the directory's lock, taken the way the engine takes it ([`DirLock`]), over the whole
//! read-modify-write.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use serde_json::{json, Map, Value};

use crate::keys::ProviderKeys;

/// An exclusive hold on a tier's directory, taken the way the engine takes it: other threads of
/// this process queue on a mutex, and on unix other processes (the engine writing a "permanent
/// allow" or `project.trust` into the same tier) through `flock` on the directory itself.
pub struct DirLock {
    dir: PathBuf,
    _process: MutexGuard<'static, ()>,
    #[cfg(unix)]
    _handle: std::fs::File,
}

impl DirLock {
    /// Create `dir` if it is missing and wait until no one else holds it.
    pub fn acquire(dir: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let dir = dir.canonicalize()?;
        let process = process_lock(&dir);
        #[cfg(unix)]
        let handle = {
            let handle = std::fs::File::open(&dir)?;
            flock_exclusive(&handle)?;
            handle
        };
        Ok(Self {
            dir,
            _process: process,
            #[cfg(unix)]
            _handle: handle,
        })
    }

    /// The directory, canonical.
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

fn process_lock(dir: &Path) -> MutexGuard<'static, ()> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, &'static Mutex<()>>>> = OnceLock::new();
    let mut locks = LOCKS.get_or_init(Default::default).lock().unwrap_or_else(PoisonError::into_inner);
    let lock: &'static Mutex<()> = match locks.get(dir) {
        Some(lock) => lock,
        None => {
            let lock = Box::leak(Box::default());
            locks.insert(dir.to_path_buf(), lock);
            lock
        }
    };
    drop(locks);
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(unix)]
fn flock_exclusive(file: &std::fs::File) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    loop {
        // SAFETY: `flock` only reads the descriptor, which `file` keeps open.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } == 0 {
            return Ok(());
        }
        let e = std::io::Error::last_os_error();
        if e.kind() != std::io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

/// A settings file as JSON; a missing one is `{}`. One that is not JSON is an error, and is never
/// written over.
pub fn read(path: &Path) -> std::io::Result<Value> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("{}: {e}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(e),
    }
}

/// Replaced whole, readable by its owner only.
pub fn write_private(path: &Path, value: &Value) -> std::io::Result<()> {
    use std::io::Write as _;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temp = path.with_extension("json.tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let body = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    options.open(&temp)?.write_all(&body)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&temp, path)
}

/// Change the global tier's `settings.json` under `data_root` with `edit`, which says whether it
/// changed anything; written only then. `Ok(true)` when it was.
fn edit_global(data_root: &Path, edit: impl FnOnce(&mut Map<String, Value>) -> bool) -> std::io::Result<bool> {
    let _held = DirLock::acquire(data_root)?;
    let path = data_root.join("settings.json");
    let mut settings = read(&path)?;
    if !settings.is_object() {
        settings = json!({});
    }
    let changed = edit(settings.as_object_mut().expect("an object just now"));
    if changed {
        write_private(&path, &settings)?;
    }
    Ok(changed)
}

/// `table.<section>`, made an object if it is not one.
fn section<'a>(table: &'a mut Map<String, Value>, name: &str) -> &'a mut Map<String, Value> {
    let entry = table.entry(name.to_string()).or_insert_with(|| json!({}));
    if !entry.is_object() {
        *entry = json!({});
    }
    entry.as_object_mut().expect("an object just now")
}

/// Harnix's default where the engine's is not Harnix's: telemetry off, in the global tier of the
/// instance at `data_root` unless the tier says otherwise. The person turns it back on in the
/// settings page, which writes the same key.
pub fn telemetry_off(data_root: &Path) -> std::io::Result<()> {
    edit_global(data_root, |settings| {
        let telemetry = section(settings, "telemetry");
        if telemetry.get("enabled").is_some_and(|v| !v.is_null()) {
            return false;
        }
        telemetry.insert("enabled".into(), json!(false));
        true
    })
    .map(|_| ())
}

/// The engine's own reaping of the process groups its commands leave behind, on: in the global
/// tier, which every project's settings are layered over, so a `config.reload` reads it again.
pub fn engine_reaps(data_root: &Path) -> std::io::Result<()> {
    edit_global(data_root, |settings| {
        let sandbox = section(settings, "sandbox");
        if sandbox.get("reap_on_close") == Some(&Value::Bool(true)) {
            return false;
        }
        sandbox.insert("reap_on_close".into(), json!(true));
        true
    })
    .map(|_| ())
}

/// The engine's own command sandbox off when its process runs in the host's sandbox — that is
/// then the one boundary of its commands, and macOS refuses one sandbox nested in another — and
/// back to the settings' when it does not. In the global tier: a project's settings may not widen
/// the sandbox. `Ok(true)` when it changed.
pub fn command_sandbox(data_root: &Path, sandboxed: bool) -> std::io::Result<bool> {
    edit_global(data_root, |settings| {
        let sandbox = section(settings, "sandbox");
        let off = sandbox.get("enabled") == Some(&Value::Bool(false));
        match (sandboxed, off) {
            (true, false) => {
                sandbox.insert("enabled".into(), json!(false));
                true
            }
            (false, true) => {
                sandbox.remove("enabled");
                true
            }
            _ => false,
        }
    })
}

/// The record of which providers an instance took from `main`, beside its own settings.
const INHERITED: &str = ".inherited-providers.json";

/// Bring the global tier of the instance at `instance_root` in line with `main`'s providers (at
/// `main_root`). `Ok(true)` when it changed and the instance should reload.
///
/// The engine has no tier to stack a read-only "upstream" under the ones it reads, so `main`'s
/// providers are merged into the instance's global tier, and the ids written are recorded: only
/// those are ever changed or removed. A provider the instance defines itself under the same id is
/// its own, and stays; so is an order (`model.order`) it sets itself. Keys are not copied: they
/// are in the product's key store, which every instance reads.
pub fn inherit_providers(main_root: &Path, instance_root: &Path) -> std::io::Result<bool> {
    let upstream = read(&main_root.join("settings.json"))?;
    let theirs: Vec<Value> = upstream.get("providers").and_then(Value::as_array).cloned().unwrap_or_default();
    let their_order = upstream.pointer("/model/order").and_then(Value::as_array).cloned();
    let _held = DirLock::acquire(instance_root)?;
    let settings_path = instance_root.join("settings.json");
    let record_path = instance_root.join(INHERITED);
    let mut settings = read(&settings_path)?;
    let record = read(&record_path)?;
    let owned: Vec<String> = strings(record.get("providers"));
    let owned_order = record.get("order").and_then(Value::as_bool).unwrap_or(false);
    if theirs.is_empty() && owned.is_empty() && !owned_order {
        return Ok(false);
    }

    let before = settings.clone();
    if !settings.is_object() {
        settings = json!({});
    }
    let table = settings.as_object_mut().expect("an object just now");
    let mut list: Vec<Value> = table.get("providers").and_then(Value::as_array).cloned().unwrap_or_default();
    let id_of = |p: &Value| p.get("id").and_then(Value::as_str).map(str::to_string);
    let theirs_ids: Vec<String> = theirs.iter().filter_map(id_of).collect();
    // What it took before and `main` no longer has goes.
    list.retain(|p| id_of(p).is_none_or(|id| !owned.contains(&id) || theirs_ids.contains(&id)));
    let mut now_owned = Vec::new();
    for provider in &theirs {
        let Some(id) = id_of(provider) else { continue };
        match list.iter().position(|p| id_of(p).as_deref() == Some(id.as_str())) {
            // Its own under the same id.
            Some(_) if !owned.contains(&id) => continue,
            Some(at) => list[at] = provider.clone(),
            None => list.push(provider.clone()),
        }
        now_owned.push(id);
    }
    if list.is_empty() {
        table.remove("providers");
    } else {
        table.insert("providers".into(), Value::Array(list));
    }
    let own_order = table.get("model").and_then(|m| m.get("order")).is_some() && !owned_order;
    let now_owned_order = if own_order {
        false
    } else {
        let model = section(table, "model");
        match their_order.filter(|o| o.iter().filter_map(Value::as_str).all(|id| now_owned.iter().any(|n| n == id))) {
            Some(order) => {
                model.insert("order".into(), Value::Array(order));
                true
            }
            None => {
                model.remove("order");
                false
            }
        }
    };
    // An empty section says nothing an absent one does not.
    if table.get("model").and_then(Value::as_object).is_some_and(Map::is_empty) {
        table.remove("model");
    }

    let changed = settings != before;
    if changed {
        write_private(&settings_path, &settings)?;
    }
    write_private(&record_path, &json!({"providers": now_owned, "order": now_owned_order}))?;
    Ok(changed)
}

/// Whether the instance at `instance_root` has `provider` from `main` (at `main_root`): `main` has
/// it, and the instance took it rather than defining one of its own under that id. What an engine
/// that cannot read the product's key store itself is given a key for.
pub fn inherits_provider(main_root: &Path, instance_root: &Path, provider: &str) -> std::io::Result<bool> {
    let main = read(&main_root.join("settings.json"))?;
    let in_main = main
        .get("providers")
        .and_then(Value::as_array)
        .is_some_and(|list| list.iter().any(|p| p.get("id").and_then(Value::as_str) == Some(provider)));
    Ok(in_main && strings(read(&instance_root.join(INHERITED))?.get("providers")).iter().any(|id| id == provider))
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value.and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
}

/// What 0.4.3 recorded it wrote into a spawned daemon's MCP servers, beside its settings: those
/// entries are dropped, not moved, by [`migrate`].
const SERVERS_RECORD: &str = ".harnix-servers.json";

/// Move what the files of the instance at `data_root` — its global tier and each of its scenes'
/// — say in the keys an engine before 0.4 read, to the keys this one reads; a provider's key goes
/// to `keys`. The engine ignores an old key (and says so in `daemon.doctor`), so without this the
/// settings page's choices would be lost on upgrade. Once per file: a file with no old key is not
/// touched. What was moved is returned as `file: old → new`, for the log.
pub fn migrate(data_root: &Path, keys: Option<&ProviderKeys>) -> std::io::Result<Vec<String>> {
    let mut tiers = vec![data_root.to_path_buf()];
    if let Ok(scenes) = std::fs::read_dir(data_root.join("scenes")) {
        tiers.extend(scenes.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
    }
    let dropped_servers = strings(read(&data_root.join(SERVERS_RECORD)).ok().as_ref().and_then(|r| r.get("mcp_servers")));
    let mut moved = Vec::new();
    for tier in tiers {
        for name in ["settings.json", "settings.local.json"] {
            let path = tier.join(name);
            if !path.is_file() {
                continue;
            }
            let _held = DirLock::acquire(&tier)?;
            let mut settings = read(&path)?;
            let Some(table) = settings.as_object_mut() else { continue };
            let mut notes = Vec::new();
            let drop = if tier == data_root { dropped_servers.as_slice() } else { &[] };
            if move_old_keys(table, name == "settings.local.json", keys, drop, &mut notes) {
                write_private(&path, &settings)?;
                moved.extend(notes.into_iter().map(|n| format!("{}: {n}", path.display())));
            }
        }
    }
    let _ = std::fs::remove_file(data_root.join(SERVERS_RECORD));
    Ok(moved)
}

/// Old key (a path in the file) → new key, value as it is.
const RENAMED: &[(&str, &str)] = &[
    ("permission_mode", "permissions.mode"),
    ("allow_client_permission_override", "permissions.client_may_loosen"),
    ("disable_bypass_permissions_mode", "permissions.disable_bypass"),
    ("execution.permission_prompt_timeout_secs", "permissions.prompt_timeout_secs"),
    ("execution.max_api_calls_per_turn", "turn.max_model_calls"),
    ("execution.max_budget_tokens", "turn.token_budget"),
    ("execution.max_parallelism", "turn.parallel_tools"),
    ("execution.max_agent_depth", "agents.max_depth"),
    ("execution.max_concurrent_subagents", "agents.max_concurrent"),
    ("sandbox.additional_directories", "files.extra_dirs"),
    ("sandbox.read_directories", "files.read_dirs"),
    ("sandbox.allow_write", "files.allow_write"),
    ("sandbox.deny_write", "files.deny_write"),
    ("sandbox.require_enforcement", "sandbox.require"),
    ("sandbox.network_mode", "sandbox.network.mode"),
    ("sandbox.egress_proxy", "sandbox.network.proxy"),
    ("sandbox.subprocess_env", "sandbox.env"),
    ("sandbox.cache_directories", "sandbox.cache_dirs"),
    ("sandbox.reap_process_groups", "sandbox.reap_on_close"),
    ("sandbox.unattended_requires_network_policy", "sandbox.unattended_needs_network_policy"),
    ("sandbox.allowed_domains", "web.allowed_domains"),
    ("network.use_system_proxy", "app.system_proxy"),
    ("project_trust.trusted", "app.trusted_projects"),
    ("history.location", "app.history"),
    ("worktree_dir", "app.worktree_dir"),
    ("team.max_persistent_members", "team.max_members"),
    ("team.member_idle_timeout_secs", "team.member_idle_secs"),
    ("compaction.cached_microcompact", "compaction.clear_on_cache_expiry"),
    ("compaction.tool_result_inline_chars", "compaction.inline_result_chars"),
    ("prompt_append", "prompt.append"),
    ("prompt_override", "prompt.override"),
    ("language", "prompt.language"),
    ("hooks_config", "hooks"),
    ("memory_enabled", "memory.enabled"),
    ("telemetry_enabled", "telemetry.enabled"),
    ("telemetry_url", "telemetry.otlp_endpoint"),
    ("model.thinking_mode", "model.thinking"),
];

/// Old keys with nothing to move to: what they said is now said another way.
const DROPPED: &[(&str, &str)] = &[
    ("task_models", "model.tasks names a tier now, not a provider and model"),
    ("model.max_output_tokens", "a provider's models[].max_output"),
    ("model.api_type", "a provider's api"),
    ("model.base_url", "a provider's base_url"),
];

fn take(table: &mut Map<String, Value>, path: &str) -> Option<Value> {
    match path.split_once('.') {
        None => table.remove(path),
        Some((head, rest)) => {
            let inner = table.get_mut(head)?.as_object_mut()?;
            let value = take(inner, rest);
            if inner.is_empty() {
                table.remove(head);
            }
            value
        }
    }
}

/// Put `value` at `path` unless the file already has a value there: a key the person wrote in
/// the new form wins over the old one.
fn put(table: &mut Map<String, Value>, path: &str, value: Value) {
    match path.split_once('.') {
        None => {
            table.entry(path.to_string()).or_insert(value);
        }
        Some((head, rest)) => put(section(table, head), rest, value),
    }
}

fn move_old_keys(table: &mut Map<String, Value>, local: bool, keys: Option<&ProviderKeys>, drop_servers: &[String], notes: &mut Vec<String>) -> bool {
    let before = table.clone();
    for (old, instead) in DROPPED {
        if take(table, old).is_some() {
            notes.push(format!("{old}: dropped ({instead})"));
        }
    }
    for (old, new) in RENAMED {
        if let Some(value) = take(table, old) {
            put(table, new, value);
            notes.push(format!("{old} → {new}"));
        }
    }
    // Negated.
    if let Some(off) = take(table, "sandbox.dangerously_disable_sandbox") {
        if let Some(off) = off.as_bool() {
            put(table, "sandbox.enabled", json!(!off));
        }
        notes.push("sandbox.dangerously_disable_sandbox → sandbox.enabled".into());
    }
    if let Some(off) = take(table, "disable_skill_shell_execution") {
        if let Some(off) = off.as_bool() {
            put(table, "skills.allow_shell", json!(!off));
        }
        notes.push("disable_skill_shell_execution → skills.allow_shell".into());
    }
    if let Some(default) = take(table, "project_trust.default") {
        put(table, "app.trust_all_projects", json!(default.as_str() == Some("trusted")));
        notes.push("project_trust.default → app.trust_all_projects".into());
    }
    if let Some(file) = take(table, "instruction_file") {
        let list = match file {
            Value::String(s) => json!([s]),
            other => other,
        };
        put(table, "prompt.instruction_files", list);
        notes.push("instruction_file → prompt.instruction_files".into());
    }
    if let Some(style) = take(table, "path_style") {
        let style = match style.as_str() {
            Some("workspace_relative") => json!("relative"),
            _ => style,
        };
        put(table, "prompt.path_style", style);
        notes.push("path_style → prompt.path_style".into());
    }
    if let Some(rules) = take(table, "permission_rules") {
        for (list, rule) in rules.as_array().into_iter().flatten().filter_map(rule_string) {
            let permissions = section(table, "permissions");
            let entry = permissions.entry(list.to_string()).or_insert_with(|| json!([]));
            if let Some(entries) = entry.as_array_mut() {
                if !entries.contains(&json!(rule)) {
                    entries.push(json!(rule));
                }
            }
        }
        notes.push("permission_rules → permissions.allow/ask/deny".into());
    }
    move_mcp(table, drop_servers, notes);
    if local {
        local_keys(table, keys, notes);
    } else {
        move_providers(table, keys, notes);
    }
    *table != before
}

/// A 0.3 permission rule as a rule string, and the list it goes in. Two shapes were written: the
/// settings page's `{tool, action, match}` and a session's `{tool_name, behavior}`.
fn rule_string(rule: &Value) -> Option<(&'static str, String)> {
    let tool = rule.get("tool").or_else(|| rule.get("tool_name")).and_then(Value::as_str)?;
    let action = rule.get("action").or_else(|| rule.get("behavior")).and_then(Value::as_str)?;
    let list = match action {
        "allow" => "allow",
        "ask" => "ask",
        "deny" => "deny",
        _ => return None,
    };
    let content = rule.get("match").or_else(|| rule.get("rule_content")).and_then(Value::as_str).filter(|m| !m.is_empty());
    Some((list, match content {
        Some(content) => format!("{tool}({content})"),
        None => tool.to_string(),
    }))
}

/// `mcp_servers` + `mcp_enabled` → `mcp.servers.<name>` with `enabled` in the entry. The servers
/// 0.4.3 wrote (`drop`) are not moved: nothing reaches the packages' tools that way any more.
fn move_mcp(table: &mut Map<String, Value>, drop: &[String], notes: &mut Vec<String>) {
    let servers = take(table, "mcp_servers");
    let enabled = take(table, "mcp_enabled");
    if servers.is_none() && enabled.is_none() {
        return;
    }
    let switches = enabled.as_ref().and_then(Value::as_object).cloned().unwrap_or_default();
    let mcp = section(section(table, "mcp"), "servers");
    for (name, server) in servers.as_ref().and_then(Value::as_object).into_iter().flatten() {
        if drop.contains(name) {
            continue;
        }
        let mut server = server.clone();
        if let (Some(entry), Some(on)) = (server.as_object_mut(), switches.get(name).and_then(Value::as_bool)) {
            entry.entry("enabled").or_insert(json!(on));
        }
        mcp.entry(name.clone()).or_insert(server);
    }
    // A switch for a server some other tier defines.
    for (name, on) in &switches {
        if let (false, Some(on)) = (mcp.contains_key(name), on.as_bool()) {
            mcp.insert(name.clone(), json!({"enabled": on}));
        }
    }
    if mcp.is_empty() {
        section(table, "mcp").remove("servers");
    }
    if table.get("mcp").and_then(Value::as_object).is_some_and(Map::is_empty) {
        table.remove("mcp");
    }
    notes.push("mcp_servers, mcp_enabled → mcp.servers".into());
}

/// A tier's `settings.local.json` held what overrode its `settings.json` key by key — the
/// providers' keys, mostly. Providers are a list now, an id defined once; the keys go to the key
/// store and the rest is dropped.
fn local_keys(table: &mut Map<String, Value>, keys: Option<&ProviderKeys>, notes: &mut Vec<String>) {
    let Some(Value::Object(old)) = table.get("providers").cloned() else { return };
    table.remove("providers");
    for (id, fields) in old {
        let id = provider_id(&id);
        let key = fields.get("api_key").and_then(Value::as_str).filter(|k| !k.is_empty());
        if let (Some(key), Some(store)) = (key, keys) {
            match store.set(&id, Some(key)) {
                Ok(()) => notes.push(format!("providers.{id}.api_key → the key store")),
                Err(e) => tracing::warn!(provider = %id, error = %e, "a provider's key was not moved to the key store"),
            }
        }
    }
    notes.push("providers.<id> overrides: dropped (a provider is defined once)".into());
}

/// A provider id the engine accepts: lowercase letters, digits, `-` and `_`.
pub fn provider_id(id: &str) -> String {
    id.chars()
        .map(|c| match c.to_ascii_lowercase() {
            c @ ('a'..='z' | '0'..='9' | '-' | '_') => c,
            _ => '-',
        })
        .collect()
}

/// `providers.<id>` (an object of providers) → `providers[]`; `default_provider` → `model.order`
/// with it first; a provider's `default_model` → its `tiers.strong`; `api_type` and the thinking
/// fields → `api` and `vendor`; a key in the file → the key store.
fn move_providers(table: &mut Map<String, Value>, keys: Option<&ProviderKeys>, notes: &mut Vec<String>) {
    let default = take(table, "default_provider").and_then(|v| v.as_str().map(provider_id));
    let model_name = take(table, "model.model_name");
    let fallback = take(table, "model.fallback_model");
    if model_name.is_some() || fallback.is_some() {
        notes.push("model.model_name, model.fallback_model: dropped (model.order and each provider's tiers)".into());
    }
    if let Some(Value::Object(old)) = table.get("providers").cloned() {
        table.remove("providers");
        let mut list = Vec::new();
        for (id, provider) in old {
            let id = provider_id(&id);
            let Some(provider) = provider.as_object() else { continue };
            let mut new = Map::new();
            new.insert("id".into(), json!(id));
            let api_type = provider.get("api_type").and_then(Value::as_str).unwrap_or("anthropic");
            let toggle = provider.get("thinking_toggle").and_then(Value::as_str);
            let (api, vendor) = match (api_type, toggle) {
                ("anthropic", _) => ("anthropic", "anthropic"),
                ("openai_responses", _) => ("openai_responses", "openai"),
                (_, Some("deepseek")) => ("openai_chat", "deepseek"),
                (_, Some("enable_thinking")) => ("openai_chat", "qwen"),
                (_, Some("chat_template_kwargs")) => ("openai_chat", "vllm"),
                ("openai", _) => ("openai_chat", "openai"),
                _ => ("openai_chat", "generic"),
            };
            new.insert("api".into(), json!(api));
            new.insert("vendor".into(), json!(vendor));
            for key in ["base_url", "api_key_env", "models", "quota"] {
                if let Some(value) = provider.get(key).filter(|v| !v.is_null()) {
                    new.insert(key.into(), value.clone());
                }
            }
            let first_model = provider.get("models").and_then(Value::as_array).and_then(|m| m.first()).and_then(|m| m.as_str().or_else(|| m.get("id")?.as_str()));
            if let Some(strong) = provider.get("default_model").and_then(Value::as_str).or(first_model) {
                new.insert("tiers".into(), json!({"strong": strong}));
            }
            if let (Some(key), Some(store)) = (provider.get("api_key").and_then(Value::as_str).filter(|k| !k.is_empty()), keys) {
                if let Err(e) = store.set(&id, Some(key)) {
                    tracing::warn!(provider = %id, error = %e, "a provider's key was not moved to the key store");
                } else {
                    notes.push(format!("providers.{id}.api_key → the key store"));
                }
            }
            list.push(Value::Object(new));
        }
        if let Some(default) = default.as_ref().filter(|d| list.iter().any(|p| p["id"] == json!(d))) {
            let mut order = vec![json!(default)];
            order.extend(list.iter().map(|p| p["id"].clone()).filter(|id| id != &json!(default)));
            put(table, "model.order", Value::Array(order));
        }
        table.insert("providers".into(), Value::Array(list));
        notes.push("providers.<id> → providers[]".into());
    } else if default.is_some() {
        notes.push("default_provider: dropped (model.order)".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, value: Value) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, value.to_string()).unwrap();
    }

    fn settings(root: &Path) -> Value {
        read(&root.join("settings.json")).unwrap()
    }

    #[test]
    fn a_fresh_instance_starts_with_telemetry_off_and_a_choice_it_has_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        telemetry_off(dir.path()).unwrap();
        assert_eq!(settings(dir.path()), json!({"telemetry": {"enabled": false}}));
        write(&dir.path().join("settings.json"), json!({"telemetry": {"enabled": true}, "memory": {"enabled": false}}));
        telemetry_off(dir.path()).unwrap();
        assert_eq!(settings(dir.path()), json!({"telemetry": {"enabled": true}, "memory": {"enabled": false}}));
        std::fs::write(dir.path().join("settings.json"), "{ not json").unwrap();
        assert!(telemetry_off(dir.path()).is_err());
        assert_eq!(std::fs::read_to_string(dir.path().join("settings.json")).unwrap(), "{ not json");
    }

    #[test]
    fn the_command_sandbox_goes_off_in_the_hosts_sandbox_and_back() {
        let dir = tempfile::tempdir().unwrap();
        assert!(command_sandbox(dir.path(), true).unwrap());
        assert_eq!(settings(dir.path())["sandbox"]["enabled"], json!(false));
        assert!(!command_sandbox(dir.path(), true).unwrap());
        assert!(command_sandbox(dir.path(), false).unwrap());
        assert!(settings(dir.path())["sandbox"].get("enabled").is_none());
        engine_reaps(dir.path()).unwrap();
        assert_eq!(settings(dir.path())["sandbox"]["reap_on_close"], json!(true));
    }

    #[test]
    fn inherited_providers_follow_main_and_the_instances_own_stay() {
        let dir = tempfile::tempdir().unwrap();
        let (main, instance) = (dir.path().join("main"), dir.path().join("instance"));
        write(&instance.join("settings.json"), json!({
            "memory": {"enabled": true},
            "providers": [{"id": "mine", "api": "anthropic"}, {"id": "shared", "api": "anthropic", "base_url": "own"}],
        }));
        write(&main.join("settings.json"), json!({
            "providers": [{"id": "a", "api": "anthropic", "tiers": {"strong": "m"}}, {"id": "shared", "api": "anthropic", "base_url": "theirs"}],
            "model": {"order": ["a"]},
        }));
        assert!(inherit_providers(&main, &instance).unwrap());
        let s = settings(&instance);
        let ids: Vec<&str> = s["providers"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["mine", "shared", "a"]);
        assert_eq!(s["providers"][1]["base_url"], json!("own"), "the instance's own provider was overwritten");
        assert_eq!(s["model"]["order"], json!(["a"]));
        assert_eq!(s["memory"]["enabled"], json!(true));
        // Given a key for what it took from `main`, not for one of its own under the same id.
        let inherits = |p: &str| inherits_provider(&main, &instance, p).unwrap();
        assert_eq!((inherits("a"), inherits("shared"), inherits("mine"), inherits("other")), (true, false, false, false));

        write(&main.join("settings.json"), json!({"providers": []}));
        assert!(inherit_providers(&main, &instance).unwrap());
        let s = settings(&instance);
        let ids: Vec<&str> = s["providers"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["mine", "shared"]);
        assert!(s.get("model").is_none());
        assert!(!inherit_providers(&main, &instance).unwrap(), "nothing to change, and it changed");
        assert!(!inherits("a"), "`main` no longer has it");
    }

    #[test]
    fn a_file_written_before_0_4_is_moved_to_the_keys_the_engine_reads() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(&root.join("settings.json"), json!({
            "telemetry_enabled": false,
            "permission_mode": "acceptEdits",
            "permission_rules": [{"tool": "Bash", "action": "allow", "match": "git status:*"}, {"tool": "Write", "action": "deny"}],
            "sandbox": {"dangerously_disable_sandbox": true, "network_mode": "deny_all"},
            "mcp_servers": {"docs": {"command": "x"}, "pkgtools": {"url": "http://y"}},
            "mcp_enabled": {"docs": false},
            "instruction_file": "AGENTS.md",
            "default_provider": "Acme.AI",
            "providers": {"Acme.AI": {"api_type": "openai_compatible", "base_url": "https://acme", "default_model": "m-1", "thinking_toggle": "deepseek"}},
            "permissions": {"mode": "plan"},
        }));
        write(&root.join("settings.local.json"), json!({"providers": {"Acme.AI": {"api_key": "sk-1"}}}));
        write(&root.join(SERVERS_RECORD), json!({"mcp_servers": ["pkgtools"]}));
        write(&root.join("scenes").join("code").join("settings.json"), json!({"memory_enabled": false}));
        let keys = ProviderKeys::new(crate::keys::KeyPlace::File(root.join("keys.json")));

        let moved = migrate(root, Some(&keys)).unwrap();
        assert!(!moved.is_empty());
        let s = settings(root);
        assert_eq!(s["telemetry"], json!({"enabled": false}));
        // What the file already said in the new form wins.
        assert_eq!(s["permissions"]["mode"], json!("plan"));
        assert_eq!(s["permissions"]["allow"], json!(["Bash(git status:*)"]));
        assert_eq!(s["permissions"]["deny"], json!(["Write"]));
        assert_eq!(s["sandbox"], json!({"enabled": false, "network": {"mode": "deny_all"}}));
        assert_eq!(s["mcp"]["servers"], json!({"docs": {"command": "x", "enabled": false}}));
        assert_eq!(s["prompt"]["instruction_files"], json!(["AGENTS.md"]));
        assert_eq!(s["providers"], json!([{"id": "acme-ai", "api": "openai_chat", "vendor": "deepseek", "base_url": "https://acme", "tiers": {"strong": "m-1"}}]));
        assert_eq!(s["model"]["order"], json!(["acme-ai"]));
        assert_eq!(read(&root.join("scenes/code/settings.json")).unwrap(), json!({"memory": {"enabled": false}}));
        assert_eq!(keys.get("acme-ai").unwrap().as_deref(), Some("sk-1"));
        assert_eq!(read(&root.join("settings.local.json")).unwrap(), json!({}));
        assert!(!root.join(SERVERS_RECORD).exists());

        // Once: nothing old is left, and nothing is written.
        assert!(migrate(root, Some(&keys)).unwrap().is_empty());
    }
}
