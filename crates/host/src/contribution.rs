//! What the host does with engine contributions, which an extension never needs to: gather
//! several into one, and switch one off with the extension that gave it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use harnix_engine_api::{
    EngineContribution, Permission, PromptDecision, PromptFacts, PromptGate, Tool, ToolCx, ToolError, ToolHook,
    ToolOutput, ToolProvider, ToolSpec, ToolsChanged,
};
use serde_json::Value;
use tracing::Instrument as _;

/// `from`'s, after what `into` has.
pub(crate) fn merge(into: &mut EngineContribution, from: &EngineContribution) {
    for layer in from.scenes() {
        into.scene(layer.clone());
    }
    for provider in from.providers() {
        into.provider(provider.clone());
    }
    for gate in from.prompt_gates() {
        into.prompt_gate(gate.clone());
    }
    for package in from.agent_packages() {
        into.agent_package(package.clone());
    }
}

/// The same contribution of the extension `ext`, with its providers, gates and hooks doing nothing
/// while `enabled` is false: an extension that fails after its instance was built cannot take its
/// scenes back out of the engine, but it stops reaching sessions built after. Every prompt block
/// of its scene layers says it comes from `harnix:<ext>`, whatever the extension wrote: who gave
/// a block is the host's to say. Each call of one of its tools runs in the extension's span
/// ([`tool_span`]), so what the tool logs is the extension's, keyed by the session, turn and tool
/// use that made the call.
pub(crate) fn gated(c: &EngineContribution, ext: &str, enabled: Arc<AtomicBool>, changed: ToolsChanged) -> EngineContribution {
    let mut out = EngineContribution::new();
    let source = format!("harnix:{ext}");
    for layer in c.scenes() {
        out.scene(layer.clone().prompts_from(&source));
    }
    for inner in c.providers() {
        out.provider(Arc::new(Gated {
            inner: inner.clone(),
            ext: ext.into(),
            enabled: enabled.clone(),
            changed: changed.clone(),
        }));
    }
    for inner in c.prompt_gates() {
        out.prompt_gate(Arc::new(Gated {
            inner: inner.clone(),
            ext: ext.into(),
            enabled: enabled.clone(),
            changed: changed.clone(),
        }));
    }
    // Loaded at the engine's start, like a scene: an extension that fails afterwards cannot take
    // it back out until the next start.
    for package in c.agent_packages() {
        out.agent_package(package.clone());
    }
    out
}

/// The ids of a contribution's scenes, as declared (`{base}` unreplaced).
pub(crate) fn scene_ids(c: &EngineContribution) -> Vec<String> {
    c.scenes().iter().map(|s| s.id().to_string()).collect()
}

struct Gated<T: ?Sized> {
    inner: Arc<T>,
    /// The extension that gave it.
    ext: Arc<str>,
    enabled: Arc<AtomicBool>,
    /// Fired when the extension is switched off: what it gave is gone from the next registration.
    changed: ToolsChanged,
}

impl<T: ?Sized> Gated<T> {
    fn on(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }
}

impl ToolProvider for Gated<dyn ToolProvider> {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        if !self.on() {
            return Vec::new();
        }
        let spanned = |inner| Arc::new(Spanned { ext: self.ext.clone(), inner }) as Arc<dyn Tool>;
        self.inner.tools().into_iter().map(spanned).collect()
    }

    fn hooks(&self) -> Vec<Arc<dyn ToolHook>> {
        if self.on() { self.inner.hooks() } else { Vec::new() }
    }

    fn changes(&self) -> Vec<ToolsChanged> {
        let mut all = self.inner.changes();
        all.push(self.changed.clone());
        all
    }
}

#[async_trait::async_trait]
impl PromptGate for Gated<dyn PromptGate> {
    async fn inspect(&self, message: &PromptFacts) -> PromptDecision {
        if self.on() { self.inner.inspect(message).await } else { PromptDecision::Proceed }
    }
}

/// One of an extension's tools, each call run in [`tool_span`] and for its turn
/// (`harnix_kernel::in_turn`): a call the tool starts as the extension is made for that turn.
struct Spanned {
    ext: Arc<str>,
    inner: Arc<dyn Tool>,
}

