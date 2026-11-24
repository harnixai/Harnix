//! The field table: every setting the settings page edits, declared once.
//!
//! A row says what the key is, what it accepts, its default, which tiers may write it, which
//! section of the page shows it, the text keys its label and hint have, and whether a value of it
//! is a risk the page confirms first. `settings.describe` hands the declarations to the page,
//! which draws its forms from them; `settings.write` checks every value against them. Adding a
//! setting is adding a row here (and its text in the interface's dictionaries).
//!
//! A whitelist, not a passthrough: a settings file is a program's behaviour, and "set any key to
//! any JSON" is a remote configuration channel, not a feature.

use serde_json::{json, Map, Value};

/// What a field accepts. Anything else is refused before a file is touched.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Type {
    /// `true` or `false`.
    Toggle,
    /// One of the options.
    Select(&'static [&'static str]),
    /// A whole number within the bounds, both included.
    Number { min: u64, max: u64 },
    /// Text that is not blank.
    Text,
    /// Text that is not blank and is never read back: `describe` says only whether it is set.
    #[allow(dead_code)] // no field is one; the page draws it all the same
    Secret,
    /// Strings, each not blank.
    List,
    /// Strings, each not blank and of the shape the cell names: a permission list's rules.
    Checked(Cell),
    /// Any JSON, shown and never written: the page says where a value stands and where its file
    /// is. A field of it is declared with no writable tier.
    Json,
    /// As `Json`, with an object of lists (hooks by event) shown as how many entries each has:
    /// what a hook runs may carry a credential, and the page has no business showing it.
    Counts,
}

/// A string's own shape, checked the same way on the page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Cell {
    /// A permission rule: `Name` or `Name(content)`, the name `__`-separated segments.
    Tool,
}

/// What a field is when no tier writes it, as far as the page is told. `None` when it depends on
/// how the engine was started (the model, its token budget), which the page has no way to say.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Default {
    None,
    Bool(bool),
    /// A number's; none of the fields so far has one the page is told.
    #[allow(dead_code)]
    Int(u64),
    Str(&'static str),
}

/// A value the page confirms before writing: `values` empty is any value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Risk {
    pub values: &'static [&'static str],
    /// The text key of what the confirmation says.
    pub message: &'static str,
}

pub(crate) const TIERS: &[&str] = &["global", "scene", "project"];

#[derive(Debug, Clone, Copy)]
pub(crate) struct Field {
    /// Dotted path into settings.json.
    pub key: &'static str,
    pub ty: Type,
    pub default: Default,
    /// The tiers that may write it, of [`TIERS`].
    pub tiers: &'static [&'static str],
    /// The section of the settings page it is drawn in.
    pub section: &'static str,
    /// Text keys. `None` for the label: `settings.field.<key>`.
    pub label: Option<&'static str>,
    pub hint: Option<&'static str>,
    pub risk: Option<Risk>,
    /// The prefix of its options' text keys (`<prefix>.<option>`); `None`: shown as they are.
    pub option_labels: Option<&'static str>,
    /// Every tier's value applies side by side instead of the highest one standing for the rest:
    /// a tier's own entries are what it edits, and the engine's value is all of them together.
    pub additive: bool,
}

impl Field {
    /// A field every tier may write, with no default the page is told, its label by its key.
    pub(crate) const fn new(key: &'static str, ty: Type, section: &'static str) -> Self {
        Field {
            key,
            ty,
            default: Default::None,
            tiers: TIERS,
            section,
            label: None,
            hint: None,
            risk: None,
            option_labels: None,
            additive: false,
        }
    }
    pub(crate) const fn default(self, default: Default) -> Self {
        Field { default, ..self }
    }
    pub(crate) const fn tiers(self, tiers: &'static [&'static str]) -> Self {
        Field { tiers, ..self }
    }
    pub(crate) const fn hint(self, hint: &'static str) -> Self {
        Field { hint: Some(hint), ..self }
    }
    pub(crate) const fn risk(self, values: &'static [&'static str], message: &'static str) -> Self {
        Field { risk: Some(Risk { values, message }), ..self }
    }
    pub(crate) const fn option_labels(self, prefix: &'static str) -> Self {
        Field { option_labels: Some(prefix), ..self }
    }
    pub(crate) const fn additive(self) -> Self {
        Field { additive: true, ..self }
    }
}

