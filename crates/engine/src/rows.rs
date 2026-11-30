//! The engine's methods that pass through the hub: one explicit row each, named `engine.` and the
//! engine's own name, with how far it is open and what the hub does around it.
//!
//! An allow-list, not a deny-list: the engine trusts whoever reaches its dispatch, and in this
//! process that is the hub. A name that is not a row here is not reachable at all.
//!
//! The hub is handed this table once and reads it as data; the names are spelled here and nowhere
//! in the skeleton. The hub hands each its own row's name; the engine's link takes the `engine.`
//! off.

use harnix_contract::s1::{caps, RowScope};
use harnix_engine_link::{After, Known, PassthroughRow, RowAccess};

use RowAccess::{Capability as Cap, Device, HubOwned, Internal, Refused};

/// Why a device does not sign in to an MCP server on the engine directly.
const MCP_SIGN_IN: &str = "an MCP server's sign-in hands its tokens to the engine: it goes through the settings page, which says which server";

/// Why a device does not change the engine's provider settings.
const PROVIDER_TRAFFIC: &str = "changing provider credentials or base_url would point model traffic elsewhere";

/// Why a device does not run the engine's config import.
const IMPORT: &str = "config import runs outside the disclosure this layer is for";

/// Every row, in the groups below.
pub const PASSTHROUGH: &[PassthroughRow] = &[
    // Passed through for any device and any extension, with what each acts on, and whether it
    // reaches the engine's settings or plugins — which nobody reaches on an extension's engine:
    // its carrier wrote them.
    PassthroughRow::new("engine.session.list", Device(RowScope::Space)).after(After::Sessions),
    PassthroughRow::new("engine.session.get", Device(RowScope::Session)).after(After::OneSession).reads_session(),
    PassthroughRow::new("engine.session.history", Device(RowScope::Session)).reads_session(),
    PassthroughRow::new("engine.session.entries", Device(RowScope::Session)).after(After::Entries).reads_session(),
    PassthroughRow::new("engine.session.resume", Device(RowScope::Session)).reads_session(),
    PassthroughRow::new("engine.scene.list", Device(RowScope::Open)).after(After::SceneList).known(Known::SceneList),
    PassthroughRow::new("engine.scene.describe", Device(RowScope::Open)).after(After::OneScene),
    PassthroughRow::new("engine.scene.activate", Device(RowScope::Open)).after(After::OneScene),
    PassthroughRow::new("engine.commands.list", Device(RowScope::Open)).known(Known::CommandsList),
    PassthroughRow::new("engine.mcp.status", Device(RowScope::Open)),
    PassthroughRow::new("engine.plugin.list", Device(RowScope::Open)).settings(),
    PassthroughRow::new("engine.daemon.status", Device(RowScope::Open)).known(Known::DaemonStatus),
    PassthroughRow::new("engine.daemon.ping", Device(RowScope::Open)),
    PassthroughRow::new("engine.daemon.doctor", Device(RowScope::Open)),
    // What no device calls directly, open to the kernel and an extension holding the capability:
    // looking into a session and changing its context (a device reaches those through an
    // extension's own methods, which say what they are doing — `observability.*`), reading
    // settings, managing packages. A session's inside, read, changed or exported, is one session
    // each.
    //
    // Reaching Agix's own `engine.plugin.install` and friends is not opened to devices, because
    // changing what is installed changes what this host serves, and going around the host would
    // leave a disabled package's interface module still being served with nothing to notice it.
    //
    // The engine takes one context request at a time for a session and refuses another that comes
    // while one is under way (`SESSION_BUSY`, reason `context_operation`). Two readers of a
    // session's context — the right column's context tab and the composer's gauge, say — are not a
    // conflict, so the hub sends them one after the other rather than let one be refused. A turn
    // still refuses them while it runs: that is the engine's to say.
    PassthroughRow::new("engine.session.tasks", Cap(caps::ENGINE_INSPECT, RowScope::Session)),
    PassthroughRow::new("engine.session.taskOutput", Cap(caps::ENGINE_INSPECT, RowScope::Session)),
    PassthroughRow::new("engine.session.inspectContext", Cap(caps::ENGINE_INSPECT, RowScope::Session)).context_request(),
    PassthroughRow::new("engine.session.goal", Cap(caps::ENGINE_INSPECT, RowScope::Session)).after(After::Goal),
    PassthroughRow::new("engine.session.stopTask", Cap(caps::ENGINE_CONTROL, RowScope::Session)).after(After::Tasks),
    PassthroughRow::new("engine.session.messageTask", Cap(caps::ENGINE_CONTROL, RowScope::Session)),
    // A sub-agent started under a session by the host, not by its model: it spends on the
    // session's account and works under its permissions, so every start is kept in the timeline.
    PassthroughRow::new("engine.session.startAgent", Cap(caps::ENGINE_CONTROL, RowScope::Session)).after(After::Tasks).audited(),
    PassthroughRow::new("engine.session.dropMessages", Cap(caps::ENGINE_CONTROL, RowScope::Session)).after(After::Redrawn).context_request(),
    PassthroughRow::new("engine.session.editMessage", Cap(caps::ENGINE_CONTROL, RowScope::Session)).after(After::Redrawn).context_request(),
    PassthroughRow::new("engine.session.compact", Cap(caps::ENGINE_CONTROL, RowScope::Session)).after(After::Relisted),
    PassthroughRow::new("engine.session.clear", Cap(caps::ENGINE_CONTROL, RowScope::Session)).after(After::Relisted),
    PassthroughRow::new("engine.session.rename", Cap(caps::ENGINE_CONTROL, RowScope::Session)).after(After::Relisted),
    PassthroughRow::new("engine.session.setModel", Cap(caps::ENGINE_CONTROL, RowScope::Session)),
    // Every watcher hears the change from the engine, and the hub with them.
    PassthroughRow::new("engine.session.setPermissionMode", Cap(caps::ENGINE_CONTROL, RowScope::Session)),
    PassthroughRow::new("engine.session.setGoal", Cap(caps::ENGINE_CONTROL, RowScope::Session)).after(After::Goal),
    PassthroughRow::new("engine.session.updateGoal", Cap(caps::ENGINE_CONTROL, RowScope::Session)).after(After::Goal),
    PassthroughRow::new("engine.session.export", Cap(caps::ENGINE_EXPORT, RowScope::Session)),
    // A recorded call sent again to a real provider, edited: it writes nothing and changes no
    // session, but it spends and carries the whole system prompt out, so it takes a developer's
    // capability. Replay stays the process's: this is the one way a recording reaches a provider.
    PassthroughRow::new("engine.session.rerunCall", Cap(caps::RECORDINGS_RERUN, RowScope::Session)),
    PassthroughRow::new("engine.config.get", Cap(caps::ENGINE_CONFIG_READ, RowScope::Open)).settings(),
    PassthroughRow::new("engine.config.getProvider", Cap(caps::ENGINE_CONFIG_READ, RowScope::Open)).settings(),
    // Why a settings key has the value it has, tier by tier (and a session's own layer, given
    // one): what the settings page shows when a value written did not take. Read only.
    PassthroughRow::new("engine.config.explain", Cap(caps::ENGINE_CONFIG_READ, RowScope::Open)).settings(),
    // A provider's endpoint asked which models it serves, with the credentials it has: nothing is
    // written, and nothing leaves but to where the provider already sends its model calls.
    PassthroughRow::new("engine.config.listModels", Cap(caps::ENGINE_CONFIG_READ, RowScope::Open)).settings(),
    PassthroughRow::new("engine.config.reload", Cap(caps::ENGINE_CONFIG_WRITE, RowScope::Open)).settings().audited(),
    PassthroughRow::new("engine.plugin.install", Cap(caps::ENGINE_PLUGINS, RowScope::Open)).settings().audited(),
    PassthroughRow::new("engine.plugin.uninstall", Cap(caps::ENGINE_PLUGINS, RowScope::Open)).settings().audited(),
    PassthroughRow::new("engine.plugin.enable", Cap(caps::ENGINE_PLUGINS, RowScope::Open)).settings().audited(),
    PassthroughRow::new("engine.plugin.disable", Cap(caps::ENGINE_PLUGINS, RowScope::Open)).settings().audited(),
    PassthroughRow::new("engine.plugin.reload", Cap(caps::ENGINE_PLUGINS, RowScope::Open)).settings().audited(),
    // The plugins' functions (`[[function]]`): what there is, open to read; calling one runs it in
    // a session's environment through its tool pipeline as the host's own call — a session's asks
    // count as answered, so it takes the capability, and every call is kept in the timeline.
    PassthroughRow::new("engine.plugin.functions", Device(RowScope::Open)),
    PassthroughRow::new("engine.plugin.call", Cap(caps::ENGINE_FUNCTIONS, RowScope::Open)).audited().namespaced_run_id(),
    PassthroughRow::new("engine.plugin.cancel", Cap(caps::ENGINE_FUNCTIONS, RowScope::Open)).namespaced_run_id(),
    // The host's own command run in the engine's sandbox — a gate's tests, a report's `git log` —
    // with no model, no permission asked and no session: what runs is the caller's to decide, so
    // it takes the capability, and every run is kept in the timeline. Only an engine in this
    // process serving its embedder has it (its identity says `host_exec`); another answers that
    // there is no such method.
    PassthroughRow::new("engine.exec.run", Cap(caps::ENGINE_EXEC, RowScope::Open)).audited().namespaced_run_id(),
    PassthroughRow::new("engine.exec.cancel", Cap(caps::ENGINE_EXEC, RowScope::Open)).namespaced_run_id(),
    // An MCP server's tool called by the host, outside any turn, through the tool pipeline of a
    // session or of a pair (project, scene) — an approval raised with a service, say. A
    // session's asks count as answered, deny rules and plan mode still refuse, so it takes the
    // capability; every call is kept in the timeline. Listing what can be called connects the
    // pair's servers the way its first session would. `mcp.cancel` and `plugin.cancel` stop the
    // same calls: a call's `run_id` is the connection's, one name space for both.
    PassthroughRow::new("engine.mcp.tools", Cap(caps::ENGINE_MCP_CALL, RowScope::Open)),
    PassthroughRow::new("engine.mcp.callTool", Cap(caps::ENGINE_MCP_CALL, RowScope::Open)).audited().namespaced_run_id(),
    PassthroughRow::new("engine.mcp.cancel", Cap(caps::ENGINE_MCP_CALL, RowScope::Open)).namespaced_run_id(),
    // A project's trust: whether its own hooks, MCP servers, looser settings, agent types and
    // skills are in force (`docs/harnix-app.md` §3). Read and written by an extension holding
    // `engine.control` — a device decides through the projects space's own methods, which say what
    // they are doing. Trust is kept in the engine's global settings, so an extension's engine
    // refuses it as it refuses its settings.
    PassthroughRow::new("engine.project.status", Cap(caps::ENGINE_CONTROL, RowScope::Open)).settings(),
    PassthroughRow::new("engine.project.trust", Cap(caps::ENGINE_CONTROL, RowScope::Open)).settings().audited(),
    // The engine's own schedule: jobs a model made with its cron tools, each a turn in its
    // session, in UTC (`docs/harnix-app.md` §9). Read by an extension holding `engine.inspect`, a
    // job deleted by one holding `engine.control`; a device sees and deletes them through the
    // extension that lists them beside its own schedules. Nobody makes one through here: making
    // them is the model's.
    PassthroughRow::new("engine.schedule.list", Cap(caps::ENGINE_INSPECT, RowScope::Open)),
    PassthroughRow::new("engine.schedule.delete", Cap(caps::ENGINE_CONTROL, RowScope::Open)),
    // The engine methods that change credentials, repoint model endpoints, or hand the caller the
    // process itself. Refused to devices always, with the reason written out — the engine trusts
    // whoever reaches its dispatch, and in this process that is the hub (concept §3.4). The kernel
    // may call one, and an extension holding the capability beside it; no capability is the
    // kernel alone.
    //
    // `plugin.*` is deliberately **not** among these. Installing a plugin runs code, but one
    // process serves one user and a device is that person: the question this layer really answers
    // is "may installed code do this on their behalf", not "may this person install something".
    // The enforcement that matters is the engine's — its capability gate, its sandbox, and the
    // disclosure it returns from the install itself.
    //
    // `engine.mcp.addServer` stays refused, and the difference is the point: it configures a
    // subprocess-spawning tool with no manifest, no capability declaration and no disclosure at
    // all. A device adds one through the `settings` extension, which holds `engine.mcp` and says
    // what it does; the same goes for changing, removing, switching and reconnecting one, and for
    // signing in to one.
    PassthroughRow::new("engine.config.setProvider", Refused { why: PROVIDER_TRAFFIC, capability: Some(caps::ENGINE_CONFIG_WRITE) }).settings().audited(),
    PassthroughRow::new("engine.config.set", Refused { why: PROVIDER_TRAFFIC, capability: Some(caps::ENGINE_CONFIG_WRITE) }).settings().audited(),
    PassthroughRow::new("engine.config.update", Refused { why: PROVIDER_TRAFFIC, capability: Some(caps::ENGINE_CONFIG_WRITE) }).settings().audited(),
    PassthroughRow::new(
        "engine.mcp.addServer",
        Refused { why: "adding an MCP server is equivalent to installing a tool that runs subprocesses", capability: Some(caps::ENGINE_MCP) },
    )
    .settings(),
    PassthroughRow::new(
        "engine.mcp.updateServer",
        Refused { why: "changing an MCP server is equivalent to installing a tool that runs subprocesses", capability: Some(caps::ENGINE_MCP) },
    )
    .settings(),
    PassthroughRow::new(
        "engine.mcp.removeServer",
        Refused { why: "removing an MCP server changes which tools run subprocesses", capability: Some(caps::ENGINE_MCP) },
    )
    .settings(),
    PassthroughRow::new(
        "engine.mcp.setEnabled",
        Refused { why: "switching an MCP server on starts a tool that runs subprocesses", capability: Some(caps::ENGINE_MCP) },
    )
    .settings(),
    PassthroughRow::new(
        "engine.mcp.reconnect",
        Refused { why: "reconnecting an MCP server starts its subprocess again", capability: Some(caps::ENGINE_MCP) },
    )
    .settings(),
    PassthroughRow::new("engine.mcp.auth.start", Refused { why: MCP_SIGN_IN, capability: Some(caps::ENGINE_MCP) }).settings(),
    PassthroughRow::new("engine.mcp.auth.complete", Refused { why: MCP_SIGN_IN, capability: Some(caps::ENGINE_MCP) }).settings(),
    PassthroughRow::new("engine.mcp.auth.cancel", Refused { why: MCP_SIGN_IN, capability: Some(caps::ENGINE_MCP) }).settings(),
    PassthroughRow::new("engine.mcp.auth.logout", Refused { why: MCP_SIGN_IN, capability: Some(caps::ENGINE_MCP) }).settings(),
    PassthroughRow::new("engine.import.run", Refused { why: IMPORT, capability: None }),
    PassthroughRow::new("engine.import.list", Refused { why: IMPORT, capability: None }),
    // What the hub owns. Refused to everyone, the kernel and every module included, and never
    // grantable: each is a way around the hub, and the hub being the only holder of sessions is
    // the invariant everything else rests on.
    PassthroughRow::new("engine.daemon.shutdown", HubOwned("the process is stopped by whoever started it, not over its own protocol")),
    PassthroughRow::new(
        "engine.session.run_turn",
        HubOwned("use harnix.session.send — the hub owns turns, so closing a tab cannot lose one"),
    ),
    PassthroughRow::new("engine.session.subscribe", HubOwned("use harnix.session.attach — the hub subscribes before any client does")),
    PassthroughRow::new("engine.session.unsubscribe", HubOwned("use harnix.session.detach — the hub owns subscriptions")),
    PassthroughRow::new("engine.daemon.subscribeEvents", HubOwned("host events are the hub's to fan out")),
    PassthroughRow::new(
        "engine.session.setPrompt",
        HubOwned("use harnix.session.setPrompt — the hub keeps the scene's text in front of yours"),
    ),
    // Not rows: what the hub asks of the engine for itself, under its own semantics.
    PassthroughRow::new("engine.session.import", Internal).known(Known::SessionImport),
];

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::BTreeSet;

    use harnix_engine_link::known;

    /// A name once, so that a row cannot be shadowed by another of its name.
    #[test]
    fn no_name_is_twice_in_the_table() {
        let mut seen = BTreeSet::new();
        for row in PASSTHROUGH {
            assert!(row.name.starts_with("engine."), "{}", row.name);
            assert!(seen.insert(row.name), "{} is twice", row.name);
        }
    }

    /// The rows the skeleton calls itself are all there.
    #[test]
    fn every_row_the_skeleton_calls_is_in_the_table() {
        for which in [Known::SceneList, Known::DaemonStatus, Known::CommandsList, Known::SessionImport] {
            assert!(known(PASSTHROUGH, which).starts_with("engine."));
        }
    }

    /// What reaches the engine's settings or plugins is what its capabilities say, and a project's
    /// trust, which is kept there too.
    #[test]
    fn a_row_reaches_settings_by_its_capability() {
        let on_settings = [caps::ENGINE_CONFIG_READ, caps::ENGINE_CONFIG_WRITE, caps::ENGINE_PLUGINS, caps::ENGINE_MCP];
        for row in PASSTHROUGH {
            let by_capability = match &row.access {
                Cap(cap, _) => on_settings.contains(cap),
                Refused { capability: Some(cap), .. } => on_settings.contains(cap),
                _ => false,
            };
            let expected = by_capability || row.name == "engine.plugin.list" || row.name.starts_with("engine.project.");
            assert_eq!(row.settings, expected, "{}", row.name);
        }
    }

    /// The rows an allow of is put in the timeline: the engine's settings and plugins written, a
    /// project trusted, a sub-agent started, a function, a command or an MCP tool run by the host
    /// — never a read.
    #[test]
    fn only_what_changes_settings_plugins_or_trust_is_audited() {
        let audited: BTreeSet<_> = PASSTHROUGH.iter().filter(|r| r.audited).map(|r| r.name).collect();
        let expected: BTreeSet<_> = [
            "engine.config.set",
            "engine.config.update",
            "engine.config.setProvider",
            "engine.config.reload",
            "engine.plugin.install",
            "engine.plugin.uninstall",
            "engine.plugin.enable",
            "engine.plugin.disable",
            "engine.plugin.reload",
            "engine.plugin.call",
            "engine.exec.run",
            "engine.mcp.callTool",
            "engine.project.trust",
            "engine.session.startAgent",
        ]
        .into_iter()
        .collect();
        assert_eq!(audited, expected);
    }

    /// What runs a command, calls a function or calls an MCP tool as the host is never a
    /// device's: each takes its capability, and nothing else asks for those.
    #[test]
    fn the_hosts_own_calls_are_never_a_devices() {
        let held: Vec<_> = PASSTHROUGH
            .iter()
            .filter_map(|r| match &r.access {
                Cap(cap, _) if [caps::ENGINE_EXEC, caps::ENGINE_MCP_CALL, caps::ENGINE_FUNCTIONS].contains(cap) => Some((r.name, cap.as_str())),
                Device(_) => (r.name.starts_with("engine.exec.") || ["engine.mcp.tools", "engine.mcp.callTool", "engine.mcp.cancel", "engine.plugin.call"].contains(&r.name))
                    .then_some((r.name, "device")),
                _ => None,
            })
            .collect();
        assert_eq!(
            held,
            [
                ("engine.plugin.call", "engine.functions"),
                ("engine.plugin.cancel", "engine.functions"),
                ("engine.exec.run", "engine.exec"),
                ("engine.exec.cancel", "engine.exec"),
                ("engine.mcp.tools", "engine.mcp.call"),
                ("engine.mcp.callTool", "engine.mcp.call"),
                ("engine.mcp.cancel", "engine.mcp.call"),
            ]
        );
    }

    /// A recording reaches a provider by one row alone, behind the developer's capability and for
    /// one session; no other row asks for that capability.
    #[test]
    fn a_recorded_call_is_sent_again_only_with_recordings_rerun() {
        let rerun: Vec<_> = PASSTHROUGH
            .iter()
            .filter(|r| matches!(&r.access, Cap(cap, _) | Refused { capability: Some(cap), .. } if *cap == caps::RECORDINGS_RERUN))
            .map(|r| r.name)
            .collect();
        assert_eq!(rerun, ["engine.session.rerunCall"]);
        let row = harnix_engine_link::find(PASSTHROUGH, "engine.session.rerunCall").unwrap();
        assert!(matches!(row.access, Cap(_, RowScope::Session)));
        assert!(!row.settings && !row.reads_session && !row.context_request, "it changes no session and reads none for another space");
    }

    /// What an exposed session lets another space do by looking, and the context requests the hub
    /// sends one at a time.
    #[test]
    fn the_reads_of_a_session_and_the_context_requests_are_those_listed() {
        let named = |pick: fn(&PassthroughRow) -> bool| PASSTHROUGH.iter().filter(|r| pick(r)).map(|r| r.name).collect::<Vec<_>>();
        assert_eq!(
            named(|r| r.reads_session),
            ["engine.session.get", "engine.session.history", "engine.session.entries", "engine.session.resume"]
        );
        assert_eq!(
            named(|r| r.context_request),
            ["engine.session.inspectContext", "engine.session.dropMessages", "engine.session.editMessage"]
        );
    }
}
