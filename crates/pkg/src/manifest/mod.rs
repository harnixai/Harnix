//! `harnix-ext.toml`: what an extension package is, and what it asks for.
//!
//! Read strictly. Everything a package may have is a section or a field below; anything else
//! is refused with its name, because a manifest is also what the installer shows a person, and a
//! line nothing reads is a line that person was shown for nothing — or a capability somebody
//! believes was granted.
//!
//! ```toml
//! [extension]
//! id = "acme.showcase"          # <publisher>.<name>; dot-separated lowercase segments
//! version = "0.1.0"
//! harnix_api = 3                # the extension interface's major version
//! title = "Showcase"            # optional
//! publisher = "acme"            # the id's first segment
//! description = "…"             # optional
//!
//! [capabilities]                # nothing unless written
//! net = ["api.example.com"]     # hosts `http-request` may reach, exactly
//! env = ["SHOWCASE_TOKEN"]      # what `secret` may read
//! storage_mb = 1                # the key-value store's ceiling
//! calls = ["harnix.session.create", "topic:harnix.sessions.status"]
//!                               # what it may call (methods) and subscribe to (`topic:<name>`) as
//!                               # `ext:<id>`; its own `<id>.*` needs no entry
//! fs = ["${data}", "${project}"]# ${data} read-write; ${project} read-only, tool calls only
//!
//! [[component]]                 # at most one
//! name = "tools"                # wasm/<name>.<engine fingerprint>.cwasm
//! world = "harnix:ext/tools-ext@3.0.0"   # or harnix:ext/backend-ext@3.0.0
//! memory_mb = 64
//! timeout_ms = 30000
//!
//! [[tool]]                      # every tool the component provides, and only those: what the
//! name = "echo"                 #   installer shows is what the host registers (`ext__<id>__<name>`),
//! description = "Echo a text"   #   and `harnix-pack build` checks the component lists the same
//! doc = "…"                     # optional: the long usage guide, fetched on demand
//! read_only = true              # optional, false: declared for scheduling only
//! concurrency_safe = true       # optional, false
//! [tool.input_schema]           # JSON Schema of its input, an object
//! type = "object"
//!
//! [events]                      # what its `events` export is offered (when it has one): tool calls; `on` names turn events
//! tools = "own"                 # own (the default): its own tools' calls; all: every tool call
//!
//! [[method]]                    # <id>.<name>, answered by the backend (`backend-ext` only)
//! name = "notes.add"
//! subject = "device"            # who may call it: device (the default), extension, kernel, or a list
//! description = "…"             # optional
//! [method.params]               # optional: JSON Schema the params are checked against
//! type = "object"
//! required = ["text"]
//!
//! [[topic]]                     # <id>.<name>, published by the backend (`backend-ext` only)
//! name = "notes"
//!
//! [[route]]                     # an inbound HTTP request, answered by the backend as
//! name = "github"               #   `route:<name>` (`backend-ext` only); anyone who can reach this
//! path = "/hooks/github"        #   process may send it, so the installer is told: served at
//! methods = ["POST"]            #   /ext/<id>/route<path>, anonymous, only these methods
//! max_body_kb = 64              #   (default POST, 64): a larger body is refused unread
//!
//! [[space]]                     # a backend space: where its sessions land
//! id = "acme.showcase"          # the package's id, or `<id>.<name>`
//! scene = "harnix"              # optional: the scene a new session starts in
//! instance = "main"           # optional
//!
//! [config]                      # host.config(): defaults, set over by the profile
//! greeting = "hello"
//!
//! [[ui]]                        # ES modules under ui/, as a package's [[ui]]: run in the page,
//! point = "home.card"           # a trusted publisher's only
//! module = "showcase.js"
//! api_version = 5
//!
//! [interface]                   # the interface in isolated frames (`surface.rs`)
//! calls = ["harnix.sessions.list"]   # beyond <id>.*, what a frame may call
//!
//! [[surface]]                   # a region of the shell a frame fills
//! point = "space"
//! space = "acme.showcase"
//! page = "frame/board.html"     # under ui/
//!
//! [agent]                       # agent/ (an Agix package) goes into these instances
//! install_into = ["main"]
//!
//! [[inline.tool_row]]           # what the shell draws for it inline, from here alone: tool rows,
//! tool = "echo"                 #   cards in the flow, commands, how its space groups sessions
//! title = "Echo · {input.text}" #   (`inline.rs`)
//! ```

