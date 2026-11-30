//! An instance's scene layers, expanded: what the hub sets a session up from.
//!
//! The engine serves only its own scenes. A layer (`harnix_engine_api::SceneLayer`) is not built
//! into it: the hub expands the one a session is created in ([`SceneLayers`]) into the engine's
//! scene it runs on and what the session is created with ([`ExpandedScene`]), and the session's
//! own tools are answered on the link that created it. An id, a name or a description may say
//! `{base}`, which is replaced by the base's own: `flow-{base}`, `"{base} (flow)"`.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use harnix_engine_api::{BaseKind, BuiltinArgs, Interaction, PromptText, SceneLayer, Tool};

/// The most tools one session may declare of its own, and one connection may declare: the
/// engine's (`MAX_DECLARED` in `agix/crates/runtime/src/host_tools.rs`).
pub const MAX_TOOLS: usize = 64;

/// One scene layer as a session is set up from it: the engine's own scene it runs on, and what it
/// adds — each part merged over the layers below it.
#[non_exhaustive]
#[derive(Clone)]
pub struct ExpandedScene {
    /// The id it is served as.
    pub id: String,
    /// The engine's own scene it runs on.
    pub base: String,
    /// May still say `{base}` when the base is the engine's own: the engine's name fills it.
    pub name: Option<String>,
    pub description: Option<String>,
    /// Base-most first.
    pub prompts: Vec<PromptText>,
    /// Base-most first.
    pub tools: Vec<Arc<dyn Tool>>,
    pub attended: Option<bool>,
    pub requires_project: Option<bool>,
    pub auto_name: Option<bool>,
}

impl ExpandedScene {
    /// The text of what it adds at the end of the system prompt, its blocks one after another, a
    /// blank line between; `None` when it adds nothing.
    pub fn prompt_append(&self) -> Option<String> {
        let blocks: Vec<&str> = self.prompt_blocks().map(PromptText::text).collect();
        (!blocks.is_empty()).then(|| blocks.join("\n\n"))
    }

    /// The blocks it adds at the end of the system prompt, in the order sent, each with the source
    /// it was given: the base-most layer's first. A blank block is not sent and is not here.
    pub fn prompt_blocks(&self) -> impl Iterator<Item = &PromptText> {
        self.prompts.iter().filter(|p| !p.text().trim().is_empty())
    }
}

/// One block the engine is sent to add at the end of a session's system prompt
/// (`prompt.append` as `[{name, text}]`); the engine shows it as `host.<name>`, its origin
/// `{"host": "<name>"}`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AppendBlock {
    pub name: String,
    pub text: String,
}

/// The name the caller's own text is sent by.
const SESSION_BLOCK: &str = "session";

/// The name a layer's block that nobody said the source of is sent by.
const UNNAMED_BLOCK: &str = "scene";

/// What a session adds at the end of its system prompt, as the engine is sent it: `layer`'s
/// blocks, base-most first, then the caller's own text (`own`, named [`SESSION_BLOCK`]). Each is
/// named by its source, a character the engine does not take in a name read as `_`; a name
/// already given gets `.2`, `.3`, … — no extension id has a segment starting with a digit, so a
/// reader can take the suffix off. A blank text is not sent.
pub fn append_blocks(layer: Option<&ExpandedScene>, own: Option<&str>) -> Vec<AppendBlock> {
    let layered = layer.into_iter().flat_map(|l| l.prompt_blocks()).map(|b| (b.source().unwrap_or(UNNAMED_BLOCK), b.text()));
    let own = own.filter(|t| !t.trim().is_empty()).map(|t| (SESSION_BLOCK, t));
    let mut taken = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (source, text) in layered.chain(own) {
        let base: String = source.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-') { c } else { '_' }).collect();
        // The engine's own names for the one-string forms are not a block's.
        let base = match base.as_str() {
            "" => UNNAMED_BLOCK.to_string(),
            "prompt_append" | "prompt_override" => format!("{UNNAMED_BLOCK}:{base}"),
            _ => base,
        };
        let name = (1..).map(|n| if n == 1 { base.clone() } else { format!("{base}.{n}") }).find(|n| !taken.contains(n)).expect("an unused name");
        taken.insert(name.clone());
        out.push(AppendBlock { name, text: text.to_string() });
    }
    out
}