/// The tiers a field is written in when only the global one may: what the engine reads from there
/// alone, or what a project has no say in.
const GLOBAL: &[&str] = &["global"];
/// No tier: a field the page shows and the engine's file is edited for.
const READ_ONLY: &[&str] = &[];

/// The settings a person changes from the page. Every entry is a promise that writing it does
/// something predictable; the order is the order a section draws them in.
pub(crate) const FIELDS: &[Field] = &[
    Field::new("memory.enabled", Type::Toggle, "engine").default(Default::Bool(true)),
    Field::new("model.max_tokens", Type::Number { min: 1, max: 1_000_000 }, "models"),
    // The engine's own keys (agix/docs/settings.md). Its defaults depend on how it was started, so
    // none is said here; unset, `effort` is the endpoint's to choose. Effort and thinking are
    // read per session, so a conversation can set its own from the model menu.
    Field::new("model.effort", Type::Select(&["low", "medium", "high", "xhigh", "max"]), "models")
        .hint("settings.hint.model.effort"),
    Field::new("model.thinking", Type::Select(&["auto", "on", "off"]), "models").hint("settings.hint.model.thinking"),
    // What each kind of model call asks of a provider is a tier, not a model: the provider's own
    // `tiers` say which model fills it.
    Field::new("model.tasks.main", Type::Select(TASK_TIERS), "task-models")
        .default(Default::Str("strong"))
        .option_labels("settings.option.model.tier")
        .hint("settings.hint.model.tasks.main"),
    Field::new("model.tasks.subagent", Type::Select(TASK_TIERS), "task-models")
        .default(Default::Str("balanced"))
        .option_labels("settings.option.model.tier")
        .hint("settings.hint.model.tasks"),
    Field::new("model.tasks.compact", Type::Select(TASK_TIERS), "task-models")
        .default(Default::Str("fast"))
        .option_labels("settings.option.model.tier")
        .hint("settings.hint.model.tasks"),
    Field::new("model.tasks.memory", Type::Select(TASK_TIERS), "task-models")
        .default(Default::Str("fast"))
        .option_labels("settings.option.model.tier")
        .hint("settings.hint.model.tasks"),
    Field::new("model.tasks.title", Type::Select(TASK_TIERS), "task-models")
        .default(Default::Str("fast"))
        .option_labels("settings.option.model.tier")
        .hint("settings.hint.model.tasks"),
    // Unset, `web_fetch` is no model at all: a fetched page comes back as its text.
    Field::new("model.tasks.web_search", Type::Select(TASK_TIERS), "task-models")
        .default(Default::Str("fast"))
        .option_labels("settings.option.model.tier")
        .hint("settings.hint.model.tasks"),
    Field::new("model.tasks.web_fetch", Type::Select(TASK_TIERS), "task-models")
        .option_labels("settings.option.model.tier")
        .hint("settings.hint.model.tasks.web_fetch"),
    // permissions, sandbox, network
    Field::new("permissions.mode", Type::Select(&["default", "acceptEdits", "plan", "dontAsk", "bypassPermissions"]), "permissions")
        .default(Default::Str("default"))
        .option_labels("settings.option.permissions.mode")
        .hint("settings.hint.permissions.mode")
        .risk(&["bypassPermissions"], "settings.risk.bypassPermissions"),
    Field::new("permissions.client_may_loosen", Type::Toggle, "permissions").default(Default::Bool(false)),
    // Every tier's rules apply together (deny beats ask beats allow), and a project's allow rules
    // count only once it is trusted. A rule is `Tool` or `Tool(content)`; `allow_exact` reads the
    // content as it is written instead of as a pattern, which is what "allow every time" keeps.
    Field::new("permissions.allow", Type::Checked(Cell::Tool), "permissions").additive().hint("settings.hint.permissions.rules"),
    Field::new("permissions.allow_exact", Type::Checked(Cell::Tool), "permissions").additive().hint("settings.hint.permissions.allow_exact"),
    Field::new("permissions.ask", Type::Checked(Cell::Tool), "permissions").additive().hint("settings.hint.permissions.rules"),
    Field::new("permissions.deny", Type::Checked(Cell::Tool), "permissions").additive().hint("settings.hint.permissions.rules"),
    Field::new("sandbox.network.mode", Type::Select(&["unrestricted", "deny_all", "allowlist", "proxy"]), "sandbox")
        .default(Default::Str("unrestricted"))
        .option_labels("settings.option.sandbox.network.mode")
        .hint("settings.hint.sandbox.network.mode"),
    // The string form only (`127.0.0.1:3128`); one with `socks` or `no_proxy` is written in the file.
    Field::new("sandbox.network.proxy", Type::Text, "sandbox").hint("settings.hint.sandbox.network.proxy"),
    Field::new("files.extra_dirs", Type::List, "sandbox").hint("settings.hint.files.extra_dirs"),
    Field::new("files.read_dirs", Type::List, "sandbox").hint("settings.hint.files.read_dirs"),
    Field::new("sandbox.require", Type::Toggle, "sandbox")
        .default(Default::Bool(false))
        .hint("settings.hint.sandbox.require"),
    // The engine reads it from the global tier only, at start.
    Field::new("app.system_proxy", Type::Toggle, "network")
        .default(Default::Bool(true))
        .tiers(GLOBAL)
        .hint("settings.hint.app.system_proxy"),
    Field::new("web.allowed_domains", Type::List, "network").hint("settings.hint.web.allowed_domains"),
    // general & display
    // What the engine answers in; the shell's language choice writes it (`auto` gives it back).
    Field::new("prompt.language", Type::Text, "general").tiers(GLOBAL),
    // privacy & advanced
    // Harnix's instances, `main` among them, start with it off in the global tier
    // (docs/harnix-app.md, settings); the engine's own default is on, so a cleared value reads as on
    // until the next start.
    Field::new("telemetry.enabled", Type::Toggle, "privacy")
        .default(Default::Bool(false))
        .tiers(GLOBAL)
        .hint("settings.hint.telemetry.enabled"),
    Field::new("telemetry.otlp_endpoint", Type::Text, "privacy").tiers(GLOBAL).hint("settings.hint.telemetry.otlp_endpoint"),
    Field::new("compaction", Type::Json, "advanced").tiers(READ_ONLY),
    Field::new("turn", Type::Json, "advanced").tiers(READ_ONLY),
    Field::new("agents", Type::Json, "advanced").tiers(READ_ONLY),
    Field::new("hooks", Type::Counts, "advanced").tiers(READ_ONLY),
    Field::new("team", Type::Json, "advanced").tiers(READ_ONLY),
    Field::new("checkpoints", Type::Json, "advanced").tiers(READ_ONLY),
];