#[async_trait::async_trait]
impl Tool for Spanned {
    fn spec(&self) -> &ToolSpec {
        self.inner.spec()
    }

    fn permission(&self, input: &Value) -> Permission {
        self.inner.permission(input)
    }

    async fn call(&self, cx: ToolCx, input: Value) -> Result<ToolOutput, ToolError> {
        let span = tool_span(&self.ext, &cx);
        let turn = cx.turn();
        harnix_kernel::in_turn(turn, self.inner.call(cx, input)).instrument(span).await
    }
}

/// The extension's span (`harnix_kernel::EXTENSION_SPAN`) around one call of its tool, with the
/// call's keys: the root session (`session`), its turn (`turn`, when the engine said) and the
/// model's tool use (`tool_use`).
pub(crate) fn tool_span(ext: &str, cx: &ToolCx) -> tracing::Span {
    tracing::info_span!(
        harnix_kernel::EXTENSION_SPAN,
        extension = ext,
        session = cx.root_session_id(),
        turn = cx.turn_id(),
        tool_use = cx.tool_use_id(),
    )
}

#[cfg(test)]
mod tests {
    use harnix_engine_api::{Delivery, HookDecision, PromptText, SceneBase, SceneLayer, ToolCallFacts};

    use super::*;

    struct One;

    impl ToolProvider for One {
        fn name(&self) -> &str {
            "one"
        }
        fn tools(&self) -> Vec<Arc<dyn Tool>> {
            vec![]
        }
        fn hooks(&self) -> Vec<Arc<dyn ToolHook>> {
            vec![Arc::new(Never)]
        }
    }

    struct Never;

    #[async_trait::async_trait]
    impl ToolHook for Never {
        async fn before(&self, _: &ToolCallFacts) -> HookDecision {
            HookDecision::Block("never".into())
        }
    }

    struct Refuse;

    #[async_trait::async_trait]
    impl PromptGate for Refuse {
        async fn inspect(&self, _: &PromptFacts) -> PromptDecision {
            PromptDecision::Block("no".into())
        }
    }

    #[tokio::test]
    async fn a_gated_contribution_does_nothing_while_it_is_off() {
        let mut c = EngineContribution::new();
        c.provider(Arc::new(One)).prompt_gate(Arc::new(Refuse));
        let enabled = Arc::new(AtomicBool::new(true));
        let changed = ToolsChanged::new();
        let mut heard = changed.watch();
        let c = gated(&c, "one", enabled.clone(), changed.clone());
        let message = PromptFacts::new("s", "t", "hi", Delivery::Turn);
        assert_eq!(c.providers()[0].hooks().len(), 1);
        assert_eq!(c.prompt_gates()[0].inspect(&message).await, PromptDecision::Block("no".into()));
        enabled.store(false, Ordering::Release);
        assert!(c.providers()[0].hooks().is_empty());
        changed.notify();
        assert!(c.providers()[0].changes().len() == 1);
        assert!(heard.changed().await);
        assert_eq!(c.prompt_gates()[0].inspect(&message).await, PromptDecision::Proceed);
        assert_eq!(c.providers()[0].name(), "one");
    }

    /// Each of an extension's prompt blocks says the extension gave it, over what the extension said.
    #[test]
    fn a_layers_prompt_blocks_are_stamped_with_their_extension() {
        let mut c = EngineContribution::new();
        c.scene(
            SceneLayer::new("a", SceneBase::builtin("harnix"))
                .prompt(PromptText::plain("one"))
                .prompt(PromptText::plain("two").with_source("someone-else")),
        );
        let c = gated(&c, "acme", Arc::new(AtomicBool::new(true)), ToolsChanged::new());
        let sources: Vec<Option<&str>> = c.scenes()[0].parts().prompts.iter().map(PromptText::source).collect();
        assert_eq!(sources, [Some("harnix:acme"), Some("harnix:acme")]);
    }

    struct Echo(ToolSpec);

    #[async_trait::async_trait]
    impl Tool for Echo {
        fn spec(&self) -> &ToolSpec {
            &self.0
        }
        async fn call(&self, _: ToolCx, _: Value) -> Result<ToolOutput, ToolError> {
            tracing::info!("echoing");
            let turn = harnix_kernel::current_turn().map(|t| format!("{}/{}/{}", t.instance, t.session_id, t.turn_id));
            Ok(ToolOutput::text(turn.unwrap_or_default()))
        }
    }

