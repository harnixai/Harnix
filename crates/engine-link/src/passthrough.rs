//! The vocabulary of the engine's methods that pass through the hub, as data.
//!
//! The engine's own crate owns the table (`harnix_engine::PASSTHROUGH`): which of its methods are
//! reachable, how far each is open, and what the hub does around the answer. The skeleton reads it
//! and spells none of the names: the few it calls itself are asked for by [`Known`].

use harnix_contract::s1::{Capability, RowScope};

/// What the hub does once the engine has answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum After {
    Nothing,
    /// The answer carries the session's goal: what the hub tells its watchers.
    Goal,
    /// What the session list shows changed, and the engine sends no event for it.
    Relisted,
    /// The session's task list changed at once — a task stopped is `stopped` before its work has
    /// wound down, and the frame saying it is over may come seconds later: its watchers are told now.
    Tasks,
    /// What the conversation said is changed in place, and the engine sends no event for it: its
    /// watchers read it again, as after a rewind, and the session list is told.
    Redrawn,
    /// The answer is one session: held to what a session can say, from an extension's engine.
    OneSession,
    /// The answer lists sessions: each held so, from an extension's engine.
    Sessions,
    /// The answer lists the engine's scenes: the instance's scene layers are added to it.
    SceneList,
    /// The call is about one scene: a scene layer is asked of as its base, and answered as itself.
    OneScene,
    /// The answer lists the session's entries: the changes of turns a rewind took out are left out.
    Entries,
}

/// How far one engine method is open.
#[derive(Debug, Clone)]
pub enum RowAccess {
    /// Any device, the kernel and any extension, for what the row acts on.
    Device(RowScope),
    /// The kernel and an extension holding the capability, for what the row acts on.
    Capability(Capability, RowScope),
    /// Refused to devices with the reason; the kernel may call it, and an extension holding the
    /// capability beside it (`None` is the kernel alone).
    Refused { why: &'static str, capability: Option<Capability> },
    /// The hub's: refused to everyone, the kernel and every module included, and never grantable.
    HubOwned(&'static str),
    /// Not a row at all: a method the hub calls itself and no caller reaches.
    Internal,
}

/// The rows the skeleton itself calls, named without spelling the engine's names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known {
    /// The engine's scenes, to which the hub adds the instance's scene layers.
    SceneList,
    /// Whether the engine is up, and what it is.
    DaemonStatus,
    /// The commands a session offers.
    CommandsList,
    /// A session bundle installed as new sessions.
    SessionImport,
}

/// One engine method: its name as the engine link takes it, how far it is open, and what the hub
/// does around it.
#[derive(Debug, Clone)]
pub struct PassthroughRow {
    pub name: &'static str,
    pub access: RowAccess,
    pub after: After,
    /// It reaches the engine's settings or plugins: nobody reaches those on an extension's engine,
    /// since its carrier wrote them.
    pub settings: bool,
    /// The engine takes one context request at a time for a session: the hub sends these one
    /// after the other rather than let one be refused.
    pub context_request: bool,
    /// An allow of it is worth an entry in the session's timeline: it changes what this process is
    /// or what it may reach.
    pub audited: bool,
    /// The call carries a `run_id` the engine keeps in one table for the whole connection
    /// (`exec`, `plugin` and `mcp` share it): the hub writes the calling extension's id in front
    /// of it, so one extension cannot name, and cancel, another's run.
    pub namespaced_run_id: bool,
    /// What it does to a session is looking: a session exposed to another space may be reached by
    /// it for a call with a space's own eyes.
    pub reads_session: bool,
    /// The row the skeleton asks for by this name, if it does.
    pub known: Option<Known>,
}

impl PassthroughRow {
    /// A row with nothing around it: no after-effect, no flag set.
    pub const fn new(name: &'static str, access: RowAccess) -> Self {
        Self { name, access, after: After::Nothing, settings: false, context_request: false, audited: false, namespaced_run_id: false, reads_session: false, known: None }
    }

    pub const fn after(mut self, after: After) -> Self {
        self.after = after;
        self
    }

    pub const fn settings(mut self) -> Self {
        self.settings = true;
        self
    }

    pub const fn context_request(mut self) -> Self {
        self.context_request = true;
        self
    }

    pub const fn audited(mut self) -> Self {
        self.audited = true;
        self
    }

    pub const fn namespaced_run_id(mut self) -> Self {
        self.namespaced_run_id = true;
        self
    }

    pub const fn reads_session(mut self) -> Self {
        self.reads_session = true;
        self
    }

    pub const fn known(mut self, known: Known) -> Self {
        self.known = Some(known);
        self
    }
}

/// The name of the row the skeleton calls itself. A table without it is a bug in whoever wrote
/// the table, found by its own tests.
pub fn known(table: &[PassthroughRow], which: Known) -> &'static str {
    table
        .iter()
        .find(|row| row.known == Some(which))
        .map(|row| row.name)
        .unwrap_or_else(|| panic!("the engine's table has no row for {which:?}"))
}

/// The row of this name, if the table has one.
pub fn find<'a>(table: &'a [PassthroughRow], name: &str) -> Option<&'a PassthroughRow> {
    table.iter().find(|row| row.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_row_is_found_by_what_it_is_and_a_name_by_its_text() {
        let table = [
            PassthroughRow::new("a.one", RowAccess::Device(RowScope::Open)),
            PassthroughRow::new("a.two", RowAccess::Internal).known(Known::SessionImport),
        ];
        assert_eq!(known(&table, Known::SessionImport), "a.two");
        assert_eq!(find(&table, "a.one").map(|r| r.after), Some(After::Nothing));
        assert!(find(&table, "a.three").is_none());
    }
}