impl std::fmt::Debug for ExpandedScene {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExpandedScene")
            .field("id", &self.id)
            .field("base", &self.base)
            .field("tools", &self.tools.iter().map(|t| t.spec().name().to_string()).collect::<Vec<_>>())
            .field("attended", &self.attended)
            .field("requires_project", &self.requires_project)
            .field("auto_name", &self.auto_name)
            .finish_non_exhaustive()
    }
}

/// An instance's scene layers, each expanded, and their tools by name.
#[derive(Clone, Default)]
pub struct SceneLayers(Arc<Inner>);

#[derive(Default)]
struct Inner {
    by_id: BTreeMap<String, ExpandedScene>,
    tools: BTreeMap<String, Arc<dyn Tool>>,
}

impl SceneLayers {
    /// `layers` expanded in the order given: a layer may build on one before it. Refused when a
    /// tool's name is not one the engine takes for a session's own, when one layer has more than
    /// 64 tools or two by one name, when two layers have different tools by one name, or when one
    /// tool is in an unattended layer and an attended one. A second layer served as one id
    /// replaces the first.
    pub fn new(layers: &[SceneLayer]) -> Result<Self, String> {
        let mut by_id: BTreeMap<String, ExpandedScene> = BTreeMap::new();
        for layer in layers {
            let expanded = expand(layer, &by_id)?;
            if by_id.contains_key(&expanded.id) {
                tracing::warn!(scene = %expanded.id, "a second scene layer served as this id replaces the first");
            }
            by_id.insert(expanded.id.clone(), expanded);
        }
        let mut tools: BTreeMap<String, Arc<dyn Tool>> = BTreeMap::new();
        let mut unattended: HashMap<String, bool> = HashMap::new();
        for scene in by_id.values() {
            for tool in &scene.tools {
                let name = tool.spec().name();
                match tools.get(name) {
                    Some(had) if !same(had, tool) => {
                        return Err(format!(
                            "two scene layers have different tools named `{name}`: a tool by one name is one object, shared by every layer that has it"
                        ))
                    }
                    Some(_) => {}
                    None => {
                        tools.insert(name.to_string(), tool.clone());
                    }
                }
                let here = scene.attended == Some(false);
                if *unattended.entry(name.to_string()).or_insert(here) != here {
                    return Err(format!("the tool `{name}` is in an unattended scene layer and in an attended one"));
                }
            }
        }
        Ok(Self(Arc::new(Inner { by_id, tools })))
    }

    pub fn get(&self, id: &str) -> Option<&ExpandedScene> {
        self.0.by_id.get(id)
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.0.by_id.keys().map(String::as_str)
    }

    /// The layers' tool by this name.
    pub fn tool(&self, name: &str) -> Option<&Arc<dyn Tool>> {
        self.0.tools.get(name)
    }

    pub fn is_empty(&self) -> bool {
        self.0.by_id.is_empty()
    }
}

impl std::fmt::Debug for SceneLayers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.ids()).finish()
    }
}

fn same(a: &Arc<dyn Tool>, b: &Arc<dyn Tool>) -> bool {
    std::ptr::eq(Arc::as_ptr(a) as *const (), Arc::as_ptr(b) as *const ())
}

