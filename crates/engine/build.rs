//! The Agix this build links, as constants: its version and the protocol its daemon speaks.
//!
//! `harnix --version` and `proc.hello` need them before any engine is up, so they are read from
//! the `agix/` submodule's sources here rather than asked of an engine. At run time an engine says
//! it itself, in `daemon.ping` (`EngineControl::identity`); a test holds the two together.

use std::path::Path;

fn main() {
    let agix = Path::new(&std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR")).join("../../agix");
    let manifest = agix.join("Cargo.toml");
    let discovery = agix.join("crates/assembly/src/discovery.rs");
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rerun-if-changed={}", discovery.display());

    let manifest_text = read(&manifest);
    let version = section(&manifest_text, "[workspace.package]")
        .lines()
        .find_map(|l| value_of(l, "version"))
        .unwrap_or_else(|| panic!("no [workspace.package] version in {}", manifest.display()));
    let discovery_text = read(&discovery);
    let protocol = protocol_of(&discovery_text).unwrap_or_else(|| {
        panic!(
            "Harnix reads Agix's protocol number from `const INSTANCE_PROTOCOL_VERSION: <integer> = <number>;` in {} \
             (the agix facade does not export it), and it is not written that way there now. \
             Update crates/engine/build.rs for the new spelling, or have the facade export the constant and use it in embed.rs.",
            discovery.display()
        )
    });
    println!("cargo:rustc-env=HARNIX_AGIX_VERSION={version}");
    println!("cargo:rustc-env=HARNIX_AGIX_PROTOCOL={protocol}");
}

/// The number in `[pub[(..)]] const INSTANCE_PROTOCOL_VERSION: <integer type> = <number>;`.
fn protocol_of(text: &str) -> Option<u64> {
    text.lines().find_map(|l| {
        let l = l.trim();
        let (head, rest) = l.split_once('=')?;
        let named = head.trim_end().rsplit_once(':').map(|(name, _)| name.trim_end())?;
        named.ends_with("const INSTANCE_PROTOCOL_VERSION").then_some(())?;
        rest.trim().trim_end_matches(';').trim().parse::<u64>().ok()
    })
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {} (is the agix submodule checked out?): {e}", path.display()))
}

/// The lines of `header`'s table, up to the next one.
fn section<'a>(text: &'a str, header: &str) -> &'a str {
    let Some(start) = text.find(header) else { return "" };
    let body = &text[start + header.len()..];
    let end = body.find("\n[").unwrap_or(body.len());
    &body[..end]
}

/// `key = "value"` on one line.
fn value_of(line: &str, key: &str) -> Option<String> {
    let rest = line.trim().strip_prefix(key)?.trim_start().strip_prefix('=')?;
    Some(rest.trim().trim_matches('"').to_string())
}
