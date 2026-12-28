//! Reading a manifest's text: the sections, each parsed in its own terms, then checked
//! ([`Manifest::check`]); and the small readers `[config]` and the profile's overrides share.

use std::collections::BTreeMap;

use serde_json::Value;

use super::*;

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, Error> {
        let table: toml::Table = text.parse().map_err(|e: toml::de::Error| {
            format!("{MANIFEST} is not valid TOML: {}", e.message())
        })?;
        for key in table.keys() {
            if !SECTIONS.contains(&key.as_str()) {
                return Err(format!(
                    "{MANIFEST}: unknown section `{key}` (a package has: {})",
                    SECTIONS.join(", ")
                ));
            }
        }
        if let Some(caps) = table.get("capabilities") {
            let caps = caps
                .as_table()
                .ok_or_else(|| format!("{MANIFEST}: `capabilities` is a table"))?;
            for key in caps.keys() {
                if !CAPABILITIES.contains(&key.as_str()) {
                    return Err(format!(
                        "{MANIFEST}: unknown capability `{key}` — a package may ask for {} and nothing else",
                        CAPABILITIES.join(", ")
                    ));
                }
            }
        }

        let section = |name: &str| -> Option<toml::Value> { table.get(name).cloned() };
        let package: PackageMeta = match section("extension") {
            Some(v) => v.try_into().map_err(|e| field_error("extension", e))?,
            None => return Err(format!("{MANIFEST}: `[extension]` is missing")),
        };
        let capabilities: Capabilities = match section("capabilities") {
            Some(v) => v.try_into().map_err(|e| field_error("capabilities", e))?,
            None => Capabilities::default(),
        };
        let components: Vec<Component> = match section("component") {
            Some(v) => v.try_into().map_err(|e| field_error("[component]]", e))?,
            None => Vec::new(),
        };
        if components.len() > 1 {
            return Err(format!(
                "{MANIFEST}: a package has one component; this one declares {}",
                components.len()
            ));
        }
        let config = match section("config") {
            Some(toml::Value::Table(t)) => toml_to_json(&toml::Value::Table(t)),
            Some(_) => return Err(format!("{MANIFEST}: `config` is a table")),
            None => Value::Object(Default::default()),
        };
        let ui: Vec<UiEntry> = match section("ui") {
            Some(v) => v.try_into().map_err(|e| field_error("[ui]]", e))?,
            None => Vec::new(),
        };
        let agent: Agent = match section("agent") {
            Some(v) => v.try_into().map_err(|e| field_error("agent", e))?,
            None => Agent::default(),
        };
        let tools: Vec<Tool> = match section("tool") {
            Some(v) => v.try_into().map_err(|e| field_error("[tool]]", e))?,
            None => Vec::new(),
        };
        let methods: Vec<Method> = match section("method") {
            Some(v) => v.try_into().map_err(|e| field_error("[method]]", e))?,
            None => Vec::new(),
        };
        let topics: Vec<Topic> = match section("topic") {
            Some(v) => v.try_into().map_err(|e| field_error("[topic]]", e))?,
            None => Vec::new(),
        };
        let spaces: Vec<Space> = match section("space") {
            Some(v) => v.try_into().map_err(|e| field_error("[space]]", e))?,
            None => Vec::new(),
        };
        let inline = match section("inline") {
            Some(v) => Inline::read(&v)?,
            None => Inline::default(),
        };
        let interface: Interface = match section("interface") {
            Some(v) => v.try_into().map_err(|e| field_error("interface", e))?,
            None => Interface::default(),
        };
        let surfaces: Vec<Surface> = match section("surface") {
            Some(v) => v.try_into().map_err(|e| field_error("[surface]]", e))?,
            None => Vec::new(),
        };
        let backend: Backend = match section("backend") {
            Some(v) => v.try_into().map_err(|e| field_error("backend", e))?,
            None => Backend::default(),
        };
        let events: Events = match section("events") {
            Some(v) => v.try_into().map_err(|e| field_error("events", e))?,
            None => Events::default(),
        };
        let routes: Vec<Route> = match section("route") {
            Some(v) => v.try_into().map_err(|e| field_error("[route]]", e))?,
            None => Vec::new(),
        };
        let sidecars = match section("sidecar") {
            Some(v) => v.try_into().map_err(|e| field_error("[sidecar]", e))?,
            None => Vec::new(),
        };
        let manifest = Manifest {
            sidecars,
            package,
            capabilities,
            component: components.into_iter().next(),
            tools,
            config,
            ui,
            agent,
            methods,
            topics,
            spaces,
            inline,
            interface,
            surfaces,
            backend,
            events,
            routes,
        };
        manifest.check()?;
        Ok(manifest)
    }

    /// `[config]`, with `overrides` set over it key by key.
    pub fn config_with(&self, overrides: Option<&Value>) -> Value {
        let mut config = self.config.clone();
        if let (Some(Value::Object(over)), Value::Object(base)) = (overrides, &mut config) {
            for (k, v) in over {
                base.insert(k.clone(), v.clone());
            }
        }
        config
    }
}

fn field_error(section: &str, e: toml::de::Error) -> Error {
    format!("{MANIFEST}: in `[{section}]`: {}", e.message().trim())
}

pub(crate) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-'))
}

/// A method or topic name: dot-separated segments of letters, digits, `_` and `-`.
pub(crate) fn valid_dotted(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.split('.').all(|s| {
            !s.is_empty()
                && s
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        })
}

pub(super) fn valid_version(v: &str) -> bool {
    let (core, pre) = match v.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (v, None),
    };
    let numbers: Vec<&str> = core.split('.').collect();
    numbers.len() == 3
        && numbers
            .iter()
            .all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        && pre.is_none_or(|p| {
            !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
        })
        && v.len() <= 64
}

/// A relative path with no `..`, no root, no empty segment, and no control character: a name
/// that reads as one line wherever it is written — in the signatures' payload above all, where a
/// line break in a name would make it two entries (`signature.rs`).
pub fn safe_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|s| !s.is_empty() && s != "." && s != "..")
}

pub fn toml_to_json(v: &toml::Value) -> Value {
    match v {
        toml::Value::String(s) => Value::String(s.clone()),
        toml::Value::Integer(i) => Value::from(*i),
        toml::Value::Float(f) => serde_json::Number::from_f64(*f)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        toml::Value::Boolean(b) => Value::Bool(*b),
        toml::Value::Datetime(d) => Value::String(d.to_string()),
        toml::Value::Array(a) => Value::Array(a.iter().map(toml_to_json).collect()),
        toml::Value::Table(t) => Value::Object(
            t.iter()
                .map(|(k, v)| (k.clone(), toml_to_json(v)))
                .collect::<serde_json::Map<_, _>>(),
        ),
    }
}

/// The overrides for one package from the profile's `[ext."<package id>"]`.
pub fn overrides_for(config: &BTreeMap<String, toml::Value>, id: &str) -> Option<Value> {
    config.get(id).map(toml_to_json)
}
