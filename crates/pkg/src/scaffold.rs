//! What `harnix-pack new` lays out: a package's manifest and the parts it asks for, as the files'
//! names and text. `--with` picks parts beyond the component (B): `agent` is the Agent part (an
//! Agix package with a skill and a function), `ui` the interface part (one page in an isolated
//! frame, on `@harnix/ext-sdk` and `@harnix/ext-kit`, which packing puts in beside it,
//! [`crate::vendor`]).
//!
//! The manifest is parsed as it would be installed before anything is handed out, and the tests
//! read every combination back as a package ([`crate::package::inspect_dir`]); the world it names
//! is the manifest's constant, not a copy of its text.

use crate::manifest::{Manifest, HARNIX_API, MANIFEST, WORLD_TOOLS};

/// The WIT a component builds against, written beside it.
pub const WIT: &str = include_str!("../../pkg-vm/wit/ext.wit");

/// The parts beyond the component that `new --with` can add.
pub const PARTS: [&str; 2] = ["agent", "ui"];

/// Which of them to lay out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct With {
    pub agent: bool,
    pub ui: bool,
}

impl With {
    /// `agent,ui`: a comma-separated list of [`PARTS`].
    pub fn parse(list: &str) -> Result<Self, String> {
        let mut with = With::default();
        for part in list.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            match part {
                "agent" => with.agent = true,
                "ui" => with.ui = true,
                other => return Err(format!("`--with` names {}, not `{other}`", PARTS.join(" and "))),
            }
        }
        Ok(with)
    }
}

/// The files of a new package `id` (`<publisher>.<name>`) titled `title`, as `(path, text)`.
pub fn files(id: &str, title: &str, with: With) -> Result<Vec<(String, String)>, String> {
    let (publisher, name) = id.split_once('.').ok_or("a package id is <publisher>.<name>")?;
    let plugin = id.replace('.', "-");
    let mut manifest = format!(
        r#"[extension]
id = "{id}"
version = "0.1.0"
harnix_api = {api}
title = "{title}"
publisher = "{publisher}"

# Nothing is granted that is not written here, and the installer shows each line.
[capabilities]

[[component]]
name = "tools"
world = "{world}"
memory_mb = 32
timeout_ms = 20000

# Every tool the component lists, and only those: `harnix-pack build` checks it does.
[[tool]]
name = "hello"
description = "Say hello to someone"
read_only = true
concurrency_safe = true
[tool.input_schema]
type = "object"
properties.name = {{ type = "string" }}
"#,
        api = HARNIX_API,
        world = WORLD_TOOLS,
    );
    if with.agent {
        manifest.push_str(
            "\n# The Agent part, `agent/`: an Agix package, installed into these instances (`main` is this\n\
             # product's own).\n[agent]\ninstall_into = [\"main\"]\n",
        );
    }
    if with.ui {
        manifest.push_str(
            "\n# The interface part: one page in an isolated frame (no network; everything goes through the\n\
             # shell's bridge). A card on the home page; `point` is where, and `harnix-ext-package.md` §6 lists the others.\n\
             [[surface]]\npoint = \"home.card\"\npage = \"frame/index.html\"\ntitle = { en = \"",
        );
        manifest.push_str(serde_json::to_string(title).unwrap_or_default().trim_matches('"'));
        manifest.push_str("\" }\n");
    }
    let crate_name = format!("{}-tools", name.replace('.', "-"));
    let cargo = format!(
        r#"[package]
name = "{crate_name}"
version = "0.1.0"
edition = "2021"
publish = false

# Its own workspace: it builds for wasm32-wasip2 (`rustup target add wasm32-wasip2`).
[workspace]

[lib]
crate-type = ["cdylib"]

[dependencies]
wit-bindgen = "0.48"
serde_json = "1"

[profile.release]
opt-level = "s"
strip = true
lto = true
"#
    );
    let lib = r#"//! The package's tools: a `tools-ext` component (`harnix:ext`, wit/ext.wit).
//!
//! To also see, and veto, the calls of these tools, build `tools-ext-events` instead and implement
//! `exports::harnix::ext::events::Guest` (`on_event` answering `HookDecision::Proceed`,
//! `Block(reason)` or `AddContext(note)`).

wit_bindgen::generate!({
    path: "wit",
    world: "tools-ext",
});

use exports::harnix::ext::tools::{Guest as Tools, ToolDef, ToolOutput};
use serde_json::{json, Value};

struct Pack;

impl Tools for Pack {
    fn list_tools() -> Vec<ToolDef> {
        vec![ToolDef {
            name: "hello".into(),
            description: "Say hello to someone".into(),
            doc: None,
            input_schema: json!({"type": "object", "properties": {"name": {"type": "string"}}}).to_string(),
            read_only: true,
            concurrency_safe: true,
        }]
    }

    fn call_tool(name: String, input_json: String, _call_id: String) -> ToolOutput {
        let input: Value = serde_json::from_str(&input_json).unwrap_or(Value::Null);
        match name.as_str() {
            "hello" => ToolOutput {
                content: format!("hello, {}", input["name"].as_str().unwrap_or("world")),
                structured: None,
                is_error: false,
            },
            other => ToolOutput {
                content: format!("no tool `{other}`"),
                structured: None,
                is_error: true,
            },
        }
    }
}

export!(Pack);
"#;
    let parts = match (with.agent, with.ui) {
        (false, false) => String::new(),
        (a, u) => format!(
            "\nParts: B (`component/`){}{}.\n",
            if a { ", A (`agent/`: a skill, a function)" } else { "" },
            if u { ", C (`ui/frame/`: one page in an isolated frame; `harnix-pack pack` puts `@harnix/ext-sdk` and `@harnix/ext-kit` in beside it)" } else { "" },
        ),
    };
    let readme = format!(
        "# {title}\n\n`{id}`: an extension package.\n{parts}\n```sh\nharnix-pack build .          # the component, compiled for this engine\nharnix-pack pack . --build   # {id}-0.1.0.hxext\nharnix-pack keygen publisher.key\nharnix-pack sign {id}-0.1.0.hxext --key publisher.key\n```\n"
    );
    let mut out: Vec<(String, String)> = vec![
        (MANIFEST.into(), manifest),
        ("component/Cargo.toml".into(), cargo),
        ("component/src/lib.rs".into(), lib.into()),
        ("component/wit/ext.wit".into(), WIT.into()),
        ("README.md".into(), readme),
    ];
    if with.agent {
        out.extend(agent_files(id, &plugin, title));
    }
    if with.ui {
        out.extend(ui_files(title));
    }
    // Read as it would be installed, so a scaffold that would be refused is never handed out.
    Manifest::parse(&out[0].1)?;
    Ok(out)
}

