//! The engine's methods that pass through the hub: one row each, from the table the engine's crate
//! hands the hub (`harnix_engine_link::PassthroughRow`), which says how far each is open and what
//! the hub does around it.
//!
//! An allow-list, not a deny-list: the engine trusts whoever reaches its dispatch, and in this
//! process that is the hub. A name that is not a row in the table is not reachable at all, and the
//! hub spells none of the names.
//!
//! The hub hands each its own row's name; the engine's link takes the `engine.` off.

use std::sync::Arc;

use harnix_contract::sync::lock;
use harnix_contract::wire::{self, AskAnswered, RespondParams};
use harnix_contract::{codes, RpcError, Subject};
use harnix_contract::s1::{caps, RowScope};
use harnix_engine_link::ops::SessionInfo;
use harnix_engine_link::{known, After, Known, PassthroughRow, RowAccess};
use harnix_kernel::{Access, CallContext, Owner, Rpc};
use serde_json::{json, Value};

use crate::rows::{answer, HubCell, HubRow};
use crate::{without_instance, Hub, SessionKey, ANSWERERS_KEPT};

/// How one engine row is passed through.
#[derive(Clone, Copy)]
struct Through {
    after: After,
    /// About one session a device names: the space a call claims is checked on it.
    checked: bool,
    /// It reaches the engine's settings or plugins.
    settings: bool,
    /// The engine takes one such request at a time for a session.
    context_request: bool,
    /// The call's `run_id` is one table for the connection: the caller's id goes in front of it.
    namespaced_run_id: bool,
}

fn engine(hub: &HubCell, name: &'static str, access: Access, through: Through) -> HubRow {
    HubRow::Method {
        name,
        owner: Owner::Engine,
        access,
        handler: Some(answer(hub, name, through.checked, move |h, cx, p| async move { h.pass_through(&cx, name, p, through).await })),
    }
}

pub(crate) fn rows(hub: &HubCell, table: &'static [PassthroughRow]) -> Vec<HubRow> {
    let mut rows = vec![
        // The engine's, with the hub's semantics around them, under the hub's own names: where a
        // new session lands and who started it; who answered a permission ask.
        HubRow::Method {
            name: "harnix.session.create",
            owner: Owner::Kernel(harnix_kernel::KernelPart::Hub),
            access: Access::device().with_extensions().scoped(RowScope::Space),
            handler: Some(answer(hub, "harnix.session.create", false, |h, cx, p| async move { h.create(&cx, p).await })),
        },
        HubRow::Method {
            name: "harnix.session.fork",
            owner: Owner::Kernel(harnix_kernel::KernelPart::Hub),
            access: Access::device().with_extensions().scoped(RowScope::Session),
            handler: Some(answer(hub, "harnix.session.fork", true, |h, cx, p| async move { h.fork(&cx.subject, p).await })),
        },
        // A session bundle installed as new sessions in the space the call claims. An extension
        // holding `engine.export` acts for a device: the bundle's path is what the extension
        // checked, not what a device said.
        HubRow::Method {
            name: "harnix.session.import",
            owner: Owner::Kernel(harnix_kernel::KernelPart::Hub),
            access: Access::capability(caps::ENGINE_EXPORT).scoped(RowScope::Space),
            handler: Some(answer(hub, "harnix.session.import", false, |h, cx, p| async move { h.import(&cx, p).await })),
        },
        // A session's own prompt text, behind its scene layer's: changed as its context is, by
        // whoever holds `engine.control`.
        HubRow::Method {
            name: "harnix.session.setPrompt",
            owner: Owner::Kernel(harnix_kernel::KernelPart::Hub),
            access: Access::capability(caps::ENGINE_CONTROL).scoped(RowScope::Session),
            handler: Some(answer(hub, "harnix.session.setPrompt", true, |h, _, p| async move { h.set_prompt(p).await })),
        },
        // Files, conversation or both back to an earlier point: a person decides it about a session
        // of the space they are in; an extension acts for one holding `engine.control`.
        HubRow::Method {
            name: "harnix.session.rewind",
            owner: Owner::Kernel(harnix_kernel::KernelPart::Hub),
            access: Access::device_or_capability(caps::ENGINE_CONTROL).scoped(RowScope::Session),
            handler: Some(answer(hub, "harnix.session.rewind", true, |h, cx, p| async move { h.rewind(&cx, p).await })),
        },
        HubRow::Method {
            name: "harnix.session.respond",
            owner: Owner::Kernel(harnix_kernel::KernelPart::Hub),
            access: Access::device().with_extensions().scoped(RowScope::Session),
            handler: Some(answer(hub, "harnix.session.respond", true, |h, cx, p| async move { h.respond(&cx.subject, p).await })),
        },
    ];
    rows.extend(table.iter().filter_map(|row| {
        let through = Through {
            after: row.after,
            checked: matches!(row.access, RowAccess::Device(RowScope::Session)),
            settings: row.settings,
            context_request: row.context_request,
            namespaced_run_id: row.namespaced_run_id,
        };
        // What the table says is worth keeping in the session's timeline when it is let through.
        let kept = |access: Access| if row.audited { access.consequential() } else { access };
        match &row.access {
            RowAccess::Device(scope) => Some(engine(hub, row.name, kept(Access::device().with_extensions().scoped(*scope)), through)),
            RowAccess::Capability(cap, scope) => Some(engine(hub, row.name, kept(Access::capability(cap.clone()).scoped(*scope)), through)),
            RowAccess::Refused { why, capability } => {
                let access = match capability {
                    Some(cap) => Access::capability(cap.clone()).refusing(why),
                    None => Access::refused(why),
                };
                Some(engine(hub, row.name, kept(access), through))
            }
            RowAccess::HubOwned(why) => Some(HubRow::Method {
                name: row.name,
                owner: Owner::Kernel(harnix_kernel::KernelPart::Hub),
                access: Access::hub_owned(why),
                handler: None,
            }),
            RowAccess::Internal => None,
        }
    }));
    rows
}

