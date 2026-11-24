//! How a command gate's command runs in Harnix (`runner::Commands`): the flow library runs no
//! program itself.
//!
//! [`HarnixCommands`] gives it to the engine: the extension's own Agix plugin (its Agent part,
//! [`agent_package`]) has one function, `harnix-flow.command`, which runs the command line through
//! the engine's Bash — in its sandbox, under its permissions and the project's rules — called with
//! `engine.plugin.call`. A call to the engine may take at most [`ENGINE_CALL_LIMIT`]; a gate allowed
//! longer runs here instead ([`run_here`], `sh -c` on this machine), and its detail says so.

use std::sync::Arc;
use std::time::Duration;

use harnix_ext::engine::AgentPackage;
use harnix_ext::{codes, RpcError};
use serde_json::{json, Value};

use super::state::Shared;
use super::FLOW_INSTANCE;
use crate::runner::{CommandResult, CommandRun, Commands};

/// The extension's Agix plugin: its name, and the function's call name.
pub const AGENT_PLUGIN: &str = "harnix-flow";
pub const COMMAND_FUNCTION: &str = "harnix-flow.command";

/// The longest a call to the engine may take (`plugin.call`'s `timeout_ms`); a command gate
/// allowed longer runs in this process. The one place that splits the two: when the engine takes
/// longer calls (harnixai/Agix#106), raising it moves those gates into the engine.
pub const ENGINE_CALL_LIMIT: Duration = Duration::from_secs(120);

/// What the engine is given beyond a command's own time, for the call around it.
const CALL_MARGIN: Duration = Duration::from_secs(5);

/// What the command line prints last: the command's exit status, after this.
const EXIT_MARK: &str = "__harnix_flow_gate_exit=";

/// The note on a gate that ran here rather than in the engine.
pub(crate) const RAN_HERE: &str = "ran in the flow extension's process, not in the engine:      a call to the engine may take at most 120 s (harnixai/Agix#106)";

/// The extension's Agent part: an Agix plugin of one function, `harnix-flow.command`, which the
/// extension calls to run a command gate's command. A function is the host's to call, never in a
/// model's tools, so the plugin changes nothing a session sees.
pub fn agent_package() -> AgentPackage {
    let manifest = format!(
        r#"[plugin]
name = "{AGENT_PLUGIN}"
version = "{version}"
api_version = "0.1"
description = "Harnix flows: a command gate's command, run in the engine's sandbox"

[[function]]
name = "command"
entry = "functions/command.js:command"
description = "Runs a flow's command gate: one command line through Bash, its exit status and output back to the flow extension; it writes no files itself, the command writes where the engine's rules let it"
writes = []
"#,
        version = env!("CARGO_PKG_VERSION"),
    );
    AgentPackage::new(AGENT_PLUGIN)
        .file("plugin.toml", manifest)
        .file("functions/command.js", include_str!("../../agent/functions/command.js"))
}

/// What a command gate needs of the engine: one call. The extension's context is one; a test's is
/// another.
#[async_trait::async_trait]
pub(crate) trait EngineCall: Send + Sync {
    async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError>;
}

/// The engine, through the extension's context once it has started.
struct ByContext(Arc<Shared>);

#[async_trait::async_trait]
impl EngineCall for ByContext {
    async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let cx = self.0.cx.get().ok_or_else(|| RpcError::new(codes::INTERNAL_ERROR, "the flow extension has not started"))?;
        cx.call(method, params).await
    }
}

/// Command gates in Harnix: through the engine up to [`ENGINE_CALL_LIMIT`], here beyond it.
pub(crate) struct HarnixCommands {
    engine: Arc<dyn EngineCall>,
}

impl HarnixCommands {
    pub(crate) fn new(sh: Arc<Shared>) -> Self {
        Self { engine: Arc::new(ByContext(sh)) }
    }
}

#[async_trait::async_trait]
impl Commands for HarnixCommands {
    async fn run(&self, c: CommandRun) -> CommandResult {
        if c.timeout > ENGINE_CALL_LIMIT {
            let mut r = run_here(&c.command, &c.cwd, &c.env, c.timeout).await;
            r.note = Some(RAN_HERE.into());
            return r;
        }
        match self.engine.call("engine.plugin.call", call_params(&c)).await {
            Ok(answer) => answered(&answer),
            Err(e) => CommandResult { error: Some(format!("the engine did not take it: {}", e.message)), ..Default::default() },
        }
    }
}

