//! What a person is shown before a package is installed or updated, and what consenting to
//! it means.
//!
//! The disclosure is read from the package itself — its manifest, its parts, its signatures —
//! never from the catalog, which only lists offers. Every capability is a line; for an update, the
//! lines that are new since the installed version are listed apart (`added`), and only those ask
//! for consent again: an update that asks for nothing more goes ahead. One to an older version
//! (`downgrade`) always asks: an older version may be one with the hole the newer one closed.
//!
//! Consent is a digest: of the package's bytes, the trust its signatures give it, and the version
//! it replaces. The first `packages.install` answers the disclosure and the digest; the second
//! passes the digest back. A package that changed in between — another download, another
//! signature, another installed version — has another digest, and is disclosed again rather than
//! installed on a consent given to something else.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use crate::manifest::Manifest;
use crate::package::{AgentPackage, Inspected};
use crate::signature::{sha256, Trust, Verified};

/// One capability line: `{capability, value}`, with `from` when a ceiling grew.
fn line(capability: &str, value: impl Into<Value>) -> Value {
    json!({"capability": capability, "value": value.into()})
}

/// Every line a manifest asks for, in a fixed order; `agent`, the package's agent package if it
/// has one (the instances it goes into are a line each, then what its `plugin.toml` lets it do).
///
/// A `net` host on this machine or its network is `net_local`, not `net`: "it can reach the
/// services on this machine" is what that line means, and it reads nothing like "it can reach
/// api.example.com". `env` names secrets the profile gives it (`[ext.packages.secrets."<id>"]`), never
/// the process's environment. `events` is there when it is offered every tool call, not only its
/// own tools'; `prompt` when it is offered what is said in its own spaces' sessions (`prompt.before`); `route` for each inbound request it answers, by method and address; `frames` when it has pages of its own, which run isolated: no network, and a page
/// that navigates itself is kept to this origin (the shell's `frame-src 'self'`) and taken down.
pub fn lines(manifest: &Manifest, agent: Option<&AgentPackage>) -> Vec<Value> {
    let caps = &manifest.capabilities;
    let mut out = Vec::new();
    for m in &manifest.methods {
        for role in m.subject.names().into_iter().filter(|s| matches!(*s, "flow_gate" | "flow_step")) {
            out.push(line(role, m.name.as_str()));
        }
    }
    for sc in &manifest.sidecars {
        out.push(line("sidecar", sc.id.as_str()));
        for target in &sc.target {
            out.push(line(if sc.current() == Some(target) { "native" } else { "native_other" }, format!("{} {} {} {} {}", sc.id, sc.mode, sc.project, target.platform, target.sha256)));
        }
        if sc.current().is_none() {
            out.push(line("unsupported", sc.id.as_str()));
        }
    }
    out.extend(caps.net.iter().map(|h| {
        let kind = if crate::manifest::local_host(h) { "net_local" } else { "net" };
        line(kind, h.as_str())
    }));
    out.extend(caps.env.iter().map(|e| line("env", e.as_str())));
    if caps.storage_mb > 0 {
        out.push(line("storage_mb", caps.storage_mb));
    }
    out.extend(caps.calls.iter().map(|m| line("calls", m.as_str())));
    out.extend(caps.fs.iter().map(|p| line("fs", p.as_str())));
    if manifest.component.is_some() && manifest.events.all() {
        out.push(line("events", "all"));
    }
    // The words said in its own spaces' sessions, offered to it before the model sees them.
    if manifest.component.is_some() && manifest.events.wants_prompt() {
        out.push(line("prompt", "own"));
    }
    // Anyone who can reach this process may send a request to a route: each is a line of its own,
    // by the address it is served at.
    out.extend(manifest.routes.iter().flat_map(|r| {
        let at = format!("/ext/{}/route{}", manifest.package.id, r.path);
        r.methods.iter().map(move |m| line("route", format!("{m} {at}")))
    }));
    // The interface modules run in the page, with its rights: each is a line of its own.
    out.extend(
        manifest
            .ui
            .iter()
            .map(|u| line("ui", format!("{} ({})", u.point, u.module))),
    );
    // What it is told through the shell's own views: what is typed for its commands, its space's
    // sessions for a grouping it computes.
    out.extend(
        manifest
            .inline
            .disclosed(&manifest.package.id)
            .into_iter()
            .map(|v| line("inline", v)),
    );
    // What the interface's frames may reach beyond the package's own names, through the shell.
    out.extend(
        manifest
            .interface
            .calls
            .iter()
            .map(|m| line("ui_calls", m.as_str())),
    );
    if manifest.interface.links {
        out.push(line("links", true));
    }
    if manifest.surfaces.iter().any(|s| s.page.is_some()) {
        out.push(line("frames", true));
    }
    if let Some(agent) = agent {
        out.extend(
            manifest
                .agent
                .install_into
                .iter()
                .map(|i| line("agent", i.as_str())),
        );
        out.extend(agent.powers.iter().map(|p| line(p.capability, p.value.as_str())));
    }
    out
}

