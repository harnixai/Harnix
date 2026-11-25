//! `harnix.diagnostics.bundle`: everything a bug report needs, as one JSON the person saves and
//! attaches (settings → diagnostics). It leaves the machine only when they send it, so it is
//! reduced first: a secret in the profile stays as the reference it was written as (`$NAME`,
//! `env:NAME`) or goes, and a local path — a project's root, the profile's files — is replaced by
//! its hash, which still says "the same one" across the bundle.

use std::sync::{Arc, OnceLock};

use harnix_contract::RpcError;
use harnix_kernel::{CallContext, Handler, Rpc};
use serde_json::{json, Map, Value};

use crate::gate::Diagnostics;

/// Lines of the extension log, and audit entries, when the call names no count.
const DEFAULT_N: u64 = 200;
/// The most of either one bundle holds.
const MAX_N: u64 = 1000;

/// What stands where a secret was.
pub(crate) const REDACTED: &str = "<redacted>";

/// A key names a secret when it says so; `*_env`, `*_ref` and `*_var` name where one is kept,
/// which is the reference.
fn is_secret_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    if ["_env", "_ref", "_var", "_file"].iter().any(|s| k.ends_with(s)) {
        return false;
    }
    ["token", "secret", "password", "passwd", "credential", "authorization", "private_key", "apikey", "api_key", "cookie"]
        .iter()
        .any(|w| k.contains(w))
        || k == "key"
        || k.ends_with("_key")
}

/// A value that points at a secret rather than holding it.
fn is_reference(value: &str) -> bool {
    ["$", "env:", "file:", "keychain:", "vault:"].iter().any(|p| value.starts_with(p))
}

/// FNV-1a over 64 bits: enough to tell two paths apart in one bundle, and no way back.
fn hash(text: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("path:{h:016x}")
}

/// Whether a word is a local path: absolute or under the home directory, with at least one more
/// separator, so a lone `/` or a route like `/upload` is not one.
fn is_path(word: &str) -> bool {
    let bytes = word.as_bytes();
    let rooted = word.starts_with('/') || word.starts_with("~/") || (bytes.len() > 3 && bytes[1] == b':' && bytes[2] == b'\\' && bytes[0].is_ascii_alphabetic());
    rooted && word.matches(['/', '\\']).count() >= 2
}

/// One string: a path becomes its hash; in running text, each path in it does.
fn clean_text(text: &str) -> String {
    if is_path(text) {
        return hash(text);
    }
    if !text.contains(['/', '\\']) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let (word, tail) = rest.split_at(end);
        let trimmed = word.trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | ',' | ';' | ')' | '(' | '[' | ']'));
        match (is_path(trimmed), word.find(trimmed)) {
            (true, Some(at)) => {
                out.push_str(&word[..at]);
                out.push_str(&hash(trimmed));
                out.push_str(&word[at + trimmed.len()..]);
            }
            _ => out.push_str(word),
        }
        let space = tail.len() - tail.trim_start().len();
        out.push_str(&tail[..space]);
        rest = &tail[space..];
    }
    out
}

/// The value with every secret reduced to its reference (or [`REDACTED`]) and every local path to
/// its hash, at any depth.
pub(crate) fn redact(value: Value) -> Value {
    match value {
        Value::String(s) => Value::String(clean_text(&s)),
        Value::Array(items) => Value::Array(items.into_iter().map(redact).collect()),
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, v)| {
                    let v = match v {
                        Value::String(s) if is_secret_key(&key) => Value::String(if is_reference(&s) { s } else { REDACTED.to_string() }),
                        other => redact(other),
                    };
                    (key, v)
                })
                .collect::<Map<_, _>>(),
        ),
        other => other,
    }
}

/// The resolved profile as the bundle tells it, redacted.
pub(crate) fn profile_value(profile: &crate::profile::Profile) -> Value {
    let to = |v: &dyn erased::Ser| v.value();
    redact(json!({
        "engine": to(&profile.instances.engine),
        "instances": to(&profile.instances.instances),
        "instance_templates": to(&profile.instances.instance_templates),
        "transport": to(&profile.transport),
        "brand": to(&profile.brand),
        "shell": to(&profile.shell),
        "ui": to(&profile.ui),
        "extensions": to(&profile.extensions),
        "dev": to(&profile.dev),
        "ext": profile.ext,
    }))
}

mod erased {
    pub trait Ser {
        fn value(&self) -> serde_json::Value;
    }
    impl<T: serde::Serialize> Ser for T {
        fn value(&self) -> serde_json::Value {
            serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
        }
    }
}

