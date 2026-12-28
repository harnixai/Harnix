use super::*;
use serde_json::json;

const GOOD: &str = r#"
[extension]
id = "acme.showcase"
version = "0.1.0"
harnix_api = 3
title = "Showcase"
publisher = "acme"

[capabilities]
storage_mb = 1
fs = ["${project}"]

[[component]]
name = "tools"
world = "harnix:ext/tools-ext@3.0.0"
timeout_ms = 5000

[config]
greeting = "hello"
nested = { a = 1 }

[[ui]]
point = "home.card"
module = "showcase.js"
api_version = 5

[agent]
install_into = ["main"]
"#;

fn with(edit: impl Fn(&str) -> String) -> Result<Manifest, Error> {
    Manifest::parse(&edit(GOOD))
}

#[test]
fn a_complete_manifest_reads() {
    let m = Manifest::parse(GOOD).unwrap();
    assert_eq!(m.package.id, "acme.showcase");
    assert_eq!(m.capabilities.storage_mb, 1);
    let c = m.component.as_ref().unwrap();
    assert_eq!(
        (c.name.as_str(), c.memory_mb, c.timeout_ms),
        ("tools", 64, 5000)
    );
    assert_eq!(m.config, json!({"greeting": "hello", "nested": {"a": 1}}));
    assert_eq!(m.ui[0].module, "showcase.js");
    assert_eq!(m.agent.install_into, ["main"]);
    assert_eq!(
        m.config_with(Some(&json!({"greeting": "hi", "extra": true}))),
        json!({"greeting": "hi", "nested": {"a": 1}, "extra": true})
    );
}

#[test]
fn a_backend_stays_up_unless_it_says_it_may_idle() {
    let backend = |section: &str| {
        with(|m| {
            format!(
                "{}\n{section}",
                m.replace("tools-ext@3.0.0", "backend-ext@3.0.0")
            )
        })
    };
    let m = backend("").unwrap();
    assert_eq!(m.backend, Backend::default());
    assert!(!m.backend.on_demand());
    let m = backend("[backend]\nresident = \"on-demand\"\n").unwrap();
    assert!(m.backend.on_demand());
    assert_eq!(m.backend.idle_secs, DEFAULT_IDLE_SECS);
    assert_eq!(backend("[backend]\nresident = \"on-demand\"\nidle_secs = 120\n").unwrap().backend.idle_secs, 120);
    for (section, says) in [
        ("[backend]\nresident = \"sometimes\"\n", "`[backend] resident`"),
        ("[backend]\nidle_secs = 5\n", "`[backend] idle_secs` is 60"),
        ("[backend]\nidle_secs = 100000\n", "`[backend] idle_secs`"),
        ("[backend]\nidle = 5\n", "unknown field `idle`"),
    ] {
        let err = backend(section).unwrap_err();
        assert!(err.contains(says), "{section}: {err}");
    }
    // A tools-only component has no backend to keep.
    let err = with(|m| format!("{m}\n[backend]\nresident = \"on-demand\"\n")).unwrap_err();
    assert!(err.contains("`[backend]` is a backend's"), "{err}");
}

#[test]
fn events_are_its_own_tools_unless_it_asks_for_all() {
    let m = Manifest::parse(GOOD).unwrap();
    assert!(!m.events.all(), "own unless written");
    assert!(with(|m| format!("{m}\n[events]\ntools = \"all\"\n")).unwrap().events.all());
    assert!(!with(|m| format!("{m}\n[events]\ntools = \"own\"\n")).unwrap().events.all());
    for (section, says) in [
        ("[events]\ntools = \"some\"\n", "`[events] tools` is one of own, all"),
        ("[events]\ninput = true\n", "unknown field `input`"),
    ] {
        let err = with(|m| format!("{m}\n{section}")).unwrap_err();
        assert!(err.contains(says), "{section}: {err}");
    }
    let none = "[extension]\nid = \"a.b\"\nversion = \"1.0.0\"\nharnix_api = 3\npublisher = \"a\"\n\n[events]\ntools = \"all\"\n";
    assert!(Manifest::parse(none).unwrap_err().contains("a component's"));
}