/// The `plugin.call` that runs `c` in the engine: no session (a passing engine at `cwd`, with that
/// directory's rules and trust, off the record of sessions), allowed to write, and its one Bash
/// call allowed — what the project's or the engine's rules deny is still denied, and what they
/// would ask a person about fails, since nobody answers for a host's call.
pub(crate) fn call_params(c: &CommandRun) -> Value {
    let ms = c.timeout.as_millis().min(ENGINE_CALL_LIMIT.as_millis()) as u64;
    let call_ms = (c.timeout + CALL_MARGIN).min(ENGINE_CALL_LIMIT).as_millis() as u64;
    let cwd = std::path::absolute(&c.cwd).unwrap_or_else(|_| c.cwd.clone());
    json!({
        "instance": FLOW_INSTANCE,
        "function": COMMAND_FUNCTION,
        "cwd": cwd,
        "input": {"command": command_line(&c.command, &c.env), "timeout_ms": ms},
        "writes": true,
        "permission_rules": [{"source": "session", "behavior": "allow", "tool_name": "Bash"}],
        "timeout_ms": call_ms,
    })
}

/// The line the engine's Bash runs: the run's variables exported, the command in a subshell of its
/// own (an `exit` in it ends only that), then its exit status printed after [`EXIT_MARK`].
pub(crate) fn command_line(command: &str, env: &[(String, String)]) -> String {
    let quote = |v: &str| format!("'{}'", v.replace('\'', r"'\''"));
    let mut line = String::new();
    if !env.is_empty() {
        let vars: Vec<String> = env.iter().map(|(k, v)| format!("{k}={}", quote(v))).collect();
        line.push_str(&format!("export {}\n", vars.join(" ")));
    }
    line.push_str(&format!("(\n{command}\n)\nprintf '\\n{EXIT_MARK}%s\\n' \"$?\""));
    line
}

/// What became of the command, from the engine's answer to `plugin.call`.
pub(crate) fn answered(answer: &Value) -> CommandResult {
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    if answer.get("ok").and_then(Value::as_bool) != Some(true) {
        let error = answer.get("error").cloned().unwrap_or(Value::Null);
        let (code, message) = (text(&error, "code"), text(&error, "message"));
        if code == "timeout" {
            return CommandResult { timed_out: true, output: message, ..Default::default() };
        }
        let code = if code.is_empty() { "failed".to_string() } else { code };
        return CommandResult { error: Some(format!("the engine answered {code}: {message}")), ..Default::default() };
    }
    let value = answer.get("value").cloned().unwrap_or(Value::Null);
    if let Some(error) = value.get("error").and_then(Value::as_str) {
        if value.get("timed_out").and_then(Value::as_bool) == Some(true) {
            return CommandResult { timed_out: true, output: error.to_string(), ..Default::default() };
        }
        return CommandResult { error: Some(format!("the engine's Bash: {error}")), ..Default::default() };
    }
    let stdout = text(&value, "stdout");
    let stderr = text(&value, "stderr");
    // The line itself exits 0 whatever the command did: without the mark there is no status to
    // judge by (an output cut short), and a gate does not pass on a guess.
    let Some(at) = stdout.rfind(EXIT_MARK) else {
        return CommandResult {
            output: stdout + &stderr,
            error: Some("the command's exit status did not come back from the engine".into()),
            ..Default::default()
        };
    };
    let exit = stdout[at + EXIT_MARK.len()..].trim().parse::<i32>().ok();
    // The newline the mark was printed after is the line's, not the command's.
    let before = &stdout[..at];
    let printed = before.strip_suffix('\n').unwrap_or(before);
    CommandResult { exit, output: format!("{printed}{stderr}"), ..Default::default() }
}