impl Hub {
    /// One engine method into the instance the call names (or the main instance), with the
    /// instance and space names taken off: the engine has no notion of either.
    async fn pass_through(self: &Arc<Self>, cx: &CallContext, method: &str, params: Value, through: Through) -> Rpc<Value> {
        crate::refuse_hub_owned_options(&params)?;
        let mut params = params;
        if through.namespaced_run_id {
            qualify_run_id(&cx.subject, &mut params);
        }
        let instance = self.instance_of(&params)?;
        let linked = self.engine(&instance)?;
        let extension = linked.is_extension();
        if extension && through.settings {
            return Err(RpcError::new(
                codes::REFUSED,
                format!("instance `{instance}` runs an extension's engine: its settings and plugins are its carrier's, and nobody's to change"),
            ));
        }
        let session = params.get("session_id").and_then(Value::as_str).map(str::to_string);
        // An instance that is some spaces' is theirs and a `cross_space` space's, whatever the row —
        // one open to any space included: before anything reaches it, or wakes it. A session
        // exposed to the claimed space is reached on its instance as from its own space: the
        // space check (before this) already held the call to what the exposure allows.
        if let Some(slot) = self.slot(&instance) {
            let (space, crosses) = self.claim_of(&params);
            let exposed = through.checked && session.as_ref().is_some_and(|sid| self.exposed_to(&(instance.clone(), sid.clone()), &space));
            if !exposed {
                crate::spaces::may_use(&slot, cx, &space, crosses)?;
            }
        }
        // A caller that claimed a space is told of that space's sessions only: the engine lists
        // every one, whoever's it is.
        let held = (through.after == After::Sessions).then(|| self.held_space(&params)).flatten();
        let layers = linked.link.scene_layers();
        let (params, layer) = match through.after {
            After::OneScene => crate::scenes::about_one(&layers, params),
            _ => (params, None),
        };
        let one = match &session {
            Some(sid) if through.context_request => Some(self.context_request(&(instance.clone(), sid.clone())).await),
            _ => None,
        };
        let answered = linked.ops().passthrough(method, without_instance(params)).await;
        drop(one);
        let mut answer = answered?;
        if extension {
            harden(&mut answer, through.after);
        }
        match (through.after, &layer) {
            (After::OneScene, Some(layer)) => answer = crate::scenes::one_described(layer, answer),
            (After::SceneList, _) => answer = crate::scenes::listed(&layers, answer),
            (After::Entries, _) => crate::record::changes::drop_rewound(&mut answer),
            (After::OneSession, _) => {
                if let Some(sid) = answer.get("session_id").and_then(Value::as_str).map(str::to_string) {
                    lock(&self.spaces).decorate(&(instance.clone(), sid), &mut answer);
                }
            }
            _ => {}
        }
        if let (Some(space), Some(Value::Array(rows))) = (held, answer.get_mut("sessions")) {
            self.home_of(&instance);
            let spaces = lock(&self.spaces);
            rows.retain(|row| {
                let sid = row.get("session_id").and_then(Value::as_str).unwrap_or_default();
                spaces.visible_in(&(instance.clone(), sid.to_string()), &space)
            });
        }
        if let (After::Sessions, Some(Value::Array(rows))) = (through.after, answer.get_mut("sessions")) {
            let spaces = lock(&self.spaces);
            for row in rows {
                if let Some(sid) = row.get("session_id").and_then(Value::as_str).map(str::to_string) {
                    spaces.decorate(&(instance.clone(), sid), row);
                }
            }
        }
        match through.after {
            After::Nothing | After::OneSession | After::Sessions | After::SceneList | After::OneScene | After::Entries => {}
            After::Goal => {
                if let (Some(goal), Some(session)) = (answer.get("goal"), session) {
                    self.goal_heard(&(instance.clone(), session), goal.clone()).await;
                }
            }
            After::Relisted => self.refresh("harnix.instances.sessions", json!({"instance": instance})),
            After::Tasks => {
                if let Some(session) = session {
                    self.refresh("harnix.session.tasks", json!({"instance": instance, "session_id": session}));
                }
            }
            After::Redrawn => match session {
                Some(session) => self.redraw_rewound(&(instance.clone(), session), None).await,
                None => self.refresh("harnix.instances.sessions", json!({"instance": instance})),
            },
        }
        Ok(answer)
    }

