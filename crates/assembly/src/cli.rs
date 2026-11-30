//! The command line, and the profile it adjusts.

use std::ffi::OsString;
use std::net::IpAddr;
use std::path::PathBuf;

use clap::{CommandFactory, FromArgMatches, Parser};
use harnix_instance::EngineProfile;

use crate::profile::Profile;

#[derive(clap::Subcommand, Debug)]
pub(crate) enum Command {
    /// Work with the interface this binary carries.
    #[command(subcommand)]
    Ui(UiCommand),
    /// For the person developing a product: what this binary would do, said without starting it.
    #[command(subcommand)]
    Dev(DevCommand),
    /// Serve one Agix engine on a unix socket, as a daemon instance.
    ///
    /// What a `spawn` instance runs: this binary links Agix already, so the
    /// daemon is the same build and speaks the same protocol. Not for
    /// starting by hand, though nothing stops it. Boxed: it is far larger than the other.
    #[command(hide = true)]
    Daemon(Box<DaemonCommand>),
}

#[derive(clap::Args, Debug)]
pub(crate) struct DaemonCommand {
    #[arg(long)]
    pub data_root: PathBuf,
    #[arg(long)]
    pub socket: PathBuf,
    #[arg(long, default_value_t = EngineProfile::default().scene)]
    pub scene: String,
    #[arg(long, value_delimiter = ',')]
    pub scenes: Vec<String>,
    #[arg(long, default_value_t = EngineProfile::default().model)]
    pub model: String,
    /// Each of these four, given, is fixed over the engine's settings files; not given, the
    /// settings say.
    #[arg(long)]
    pub max_tokens: Option<u32>,
    #[arg(long)]
    pub session_cap: Option<usize>,
    /// How long a session may sit idle before its runner is let go, in seconds (the profile's
    /// `session_idle_timeout_secs`; the flag keeps the name Agix's daemon gives it).
    #[arg(long)]
    pub session_idle_timeout: Option<u64>,
    /// How long a permission ask waits for a person, in seconds (`permission_prompt_timeout_secs`).
    #[arg(long)]
    pub permission_prompt_timeout: Option<u64>,
    /// Where the providers' keys are: `file:<path>` or `keychain:<service>`, the spawning
    /// product's store.
    #[arg(long)]
    pub keys: Option<String>,
    /// An agent package's directory, loaded as the host's own plugin (repeated).
    #[arg(long = "plugin")]
    pub plugins: Vec<PathBuf>,
    /// Exit when stdin closes: how a spawned daemon follows its parent out.
    #[arg(long)]
    pub exit_with_stdin: bool,
    /// The instance this daemon carries: hold its lock on the data root, so a previous daemon of
    /// the same instance has finished before this one builds its engine.
    #[arg(long)]
    pub instance: Option<String>,
    /// How long to wait for that lock, in seconds.
    #[arg(long, default_value = "10")]
    pub lock_wait: u64,
    /// The instance reaps on stop: record the commands' process groups in the data root, and
    /// stop what a daemon that was killed left there before building the engine.
    #[arg(long)]
    pub reap: bool,
    /// The directory the engine keeps in each project (the spawning product's; `.harnix` when not
    /// given).
    #[arg(long, default_value = harnix_contract::product::DEFAULT_PROJECT_DIR)]
    pub project_dir: String,
    /// The name the engine goes by (the spawning product's; `Harnix` when not given).
    #[arg(long, default_value = harnix_contract::product::DEFAULT_PRODUCT_NAME)]
    pub product_name: String,
}

