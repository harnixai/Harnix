//! A package's isolated interface: `[interface]` and its `[[surface]]`s.
//!
//! A surface is a region of the shell a package's page fills, in a sandboxed frame of its
//! own (`/ext/<id>/ui/<page>`): an opaque origin, no network (`connect-src 'none'`), and only the
//! shell's bridge to talk through (`harnix-ui-bridge@3`, `@harnix/ext-sdk`). The shell owns the
//! frame around it — its title, loading, failure and reload — and everything the page asks for is
//! done by the shell, filtered by what is written here.
//!
//! ```toml
//! [interface]                    # optional
//! isolate = true                 # a trusted publisher's interface in frames too (see below)
//! calls = ["harnix.sessions.list", "harnix.session.send"]
//!                                # what a frame may call and subscribe to beyond its own
//!                                # <id>.*: `harnix.*` or `session.*`, `topic:` for topics
//! links = true                   # may ask the shell to open a web page (confirmed each time)
//!
//! [[surface]]
//! point = "space"                # see POINTS
//! space = "acme.notes"           # the interface space: the package's id or `<id>.<name>`
//! page = "frame/board.html"      # under ui/
//! title = { en = "Notes", zh-CN = "笔记" }   # or one string
//! icon = "file"                  # the space's entry; a shell glyph
//! order = 60
//! center = "hidden"              # hidden | minimized | chat (no page: the conversation)
//!
//! [[surface]]
//! point = "harnix-app.home.panels"   # a point another extension defines, by its full name:
//! id = "notes"                       #   only if its definer takes surfaces (`accepts`)
//! page = "frame/panel.html"
//! ```
//!
//! # How the interface runs
//!
//! A store-signed or unsigned package's interface runs in its frames, and its `[[ui]]` modules
//! (which would run in the page, with the page's rights) do not run at all. A trusted publisher's
//! runs in the page, as its `[[ui]]` modules, unless `[interface] isolate = true` or it has no
//! `[[ui]]` module: then in frames too. [`runs_in_frames`] is that rule, in one place.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::manifest::{safe_relative, valid_dotted, valid_name, Error, MANIFEST};
use crate::signature::Trust;

/// Where a surface goes: the regions of the shell a frame may fill.
///
/// | point | the shell's | made | gone |
/// |---|---|---|---|
/// | `space` | a space: its entry, and its centre (`overview`) | first entered | when the package stops (kept, hidden, while away) |
/// | `space.sidebar` | that space's left column, under the space list | first entered | when the package stops |
/// | `space.tab` | a tab of its right column | first selected | when the package stops |
/// | `space.secondary` | its second side panel | opened (`secondary.open`) | closed |
/// | `details.panel` | the right column's details, for items of `kinds` | an item is shown | another is |
/// | `settings.section` | a section of Settings | Settings opens on it | Settings closes |
/// | `home.card` | a card under a new conversation's composer (auto height) | the page shows it | it is left |
/// | `sidebar.tab` | a tab type of the right sidebar (opened by `sidebar.openTab`, or from the guide page) | first opened | when the package stops |
/// | `conversation.view` | a view of the centre beside the conversation, in the package's own spaces | chosen | another is chosen |
/// | `modal` | a dialog the shell draws (`openModal`) | opened | closed |
pub const POINTS: &[&str] = &[
    "space",
    "space.sidebar",
    "space.tab",
    "space.secondary",
    "details.panel",
    "settings.section",
    "home.card",
    "sidebar.tab",
    "conversation.view",
    "modal",
];

/// Kernel points that are drawn from the manifest's `[inline]` or nothing a surface fills: a
/// surface naming one gets this said, not the generic "unknown point".
const NOT_SURFACES: &[&str] = &[
    "tool.row",
    "flow.block",
    "sidebar.group",
    "command",
    "session.action",
    "shortcut",
];

/// Whether `point` is written like one another extension defines (`<extension>.<name>`) rather
/// than one of the kernel's. Whether it exists, and takes surfaces, is the shell's to say: the
/// definer is code that runs in the page, so the manifest cannot know it.
pub fn is_extension_point(point: &str) -> bool {
    valid_dotted(point)
        && point.contains('.')
        && !POINTS.contains(&point)
        && !NOT_SURFACES.contains(&point)
}

/// Shell-side methods a frame is never given, whatever its `calls` says: installing and configuring
/// this Harnix, its devices and its other instances, uploading (the bridge proxies uploads), and
/// the page's own subscriptions (the bridge's `subscribe` is the way).
const NEVER: &[&str] = &[
    "packages.",
    "plugins.",
    "settings.",
    "devices.",
    "harnix.instances.",
    "system.",
    "harnix.bulk.",
    "harnix.session.answerer",
    "harnix-app.prefs.",
    "harnix.topics.subscribe",
    "harnix.topics.unsubscribe",
    "harnix.session.attach",
    "harnix.session.detach",
    "observability.calls",
];