#[test]
fn turn_events_are_named_and_need_the_status_topic() {
    // Without the topic in `calls`, the host could not watch for turns in the package's name.
    let err = with(|m| format!("{m}\n[events]\non = [\"turn.settled\"]\n")).unwrap_err();
    assert!(err.contains("must list `topic:harnix.sessions.status`"), "{err}");
    let granted = |events: &str| {
        let text = GOOD.replace("storage_mb = 1\n", "storage_mb = 1\ncalls = [\"topic:harnix.sessions.status\"]\n");
        Manifest::parse(&format!("{text}\n[events]\n{events}\n"))
    };
    let m = granted("on = [\"turn.started\", \"turn.settled\"]").unwrap();
    assert!(m.events.wants("turn.settled") && m.events.wants("turn.started") && m.events.wants_turns());
    assert!(!Manifest::parse(GOOD).unwrap().events.wants_turns(), "none unless written");
    let err = granted("on = [\"turn.finished\"]").unwrap_err();
    assert!(err.contains("one of turn.started, turn.settled, prompt.before, not `turn.finished`"), "{err}");
}

#[test]
fn prompt_before_is_a_gate_on_its_own_spaces_that_needs_no_status_topic() {
    let m = with(|m| format!("{m}\n[events]\non = [\"prompt.before\"]\n")).unwrap();
    assert!(m.events.wants_prompt() && !m.events.wants_turns(), "a gate is not a turn notification");
    assert!(!Manifest::parse(GOOD).unwrap().events.wants_prompt(), "none unless written");
    // Alongside a turn event, the status topic is asked for the turn event only.
    let err = with(|m| format!("{m}\n[events]\non = [\"prompt.before\", \"turn.settled\"]\n")).unwrap_err();
    assert!(err.contains("must list `topic:harnix.sessions.status`"), "{err}");
    let err = with(|m| format!("{m}\n[events]\non = [\"prompt.after\"]\n")).unwrap_err();
    assert!(err.contains("one of turn.started, turn.settled, prompt.before, not `prompt.after`"), "{err}");
}

fn with_backend(extra: &str) -> Result<Manifest, Error> {
    with(|m| format!("{}\n{extra}", m.replace("tools-ext@3.0.0", "backend-ext@3.0.0")))
}