    /// The session's turn at the engine for a context request (a row's `context_request`), held until the
    /// guard drops. A session's lock is let go of here once nobody holds or waits for it.
    async fn context_request(&self, key: &SessionKey) -> tokio::sync::OwnedMutexGuard<()> {
        let one = {
            let mut held = lock(&self.context_requests);
            held.retain(|_, one| Arc::strong_count(one) > 1);
            held.entry(key.clone()).or_default().clone()
        };
        one.lock_owned().await
    }

    /// `harnix.session.import {path, space?, project_root?}`: the bundle at `path` becomes new
    /// sessions, the root and its sub-agents', all in the space the call claims, started by a
    /// person (not by Harnix). `project_root` is passed on only when given: left out, the engine
    /// uses the bundle's own, and a bundle whose project is not on this machine is imported with
    /// no project — what the engine cannot honestly place is not placed in a guess.
    pub(crate) async fn import(self: &Arc<Self>, cx: &CallContext, mut params: Value) -> Rpc<Value> {
        crate::refuse_hub_owned_options(&params)?;
        let path = params
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| RpcError::invalid_params("missing path"))?
            .to_string();
        let space = self.place(cx, &mut params).await?;
        let instance = self.instance_of(&params)?;
        let linked = self.engine(&instance)?;
        let name = known(self.engine_rows, Known::SessionImport);
        let mut ask = json!({"path": path});
        if let Some(root) = params.get("project_root") {
            ask["project_root"] = root.clone();
        }
        let mut warnings = Vec::new();
        let mut answer = match linked.ops().passthrough(name, ask.clone()).await {
            Err(e) if params.get("project_root").is_none() && e.code == codes::INVALID_PARAMS && e.message.contains("project_root") => {
                ask["project_root"] = Value::Null;
                warnings.push(json!("the bundle's project is not on this machine; imported with no project"));
                linked.ops().passthrough(name, ask).await?
            }
            other => other?,
        };
        let ids: Vec<String> = answer
            .get("sessions")
            .and_then(Value::as_array)
            .map(|rows| rows.iter().filter_map(|r| r.get("session_id").and_then(Value::as_str).map(str::to_string)).collect())
            .unwrap_or_default();
        if !space.is_empty() {
            for sid in &ids {
                self.bind_space(&(instance.clone(), sid.clone()), &space);
            }
        }
        if let Some(obj) = answer.as_object_mut() {
            if !warnings.is_empty() {
                let all = obj.entry("warnings").or_insert_with(|| json!([]));
                if let Some(all) = all.as_array_mut() {
                    all.extend(warnings);
                }
            }
            obj.insert("instance".into(), json!(instance));
            obj.insert("space".into(), json!(space));
        }
        self.refresh("harnix.instances.sessions", json!({"instance": instance}));
        Ok(answer)
    }

    /// `harnix.session.fork`: the new session lands in the space the call claims, or its parent's, and
    /// is the caller's.
    async fn fork(self: &Arc<Self>, subject: &Subject, params: Value) -> Rpc<Value> {
        crate::refuse_hub_owned_options(&params)?;
        let key = self.key_of(&params)?;
        let space = params
            .get("space")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| self.space_of(&key));
        let linked = self.engine(&key.0)?;
        let forked = linked.ops().fork(without_instance(params)).await?;
        let mut value = forked.value;
        if let Some(sid) = &forked.session_id {
            let new = (key.0.clone(), sid.clone());
            self.bind_space(&new, &space);
            self.note_starter(&new, subject);
            // The engine copies the session's options and prompt: its layer and its caller's
            // text are the fork's too.
            let mut spaces = lock(&self.spaces);
            spaces.copy_session(&key, &new);
            spaces.decorate(&new, &mut value);
        }
        self.refresh("harnix.instances.sessions", json!({"instance": key.0}));
        Ok(value)
    }

    /// `harnix.session.respond`: the answer is checked against the kind of ask it is for. The
    /// engine does not take who answered, so the hub keeps it for the tool's audit
    /// (`harnix.session.answerer`), tells the session's watchers the ask is answered, and — for the
    /// first answer — what the answer was.
    async fn respond(self: &Arc<Self>, subject: &Subject, mut params: Value) -> Result<Value, RpcError> {
        let given: RespondParams =
            serde_json::from_value(params.clone()).map_err(|e| RpcError::invalid_params(format!("harnix.session.respond: {e}")))?;
        let kind = given.check()?;
        let tool_use = params.as_object_mut().and_then(|o| o.remove("tool_use_id"));
        if let (Subject::Device { id }, Some(Value::String(tool_use))) = (subject, tool_use) {
            let mut kept = lock(&self.answerers);
            if kept.len() == ANSWERERS_KEPT {
                kept.pop_front();
            }
            kept.push_back(((given.session_id.clone(), tool_use), format!("device:{id}")));
        }
        let instance = self.instance_of(&params)?;
        let engine = self.engine(&instance)?;
        let key = (instance.clone(), given.session_id.clone());
        let first = crate::session::claim_ask(&self.inner, &key, &given.prompt_id).await;
        let answer = engine.ops().respond(without_instance(params)).await;
        if first {
            crate::session::release_ask(&self.inner, &key, &given.prompt_id).await;
        }
        let answer = answer?;
        if first {
            let by = match subject {
                Subject::Extension { id } => Some(id.to_string()),
                _ => None,
            };
            let told = wire::params(&AskAnswered::new(&given, kind, by));
            crate::session::tell_answered(&self.inner, &key, told, self.is_extension(&instance)).await;
        }
        self.answered(&key, |p| p.prompt_id.as_deref() == Some(given.prompt_id.as_str())).await;
        Ok(answer)
    }
}

