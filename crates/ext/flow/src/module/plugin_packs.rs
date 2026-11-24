//! Flow packs carried by Agix plugins.
//!
//! A plugin says where its pack is in a section of its `plugin.toml` that the engine ignores:
//!
//! ```toml
//! [x-harnix-flows]
//! dir = "flows"     # under the plugin's root; flows/, skills/, rules/ … as `DirPacks` reads
//! ```
//!
//! The engine says where each plugin is unpacked (`engine.plugin.list`, `root`), and this reads
//! the section from there, so the engine's cache layout stays the engine's. Extensions' own
//! plugins (listed with `source: "host"`) are covered by the same list.
//!
//! The list is asked again at start, at most every [`RECHECK`] when packs are read, and every
//! [`POLL`] in the background, because nothing is published when the installed set changes. A
//! plugin that was disabled or uninstalled drops out of the packs on the next read.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};

use super::state::Shared;
use super::{publish, FLOW_INSTANCE};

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
    dir: String,
}

/// The pack directory a plugin's `plugin.toml` names, under `root`. `None` when it has no
/// `[x-harnix-flows]`, when the section is not readable, or when `dir` is absolute or climbs out
/// of the root: a plugin may not point the flow packs at files it does not carry.
pub(crate) fn pack_dir(manifest: &str, root: &Path, plugin: &str) -> Option<PathBuf> {
    let sections: Sections = match toml::from_str(manifest) {
        Ok(s) => s,
        Err(_) => return None,
    };
    let dir = sections.flows?.dir;
    let rel = Path::new(&dir);
    let inside = !dir.trim().is_empty()
        && rel.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if !inside {
        tracing::warn!(plugin, dir, "[x-harnix-flows] dir must be a relative path inside the plugin; its flow packs are not mounted");
        return None;
    }
    Some(root.join(rel))
}

/// The packs to mount for what `engine.plugin.list` answered: each enabled plugin that carries a
/// pack, as (plugin name, directory).
pub(crate) fn mounts(listed: &Value) -> Vec<(String, PathBuf)> {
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
        if let Some(dir) = pack_dir(&text, root, name) {
            out.push((name.to_string(), dir));
        }
    }
    out
}

/// Time of the last list and what it mounted.
#[derive(Default)]
pub(crate) struct Seen {
    at: Option<Instant>,
    mounted: Vec<(String, PathBuf)>,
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
        engine.packs().set_plugins(mounted.clone());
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

    fn pack(dir: &Path) {
        std::fs::create_dir_all(dir.join("flows")).unwrap();
        std::fs::write(dir.join("flows/p.yaml"), "name: p\nstations: [{id: a, exit: [{kind: confirm}]}]").unwrap();
    }

    #[test]
    fn the_section_names_a_directory_under_the_root() {
        let root = Path::new("/plugins/acme");
        let text = "[plugin]\nname = \"acme\"\n\n[x-harnix-flows]\ndir = \"flows\"\n";
        assert_eq!(pack_dir(text, root, "acme"), Some(root.join("flows")));
        assert_eq!(pack_dir("[plugin]\nname = \"acme\"\n", root, "acme"), None);
        assert_eq!(pack_dir("not toml [", root, "acme"), None);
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
        let mounted = mounts(&listed);
        assert_eq!(mounted, vec![("acme".to_string(), a.join("packs"))]);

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
