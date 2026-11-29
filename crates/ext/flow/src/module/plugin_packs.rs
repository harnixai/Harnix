//! Flow packs carried by Agix plugins.
//!
//! A plugin says where its pack is in a section of its `plugin.toml` that the engine ignores:
//!
//! ```toml
//! [x-harnix-flows]
//! dir = "flows"     # under the plugin's root; flows/, skills/, rules/ … as `DirPacks` reads
//! governed = true   # or a list of its flows' names; false by default
//! [x-harnix-flows.gates]  # checks its functions judge, and program steps they do (`plugin_gates.rs`)
//! lint = "acme.lint"
//! [x-harnix-flows.steps]
//! publish = { function = "acme.publish", timeout = "5m" }
//! ```
//!
//! A governed flow is the plugin's to say: a project's own of the same name does not hide it, none
//! is saved over it, and a run of it cannot be forced past its conditions. A plugin may bring gates
//! and steps with no pack of its own (no `dir`).
//!
//! The engine says where each plugin is unpacked (`engine.plugin.list`, `root`), and this reads
//! the section from there, so the engine's cache layout stays the engine's. Extensions' own
//! plugins (listed with `source: "host"`) are covered by the same list.
//!
//! The list is asked again at start, at most every [`RECHECK`] when packs are read, and every
//! [`POLL`] in the background, because nothing is published when the installed set changes. A
//! plugin that was disabled or uninstalled drops out of the packs on the next read.

use std::path::{Component, Path};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};

use super::plugin_gates::{PluginMap, Provided, Target};
use super::state::Shared;
use super::{publish, FLOW_INSTANCE};
use crate::kernel::host::{Governed, PluginPack};

/// How long a plugin list is trusted when packs are read.
const RECHECK: Duration = Duration::from_secs(5);
/// How often the list is asked for with nobody reading, so the flow space follows installs.
const POLL: Duration = Duration::from_secs(30);

#[derive(Debug, Default, Deserialize)]
struct Sections {
    #[serde(default, rename = "x-harnix-flows")]
    flows: Option<FlowsSection>,
}

#[derive(Debug, Deserialize)]
struct FlowsSection {
    #[serde(default)]
    dir: Option<String>,
    #[serde(default)]
    governed: Governed,
    #[serde(default)]
    gates: std::collections::BTreeMap<String, Target>,
    #[serde(default)]
    steps: std::collections::BTreeMap<String, Target>,
}

/// What a plugin's `[x-harnix-flows]` brings: its pack, its gates and steps.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Mount {
    pub pack: Option<PluginPack>,
    pub provided: Provided,
}

/// What a plugin's `plugin.toml` brings. `None` when it has no `[x-harnix-flows]` or the section
/// is not readable; no pack when `dir` is absent, absolute or climbs out of the root: a plugin may
/// not point the flow packs at files it does not carry.
pub(crate) fn plugin_mount(manifest: &str, root: &Path, plugin: &str) -> Option<Mount> {
    let sections: Sections = match toml::from_str(manifest) {
        Ok(s) => s,
        Err(e) => {
            if manifest.contains("[x-harnix-flows") {
                tracing::warn!(plugin, error = %e, "[x-harnix-flows] is not readable; its flow packs, gates and steps are not mounted");
            }
            return None;
        }
    };
    let section = sections.flows?;
    let provided = Provided { gates: section.gates, steps: section.steps };
    let Some(dir) = section.dir else {
        return Some(Mount { pack: None, provided });
    };
    let rel = Path::new(&dir);
    let inside = !dir.trim().is_empty()
        && rel.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if !inside {
        tracing::warn!(plugin, dir, "[x-harnix-flows] dir must be a relative path inside the plugin; its flow packs are not mounted");
        return Some(Mount { pack: None, provided });
    }
    Some(Mount { pack: Some(PluginPack::new(plugin, root.join(rel)).governed(section.governed)), provided })
}

/// The pack a plugin's `plugin.toml` names, its directory under `root` ([`plugin_mount`]).
#[cfg(test)]
pub(crate) fn plugin_pack(manifest: &str, root: &Path, plugin: &str) -> Option<PluginPack> {
    plugin_mount(manifest, root, plugin)?.pack
}

