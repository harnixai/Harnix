//! Starting an extension process for a host component (`HostApi::spawn_child`): the product's own
//! binary, re-executed as `<program> ext-proc`, kept by a supervisor for one run.
//!
//! Each start is a fresh socket pair (two with an engine of its own): the process's end goes to it
//! as fd 3 (and 4), the product's end to whoever keeps the handle, with the start. Nothing listens:
//! no other process has anything to connect to, so the stream needs no credential — the subject is
//! bound to it before the process starts ([`harnix_authz::ChildBindings`]).
//!
//! The process gets an emptied environment: `PATH` (the system's, not this process's — a shell the
//! process starts finds the system's tools first), `LANG` and `RUST_LOG` when this process has them,
//! the proxy variables without any credentials in them, `HOME` and `TMPDIR` in its run directory,
//! which is also where it starts. It reads no profile and no state directory of the product's.
//!
//! It starts inside an operating-system sandbox ([`harnix_supervise::sandbox`]), applied here and
//! not by the carrier that asked: it reads and writes its run directory, reads its package (and,
//! with an engine of its own, what the product holds that engine to), and reaches nothing else of
//! the state — no other extension's, no consent record, no token. Where
//! there can be no sandbox (no `sandbox-exec`, no Landlock, Yama's `ptrace_scope` at 0, another
//! system) no process starts, and the refusal says why. Only the component's own section turns it
//! off (`sandbox = "off"`), for development: then each start is a warning.
//!
//! Its stderr is not this process's: each line goes to this process's log, and the last few are
//! kept for the component to show ([`harnix_host_api::ChildHandle::stderr`]).

use std::collections::BTreeSet;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use harnix_authz::{ChildBindings, ChildSubject};
use harnix_contract::s1::ExtId;
use harnix_contract::RpcError;
use harnix_host_api::{ChildEvent, ChildHandle, ChildRequest, ChildRun, ChildSandbox, RestartPolicy};
use harnix_kernel::Rpc;
use harnix_supervise::sandbox::{self, Mechanism};
use harnix_supervise::{ChildSpec, SandboxSpec, Supervisor, Tail};
use serde_json::Value;
use tokio::sync::mpsc;

use crate::Record;

/// The subcommand an extension process is.
pub const SUBCOMMAND: &str = "ext-proc";

/// Where an extension process finds programs: the system's own, whatever this process was started
/// with.
pub const SYSTEM_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// What of this process's environment an extension process is handed, when it is set: the locale,
/// the product's log filter, and how this machine reaches the network — a process with an engine of
/// its own calls the model through the same proxy the product's engine does (where the endpoint is
/// reached only through one, without it every call is refused). A proxy's credentials are not
/// handed on ([`without_credentials`]): whatever the process runs could read them.
const PASSED: &[&str] = &[
    "LANG",
    "RUST_LOG",
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "ALL_PROXY",
    "all_proxy",
    "NO_PROXY",
    "no_proxy",
];

/// The key in a component's own section that turns its processes' sandbox off: `sandbox = "off"`.
const SANDBOX_KEY: &str = "sandbox";

/// The product's ends of one start's streams.
type Ends = (UnixStream, Option<UnixStream>);

/// The components whose own section turns the sandbox off: nothing but `sandbox = "off"` does,
/// and whatever else is written there is the sandbox required. Each is warned of once, here.
pub fn unsandboxed(records: &[Record]) -> BTreeSet<String> {
    records
        .iter()
        .filter(|r| r.config.get(SANDBOX_KEY).and_then(Value::as_str) == Some("off"))
        .map(|r| {
            let id = r.manifest.id().to_string();
            tracing::warn!(component = %id, "`sandbox = \"off\"`: the extension processes it starts are not sandboxed; for development only");
            id
        })
        .collect()
}

/// The sandbox a component's processes start in: `off` when its section says so, else how this
/// system applies one, or why it cannot.
pub fn sandboxing(off: bool) -> ChildSandbox {
    if off {
        return ChildSandbox::Off;
    }
    match sandbox::available() {
        Ok(Mechanism::SandboxExec) => ChildSandbox::On("sandbox-exec".into()),
        Ok(Mechanism::Landlock { abi }) => ChildSandbox::On(format!("landlock (ABI {abi})")),
        Err(why) => ChildSandbox::Unavailable(why.to_string()),
    }
}

/// Where the product holds an extension's own engine on `data_root` (its process's `run/engine/`)
/// to what it writes beside the run directory. The engine writes there (`tiers::held_dir`); the
/// assembly's tests hold this copy to it, since this crate does not link the engine.
pub fn held_dir(data_root: &Path) -> Option<PathBuf> {
    let run = data_root.parent()?;
    run.parent().filter(|p| !p.as_os_str().is_empty())?;
    Some(run.with_file_name("engine-held"))
}