/// `layer` over its base: a layer expanded before it, or the engine's own scene.
fn expand(layer: &SceneLayer, before: &BTreeMap<String, ExpandedScene>) -> Result<ExpandedScene, String> {
    let p = layer.parts();
    let (below, base_id) = match layer.base().kind() {
        BaseKind::Builtin { id, args } => (builtin(id, args), id),
        BaseKind::Named(id) => match before.get(id) {
            Some(below) => (below.clone(), id),
            None => (builtin(id, &BuiltinArgs::default()), id),
        },
        _ => return Err(format!("the scene `{}` has a base of a kind this process cannot expand", layer.id())),
    };
    let layered = below.id != below.base;
    let fill = |text: &str, theirs: &Option<String>| -> String {
        match (layered, theirs) {
            (true, Some(theirs)) => text.replace("{base}", theirs),
            (true, None) => text.replace("{base}", base_id),
            // The engine's own: its name is the engine's to say.
            (false, _) => text.to_string(),
        }
    };
    let id = layer.id().replace("{base}", base_id);
    let mut prompts = below.prompts.clone();
    prompts.extend(p.prompts.iter().cloned());
    let mut tools = below.tools.clone();
    for tool in p.tools {
        let name = tool.spec().name();
        if !engine_tool_name(name, false) {
            return Err(format!(
                "the scene `{id}` has a tool named `{name}`: a scene's tool is named ^[A-Za-z][A-Za-z0-9_-]{{0,63}}$, and not ext__… or mcp__…"
            ));
        }
        if tools.iter().any(|t| t.spec().name() == name) {
            return Err(format!("the scene `{id}` has two tools named `{name}`"));
        }
        tools.push(tool.clone());
    }
    if tools.len() > MAX_TOOLS {
        return Err(format!("the scene `{id}` has {} tools of its own; a session has at most {MAX_TOOLS}", tools.len()));
    }
    Ok(ExpandedScene {
        name: p.name.map(|n| fill(n, &below.name)).or(below.name.clone()),
        description: p.description.map(|d| fill(d, &below.description)).or(below.description.clone()),
        id,
        base: below.base,
        prompts,
        tools,
        attended: p.interactive.or(below.attended),
        requires_project: p.requires_project.or(below.requires_project),
        auto_name: p.auto_name.or(below.auto_name),
    })
}

/// One of the engine's own scenes, adding nothing.
fn builtin(id: &str, args: &BuiltinArgs) -> ExpandedScene {
    ExpandedScene {
        id: id.to_string(),
        base: id.to_string(),
        name: None,
        description: None,
        prompts: Vec::new(),
        tools: Vec::new(),
        attended: args.chosen_interaction().map(|i| i == Interaction::Interactive),
        requires_project: None,
        auto_name: None,
    }
}

