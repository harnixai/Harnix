//! How a process the flow library asks for runs in Harnix (`Exec`): the library starts none
//! itself.
//!
//! [`HarnixExec`] hands each request to the engine's `exec.run` (`engine.exec.run`, capability
//! `engine.exec`): the host's own command in the engine's sandbox, with no model, no permission
//! asked and no session. A request's profile is the sandbox's — `Read` writes nothing but the
//! call's own temporary directory, `Workspace { writable }` the directories named as well —, its
//! network is cut unless the request says otherwise, its environment is the engine's minimal one
//! with the request's variables over it, and what it must not read is kept from it. A request
//! dropped before it answers (a run stopped, a gate past its time) has the engine stop the process
//! group (`engine.exec.cancel`). An engine with no `host_exec` runs no such command: every request
//! is then refused, as it is with no engine.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use harnix_ext::{codes, RpcError};
use serde_json::{json, Value};

use super::state::Shared;
use super::{EXTENSION_ID, FLOW_INSTANCE};
use crate::kernel::host::{Enforcement, Exec, ExecError, ExecOutcome, ExecProfile, ExecRequest, OutputKeep};

/// The variables no process a project or a bundle starts is given, whatever its gate or its
/// bundle names: model providers' keys, cloud and forge credentials, the engine's and the
/// application's own. Matched in any case; a name ending in `*` is a prefix, one starting with `*`
/// a suffix, one with both a part. The application's own names come on top of these
/// (`FlowBuilder::env_deny`), or replace them (`FlowBuilder::env_deny_replace`).
pub const ENV_DENY: &[&str] = &[
    "*_KEY",
    "*_TOKEN",
    "*_SECRET",
    "*_PASSWORD",
    "*_PASSWD",
    "*_CREDENTIAL*",
    "AWS_*",
    "AZURE_*",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "GH_*",
    "GITHUB_TOKEN",
    "NPM_TOKEN",
    "SSH_AUTH_SOCK",
    "ANTHROPIC_*",
    "OPENAI_*",
    "CLAUDE_*",
    "DEEPSEEK_*",
    "GEMINI_*",
    "AGIX_*",
    "HARNIX_CREDENTIAL_*",
];

/// The engine's limits (`exec.run`): at most half an hour, at most 4 MiB of each stream.
const MAX_TIMEOUT_MS: u128 = 1_800_000;
const MAX_OUTPUT: usize = 4 << 20;

/// What stands in for the end of an output the engine cut after its first `MAX_OUTPUT` bytes.
const TAIL_UNAVAILABLE: &str = "[the output went past 4 MiB and the engine keeps only its start: the end is not available]";
/// The engine's code for a command it would not start: a confinement it cannot give, a managed
/// rule that names it.
const EXEC_REFUSED: i32 = -32030;

/// What the engine's sandbox would apply to its own wrapper as well as to the command, and so
/// refuses: the dynamic linker's variables and those a shell reads at its start.
fn reaches_the_wrapper(name: &str) -> bool {
    name.starts_with("LD_")
        || name.starts_with("DYLD_")
        || name.starts_with("BASH_FUNC_")
        || matches!(name, "BASH_ENV" | "ENV" | "IFS" | "SHELLOPTS" | "BASHOPTS")
}

/// What a process needs of the engine: one call, and the cancel of one dropped. The extension's
/// context is one; a test's is another.
#[async_trait::async_trait]
pub(crate) trait EngineCall: Send + Sync {
    async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError>;
}

/// The engine, through the extension's context once it has started.
pub(crate) struct ByContext(pub(crate) Arc<Shared>);

#[async_trait::async_trait]
impl EngineCall for ByContext {
    async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let cx = self.0.cx.get().ok_or_else(|| RpcError::new(codes::INSTANCE_UNAVAILABLE, "the flow extension has not started"))?;
        cx.call(method, params).await
    }
}

/// Processes in Harnix: all in the engine's sandbox, on the flow space's instance.
pub(crate) struct HarnixExec {
    engine: Arc<dyn EngineCall>,
    /// Run the command outside the sandbox where the sandbox cannot hold it (no `bwrap` on Linux),
    /// rather than refuse it: off unless the application turns it on.
    allow_unconfined: bool,
}

impl HarnixExec {
    pub(crate) fn new(sh: Arc<Shared>, allow_unconfined: bool) -> Self {
        Self { engine: Arc::new(ByContext(sh)), allow_unconfined }
    }