use serde::Deserialize;
use serde_json::Value;

use crate::inline::Inline;
pub use crate::surface::{Interface, Surface, Title};

mod check;
mod net_local;
mod parse;
mod tools;
#[cfg(test)]
mod tests;

pub use net_local::local_host;
pub use parse::{overrides_for, safe_relative, toml_to_json};
pub(crate) use parse::{valid_dotted, valid_name};
pub use tools::Tool;
use parse::valid_version;

/// The extension interface this build implements: `[extension] harnix_api`.
pub const HARNIX_API: u32 = 3;

/// The oldest `harnix_api` this build still installs: the first number after the last breaking
/// change (3 renamed `[app]` to `[extension]`), so a package written for any number in
/// `HARNIX_API_MIN..=HARNIX_API` loads (harnix-ext.md §16).
pub const HARNIX_API_MIN: u32 = 3;

/// The oldest `[[ui]] api_version` this build loads; the newest is `CONTRIB_API_VERSION`. 4 and 5
/// only added to 3, so a module written for 3 runs as before.
pub use harnix_contract::CONTRIB_API_MIN;

/// Whether `n` is in `min..=cur`.
pub fn in_range(n: u32, min: u32, cur: u32) -> bool {
    (min..=cur).contains(&n)
}

/// Whether a package written for extension interface `n` installs here.
pub fn supports_harnix_api(n: u32) -> bool {
    in_range(n, HARNIX_API_MIN, HARNIX_API)
}

pub(crate) fn api_range_text(min: u32, cur: u32) -> String {
    if min == cur { cur.to_string() } else { format!("{min} to {cur}") }
}

/// The file name, at the package's root.
pub const MANIFEST: &str = "harnix-ext.toml";

/// The sections a manifest may have.
const SECTIONS: &[&str] = &[
    "extension",
    "capabilities",
    "component",
    "sidecar",
    "tool",
    "config",
    "ui",
    "agent",
    "method",
    "topic",
    "space",
    "inline",
    "interface",
    "surface",
    "backend",
    "events",
    "route",
];

/// The capabilities there are.
const CAPABILITIES: &[&str] = &["net", "env", "storage_mb", "calls", "fs"];

#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub package: PackageMeta,
    pub sidecars: Vec<Sidecar>,
    pub capabilities: Capabilities,
    pub component: Option<Component>,
    /// `[[tool]]`: every tool the component provides.
    pub tools: Vec<Tool>,
    /// `[config]`, as JSON.
    pub config: Value,
    pub ui: Vec<UiEntry>,
    pub agent: Agent,
    pub methods: Vec<Method>,
    pub topics: Vec<Topic>,
    pub spaces: Vec<Space>,
    /// `[inline]`: what the shell draws for it, declared.
    pub inline: Inline,
    /// `[interface]`: how the interface runs in frames, and what they may reach.
    pub interface: Interface,
    /// `[[surface]]`: the regions of the shell its frames fill.
    pub surfaces: Vec<Surface>,
    /// `[backend]`: whether its backend stays up, or is let go while idle.
    pub backend: Backend,
    /// `[events]`: which tool calls its `events` export is offered.
    pub events: Events,
    /// `[[route]]`: the inbound HTTP its backend answers.
    pub routes: Vec<Route>,
}

/// The methods a `[[route]]` may take.
pub const ROUTE_METHODS: &[&str] = &["GET", "POST", "PUT", "PATCH", "DELETE"];

/// The most routes a package may declare.
pub const MAX_ROUTES: usize = 16;

/// The largest body a `[[route]]` may ask to be given, in KiB.
pub const MAX_ROUTE_BODY_KB: u32 = 1024;