/// `harnix.diagnostics.bundle {lines?, audit?, attached?}`: `attached` is an object of parts the
/// caller gathered itself (settings → diagnostics brings the engine's doctor and the packages list).
pub(crate) struct Bundle(pub Arc<OnceLock<Arc<Diagnostics>>>);

#[async_trait::async_trait]
impl Handler for Bundle {
    async fn call(&self, _cx: CallContext, params: Value) -> Rpc<Value> {
        let diagnostics = self
            .0
            .get()
            .cloned()
            .ok_or_else(|| RpcError::new(harnix_contract::codes::INTERNAL_ERROR, "the diagnostics are not up yet"))?;
        let count = |key: &str| params.get(key).and_then(Value::as_u64).unwrap_or(DEFAULT_N).clamp(1, MAX_N) as usize;
        let attached = match params.get("attached") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(parts)) => parts.clone(),
            Some(_) => return Err(RpcError::invalid_params("attached is an object of named parts")),
        };
        Ok(redact(diagnostics.bundle(count("lines"), count("audit"), attached).await))
    }
}

impl Diagnostics {
    /// The bundle, before it is redacted: what the skeleton itself knows. What the engine and the
    /// extensions say (the engine's doctor, the installed packages) is not asked from here — the
    /// skeleton names no engine or extension method — but brought by the caller as `attached`,
    /// and reduced with the rest.
    async fn bundle(&self, lines: usize, audit: usize, attached: Map<String, Value>) -> Value {
        let router = self.router();
        let log = crate::ext_log::LOG.read(&crate::ext_log::Query { limit: lines, ..Default::default() });
        let entries = router.as_ref().map(|r| r.audit().recent(audit)).unwrap_or_default();
        json!({
            "bundle": 1,
            "generated_at_ms": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0),
            "versions": self.versions(),
            "diagnostics": self.report(),
            "extension_log": log,
            "audit": entries,
            "profile": self.profile.get().cloned().unwrap_or(Value::Null),
            "attached": attached,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A secret in a section is its reference or nothing; a path is its hash, the same one each
    /// time it appears; what is neither is as it was.
    #[test]
    fn secrets_become_references_and_paths_hashes() {
        let out = redact(json!({
            "api_key": "sk-live-123",
            "api_key_env": "ANTHROPIC_API_KEY",
            "token": "$HARNIX_TOKEN",
            "nested": {"password": "hunter2", "list": [{"client_secret": "x"}]},
            "project_root": "/Users/me/work/acme",
            "other": "/Users/me/work/acme",
            "route": "/upload",
            "note": "opened \"/Users/me/work/acme\" and /upload, then (~/notes/a.txt)",
            "max_tokens": 1024,
            "model": "claude-sonnet",
        }));
        assert_eq!(out["api_key"], REDACTED);
        assert_eq!(out["api_key_env"], "ANTHROPIC_API_KEY");
        assert_eq!(out["token"], "$HARNIX_TOKEN");
        assert_eq!(out["nested"]["password"], REDACTED);
        assert_eq!(out["nested"]["list"][0]["client_secret"], REDACTED);
        let root = out["project_root"].as_str().unwrap();
        assert!(root.starts_with("path:") && !root.contains("Users"));
        assert_eq!(out["other"], out["project_root"]);
        assert_eq!(out["route"], "/upload");
        let note = out["note"].as_str().unwrap();
        assert!(!note.contains("Users") && !note.contains("notes"), "{note}");
        assert!(note.contains(root) && note.contains("/upload"), "{note}");
        assert_eq!(out["max_tokens"], 1024);
        assert_eq!(out["model"], "claude-sonnet");
        assert!(!out.to_string().contains("hunter2"));
    }

    /// What the caller attached is reduced like the rest: the doctor's paths and a package's key.
    #[test]
    fn attached_parts_are_reduced_too() {
        let out = redact(json!({"attached": {
            "doctor": {"settings_tiers": [{"path": "/Users/me/.agix/settings.json"}]},
            "packages": [{"id": "acme", "config": {"api_key": "sk-2"}}],
        }}))
        .to_string();
        assert!(!out.contains("/Users/me") && !out.contains("sk-2"), "{out}");
    }

    #[test]
    fn a_profile_with_a_secret_in_an_extension_section_is_reduced() {
        let profile = crate::profile::Profile::parse("[ext.acme]\napi_key = \"sk-1\"\nroot = \"/data/acme/x\"\n").unwrap();
        let out = profile_value(&profile).to_string();
        assert!(!out.contains("sk-1") && !out.contains("/data/acme"), "{out}");
        assert!(out.contains(REDACTED));
    }
}
