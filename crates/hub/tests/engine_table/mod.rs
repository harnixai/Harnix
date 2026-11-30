//! The engine's methods that pass through the hub, as far as these tests use them: the hub is
//! handed its engine's table, and this crate does not link an engine to take it from. The rows
//! carry what the real ones do for the same names.

use harnix_contract::s1::{caps, RowScope};
use harnix_engine_link::{After, Known, PassthroughRow, RowAccess};

pub const TABLE: &[PassthroughRow] = &[
    PassthroughRow::new("engine.session.list", RowAccess::Device(RowScope::Space)).after(After::Sessions),
    PassthroughRow::new("engine.session.get", RowAccess::Device(RowScope::Session)).after(After::OneSession).reads_session(),
    PassthroughRow::new("engine.session.history", RowAccess::Device(RowScope::Session)).reads_session(),
    PassthroughRow::new("engine.session.entries", RowAccess::Device(RowScope::Session)).after(After::Entries).reads_session(),
    PassthroughRow::new("engine.session.resume", RowAccess::Device(RowScope::Session)).reads_session(),
    PassthroughRow::new("engine.scene.list", RowAccess::Device(RowScope::Open)).after(After::SceneList).known(Known::SceneList),
    PassthroughRow::new("engine.scene.describe", RowAccess::Device(RowScope::Open)).after(After::OneScene),
    PassthroughRow::new("engine.scene.activate", RowAccess::Device(RowScope::Open)).after(After::OneScene),
    PassthroughRow::new("engine.commands.list", RowAccess::Device(RowScope::Open)).known(Known::CommandsList),
    PassthroughRow::new("engine.daemon.status", RowAccess::Device(RowScope::Open)).known(Known::DaemonStatus),
    PassthroughRow::new("engine.plugin.list", RowAccess::Device(RowScope::Open)).settings(),
    PassthroughRow::new("engine.session.inspectContext", RowAccess::Capability(caps::ENGINE_INSPECT, RowScope::Session)).context_request(),
    PassthroughRow::new("engine.session.dropMessages", RowAccess::Capability(caps::ENGINE_CONTROL, RowScope::Session))
        .after(After::Redrawn)
        .context_request(),
    PassthroughRow::new("engine.session.editMessage", RowAccess::Capability(caps::ENGINE_CONTROL, RowScope::Session))
        .after(After::Redrawn)
        .context_request(),
    PassthroughRow::new("engine.config.get", RowAccess::Capability(caps::ENGINE_CONFIG_READ, RowScope::Open)).settings(),
    PassthroughRow::new("engine.config.reload", RowAccess::Capability(caps::ENGINE_CONFIG_WRITE, RowScope::Open)).settings(),
    PassthroughRow::new("engine.plugin.install", RowAccess::Capability(caps::ENGINE_PLUGINS, RowScope::Open)).settings(),
    PassthroughRow::new("engine.project.status", RowAccess::Capability(caps::ENGINE_CONTROL, RowScope::Open)).settings(),
    PassthroughRow::new("engine.project.trust", RowAccess::Capability(caps::ENGINE_CONTROL, RowScope::Open)).settings(),
    PassthroughRow::new("engine.mcp.callTool", RowAccess::Capability(caps::ENGINE_MCP_CALL, RowScope::Open)).audited(),
    PassthroughRow::new("engine.schedule.list", RowAccess::Capability(caps::ENGINE_INSPECT, RowScope::Open)),
    PassthroughRow::new("engine.schedule.delete", RowAccess::Capability(caps::ENGINE_CONTROL, RowScope::Open)),
    PassthroughRow::new(
        "engine.config.setProvider",
        RowAccess::Refused { why: "changing provider credentials would point model traffic elsewhere", capability: Some(caps::ENGINE_CONFIG_WRITE) },
    )
    .settings(),
    PassthroughRow::new("engine.session.run_turn", RowAccess::HubOwned("the hub owns turns")),
    PassthroughRow::new("engine.session.import", RowAccess::Internal).known(Known::SessionImport),
];