impl DaemonCommand {
    pub fn args(&self) -> anyhow::Result<harnix_instance::DaemonArgs> {
        let names = harnix_contract::ProductNames::new(&self.project_dir, &self.product_name).map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(harnix_instance::DaemonArgs {
            data_root: self.data_root.clone(),
            socket: self.socket.clone(),
            engine: {
                let mut engine = harnix_instance::EngineProfile::new()
                    .scene(&self.scene)
                    .scenes(self.scenes.clone())
                    .model(&self.model);
                engine.max_tokens = self.max_tokens;
                engine.session_cap = self.session_cap;
                engine.session_idle_timeout_secs = self.session_idle_timeout;
                engine.permission_prompt_timeout_secs = self.permission_prompt_timeout;
                engine
            },
            keys: self.keys.as_deref().map(harnix_engine::KeyPlace::from_arg).transpose().map_err(|e| anyhow::anyhow!("--keys {e}"))?,
            plugins: self.plugins.clone(),
            exit_with_stdin: self.exit_with_stdin,
            instance: self.instance.clone(),
            lock_wait: std::time::Duration::from_secs(self.lock_wait),
            reap: self.reap,
            names,
        })
    }
}

#[derive(clap::Subcommand, Debug)]
pub(crate) enum DevCommand {
    /// Print the profile this binary would run on, resolved offline: each section, where it came
    /// from (the file, the command line, the product's default, or nothing written), and its value.
    ///
    /// Flags before `dev` (`--port`, `--scene`, …) count as they do when serving. Nothing starts and
    /// nothing is read but the file; a value that looks like a secret is printed as `<redacted>`.
    Profile {
        /// The profile to read (the same as the flag before `dev`).
        #[arg(long)]
        profile: Option<PathBuf>,
    },
}

#[derive(clap::Subcommand, Debug)]
pub(crate) enum UiCommand {
    /// Write the interface out, for something else to serve.
    ///
    /// For the deployment where a CDN or a proxy has its own static root.
    /// The binary still carries it, so there is one artifact to install and
    /// the files are available when they are wanted — rather than a second
    /// download to keep in step with this one.
    Export {
        /// Where to write it.
        dir: PathBuf,
    },
}

#[derive(Parser, Debug)]
#[command(about = "Agix, assembled into a product")]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// A profile: which scenes, which providers, which modules' settings,
    /// which interface, which transport topology. Flags below override what
    /// it says.
    #[arg(long)]
    pub profile: Option<PathBuf>,

    #[arg(long)]
    pub port: Option<u16>,

    /// Bind address. A non-loopback bind needs TLS and paired devices.
    #[arg(long)]
    pub host: Option<IpAddr>,

    /// Default scene for new sessions, and the state root under
    /// `<engine-dir>/scenes/<scene>/`.
    #[arg(long)]
    pub scene: Option<String>,

    /// Extra scenes to activate, comma-separated (e.g. `harnix,mini`).
    #[arg(long, value_delimiter = ',')]
    pub scenes: Vec<String>,

    /// Model for new sessions. Settings tiers still win over this.
    #[arg(long)]
    pub model: Option<String>,

    /// Serve the interface from this directory instead of the one compiled
    /// in. For working on the front end, and for running a different
    /// interface without rebuilding the backend.
    #[arg(long)]
    pub ui_dir: Option<PathBuf>,

    /// Serve no interface at all — a pure RPC node.
    #[arg(long)]
    pub headless: bool,

    /// Play recordings back from this directory instead of calling a model.
    ///
    /// A whole-process decision, and only an operator's to make: a client
    /// cannot ask for it. What it is for is tests — an agent's behaviour
    /// (tool calls, permission asks, sub-agents) becomes deterministic and
    /// free, instead of depending on what a provider felt like doing.
    #[arg(long)]
    pub replay_dir: Option<PathBuf>,

    /// With `--replay-dir`: a request that differs from the recorded one fails
    /// the call instead of being reported (ipdrun-45). The engine dates a
    /// replaying session's prompt by its recording, so strict replay no longer
    /// fails the day after a fixture was recorded.
    #[arg(long, requires = "replay_dir")]
    pub replay_strict: bool,

    /// TLS certificate chain (PEM). Required to bind anything but loopback.
    #[arg(long)]
    pub tls_cert: Option<PathBuf>,

    /// TLS private key (PEM).
    #[arg(long)]
    pub tls_key: Option<PathBuf>,

    /// The main instance's engine directory: settings tiers, transcripts,
    /// memory, skills, recordings. Defaults to `engine/` in the state directory.
    #[arg(long)]
    pub engine_dir: Option<PathBuf>,

    /// The projects directory: where the picker starts and where a new project
    /// is created. Defaults to `$HARNIX_DATA_DIR`, else `~/Documents`. A
    /// starting point, not a fence.
    #[arg(long)]
    pub data_dir: Option<PathBuf>,

    /// Keep the token out of the page: a browser is admitted by a one-time
    /// launch link exchanged for a session cookie. One link is printed at
    /// startup; the token holder mints more at `POST /auth/link`.
    #[arg(long)]
    pub launch_link: bool,

    /// For developing the product or a package: the developer tools (`[dev] devtools = true`) and
    /// the extension lines the product ties to it (`AppBuilder::dev_flag`), whatever the profile says.
    #[arg(long)]
    pub dev: bool,

    /// Stop when stdin closes: how a desktop shell that started this process takes it along
    /// when it goes, even when it is killed outright and cannot say so.
    #[arg(long, hide = true)]
    pub exit_with_stdin: bool,
}