#[test]
fn an_inbound_route_names_its_methods_and_path_and_bounds_its_body() {
    let m = with_backend("[[route]]\nname = \"github\"\npath = \"/hooks/github\"\n").unwrap();
    let r = &m.routes[0];
    assert_eq!((r.name.as_str(), r.path.as_str()), ("github", "/hooks/github"));
    assert_eq!(r.methods, ["POST"], "a hook is a POST unless it says otherwise");
    assert_eq!(r.max_body_kb, 64);
    let m = with_backend("[[route]]\nname = \"feed\"\npath = \"/feed\"\nmethods = [\"GET\", \"POST\"]\nmax_body_kb = 8\n").unwrap();
    assert_eq!((m.routes[0].methods.clone(), m.routes[0].max_body_kb), (vec!["GET".to_string(), "POST".to_string()], 8));
    assert!(Manifest::parse(GOOD).unwrap().routes.is_empty(), "none unless written");
    for (route, says) in [
        ("name = \"A\"\npath = \"/a\"", "route name `A`"),
        ("name = \"a\"\npath = \"a\"", "starts with `/`"),
        ("name = \"a\"\npath = \"/a/../b\"", "path `/a/../b`"),
        ("name = \"a\"\npath = \"/a b\"", "path `/a b`"),
        ("name = \"a\"\npath = \"/a\"\nmethods = [\"TRACE\"]", "`TRACE`"),
        ("name = \"a\"\npath = \"/a\"\nmethods = []", "at least one method"),
        ("name = \"a\"\npath = \"/a\"\nmax_body_kb = 0", "`max_body_kb` is 1 to 1024"),
        ("name = \"a\"\npath = \"/a\"\nmax_body_kb = 2048", "`max_body_kb` is 1 to 1024"),
        ("name = \"a\"\npath = \"/a\"\nbody = 1", "unknown field `body`"),
    ] {
        let err = with_backend(&format!("[[route]]\n{route}\n")).unwrap_err();
        assert!(err.contains(says), "{route}: {err}");
    }
    // Two routes may not answer one request, nor share a name.
    let twice = "[[route]]\nname = \"a\"\npath = \"/a\"\n[[route]]\nname = \"b\"\npath = \"/a\"\n";
    assert!(with_backend(twice).unwrap_err().contains("both answer"), "one request, two routes");
    let same = "[[route]]\nname = \"a\"\npath = \"/a\"\n[[route]]\nname = \"a\"\npath = \"/b\"\n";
    assert!(with_backend(same).unwrap_err().contains("route name `a`"));
    let apart = "[[route]]\nname = \"a\"\npath = \"/a\"\nmethods = [\"GET\"]\n[[route]]\nname = \"b\"\npath = \"/a\"\n";
    assert!(with_backend(apart).is_ok(), "the same path by other methods is two routes");
    // Answered by the backend: a tools-only component has nobody to answer.
    let err = with(|m| format!("{m}\n[[route]]\nname = \"a\"\npath = \"/a\"\n")).unwrap_err();
    assert!(err.contains("`[[route]]` is a backend's"), "{err}");
}

#[test]
fn local_hosts_are_told_apart() {
    for host in ["127.0.0.1", "127.8.9.1", "localhost", "LOCALHOST.", "api.localhost", "printer.local", "10.0.0.2", "192.168.1.20", "172.16.0.1", "169.254.1.1", "0.0.0.0"] {
        assert!(local_host(host), "{host}");
    }
    for host in ["api.example.com", "8.8.8.8", "172.32.0.1", "localhost.example.com", "showcase.test"] {
        assert!(!local_host(host), "{host}");
    }
}

#[test]
fn a_name_with_a_control_character_is_not_a_path() {
    assert!(safe_relative("ui/a.js"));
    for name in ["ui/a\n0123  ui/b.js", "ui/a\r.js", "ui/a\0.js", "ui/\u{7f}.js"] {
        assert!(!safe_relative(name), "{name:?}");
    }
}

#[test]
fn the_least_an_application_can_be() {
    let m = Manifest::parse(
        "[extension]\nid = \"a.b\"\nversion = \"1.0.0-rc.1\"\nharnix_api = 3\npublisher = \"a\"\n",
    )
    .unwrap();
    assert!(m.component.is_none() && m.ui.is_empty());
    assert_eq!(m.capabilities, Capabilities::default());
    assert_eq!(
        m.agent.install_into,
        ["main"],
        "agent/ goes to system unless said"
    );
}

#[test]
fn an_api_number_is_taken_inside_the_range_only() {
    // The four places a number can be: the oldest taken, the newest, below, above.
    assert!(in_range(2, 2, 4) && in_range(4, 2, 4));
    assert!(!in_range(1, 2, 4) && !in_range(5, 2, 4));
    assert!(supports_harnix_api(HARNIX_API_MIN) && supports_harnix_api(HARNIX_API));
    assert!(!supports_harnix_api(HARNIX_API_MIN - 1) && !supports_harnix_api(HARNIX_API + 1));
    assert_eq!(api_range_text(3, 3), "3");
    assert_eq!(api_range_text(3, 5), "3 to 5");
    let cur = harnix_contract::CONTRIB_API_VERSION;
    for (n, ok) in [(CONTRIB_API_MIN, true), (cur, true), (CONTRIB_API_MIN - 1, false), (cur + 1, false)] {
        let text = GOOD.replace("api_version = 5", &format!("api_version = {n}"));
        assert_eq!(Manifest::parse(&text).is_ok(), ok, "[[ui]] api_version {n}");
    }
    // 4 is one number in the range, not the current one.
    assert!(Manifest::parse(&GOOD.replace("api_version = 5", "api_version = 4")).is_ok());
}

