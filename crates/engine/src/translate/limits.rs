//! The limits and time limits of Agix's side that a link keeps to, each with where Agix says it.

use super::*;

/// The most tools one connection may declare: `MAX_DECLARED` in `agix/crates/runtime/src/host_tools.rs`.
/// One constant for the engine and the scene layers (`harnix_engine_link::scene`).
pub(crate) use harnix_engine_link::scene::MAX_TOOLS;

/// The calls that carry their own time limit (`timeout_ms`), with the engine's default and the
/// most it takes (`agix/docs/daemon_rpc_protocol.md`, each call's `timeout_ms` row): a link waits for their reply as long as the call may run, and a little more.
pub(super) const OWN_TIMEOUTS: &[(&str, u64, u64)] = &[(EXEC_RUN, 60_000, 1_800_000), (PLUGIN_CALL, 120_000, 600_000), (MCP_CALL_TOOL, 120_000, 600_000)];

/// What a call that times itself is given past its own limit: the reply's way back, and a call
/// that is stopped at its limit finishing.
pub(super) const OWN_TIMEOUT_MARGIN: u64 = 30_000;

/// How long a reply to `method` with `params` may take when the call carries its own time limit:
/// its `timeout_ms` (the engine's default when it gives none, at most the engine's most) and a
/// margin. `None` for a call that does not.
pub(crate) fn own_deadline(method: &str, params: &Value) -> Option<std::time::Duration> {
    let (_, default, most) = OWN_TIMEOUTS.iter().find(|(name, ..)| *name == method)?;
    let asked = params.get("timeout_ms").and_then(Value::as_u64).unwrap_or(*default);
    Some(std::time::Duration::from_millis(asked.min(*most) + OWN_TIMEOUT_MARGIN))
}

/// The longest description a declared tool may have, in bytes: `MAX_DESCRIPTION_BYTES` in
/// `agix/crates/runtime/src/host_tools.rs`.
pub(super) const MAX_DESCRIPTION: usize = 8192;
/// How long the engine waits for a declared tool that names no time of its own: its longest
/// (`HostToolDecl::MAX_TIMEOUT` in `agix/crates/core/src/interface/host_call.rs`). A
/// native tool has no timeout of its own, and a package's has its call's.
pub(super) const HOST_TOOL_TIMEOUT_MS: u64 = 1_860_000;
/// The shortest a declared tool may ask for (`HostToolDecl::MIN_TIMEOUT`, same file). A tool's own
/// time is held to `HOST_TOOL_MIN_TIMEOUT_MS..=HOST_TOOL_TIMEOUT_MS`: Agix refuses the whole
/// `daemon.setHostTools` (and a session's `host_tools` option) for one outside it.
pub(super) const HOST_TOOL_MIN_TIMEOUT_MS: u64 = 1_000;
/// How long the engine waits for a registered hook: its longest (`timeout_ms` of `hook_call` in
/// `agix/docs/daemon_rpc_protocol.md`, at most 30000). A package's hook is a call to
/// another process.
pub(super) const HOST_HOOK_TIMEOUT_MS: u64 = 30_000;

/// The most a host hook's `additional_context` may add, in characters: the same limit as a hook
/// of the settings (`agix/docs/daemon_rpc_protocol.md` §6.3, `additional_context`).
pub(crate) const MAX_CONTEXT: usize = 10_000;
/// A page of a recording's calls: the protocol's most (`agix/docs/daemon_rpc_protocol.md`, a
/// list's `limit` is clamped to 500).
pub(crate) const PAGE: usize = 500;
