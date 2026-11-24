//! The hub's rows: each method it answers, with how far it is open and what answers it.
//!
//! The router decides a call by its row and hands it to that row's handler; nothing here looks at
//! a method's name to find out what to do. The engine's methods that pass through the hub are
//! rows too, in [`crate::engine_rows`].

use std::future::Future;
use std::sync::{Arc, OnceLock};

use harnix_contract::s1::{caps, RowScope};
use harnix_contract::wire::{FEEDBACK_TOPIC, INBOX};
use harnix_contract::{codes, RpcError};
use harnix_kernel::{Access, CallContext, Handler, KernelPart, Owner, Rpc};
use serde_json::Value;

use crate::Hub;

/// Where the hub's rows find the hub. The rows are installed before the hub is built — with
/// every other name, so that a module cannot take one — and the hub is put here once it is.
pub type HubCell = Arc<OnceLock<Arc<Hub>>>;

/// One row the hub owns, or answers for the engine.
pub enum HubRow {
    Method {
        name: &'static str,
        owner: Owner,
        access: Access,
        /// `None` for what nobody may call: the hub's own, refused to everyone.
        handler: Option<Arc<dyn Handler>>,
    },
    Topic { name: &'static str, access: Access },
}

/// What answers one of the hub's rows: a function of the hub, the call and its params, with the
/// space a call claims checked first where the method acts on one session.
struct Answer<F> {
    hub: HubCell,
    /// The method, for the space check's audit.
    name: &'static str,
    checked: bool,
    f: F,
}

/// What answers `name`: `f`, given the hub, the call and its params — with the space the call
/// claims checked first when the method is `checked`: one that acts on one session a device
/// names.
pub(crate) fn answer<F, Fut>(hub: &HubCell, name: &'static str, checked: bool, f: F) -> Arc<dyn Handler>
where
    F: Fn(Arc<Hub>, CallContext, Value) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Rpc<Value>> + Send + 'static,
{
    Arc::new(Answer {
        hub: hub.clone(),
        name,
        checked,
        f,
    })
}

#[async_trait::async_trait]
impl<F, Fut> Handler for Answer<F>
where
    F: Fn(Arc<Hub>, CallContext, Value) -> Fut + Send + Sync,
    Fut: Future<Output = Rpc<Value>> + Send,
{
    async fn call(&self, cx: CallContext, params: Value) -> Rpc<Value> {
        let hub = self
            .hub
            .get()
            .cloned()
            .ok_or_else(|| RpcError::new(codes::INTERNAL_ERROR, "the hub is not up yet"))?;
        if self.checked {
            hub.check_space(&cx.subject, self.name, &params)?;
        }
        (self.f)(hub, cx, params).await
    }
}

/// One of the hub's own methods, open to devices and to extensions — what an extension drives
/// its own sessions with — about no one session.
fn own<F, Fut>(hub: &HubCell, name: &'static str, f: F) -> HubRow
where
    F: Fn(Arc<Hub>, CallContext, Value) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Rpc<Value>> + Send + 'static,
{
    HubRow::Method {
        name,
        owner: Owner::Kernel(KernelPart::Hub),
        access: Access::device().with_extensions().scoped(RowScope::Open),
        handler: Some(answer(hub, name, false, f)),
    }
}

/// [`own`], about one session: the space a call claims is checked on it.
fn own_session<F, Fut>(hub: &HubCell, name: &'static str, f: F) -> HubRow
where
    F: Fn(Arc<Hub>, CallContext, Value) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Rpc<Value>> + Send + 'static,
{
    HubRow::Method {
        name,
        owner: Owner::Kernel(KernelPart::Hub),
        access: Access::device().with_extensions().scoped(RowScope::Session),
        handler: Some(answer(hub, name, true, f)),
    }
}

/// `row`, its calls kept in the session's timeline when they are let through.
fn kept(row: HubRow) -> HubRow {
    match row {
        HubRow::Method { name, owner, access, handler } => HubRow::Method { name, owner, access: access.consequential(), handler },
        other => other,
    }
}

/// [`own`], for extensions and the kernel alone: a device is refused by the row, so
/// `harnix.reachable` does not list it.
fn own_ext<F, Fut>(hub: &HubCell, name: &'static str, scope: RowScope, checked: bool, f: F) -> HubRow
where
    F: Fn(Arc<Hub>, CallContext, Value) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Rpc<Value>> + Send + 'static,
{
    HubRow::Method {
        name,
        owner: Owner::Kernel(KernelPart::Hub),
        access: Access::extensions().scoped(scope),
        handler: Some(answer(hub, name, checked, f)),
    }
}

/// [`own`], about one space.
fn own_space<F, Fut>(hub: &HubCell, name: &'static str, f: F) -> HubRow
where
    F: Fn(Arc<Hub>, CallContext, Value) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Rpc<Value>> + Send + 'static,
{
    HubRow::Method {
        name,
        owner: Owner::Kernel(KernelPart::Hub),
        access: Access::device().with_extensions().scoped(RowScope::Space),
        handler: Some(answer(hub, name, false, f)),
    }
}

/// The hub's own topics: the sessions as whole values (concept §3.2). Each with the parameters
/// it is subscribed by.
pub const HUB_TOPICS: &[(&str, &[&str])] = &[
    ("harnix.instances.sessions", &["instance"]),
    ("harnix.session.tasks", &["instance", "session_id"]),
    ("harnix.sessions.status", &[]),
    (INBOX, &[]),
];

/// How far each of the hub's topics is narrowed for a package, or a page in a frame: one
/// session's tasks are that session's; the others list sessions, and are its space's to claim.
fn topic_scope(name: &str) -> RowScope {
    match name {
        "harnix.session.tasks" => RowScope::Session,
        _ => RowScope::Space,
    }
}

impl Hub {
    /// `harnix.session.setModel`: a session's model changed from where it is shown, within its
    /// own space. Only where the product says (`[shell] model_switch`); without it the model is
    /// the settings'.
    /// A person's choice, so a device's alone: an extension changes a model with
    /// `engine.session.setModel`, holding `engine.control`.
    pub fn model_switch_row(hub: &HubCell) -> HubRow {
        let name = "harnix.session.setModel";
        HubRow::Method {
            name,
            owner: Owner::Kernel(KernelPart::Hub),
            access: Access::device().scoped(RowScope::Session),
            handler: Some(answer(hub, name, true, |h, _, p| async move { h.set_model(p).await })),
        }
    }

    /// `harnix.session.setPermissionMode`: a session's permission mode changed from where it is
    /// shown, within its own space — for the rest of a running turn too, held to its settings as a
    /// mode given at its creation is. A person's choice, so a device's alone: an extension changes
    /// it with `engine.session.setPermissionMode`, holding `engine.control`.
    fn permission_mode_row(hub: &HubCell) -> HubRow {
        let name = "harnix.session.setPermissionMode";
        HubRow::Method {
            name,
            owner: Owner::Kernel(KernelPart::Hub),
            access: Access::device().scoped(RowScope::Session),
            handler: Some(answer(hub, name, true, |h, _, p| async move { h.set_permission_mode(p).await })),
        }
    }

    /// `harnix.session.skills` and `harnix.session.hooks`: what a session sees beyond its
    /// conversation, by where each comes from. A person's to look at, so a device's alone: a
    /// package has no need of what the settings tiers configure.
    fn seen_rows(hub: &HubCell) -> Vec<HubRow> {
        let row = |name: &'static str, handler: Arc<dyn Handler>| HubRow::Method {
            name,
            owner: Owner::Kernel(KernelPart::Hub),
            access: Access::device().scoped(RowScope::Session),
            handler: Some(handler),
        };
        vec![
            row("harnix.session.skills", answer(hub, "harnix.session.skills", true, |h, _, p| async move { h.session_skills(p).await })),
            row("harnix.session.hooks", answer(hub, "harnix.session.hooks", true, |h, _, p| async move { h.session_hooks(p).await })),
        ]
    }

    /// Every row the hub answers: its own methods and topics, and the engine's that pass through
    /// it, from `engine_rows`, the table the engine's crate declares. `hub` holds the hub once it
    /// is built; until then each answers that it is not up.
    pub fn rows(hub: &HubCell, engine_rows: &'static [harnix_engine_link::PassthroughRow]) -> Vec<HubRow> {
        let mut rows = vec![
            own_space(hub, "harnix.sessions.list", |h, _, p| async move {
                if p.get("space").is_some() {
                    return h.space_sessions(&h.claimed(&p)?).await;
                }
                let instance = h.instance_of(&p)?;
                h.sessions_view(&instance).await
            }),
            own_session(hub, "harnix.session.attach", |h, cx, p| async move { h.attach(&cx, p).await }),
            own_session(hub, "harnix.session.detach", |h, cx, p| async move { h.detach(&cx, p).await }),
            own_session(hub, "harnix.session.send", |h, cx, p| async move { h.send(&cx, p).await }),
            own_session(hub, "harnix.session.queue.remove", |h, _, p| async move { h.queue_remove(p).await }),
            own_session(hub, "harnix.session.queue.edit", |h, _, p| async move { h.queue_edit(p).await }),
            own(hub, "harnix.topics.subscribe", |h, cx, p| async move { h.subscribe(&cx, p).await }),
            own(hub, "harnix.topics.unsubscribe", |h, cx, p| async move { h.unsubscribe(&cx, p).await }),
            own_session(hub, "harnix.session.tasks", |h, _, p| async move {
                let key = h.key_of(&p)?;
                h.tasks_view(&key).await
            }),
            own_session(hub, "harnix.session.rename", |h, _, p| async move { h.rename(p).await }),
            own_session(hub, "harnix.session.outline", |h, _, p| async move { h.outline(p).await }),
            own_ext(hub, "harnix.session.entries.append", RowScope::Session, true, |h, cx, p| async move {
                h.append_entry(&cx.subject, p).await
            }),
            // About one session; its `space` is where it goes, not a claim, so it is not checked
            // as one.
            HubRow::Method {
                name: "harnix.session.move",
                owner: Owner::Kernel(KernelPart::Hub),
                access: Access::extensions().scoped(RowScope::Session),
                handler: Some(answer(hub, "harnix.session.move", false, |h, cx, p| async move {
                    h.move_session(&cx, p).await
                })),
            },
            // Showing a session in another space, and taking that back: the owner's (the
            // extension that created it), so an extension's row; `to` is the space it is shown
            // in, not a claim, so it is not checked as one.
            own_ext(hub, "harnix.session.expose", RowScope::Session, false, |h, cx, p| async move { h.expose_session(&cx, p).await }),
            own_ext(hub, "harnix.session.unexpose", RowScope::Session, false, |h, cx, p| async move { h.unexpose_session(&cx, p) }),
            own_ext(hub, "harnix.session.answerer", RowScope::Open, false, |h, _, p| async move { h.answerer(&p) }),
            own(hub, "harnix.spaces.list", |h, _, _| async move { Ok(h.spaces_view()) }),
            // What waits on a person across the sessions, within the space a call claims.
            own_space(hub, INBOX, |h, _, p| async move {
                let claimed = p.get("space").and_then(Value::as_str);
                Ok(h.inbox_view(claimed).await)
            }),
            // A person's judgment of an answer, as setting a model is: a device's alone, about a
            // session it can see.
            HubRow::Method {
                name: "harnix.session.feedback",
                owner: Owner::Kernel(KernelPart::Hub),
                access: Access::device().scoped(RowScope::Session),
                handler: Some(answer(hub, "harnix.session.feedback", true, |h, cx, p| async move {
                    h.feedback(&cx.subject, p).await
                })),
            },
            // Intercepted engine methods, the hub's semantics: still the device's to ask for.
            own_session(hub, "harnix.session.interrupt", |h, _, p| async move { h.interrupt(p).await }),
            own_session(hub, "harnix.session.close", |h, _, p| async move { h.close_or_delete(p, false).await }),
            // Deleting a session cannot be undone: kept in the timeline when it is let through.
            kept(own_session(hub, "harnix.session.delete", |h, _, p| async move { h.close_or_delete(p, true).await })),
        ];
        rows.extend(
            HUB_TOPICS
                .iter()
                .map(|(name, _)| HubRow::Topic { name, access: Access::device().with_extensions().scoped(topic_scope(name)) }),
        );
        // Every piece of feedback, note and all, from every space: only for whom the product
        // granted it, and never a device's — the page has the log.
        rows.push(HubRow::Topic { name: FEEDBACK_TOPIC, access: Access::capability(caps::FEEDBACK_READ).scoped(RowScope::Open) });
        rows.extend(Self::seen_rows(hub));
        rows.push(Self::permission_mode_row(hub));
        rows.extend(crate::engine_rows::rows(hub, engine_rows));
        rows
    }
}