/// What to mount for what `engine.plugin.list` answered: each enabled plugin with a section, by
/// name.
pub(crate) fn mounts(listed: &Value) -> Vec<(String, Mount)> {
    let mut out = vec![];
    for entry in listed.get("plugins").and_then(Value::as_array).map_or(&[][..], |v| v) {
        let get = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default();
        let (name, root) = (get("name"), get("root"));
        if name.is_empty() || root.is_empty() || !entry.get("enabled").and_then(Value::as_bool).unwrap_or(true) {
            continue;
        }
        let root = Path::new(root);
        let Ok(text) = std::fs::read_to_string(root.join("plugin.toml")) else {
            continue;
        };
        if let Some(m) = plugin_mount(&text, root, name) {
            out.push((name.to_string(), m));
        }
    }
    out
}

/// The packs of what is mounted.
pub(crate) fn packs_of(mounted: &[(String, Mount)]) -> Vec<PluginPack> {
    mounted.iter().filter_map(|(_, m)| m.pack.clone()).collect()
}

/// The gates and steps of what is mounted.
pub(crate) fn map_of(mounted: &[(String, Mount)]) -> PluginMap {
    let provided: Vec<(String, Provided)> = mounted.iter().map(|(n, m)| (n.clone(), m.provided.clone())).collect();
    PluginMap::build(&provided)
}

/// Time of the last list and what it mounted.
#[derive(Default)]
pub(crate) struct Seen {
    at: Option<Instant>,
    mounted: Vec<(String, Mount)>,
}

impl Shared {
    /// Ask for the plugins again unless that was done a moment ago, and mount their packs. The
    /// defs topic is published again when what is mounted changed. A list that cannot be had
    /// leaves what was mounted as it was.
    pub(crate) async fn refresh_plugins(self: &Arc<Self>) {
        self.refresh_plugins_within(RECHECK).await;
    }

    async fn refresh_plugins_within(self: &Arc<Self>, ttl: Duration) {
        let (Some(cx), Some(engine)) = (self.cx.get(), self.engine.get()) else {
            return;
        };
        let mut seen = self.plugin_seen.lock().await;
        if seen.at.is_some_and(|t| t.elapsed() < ttl) {
            return;
        }
        seen.at = Some(Instant::now());
        let listed = match cx.call("engine.plugin.list", json!({"instance": FLOW_INSTANCE})).await {
            Ok(v) => v,
            Err(e) => {
                tracing::debug!(error = %e.message, "plugins not listed; their flow packs stay as they were");
                return;
            }
        };
        let mounted = mounts(&listed);
        if mounted == seen.mounted {
            return;
        }
        // The names first: a flow that names a plugin's gate validates once it is mounted.
        *self.plugin_map.write().unwrap_or_else(|p| p.into_inner()) = map_of(&mounted);
        engine.packs().set_plugins(packs_of(&mounted));
        seen.mounted = mounted;
        drop(seen);
        publish::publish_defs(self).await;
    }
}