/// Start the extension process `req` asks for, as `id`, kept by a supervisor; in its sandbox
/// unless `unsandboxed`. `replay`: where this process plays recordings back from, if it does.
pub fn spawn(children: &Arc<ChildBindings>, id: &ExtId, req: ChildRequest, unsandboxed: bool, replay: Option<&Path>) -> Rpc<ChildHandle> {
    let refused = |why: String| RpcError::refused(format!("`{id}`'s extension process: {why}"));
    let program = match req.program_path() {
        Some(program) => program.clone(),
        None => std::env::current_exe().map_err(|e| refused(format!("this binary's path: {e}")))?,
    };
    let pkg = req.pkg().cloned().ok_or_else(|| refused("no package directory".into()))?;
    let run = req.run().cloned().ok_or_else(|| refused("no run directory".into()))?;
    std::fs::create_dir_all(&run).map_err(|e| refused(format!("{}: {e}", run.display())))?;
    // The process's to write since it last ran: a link there is refused, never followed.
    for dir in [run.join("home"), run.join("tmp")] {
        own_dir(&dir).map_err(|e| {
            tracing::warn!(extension = %id, dir = %dir.display(), error = %e, "its extension process not started");
            refused(format!("{}: {e}", dir.display()))
        })?;
    }
    // Written by the adoption of its engine, before this.
    let held = req.has_engine().then(|| held_dir(&run.join("engine"))).flatten().filter(|dir| dir.is_dir());
    let jail = match sandboxing(unsandboxed) {
        ChildSandbox::Unavailable(why) => return Err(refused(format!("it cannot be sandboxed here: {why}"))),
        ChildSandbox::Off => {
            tracing::warn!(extension = %id, "its extension process starts unsandboxed (`sandbox = \"off\"`)");
            None
        }
        // Absolute, as a sandbox's paths are; a relative one is read from where this process runs.
        _ => Some(sandbox_spec(&pkg, &run, held.as_deref(), replay.and_then(|dir| std::path::absolute(dir).ok()).as_deref())),
    };
    let (env, stripped) = environment(&run, |name| std::env::var(name).ok());
    if !stripped.is_empty() {
        tracing::warn!(extension = %id, variables = ?stripped, "a proxy with credentials is handed to its extension process without them: a proxy that asks for them is not reached from it");
    }
    let args = arguments(id, &pkg, &run, req.has_engine().then_some(held.as_deref()));
    let subject = children.bind_child(id);
    let (ends_tx, ends) = mpsc::unbounded_channel::<Ends>();
    let with_engine = req.has_engine();
    // One tail for the run: an exit's last lines are still there once it is started again.
    let tail = Tail::extension(id.to_string());
    let stderr = tail.clone();
    let make = move || {
        let (product, process) = UnixStream::pair()?;
        let mut spec = ChildSpec::new(&program)
            .args(args.iter().cloned())
            .env_clear()
            .envs(env.iter().cloned())
            .current_dir(&run)
            .inherit_fd(3, OwnedFd::from(process))
            .own_session()
            .stderr_to(stderr.clone());
        if let Some(jail) = &jail {
            spec = spec.sandbox(jail.clone());
        }
        let mut engine = None;
        if with_engine {
            let (product, process) = UnixStream::pair()?;
            spec = spec.inherit_fd(4, OwnedFd::from(process));
            engine = Some(product);
        }
        let _ = ends_tx.send((product, engine));
        Ok(spec)
    };
    let supervisor = Supervisor::start(make, policy(req.restart_policy()));
    tracing::info!(extension = %id, "extension process started");
    Ok(ChildHandle::new(id.clone(), Box::new(Run { supervisor: Some(supervisor), ends, pending: None, tail, _subject: subject })))
}

/// What the process reaches of the state: its run directory, read and written (its data, kv, own
/// engine, `HOME`, `TMPDIR`), and its package, read; with an engine of its own, what the product
/// holds that engine to (`held`), read. Not the directory these are in, which holds its consent
/// record. The program and what any program needs are the sandbox's to add. Its skills
/// directory (beside its package's), read, when it has one: its own engine lists it, and the rules
/// are made from the paths that exist as it starts — a package that gets skills is restarted. In
/// replay, the recordings too, read: its own engine plays them back as every other engine of the
/// product.
fn sandbox_spec(pkg: &Path, run: &Path, held: Option<&Path>, replay: Option<&Path>) -> SandboxSpec {
    let mut spec = SandboxSpec::new().read_write(run).read_only(pkg);
    if let Some(held) = held {
        spec = spec.read_only(held);
    }
    if let Some(skills) = pkg.parent().map(|dir| dir.join("skills")).filter(|dir| dir.is_dir()) {
        spec = spec.read_only(skills);
    }
    match replay {
        Some(dir) => spec.read_only(dir),
        None => spec,
    }
}