/// Refuse an agent package that carries what only a trusted publisher's may: a native process
/// (`[[mcp]]`), a script that decides or rewrites a tool's answer, a module for the page. Every
/// such power is named, so the author knows what to take out or whom to ask to sign.
pub fn check_agent(id: &str, agent: &AgentPackage, trust: Trust) -> Result<(), String> {
    if trust == Trust::Trusted {
        return Ok(());
    }
    let asked: Vec<String> = agent
        .powers
        .iter()
        .filter(|p| p.trusted_only)
        .map(|p| format!("`{}` {}", p.capability, p.value))
        .collect();
    if asked.is_empty() {
        return Ok(());
    }
    Err(format!(
        "`{id}`'s agent package asks for what only a package of a trusted publisher may carry, and this one is {trust}: {}",
        asked.join("; ")
    ))
}

/// The lines `next` asks for that `previous` did not: a host, a variable, a method, a path, an
/// interface module or an instance more; a storage ceiling that grew.
pub fn added(previous: (&Manifest, Option<&AgentPackage>), next: (&Manifest, Option<&AgentPackage>)) -> Vec<Value> {
    let key = |v: &Value| format!("{}={}", v["capability"], v["value"]);
    let before: BTreeSet<String> = lines(previous.0, previous.1)
        .iter()
        .filter(|l| l["capability"] != "storage_mb")
        .map(key)
        .collect();
    let mut out: Vec<Value> = lines(next.0, next.1)
        .into_iter()
        .filter(|l| l["capability"] != "storage_mb" && !before.contains(&key(l)))
        .collect();
    let (old, new) = (
        previous.0.capabilities.storage_mb,
        next.0.capabilities.storage_mb,
    );
    if new > old {
        out.push(json!({"capability": "storage_mb", "value": new, "from": old}));
    }
    out
}