/// The Agent part: `agent/plugin.toml` (Agix reads it; Harnix only its name and version, which is
/// the id with its `.` as `-`), a function the backend (or a tool) may call by name, and a skill.
fn agent_files(id: &str, plugin: &str, title: &str) -> Vec<(String, String)> {
    let tool = crate::tool_name(id, "hello");
    let toml = format!(
        r#"# This package's Agent part: an Agix package, installed into the instances `[agent] install_into` names.
# Calls go one way: the package calls its functions, and nothing here calls back.

[plugin]
name = "{plugin}"
version = "0.1.0"
api_version = "0.1"
description = "{title}: the agent side"

# A function is for the package alone: its component calls it by name (`host.call-function`). It is
# not in the model's tool list. QuickJS; the signature is `async function describe(input, ctx)`.
[[function]]
name = "describe"
entry = "scripts/functions.js:describe"
description = "Answers with its input and where it ran"
"#
    );
    let script = "// `describe`: a function of this package's agent part. `ctx.session` is the session it ran in, or\n\
                  // null when it ran outside any.\nasync function describe(input, ctx) {\n  return { received: input, session: ctx.session };\n}\n";
    let skill = format!(
        "---\nname: {plugin}\ndescription: What the {title} package gives this session\n---\n\n# {title}\n\nThis package gives the session one tool, `{tool}`, which says hello to someone by name. It asks before it runs.\n"
    );
    vec![
        ("agent/plugin.toml".into(), toml),
        ("agent/scripts/functions.js".into(), script.into()),
        (format!("agent/skills/{plugin}/SKILL.md"), skill),
    ]
}

