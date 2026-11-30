//! What a parsed manifest is held to: names, versions, capabilities, the component, the backend's
//! declarations, the interface and `[inline]`.

use super::{valid_version, safe_relative, Error, Manifest, *};

impl Manifest {
    pub(super) fn check(&self) -> Result<(), Error> {
        let package = &self.package;
        if !crate::valid_id(&package.id) || !package.id.contains('.') {
            return Err(format!(
                "{MANIFEST}: `{}` is not a package id: `<publisher>.<name>`, dot-separated \
                 segments of lowercase letters, digits and `-`, each starting with a letter",
                package.id
            ));
        }
        if package.id.split('.').next() != Some(package.publisher.as_str()) {
            return Err(format!(
                "{MANIFEST}: the publisher `{}` is not the id's first segment (`{}`)",
                package.publisher, package.id
            ));
        }
        if !valid_version(&package.version) {
            return Err(format!(
                "{MANIFEST}: `{}` is not a version: `x.y.z`, with an optional `-<pre-release>`",
                package.version
            ));
        }
        if !supports_harnix_api(package.harnix_api) {
            return Err(format!(
                "{MANIFEST}: `harnix_api = {}`, and this Harnix implements {}",
                package.harnix_api,
                api_range_text(HARNIX_API_MIN, HARNIX_API)
            ));
        }
        let caps = &self.capabilities;
        for host in &caps.net {
            if host.is_empty() || host.contains(['/', ':', '@', '*', ' ']) {
                return Err(format!(
                    "{MANIFEST}: `net` lists hosts, exactly (`api.example.com`), and `{host}` is not one"
                ));
            }
        }
        for name in &caps.env {
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Err(format!(
                    "{MANIFEST}: `{name}` in `env` is not an environment variable name"
                ));
            }
        }
        for entry in &caps.calls {
            let name = entry.strip_prefix("topic:").unwrap_or(entry);
            if !valid_dotted(name) {
                return Err(format!(
                    "{MANIFEST}: `{entry}` in `calls` is not a method name, or `topic:` and a topic's"
                ));
            }
        }
        // What is written under ${data} counts toward `storage_mb`: with none, it could write nothing.
        if caps.storage_mb == 0 && caps.fs.iter().any(|p| p.starts_with("${data}")) {
            return Err(format!(
                "{MANIFEST}: `fs` grants ${{data}}, and its files count toward `storage_mb`, which is 0"
            ));
        }
        // The grants themselves are checked when the VM starts (`harnix-pkg-vm`); the anchors here.
        for path in &caps.fs {
            if !(path.starts_with("${data}") || path.starts_with("${project}")) {
                return Err(format!(
                    "{MANIFEST}: `{path}` in `fs` must start with ${{data}} (the package's own \
                     directory) or ${{project}} (the calling session's, read-only)"
                ));
            }
        }
        if let Some(c) = &self.component {
            if !valid_name(&c.name) {
                return Err(format!(
                    "{MANIFEST}: the component's name `{}` is lowercase letters, digits and `-`",
                    c.name
                ));
            }
            if !WORLDS.contains(&c.world.as_str()) {
                return Err(format!(
                    "{MANIFEST}: the component's world is one of {}, not `{}`",
                    WORLDS.join(", "),
                    c.world
                ));
            }
            if !(1..=4096).contains(&c.memory_mb) {
                return Err(format!("{MANIFEST}: `memory_mb` is 1 to 4096"));
            }
            if !(100..=600_000).contains(&c.timeout_ms) {
                return Err(format!("{MANIFEST}: `timeout_ms` is 100 to 600000"));
            }
        }
        self.check_tools()?;
        for entry in &self.ui {
            if !in_range(entry.api_version, CONTRIB_API_MIN, harnix_contract::CONTRIB_API_VERSION) {
                return Err(format!(
                    "{MANIFEST}: the interface module `{}` is for contribution API {}, and this \
                     Harnix loads {}",
                    entry.module,
                    entry.api_version,
                    api_range_text(CONTRIB_API_MIN, harnix_contract::CONTRIB_API_VERSION)
                ));
            }
            if !safe_relative(&entry.module) || !entry.module.ends_with(".js") {
                return Err(format!(
                    "{MANIFEST}: the interface module `{}` is a `.js` file under ui/",
                    entry.module
                ));
            }
        }
        let backend = self.component.as_ref().is_some_and(|c| c.world == WORLDS[1]);
        if !RESIDENT.contains(&self.backend.resident.as_str()) {
            return Err(format!(
                "{MANIFEST}: `[backend] resident` is one of {}, not `{}`",
                RESIDENT.join(", "),
                self.backend.resident
            ));
        }
        if !(MIN_IDLE_SECS..=MAX_IDLE_SECS).contains(&self.backend.idle_secs) {
            return Err(format!(
                "{MANIFEST}: `[backend] idle_secs` is {MIN_IDLE_SECS} to {MAX_IDLE_SECS}, not {}",
                self.backend.idle_secs
            ));
        }
        if !backend && self.backend != Backend::default() {
            return Err(format!(
                "{MANIFEST}: `[backend]` is a backend's: the component's world is `{}`",
                WORLDS[1]
            ));
        }
        if !EVENT_SCOPES.contains(&self.events.tools.as_str()) {
            return Err(format!(
                "{MANIFEST}: `[events] tools` is one of {}, not `{}`",
                EVENT_SCOPES.join(", "),
                self.events.tools
            ));
        }
        let known = |e: &str| TURN_EVENTS.contains(&e) || e == PROMPT_EVENT;
        if let Some(unknown) = self.events.on.iter().find(|e| !known(e.as_str())) {
            return Err(format!(
                "{MANIFEST}: `[events] on` lists events of its own spaces' sessions, one of {}, not `{unknown}`",
                TURN_EVENTS.iter().chain([&PROMPT_EVENT]).copied().collect::<Vec<_>>().join(", ")
            ));
        }
        if self.events.wants_turns() && !self.capabilities.calls.iter().any(|c| c == TURN_TOPIC) {
            return Err(format!(
                "{MANIFEST}: `[events] on` is told of turns through the session status, which the host \
                 watches in the package's name: `[capabilities] calls` must list `{TURN_TOPIC}`"
            ));
        }
        if self.component.is_none() && self.events != Events::default() {
            return Err(format!(
                "{MANIFEST}: `[events]` is a component's: it says what its `events` export is offered"
            ));
        }
        if !backend && (!self.methods.is_empty() || !self.topics.is_empty()) {
            return Err(format!(
                "{MANIFEST}: `[[method]]` and `[[topic]]` are a backend's: the component's world is \
                 `{}`",
                WORLDS[1]
            ));
        }
        let mut names = std::collections::BTreeSet::new();
        for m in &self.methods {
            if !valid_dotted(&m.name) || !names.insert(format!("method {}", m.name)) {
                return Err(format!(
                    "{MANIFEST}: the method `{}` is a unique dot-separated name of letters, digits, \
                     `_` and `-`",
                    m.name
                ));
            }
            let subjects = m.subject.names();
            if subjects.is_empty() || subjects.iter().any(|s| !SUBJECTS.contains(s)) {
                return Err(format!(
                    "{MANIFEST}: the method `{}`'s `subject` is one or more of {}",
                    m.name,
                    SUBJECTS.join(", ")
                ));
            }
            if let Some(params) = &m.params {
                let schema = toml_to_json(params);
                if !schema.is_object() || jsonschema::meta::validate(&schema).is_err() {
                    return Err(format!(
                        "{MANIFEST}: the method `{}`'s `params` is not a JSON Schema",
                        m.name
                    ));
                }
            }
        }
        for t in &self.topics {
            if !valid_dotted(&t.name) || !names.insert(format!("topic {}", t.name)) {
                return Err(format!(
                    "{MANIFEST}: the topic `{}` is a unique dot-separated name of letters, digits, \
                     `_` and `-`",
                    t.name
                ));
            }
        }
        for space in &self.spaces {
            let id = &package.id;
            let ours = space.id == *id
                || space
                    .id
                    .strip_prefix(&format!("{id}."))
                    .is_some_and(valid_name);
            if !ours || !names.insert(format!("space {}", space.id)) {
                return Err(format!(
                    "{MANIFEST}: the space `{}` is `{id}` or `{id}.<name>`, once",
                    space.id
                ));
            }
        }
        crate::surface::check(&package.id, &self.interface, &self.surfaces)?;
        for target in &self.agent.install_into {
            if target.is_empty() || target.contains(['/', ' ']) {
                return Err(format!(
                    "{MANIFEST}: `{target}` in `install_into` is not an instance id"
                ));
            }
        }
        self.inline.check(self)
    }
}
