//! A package's `prompt.before` (`harnix:ext@3.2.0`): the words said in a session of the package's
//! own spaces, offered to its `events` before the model sees them — to observe, or to refuse.
//!
//! Decided here, before anything crosses to its host, like the tool hook ([`crate::tools`]): a
//! session that is not in one of its spaces is not shown to it, not even that it happened. It may
//! let the words through or refuse them, with a reason the person is told; a note it adds is not
//! read, and there is no way to change the words (observe and veto only, like every hook a
//! package has). A package that fails lets the words through: its fault is not the person's. A
//! package that is to decide and cannot be reached ([`ControlSource::for_hook`] says `Err`) gets
//! the words refused, as a tool call is.
//!
//! It is an engine contribution of the `main` instance (a prompt gate), so it sees the sessions
//! of that engine; a package on an engine of its own (mode 3) has none.

use std::sync::Arc;

use harnix_ext::engine::{Delivery, PromptDecision, PromptFacts, PromptGate};
use harnix_pkg::manifest::Manifest;
use harnix_pkg_port::{CallMeta, HookCall, HookReply};
use serde_json::json;

use crate::provider::ControlSource;

/// The event's name, as the package's `events` export is told it.
pub use harnix_pkg::manifest::PROMPT_EVENT as EVENT;

/// The spaces a package asked to be offered the words of (`[events] on`), as `(space, instance)`:
/// its `[[space]]`s, or its own id when it declares none (a package claims its own space whether
/// or not it declared one); empty when it did not ask.
pub fn prompt_spaces(manifest: &Manifest) -> Vec<(String, String)> {
    if manifest.component.is_none() || !manifest.events.wants_prompt() {
        return Vec::new();
    }
    let main = harnix_ext::MAIN_INSTANCE;
    if manifest.spaces.is_empty() {
        return vec![(manifest.package.id.clone(), main.to_string())];
    }
    manifest
        .spaces
        .iter()
        .map(|s| (s.id.clone(), s.instance.clone().unwrap_or_else(|| main.to_string())))
        .collect()
}

/// The running packages' `prompt.before`, as a gate on the `main` instance's sessions.
pub struct PackageGate<C: ControlSource> {
    source: Arc<C>,
}

impl<C: ControlSource> PackageGate<C> {
    pub fn new(source: Arc<C>) -> Self {
        Self { source }
    }
}