/// The tiers of model a kind of call may ask a provider for.
const TASK_TIERS: &[&str] = &["strong", "balanced", "fast"];

pub(crate) fn find(key: &str) -> Option<&'static Field> {
    FIELDS.iter().find(|f| f.key == key)
}

/// Whether `value` is one the field accepts; why not when it is not. `null` is not a value here:
/// it is how a tier gives a setting back, and the caller takes it before asking.
pub(crate) fn check(ty: Type, value: &Value) -> Result<(), String> {
    let not_blank = |v: &Value| v.as_str().is_some_and(|s| !s.trim().is_empty());
    match ty {
        Type::Toggle if value.is_boolean() => Ok(()),
        Type::Toggle => Err("true or false".into()),
        Type::Select(options) if value.as_str().is_some_and(|s| options.contains(&s)) => Ok(()),
        Type::Select(options) => Err(format!("one of {}", options.join(", "))),
        Type::Number { min, max } if value.as_u64().is_some_and(|n| n >= min && n <= max) => Ok(()),
        Type::Number { min, max } => Err(format!("a whole number from {min} to {max}")),
        Type::Text | Type::Secret if not_blank(value) => Ok(()),
        Type::Text | Type::Secret => Err("text that is not blank".into()),
        Type::List => match value.as_array() {
            Some(items) if items.iter().all(not_blank) => Ok(()),
            _ => Err("a list of text, none of it blank".into()),
        },
        Type::Json | Type::Counts => Err("not written from here: edit the settings file".into()),
        Type::Checked(Cell::Tool) => match value.as_array() {
            Some(items) => {
                for (i, item) in items.iter().enumerate() {
                    let Some(text) = item.as_str().filter(|s| !s.trim().is_empty()) else {
                        return Err("a list of rules, none of them blank".into());
                    };
                    tool_pattern(text).map_err(|why| format!("rule {}: `{}` {why}", i + 1, text.trim()))?;
                }
                Ok(())
            }
            None => Err("a list of rules".into()),
        },
    }
}