#[test]
fn what_is_not_known_is_refused_by_name() {
    let cases: Vec<(String, &str)> = vec![
        (GOOD.replace("storage_mb = 1", "gpu = true"), "unknown capability `gpu`"),
        (format!("{GOOD}\n[extras]\nx = 1\n"), "unknown section `extras`"),
        (format!("{GOOD}\n[[method]]\nname = \"m\"\n"), "are a backend's"),
        (format!("{GOOD}\n[[topic]]\nname = \"t\"\n"), "are a backend's"),
        (GOOD.replace("title = \"Showcase\"", "title = \"S\"\ncolour = \"red\""), "unknown field `colour`"),
        (GOOD.replace("timeout_ms = 5000", "timeout_ms = 5000\nthreads = 4"), "unknown field `threads`"),
        (GOOD.replace("harnix_api = 3", "harnix_api = 4"), "implements 3"),
        (GOOD.replace("harnix_api = 3", "harnix_api = 2"), "implements 3"),
        (GOOD.replace("acme.showcase", "Acme.Showcase"), "not a package id"),
        (GOOD.replace("\"acme.showcase\"", "\"showcase\""), "not a package id"),
        (GOOD.replace("publisher = \"acme\"", "publisher = \"other\""), "first segment"),
        (GOOD.replace("0.1.0", "one"), "not a version"),
        (GOOD.replace("tools-ext@3.0.0", "tools@0.1.0"), "world is one of"),
        (GOOD.replace("fs = [\"${project}\"]", "fs = [\"/etc\"]"), "must start with"),
        (
            GOOD.replace("storage_mb = 1", "storage_mb = 0")
                .replace("fs = [\"${project}\"]", "fs = [\"${data}\"]"),
            "which is 0",
        ),
        (GOOD.replace("storage_mb = 1", "net = [\"https://x.example\"]"), "lists hosts"),
        (GOOD.replace("api_version = 5", "api_version = 2"), "contribution API 2, and this Harnix loads 3 to 5"),
        (GOOD.replace("api_version = 5", "api_version = 6"), "contribution API 6, and this Harnix loads 3 to 5"),
        (GOOD.replace("showcase.js", "../escape.js"), "under ui/"),
        (GOOD.replace("[extension]", "[extension]\n").replace("id = ", "ident = "), "in `[extension]`"),
        (format!("{GOOD}\n[[component]]\nname = \"two\"\nworld = \"harnix:ext/tools-ext@3.0.0\"\n"), "one component"),
        ("not = [toml".to_string(), "not valid TOML"),
        ("[capabilities]\n".to_string(), "`[extension]` is missing"),
    ];
    for (text, says) in cases {
        let err = Manifest::parse(&text)
            .err()
            .unwrap_or_else(|| panic!("accepted: {says}"));
        assert!(err.contains(says), "wanted `{says}`, got: {err}");
        assert!(err.starts_with(MANIFEST), "{err}");
    }
    assert!(with(|g| g.to_string()).is_ok());
}

const BACKEND: &str = r#"
[[method]]
name = "notes.add"
description = "Add a note"
[method.params]
type = "object"
required = ["text"]
properties.text = { type = "string", maxLength = 20 }

[[method]]
name = "notes.list"
subject = ["device", "extension"]

[[topic]]
name = "notes"

[[space]]
id = "acme.showcase"
scene = "harnix"
"#;

fn backend(extra: &str) -> String {
    format!(
        "{}\n{BACKEND}\n{extra}",
        GOOD.replace("tools-ext@3.0.0", "backend-ext@3.0.0")
    )
}

