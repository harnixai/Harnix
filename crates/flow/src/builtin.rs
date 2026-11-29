//! The bundles the library carries, compiled in (feature `bundles`): `xforge` (spec-driven change in
//! three paths by risk) and `xreport` (a report on a project's git history), from `packs/<name>/`.
//! Each says in its `README.md` what it does and what a project gives it; both run in a project that
//! has prepared nothing (the defaults in their `bundle.yaml`).
//!
//! A host offers them as a layer of packs: write them out once at start into a directory of its own
//! state and put that directory under the others (`DirPacks::new([dir, …])`, the first given is the
//! lowest), so that a plugin's or a project's bundle of the same name stands in their place.
//!
//! ```no_run
//! # fn main() -> std::io::Result<()> {
//! let dir = std::path::Path::new("/state/flows/builtin");
//! harnix_flow::builtin::write(dir)?;
//! let packs = harnix_flow::DirPacks::new([dir.to_path_buf()]);
//! # let _ = packs; Ok(()) }
//! ```
//!
//! [`write`] replaces each bundle's directory whole: an upgrade of the binary is an upgrade of what
//! is offered, and nothing a person wrote into it survives — what a project changes goes in its own
//! packs (`<project>/<dir>/flows/<bundle>/`, a `local.md` beside a skill).

use std::path::Path;

include!(concat!(env!("OUT_DIR"), "/builtin_bundles.rs"));

/// The bundles carried, by name, sorted.
pub fn names() -> Vec<&'static str> {
    let mut names: Vec<&str> = FILES.iter().filter_map(|(rel, _)| rel.split('/').next()).collect();
    names.dedup();
    names
}

/// A bundle's files, as paths in the bundle and their text, sorted; `None` for a name not carried.
pub fn files(bundle: &str) -> Option<Vec<(&'static str, &'static str)>> {
    let prefix = format!("{bundle}/");
    let files: Vec<_> = FILES.iter().filter_map(|(rel, text)| Some((rel.strip_prefix(&prefix)?, *text))).collect();
    (!files.is_empty()).then_some(files)
}

/// The `version` its `bundle.yaml` says.
pub fn version(bundle: &str) -> Option<String> {
    let meta = files(bundle)?.into_iter().find(|(p, _)| *p == crate::bundle::BUNDLE_FILE)?.1;
    crate::bundle::BundleMeta::parse(meta).ok().map(|m| m.version).filter(|v| !v.is_empty())
}

/// Write every bundle carried into `dir`, as `<dir>/<bundle>/…`, each bundle's directory replaced
/// whole; what else is in `dir` is left. Returns the names written.
pub fn write(dir: &Path) -> std::io::Result<Vec<&'static str>> {
    let names = names();
    for n in &names {
        write_bundle(dir, n)?;
    }
    Ok(names)
}

/// Write one bundle into `<dir>/<bundle>/`, replacing what was there. A name not carried is
/// `NotFound`.
pub fn write_bundle(dir: &Path, bundle: &str) -> std::io::Result<()> {
    let files = files(bundle).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, format!("no built-in bundle {bundle}")))?;
    let at = dir.join(bundle);
    match std::fs::remove_dir_all(&at) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    for (rel, text) in files {
        let p = at.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(p, text)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_of_each_bundle_under_packs_is_carried() {
        assert_eq!(names(), ["xforge", "xreport"]);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("packs");
        for n in names() {
            let mut on_disk = vec![];
            let mut stack = vec![root.join(n)];
            while let Some(d) = stack.pop() {
                for e in std::fs::read_dir(&d).unwrap().flatten() {
                    let p = e.path();
                    if e.file_name().to_string_lossy().starts_with('.') {
                        continue;
                    }
                    if p.is_dir() {
                        stack.push(p);
                    } else {
                        on_disk.push(p.strip_prefix(root.join(n)).unwrap().to_string_lossy().replace('\\', "/"));
                    }
                }
            }
            on_disk.sort();
            let carried: Vec<String> = files(n).unwrap().into_iter().map(|(p, _)| p.to_string()).collect();
            assert_eq!(carried, on_disk, "{n}");
        }
        assert!(files("examples").is_none(), "a directory with no bundle.yaml is no bundle");
        assert_eq!(version("xforge").as_deref(), Some("0.5.0"));
    }

    #[test]
    fn written_out_they_are_offered_and_a_second_write_replaces_the_first() {
        use crate::Packs;
        let d = tempfile::tempdir().unwrap();
        assert_eq!(write(d.path()).unwrap(), ["xforge", "xreport"]);
        std::fs::write(d.path().join("xforge/stale.txt"), "x").unwrap();
        std::fs::write(d.path().join("mine.txt"), "x").unwrap();
        write(d.path()).unwrap();
        assert!(!d.path().join("xforge/stale.txt").exists(), "a bundle's directory is replaced whole");
        assert!(d.path().join("mine.txt").exists(), "what else is there is left");
        let packs = crate::DirPacks::new([d.path()]);
        let flows = packs.flows();
        for f in ["xforge/quick", "xforge/solid", "xforge/major", "xreport"] {
            assert!(flows.iter().any(|x| x == f), "{f}: {flows:?}");
        }
        assert_eq!(write_bundle(d.path(), "nothing").unwrap_err().kind(), std::io::ErrorKind::NotFound);
    }
}
