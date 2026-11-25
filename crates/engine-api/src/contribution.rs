//! What an extension gives an instance's engine.

use std::sync::Arc;

use crate::gate::PromptGate;
use crate::provider::ToolProvider;
use crate::scene::SceneLayer;

/// Scenes, tool providers, prompt gates and agent packages: what one extension, or several
/// gathered in order, give an engine.
#[non_exhaustive]
#[derive(Default, Clone)]
pub struct EngineContribution {
    scenes: Vec<SceneLayer>,
    providers: Vec<Arc<dyn ToolProvider>>,
    prompt_gates: Vec<Arc<dyn PromptGate>>,
    packages: Vec<AgentPackage>,
}

/// An extension's own Agix plugin: its Agent part, as files — a `plugin.toml` and what it names
/// (skills, agent types, scripts, commands, functions). The host writes them out and the engine
/// loads them as the host's own plugin at its start: listed with `source: "host"`, not to be
/// uninstalled or switched off over the protocol, in place of an installed plugin of the same
/// name. Everything in it is the engine's to read, check and disclose, as for any plugin; a
/// section the engine does not read is the host's, `x-` prefixed.
///
/// It reaches every session of the instance; changing it takes the instance's next start.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentPackage {
    name: String,
    files: Vec<(String, Vec<u8>)>,
}

impl AgentPackage {
    /// A package named `name`: its directory's name, and what its `plugin.toml` says
    /// (`[plugin] name`). Lowercase letters, digits, `-` and `_`.
    pub fn new(name: &str) -> Self {
        Self { name: name.to_string(), files: Vec::new() }
    }

    /// A file of it, at `path` under the package's root (`plugin.toml`, `skills/review/SKILL.md`,
    /// `commands/check.js`). Relative, of plain names: no `..`, no root.
    pub fn file(mut self, path: &str, contents: impl Into<Vec<u8>>) -> Self {
        self.files.push((path.to_string(), contents.into()));
        self
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn files(&self) -> &[(String, Vec<u8>)] {
        &self.files
    }

    /// What is wrong with it, if anything: a name or a path the host would not write.
    pub fn problem(&self) -> Option<String> {
        let name_ok = !self.name.is_empty()
            && self.name.len() <= 64
            && self.name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'));
        if !name_ok {
            return Some(format!("agent package `{}`: a name of lowercase letters, digits, `-` and `_`", self.name));
        }
        if !self.files.iter().any(|(p, _)| p == "plugin.toml") {
            return Some(format!("agent package `{}` has no plugin.toml", self.name));
        }
        for (path, _) in &self.files {
            let plain = std::path::Path::new(path)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)));
            if path.is_empty() || !plain {
                return Some(format!("agent package `{}`: `{path}` is not a relative path of plain names", self.name));
            }
        }
        None
    }
}

impl EngineContribution {
    pub fn new() -> Self {
        Self::default()
    }

    /// A scene beyond the engine's own, for a session to be created on.
    pub fn scene(&mut self, layer: SceneLayer) -> &mut Self {
        self.scenes.push(layer);
        self
    }

    /// Tools (and hooks) for every session the instance builds, delegates included.
    pub fn provider(&mut self, provider: Arc<dyn ToolProvider>) -> &mut Self {
        self.providers.push(provider);
        self
    }

    /// A gate on every message to every session the instance builds.
    pub fn prompt_gate(&mut self, gate: Arc<dyn PromptGate>) -> &mut Self {
        self.prompt_gates.push(gate);
        self
    }

    /// The extension's own Agix plugin, loaded by the engine at its start ([`AgentPackage`]).
    pub fn agent_package(&mut self, package: AgentPackage) -> &mut Self {
        self.packages.push(package);
        self
    }

    pub fn agent_packages(&self) -> &[AgentPackage] {
        &self.packages
    }

    pub fn scenes(&self) -> &[SceneLayer] {
        &self.scenes
    }

    pub fn providers(&self) -> &[Arc<dyn ToolProvider>] {
        &self.providers
    }

    pub fn prompt_gates(&self) -> &[Arc<dyn PromptGate>] {
        &self.prompt_gates
    }
}

impl std::fmt::Debug for EngineContribution {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineContribution")
            .field("scenes", &self.scenes.iter().map(|s| s.id().to_string()).collect::<Vec<_>>())
            .field("providers", &self.providers.iter().map(|p| p.name().to_string()).collect::<Vec<_>>())
            .field("prompt_gates", &self.prompt_gates.len())
            .field("agent_packages", &self.packages.iter().map(|p| p.name().to_string()).collect::<Vec<_>>())
            .finish()
    }
}
