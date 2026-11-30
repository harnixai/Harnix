//! `@harnix/ext-sdk` and `@harnix/ext-kit` as built, for a package's isolated frames.
//!
//! A frame's page loads them as classic scripts from beside itself (`vendor/harnix-ext-sdk.js`:
//! a frame's origin is opaque, and a module script would need CORS), so a package ships them. The
//! author does not copy them: packing puts them in ([`inject`]), the ones this tool was built
//! with, so a package is always built against the bridge of the Harnix it was packed by. The files
//! here are kept the same as what the two packages build to, and as the showcase's copies, by
//! `node tests/app-ui-vendored.mjs` and by this module's test.

/// The files, by name.
pub const FILES: [(&str, &[u8]); 3] = [
    ("harnix-ext-sdk.js", include_bytes!("../assets/vendor/harnix-ext-sdk.js")),
    ("harnix-ext-kit.js", include_bytes!("../assets/vendor/harnix-ext-kit.js")),
    ("harnix-ext-kit.css", include_bytes!("../assets/vendor/harnix-ext-kit.css")),
];

/// What a page under the directory `dir` (`frame`, for `frame/index.html`; empty for a page at the
/// root of `ui/`) is given: the files its text names as `vendor/<file>`, as `(path under ui/, bytes)`.
pub fn wanted(dir: &str, page_text: &str) -> Vec<(String, &'static [u8])> {
    FILES
        .iter()
        .filter(|(name, _)| page_text.contains(&format!("vendor/{name}")))
        .map(|(name, bytes)| {
            let path = if dir.is_empty() { format!("vendor/{name}") } else { format!("{dir}/vendor/{name}") };
            (path, *bytes)
        })
        .collect()
}

/// What packing `package_dir` adds to `ui/`: for each surface page of the manifest, the vendored
/// files that page names. `(path under ui/, bytes, replaces)` — `replaces` when a file is there
/// already and differs: the author's own copy is not what is shipped, and packing says so.
pub fn inject(package_dir: &std::path::Path, pages: &[String]) -> Vec<(String, &'static [u8], bool)> {
    let mut out: Vec<(String, &'static [u8], bool)> = Vec::new();
    for page in pages {
        let Ok(text) = std::fs::read_to_string(package_dir.join("ui").join(page)) else { continue };
        let dir = page.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        for (path, bytes) in wanted(dir, &text) {
            if out.iter().any(|(p, _, _)| *p == path) {
                continue;
            }
            let there = std::fs::read(package_dir.join("ui").join(&path)).ok();
            let replaces = there.as_ref().is_some_and(|t| t.as_slice() != bytes);
            out.push((path, bytes, replaces));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The showcase ships its own copies, and they are the same as these: one set of built files.
    #[test]
    fn the_showcase_ships_the_files_this_tool_injects() {
        let showcase = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/packages/showcase/ui/frame/vendor");
        for (name, bytes) in FILES {
            let theirs = std::fs::read(showcase.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(theirs == bytes, "{name} here is not the showcase's: node tests/app-ui-vendored.mjs --write");
        }
    }

    #[test]
    fn a_page_is_given_what_it_names_beside_itself() {
        let page = r#"<script src="vendor/harnix-ext-sdk.js"></script><link href="vendor/harnix-ext-kit.css">"#;
        let got: Vec<String> = wanted("frame", page).into_iter().map(|(p, _)| p).collect();
        assert_eq!(got, ["frame/vendor/harnix-ext-sdk.js", "frame/vendor/harnix-ext-kit.css"]);
        let at_root: Vec<String> = wanted("", page).into_iter().map(|(p, _)| p).collect();
        assert_eq!(at_root, ["vendor/harnix-ext-sdk.js", "vendor/harnix-ext-kit.css"]);
        assert!(wanted("frame", "<p>no scripts</p>").is_empty(), "a page that names none is given none");
    }

    #[test]
    fn a_copy_that_differs_is_replaced_and_said_to_be() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("ui/frame/vendor")).unwrap();
        std::fs::write(dir.path().join("ui/frame/index.html"), r#"<script src="vendor/harnix-ext-sdk.js"></script>"#).unwrap();
        let fresh = inject(dir.path(), &["frame/index.html".into()]);
        assert_eq!((fresh[0].0.as_str(), fresh[0].2), ("frame/vendor/harnix-ext-sdk.js", false));
        std::fs::write(dir.path().join("ui/frame/vendor/harnix-ext-sdk.js"), "old").unwrap();
        assert!(inject(dir.path(), &["frame/index.html".into()])[0].2, "an old copy is replaced, and it says so");
        std::fs::write(dir.path().join("ui/frame/vendor/harnix-ext-sdk.js"), FILES[0].1).unwrap();
        assert!(!inject(dir.path(), &["frame/index.html".into()])[0].2);
    }
}
