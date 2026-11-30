//! The bundles the library carries (feature `bundles`): every directory of `packs/` with a
//! `bundle.yaml`, each file of it compiled in (`$OUT_DIR/builtin_bundles.rs`, read by
//! `src/builtin.rs`). Without the feature nothing is read and nothing is written.

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_BUNDLES").is_none() {
        return;
    }
    let root = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("packs");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut bundles: Vec<PathBuf> = std::fs::read_dir(&root)
        .map(|es| es.flatten().map(|e| e.path()).filter(|p| p.join("bundle.yaml").is_file()).collect())
        .unwrap_or_default();
    bundles.sort();
    let mut files = vec![];
    for b in &bundles {
        walk(b, &root, &mut files);
    }
    files.sort();
    let mut out = String::from("/// Each file of the bundles: its path under `packs/` (`<bundle>/<path>`) and its text.\npub(crate) static FILES: &[(&str, &str)] = &[\n");
    for (rel, abs) in &files {
        println!("cargo:rerun-if-changed={}", abs.display());
        out.push_str(&format!("    ({rel:?}, include_str!({:?})),\n", abs.display().to_string()));
    }
    out.push_str("];\n");
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("builtin_bundles.rs"), out).unwrap();
}

/// The files under `dir`, dot-files left out, as `(path under root, absolute path)`.
fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, PathBuf)>) {
    println!("cargo:rerun-if-changed={}", dir.display());
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if p.is_dir() {
            walk(&p, root, out);
        } else if p.is_file() {
            let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            out.push((rel, p.canonicalize().unwrap()));
        }
    }
}