/// `ext-proc --ext <id> --pkg <dir> --run <dir> --wire-fd 3 [--engine-fd 4 [--engine-held <dir>]]`.
/// `engine`: it has an engine of its own, held to what is in the directory given, if any.
fn arguments(id: &ExtId, pkg: &Path, run: &Path, engine: Option<Option<&Path>>) -> Vec<String> {
    let mut args = vec![
        SUBCOMMAND.to_string(),
        "--ext".into(),
        id.to_string(),
        "--pkg".into(),
        pkg.display().to_string(),
        "--run".into(),
        run.display().to_string(),
        "--wire-fd".into(),
        "3".into(),
    ];
    if let Some(held) = engine {
        args.extend(["--engine-fd".to_string(), "4".to_string()]);
        if let Some(held) = held {
            args.extend(["--engine-held".to_string(), held.display().to_string()]);
        }
    }
    args
}

/// What the process's environment is: nothing of this process's but [`PASSED`], a proxy's
/// credentials taken out. With it, the names of the variables they were taken out of.
fn environment(run: &Path, get: impl Fn(&str) -> Option<String>) -> (Vec<(String, String)>, Vec<&'static str>) {
    let mut env = vec![
        ("PATH".to_string(), SYSTEM_PATH.to_string()),
        ("HOME".to_string(), run.join("home").display().to_string()),
        ("TMPDIR".to_string(), run.join("tmp").display().to_string()),
    ];
    let mut stripped = Vec::new();
    for name in PASSED {
        let Some(value) = get(name) else { continue };
        let proxy = !name.eq_ignore_ascii_case("no_proxy");
        let value = match without_credentials(&value).filter(|_| proxy) {
            Some(bare) => {
                stripped.push(*name);
                bare
            }
            None => value,
        };
        env.push((name.to_string(), value));
    }
    (env, stripped)
}

/// A proxy's address with the `user:password@` of its authority taken out; `None` when it has
/// none. With or without a scheme (`http://u:p@host:3128`, `u:p@host:3128`), as tools read it.
/// A list of hosts (`NO_PROXY`) has no authority, and none is found in it.
fn without_credentials(value: &str) -> Option<String> {
    let start = value.find("://").map_or(0, |at| at + 3);
    let rest = &value[start..];
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let at = authority.rfind('@')?;
    Some(format!("{}{}", &value[..start], &rest[at + 1..]))
}

/// `dir` as a directory of its own, made when it is missing; a link, or anything but a directory,
/// is refused rather than followed.
fn own_dir(dir: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_dir() => Ok(()),
        Ok(meta) if meta.file_type().is_symlink() => Err(std::io::Error::other("a symbolic link, not a directory")),
        Ok(_) => Err(std::io::Error::other("not a directory")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::create_dir(dir),
        Err(e) => Err(e),
    }
}

fn policy(restart: RestartPolicy) -> harnix_supervise::RestartPolicy {
    match restart {
        RestartPolicy::Never => harnix_supervise::RestartPolicy {
            backoff: Vec::new(),
            reset_after: Duration::MAX,
            quick: Duration::MAX,
            give_up_after: 1,
            fatal: vec![harnix_supervise::EXIT_SETUP],
        },
        _ => harnix_supervise::RestartPolicy::extension(),
    }
}

/// One run, as its handle has it.
struct Run {
    supervisor: Option<Supervisor>,
    ends: mpsc::UnboundedReceiver<Ends>,
    /// The ends of the start being made: handed out with its `Started`.
    pending: Option<Ends>,
    /// The last lines of its stderr.
    tail: Tail,
    /// Bound to the streams for as long as the handle is held.
    _subject: ChildSubject,
}

impl Run {
    /// The latest ends made: those of a start that failed are dropped with it.
    fn take_ends(&mut self) {
        while let Ok(ends) = self.ends.try_recv() {
            self.pending = Some(ends);
        }
    }
}

