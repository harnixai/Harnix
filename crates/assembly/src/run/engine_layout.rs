//! What the host asks of the engine without linking it: the product's key store, and where each
//! instance's engine keeps its settings tiers. The engine's types and layout, handed to the host
//! as the host-api's traits.

use std::path::PathBuf;
use std::sync::Arc;

use harnix_host_api::{ProviderKeyring, SettingsFiles};
use harnix_instance::InstanceRegistry;

/// The key store every engine this process runs asks.
pub(crate) struct KeysOf(pub Arc<harnix_engine::ProviderKeys>);

impl ProviderKeyring for KeysOf {
    fn set(&self, provider: &str, key: Option<&str>) -> Result<(), String> {
        self.0.set(provider, key)
    }

    fn present(&self, provider: &str) -> bool {
        self.0.present(provider)
    }
}

/// The settings tiers of each instance's engine, under its data root.
pub(crate) struct TiersOf(pub Arc<InstanceRegistry>);

impl SettingsFiles for TiersOf {
    fn global(&self, instance: &str) -> Option<PathBuf> {
        Some(harnix_engine::tiers::global_settings(&self.0.facts(instance)?.engine.data_root))
    }

    fn scene(&self, instance: &str, scene: &str) -> Option<PathBuf> {
        Some(harnix_engine::tiers::scene_settings(&self.0.facts(instance)?.engine.data_root, scene))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_hosts_copy_of_the_held_directory_is_the_engines() {
        for root in ["/s/ext/acme.notes/run/engine", "run/engine", "engine", "/e", "/a/b/c/d"] {
            let root = std::path::Path::new(root);
            assert_eq!(harnix_host::spawn::held_dir(root), harnix_engine::tiers::held_dir(root), "{root:?}");
        }
    }
}
