//! What the link decided by itself in a turn, kept in the session's log.
//!
//! A permission the link answered for a host tool, a hook's block or note, a gate's refusal, a call
//! of a tool the host does not offer: each is a `host_decision` frame, which the hub's buffer lets
//! go once the transcript has caught up, and the turn's record (`TurnRecord.decisions`), which only
//! an observer listening then hears. So when a turn settles the hub files them as one entry
//! (`harnix.decisions` / `turn`) in the session's log, through the seam the changes use: the
//! trajectory reads them beside their calls after a refresh or a restart. Bounded as the record is
//! (512 to a turn), and with no input of any call in them.

use harnix_contract::wire::HostDecision;
use serde_json::{json, Value};

/// The namespace the entries are filed under: the hub's own.
pub(crate) const NS: &str = "harnix.decisions";
/// A turn's decisions.
pub(crate) const EVENT: &str = "turn";

/// The entry's payload for a turn whose link decided `decisions`; `None` when it decided nothing.
pub(crate) fn payload(turn_id: &str, decisions: &[HostDecision]) -> Option<Value> {
    (!decisions.is_empty()).then(|| json!({"turn_id": turn_id, "decisions": decisions}))
}