/// Whether `text` is a rule the engine can read: `Name` or `Name(content)`, the name one
/// or more `__`-separated segments (`mcp__github` covers that server's tools). A name has no
/// wildcard: a rule names a prefix, and `mcp__github__*` would match no tool at all.
pub(crate) fn tool_pattern(text: &str) -> Result<(), String> {
    let text = text.trim();
    let (name, content) = match text.find('(') {
        Some(open) if text.ends_with(')') => (&text[..open], Some(&text[open + 1..text.len() - 1])),
        Some(_) => return Err("opens a `(` it does not close at the end".into()),
        None if text.contains(')') => return Err("closes a `)` it did not open".into()),
        None => (text, None),
    };
    let name = name.trim();
    if name.contains('*') {
        return Err("has a wildcard in the tool's name: write the prefix (`mcp__github`) for all its tools".into());
    }
    let segment = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if name.is_empty() || !name.split("__").all(segment) {
        return Err(format!("`{name}` is not a tool's name: letters, digits, `-`, `_`, segments joined by `__`"));
    }
    if content.is_some_and(|c| c.trim().is_empty()) {
        return Err("has `()` with nothing in it: leave them out for every call of the tool".into());
    }
    Ok(())
}

/// The name of a type as the page reads it.
fn type_name(ty: Type) -> &'static str {
    match ty {
        Type::Toggle => "toggle",
        Type::Select(_) => "select",
        Type::Number { .. } => "number",
        Type::Text => "text",
        Type::Secret => "secret",
        Type::List | Type::Checked(_) => "list",
        Type::Json | Type::Counts => "json",
    }
}

/// A value as the page may see it: a secret redacted, hooks counted, anything else as it is.
pub(crate) fn shown(ty: Type, value: &Value) -> Value {
    match ty {
        Type::Secret => redact(value),
        Type::Counts => match value {
            Value::Object(events) => Value::Object(
                events
                    .iter()
                    .map(|(event, hooks)| (event.clone(), json!(hooks.as_array().map_or(1, Vec::len))))
                    .collect(),
            ),
            other => other.clone(),
        },
        _ => value.clone(),
    }
}

/// What `kind` said before there were types, kept for whoever reads it.
fn kind_name(ty: Type) -> &'static str {
    match ty {
        Type::Toggle => "flag",
        Type::Select(_) => "choice",
        Type::Number { .. } => "count",
        other => type_name(other),
    }
}

