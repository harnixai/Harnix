//! The session's record beyond the engine's transcript: what the hub writes down about a session
//! it holds, and the one view of the transcript every interface draws.
//!
//! The engine keeps the words the model read. Three things a person needs of a session are not in
//! them, and each is the hub's because it is bound to what only the hub sees in order:
//!
//! - **What a turn wrote** ([`changes`]): filed in the session's log when the turn settles, before
//!   any watcher is told it settled, and voided by a rewind that took the turn out.
//! - **Feedback on an answer** ([`feedback`]): an entry on a turn, told on its topic to whoever the
//!   product lets read it.
//! - **The outline** ([`outline`]): one row per turn, read on from where it was last read, so the
//!   turn rail and the trajectory do not re-read a whole transcript each time.
//!
//! All three go through the engine's entry seam (`EngineOps::append_entry`), which the engine
//! never parses: a log with them in it loads, forks and resumes as before, and an interface that
//! does not know them skips them. Anything else a product wants to keep about a session is an
//! extension's (`entries.append`), not the hub's.

pub(crate) mod changes;
pub(crate) mod feedback;
pub(crate) mod outline;