#[async_trait::async_trait]
impl ChildRun for Run {
    async fn next(&mut self) -> Option<ChildEvent> {
        let event = self.supervisor.as_mut()?.next_event().await?;
        self.take_ends();
        Some(match event {
            harnix_supervise::ChildEvent::Started { pid } => match self.pending.take() {
                Some((wire, engine)) => ChildEvent::Started { pid, wire, engine },
                None => ChildEvent::SpawnFailed { error: "started with no stream to hand it".into() },
            },
            harnix_supervise::ChildEvent::SpawnFailed { error } => {
                self.pending = None;
                ChildEvent::SpawnFailed { error }
            }
            harnix_supervise::ChildEvent::Exited { status, ran_for } => ChildEvent::Exited { code: status.code(), ran_for },
            harnix_supervise::ChildEvent::Restarting { after } => ChildEvent::Restarting { after },
            harnix_supervise::ChildEvent::GaveUp { reason } => ChildEvent::GaveUp { reason },
            harnix_supervise::ChildEvent::Stopped => ChildEvent::Stopped,
        })
    }

    fn kill(&self) {
        if let Some(supervisor) = &self.supervisor {
            supervisor.kill();
        }
    }

    async fn stop(mut self: Box<Self>) {
        if let Some(supervisor) = self.supervisor.take() {
            supervisor.stop().await;
        }
    }