/// Subcommands Harnix starts this binary as, which a build may not have an entry for: with what
/// each answers then, rather than an unknown subcommand.
const CHILD_ENTRIES: &[(&str, &str)] = &[(
    "ext-proc",
    "this build has no extension processes (it was built without the `proc` feature)",
)];

/// Whether `name` is one of the command line's own subcommands.
pub(crate) fn is_subcommand(name: &str) -> bool {
    Cli::command().find_subcommand(name).is_some()
}

/// The child entry this process was started as, run: `None` when it was started as the product.
/// Read from the bare arguments, before anything else: the program, then the entry's name.
pub(crate) fn child_entry(app: &crate::AppBuilder) -> Option<anyhow::Result<()>> {
    let mut args = match &app.args {
        Some(args) => args.clone(),
        None => std::env::args_os().collect(),
    };
    let name = args.get(1)?.to_str()?.to_string();
    if let Some((_, entry)) = app.child_entries.iter().find(|(n, _)| *n == name) {
        return Some(entry(args.split_off(2)));
    }
    CHILD_ENTRIES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, why)| Err(anyhow::anyhow!("`{name}`: {why}")))
}

/// What `--version` prints: every version a bug report needs.
pub(crate) fn versions(_app: &str, app_version: &str) -> (String, String) {
    let agix = harnix_engine::AGIX_VERSION;
    let short = app_version.to_string();
    let long = format!(
        "{app_version}\n\
         harnix {}\n\
         agix {agix}\n\
         extension API {}\n\
         contribution API {}\n\
         protocol {}",
        crate::HARNIX_VERSION,
        harnix_ext::EXT_API_VERSION,
        harnix_contract::CONTRIB_API_VERSION,
        harnix_contract::PROTOCOL_VERSION,
    );
    (short, long)
}

pub(crate) fn parse(app: &str, app_version: &str, args: Option<Vec<OsString>>) -> Cli {
    let (short, long) = versions(app, app_version);
    let command = Cli::command()
        .name(app.to_string())
        .version(short)
        .long_version(long);
    let matches = match args {
        Some(args) => command.get_matches_from(args),
        None => command.get_matches(),
    };
    Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit())
}

/// The profile, then the flags on top of it. With no profile named, the product's
/// `default_engine` (`AppBuilder::default_engine`) is the `[engine]`, when it gave one. Whether the
/// composer switches models is the profile's `[shell] model_switch` when written, the product's
/// `model_switch` (`AppBuilder::model_switch`) when not — a profile named or not.
///
/// `[ext.<id>]` lines a product turns on under `--dev`, by extension id (`AppBuilder::dev_flag`).
pub(crate) type DevSections = std::collections::BTreeMap<String, serde_json::Value>;