/// One `[[route]]`: an inbound HTTP request the backend answers as `route:<name>`
/// (`harnix:ext@3.2.0`). The request carries no Harnix credential, so the backend is told its
/// subject is anonymous; what it may do about it is up to the backend, which is why the installer
/// is shown the route.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub name: String,
    /// Where it is served, under `/ext/<id>/route`: `/` and segments of letters, digits and
    /// `-_.~`.
    pub path: String,
    /// The methods it answers; a request by another is refused before the backend hears of it.
    #[serde(default = "default_route_methods")]
    pub methods: Vec<String>,
    /// The largest body it takes: a request that says it is larger, or turns out to be, is refused.
    #[serde(default = "default_route_body_kb")]
    pub max_body_kb: u32,
}

fn default_route_methods() -> Vec<String> {
    vec!["POST".to_string()]
}

fn default_route_body_kb() -> u32 {
    64
}

/// The method name the backend's `handle` is called with for the route `name`.
pub fn route_method(name: &str) -> String {
    format!("route:{name}")
}

/// What `[events] tools` may say: the calls of the package's own tools only, or every tool
/// call of every session (by name, with its input) — which is a capability, disclosed.
pub const EVENT_SCOPES: &[&str] = &["own", "all"];

/// The turn events a package may ask for with `[events] on`.
pub const TURN_EVENTS: &[&str] = &["turn.started", "turn.settled"];

/// The event a package may ask for with `[events] on` that is a gate, not a notification
/// (`harnix:ext@3.2.0`): what is said in a session of its own spaces, offered before the model
/// sees it, to observe or to refuse.
pub const PROMPT_EVENT: &str = "prompt.before";

/// The topic the host watches to learn of turns; a package that asks for turn events must be
/// allowed to subscribe to it, since the host does it in the package's name.
pub const TURN_TOPIC: &str = "topic:harnix.sessions.status";

/// `[events]`: which tool calls a component's `events` export is offered (`tool.before`), and
/// which turn events of its own space's sessions.
///
/// By default, `own`: only the calls of its own tools. Anything more is what a person installing
/// it has to be told, because seeing another tool's input is seeing what the session does with it
/// — the commands it runs, the files it writes. `on` lists the turn events it wants: they say
/// that a turn of one of its own space's sessions started or settled, nothing of its content.
/// `prompt.before` is the exception, and a capability: it is offered the words said in its own
/// spaces' sessions, and may refuse them (never rewrite them).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Events {
    #[serde(default = "default_event_scope")]
    pub tools: String,
    #[serde(default)]
    pub on: Vec<String>,
}

impl Default for Events {
    fn default() -> Self {
        Self {
            tools: default_event_scope(),
            on: Vec::new(),
        }
    }
}

impl Events {
    /// Offered every tool call, not only its own tools'.
    pub fn all(&self) -> bool {
        self.tools == EVENT_SCOPES[1]
    }

    /// Whether it asked for any turn event.
    pub fn wants_turns(&self) -> bool {
        self.on.iter().any(|e| TURN_EVENTS.contains(&e.as_str()))
    }

    /// Whether it asked to be offered what is said in its own spaces' sessions ([`PROMPT_EVENT`]).
    pub fn wants_prompt(&self) -> bool {
        self.wants(PROMPT_EVENT)
    }

    /// Whether it asked for the turn event `event`.
    pub fn wants(&self, event: &str) -> bool {
        self.on.iter().any(|e| e == event)
    }
}

fn default_event_scope() -> String {
    EVENT_SCOPES[0].to_string()
}

/// One `[[method]]`: `<id>.<name>`, answered by the backend's `handle`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Method {
    pub name: String,
    /// A Flow role alone, or one or more of `device`, `extension`, `kernel`. The package itself always
    /// may (its tools reach their backend that way).
    #[serde(default = "default_subject")]
    pub subject: Subjects,
    /// Require a live grant for this program on the run's project.
    #[serde(default)]
    pub flow_sidecar: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// JSON Schema its params are checked against before the backend sees them, written as TOML.
    #[serde(default)]
    pub params: Option<toml::Value>,
}

/// `subject = "device"` or `subject = ["device", "extension"]`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Subjects {
    One(String),
    Many(Vec<String>),
}

impl Subjects {
    pub fn names(&self) -> Vec<&str> {
        match self {
            Subjects::One(s) => vec![s.as_str()],
            Subjects::Many(v) => v.iter().map(String::as_str).collect(),
        }
    }
}

fn default_subject() -> Subjects {
    Subjects::One("device".into())
}