/// The disclosure of a package that read and verified; `previous`, the manifest of the version it
/// would replace, and that one's agent package if it had one.
pub fn disclose(
    inspected: &Inspected,
    verified: &Verified,
    previous: Option<(&Manifest, Option<&AgentPackage>)>,
) -> Value {
    let manifest = &inspected.manifest;
    let agent = inspected.agent.as_ref();
    let package = &manifest.package;
    let caps = &manifest.capabilities;
    let mut disclosure = json!({
        "id": package.id,
        "version": package.version,
        "title": package.title,
        "publisher": package.publisher,
        "description": package.description,
        "trust": verified.trust.as_str(),
        "publisher_key": verified.publisher_key.map(|k| k.hex()),
        "capabilities": {
            "net": caps.net, "env": caps.env, "storage_mb": caps.storage_mb, "calls": caps.calls, "fs": caps.fs,
        },
        "events": manifest.events.tools,
        "lines": lines(manifest, agent),
        "component": manifest.component.as_ref().map(|c| json!({
            "world": c.world, "memory_mb": c.memory_mb, "timeout_ms": c.timeout_ms,
        })),
        "ui": manifest.ui.iter().map(|u| json!({"point": u.point, "module": u.module})).collect::<Vec<_>>(),
        // In the page only for a trusted publisher that did not ask for frames; everyone else's
        // interface runs in its isolated frames, and its modules not at all.
        // The agent package's `[[x-harnix-ui]]` modules are in the page too, for a trusted one.
        "ui_in_page": (!manifest.ui.is_empty()
            && !crate::surface::runs_in_frames(verified.trust, &manifest.interface, true))
            || (verified.trust == Trust::Trusted
                && agent.is_some_and(|a| a.powers.iter().any(|p| p.capability == "agent_ui"))),
        "surfaces": manifest.surfaces.iter().map(|s| json!({"point": s.point, "id": s.id(), "page": s.page})).collect::<Vec<_>>(),
        // Drawn by the shell from the manifest: no code of the package's runs for these.
        "inline": manifest.inline,
        "agent": agent.map(|a| json!({
            "package": a.name, "version": a.version, "install_into": manifest.agent.install_into,
            "powers": a.powers.iter().map(|p| json!({"capability": p.capability, "value": p.value})).collect::<Vec<_>>(),
        })),
        "skills": inspected.skills,
    });
    if let Some(previous) = previous {
        let added = added(previous, (manifest, agent));
        let downgrade =
            crate::store::compare_versions(&package.version, &previous.0.package.version).is_lt();
        disclosure["update"] = json!({
            "from": previous.0.package.version,
            "added": added,
            "downgrade": downgrade,
            "needs_consent": !added.is_empty() || downgrade,
        });
    }
    disclosure
}