/// A flag overriding a profile line is the ordinary case — try a different
/// scene without editing a file. A flag is only applied when it was actually
/// given, so an unmentioned flag does not quietly reset a profile line to its
/// own default.
pub(crate) fn resolve_profile(
    cli: &Cli,
    default_engine: Option<&EngineProfile>,
    model_switch: bool,
    dev_sections: &DevSections,
) -> anyhow::Result<Profile> {
    resolve_profile_at(cli, cli.profile.as_deref(), default_engine, model_switch, dev_sections)
}

/// [`resolve_profile`] with the profile file given: `dev profile --profile`.
fn resolve_profile_at(
    cli: &Cli,
    path: Option<&std::path::Path>,
    default_engine: Option<&EngineProfile>,
    model_switch: bool,
    dev_sections: &DevSections,
) -> anyhow::Result<Profile> {
    let mut profile = match path {
        Some(path) => Profile::load(path)?,
        None => {
            let mut profile = Profile::default();
            if let Some(engine) = default_engine {
                profile.instances.engine = engine.clone();
            }
            profile
        }
    };
    profile.shell.model_switch.get_or_insert(model_switch);
    if let Some(port) = cli.port {
        profile.transport.port = port;
    }
    if let Some(host) = cli.host {
        profile.transport.host = host.to_string();
    }
    if let Some(scene) = &cli.scene {
        profile.instances.engine.scene = scene.clone();
    }
    if !cli.scenes.is_empty() {
        profile.instances.engine.scenes = cli.scenes.clone();
    }
    if let Some(model) = &cli.model {
        profile.instances.engine.model = model.clone();
    }
    if let Some(dir) = &cli.ui_dir {
        profile.ui.dir = Some(dir.clone());
    }
    if cli.launch_link {
        profile.transport.launch_link = true;
    }
    if cli.dev {
        profile.dev.devtools = true;
        // The product's lines over what each section says, the rest of the section kept.
        for (id, lines) in dev_sections {
            let section = profile.ext.entry(id.clone()).or_insert_with(|| serde_json::json!({}));
            if let (Some(table), Some(lines)) = (section.as_object_mut(), lines.as_object()) {
                table.extend(lines.clone());
            }
        }
    }
    Ok(profile)
}