/// The interface part: the page the surface names, and the script and stylesheet it loads. The
/// vendored files it names are not written here: packing puts them in.
fn ui_files(title: &str) -> Vec<(String, String)> {
    let html = format!(
        r#"<!doctype html>
<!-- This page is served under the frame's policy (no inline script, no network), so everything is a
     file of the package, and its scripts are classic ones: a frame's origin is opaque. The two
     vendor/ scripts are not in this directory: `harnix-pack pack` puts them in. -->
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>{title}</title>
    <link rel="stylesheet" href="vendor/harnix-ext-kit.css" />
  </head>
  <body>
    <div id="root" class="hk-loading" role="status"></div>
    <script src="vendor/harnix-ext-sdk.js"></script>
    <script src="vendor/harnix-ext-kit.js"></script>
    <script src="app.js"></script>
  </body>
</html>
"#
    );
    let quoted = serde_json::to_string(title).unwrap_or_else(|_| "\"\"".into());
    let js = format!(
        "// The page. `HarnixExt` (@harnix/ext-sdk) is its only way out: the shell's bridge, which calls this\n\
         // package's backend methods and is refused what its manifest does not list. `HarnixKit`\n\
         // (@harnix/ext-kit) gives it the shell's look and follows its theme and language.\n\
         \"use strict\";\n\n(async () => {{\n  const {{ h, card, render, follow }} = HarnixKit;\n  const app = await HarnixExt.connect();\n  follow(app);\n  const root = document.getElementById(\"root\");\n  root.className = \"\";\n  root.removeAttribute(\"role\");\n  render(root, card({{ title: {quoted}, body: h(\"p\", {{}}, \"Hello from the page.\") }}));\n}})();\n"
    );
    vec![("ui/frame/index.html".into(), html), ("ui/frame/app.js".into(), js)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(with: With) -> (tempfile::TempDir, Vec<String>) {
        let dir = tempfile::tempdir().unwrap();
        let files = files("acme.notes", "Notes", with).unwrap();
        for (path, text) in &files {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        (dir, files.into_iter().map(|(p, _)| p).collect())
    }

    #[test]
    fn a_plain_scaffold_is_the_component_alone_and_names_the_worlds_constant() {
        let (dir, paths) = written(With::default());
        assert_eq!(paths, ["harnix-ext.toml", "component/Cargo.toml", "component/src/lib.rs", "component/wit/ext.wit", "README.md"]);
        let inspected = crate::package::inspect_dir(dir.path()).unwrap();
        assert_eq!(inspected.manifest.component.unwrap().world, WORLD_TOOLS);
        assert!(inspected.agent.is_none() && inspected.manifest.surfaces.is_empty());
        let toml = std::fs::read_to_string(dir.path().join("harnix-ext.toml")).unwrap();
        assert!(toml.contains(&format!("world = \"{WORLD_TOOLS}\"")));
    }

    #[test]
    fn with_agent_and_ui_the_other_two_parts_are_laid_out_and_read_as_a_package() {
        let (dir, paths) = written(With::parse("agent, ui").unwrap());
        for expected in ["agent/plugin.toml", "agent/scripts/functions.js", "agent/skills/acme-notes/SKILL.md", "ui/frame/index.html", "ui/frame/app.js"] {
            assert!(paths.iter().any(|p| p == expected), "{expected}: {paths:?}");
        }
        let inspected = crate::package::inspect_dir(dir.path()).unwrap();
        let agent = inspected.agent.expect("an agent part");
        assert_eq!((agent.name.as_str(), agent.version.as_str()), ("acme-notes", "0.1.0"));
        assert_eq!(inspected.skills, ["acme-notes"]);
        assert_eq!(inspected.manifest.agent.install_into, ["main"]);
        assert_eq!(inspected.manifest.surfaces[0].page.as_deref(), Some("frame/index.html"));
        // The skill names the tool as a session sees it.
        let skill = std::fs::read_to_string(dir.path().join("agent/skills/acme-notes/SKILL.md")).unwrap();
        assert!(skill.contains("ext__acme_notes__hello"), "{skill}");
        // The vendored scripts are not written: packing puts them in, and says what it put.
        assert!(!dir.path().join("ui/frame/vendor").exists());
        let injected = crate::vendor::inject(dir.path(), &["frame/index.html".into()]);
        let names: Vec<&str> = injected.iter().map(|(p, _, _)| p.as_str()).collect();
        assert_eq!(names, ["frame/vendor/harnix-ext-sdk.js", "frame/vendor/harnix-ext-kit.js", "frame/vendor/harnix-ext-kit.css"]);
    }

    #[test]
    fn a_part_that_is_not_one_is_refused_by_name() {
        assert_eq!(With::parse("ui").unwrap(), With { agent: false, ui: true });
        assert!(With::parse("backend").unwrap_err().contains("`backend`"));
        assert_eq!(With::parse("").unwrap(), With::default());
    }
}