#[test]
fn a_backend_declares_its_methods_topics_and_spaces() {
    let m = Manifest::parse(&backend("")).unwrap();
    assert_eq!(m.methods.len(), 2);
    assert_eq!(m.methods[0].subject.names(), ["device"]);
    assert_eq!(m.methods[1].subject.names(), ["device", "extension"]);
    assert_eq!(
        toml_to_json(m.methods[0].params.as_ref().unwrap())["required"],
        json!(["text"])
    );
    assert_eq!(m.topics[0].name, "notes");
    assert_eq!(m.spaces[0].scene.as_deref(), Some("harnix"));
    let calls = backend("").replace(
        "storage_mb = 1",
        "storage_mb = 1\ncalls = [\"harnix.session.create\", \"topic:harnix.sessions.status\"]",
    );
    assert_eq!(Manifest::parse(&calls).unwrap().capabilities.calls.len(), 2);
}

const TOOL: &str = "\n[[tool]]\nname = \"echo\"\ndescription = \"Echo a text\"\nread_only = true\n\n\
                    [tool.input_schema]\ntype = \"object\"\n";

#[test]
fn the_tools_are_the_manifests() {
    let m = Manifest::parse(&format!("{GOOD}{TOOL}")).unwrap();
    assert_eq!(m.tool_names(), ["echo"]);
    let tool = &m.tools[0];
    assert!(tool.read_only && !tool.concurrency_safe && tool.doc.is_none());
    assert_eq!(serde_json::from_str::<Value>(&tool.input_schema_json()).unwrap(), json!({"type": "object"}));
    assert!(Manifest::parse(GOOD).unwrap().tools.is_empty());

    let cases: Vec<(String, &str)> = vec![
        (format!("{GOOD}{TOOL}{TOOL}"), "are both `ext__acme_showcase__echo`"),
        (format!("{GOOD}{}", TOOL.replace("\"echo\"", "\"bad name\"")), "cannot be offered"),
        (format!("{GOOD}{}", TOOL.replace("\"Echo a text\"", "\"two\\nlines\"")), "one line"),
        (format!("{GOOD}{}", TOOL.replace("type = \"object\"", "type = 7")), "not a JSON Schema"),
        (format!("{GOOD}{}", TOOL.replace("read_only = true", "colour = 1")), "unknown field `colour`"),
        (format!("{GOOD}{}", TOOL.replace("\n[tool.input_schema]\ntype = \"object\"", "")), "input_schema"),
        (
            GOOD.replace("[[component]]\nname = \"tools\"\nworld = \"harnix:ext/tools-ext@3.0.0\"\ntimeout_ms = 5000\n", "")
                + TOOL,
            "a component's",
        ),
    ];
    for (text, says) in cases {
        let err = Manifest::parse(&text).err().unwrap_or_else(|| panic!("accepted: {says}"));
        assert!(err.contains(says), "wanted `{says}`, got: {err}");
    }
}