    #[cfg(test)]
    fn over(engine: Arc<dyn EngineCall>, allow_unconfined: bool) -> Self {
        Self { engine, allow_unconfined }
    }
}

/// Each call's `run_id`, unique on the extension's connection: the extensions share one, so it
/// carries the extension's id.
static NEXT_RUN: AtomicU64 = AtomicU64::new(1);

fn next_run_id() -> String {
    call_id("exec")
}

/// A host call's `run_id` (`exec`, `gate`, `approval`…): one name space on the connection for
/// `exec.run`, `plugin.call` and `mcp.callTool`, the extension's id first.
pub(crate) fn call_id(what: &str) -> String {
    format!("{EXTENSION_ID}.{what}-{}", NEXT_RUN.fetch_add(1, Ordering::Relaxed))
}

/// While armed, a dropped call has the engine stop what it runs (`cancel`: the method that does,
/// `engine.exec.cancel`, `engine.plugin.cancel`, `engine.mcp.cancel`) rather than let it run out.
pub(crate) struct CancelOnDrop {
    engine: Option<Arc<dyn EngineCall>>,
    cancel: &'static str,
    run_id: String,
}

impl CancelOnDrop {
    pub(crate) fn new(engine: Arc<dyn EngineCall>, cancel: &'static str, run_id: String) -> Self {
        Self { engine: Some(engine), cancel, run_id }
    }

    /// The call answered: nothing to stop.
    pub(crate) fn disarm(&mut self) {
        self.engine = None;
    }
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        let (Some(engine), Ok(rt)) = (self.engine.take(), tokio::runtime::Handle::try_current()) else {
            return;
        };
        let params = json!({"instance": FLOW_INSTANCE, "run_id": std::mem::take(&mut self.run_id)});
        let cancel = self.cancel;
        rt.spawn(async move {
            let _ = engine.call(cancel, params).await;
        });
    }
}

#[async_trait::async_trait]
impl Exec for HarnixExec {
    async fn run(&self, req: ExecRequest) -> Result<ExecOutcome, ExecError> {
        let run_id = next_run_id();
        let params = exec_params(&req, self.allow_unconfined, &run_id)?;
        let mut armed = CancelOnDrop::new(self.engine.clone(), "engine.exec.cancel", run_id);
        let got = self.engine.call("engine.exec.run", params).await;
        armed.disarm();
        match got {
            Ok(v) => outcome(&v, req.keep),
            Err(e) => Err(exec_error(e)),
        }
    }

    /// The engine's: a gate asking for longer (the library takes up to an hour) runs half an hour,
    /// and its result says so.
    fn max_timeout(&self) -> Option<std::time::Duration> {
        Some(std::time::Duration::from_millis(MAX_TIMEOUT_MS as u64))
    }
}

/// Why the engine did not answer with an outcome: refused (its sandbox cannot hold the command, a
/// managed rule, no `host_exec`, the capability not granted), not started (a request it does not
/// take, a program it cannot find outside the sandbox), or lost.
fn exec_error(e: RpcError) -> ExecError {
    match e.code {
        EXEC_REFUSED | codes::REFUSED => ExecError::Refused(e.message),
        codes::METHOD_NOT_FOUND => ExecError::Refused(format!("the engine runs no command of the host's here: {}", e.message)),
        codes::INVALID_PARAMS => ExecError::NotStarted(e.message),
        _ => ExecError::Lost(e.message),
    }
}