    struct Tools;

    impl ToolProvider for Tools {
        fn name(&self) -> &str {
            "tools"
        }
        fn tools(&self) -> Vec<Arc<dyn Tool>> {
            vec![Arc::new(Echo(ToolSpec::new("echo", "echoes", serde_json::json!({"type": "object"}))))]
        }
        fn hooks(&self) -> Vec<Arc<dyn ToolHook>> {
            vec![]
        }
    }

    /// The spans opened, each by its name and fields, and the span each event was logged in.
    type Spans = Vec<(String, Vec<(String, String)>)>;
    #[derive(Clone, Default)]
    struct Seen(Arc<std::sync::Mutex<(Spans, Vec<Option<u64>>)>>);

    struct Put<'a>(&'a mut Vec<(String, String)>);

    impl tracing::field::Visit for Put<'_> {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.0.push((field.name().to_string(), format!("{value:?}")));
        }
        fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
            self.0.push((field.name().to_string(), value.to_string()));
        }
    }

    thread_local! {
        static IN: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    impl tracing::Subscriber for Seen {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            let mut fields = Vec::new();
            span.record(&mut Put(&mut fields));
            let mut seen = self.0.lock().unwrap();
            seen.0.push((span.metadata().name().to_string(), fields));
            tracing::span::Id::from_u64(seen.0.len() as u64)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, _: &tracing::Event<'_>) {
            let inside = IN.with(|i| i.borrow().last().copied());
            self.0.lock().unwrap().1.push(inside);
        }
        fn enter(&self, span: &tracing::span::Id) {
            IN.with(|i| i.borrow_mut().push(span.into_u64()));
        }
        fn exit(&self, _: &tracing::span::Id) {
            IN.with(|i| i.borrow_mut().pop());
        }
    }

    /// A call of an extension's tool runs in the extension's span, keyed by the call.
    #[tokio::test]
    async fn a_tool_runs_in_its_extensions_span_with_the_calls_keys() {
        let mut c = EngineContribution::new();
        c.provider(Arc::new(Tools));
        let c = gated(&c, "acme", Arc::new(AtomicBool::new(true)), ToolsChanged::new());
        let tool = c.providers()[0].tools().remove(0);
        assert_eq!(tool.spec().name(), "echo");
        let seen = Seen::default();
        let _default = tracing::subscriber::set_default(seen.clone());
        let cx = ToolCx::new("delegate", "u1").with_instance("main").with_root("root").with_turn("t1");
        let out = tool.call(cx, Value::Null).await.unwrap();
        assert_eq!(out, ToolOutput::text("main/root/t1"), "a call it starts is for the root session's turn");
        let (spans, events) = seen.0.lock().unwrap().clone();
        let fields = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
        assert_eq!(
            spans,
            [(
                harnix_kernel::EXTENSION_SPAN.to_string(),
                fields(&[("extension", "acme"), ("session", "root"), ("turn", "t1"), ("tool_use", "u1")])
            )]
        );
        assert_eq!(events, [Some(1)], "the tool's line is logged inside it");
        // A call the engine named no turn for leaves `turn` out.
        let seen = Seen::default();
        let _default = tracing::subscriber::set_default(seen.clone());
        let out = tool.call(ToolCx::new("s", "u2"), Value::Null).await.unwrap();
        assert_eq!(out, ToolOutput::text(""), "and for none when the engine named none");
        let spans = seen.0.lock().unwrap().0.clone();
        assert_eq!(spans[0].1, fields(&[("extension", "acme"), ("session", "s"), ("tool_use", "u2")]));
    }

    #[test]
    fn contributions_add_up_in_order() {
        let mut a = EngineContribution::new();
        a.scene(SceneLayer::new("a", SceneBase::builtin("harnix")));
        let mut b = EngineContribution::new();
        b.scene(SceneLayer::new("b-{base}", SceneBase::named("a"))).provider(Arc::new(One));
        merge(&mut a, &b);
        assert_eq!(scene_ids(&a), ["a", "b-{base}"]);
        assert_eq!(a.providers().len(), 1);
    }
}
