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
    /// A tool of an unattended scene layer, allowed without an ask (repeated).
    #[arg(long = "allow-tool")]
    pub allow_tools: Vec<String>,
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
            unattended_tools: self.allow_tools.clone(),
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
/// A flag overriding a profile line is the ordinary case — try a different
/// scene without editing a file. A flag is only applied when it was actually
/// given, so an unmentioned flag does not quietly reset a profile line to its
/// own default.
pub(crate) fn resolve_profile(cli: &Cli, default_engine: Option<&EngineProfile>, model_switch: bool) -> anyhow::Result<Profile> {
    let mut profile = match &cli.profile {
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
    Ok(profile)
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

    use super::{parse, resolve_profile, Cli};

    fn cli(argv: &[&str]) -> Cli {
        parse("harnix", "0", Some(argv.iter().map(OsString::from).collect()))
    }

    #[test]
    fn with_no_profile_named_the_products_engine_is_the_default_and_flags_go_on_top() {
        let engine = EngineProfile::new().scenes(["code"]);
        let profile = resolve_profile(&cli(&["harnix"]), Some(&engine), false).unwrap();
        assert_eq!(profile.instances.engine.scene, "harnix");
        assert_eq!(profile.instances.engine.scenes, ["code"]);
        let profile = resolve_profile(&cli(&["harnix", "--scenes", "mini"]), Some(&engine), false).unwrap();
        assert_eq!(profile.instances.engine.scenes, ["mini"]);
        // A product that gives none runs on the library's.
        assert!(resolve_profile(&cli(&["harnix"]), None, false).unwrap().instances.engine.scenes.is_empty());
    }

    #[test]
    fn a_profile_named_is_read_as_written() {
        let dir = std::env::temp_dir().join(format!("harnix-profile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.toml");
        std::fs::write(&path, "[engine]\nscene = \"harnix\"\n").unwrap();
        let engine = EngineProfile::new().scenes(["code"]);
        let profile = resolve_profile(&cli(&["harnix", "--profile", path.to_str().unwrap()]), Some(&engine), false).unwrap();
        assert!(profile.instances.engine.scenes.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The product's model switch stands where the profile does not say, named or not; a line
    /// written wins over it either way.
    #[test]
    fn the_model_switch_is_the_products_unless_written() {
        assert!(resolve_profile(&cli(&["harnix"]), None, true).unwrap().shell.switches_model());
        assert!(!resolve_profile(&cli(&["harnix"]), None, false).unwrap().shell.switches_model());
        let dir = std::env::temp_dir().join(format!("harnix-switch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let unwritten = dir.join("unwritten.toml");
        std::fs::write(&unwritten, "[engine]\nscene = \"harnix\"\n").unwrap();
        let off = dir.join("off.toml");
        std::fs::write(&off, "[shell]\nmodel_switch = false\n").unwrap();
        let on = dir.join("on.toml");
        std::fs::write(&on, "[shell]\nmodel_switch = true\n").unwrap();
        let named = |path: &std::path::Path, product: bool| {
            resolve_profile(&cli(&["harnix", "--profile", path.to_str().unwrap()]), None, product).unwrap().shell.switches_model()
        };
        assert!(named(&unwritten, true));
        assert!(!named(&unwritten, false));
        assert!(!named(&off, true), "a product's default does not reopen what its profile closed");
        assert!(named(&on, false));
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