/// Keep the mounts current while the extension runs.
pub(crate) async fn follow(sh: Arc<Shared>) {
    loop {
        sh.refresh_plugins_within(POLL).await;
        tokio::time::sleep(POLL).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn pack(dir: &Path) {
        std::fs::create_dir_all(dir.join("flows")).unwrap();
        std::fs::write(dir.join("flows/p.yaml"), "name: p\nstations: [{id: a, exit: [{kind: confirm}]}]").unwrap();
    }

    fn pack_dir(manifest: &str, root: &Path, plugin: &str) -> Option<PathBuf> {
        plugin_pack(manifest, root, plugin).map(|p| p.dir)
    }

    #[test]
    fn the_section_names_a_directory_under_the_root() {
        let root = Path::new("/plugins/acme");
        let text = "[plugin]\nname = \"acme\"\n\n[x-harnix-flows]\ndir = \"flows\"\n";
        assert_eq!(plugin_pack(text, root, "acme"), Some(PluginPack::new("acme", root.join("flows"))));
        assert_eq!(pack_dir("[plugin]\nname = \"acme\"\n", root, "acme"), None);
        assert_eq!(pack_dir("not toml [", root, "acme"), None);
    }

    /// What the plugin governs: all its flows, some of them, or none.
    #[test]
    fn the_section_says_which_flows_the_plugin_governs() {
        let root = Path::new("/plugins/acme");
        let governed = |g: &str| plugin_pack(&format!("[x-harnix-flows]\ndir = \"flows\"\ngoverned = {g}\n"), root, "acme").map(|p| p.governed);
        assert_eq!(governed("true"), Some(Governed::All));
        assert_eq!(governed("false"), Some(Governed::No));
        assert_eq!(governed("[\"release\"]"), Some(Governed::Only(["release".to_string()].into())));
        assert_eq!(governed("3"), None, "not a way to say it");
        // Fields to come in the section are not this one's to refuse.
        let more = "[x-harnix-flows]\ndir = \"flows\"\nlater = 1\n";
        assert_eq!(pack_dir(more, root, "acme"), Some(root.join("flows")));
    }

    /// The section's gates and steps, with or without a pack.
    #[test]
    fn the_section_names_the_plugins_gates_and_steps() {
        let root = Path::new("/plugins/acme");
        let text = "[x-harnix-flows]\ndir = \"flows\"\n[x-harnix-flows.gates]\nlint = \"acme.lint\"\ntests = { function = \"acme.tests\", runs_commands = true, timeout = \"8m\" }\n[x-harnix-flows.steps]\nship = \"acme.ship\"\n";
        let m = plugin_mount(text, root, "acme").unwrap();
        assert_eq!(m.pack, Some(PluginPack::new("acme", root.join("flows"))));
        assert_eq!(m.provided.gates["lint"], Target::Function("acme.lint".into()));
        assert!(matches!(&m.provided.gates["tests"], Target::Full { runs_commands: true, .. }));
        assert_eq!(m.provided.steps["ship"], Target::Function("acme.ship".into()));
        let no_pack = plugin_mount("[x-harnix-flows.gates]\nlint = \"acme.lint\"\n", root, "acme").unwrap();
        assert!(no_pack.pack.is_none() && no_pack.provided.gates.contains_key("lint"));
        let map = map_of(&[("acme".into(), m)]);
        assert_eq!((map.gates["lint"].function.as_str(), map.gates["tests"].writes), ("acme.lint", true));
    }

    #[test]
    fn a_directory_that_leaves_the_root_is_refused() {
        let root = Path::new("/plugins/acme");
        for dir in ["../other", "a/../../b", "/etc", ""] {
            let text = format!("[x-harnix-flows]\ndir = \"{dir}\"\n");
            assert_eq!(pack_dir(&text, root, "acme"), None, "{dir:?}");
        }
    }

    #[test]
    fn enabled_plugins_with_a_pack_are_mounted_and_offered_as_theirs() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b, c, d) = (tmp.path().join("a"), tmp.path().join("b"), tmp.path().join("c"), tmp.path().join("d"));
        for (root, name, extra) in [(&a, "acme", "[x-harnix-flows]\ndir = \"packs\"\n"), (&b, "off", "[x-harnix-flows]\ndir = \"packs\"\n"), (&c, "plain", ""), (&d, "evil", "[x-harnix-flows]\ndir = \"..\"\n")] {
            std::fs::create_dir_all(root).unwrap();
            std::fs::write(root.join("plugin.toml"), format!("[plugin]\nname = \"{name}\"\n{extra}")).unwrap();
            pack(&root.join("packs"));
        }
        let listed = json!({"plugins": [
            {"name": "acme", "version": "1", "enabled": true, "source": "installed", "root": a},
            {"name": "off", "version": "1", "enabled": false, "source": "installed", "root": b},
            {"name": "plain", "version": "1", "enabled": true, "source": "host", "root": c},
            {"name": "evil", "version": "1", "enabled": true, "source": "installed", "root": d},
            {"name": "noroot", "version": "1", "enabled": true},
        ]});
        let mounted = packs_of(&mounts(&listed));
        assert_eq!(mounted, vec![PluginPack::new("acme", a.join("packs"))]);

        use crate::Packs;
        let packs = crate::DirPacks::new(Vec::<PathBuf>::new());
        assert!(packs.flows().is_empty());
        packs.set_plugins(mounted);
        assert_eq!(packs.flows(), ["p"]);
        assert_eq!(packs.source("p").as_deref(), Some("acme"));
        packs.set_plugins(vec![]);
        assert!(packs.flows().is_empty(), "a plugin that is gone takes its flows off offer");
    }
}
