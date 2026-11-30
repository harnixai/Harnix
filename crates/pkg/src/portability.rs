//! Writing a package that does not mean the same in both carriers: what `harnix-pack build` warns
//! of. The package is one `.hxext` for both, but a few things it can write are read differently
//! in-process (mode 2) and in a process of its own (mode 3) — `docs/harnix-ext-package.md` §1.

use crate::manifest::Manifest;

/// What `manifest` (its text `manifest_text`) and the package's `agent/plugin.toml`, if any
/// (`agent_text`), say that depends on which carrier runs the package, one sentence each.
pub fn warnings(manifest: &Manifest, manifest_text: &str, agent_text: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    if manifest.capabilities.fs.iter().any(|f| f.contains("${project}")) {
        out.push(
            "`[capabilities] fs` lists `${project}`: a package in its own process has no /project (the project is outside its sandbox), so a tool that reads it finds nothing there in mode 3".to_string(),
        );
    }
    let explicit_events = manifest_text.parse::<toml::Table>().is_ok_and(|t| t.contains_key("events"));
    if explicit_events && manifest.backend.on_demand() {
        out.push(
            "`[events]` with `[backend] resident = \"on-demand\"`: in mode 3 a call it may refuse waits for its process to wake or restart (30 s at most, then the call is refused); in mode 2 it is asked at once".to_string(),
        );
    }
    let Some(table) = agent_text.and_then(|t| t.parse::<toml::Table>().ok()) else {
        return out;
    };
    if table.contains_key("x-harnix-ui") {
        out.push("`agent/plugin.toml` has `[[x-harnix-ui]]`: those modules are only loaded in mode 2".to_string());
    }
    if table.contains_key("x-harnix-flows") {
        out.push("`agent/plugin.toml` has `[x-harnix-flows]`: its flows are only read in mode 2".to_string());
    }
    let blocks = table
        .get("script")
        .and_then(toml::Value::as_array)
        .is_some_and(|s| s.iter().any(|s| s.get("point").and_then(toml::Value::as_str) == Some("prompt.block")));
    if blocks {
        out.push("`agent/plugin.toml` has a `[[script]]` at `prompt.block`: in mode 2 it reaches every session of the instance, in mode 3 only the package's own".to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(extra: &str) -> (Manifest, String) {
        let text = format!(
            "[extension]\nid = \"acme.a\"\nversion = \"1.0.0\"\nharnix_api = {}\npublisher = \"acme\"\n\n{extra}",
            crate::manifest::HARNIX_API
        );
        (Manifest::parse(&text).unwrap(), text)
    }

    #[test]
    fn a_package_that_means_the_same_in_both_carriers_has_no_warning() {
        let (m, text) = manifest("[capabilities]\nstorage_mb = 1\n");
        assert!(warnings(&m, &text, None).is_empty());
        assert!(warnings(&m, &text, Some("[plugin]\nname = \"acme-a\"\n")).is_empty());
    }

    #[test]
    fn what_depends_on_the_carrier_is_named() {
        let (m, text) = manifest(
            "[capabilities]\nfs = [\"${project}\"]\n\n[[component]]\nname = \"tools\"\nworld = \"harnix:ext/backend-ext@3.0.0\"\n\n\
             [backend]\nresident = \"on-demand\"\n\n[events]\ntools = \"own\"\n",
        );
        let agent = "[plugin]\nname = \"acme-a\"\n\n[[x-harnix-ui]]\npoint = \"tool.row\"\nmodule = \"r.js\"\n\n\
                     [x-harnix-flows]\ndir = \"flows\"\n\n[[script]]\npoint = \"prompt.block\"\nentry = \"a.js:f\"\n";
        let got = warnings(&m, &text, Some(agent));
        for needle in ["${project}", "on-demand", "x-harnix-ui", "x-harnix-flows", "prompt.block"] {
            assert!(got.iter().any(|w| w.contains(needle)), "{needle}: {got:?}");
        }
        assert_eq!(got.len(), 5, "{got:?}");
    }

    #[test]
    fn events_alone_or_on_demand_alone_is_not_a_difference() {
        let (m, text) = manifest("[[component]]\nname = \"tools\"\nworld = \"harnix:ext/tools-ext@3.0.0\"\n\n[events]\ntools = \"own\"\n");
        assert!(warnings(&m, &text, None).is_empty());
        let (m, text) = manifest("[[component]]\nname = \"tools\"\nworld = \"harnix:ext/backend-ext@3.0.0\"\n\n[backend]\nresident = \"on-demand\"\n");
        assert!(warnings(&m, &text, None).is_empty());
    }
}