/// `engine.exec.run`'s params for `req`; a request the sandbox cannot take as asked is refused
/// before it is sent.
pub(crate) fn exec_params(req: &ExecRequest, allow_unconfined: bool, run_id: &str) -> Result<Value, ExecError> {
    if req.argv.is_empty() {
        return Err(ExecError::NotStarted("nothing to run".into()));
    }
    let cwd = std::path::absolute(&req.cwd).unwrap_or_else(|_| req.cwd.clone());
    let (profile, writable) = match &req.profile {
        ExecProfile::Read => ("read", None),
        ExecProfile::Workspace { writable } => ("write", Some(granted(&cwd, writable))),
        // A person's own command for their own machine is no project's or bundle's: nothing in
        // Harnix asks for one, and none runs outside the sandbox.
        ExecProfile::Host => return Err(ExecError::Refused("an unconfined process is not run in Harnix".into())),
    };
    let mut env = serde_json::Map::new();
    for (k, v) in &req.env {
        let Some(k) = k.to_str() else {
            return Err(ExecError::Refused(format!("a variable whose name is not text: {}", k.to_string_lossy())));
        };
        if reaches_the_wrapper(k) {
            return Err(ExecError::Refused(format!("{k} would reach the sandbox's own program, not only the command")));
        }
        // The engine makes the call's own temporary directory and points `TMPDIR` at it: a `Read`
        // process can write nowhere else.
        if k == "TMPDIR" {
            continue;
        }
        env.insert(k.to_string(), Value::String(v.to_string_lossy().into_owned()));
    }
    let max_output = match req.keep {
        OutputKeep::Head(n) => n.clamp(1, MAX_OUTPUT),
        // The engine keeps the head: for the end, the most it keeps, cut here.
        OutputKeep::Tail(_) => MAX_OUTPUT,
    };
    let mut p = json!({
        "instance": FLOW_INSTANCE,
        "argv": req.argv,
        "cwd": cwd,
        "profile": profile,
        "network": req.network,
        "env": env,
        "timeout_ms": req.timeout.as_millis().clamp(1, MAX_TIMEOUT_MS) as u64,
        "max_output_bytes": max_output,
        "allow_unconfined": allow_unconfined,
        "run_id": run_id,
    });
    if let Some(w) = writable {
        p["writable"] = json!(w);
    }
    if !req.deny_read.is_empty() {
        let deny: Vec<PathBuf> = req.deny_read.iter().map(|d| std::path::absolute(d).unwrap_or_else(|_| d.clone())).collect();
        p["deny_read"] = json!(deny);
    }
    // The engine refuses the whole request for a path that is not there; one not there has nothing
    // to read.
    let readable: Vec<PathBuf> = req.readable.iter().map(|r| std::path::absolute(r).unwrap_or_else(|_| r.clone())).filter(|r| r.exists()).collect();
    if !readable.is_empty() {
        p["readable"] = json!(readable);
    }
    if let Some(s) = &req.stdin {
        p["stdin"] = json!(String::from_utf8_lossy(s));
    }
    Ok(p)
}

/// The writable directories the engine takes: it wants each to exist. One missing under the working
/// directory is made (the run may write there anyway, and git keeps no empty directory); one
/// missing elsewhere is not given — no directory is made elsewhere to give a right to it.
fn granted(cwd: &Path, writable: &[PathBuf]) -> Vec<PathBuf> {
    let root = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    writable
        .iter()
        .map(|w| if w.is_absolute() { w.clone() } else { cwd.join(w) })
        .filter(|w| w.is_dir() || ((w.starts_with(cwd) || w.starts_with(&root)) && std::fs::create_dir_all(w).is_ok()))
        .collect()
}