/// What consenting to a package is (see the module's docs).
pub fn digest(package: &[u8], verified: &Verified, replaces: Option<&str>) -> String {
    sha256(
        format!(
            "harnix-ext-consent@1\n{}\n{}\n{}\n",
            sha256(package),
            verified.trust,
            replaces.unwrap_or("-")
        )
        .as_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe() -> AgentPackage {
        AgentPackage { name: "acme-notes".into(), version: "1.0.0".into(), powers: Vec::new() }
    }

    fn manifest(caps: &str, ui: bool) -> Manifest {
        Manifest::parse(&format!(
            r#"
[extension]
id = "acme.notes"
version = "1.0.0"
harnix_api = 3
publisher = "acme"

[capabilities]
{caps}
{}
"#,
            if ui {
                "[[ui]]\npoint = \"home.card\"\nmodule = \"card.js\"\napi_version = 5\n"
            } else {
                ""
            }
        ))
        .unwrap()
    }

    #[test]
    fn an_update_to_an_older_version_always_asks() {
        let at = |version: &str| {
            let mut manifest = manifest("", false);
            manifest.package.version = version.into();
            Inspected {
                manifest,
                artifact: None,
                agent: None,
                skills: Vec::new(),
            }
        };
        let verified = Verified {
            trust: crate::signature::Trust::Unsigned,
            publisher_key: None,
            files: Default::default(),
            via_user: false,
        };
        let installed = at("1.10.0").manifest;
        let older = disclose(&at("1.9.0"), &verified, Some((&installed, None)));
        assert_eq!(older["update"]["added"], json!([]));
        assert_eq!(older["update"]["downgrade"], json!(true));
        assert_eq!(older["update"]["needs_consent"], json!(true));
        let newer = disclose(&at("1.11.0"), &verified, Some((&installed, None)));
        assert_eq!(newer["update"]["downgrade"], json!(false));
        assert_eq!(newer["update"]["needs_consent"], json!(false));
    }

    #[test]
    fn an_update_lists_only_what_it_asks_for_more() {
        let before = manifest(
            "net = [\"a.example.com\"]\nstorage_mb = 2\nfs = [\"${data}\"]",
            false,
        );
        let same = manifest(
            "fs = [\"${data}\"]\nnet = [\"a.example.com\"]\nstorage_mb = 2",
            false,
        );
        assert!(added((&before, None), (&same, None)).is_empty());
        // Asking for less is not asking.
        let less = manifest("storage_mb = 1", false);
        assert!(added((&before, None), (&less, None)).is_empty());

        let more = manifest(
            "net = [\"a.example.com\", \"b.example.com\"]\nenv = [\"TOKEN\"]\nstorage_mb = 8\nfs = [\"${data}\"]",
            true,
        );
        assert_eq!(
            added((&before, None), (&more, Some(&probe()))),
            [
                json!({"capability": "net", "value": "b.example.com"}),
                json!({"capability": "env", "value": "TOKEN"}),
                json!({"capability": "ui", "value": "home.card (card.js)"}),
                json!({"capability": "agent", "value": "main"}),
                json!({"capability": "storage_mb", "value": 8, "from": 2}),
            ]
        );
        // An agent package that was there before is not asked for again.
        assert!(added((&more, Some(&probe())), (&more, Some(&probe()))).is_empty());
    }

    #[test]
    fn a_host_on_this_machine_and_every_tool_call_are_said_as_such() {
        let local = manifest("net = [\"127.0.0.1\", \"api.example.com\", \"printer.local\"]", false);
        let kinds: Vec<(String, String)> = lines(&local, None)
            .iter()
            .map(|l| (l["capability"].as_str().unwrap().into(), l["value"].as_str().unwrap().into()))
            .collect();
        assert_eq!(
            kinds,
            [
                ("net_local".into(), "127.0.0.1".into()),
                ("net".into(), "api.example.com".into()),
                ("net_local".into(), "printer.local".into()),
            ]
        );
        let tools = |events: &str| {
            Manifest::parse(&format!(
                "[extension]\nid = \"acme.notes\"\nversion = \"1.0.0\"\nharnix_api = 3\npublisher = \"acme\"\n\n\
                 [[component]]\nname = \"tools\"\nworld = \"harnix:ext/tools-ext@3.0.0\"\n{events}"
            ))
            .unwrap()
        };
        let own = tools("");
        assert!(lines(&own, None).is_empty(), "its own tools' calls are not a capability");
        let all = tools("\n[events]\ntools = \"all\"\n");
        assert_eq!(lines(&all, None), [json!({"capability": "events", "value": "all"})]);
        assert_eq!(added((&own, None), (&all, None)), [json!({"capability": "events", "value": "all"})]);
        let gate = tools("\n[events]\non = [\"prompt.before\"]\n");
        assert_eq!(lines(&gate, None), [json!({"capability": "prompt", "value": "own"})]);
        assert_eq!(added((&own, None), (&gate, None)), [json!({"capability": "prompt", "value": "own"})]);
        let hooked = Manifest::parse(
            "[extension]\nid = \"acme.notes\"\nversion = \"1.0.0\"\nharnix_api = 3\npublisher = \"acme\"\n\n\
             [[component]]\nname = \"b\"\nworld = \"harnix:ext/backend-ext@3.0.0\"\n\n\
             [[route]]\nname = \"gh\"\npath = \"/hooks/gh\"\nmethods = [\"POST\", \"GET\"]\n",
        )
        .unwrap();
        assert_eq!(
            lines(&hooked, None),
            [
                json!({"capability": "route", "value": "POST /ext/acme.notes/route/hooks/gh"}),
                json!({"capability": "route", "value": "GET /ext/acme.notes/route/hooks/gh"}),
            ]
        );
    }

    fn agent_with(toml: &str) -> AgentPackage {
        let text = format!("[plugin]\nname = \"acme-notes\"\nversion = \"1.0.0\"\n{toml}");
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("agent")).unwrap();
        std::fs::write(dir.path().join("agent/plugin.toml"), text).unwrap();
        std::fs::write(
            dir.path().join("harnix-ext.toml"),
            "[extension]\nid = \"acme.notes\"\nversion = \"1.0.0\"\nharnix_api = 3\npublisher = \"acme\"\n",
        )
        .unwrap();
        crate::package::inspect_dir(dir.path()).unwrap().agent.unwrap()
    }

    #[test]
    fn only_a_trusted_publishers_agent_package_may_carry_what_reaches_further() {
        for risky in [
            "[[mcp]]\nname = \"gh\"\nkind = \"stdio\"\n",
            "[[script]]\npoint = \"tool.around\"\nentry = \"a.js:f\"\n",
            "[[script]]\npoint = \"tool.result\"\nentry = \"a.js:f\"\n",
            "[[x-harnix-ui]]\npoint = \"home.card\"\nmodule = \"c.js\"\n",
        ] {
            let agent = agent_with(risky);
            for trust in [Trust::Store, Trust::Unsigned] {
                let err = check_agent("acme.notes", &agent, trust).unwrap_err();
                assert!(err.contains("acme.notes") && err.contains("agent_"), "{err}");
            }
            assert!(check_agent("acme.notes", &agent, Trust::Trusted).is_ok());
        }
        // Everything else is allowed at every level, and disclosed.
        let mild = agent_with(
            "[[script]]\npoint = \"prompt.block\"\nentry = \"a.js:f\"\n[[command]]\nname = \"go\"\nentry = \"a.js:g\"\ndescription = \"d\"\n\
             [skills]\ndir = \"skills\"\n[x-harnix-flows]\ndir = \"flows\"\n",
        );
        for trust in [Trust::Store, Trust::Unsigned, Trust::Trusted] {
            assert!(check_agent("acme.notes", &mild, trust).is_ok());
        }
        let kinds: Vec<String> = lines(&manifest("", false), Some(&mild))
            .iter()
            .map(|l| l["capability"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(kinds, ["agent", "agent_command", "agent_flows", "agent_prompt", "agent_skills"]);
        // Several are all named in one refusal.
        let both = agent_with("[[mcp]]\nname = \"gh\"\nkind = \"stdio\"\n[[x-harnix-ui]]\npoint = \"home.card\"\nmodule = \"c.js\"\n");
        let err = check_agent("acme.notes", &both, Trust::Store).unwrap_err();
        assert!(err.contains("`agent_mcp` gh") && err.contains("`agent_ui` home.card (c.js)"), "{err}");
    }

    #[test]
    fn an_update_that_brings_a_command_asks_again_and_a_trusted_page_module_is_in_the_page() {
        let before = agent_with("");
        let after = agent_with("[[command]]\nname = \"go\"\nentry = \"a.js:g\"\ndescription = \"d\"\n");
        let installed = manifest("", false);
        let inspected = |agent: &AgentPackage| Inspected {
            manifest: manifest("", false),
            artifact: None,
            agent: Some(agent.clone()),
            skills: Vec::new(),
        };
        let verified = |trust| Verified { trust, publisher_key: None, files: Default::default(), via_user: false };
        let d = disclose(&inspected(&after), &verified(Trust::Store), Some((&installed, Some(&before))));
        assert_eq!(d["update"]["added"], json!([{"capability": "agent_command", "value": "go"}]));
        assert_eq!(d["update"]["needs_consent"], json!(true));
        let same = disclose(&inspected(&before), &verified(Trust::Store), Some((&installed, Some(&before))));
        assert_eq!(same["update"]["needs_consent"], json!(false));

        let ui = agent_with("[[x-harnix-ui]]\npoint = \"home.card\"\nmodule = \"c.js\"\n");
        let trusted = disclose(&inspected(&ui), &verified(Trust::Trusted), None);
        assert_eq!(trusted["ui_in_page"], json!(true));
        assert!(trusted["lines"].as_array().unwrap().contains(&json!({"capability": "agent_ui", "value": "home.card (c.js)"})));
        assert_eq!(disclose(&inspected(&before), &verified(Trust::Trusted), None)["ui_in_page"], json!(false));
    }

    #[test]
    fn every_capability_is_a_line() {
        let m = manifest("net = [\"h\"]\nenv = [\"E\"]\nstorage_mb = 3\ncalls = [\"harnix.sessions.list\"]\nfs = [\"${project}\"]\n\n[interface]\ncalls = [\"harnix.sessions.list\"]\nlinks = true\n\n[[surface]]\npoint = \"home.card\"\npage = \"card.html\"", true);
        let kinds: Vec<String> = lines(&m, Some(&probe()))
            .iter()
            .map(|l| l["capability"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            kinds,
            [
                "net",
                "env",
                "storage_mb",
                "calls",
                "fs",
                "ui",
                "ui_calls",
                "links",
                "frames",
                "agent"
            ]
        );
    }
}