/// Whether the engine takes `name` for a tool: `^[A-Za-z][A-Za-z0-9_-]{0,63}$`, and not one of an
/// MCP server's (`mcp__…`; `declaration_problems` in `agix/crates/runtime/src/host_tools.rs`).
/// A connection's own tools are `ext__…`: `allow_ext` says whether that prefix is taken, as it is
/// for a connection's and not for a scene's.
pub fn engine_tool_name(name: &str, allow_ext: bool) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && name.len() <= 64
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && (allow_ext || !name.starts_with("ext__"))
        && !name.starts_with("mcp__")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_name_is_what_the_engine_takes() {
        assert!(engine_tool_name("ext__acme_notes__search", true));
        assert!(engine_tool_name("ext__acme_my-notes__do-it", true));
        assert!(!engine_tool_name("ext__acme.notes__search", true) && !engine_tool_name("-x", true));
        assert!(!engine_tool_name("1x", true) && !engine_tool_name("", true) && !engine_tool_name(&"a".repeat(65), true));
        assert!(!engine_tool_name("mcp__github__x", true));
        assert!(!engine_tool_name("ext__acme_notes__search", false) && engine_tool_name("search", false));
    }
    use harnix_engine_api::{SceneBase, ToolCx, ToolError, ToolOutput, ToolSpec};
    use serde_json::{json, Value};

    struct Named(ToolSpec);

    #[async_trait::async_trait]
    impl Tool for Named {
        fn spec(&self) -> &ToolSpec {
            &self.0
        }
        async fn call(&self, _: ToolCx, _: Value) -> Result<ToolOutput, ToolError> {
            Ok(ToolOutput::text(""))
        }
    }

    fn tool(name: &str) -> Arc<dyn Tool> {
        Arc::new(Named(ToolSpec::new(name, "d", json!({"type": "object"}))))
    }

    fn names(scene: &ExpandedScene) -> Vec<&str> {
        scene.tools.iter().map(|t| t.spec().name()).collect()
    }

    #[test]
    fn a_layer_on_an_earlier_one_is_merged_over_it() {
        let (a, b) = (tool("a"), tool("b"));
        let flow = SceneLayer::new("flow-{base}", SceneBase::builtin("code"))
            .name("{base} (flow)")
            .prompt(PromptText::plain("flow"))
            .tool(a.clone())
            .interactive(true)
            .auto_name(false)
            .requires_project(true);
        let author = SceneLayer::new("author", SceneBase::named("flow-code"))
            .name("{base}, writing")
            .prompt(PromptText::plain("author"))
            .tool(b)
            .requires_project(false);
        let layers = SceneLayers::new(&[flow, author]).unwrap();
        let flow = layers.get("flow-code").unwrap();
        assert_eq!((flow.base.as_str(), flow.name.as_deref()), ("code", Some("{base} (flow)")), "the engine's name fills it");
        let author = layers.get("author").unwrap();
        assert_eq!(author.base, "code");
        assert_eq!(author.name.as_deref(), Some("{base} (flow), writing"));
        assert_eq!(author.prompt_append().as_deref(), Some("flow\n\nauthor"));
        assert_eq!(names(author), ["a", "b"]);
        assert_eq!((author.attended, author.auto_name, author.requires_project), (Some(true), Some(false), Some(false)));
        assert!(layers.tool("a").is_some_and(|t| same(t, &a)));
        assert_eq!(layers.ids().collect::<Vec<_>>(), ["author", "flow-code"]);
    }

    /// Each block keeps the source it was given through the layers over it, base-most first; a
    /// blank one is neither sent nor listed.
    #[test]
    fn a_blocks_source_is_kept_across_layers() {
        let flow = SceneLayer::new("flow", SceneBase::builtin("code"))
            .prompt(PromptText::plain("flow"))
            .prompt(PromptText::plain("  "))
            .prompts_from("harnix:flow");
        let review = SceneLayer::new("review", SceneBase::named("flow"))
            .prompt(PromptText::plain("one").with_source("mine"))
            .prompt(PromptText::plain("two"))
            .prompts_from("harnix:review");
        let bare = SceneLayer::new("bare", SceneBase::named("review")).prompt(PromptText::plain("three"));
        let layers = SceneLayers::new(&[flow, review, bare]).unwrap();
        let blocks = |id: &str| -> Vec<(String, Option<String>)> {
            layers.get(id).unwrap().prompt_blocks().map(|p| (p.text().to_string(), p.source().map(str::to_string))).collect()
        };
        let sourced = |text: &str, source: Option<&str>| (text.to_string(), source.map(str::to_string));
        assert_eq!(blocks("flow"), [sourced("flow", Some("harnix:flow"))]);
        assert_eq!(
            blocks("bare"),
            [sourced("flow", Some("harnix:flow")), sourced("one", Some("harnix:review")), sourced("two", Some("harnix:review")), sourced("three", None)]
        );
        assert_eq!(layers.get("bare").unwrap().prompt_append().as_deref(), Some("flow\n\none\n\ntwo\n\nthree"));
    }

    /// The engine is sent each block by its source, then the caller's own text: a name it would
    /// refuse is made one it takes, and one already given gets a suffix.
    #[test]
    fn the_blocks_sent_are_named_by_their_sources_each_once() {
        let flow = SceneLayer::new("flow", SceneBase::builtin("code")).prompt(PromptText::plain("a")).prompt(PromptText::plain("b")).prompts_from("harnix:flow");
        let over = SceneLayer::new("over", SceneBase::named("flow"))
            .prompt(PromptText::plain("c"))
            .prompt(PromptText::plain(" "))
            .prompt(PromptText::plain("d").with_source("my ext/1"))
            .prompt(PromptText::plain("e").with_source("session"))
            .prompt(PromptText::plain("f").with_source("prompt_append"));
        let layers = SceneLayers::new(&[flow, over]).unwrap();
        let sent = |own: Option<&str>| -> Vec<(String, String)> {
            append_blocks(layers.get("over"), own).into_iter().map(|b| (b.name, b.text)).collect()
        };
        let pair = |n: &str, t: &str| (n.to_string(), t.to_string());
        assert_eq!(
            sent(Some("mine")),
            [pair("harnix:flow", "a"), pair("harnix:flow.2", "b"), pair("scene", "c"), pair("my_ext_1", "d"), pair("session", "e"), pair("scene:prompt_append", "f"), pair("session.2", "mine")]
        );
        assert_eq!(sent(Some("  ")).len(), 6, "a blank text of the caller's is not sent");
        assert_eq!(append_blocks(None, Some("mine")), [AppendBlock { name: "session".into(), text: "mine".into() }]);
        assert_eq!(append_blocks(None, None), []);
        assert_eq!(serde_json::to_value(append_blocks(None, Some("x"))).unwrap(), json!([{"name": "session", "text": "x"}]));
    }

    #[test]
    fn a_named_base_no_layer_has_is_the_engines() {
        let layers = SceneLayers::new(&[SceneLayer::new("x-{base}", SceneBase::named("mini")).name("{base}!")]).unwrap();
        let x = layers.get("x-mini").unwrap();
        assert_eq!((x.base.as_str(), x.name.as_deref(), x.attended), ("mini", Some("{base}!"), None));
        assert_eq!(x.prompt_append(), None);
    }

    #[test]
    fn whether_someone_answers_is_the_outermost_say_else_the_bases_interaction() {
        let unattended = || SceneBase::builtin_with("code", BuiltinArgs::new().interaction(Interaction::Unattended));
        let layers = SceneLayers::new(&[
            SceneLayer::new("quiet", unattended()),
            SceneLayer::new("loud", unattended()).interactive(true),
            SceneLayer::new("over", SceneBase::named("quiet")),
        ])
        .unwrap();
        assert_eq!(layers.get("quiet").unwrap().attended, Some(false));
        assert_eq!(layers.get("loud").unwrap().attended, Some(true));
        assert_eq!(layers.get("over").unwrap().attended, Some(false));
    }

    #[test]
    fn a_tool_by_one_name_is_one_object_across_layers() {
        let shared = tool("t");
        let ok = SceneLayers::new(&[
            SceneLayer::new("a", SceneBase::builtin("harnix")).tool(shared.clone()),
            SceneLayer::new("b", SceneBase::builtin("code")).tool(shared.clone()),
        ]);
        assert!(ok.is_ok());
        let two = SceneLayers::new(&[
            SceneLayer::new("a", SceneBase::builtin("harnix")).tool(shared.clone()),
            SceneLayer::new("b", SceneBase::builtin("code")).tool(tool("t")),
        ]);
        assert!(two.unwrap_err().contains("different tools named `t`"));
        let mixed = SceneLayers::new(&[
            SceneLayer::new("a", SceneBase::builtin("harnix")).tool(shared.clone()).interactive(false),
            SceneLayer::new("b", SceneBase::builtin("code")).tool(shared),
        ]);
        assert!(mixed.unwrap_err().contains("unattended"));
    }

    #[test]
    fn a_layers_own_tools_are_checked() {
        let one = |layer: SceneLayer| SceneLayers::new(&[layer]);
        let base = || SceneLayer::new("a", SceneBase::builtin("harnix"));
        assert!(one(base().tool(tool("t")).tool(tool("t"))).is_err(), "two by one name");
        for bad in ["ext__acme__t", "mcp__s__t", "1t", "-t", "a.b", ""] {
            assert!(one(base().tool(tool(bad))).is_err(), "{bad}");
        }
        assert!(one(base().tool(tool("a-b"))).is_ok(), "the engine takes a `-`");
        let many = (0..65).fold(base(), |l, n| l.tool(tool(&format!("t{n}"))));
        assert!(one(many).unwrap_err().contains("at most 64"));
        let over = SceneLayers::new(&[base().tool(tool("t")), SceneLayer::new("b", SceneBase::named("a")).tool(tool("t"))]);
        assert!(over.is_err(), "the layer below has it already");
    }

    #[test]
    fn a_second_layer_by_one_id_replaces_the_first() {
        let layers = SceneLayers::new(&[
            SceneLayer::new("x", SceneBase::builtin("code")),
            SceneLayer::new("x", SceneBase::builtin("mini")),
        ])
        .unwrap();
        assert_eq!(layers.get("x").unwrap().base, "mini");
        assert!(SceneLayers::default().is_empty());
    }
}