#[async_trait::async_trait]
impl<C: ControlSource> PromptGate for PackageGate<C> {
    async fn inspect(&self, message: &PromptFacts) -> PromptDecision {
        for package in self.source.roster().loaded() {
            if package.prompt_spaces.is_empty() || !self.source.in_spaces(&package.prompt_spaces, message.session_id()).await {
                continue;
            }
            let _held = self.source.hold(&package.id);
            let control = match self.source.for_hook(&package.id).await {
                Ok(Some(control)) => control,
                Ok(None) => continue,
                Err(why) => {
                    tracing::warn!(package = %package.id, %why, "words refused: the package that decides on them is not up");
                    return PromptDecision::Block(format!(
                        "refused: the package `{}`, which decides on what is said here, is not up ({why})",
                        package.id
                    ));
                }
            };
            let delivery = match message.delivery() {
                Delivery::Steer => "steer",
                _ => "turn",
            };
            let hook = HookCall {
                package: package.id.clone(),
                event: EVENT.into(),
                payload: json!({
                    "session_id": message.session_id(),
                    "turn_id": message.turn_id(),
                    "content": message.content(),
                    "delivery": delivery,
                }),
                call_id: uuid::Uuid::new_v4().simple().to_string(),
            };
            match control.hook(CallMeta::default(), hook).await.unwrap_or_else(|e| HookReply::Failed(e.message)) {
                HookReply::Block(reason) => {
                    tracing::info!(package = %package.id, %reason, "a package refused what was said in its space");
                    return PromptDecision::Block(format!("refused by the package `{}`: {reason}", package.id));
                }
                HookReply::Failed(failure) => {
                    tracing::warn!(package = %package.id, %failure, "a package's prompt hook failed; the words go on");
                }
                HookReply::AddContext(_) => {
                    tracing::debug!(package = %package.id, "a note on what was said; not read: `prompt.before` observes and refuses only");
                }
                HookReply::Proceed => {}
            }
        }
        PromptDecision::Proceed
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;

    use harnix_pkg::manifest::Interface;
    use harnix_pkg::signature::Trust;
    use harnix_pkg_port::{
        Control, MethodCall, Place, Placement, RpcError, SessionTurn, Start, Started, Stop, ToolCall, ToolReply, TopicValue,
        TurnChain, Unplace,
    };
    use serde_json::Value;

    use super::*;
    use crate::registry::{Loaded, Roster, DEFAULT_TIMEOUT};
    use crate::tools::EventScope;

    /// A host that remembers each hook it was sent and answers by a fixed rule: refuse words
    /// that say `forbidden`, add a note to words that say `note`, fail for `fail`.
    #[derive(Default)]
    struct Words(Mutex<Vec<(String, Value)>>);

    fn unused<T>() -> Result<T, RpcError> {
        Err(RpcError::new(harnix_ext::codes::INTERNAL_ERROR, "not in this test"))
    }

    #[async_trait::async_trait]
    impl Control for Words {
        async fn place(&self, _: CallMeta, _: Place) -> Result<Placement, RpcError> {
            unused()
        }
        async fn unplace(&self, _: CallMeta, _: Unplace) -> Result<Value, RpcError> {
            unused()
        }
        async fn start(&self, _: CallMeta, _: Start) -> Result<Started, RpcError> {
            unused()
        }
        async fn stop(&self, _: CallMeta, _: Stop) -> Result<(), RpcError> {
            unused()
        }
        async fn forget(&self, _: CallMeta, _: String) -> Result<(), RpcError> {
            unused()
        }
        async fn status(&self, _: CallMeta, _: String) -> Result<Value, RpcError> {
            unused()
        }
        async fn call_method(&self, _: CallMeta, _: MethodCall) -> Result<Value, RpcError> {
            unused()
        }
        async fn deliver(&self, _: CallMeta, _: TopicValue) -> Result<(), RpcError> {
            unused()
        }
        async fn call_tool(&self, _: CallMeta, _: ToolCall) -> Result<ToolReply, RpcError> {
            unused()
        }
        async fn hook(&self, _: CallMeta, call: HookCall) -> Result<HookReply, RpcError> {
            let content = call.payload["content"].as_str().unwrap_or_default().to_string();
            self.0.lock().unwrap().push((call.event.clone(), call.payload));
            Ok(match content.as_str() {
                "forbidden" => HookReply::Block("not here".into()),
                "note" => HookReply::AddContext("rewritten".into()),
                "fail" => HookReply::Failed("trapped".into()),
                _ => HookReply::Proceed,
            })
        }
        async fn cancel(&self, _: CallMeta, _: String) -> Result<(), RpcError> {
            Ok(())
        }
        async fn shutdown(&self, _: CallMeta, _: String) -> Result<(), RpcError> {
            Ok(())
        }
        fn turn_started(&self, _: TurnChain) {}
        fn turn_settled(&self, _: SessionTurn) {}
    }

    struct Source {
        roster: Roster,
        control: Arc<Words>,
        /// The sessions of the package's space.
        mine: Vec<&'static str>,
        hook: Result<bool, String>,
    }

    #[async_trait::async_trait]
    impl ControlSource for Source {
        fn roster(&self) -> &Roster {
            &self.roster
        }
        async fn for_call(&self, _: &str) -> Option<Arc<dyn Control>> {
            None
        }
        async fn for_hook(&self, _: &str) -> Result<Option<Arc<dyn Control>>, String> {
            self.hook.clone().map(|up| up.then(|| self.control.clone() as Arc<dyn Control>))
        }
        fn gives_project(&self) -> bool {
            false
        }
        async fn in_spaces(&self, spaces: &[(String, String)], session: &str) -> bool {
            assert_eq!(spaces, [("acme.a".to_string(), "main".to_string())]);
            self.mine.contains(&session)
        }
    }

    fn loaded(spaces: Vec<(String, String)>) -> Arc<Loaded> {
        Arc::new(Loaded {
            id: "acme.a".into(),
            version: "1.0.0".into(),
            title: None,
            root: PathBuf::new(),
            component: true,
            events: EventScope::Own,
            tools: Vec::new(),
            ui: Vec::new(),
            interface: Interface::default(),
            surfaces: Vec::new(),
            trust: Trust::parse("unsigned"),
            backend_spaces: Vec::new(),
            inline: Value::Null,
            prompt_spaces: spaces,
            timeout: DEFAULT_TIMEOUT,
        })
    }

    fn gate(asked: bool, hook: Result<bool, String>) -> (PackageGate<Source>, Arc<Words>) {
        let control = Arc::new(Words::default());
        let spaces = if asked { vec![("acme.a".to_string(), "main".to_string())] } else { Vec::new() };
        let source = Source { roster: Roster::default(), control: control.clone(), mine: vec!["mine"], hook };
        source.roster.insert(loaded(spaces));
        (PackageGate::new(Arc::new(source)), control)
    }

    fn said(session: &str, content: &str) -> PromptFacts {
        PromptFacts::new(session, "t1", content, Delivery::Turn)
    }

    #[tokio::test]
    async fn words_in_its_own_space_are_offered_and_it_may_refuse_them() {
        let (gate, host) = gate(true, Ok(true));
        assert_eq!(gate.inspect(&said("mine", "hello")).await, PromptDecision::Proceed);
        let PromptDecision::Block(why) = gate.inspect(&said("mine", "forbidden")).await else { panic!("words went by") };
        assert!(why.contains("acme.a") && why.contains("not here"), "{why}");
        let heard = host.0.lock().unwrap();
        assert_eq!(heard.len(), 2);
        assert_eq!(heard[0].0, "prompt.before");
        assert_eq!(heard[0].1, json!({"session_id": "mine", "turn_id": "t1", "content": "hello", "delivery": "turn"}));
    }

    #[tokio::test]
    async fn words_in_another_session_or_to_a_package_that_did_not_ask_are_not_sent() {
        let (gate, host) = gate(true, Ok(true));
        assert_eq!(gate.inspect(&said("theirs", "forbidden")).await, PromptDecision::Proceed);
        assert!(host.0.lock().unwrap().is_empty(), "words of a session that is not its own left the product");
        let (gate, host) = gate_unasked();
        assert_eq!(gate.inspect(&said("mine", "forbidden")).await, PromptDecision::Proceed);
        assert!(host.0.lock().unwrap().is_empty(), "words went to a package that never asked");
    }

    fn gate_unasked() -> (PackageGate<Source>, Arc<Words>) {
        gate(false, Ok(true))
    }

    #[tokio::test]
    async fn a_note_or_a_failure_lets_the_words_through_and_a_package_that_is_down_refuses_them() {
        let (gate, _) = gate(true, Ok(true));
        assert_eq!(gate.inspect(&said("mine", "note")).await, PromptDecision::Proceed, "a note is not read");
        assert_eq!(gate.inspect(&said("mine", "fail")).await, PromptDecision::Proceed, "its fault is not the person's");
        let (stopped, host) = self::gate(true, Ok(false));
        assert_eq!(stopped.inspect(&said("mine", "hi")).await, PromptDecision::Proceed);
        assert!(host.0.lock().unwrap().is_empty());
        let (down, _) = self::gate(true, Err("its process is not up".into()));
        let PromptDecision::Block(why) = down.inspect(&said("mine", "hi")).await else { panic!("words went by unasked") };
        assert!(why.contains("acme.a") && why.contains("not up"), "{why}");
    }

    #[test]
    fn the_spaces_are_its_declared_ones_or_its_own_id_and_none_unless_asked() {
        let text = |extra: &str| {
            Manifest::parse(&format!(
                "[extension]\nid = \"acme.a\"\nversion = \"1.0.0\"\nharnix_api = 3\npublisher = \"acme\"\n\n\
                 [[component]]\nname = \"tools\"\nworld = \"harnix:ext/tools-ext@3.0.0\"\n{extra}"
            ))
            .unwrap()
        };
        assert!(prompt_spaces(&text("")).is_empty());
        let asked = "\n[events]\non = [\"prompt.before\"]\n";
        assert_eq!(prompt_spaces(&text(asked)), [("acme.a".to_string(), "main".to_string())]);
    }
}