    fn stderr(&self) -> Vec<String> {
        self.tail.lines()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_process_is_given_its_own_directories_and_the_systems_path() {
        let run = Path::new("/state/ext/acme.notes/run");
        let (env, _) = environment(run, |name| match name {
            "LANG" => Some("en_US.UTF-8".into()),
            "HOME" | "PATH" => Some("/Users/someone".into()),
            _ => None,
        });
        let get = |name: &str| env.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
        assert_eq!(get("PATH"), Some(SYSTEM_PATH));
        assert_eq!(get("HOME"), Some("/state/ext/acme.notes/run/home"));
        assert_eq!(get("TMPDIR"), Some("/state/ext/acme.notes/run/tmp"));
        assert_eq!(get("LANG"), Some("en_US.UTF-8"));
        assert_eq!(get("RUST_LOG"), None);
        assert_eq!(env.len(), 4, "{env:?}");
    }

    #[test]
    fn the_process_reaches_the_network_as_this_one_does() {
        let (env, stripped) = environment(Path::new("/run"), |name| match name {
            "HTTPS_PROXY" | "http_proxy" => Some("http://127.0.0.1:7890".into()),
            "NO_PROXY" => Some("localhost".into()),
            "ANTHROPIC_API_KEY" | "HARNIX_CREDENTIAL_X" => Some("secret".into()),
            _ => None,
        });
        let get = |name: &str| env.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
        assert_eq!(get("HTTPS_PROXY"), Some("http://127.0.0.1:7890"));
        assert_eq!(get("http_proxy"), Some("http://127.0.0.1:7890"));
        assert_eq!(get("NO_PROXY"), Some("localhost"));
        // Keys are not the environment's to pass: the product hands its engine one over the wire.
        assert_eq!(get("ANTHROPIC_API_KEY"), None);
        assert_eq!(get("HARNIX_CREDENTIAL_X"), None);
        assert!(stripped.is_empty());
    }

    /// A proxy's credentials are not handed on: whatever the process runs could read them. The
    /// proxy itself is, and the variables they were taken from are named for the log.
    #[test]
    fn a_proxys_credentials_are_not_handed_to_the_process() {
        let (env, stripped) = environment(Path::new("/run"), |name| match name {
            "HTTPS_PROXY" => Some("http://alice:s3cret@proxy.corp:3128".into()),
            "all_proxy" => Some("socks5h://bob@10.0.0.1:1080/".into()),
            "http_proxy" => Some("carol:pw@proxy.corp:8080".into()),
            "HTTP_PROXY" => Some("http://proxy.corp:8080/p@th".into()),
            "NO_PROXY" => Some("localhost,me@internal".into()),
            _ => None,
        });
        let get = |name: &str| env.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
        assert_eq!(get("HTTPS_PROXY"), Some("http://proxy.corp:3128"));
        assert_eq!(get("all_proxy"), Some("socks5h://10.0.0.1:1080/"));
        assert_eq!(get("http_proxy"), Some("proxy.corp:8080"));
        // An `@` past the authority is no credential, and a list of hosts has none.
        assert_eq!(get("HTTP_PROXY"), Some("http://proxy.corp:8080/p@th"));
        assert_eq!(get("NO_PROXY"), Some("localhost,me@internal"));
        assert!(env.iter().all(|(_, v)| !v.contains("s3cret") && !v.contains("alice") && !v.contains(":pw")), "{env:?}");
        assert_eq!(stripped, ["HTTPS_PROXY", "http_proxy", "all_proxy"]);
    }

    #[test]
    fn the_process_reaches_its_run_directory_and_reads_its_package() {
        let spec = sandbox_spec(Path::new("/s/ext/acme.notes/1.0.0"), Path::new("/s/ext/acme.notes/run"), None, None);
        assert_eq!(spec.read_write, [Path::new("/s/ext/acme.notes/run")]);
        assert_eq!(spec.read_only, [Path::new("/s/ext/acme.notes/1.0.0")]);
        // In replay its engine reads the recordings, and writes nothing there.
        let spec = sandbox_spec(Path::new("/s/ext/acme.notes/1.0.0"), Path::new("/s/ext/acme.notes/run"), None, Some(Path::new("/fixtures/recordings")));
        assert_eq!(spec.read_write, [Path::new("/s/ext/acme.notes/run")]);
        assert_eq!(spec.read_only, [Path::new("/s/ext/acme.notes/1.0.0"), Path::new("/fixtures/recordings")]);
        // What its engine is held to, beside the run directory: read, never written.
        let held = held_dir(Path::new("/s/ext/acme.notes/run/engine")).unwrap();
        assert_eq!(held, Path::new("/s/ext/acme.notes/engine-held"));
        let spec = sandbox_spec(Path::new("/s/ext/acme.notes/1.0.0"), Path::new("/s/ext/acme.notes/run"), Some(&held), None);
        assert_eq!(spec.read_write, [Path::new("/s/ext/acme.notes/run")]);
        assert_eq!(spec.read_only, [Path::new("/s/ext/acme.notes/1.0.0"), held.as_path()]);
    }

    #[test]
    fn it_also_reads_its_skills_directory_when_it_has_one() {
        let state = std::env::current_exe().unwrap().ancestors().nth(3).unwrap().join("tmp");
        std::fs::create_dir_all(&state).unwrap();
        let state = tempfile::tempdir_in(state).unwrap();
        let (pkg, run) = (state.path().join("1.0.0"), state.path().join("run"));
        assert_eq!(sandbox_spec(&pkg, &run, None, None).read_only, std::slice::from_ref(&pkg));
        std::fs::create_dir_all(state.path().join("skills")).unwrap();
        assert_eq!(sandbox_spec(&pkg, &run, None, None).read_only, [pkg.clone(), state.path().join("skills")]);
    }

    /// What the process made of its run directory since it last ran is not followed: a link where
    /// its `HOME` or `TMPDIR` is to be is refused, and what it points at is left as it was.
    #[test]
    fn a_link_where_its_home_is_to_be_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (run, outside) = (dir.path().join("run"), dir.path().join("outside"));
        std::fs::create_dir_all(&run).unwrap();
        own_dir(&run.join("home")).unwrap();
        own_dir(&run.join("home")).unwrap();
        assert!(run.join("home").is_dir());
        std::os::unix::fs::symlink(&outside, run.join("tmp")).unwrap();
        assert!(own_dir(&run.join("tmp")).unwrap_err().to_string().contains("symbolic link"));
        assert!(!outside.exists(), "it made what the link points at");
        std::fs::create_dir_all(&outside).unwrap();
        assert!(own_dir(&run.join("tmp")).is_err(), "a link to a directory is still a link");
        std::fs::write(run.join("file"), "").unwrap();
        assert!(own_dir(&run.join("file")).is_err());
    }

    #[test]
    fn only_off_turns_the_sandbox_off() {
        assert_eq!(sandboxing(true), ChildSandbox::Off);
        assert_ne!(sandboxing(false), ChildSandbox::Off);
        if cfg!(target_os = "macos") {
            assert_eq!(sandboxing(false), ChildSandbox::On("sandbox-exec".into()));
        }
    }

    #[test]
    fn the_command_line_names_the_extension_its_directories_and_its_streams() {
        let id = ExtId::package("acme.notes").unwrap();
        let args = arguments(&id, Path::new("/p/1.0.0"), Path::new("/p/run"), None);
        assert_eq!(args, ["ext-proc", "--ext", "acme.notes", "--pkg", "/p/1.0.0", "--run", "/p/run", "--wire-fd", "3"]);
        let args = arguments(&id, Path::new("/p/1.0.0"), Path::new("/p/run"), Some(None));
        assert_eq!(&args[args.len() - 2..], ["--engine-fd", "4"]);
        let args = arguments(&id, Path::new("/p/1.0.0"), Path::new("/p/run"), Some(Some(Path::new("/p/engine-held"))));
        assert_eq!(&args[args.len() - 4..], ["--engine-fd", "4", "--engine-held", "/p/engine-held"]);
    }
}