/// What a command run here keeps of this process's environment.
const BASICS: &[&str] = &["PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "LC_CTYPE", "TMPDIR", "TERM", "SHELL"];
/// How much of each output stream is read and held at most.
const READ: usize = 64 * 1024;

/// A command run on this machine: `sh -c` in its directory, with the run's environment and only
/// the basics of this process's (`PATH`, `HOME`, the locale, `TMPDIR`…) — no provider key, no hook
/// secret. It runs in a process group of its own, killed whole when it runs out of time; the end
/// of each output stream is kept.
pub(crate) async fn run_here(command: &str, cwd: &std::path::Path, env: &[(String, String)], timeout: Duration) -> CommandResult {
    use tokio::io::AsyncReadExt;
    let failed = |e: String| CommandResult { error: Some(e), ..Default::default() };
    let mut cmd = tokio::process::Command::new("sh");
    cmd.arg("-c")
        .arg(command)
        .current_dir(cwd)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    for k in BASICS {
        if let Some(v) = std::env::var_os(k) {
            cmd.env(k, v);
        }
    }
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => return failed(format!("it did not start: {e}")),
    };
    let pid = child.id();
    let tail = |r: Option<Box<dyn tokio::io::AsyncRead + Unpin + Send>>| async move {
        let mut kept: Vec<u8> = vec![];
        let Some(mut r) = r else { return kept };
        let mut buf = [0u8; 8192];
        while let Ok(n) = r.read(&mut buf).await {
            if n == 0 {
                break;
            }
            kept.extend_from_slice(&buf[..n]);
            if kept.len() > 2 * READ {
                kept.drain(..kept.len() - READ);
            }
        }
        kept
    };
    let out = tail(child.stdout.take().map(|o| Box::new(o) as _));
    let err = tail(child.stderr.take().map(|o| Box::new(o) as _));
    let waited = tokio::time::timeout(timeout, async { tokio::join!(out, err, child.wait()) }).await;
    let Ok((o, e, status)) = waited else {
        // The whole group: a test runner's children too.
        #[cfg(unix)]
        if let Some(pid) = pid {
            let _ = std::process::Command::new("kill").arg("-KILL").arg(format!("-{pid}")).status();
        }
        let _ = child.kill().await;
        return CommandResult { timed_out: true, ..Default::default() };
    };
    let status = match status {
        Ok(s) => s,
        Err(e) => return failed(format!("it was lost: {e}")),
    };
    let mut output = String::from_utf8_lossy(&o).into_owned();
    output.push_str(&String::from_utf8_lossy(&e));
    CommandResult { exit: status.code(), output, ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn run_of(command: &str, timeout: Duration, cwd: &std::path::Path) -> CommandRun {
        let mut c = CommandRun::new("r-1", "a", "g", command, cwd, timeout);
        c.env = env(&[("FLOW_RUN", "r-1"), ("FLOW_STATION", "it's")]);
        c
    }

    /// The Agent part is a plugin the engine reads: its manifest names the one function, whose
    /// entry is in the package.
    #[test]
    fn the_agent_part_is_a_plugin_of_one_function() {
        let p = agent_package();
        assert_eq!(p.problem(), None);
        assert_eq!(p.name(), AGENT_PLUGIN);
        let file = |path: &str| p.files().iter().find(|(f, _)| f == path).map(|(_, b)| String::from_utf8(b.clone()).unwrap());
        let manifest: toml::Value = toml::from_str(&file("plugin.toml").unwrap()).unwrap();
        assert_eq!(manifest["plugin"]["name"].as_str(), Some(AGENT_PLUGIN));
        assert_eq!(manifest["plugin"]["version"].as_str(), Some(env!("CARGO_PKG_VERSION")));
        let functions = manifest["function"].as_array().unwrap();
        assert_eq!(functions.len(), 1);
        assert_eq!(format!("{AGENT_PLUGIN}.{}", functions[0]["name"].as_str().unwrap()), COMMAND_FUNCTION);
        let (entry, name) = functions[0]["entry"].as_str().unwrap().split_once(':').unwrap();
        assert!(file(entry).unwrap().contains(&format!("async function {name}(input, ctx)")));
        assert!(!functions[0]["description"].as_str().unwrap().contains('\n'));
    }

    /// No session: a passing engine at the gate's directory; its Bash allowed for this call only;
    /// the call's time the command's and a little, within what the engine takes.
    #[test]
    fn a_gate_in_the_engine_is_one_plugin_call() {
        let dir = tempfile::tempdir().unwrap();
        let p = call_params(&run_of("make test", Duration::from_secs(30), dir.path()));
        assert_eq!(p["instance"], FLOW_INSTANCE);
        assert_eq!(p["function"], COMMAND_FUNCTION);
        assert_eq!(p["cwd"], json!(dir.path()));
        assert!(p.get("session_id").is_none());
        assert_eq!(p["writes"], true);
        assert_eq!(p["permission_rules"], json!([{"source": "session", "behavior": "allow", "tool_name": "Bash"}]));
        assert_eq!((p["input"]["timeout_ms"].clone(), p["timeout_ms"].clone()), (json!(30_000), json!(35_000)));
        let line = p["input"]["command"].as_str().unwrap();
        assert!(line.starts_with("export FLOW_RUN='r-1' FLOW_STATION='it'\\''s'\n(\nmake test\n)\n"), "{line}");
        let at_most = call_params(&run_of("x", ENGINE_CALL_LIMIT, dir.path()));
        assert_eq!((at_most["input"]["timeout_ms"].clone(), at_most["timeout_ms"].clone()), (json!(120_000), json!(120_000)));
    }

    /// The line as the engine's Bash would run it: the run in its variables, its exit status read
    /// back from the end of what it printed, an `exit` in the command ending only the command.
    #[tokio::test]
    async fn the_line_hands_back_the_commands_status_and_output() {
        let dir = tempfile::tempdir().unwrap();
        let line = command_line(r#"echo "$FLOW_STATION"; echo oops >&2; exit 3"#, &env(&[("FLOW_STATION", "it's")]));
        let out = tokio::process::Command::new("bash").arg("-c").arg(&line).current_dir(dir.path()).output().await.unwrap();
        assert!(out.status.success(), "the line itself exits 0");
        let answer = json!({"ok": true, "value": {
            "stdout": String::from_utf8_lossy(&out.stdout), "stderr": String::from_utf8_lossy(&out.stderr),
            "exit_code": 0, "timed_out": false,
        }, "logs": []});
        let r = answered(&answer);
        assert_eq!((r.exit, r.output.as_str(), r.timed_out, r.error), (Some(3), "it's\noops\n", false, None));
    }

    #[test]
    fn the_engines_refusals_and_timeouts_are_said() {
        let r = answered(&json!({"ok": false, "error": {"code": "refused", "message": "denied by a rule"}}));
        assert_eq!(r.error.as_deref(), Some("the engine answered refused: denied by a rule"));
        let r = answered(&json!({"ok": false, "error": {"code": "timeout", "message": "too slow"}}));
        assert!(r.timed_out && r.error.is_none());
        let r = answered(&json!({"ok": true, "value": {"error": "Bash: this needs a person's answer", "timed_out": false}}));
        assert_eq!(r.error.as_deref(), Some("the engine's Bash: Bash: this needs a person's answer"));
        let r = answered(&json!({"ok": true, "value": {"error": "x\n[timed out after 1000ms]", "timed_out": true}}));
        assert!(r.timed_out && r.output.contains("timed out"));
        let cut = answered(&json!({"ok": true, "value": {"stdout": "lots of out", "stderr": "", "exit_code": 0}}));
        assert!(cut.error.unwrap().contains("exit status did not come back"));
        assert_eq!(cut.exit, None);
    }

    /// An engine that answers every call with `answer`, keeping what it was asked.
    struct Engine {
        asked: Mutex<Vec<(String, Value)>>,
        answer: Value,
    }

    #[async_trait::async_trait]
    impl EngineCall for Engine {
        async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
            self.asked.lock().unwrap().push((method.to_string(), params));
            Ok(self.answer.clone())
        }
    }

    /// Up to what the engine takes, a gate is the engine's; one allowed longer runs here, and says
    /// so.
    #[tokio::test]
    async fn a_gate_longer_than_the_engine_takes_runs_here_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Arc::new(Engine {
            asked: Mutex::new(vec![]),
            answer: json!({"ok": true, "value": {"stdout": format!("built\n{EXIT_MARK}0\n"), "stderr": "", "exit_code": 0}}),
        });
        let commands = HarnixCommands { engine: engine.clone() };
        let r = commands.run(run_of("make", ENGINE_CALL_LIMIT, dir.path())).await;
        assert_eq!((r.exit, r.output.as_str(), r.note), (Some(0), "built", None));
        assert_eq!(engine.asked.lock().unwrap()[0].0, "engine.plugin.call");
        let r = commands.run(run_of(r#"echo here "$FLOW_RUN""#, ENGINE_CALL_LIMIT + Duration::from_secs(1), dir.path())).await;
        assert_eq!((r.exit, r.output.as_str()), (Some(0), "here r-1\n"));
        assert_eq!(r.note.as_deref(), Some(RAN_HERE));
        assert_eq!(engine.asked.lock().unwrap().len(), 1, "the engine was not asked");
    }

    fn env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// In its directory, with the run's environment and nothing of this process's but the basics.
    #[tokio::test]
    async fn a_command_here_sees_the_run_and_the_basics_only() {
        std::env::set_var("HARNIX_FLOW_LOCAL_TEST_SECRET", "not for gates");
        let dir = tempfile::tempdir().unwrap();
        let r = run_here(
            r#"test -z "$HARNIX_FLOW_LOCAL_TEST_SECRET" && test -n "$PATH" && test "$(pwd -P)" = "$(cd "$FLOW_WORKSPACE" && pwd -P)" && echo built "$FLOW_RUN"; echo warned >&2"#,
            dir.path(),
            &env(&[("FLOW_RUN", "r-1"), ("FLOW_WORKSPACE", dir.path().to_str().unwrap())]),
            Duration::from_secs(30),
        )
        .await;
        assert_eq!((r.exit, r.output.as_str(), r.timed_out, r.error), (Some(0), "built r-1\nwarned\n", false, None));
        let r = run_here("echo nope >&2; exit 3", dir.path(), &[], Duration::from_secs(30)).await;
        assert_eq!((r.exit, r.output.as_str()), (Some(3), "nope\n"));
    }

    #[tokio::test]
    async fn a_command_here_that_runs_too_long_is_killed() {
        let dir = tempfile::tempdir().unwrap();
        let started = std::time::Instant::now();
        let r = run_here("sleep 30", dir.path(), &[], Duration::from_secs(1)).await;
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(r.timed_out && r.exit.is_none());
        let r = run_here("true", &dir.path().join("missing"), &[], Duration::from_secs(1)).await;
        assert!(r.error.unwrap().contains("did not start"));
    }
}