/// `dev profile`: the resolved profile, section by section, with where each came from. Offline: the
/// profile file is read, the flags applied, and nothing started.
pub(crate) fn dev_profile(
    cli: &Cli,
    file: Option<&std::path::Path>,
    default_engine: Option<&EngineProfile>,
    model_switch: bool,
    dev_sections: &DevSections,
) -> anyhow::Result<String> {
    use serde_json::{json, Map, Value};

    let path = file.or(cli.profile.as_deref());
    let profile = resolve_profile_at(cli, path, default_engine, model_switch, dev_sections)?;
    // Which sections the file writes: read again as plain TOML, as the parser read it.
    let written: Vec<String> = match path {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| anyhow::anyhow!("profile {}: {e}", path.display()))?;
            toml::from_str::<toml::Table>(&text)?.keys().cloned().collect()
        }
        None => Vec::new(),
    };
    let in_file = |section: &str| written.iter().any(|w| w == section);
    // The flags given, by the section each adjusts.
    let flags = |section: &str| -> Vec<&'static str> {
        let given: &[(&'static str, bool)] = match section {
            "engine" => &[("--scene", cli.scene.is_some()), ("--scenes", !cli.scenes.is_empty()), ("--model", cli.model.is_some())],
            "transport" => &[("--port", cli.port.is_some()), ("--host", cli.host.is_some()), ("--launch-link", cli.launch_link)],
            "ui" => &[("--ui-dir", cli.ui_dir.is_some())],
            "dev" | "ext" => &[("--dev", cli.dev)],
            _ => &[],
        };
        given.iter().filter(|(_, on)| *on).map(|(name, _)| *name).collect()
    };
    fn to<T: Serialize>(v: &T) -> Value {
        serde_json::to_value(v).unwrap_or(Value::Null)
    }
    let sections: Vec<(&str, Value)> = vec![
        ("engine", to(&profile.instances.engine)),
        ("instances", to(&profile.instances.instances)),
        ("instance_templates", to(&profile.instances.instance_templates)),
        ("transport", to(&profile.transport)),
        ("brand", to(&profile.brand)),
        ("shell", to(&profile.shell)),
        ("ui", to(&profile.ui)),
        ("extensions", to(&profile.extensions)),
        ("dev", to(&profile.dev)),
        ("diagnostics", to(&profile.diagnostics)),
        ("ext", json!(profile.ext)),
    ];
    let mut out = Map::new();
    for (name, value) in sections {
        let flags = flags(name);
        // A flag on top of a section is said alongside the section's own origin.
        let from = if in_file(name) {
            "file"
        } else if name == "engine" && path.is_none() && default_engine.is_some() {
            "product default"
        } else if name == "shell" && model_switch {
            "product default (model_switch)"
        } else {
            "default"
        };
        out.insert(name.to_string(), json!({"from": from, "flags": flags, "value": redacted(value)}));
    }
    let shown = json!({"profile": path.map(|p| p.display().to_string()), "sections": out});
    Ok(serde_json::to_string_pretty(&shown)?)
}

use serde::Serialize;

/// A value whose key says it is a secret is not printed.
fn redacted(value: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    const SECRET: &[&str] = &["key", "token", "secret", "password", "credential"];
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| {
                    let lower = k.to_ascii_lowercase();
                    // `*_env` and `*_file` name where a secret is, not the secret.
                    let names_a_place = lower.ends_with("_env") || lower.ends_with("_file") || lower.ends_with("_path");
                    let secret = SECRET.iter().any(|s| lower.contains(s)) && !names_a_place && v.is_string();
                    (k, if secret { Value::String("<redacted>".into()) } else { redacted(v) })
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(redacted).collect()),
        other => other,
    }
}

#[cfg(test)]
mod child_entry_tests {
    use std::ffi::OsString;

    fn entered(_: Vec<OsString>) -> anyhow::Result<()> {
        Ok(())
    }

    fn dispatched(argv: &[&str]) -> bool {
        let app = crate::App::builder()
            .child_entry("ext-proc", entered)
            .args(argv.iter().map(OsString::from).collect::<Vec<_>>());
        super::child_entry(&app).is_some()
    }

    #[test]
    fn only_the_second_argument_exactly_is_the_entrys_name() {
        assert!(dispatched(&["product", "ext-proc", "--ext", "a.b"]));
        for argv in [
            &["product", "ext-proc-x", "--ext", "a.b"][..],
            &["product", "ext", "--ext", "a.b"][..],
            &["product", "EXT-PROC"][..],
            &["product", "--ext", "a.b", "ext-proc"][..],
            &["product", "", "ext-proc"][..],
            &["product"][..],
        ] {
            assert!(!dispatched(argv), "{argv:?} reached the entry");
        }
    }
}

#[cfg(test)]
mod profile_tests {
    use std::ffi::OsString;

    use harnix_instance::EngineProfile;

    use super::{parse, resolve_profile, Cli, DevSections};

    fn cli(argv: &[&str]) -> Cli {
        parse("harnix", "0", Some(argv.iter().map(OsString::from).collect()))
    }