/// `[interface]`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interface {
    /// A trusted publisher's interface in frames rather than in the page.
    #[serde(default)]
    pub isolate: bool,
    /// What a frame may call and subscribe to (`topic:<name>`) beyond the package's own
    /// `<id>.*`. The page's calls through it carry the package's id, and the router takes
    /// what a device may do, what this lists, and the row's scope: the package's own spaces
    /// and their sessions.
    #[serde(default)]
    pub calls: Vec<String>,
    /// The bridge's `openLink`: the shell asks the person, then opens the page outside.
    #[serde(default)]
    pub links: bool,
}

/// A surface's title: one string, or one per locale (`en`, `zh-CN`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Title {
    One(String),
    ByLocale(BTreeMap<String, String>),
}

/// One `[[surface]]`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Surface {
    pub point: String,
    /// Unique among the package's surfaces of the same point (and space). A tab's, a
    /// settings section's and a modal's are required; the others default to the point.
    #[serde(default)]
    pub id: Option<String>,
    /// The page, under `ui/`: an `.html` file. Absent only for a space whose centre is the
    /// conversation (`center = "chat"`).
    #[serde(default)]
    pub page: Option<String>,
    #[serde(default)]
    pub title: Option<Title>,
    /// The interface space the `space*` surfaces belong to.
    #[serde(default)]
    pub space: Option<String>,
    /// A space's entry glyph, the shell's (`file`, `chat`, …).
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub order: Option<i64>,
    /// A space's centre: its page alone (`hidden`, the default), its page over the conversation's
    /// bar (`minimized`), or the conversation (`chat`).
    #[serde(default)]
    pub center: Option<String>,
    /// A `details.panel`'s: the item kinds it draws, each `<id>.<name>`.
    #[serde(default)]
    pub kinds: Vec<String>,
    /// A modal's: the shell's wide dialog.
    #[serde(default)]
    pub wide: bool,
}

impl Surface {
    /// Its id: as written, or the point's.
    pub fn id(&self) -> &str {
        self.id.as_deref().unwrap_or(&self.point)
    }
}

/// Whether a package's interface runs in frames (true) or in the page as its `[[ui]]`
/// modules (false), by how far its package is trusted.
pub fn runs_in_frames(trust: Trust, interface: &Interface, has_modules: bool) -> bool {
    trust != Trust::Trusted || interface.isolate || !has_modules
}

/// Whether a frame of a package may call `method` (or, with `topic`, subscribe to it): its
/// own `<id>.*`, or a name its `[interface] calls` lists.
pub fn admits(id: &str, interface: &Interface, name: &str, topic: bool) -> bool {
    if name.starts_with(&format!("{id}.")) {
        return true;
    }
    let wanted = if topic {
        format!("topic:{name}")
    } else {
        name.to_string()
    };
    interface.calls.contains(&wanted)
}