/// `run_id` as an extension's call gives it, with the extension's id in front: the engine keeps
/// the ids of every extension's runs in one table, so what one extension names is never what
/// another cancels. A caller that is not an extension (the kernel) keeps its own.
fn qualify_run_id(subject: &Subject, params: &mut Value) {
    let Subject::Extension { id } = subject else { return };
    if let Some(run) = params.get_mut("run_id") {
        if let Some(own) = run.as_str() {
            *run = Value::String(format!("{id}.{own}"));
        }
    }
}

/// What an extension's engine said of a session, or of several, held to what a session can say.
fn harden(answer: &mut Value, after: After) {
    let one = |value: &mut Value| {
        let mut info = SessionInfo::new(value.take());
        info.harden();
        *value = info.into_value();
    };
    match after {
        After::OneSession => one(answer),
        After::Sessions => {
            if let Some(Value::Array(rows)) = answer.get_mut("sessions") {
                rows.iter_mut().for_each(one);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod run_id_tests {
    use super::*;

    /// An extension's `run_id` leaves with its id in front, so two extensions' same name are two
    /// runs; the kernel's, and a call with none, are left alone.
    #[test]
    fn an_extensions_run_id_is_its_own() {
        let ask = |subject: Subject| {
            let mut params = json!({"run_id": "r1", "argv": ["true"]});
            qualify_run_id(&subject, &mut params);
            params
        };
        let a = ask(Subject::Extension { id: harnix_contract::s1::ExtId::native("flow").unwrap() });
        let b = ask(Subject::Extension { id: harnix_contract::s1::ExtId::native("other").unwrap() });
        assert_eq!(a["run_id"], "flow.r1");
        assert_eq!(b["run_id"], "other.r1");
        assert_eq!(ask(Subject::Kernel)["run_id"], "r1");
        let mut none = json!({"argv": []});
        qualify_run_id(&Subject::Extension { id: harnix_contract::s1::ExtId::native("flow").unwrap() }, &mut none);
        assert!(none.get("run_id").is_none());
    }
}

#[cfg(test)]
mod context_request_tests {
    use super::*;
    use std::time::Duration;

    use harnix_kernel::{InstanceBook, Listed};

    use crate::{HubConfig, Spaces};

    struct Book;

    #[async_trait::async_trait]
    impl InstanceBook for Book {
        fn listed(&self, _: &str) -> Option<Listed> {
            None
        }
        fn all(&self) -> Vec<Listed> {
            Vec::new()
        }
        async fn ensure_for_space(&self, _: &str, _: &str, _: &str) -> Rpc<()> {
            Ok(())
        }
        fn flooding(&self, _: &str, _: u32) {}
    }

    /// Two context requests of one session reach the engine one after the other — the second is
    /// not refused for the first — while another session's go on beside them; a session's lock is
    /// gone from the hub once nobody holds or waits for it.
    #[tokio::test]
    async fn a_sessions_context_requests_go_one_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let spaces = Spaces::load(dir.path().join("spaces.json"), Vec::new(), Default::default()).unwrap();
        let hub = Hub::new(HubConfig { instances: Arc::new(Book), spaces, turns: Default::default(), engine_rows: &[] });
        let one: SessionKey = ("main".into(), "s1".into());
        let first = hub.context_request(&one).await;

        let other = tokio::time::timeout(Duration::from_secs(1), hub.context_request(&("main".into(), "s2".into()))).await;
        assert!(other.is_ok(), "another session's request waited for this one's");
        drop(other);

        let second = tokio::spawn({
            let (hub, one) = (hub.clone(), one.clone());
            async move {
                let _held = hub.context_request(&one).await;
            }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!second.is_finished(), "the second request went on while the first was with the engine");
        drop(first);
        tokio::time::timeout(Duration::from_secs(1), second).await.expect("the second request never went on").unwrap();

        let _third = hub.context_request(&("main".into(), "s3".into())).await;
        assert_eq!(lock(&hub.context_requests).len(), 1, "the locks nobody held were kept");
    }
}