fn default_value(default: Default) -> Value {
    match default {
        Default::None => Value::Null,
        Default::Bool(b) => json!(b),
        Default::Int(n) => json!(n),
        Default::Str(s) => json!(s),
    }
}

/// A field's declaration, as `describe` gives it: everything the page needs to draw its control.
pub(crate) fn declaration(field: &Field) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("key".into(), json!(field.key));
    out.insert("type".into(), json!(type_name(field.ty)));
    out.insert("kind".into(), json!(kind_name(field.ty)));
    out.insert(
        "options".into(),
        match field.ty {
            Type::Select(options) => json!(options),
            _ => Value::Null,
        },
    );
    if let (Type::Select(options), Some(prefix)) = (field.ty, field.option_labels) {
        let labels: Map<String, Value> = options.iter().map(|o| ((*o).to_string(), json!(format!("{prefix}.{o}")))).collect();
        out.insert("optionLabels".into(), Value::Object(labels));
    }
    if let Type::Number { min, max } = field.ty {
        out.insert("min".into(), json!(min));
        out.insert("max".into(), json!(max));
    }
    if let Type::Checked(Cell::Tool) = field.ty {
        out.insert("check".into(), json!("tool"));
    }
    if field.default != Default::None {
        out.insert("default".into(), default_value(field.default));
    }
    out.insert("writable".into(), json!(field.tiers));
    out.insert("section".into(), json!(field.section));
    out.insert("label".into(), json!(field.label.map_or_else(|| format!("settings.field.{}", field.key), str::to_string)));
    if let Some(hint) = field.hint {
        out.insert("hint".into(), json!(hint));
    }
    if let Some(risk) = field.risk {
        out.insert("risk".into(), json!({"values": risk.values, "message": risk.message}));
    }
    if field.additive {
        out.insert("additive".into(), json!(true));
    }
    out
}