/// Check `[interface]` and the `[[surface]]`s of the package `id`.
pub fn check(id: &str, interface: &Interface, surfaces: &[Surface]) -> Result<(), Error> {
    for entry in &interface.calls {
        let name = entry.strip_prefix("topic:").unwrap_or(entry);
        if !valid_dotted(name) || name.starts_with(&format!("{id}.")) {
            return Err(format!(
                "{MANIFEST}: `{entry}` in `[interface] calls` is a method name, or `topic:` and a \
                 topic's, that is not the package's own (its own `{id}.*` needs no entry; \
                 another package's is never given, which the server holds it to)"
            ));
        }
        if let Some(never) = NEVER
            .iter()
            .find(|n| name == n.trim_end_matches('.') || name.starts_with(*n))
        {
            return Err(format!(
                "{MANIFEST}: `{entry}` in `[interface] calls` is the shell's own (`{never}…`): an \
                 package's frame is never given it"
            ));
        }
    }
    let ours = |space: &str| {
        space == id
            || space
                .strip_prefix(&format!("{id}."))
                .is_some_and(valid_name)
    };
    let mut seen = BTreeSet::new();
    let mut spaces = BTreeSet::new();
    for s in surfaces {
        let at = format!("the {} surface `{}`", s.point, s.id());
        let foreign = is_extension_point(&s.point);
        if !POINTS.contains(&s.point.as_str()) && !foreign {
            return Err(format!(
                "{MANIFEST}: a surface's `point` is one of {}, or a point another extension \
                 defines (`<extension>.<name>`), not `{}`",
                POINTS.join(", "),
                s.point
            ));
        }
        if let Some(own) = &s.id {
            if !valid_name(own) {
                return Err(format!(
                    "{MANIFEST}: {at}: an id is lowercase letters, digits and `-`"
                ));
            }
        }
        // A tab's id is its kind, a panel's is one of several on another extension's page.
        if (foreign
            || matches!(
                s.point.as_str(),
                "space.tab" | "settings.section" | "modal" | "sidebar.tab"
            ))
            && s.id.is_none()
        {
            return Err(format!("{MANIFEST}: a {} surface needs an `id`", s.point));
        }
        let in_space = s.point == "space" || s.point.starts_with("space.");
        match (&s.space, in_space) {
            (Some(space), true) if !ours(space) => {
                return Err(format!(
                    "{MANIFEST}: {at}: its `space` is `{id}` or `{id}.<name>`, not `{space}`"
                ))
            }
            (None, true) => {
                return Err(format!(
                    "{MANIFEST}: {at}: a space's surface names its `space`"
                ))
            }
            (Some(_), false) => {
                return Err(format!(
                    "{MANIFEST}: {at}: only a space's surfaces have a `space`"
                ))
            }
            _ => {}
        }
        let center = s.center.as_deref().unwrap_or("hidden");
        if s.point == "space" {
            if !["hidden", "minimized", "chat"].contains(&center) {
                return Err(format!(
                    "{MANIFEST}: {at}: `center` is hidden, minimized or chat, not `{center}`"
                ));
            }
        } else if s.center.is_some() || (s.icon.is_some() && s.point != "sidebar.tab") {
            return Err(format!(
                "{MANIFEST}: {at}: `center` is a space's (`point = \"space\"`), and `icon` a \
                 space's or a sidebar tab's"
            ));
        }
        match (&s.page, s.point == "space" && center == "chat") {
            (Some(page), false) => {
                if !safe_relative(page) || !page.ends_with(".html") {
                    return Err(format!(
                        "{MANIFEST}: {at}: its page `{page}` is an `.html` file under ui/"
                    ));
                }
            }
            (Some(_), true) => {
                return Err(format!(
                    "{MANIFEST}: {at}: a space whose centre is the conversation has no page"
                ))
            }
            (None, false) => return Err(format!("{MANIFEST}: {at} has no `page`")),
            (None, true) => {}
        }
        if let Some(Title::ByLocale(titles)) = &s.title {
            if titles.is_empty() || titles.keys().any(|l| l != "en" && l != "zh-CN") {
                return Err(format!(
                    "{MANIFEST}: {at}: a title by locale has `en` and `zh-CN` keys"
                ));
            }
        }
        if let Some(icon) = &s.icon {
            if icon.is_empty()
                || !icon
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
            {
                return Err(format!("{MANIFEST}: {at}: `{icon}` is not a glyph name"));
            }
        }
        if s.point == "details.panel" {
            if s.kinds.is_empty() {
                return Err(format!(
                    "{MANIFEST}: {at}: a details panel lists the `kinds` it draws"
                ));
            }
            for kind in &s.kinds {
                if !kind
                    .strip_prefix(&format!("{id}."))
                    .is_some_and(valid_dotted)
                {
                    return Err(format!(
                        "{MANIFEST}: {at}: the kind `{kind}` is `{id}.<name>`: a package draws its own items"
                    ));
                }
            }
        } else if !s.kinds.is_empty() {
            return Err(format!("{MANIFEST}: {at}: `kinds` are a details panel's"));
        }
        if s.wide && s.point != "modal" && !foreign {
            return Err(format!(
                "{MANIFEST}: {at}: `wide` is a modal's, or a panel's on another extension's page"
            ));
        }
        let scope = s.space.as_deref().unwrap_or("");
        if !seen.insert((s.point.clone(), scope.to_string(), s.id().to_string())) {
            return Err(format!("{MANIFEST}: {at} is declared twice"));
        }
        // One sidebar and one secondary panel per space.
        if matches!(s.point.as_str(), "space.sidebar" | "space.secondary")
            && !seen.insert((s.point.clone(), scope.to_string(), String::new()))
        {
            return Err(format!("{MANIFEST}: a space has one {} surface", s.point));
        }
        if s.point == "space" {
            spaces.insert(scope.to_string());
        }
    }
    // A view of the centre is drawn for the package's own spaces only: its frame reaches no other.
    if surfaces.iter().any(|s| s.point == "conversation.view") && spaces.is_empty() {
        return Err(format!(
            "{MANIFEST}: a `conversation.view` surface is drawn beside the conversation of the \
             package's own spaces, and it has no `point = \"space\"` surface"
        ));
    }
    for s in surfaces.iter().filter(|s| s.point.starts_with("space.")) {
        let space = s.space.as_deref().unwrap_or("");
        if !spaces.contains(space) {
            return Err(format!(
                "{MANIFEST}: the {} surface `{}` is in the space `{space}`, which has no `point = \"space\"` surface",
                s.point,
                s.id()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// The rule `@harnix/ext-sdk`'s `admits` holds too: both read the same cases.
    #[test]
    fn admits_agrees_with_the_shared_vectors() {
        let vectors: serde_json::Value = serde_json::from_str(include_str!("../tests/vectors/admits.json")).unwrap();
        let cases = vectors["cases"].as_array().unwrap();
        assert!(cases.len() >= 10);
        for case in cases {
            let calls = case["calls"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_string()).collect();
            let interface = Interface { calls, ..Interface::default() };
            let got = admits(case["ext"].as_str().unwrap(), &interface, case["name"].as_str().unwrap(), case["topic"].as_bool().unwrap());
            assert_eq!(got, case["admits"].as_bool().unwrap(), "{case}");
        }
    }

    use super::*;

    fn surface(toml: &str) -> Surface {
        toml::from_str(toml).unwrap()
    }

    const ID: &str = "acme.notes";

    #[test]
    fn who_runs_in_frames() {
        let plain = Interface::default();
        let isolated = Interface {
            isolate: true,
            ..Interface::default()
        };
        assert!(runs_in_frames(Trust::Store, &plain, true));
        assert!(runs_in_frames(Trust::Unsigned, &plain, true));
        assert!(!runs_in_frames(Trust::Trusted, &plain, true));
        assert!(runs_in_frames(Trust::Trusted, &isolated, true));
        // A trusted package with nothing to run in the page has only its frames.
        assert!(runs_in_frames(Trust::Trusted, &plain, false));
    }

    #[test]
    fn a_frame_reaches_its_own_names_and_what_its_calls_list() {
        let interface = Interface {
            calls: vec![
                "harnix.sessions.list".into(),
                "topic:harnix.session.tasks".into(),
            ],
            ..Interface::default()
        };
        assert!(admits(ID, &interface, "acme.notes.list", false));
        assert!(admits(ID, &interface, "acme.notes.changes", true));
        assert!(admits(ID, &interface, "harnix.sessions.list", false));
        assert!(admits(ID, &interface, "harnix.session.tasks", true));
        assert!(!admits(ID, &interface, "harnix.session.tasks", false));
        assert!(!admits(ID, &interface, "harnix.sessions.list", true));
        assert!(!admits(ID, &interface, "acme.other.list", false));
        assert!(!admits(ID, &interface, "acme.notesx.list", false));
    }

    #[test]
    fn a_good_set_of_surfaces_checks() {
        let surfaces = vec![
            surface("point = \"space\"\nspace = \"acme.notes\"\npage = \"board.html\"\ntitle = { en = \"Notes\", zh-CN = \"笔记\" }"),
            surface("point = \"space.sidebar\"\nspace = \"acme.notes\"\npage = \"side.html\""),
            surface("point = \"space.tab\"\nid = \"info\"\nspace = \"acme.notes\"\npage = \"tab.html\""),
            surface("point = \"space.secondary\"\nspace = \"acme.notes\"\npage = \"more.html\""),
            surface("point = \"space\"\nspace = \"acme.notes.chat\"\ncenter = \"chat\""),
            surface("point = \"details.panel\"\npage = \"item.html\"\nkinds = [\"acme.notes.note\"]"),
            surface("point = \"settings.section\"\nid = \"notes\"\npage = \"settings.html\""),
            surface("point = \"home.card\"\npage = \"card.html\""),
            surface("point = \"modal\"\nid = \"edit\"\npage = \"edit.html\"\nwide = true"),
            surface("point = \"sidebar.tab\"\nid = \"board\"\npage = \"tab.html\"\nicon = \"file\"\norder = 5"),
            surface("point = \"conversation.view\"\npage = \"view.html\""),
            surface("point = \"harnix-app.home.panels\"\nid = \"notes\"\npage = \"panel.html\"\nwide = true"),
        ];
        check(
            ID,
            &Interface {
                calls: vec!["harnix.sessions.list".into()],
                ..Interface::default()
            },
            &surfaces,
        )
        .unwrap();
    }

    #[test]
    fn a_surface_may_name_a_point_another_extension_defines() {
        assert!(is_extension_point("harnix-app.home.panels"));
        assert!(is_extension_point("flow.task.badge"));
        // The kernel's own, and a name that is not one.
        assert!(!is_extension_point("home.card"));
        assert!(!is_extension_point("flow.block"));
        assert!(!is_extension_point("panels"));
        assert!(!is_extension_point("a..b"));
        let one = |toml: &str| check(ID, &Interface::default(), &[surface(toml)]).unwrap_err();
        assert!(one("point = \"harnix-app.home.panels\"\npage = \"a.html\"").contains("needs an `id`"));
        assert!(one("point = \"harnix-app.home.panels\"\nid = \"a\"").contains("no `page`"));
        assert!(one("point = \"harnix-app.home.panels\"\nid = \"a\"\npage = \"a.html\"\nicon = \"file\"").contains("`icon`"));
        assert!(one("point = \"harnix-app.home.panels\"\nid = \"a\"\npage = \"a.html\"\nspace = \"acme.notes\"").contains("only a space's"));
        assert!(one("point = \"session.action\"\npage = \"a.html\"").contains("one of"));
        assert!(one("point = \"sidebar.tab\"\npage = \"a.html\"").contains("needs an `id`"));
        assert!(one("point = \"conversation.view\"\npage = \"a.html\"").contains("no `point = \"space\"` surface"));
    }

    #[test]
    fn what_does_not_check_says_why() {
        let one = |toml: &str| check(ID, &Interface::default(), &[surface(toml)]).unwrap_err();
        assert!(one("point = \"flow.block\"\npage = \"a.html\"").contains("one of"));
        assert!(one("point = \"home.card\"\npage = \"../a.html\"").contains("under ui/"));
        assert!(one("point = \"home.card\"\npage = \"a.js\"").contains(".html"));
        assert!(one("point = \"home.card\"").contains("no `page`"));
        assert!(one("point = \"modal\"\npage = \"a.html\"").contains("needs an `id`"));
        assert!(one("point = \"space\"\npage = \"a.html\"").contains("names its `space`"));
        assert!(
            one("point = \"space\"\nspace = \"other.package\"\npage = \"a.html\"")
                .contains("`acme.notes` or")
        );
        assert!(
            one("point = \"home.card\"\nspace = \"acme.notes\"\npage = \"a.html\"")
                .contains("only a space's")
        );
        assert!(one(
            "point = \"space\"\nspace = \"acme.notes\"\npage = \"a.html\"\ncenter = \"sideways\""
        )
        .contains("hidden, minimized or chat"));
        assert!(one(
            "point = \"space\"\nspace = \"acme.notes\"\ncenter = \"chat\"\npage = \"a.html\""
        )
        .contains("has no page"));
        assert!(one(
            "point = \"space.tab\"\nid = \"t\"\nspace = \"acme.notes\"\npage = \"a.html\""
        )
        .contains("has no `point = \"space\"`"));
        assert!(one("point = \"details.panel\"\npage = \"a.html\"").contains("`kinds`"));
        assert!(
            one("point = \"details.panel\"\npage = \"a.html\"\nkinds = [\"other.kind\"]")
                .contains("its own items")
        );
        assert!(one("point = \"home.card\"\npage = \"a.html\"\nwide = true").contains("a modal's"));
        assert!(
            one("point = \"home.card\"\npage = \"a.html\"\ntitle = { fr = \"x\" }")
                .contains("`en` and `zh-CN`")
        );
        let twice = check(
            ID,
            &Interface::default(),
            &[
                surface("point = \"home.card\"\npage = \"a.html\""),
                surface("point = \"home.card\"\npage = \"b.html\""),
            ],
        )
        .unwrap_err();
        assert!(twice.contains("declared twice"), "{twice}");
        let calls = |entry: &str| {
            check(
                ID,
                &Interface {
                    calls: vec![entry.into()],
                    ..Interface::default()
                },
                &[],
            )
            .unwrap_err()
        };
        assert!(calls("acme.notes.list").contains("needs no entry"));
        assert!(calls("packages.uninstall").contains("the shell's own"));
        assert!(calls("harnix.topics.subscribe").contains("the shell's own"));
        assert!(calls("topic:settings.changed").contains("the shell's own"));
        // Beyond the shell's own, what a frame is given is the router's to narrow, row by row.
        check(
            ID,
            &Interface {
                calls: ["harnix.sessions.list", "engine.session.get", "harnix.session.create", "topic:harnix.spaces"].map(String::from).to_vec(),
                ..Interface::default()
            },
            &[],
        )
        .unwrap();
    }
}
