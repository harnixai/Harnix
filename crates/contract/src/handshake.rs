//! One handshake, one negotiation.
//!
//! Protocol version, contribution API version, topology and capability bits
//! are agreed once. In a multi-channel topology the later channels carry the
//! credential the handshake produced rather than negotiating again — a
//! negotiation held twice is a negotiation that one day produces two answers
//! (concept_and_architecture.md §3.3.3).
//!
//! A mismatch is refused with a reason. There is no silent downgrade: a
//! half-compatible client produces bug reports nobody can act on.

use serde::{Deserialize, Serialize};

/// The client-facing protocol. Bumped when a method, an event shape or an
/// error code changes in a way a client can observe.
///
/// Stated once, here. The interface's copy is generated from it
/// (`ui/packages/core/src/protocol/generated/contract.ts`, checked for drift by
/// `scripts/check.sh`) — a version written down twice by hand eventually
/// disagrees with itself, and the symptom is a refused handshake nobody changed.
///
/// 5: the names are regular — the kernel's are `harnix.<area>.<verb>`, the engine's pass-through
/// rows are `engine.*`, an extension's are under its id — and `harnix.hello` says `main` where it
/// said `system`.
pub const PROTOCOL_VERSION: u32 = 5;

/// The contribution point API. Bumped when a contribution point's contract
/// changes — separately from the protocol, because a UI bundle can be current
/// on one and stale on the other.
///
/// 2: a contribution is a precompiled ES module that imports `react`, `react-dom`,
/// `react/jsx-runtime` and `@harnix/react` from the page's import map rather than bringing its
/// own. React's major version is therefore part of this contract: a new React major is a new
/// version here.
///
/// 3: the host API (`HostApi`, `useHost()`), a ninth kernel point (`session.action`), points an
/// extension defines (`definePoint`), `space` in groups, and activation by `hello.extensions`.
///
/// 4: a tenth kernel point (`sidebar.tab`: the right column's tab types), the host API's
/// `sidebar` (the navigation controller) and the tab domain `useTabInfo()`; an eleventh
/// (`shortcut`: a command with a key the person may change). Additive: a module written for 3
/// still finds everything it used.
///
/// Still 4, within the same unreleased version: a twelfth kernel point (`conversation.view`:
/// another view of the centre beside the conversation — a trajectory, say) and the host API's
/// `conversation` (which view is in front). Additive again: nothing a module for 4 used moved.
///
/// 5: a thirteenth kernel point (`conversation.follower`: code that follows the open conversation
/// — the shell calls every follower when one opens and disposes them when it closes or another
/// opens — handed `{instance, sessionId, insert, subscribe, isLoading}`; for UI packages compiled
/// into the shell and runtime modules, not a frame's surface). Additive.
pub const CONTRIB_API_VERSION: u32 = 5;

/// The oldest contribution API a module may be written for and still load: 4 and 5 only added to
/// 3, so a module written for 3 runs as before.
pub const CONTRIB_API_MIN: u32 = 3;

/// Whether a module written for contribution API `n` loads: `CONTRIB_API_MIN..=CONTRIB_API_VERSION`.
pub fn contrib_api_supported(n: u32) -> bool {
    (CONTRIB_API_MIN..=CONTRIB_API_VERSION).contains(&n)
}

/// How the five channel semantics are carried.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Topology {
    /// One bidirectional connection carries all five (bulk still goes around
    /// it). Fewest connections, simplest ordering, a return path for free.
    /// The default at the edge, where a connection costs more than middleware.
    SingleDuplex,
    /// Unary and out-of-band over plain HTTP; session events and host events
    /// each on their own download-only stream. Behind a reverse proxy, where
    /// ordinary HTTP buys ordinary middleware.
    SplitStreams,
    /// Unary and bulk only; events by polling. Script clients, constrained
    /// networks, automation that does not need to be live.
    RequestOnly,
}

impl Topology {
    pub fn as_str(&self) -> &'static str {
        match self {
            Topology::SingleDuplex => "single_duplex",
            Topology::SplitStreams => "split_streams",
            Topology::RequestOnly => "request_only",
        }
    }
}

/// What the client asks for, and what the server answers with.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Handshake {
    pub protocol_version: u32,
    pub contrib_api_version: u32,
    pub topology: Topology,
}

/// Ceilings a client has to respect, told to it once rather than discovered
/// by hitting them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Limits {
    pub max_frame_bytes: usize,
    pub max_upload_bytes: usize,
    pub replay_max_frames: usize,
    /// Requests one single-duplex connection may have unanswered at once. One more is answered
    /// with `BUSY` (-31005), not run. The split-streams topology has no such cap: each of
    /// its requests is an HTTP request of its own.
    pub max_in_flight: usize,
}

/// [`Limits::max_in_flight`].
pub const MAX_IN_FLIGHT: usize = 16;

/// The largest single RPC frame a client may send.
///
/// Published so a client knows when to stop inlining and use the bulk
/// semantic instead, and **enforced at both ingresses** — a ceiling nobody
/// checks is not a ceiling, it is a number in a handshake that the first
/// large paste disproves (concept §2.5). Anything above this is refused with the
/// limit in the message, rather than closing the connection under the
/// client with no explanation.
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// The largest file the bulk semantic accepts. Anything bigger has to be an
/// installed package, which has its own ceiling and its own method.
pub const MAX_UPLOAD_BYTES: usize = 32 * 1024 * 1024;

/// Why a handshake was refused, in words the client can show.
pub fn refuse(client: &Handshake, supported: &[Topology]) -> Option<String> {
    if client.protocol_version != PROTOCOL_VERSION {
        return Some(format!(
            "protocol version {} is not {}; the {} is out of date",
            client.protocol_version,
            PROTOCOL_VERSION,
            if client.protocol_version < PROTOCOL_VERSION {
                "client"
            } else {
                "server"
            }
        ));
    }
    if client.contrib_api_version != CONTRIB_API_VERSION {
        return Some(format!(
            "contribution API version {} is not {}; the {} is out of date",
            client.contrib_api_version,
            CONTRIB_API_VERSION,
            if client.contrib_api_version < CONTRIB_API_VERSION {
                "client"
            } else {
                "server"
            }
        ));
    }
    if !supported.contains(&client.topology) {
        return Some(format!(
            "topology `{}` is not served here; this build offers {}",
            client.topology.as_str(),
            supported
                .iter()
                .map(|t| t.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    None
}