    #[test]
    fn with_no_profile_named_the_products_engine_is_the_default_and_flags_go_on_top() {
        let engine = EngineProfile::new().scenes(["code"]);
        let profile = resolve_profile(&cli(&["harnix"]), Some(&engine), false, &DevSections::new()).unwrap();
        assert_eq!(profile.instances.engine.scene, "harnix");
        assert_eq!(profile.instances.engine.scenes, ["code"]);
        let profile = resolve_profile(&cli(&["harnix", "--scenes", "mini"]), Some(&engine), false, &DevSections::new()).unwrap();
        assert_eq!(profile.instances.engine.scenes, ["mini"]);
        // A product that gives none runs on the library's.
        assert!(resolve_profile(&cli(&["harnix"]), None, false, &DevSections::new()).unwrap().instances.engine.scenes.is_empty());
    }

    #[test]
    fn a_profile_named_is_read_as_written() {
        let dir = std::env::temp_dir().join(format!("harnix-profile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.toml");
        std::fs::write(&path, "[engine]\nscene = \"harnix\"\n").unwrap();
        let engine = EngineProfile::new().scenes(["code"]);
        let profile = resolve_profile(&cli(&["harnix", "--profile", path.to_str().unwrap()]), Some(&engine), false, &DevSections::new()).unwrap();
        assert!(profile.instances.engine.scenes.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `--dev` is `[dev] devtools = true` and the lines the product tied to it, the profile's other
    /// lines of that section kept; a product that ties none touches no section.
    #[test]
    fn dev_turns_on_the_devtools_and_the_products_lines() {
        let sections: DevSections = [("probe".to_string(), serde_json::json!({"dev": true}))].into();
        let bare = resolve_profile(&cli(&["harnix"]), None, false, &sections).unwrap();
        assert!(!bare.dev.devtools && bare.ext.is_empty());
        let on = resolve_profile(&cli(&["harnix", "--dev"]), None, false, &sections).unwrap();
        assert!(on.dev.devtools);
        assert_eq!(on.ext["probe"], serde_json::json!({"dev": true}));
        let none = resolve_profile(&cli(&["harnix", "--dev"]), None, false, &DevSections::new()).unwrap();
        assert!(none.dev.devtools && none.ext.is_empty());
        let dir = std::env::temp_dir().join(format!("harnix-dev-flag-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.toml");
        std::fs::write(&path, "[ext.probe]\ndev = false\nsandbox = \"on\"\n").unwrap();
        let on = resolve_profile(&cli(&["harnix", "--dev", "--profile", path.to_str().unwrap()]), None, false, &sections).unwrap();
        assert_eq!(on.ext["probe"], serde_json::json!({"dev": true, "sandbox": "on"}));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The product's model switch stands where the profile does not say, named or not; a line
    /// written wins over it either way.
    #[test]
    fn the_model_switch_is_the_products_unless_written() {
        assert!(resolve_profile(&cli(&["harnix"]), None, true, &DevSections::new()).unwrap().shell.switches_model());
        assert!(!resolve_profile(&cli(&["harnix"]), None, false, &DevSections::new()).unwrap().shell.switches_model());
        let dir = std::env::temp_dir().join(format!("harnix-switch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let unwritten = dir.join("unwritten.toml");
        std::fs::write(&unwritten, "[engine]\nscene = \"harnix\"\n").unwrap();
        let off = dir.join("off.toml");
        std::fs::write(&off, "[shell]\nmodel_switch = false\n").unwrap();
        let on = dir.join("on.toml");
        std::fs::write(&on, "[shell]\nmodel_switch = true\n").unwrap();
        let named = |path: &std::path::Path, product: bool| {
            resolve_profile(&cli(&["harnix", "--profile", path.to_str().unwrap()]), None, product, &DevSections::new()).unwrap().shell.switches_model()
        };
        assert!(named(&unwritten, true));
        assert!(!named(&unwritten, false));
        assert!(!named(&off, true), "a product's default does not reopen what its profile closed");
        assert!(named(&on, false));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod dev_tests {
    use super::*;

    fn cli(argv: &[&str]) -> Cli {
        Cli::try_parse_from(argv).unwrap()
    }

    #[test]
    fn dev_profile_parses_with_its_own_profile_flag() {
        let c = cli(&["harnix", "--port", "9", "dev", "profile", "--profile", "p.toml"]);
        assert_eq!(c.port, Some(9));
        let Some(Command::Dev(DevCommand::Profile { profile })) = c.command else { panic!("not dev profile") };
        assert_eq!(profile.as_deref(), Some(std::path::Path::new("p.toml")));
        assert!(is_subcommand("dev"));
    }

    #[test]
    fn each_section_says_where_it_came_from() {
        let dir = std::env::temp_dir().join(format!("harnix-dev-profile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.toml");
        std::fs::write(&path, "[transport]\nport = 4000\n\n[ext.acme]\napi_key = \"sk-1\"\nkey_env = \"ACME_KEY\"\n").unwrap();
        let engine = EngineProfile::new().scenes(["code"]);
        let c = cli(&["harnix", "--port", "4100", "--model", "m1"]);
        let shown = dev_profile(&c, Some(&path), Some(&engine), false, &DevSections::new()).unwrap();
        let v: serde_json::Value = serde_json::from_str(&shown).unwrap();
        let s = &v["sections"];
        // The file wrote [transport], and the flag went on top of it.
        assert_eq!((s["transport"]["from"].as_str(), s["transport"]["value"]["port"].as_u64()), (Some("file"), Some(4100)));
        assert_eq!(s["transport"]["flags"], serde_json::json!(["--port"]));
        // Not written, and a profile named: the library's engine, with a flag on it.
        assert_eq!(s["engine"]["from"], "default");
        assert_eq!(s["engine"]["flags"], serde_json::json!(["--model"]));
        assert_eq!(s["engine"]["value"]["model"], "m1");
        // No profile named: the product's engine.
        let bare = dev_profile(&cli(&["harnix"]), None, Some(&engine), false, &DevSections::new()).unwrap();
        let bare: serde_json::Value = serde_json::from_str(&bare).unwrap();
        assert_eq!(bare["sections"]["engine"]["from"], "product default");
        assert_eq!(bare["sections"]["engine"]["value"]["scenes"], serde_json::json!(["code"]));
        assert_eq!(bare["profile"], serde_json::Value::Null);
        assert_eq!(s["brand"]["from"], "default");
        assert_eq!((s["dev"]["from"].as_str(), s["dev"]["value"]["devtools"].as_bool()), (Some("default"), Some(false)));
        // Secrets are not printed; where one is kept is.
        assert_eq!(s["ext"]["from"], "file");
        assert_eq!(s["ext"]["value"]["acme"]["api_key"], "<redacted>");
        assert_eq!(s["ext"]["value"]["acme"]["key_env"], "ACME_KEY");
        assert_eq!(v["profile"], path.display().to_string());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn daemon(extra: &[&str]) -> anyhow::Result<harnix_instance::DaemonArgs> {
        let args = ["harnix", "daemon", "--data-root", "/d", "--socket", "/s"].iter().chain(extra);
        let cli = Cli::try_parse_from(args).unwrap();
        let Some(Command::Daemon(daemon)) = cli.command else { panic!("not the daemon") };
        daemon.args()
    }

    /// A spawned daemon goes by the names the product that spawned it gives, Harnix's when it
    /// gives none, and refuses one the engine would.
    #[test]
    fn a_daemon_takes_the_products_names() {
        let names = daemon(&[]).unwrap().names;
        assert_eq!((names.project_dir(), names.product_name()), (".harnix", "Harnix"));
        let names = daemon(&["--project-dir", ".acme", "--product-name", "Acme"]).unwrap().names;
        assert_eq!((names.project_dir(), names.product_name()), (".acme", "Acme"));
        assert!(daemon(&["--project-dir", ".git"]).unwrap_err().to_string().contains("project_dir"));
    }
}