/// The outcome, from the engine's answer; the end of each stream kept when that is what was asked.
fn outcome(v: &Value, keep: OutputKeep) -> Result<ExecOutcome, ExecError> {
    if v["cancelled"].as_bool() == Some(true) {
        return Err(ExecError::Lost("the engine stopped it".into()));
    }
    let bytes = |k: &str| v[k].as_str().unwrap_or_default().as_bytes().to_vec();
    let (mut stdout, mut stderr) = (bytes("stdout"), bytes("stderr"));
    let mut truncated = v["truncated"].as_bool().unwrap_or(false);
    if let OutputKeep::Tail(n) = keep {
        // The engine cut the head of what it kept; what is left is the start of the output, not its
        // end, so it is not passed off as the end.
        if truncated {
            stdout.clear();
            stderr = TAIL_UNAVAILABLE.as_bytes().to_vec();
        }
        for s in [&mut stdout, &mut stderr] {
            if s.len() > n {
                s.drain(..s.len() - n);
                truncated = true;
            }
        }
    }
    let full = v["enforcement"].as_str() == Some("full");
    let enforced = Enforcement {
        backend: "agix".into(),
        // `partial` says in lines what fell short, not which side: neither counts as held then, and
        // `unmet` says where.
        filesystem: full,
        network: full,
        unmet: v["unmet"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(),
    };
    Ok(ExecOutcome {
        code: v["code"].as_i64().map(|c| c as i32),
        signal: v["signal"].as_i64().map(|s| s as i32),
        stdout,
        stderr,
        timed_out: v["timed_out"].as_bool().unwrap_or(false),
        truncated,
        ms: v["ms"].as_u64().unwrap_or(0),
        enforced,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    /// An engine that answers every call with `answer`, keeping what it was asked.
    struct Fake {
        calls: Mutex<Vec<(String, Value)>>,
        answer: Result<Value, RpcError>,
        /// Never answers `exec.run`: the call is dropped while it waits.
        hang: bool,
    }

    #[async_trait::async_trait]
    impl EngineCall for Fake {
        async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
            self.calls.lock().unwrap().push((method.into(), params));
            if self.hang && method == "engine.exec.run" {
                std::future::pending::<()>().await;
            }
            self.answer.clone()
        }
    }

    fn fake(answer: Result<Value, RpcError>) -> Arc<Fake> {
        Arc::new(Fake { calls: Mutex::default(), answer, hang: false })
    }

    fn req(profile: ExecProfile) -> ExecRequest {
        let mut r = ExecRequest::new(vec!["make".into(), "test".into()], std::env::temp_dir(), Duration::from_secs(5));
        r.env = vec![("PATH".into(), "/usr/bin".into()), ("TMPDIR".into(), "/tmp".into()), ("FLOW_RUN".into(), "r-1".into())];
        r.profile = profile;
        r
    }

    /// A request goes to `exec.run` as it is: the profile, the writable directories (one missing in
    /// the working directory made, one elsewhere not given), what it must not read, what it must
    /// (one not there left out), its variables
    /// without this process's `TMPDIR`, its time capped; the answer comes back, the end kept when
    /// asked for.
    #[tokio::test]
    async fn a_request_goes_to_exec_run_and_the_answer_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = std::fs::canonicalize(dir.path()).unwrap();
        let e = fake(Ok(json!({"code": 1, "signal": null, "stdout": "0123456789", "stderr": "", "truncated": false,
            "timed_out": false, "cancelled": false, "ms": 7, "enforcement": "partial", "unmet": ["deny_write on paths made later"]})));
        let exec = HarnixExec::over(e.clone(), false);
        let mut r = req(ExecProfile::Workspace { writable: vec![cwd.join("out/new"), PathBuf::from("/nowhere/at/all")] });
        r.cwd = cwd.clone();
        r.deny_read = vec![PathBuf::from("/other/side")];
        std::fs::write(cwd.join("context.json"), "{}").unwrap();
        r.readable = vec![cwd.join("context.json"), PathBuf::from("/nowhere/at/all.json")];
        r.timeout = Duration::from_secs(7200);
        r.keep = OutputKeep::Tail(4);
        r.network = true;
        let o = exec.run(r).await.unwrap();
        assert_eq!((o.code, o.stdout.as_slice(), o.truncated, o.ms), (Some(1), &b"6789"[..], true, 7));
        assert_eq!((o.enforced.backend.as_str(), o.enforced.filesystem, o.enforced.network), ("agix", false, false));
        assert_eq!(o.enforced.unmet, ["deny_write on paths made later"]);
        let calls = e.calls.lock().unwrap();
        let (method, p) = &calls[0];
        assert_eq!(method, "engine.exec.run");
        assert_eq!((p["instance"].as_str(), p["profile"].as_str(), p["network"].as_bool()), (Some(FLOW_INSTANCE), Some("write"), Some(true)));
        assert_eq!(p["argv"], json!(["make", "test"]));
        assert_eq!(p["writable"], json!([cwd.join("out/new")]));
        assert!(cwd.join("out/new").is_dir());
        assert_eq!(p["deny_read"], json!(["/other/side"]));
        assert_eq!(p["readable"], json!([cwd.join("context.json")]), "one not there is not sent");
        assert_eq!(p["env"], json!({"PATH": "/usr/bin", "FLOW_RUN": "r-1"}));
        assert_eq!((p["timeout_ms"].as_u64(), p["allow_unconfined"].as_bool()), (Some(1_800_000), Some(false)));
        assert_eq!(exec.max_timeout(), Some(Duration::from_secs(1800)), "what a gate is told it was cut to");
        assert_eq!(p["max_output_bytes"], json!(MAX_OUTPUT));
        assert!(p["run_id"].as_str().unwrap().starts_with("flow.exec-"), "the extension's own on a shared connection");
        assert!(p.get("stdin").is_none());
    }

    /// When the engine cut the output and the end was asked for, the start it kept is not handed
    /// over as the end: the note says the end is not available.
    #[tokio::test]
    async fn a_cut_output_does_not_pass_its_start_for_its_end() {
        let e = fake(Ok(json!({"code": 0, "stdout": "head of it", "stderr": "", "truncated": true, "ms": 1, "enforcement": "full", "unmet": []})));
        let mut r = req(ExecProfile::Read);
        r.keep = OutputKeep::Tail(64 * 1024);
        let o = HarnixExec::over(e, false).run(r).await.unwrap();
        assert!(o.truncated && o.stdout.is_empty());
        assert!(String::from_utf8_lossy(&o.stderr).contains("end is not available"));
    }

    /// `Read` names no writable directory; the head of the output is the engine's to keep; full
    /// enforcement holds both sides.
    #[tokio::test]
    async fn a_read_process_writes_nothing_and_full_enforcement_holds_both_sides() {
        let e = fake(Ok(json!({"code": 0, "stdout": "ok", "stderr": "", "ms": 1, "enforcement": "full", "unmet": []})));
        let mut r = req(ExecProfile::Read);
        r.keep = OutputKeep::Head(1000);
        r.stdin = Some(b"input".to_vec());
        let o = HarnixExec::over(e.clone(), true).run(r).await.unwrap();
        assert_eq!((o.code, o.enforced.filesystem, o.enforced.network), (Some(0), true, true));
        let p = &e.calls.lock().unwrap()[0].1;
        assert_eq!((p["profile"].as_str(), p.get("writable"), p["network"].as_bool()), (Some("read"), None, Some(false)));
        assert_eq!((p["max_output_bytes"].as_u64(), p["stdin"].as_str(), p["allow_unconfined"].as_bool()), (Some(1000), Some("input"), Some(true)));
    }

    /// What the sandbox would apply to its own program, and an unconfined process, are refused
    /// before anything is sent.
    #[tokio::test]
    async fn what_the_sandbox_cannot_take_is_refused_before_it_is_asked() {
        let e = fake(Err(RpcError::new(-1, "never called")));
        let exec = HarnixExec::over(e.clone(), false);
        for k in ["LD_PRELOAD", "DYLD_INSERT_LIBRARIES", "BASH_ENV", "BASH_FUNC_x%%", "IFS", "ENV"] {
            let mut r = req(ExecProfile::Read);
            r.env.push((k.into(), "x".into()));
            assert!(matches!(exec.run(r).await, Err(ExecError::Refused(m)) if m.contains(k)), "{k}");
        }
        assert!(matches!(exec.run(req(ExecProfile::Host)).await, Err(ExecError::Refused(_))));
        assert!(e.calls.lock().unwrap().is_empty());
    }

    /// The engine's refusals are `Refused` (its sandbox cannot hold the command, or it has no
    /// `host_exec`), a request it does not take `NotStarted`, the rest `Lost`; a cancelled run is lost.
    #[tokio::test]
    async fn the_engines_answers_are_put_as_the_library_reads_them() {
        let run = |answer| async move { HarnixExec::over(fake(answer), false).run(req(ExecProfile::Read)).await };
        assert!(matches!(run(Err(RpcError::new(EXEC_REFUSED, "bwrap is not installed"))).await, Err(ExecError::Refused(m)) if m.contains("bwrap")));
        assert!(matches!(run(Err(RpcError::new(codes::METHOD_NOT_FOUND, "exec.run"))).await, Err(ExecError::Refused(m)) if m.contains("no command")));
        assert!(matches!(run(Err(RpcError::new(codes::REFUSED, "engine.exec not granted"))).await, Err(ExecError::Refused(_))));
        assert!(matches!(run(Err(RpcError::new(codes::INVALID_PARAMS, "cwd"))).await, Err(ExecError::NotStarted(_))));
        assert!(matches!(run(Err(RpcError::new(codes::INSTANCE_UNAVAILABLE, "away"))).await, Err(ExecError::Lost(_))));
        assert!(matches!(run(Ok(json!({"cancelled": true}))).await, Err(ExecError::Lost(_))));
    }

    /// A call dropped while it waits has the engine stop it, under the same run id.
    #[tokio::test]
    async fn a_dropped_call_is_cancelled_in_the_engine() {
        let e = Arc::new(Fake { calls: Mutex::default(), answer: Ok(json!({"cancelled": true})), hang: true });
        let exec = HarnixExec::over(e.clone(), false);
        let waited = tokio::time::timeout(Duration::from_millis(50), exec.run(req(ExecProfile::Read))).await;
        assert!(waited.is_err());
        for _ in 0..50 {
            if e.calls.lock().unwrap().len() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let calls = e.calls.lock().unwrap();
        assert_eq!(calls[1].0, "engine.exec.cancel");
        assert_eq!(calls[1].1["run_id"], calls[0].1["run_id"]);
        assert_eq!(calls[1].1["instance"], FLOW_INSTANCE);
    }
}