#[test]
fn tool_names_are_the_engines_and_do_not_meet() {
    assert_eq!(crate::tool_name("acme.my-notes", "do-it"), "ext__acme_my-notes__do-it");
    assert!(crate::engine_tool_name("ext__acme_my-notes__do-it"));
    for bad in ["", "1a", "-a", "a.b", &"a".repeat(65)] {
        assert!(!crate::engine_tool_name(bad), "{bad}");
    }
    assert!(crate::engine_tool_name(&"a".repeat(64)));

    let with = |id: &str, tools: &[&str]| {
        let mut text = GOOD.replace("acme.showcase", id);
        for t in tools {
            text += &TOOL.replace("\"echo\"", &format!("\"{t}\""));
        }
        Manifest::parse(&text).unwrap()
    };
    // `-` is kept, so `acme.a-b`'s `x` and `acme.a.b`'s `x` are two names in a session.
    let first = with("acme.a-b", &["x"]);
    let same = with("acme.a-b", &["x", "y"]);
    let apart = with("acme.a.b", &["x"]);
    assert_eq!(crate::tool_name("acme.a-b", "x"), "ext__acme_a-b__x");
    assert!(crate::tool_clashes(&apart, [&first]).is_empty());
    // An update is its own package's replacement, not a clash.
    assert!(crate::tool_clashes(&same, [&first]).is_empty());
    assert_eq!(crate::tool_count(&same, [&first, &apart]), 3);
    // A valid id has no `_`, so only an id that is not one could take another's names.
    let mut other = with("acme.c", &["x"]);
    other.package.id = "acme_a.b".into();
    assert_eq!(
        crate::tool_clashes(&other, [&apart]),
        [("ext__acme_a_b__x".to_string(), "acme.a.b".to_string())]
    );
    let err = crate::check_tools_beside(&other, [&apart]).unwrap_err();
    assert!(err.contains("ext__acme_a_b__x") && err.contains("acme.a.b"), "{err}");
}

#[test]
fn a_process_offers_at_most_64_package_tools() {
    let many = |id: &str, n: usize| {
        let mut text = GOOD.replace("acme.showcase", id);
        for i in 0..n {
            text += &TOOL.replace("\"echo\"", &format!("\"t{i}\""));
        }
        Manifest::parse(&text).unwrap()
    };
    let a = many("acme.a", 40);
    let b = many("acme.b", 24);
    assert!(crate::check_tools_beside(&b, [&a]).is_ok());
    let c = many("acme.c", 25);
    let err = crate::check_tools_beside(&c, [&a]).unwrap_err();
    assert!(err.contains("at most 64") && err.contains("65"), "{err}");
    // A disabled package counts too: the check sees only manifests.
    assert!(crate::check_tools_beside(&many("acme.a", 64), [&a]).is_ok());
}

#[test]
fn a_backends_declarations_are_checked() {
    let cases: Vec<(String, &str)> = vec![
        (backend("[[method]]\nname = \"notes.add\"\n"), "unique"),
        (backend("[[method]]\nname = \"bad name\"\n"), "unique"),
        (backend("[[method]]\nname = \"m\"\nsubject = \"everyone\"\n"), "`subject`"),
        (backend("[[method]]\nname = \"m\"\nsubject = []\n"), "`subject`"),
        (backend("[[method]]\nname = \"m\"\nparams = { type = 7 }\n"), "not a JSON Schema"),
        (backend("[[topic]]\nname = \"\"\n"), "the topic"),
        (backend("[[space]]\nid = \"other.space\"\n"), "the space"),
        (backend("[[space]]\nid = \"acme.showcase\"\n"), "once"),
        (backend("[[space]]\nid = \"acme.showcase.x\"\ncolour = 1\n"), "unknown field"),
        (
            backend("").replace("storage_mb = 1", "storage_mb = 1\ncalls = [\"bad name\"]"),
            "in `calls`",
        ),
    ];
    for (text, says) in cases {
        let err = Manifest::parse(&text)
            .err()
            .unwrap_or_else(|| panic!("accepted: {says}"));
        assert!(err.contains(says), "wanted `{says}`, got: {err}");
    }
}

#[test]
fn flow_exports_are_exclusive_and_bind_only_declared_programs() {
    for role in ["flow_gate", "flow_step"] {
        let declaration = format!("[[method]]\nname = 'verify'\nsubject = '{role}'");
        assert!(with_backend(&declaration).is_ok());
        assert!(with_backend(&format!("{declaration}\nflow_sidecar = 'missing'")).is_err());
        let mixed = declaration.replace(&format!("'{role}'"), &format!("['{role}', 'device']"));
        assert!(with_backend(&mixed).is_err());
    }
    assert!(with_backend("[[method]]\nname = 'public'\nflow_sidecar = 'demo'").is_err());
}