/// A secret as the page may see it: whether it is set, and its last four characters when it is
/// long enough for those not to give it away. The engine redacts some itself; what it redacted is
/// left as it is.
pub(crate) fn redact(value: &Value) -> Value {
    match value {
        Value::Null => Value::Null,
        Value::String(s) if s.starts_with("***") => value.clone(),
        Value::String(s) if s.chars().count() >= 12 => {
            let tail: String = s.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
            json!(format!("***{tail}"))
        }
        _ => json!("***"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_type_refuses_what_it_does_not_mean() {
        assert!(check(Type::Toggle, &json!(true)).is_ok());
        assert!(check(Type::Toggle, &json!("true")).is_err());
        assert!(check(Type::Select(&["plan"]), &json!("plan")).is_ok());
        assert!(check(Type::Select(&["plan"]), &json!("yolo")).is_err());
        let count = Type::Number { min: 1, max: 1_000_000 };
        assert!(check(count, &json!(4000)).is_ok());
        assert!(check(count, &json!(0)).is_err());
        assert!(check(count, &json!(1_000_001)).is_err());
        assert!(check(count, &json!("4000")).is_err());
        assert!(check(count, &json!(4.5)).is_err());
        assert!(check(Type::Text, &json!("   ")).is_err());
        assert!(check(Type::Text, &json!("deepseek")).is_ok());
        assert!(check(Type::Secret, &json!("")).is_err());
        assert!(check(Type::List, &json!(["a", "b"])).is_ok());
        assert!(check(Type::List, &json!(["a", " "])).is_err());
        assert!(check(Type::List, &json!("a")).is_err());
        let rules = Type::Checked(Cell::Tool);
        assert!(check(rules, &json!(["Bash(git status:*)", "Read"])).is_ok());
        assert!(check(rules, &json!([])).is_ok());
        assert!(check(rules, &json!(["Bash", " "])).is_err());
        assert!(check(rules, &json!("Bash")).is_err());
        assert!(check(rules, &json!([{"tool": "Bash", "action": "allow"}])).is_err(), "the 0.3 row shape is gone");
    }

    #[test]
    fn a_declaration_says_what_the_page_draws() {
        let mode = declaration(find("permissions.mode").unwrap());
        assert_eq!(mode["type"], json!("select"));
        assert_eq!(mode["kind"], json!("choice"));
        assert_eq!(mode["default"], json!("default"));
        assert_eq!(mode["writable"], json!(["global", "scene", "project"]));
        assert_eq!(mode["label"], json!("settings.field.permissions.mode"));
        assert_eq!(mode["risk"]["values"], json!(["bypassPermissions"]));
        let tokens = declaration(find("model.max_tokens").unwrap());
        assert_eq!((&tokens["type"], &tokens["kind"], &tokens["min"]), (&json!("number"), &json!("count"), &json!(1)));
        assert!(tokens.get("default").is_none(), "the engine's start-up budget is not the page's to say");
        let allow = declaration(find("permissions.allow").unwrap());
        assert_eq!((&allow["type"], &allow["check"], &allow["additive"]), (&json!("list"), &json!("tool"), &json!(true)));
    }

    #[test]
    fn every_key_is_declared_once() {
        let mut keys: Vec<&str> = FIELDS.iter().map(|f| f.key).collect();
        let all = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), all, "a key declared twice");
        for key in ["permissions.mode", "memory.enabled", "permissions.client_may_loosen", "model.tasks.main", "model.max_tokens"] {
            assert_eq!(find(key).map(|f| f.tiers), Some(TIERS), "{key}");
        }
        // The 0.3 names are not keys of this engine: it would ignore them.
        for old in ["permission_mode", "memory_enabled", "permission_rules", "task_models.main", "model.model_name", "model.thinking_mode", "language"] {
            assert!(find(old).is_none(), "{old}");
        }
    }

    #[test]
    fn a_rule_names_a_tool_the_engine_can_match() {
        for good in ["Bash", "Bash(git push:*)", "Edit(src/**)", "Read(~/.ssh/**)", "WebFetch(https://*.example.com/**)", "mcp__github", "plugin__github-tools__open_pr", "Bash(echo (hi))"] {
            assert!(tool_pattern(good).is_ok(), "{good}");
        }
        for bad in ["", "  ", "Bash(git", "Bash)", "(git status)", "Bash()", "mcp__github__*", "*", "mcp__", "__x", "Bash Tool", "Bash (ls"] {
            assert!(tool_pattern(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_four_permission_lists_take_rule_strings_and_refuse_a_tool_it_cannot_match() {
        for list in ["allow", "allow_exact", "ask", "deny"] {
            let field = find(&format!("permissions.{list}")).unwrap();
            assert_eq!((field.ty, field.additive, field.section), (Type::Checked(Cell::Tool), true, "permissions"), "{list}");
            assert!(check(field.ty, &json!(["Bash(git push:*)", "Edit(src/**)"])).is_ok());
            let e = check(field.ty, &json!(["Bash", "mcp__x__*"])).unwrap_err();
            assert!(e.starts_with("rule 2: `mcp__x__*`") && e.contains("wildcard"), "{e}");
        }
    }

    #[test]
    fn the_model_fields_are_the_engines_keys() {
        // Each one a key the engine reads (agix/docs/settings.md), none of them with a default the
        // page could know.
        for key in ["model.effort", "model.thinking"] {
            let field = find(key).unwrap_or_else(|| panic!("{key} is not declared"));
            assert_eq!((field.section, field.default), ("models", Default::None), "{key}");
        }
        assert_eq!(find("model.effort").unwrap().ty, Type::Select(&["low", "medium", "high", "xhigh", "max"]));
        assert_eq!(find("model.thinking").unwrap().ty, Type::Select(&["auto", "on", "off"]));
        // Every kind of call in one section, the web's two included, each a tier of model.
        for task in ["main", "subagent", "compact", "memory", "title", "web_search", "web_fetch"] {
            let field = find(&format!("model.tasks.{task}")).unwrap_or_else(|| panic!("{task} is not a task"));
            assert_eq!((field.ty, field.section), (Type::Select(TASK_TIERS), "task-models"));
        }
        assert_eq!(declaration(find("model.tasks.main").unwrap())["default"], json!("strong"));
        assert!(declaration(find("model.tasks.web_fetch").unwrap()).get("default").is_none());
        assert!(check(find("model.tasks.title").unwrap().ty, &json!("balanced")).is_ok());
        assert!(check(find("model.tasks.title").unwrap().ty, &json!("deepseek")).is_err(), "a task asks for a tier, not a provider");
    }

    #[test]
    fn the_permissions_sandbox_and_network_fields_are_the_engine_s_keys() {
        let mode = declaration(find("permissions.mode").unwrap());
        assert_eq!(mode["section"], json!("permissions"));
        assert!(mode["options"].as_array().unwrap().contains(&json!("dontAsk")));
        assert_eq!(mode["optionLabels"]["bypassPermissions"], json!("settings.option.permissions.mode.bypassPermissions"));
        assert_eq!(find("permissions.client_may_loosen").unwrap().section, "permissions");
        assert_eq!(declaration(find("sandbox.network.mode").unwrap())["default"], json!("unrestricted"));
        assert_eq!(declaration(find("app.system_proxy").unwrap())["writable"], json!(["global"]));
        for key in ["files.extra_dirs", "files.read_dirs", "web.allowed_domains"] {
            assert_eq!(declaration(find(key).unwrap())["type"], json!("list"), "{key}");
        }
        assert!(check(find("sandbox.network.mode").unwrap().ty, &json!("allowlist")).is_ok());
        assert!(check(find("sandbox.network.mode").unwrap().ty, &json!("none")).is_err());
    }

    #[test]
    fn general_and_privacy_fields_are_global_and_advanced_ones_are_read_only() {
        let language = find("prompt.language").unwrap();
        assert_eq!((language.section, language.tiers), ("general", GLOBAL));
        let telemetry = declaration(find("telemetry.enabled").unwrap());
        assert_eq!((&telemetry["section"], &telemetry["default"]), (&json!("privacy"), &json!(false)));
        assert_eq!(telemetry["hint"], json!("settings.hint.telemetry.enabled"));
        assert!(check(find("telemetry.otlp_endpoint").unwrap().ty, &json!("http://localhost:4318")).is_ok());
        for key in ["compaction", "turn", "agents", "hooks", "team", "checkpoints"] {
            let field = find(key).unwrap();
            assert_eq!((field.section, field.tiers), ("advanced", READ_ONLY), "{key}");
            let declared = declaration(field);
            assert_eq!((&declared["type"], &declared["writable"]), (&json!("json"), &json!([])), "{key}");
            assert!(check(field.ty, &json!({})).is_err(), "{key} is not written from the page");
        }
    }

    #[test]
    fn hooks_are_shown_as_counts_and_never_as_what_they_run() {
        let hooks = json!({"PreToolUse": [{"type": "http", "url": "https://h", "headers": {"Authorization": "Bearer abc"}}, {"type": "command", "command": "x"}], "SessionStart": []});
        let shown = shown(Type::Counts, &hooks);
        assert_eq!(shown, json!({"PreToolUse": 2, "SessionStart": 0}));
        assert!(!shown.to_string().contains("abc"));
        let turn = json!({"max_model_calls": 25});
        assert_eq!(super::shown(Type::Json, &turn), turn);
    }

    #[test]
    fn a_secret_is_never_read_back() {
        assert_eq!(redact(&json!("sk-0123456789abcd")), json!("***abcd"));
        assert_eq!(redact(&json!("short")), json!("***"));
        assert_eq!(redact(&json!("***abcd")), json!("***abcd"));
        assert_eq!(redact(&Value::Null), Value::Null);
    }
}
