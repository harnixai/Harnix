//! How a command gate's command runs in Harnix (`runner::Commands`): the flow library runs no
//! program itself.
//!
//! [`LocalCommands`] runs it here, `sh -c` on this machine.

use std::time::Duration;

use crate::runner::{CommandResult, CommandRun, Commands};

/// What a command run here keeps of this process's environment.
const BASICS: &[&str] = &["PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "LC_CTYPE", "TMPDIR", "TERM", "SHELL"];
/// How much of each output stream is read and held at most.
const READ: usize = 64 * 1024;

/// A command run on this machine: `sh -c` in its directory, with the run's environment and only
/// the basics of this process's (`PATH`, `HOME`, the locale, `TMPDIR`…) — no provider key, no hook
/// secret. It runs in a process group of its own, killed whole when it runs out of time; the end
/// of each output stream is kept.
pub(crate) struct LocalCommands;

#[async_trait::async_trait]
impl Commands for LocalCommands {
    async fn run(&self, c: CommandRun) -> CommandResult {
        run_here(&c.command, &c.cwd, &c.env, c.timeout).await
    }
}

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
