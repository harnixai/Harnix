//! `[[tool]]`: what a component provides as tools, and the rules that keep them apart (names the
//! engine takes, none shared with a built-in's, a package's own distinct).

use serde::Deserialize;

use super::{toml_to_json, Error, Manifest, MANIFEST};

/// One `[[tool]]`: a tool the component provides, as a session sees it (`ext__<id>__<name>`).
///
/// The manifest is the authority: it is what the installer shows and what the host registers, and a
/// component that lists other tools is refused rather than believed.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    /// Letters, digits, `_` and `-`; unique among the package's.
    pub name: String,
    /// One line: it ships in the model's tool list on every call.
    pub description: String,
    /// The long usage guide, fetched on demand rather than sent every turn.
    #[serde(default)]
    pub doc: Option<String>,
    /// JSON Schema of the tool's input, written as TOML.
    pub input_schema: toml::Value,
    /// Declared for scheduling only: the host does not relax permissions for it.
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub concurrency_safe: bool,
}

impl Tool {
    /// The input schema as the JSON text the component's `tool-def` carries.
    pub fn input_schema_json(&self) -> String {
        toml_to_json(&self.input_schema).to_string()
    }
}

impl Manifest {
    pub(super) fn check_tools(&self) -> Result<(), Error> {
        if !self.tools.is_empty() && self.component.is_none() {
            return Err(format!("{MANIFEST}: `[[tool]]` is a component's: this one has none"));
        }
        let mut seen = std::collections::BTreeMap::new();
        for tool in &self.tools {
            let full = crate::tool_name(&self.package.id, &tool.name);
            let name_ok = !tool.name.is_empty()
                && tool.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                && crate::engine_tool_name(&full);
            if !name_ok {
                return Err(format!(
                    "{MANIFEST}: the tool `{}` cannot be offered: a tool's name is letters, digits, \
                     `_` and `-`, `{full}` at most 64 characters",
                    tool.name
                ));
            }
            if let Some(first) = seen.insert(full.clone(), tool.name.as_str()) {
                return Err(format!(
                    "{MANIFEST}: the tools `{first}` and `{}` are both `{full}` in a session",
                    tool.name
                ));
            }
            if tool.description.trim().is_empty() || tool.description.contains('\n') {
                return Err(format!(
                    "{MANIFEST}: the tool `{}`'s `description` is one line",
                    tool.name
                ));
            }
            let schema = toml_to_json(&tool.input_schema);
            if !schema.is_object() || jsonschema::meta::validate(&schema).is_err() {
                return Err(format!(
                    "{MANIFEST}: the tool `{}`'s `input_schema` is not a JSON Schema object",
                    tool.name
                ));
            }
        }
        Ok(())
    }

    /// The names of the tools it declares.
    pub fn tool_names(&self) -> Vec<String> {
        self.tools.iter().map(|t| t.name.clone()).collect()
    }
}
