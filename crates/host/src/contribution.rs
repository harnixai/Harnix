//! What the host does with engine contributions, which an extension never needs to: gather
//! several into one, and switch one off with the extension that gave it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use harnix_engine_api::{
    EngineContribution, PromptDecision, PromptFacts, PromptGate, Tool, ToolHook, ToolProvider, ToolsChanged,
};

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
/// a block is the host's to say.
pub(crate) fn gated(c: &EngineContribution, ext: &str, enabled: Arc<AtomicBool>, changed: ToolsChanged) -> EngineContribution {
    let mut out = EngineContribution::new();
    let source = format!("harnix:{ext}");
    for layer in c.scenes() {
        out.scene(layer.clone().prompts_from(&source));
    }
    for inner in c.providers() {
        out.provider(Arc::new(Gated { inner: inner.clone(), enabled: enabled.clone(), changed: changed.clone() }));
    }
    for inner in c.prompt_gates() {
        out.prompt_gate(Arc::new(Gated { inner: inner.clone(), enabled: enabled.clone(), changed: changed.clone() }));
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
        if self.on() { self.inner.tools() } else { Vec::new() }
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