/// Who a method may be declared for.
pub const SUBJECTS: &[&str] = &["device", "extension", "kernel", "flow_gate", "flow_step"];

/// One `[[topic]]`: `<id>.<name>`, whole values the backend publishes (`host.publish`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Topic {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

/// One `[[space]]`: a backend space, where the sessions created in it land. What it looks like is
/// the interface module's (a `space` contribution of the same id).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Space {
    /// The package's id, or `<id>.<name>`.
    pub id: String,
    #[serde(default)]
    pub scene: Option<String>,
    #[serde(default)]
    pub instance: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageMeta {
    pub id: String,
    pub version: String,
    pub harnix_api: u32,
    #[serde(default)]
    pub title: Option<String>,
    pub publisher: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    #[serde(default)]
    pub net: Vec<String>,
    #[serde(default)]
    pub env: Vec<String>,
    #[serde(default)]
    pub storage_mb: u32,
    #[serde(default)]
    pub calls: Vec<String>,
    #[serde(default)]
    pub fs: Vec<String>,
}

/// The world of a component that gives tools, by the name a manifest writes. The `@3.0.0` is the
/// base of the WIT package (`wit/ext.wit`), which a component built against any later 3.x links
/// to: it stays while the major version does.
pub const WORLD_TOOLS: &str = "harnix:ext/tools-ext@3.0.0";

/// The world of a component with a resident backend, by the name a manifest writes.
pub const WORLD_BACKEND: &str = "harnix:ext/backend-ext@3.0.0";

/// The two worlds a component may implement, by the names a manifest writes.
pub const WORLDS: &[&str] = &[WORLD_TOOLS, WORLD_BACKEND];

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    pub name: String,
    pub world: String,
    #[serde(default = "default_memory_mb")]
    pub memory_mb: u32,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
}

/// How a backend is kept: `always` up while the package runs, or `on-demand` — stopped once
/// idle for `idle_secs` with nothing holding it (no subscription, no timer, no call), and started
/// again by the next call.
pub const RESIDENT: &[&str] = &["always", "on-demand"];
/// `idle_secs` unless the manifest says.
pub const DEFAULT_IDLE_SECS: u64 = 600;
/// The shortest `idle_secs` a manifest may ask for: a backend started and stopped more often than
/// this costs more than it saves.
pub const MIN_IDLE_SECS: u64 = 60;
pub const MAX_IDLE_SECS: u64 = 86_400;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backend {
    #[serde(default = "default_resident")]
    pub resident: String,
    #[serde(default = "default_idle_secs")]
    pub idle_secs: u64,
}

impl Default for Backend {
    fn default() -> Self {
        Self {
            resident: default_resident(),
            idle_secs: DEFAULT_IDLE_SECS,
        }
    }
}

impl Backend {
    pub fn on_demand(&self) -> bool {
        self.resident == RESIDENT[1]
    }
}

fn default_resident() -> String {
    RESIDENT[0].to_string()
}

fn default_idle_secs() -> u64 {
    DEFAULT_IDLE_SECS
}

fn default_memory_mb() -> u32 {
    64
}

fn default_timeout_ms() -> u64 {
    30_000
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiEntry {
    pub point: String,
    /// Under the package's `ui/`.
    pub module: String,
    pub api_version: u32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Agent {
    /// `main`, or the id of an instance that exists when the package is installed.
    #[serde(default = "default_install_into")]
    pub install_into: Vec<String>,
}

impl Default for Agent {
    fn default() -> Self {
        Self {
            install_into: default_install_into(),
        }
    }
}

fn default_install_into() -> Vec<String> {
    vec!["main".to_string()]
}

/// What the manifest says, in a sentence for whoever is installing it.
pub type Error = String;



/// A native executable distributed with the app. The manifest pins its bytes even in development.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sidecar {
    pub id: String,
    pub mode: String,
    pub project: String,
    pub target: Vec<SidecarTarget>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SidecarTarget {
    pub platform: String,
    pub path: String,
    pub sha256: String,
}

impl Sidecar {
    pub fn current(&self) -> Option<&SidecarTarget> {
        let target = format!("{}-apple-darwin", std::env::consts::ARCH);
        self.target.iter().find(|t| cfg!(target_os = "macos") && t.platform == target)
    }
}
