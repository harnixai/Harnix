//! The library's own process backend (feature `plain-exec`): a plain child process, nothing of the
//! profile enforced, and every outcome says so (`Enforcement::none`). Off by default: a library
//! taken into an application starts no process of a flow's but through the host's [`Exec`]. A
//! host that can confine a process (a sandbox profile, a namespace) gives its own `Exec`, and may
//! still start the process itself with [`run_plain`] once it has wrapped the request; a tool that
//! runs flows on the machine it is on (`examples/flowctl.rs`) gives this one.

use std::time::{Duration, Instant};

use async_trait::async_trait;

use crate::kernel::host::{Enforcement, Exec, ExecError, ExecOutcome, ExecRequest, OutputKeep};

/// How long the output of a process killed for its time is still read: what it printed up to
/// then, unless something it left behind holds the pipes open.
const DRAIN_AFTER_KILL: Duration = Duration::from_secs(2);

/// The library's backend: a plain child process, nothing confined.
pub struct PlainExec;

#[async_trait]
impl Exec for PlainExec {
    async fn run(&self, req: ExecRequest) -> Result<ExecOutcome, ExecError> {
        run_plain(req, Enforcement::none("plain")).await
    }
}

/// Start `req` as a child process and wait for it: its own process group (killed whole when it
/// runs out of time), its environment only what the request gives unless it inherits, stdin what
/// it gives or nothing, each output stream kept as `keep` says. `enforced` is what the caller made
/// of the profile before (a backend that wrapped `argv` in a confinement says what it gave).
pub async fn run_plain(req: ExecRequest, enforced: Enforcement) -> Result<ExecOutcome, ExecError> {
    use std::process::Stdio;
    use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
    let Some((program, args)) = req.argv.split_first() else {
        return Err(ExecError::NotStarted("argv is empty: it is the program and its arguments".into()));
    };
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args).current_dir(&req.cwd);
    if !req.inherit_env {
        cmd.env_clear();
    }
    cmd.envs(req.env.iter().map(|(k, v)| (k, v)))
        .stdin(if req.stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    let started = Instant::now();
    let mut child = cmd.spawn().map_err(|e| ExecError::NotStarted(format!("{program}: {e}")))?;
    let pid = child.id();
    // A future that is dropped (the caller gave up) kills the whole group, not only the child
    // `kill_on_drop` knows of; a run that ends by itself or by its time disarms it.
    let mut group = GroupGuard(pid);
    let feed = {
        let (text, pipe) = (req.stdin, child.stdin.take());
        // Written beside the reading: a process that answers as it reads would fill its pipe and
        // wait for us while we wait for it.
        async move {
            if let (Some(t), Some(mut p)) = (text, pipe) {
                let _ = p.write_all(&t).await;
                let _ = p.shutdown().await;
            }
        }
    };
    let keep = req.keep;
    let read = |r: Option<Box<dyn AsyncRead + Unpin + Send>>| async move {
        let mut kept = Kept::new(keep);
        let Some(mut r) = r else { return kept };
        let mut buf = [0u8; 8192];
        while let Ok(n) = r.read(&mut buf).await {
            if n == 0 {
                break;
            }
            kept.push(&buf[..n]);
        }
        kept
    };
    let out = read(child.stdout.take().map(|o| Box::new(o) as _));
    let err = read(child.stderr.take().map(|o| Box::new(o) as _));
    let all = async {
        let ((), o, e, status) = tokio::join!(feed, out, err, child.wait());
        (o, e, status)
    };
    tokio::pin!(all);
    let (o, e, status) = tokio::select! {
        r = &mut all => {
            let (o, e, status) = r;
            (o, e, Some(status))
        }
        _ = tokio::time::sleep(req.timeout) => {
            // The whole group: a test runner's children too.
            kill_group(pid);
            match tokio::time::timeout(DRAIN_AFTER_KILL, &mut all).await {
                Ok((o, e, _)) => (o, e, None),
                Err(_) => (Kept::new(keep), Kept::new(keep), None),
            }
        }
    };
    group.0 = None;
    let ms = started.elapsed().as_millis() as u64;
    let (code, signal, timed_out) = match status {
        None => (None, None, true),
        Some(Ok(s)) => (s.code(), signal_of(&s), false),
        Some(Err(e)) => return Err(ExecError::Lost(e.to_string())),
    };
    let truncated = o.cut || e.cut;
    Ok(ExecOutcome { code, signal, stdout: o.finish(), stderr: e.finish(), timed_out, truncated, ms, enforced })
}

/// Kills a process group when dropped while armed.
struct GroupGuard(Option<u32>);

impl Drop for GroupGuard {
    fn drop(&mut self) {
        kill_group(self.0);
    }
}

#[cfg(unix)]
fn kill_group(pid: Option<u32>) {
    if let Some(pid) = pid.and_then(|p| i32::try_from(p).ok()) {
        // SAFETY: a signal sent to a process group this process made; no memory is touched.
        unsafe {
            libc::kill(-pid, libc::SIGKILL);
        }
    }
}

#[cfg(not(unix))]
fn kill_group(_: Option<u32>) {}

#[cfg(unix)]
fn signal_of(s: &std::process::ExitStatus) -> Option<i32> {
    std::os::unix::process::ExitStatusExt::signal(s)
}

#[cfg(not(unix))]
fn signal_of(_: &std::process::ExitStatus) -> Option<i32> {
    None
}

/// One output stream as it is read: its head or its tail up to the limit, and whether more came.
struct Kept {
    keep: OutputKeep,
    bytes: Vec<u8>,
    cut: bool,
}

impl Kept {
    fn new(keep: OutputKeep) -> Self {
        Self { keep, bytes: vec![], cut: false }
    }

    fn push(&mut self, data: &[u8]) {
        match self.keep {
            OutputKeep::Head(n) => {
                let room = n.saturating_sub(self.bytes.len());
                self.bytes.extend_from_slice(&data[..room.min(data.len())]);
                self.cut |= data.len() > room;
            }
            OutputKeep::Tail(n) => {
                self.bytes.extend_from_slice(data);
                // Drained in steps, not on every read: a long output is not copied byte by byte.
                if self.bytes.len() > 2 * n {
                    self.bytes.drain(..self.bytes.len() - n);
                    self.cut = true;
                }
            }
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if let OutputKeep::Tail(n) = self.keep {
            if self.bytes.len() > n {
                self.bytes.drain(..self.bytes.len() - n);
            }
        }
        self.bytes
    }
}

/// A backend that runs as [`PlainExec`] does and keeps every request it was given, for the
/// library's own tests.
#[cfg(all(test, feature = "runner"))]
#[derive(Default)]
pub(crate) struct Recording(pub std::sync::Mutex<Vec<ExecRequest>>);

#[cfg(all(test, feature = "runner"))]
impl Recording {
    pub fn requests(&self) -> Vec<ExecRequest> {
        self.0.lock().unwrap().clone()
    }
}

#[cfg(all(test, feature = "runner"))]
#[async_trait]
impl Exec for Recording {
    async fn run(&self, req: ExecRequest) -> Result<ExecOutcome, ExecError> {
        self.0.lock().unwrap().push(req.clone());
        run_plain(req, Enforcement::none("recording")).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(argv: &[&str], timeout: u64) -> ExecRequest {
        let mut r = ExecRequest::new(argv.iter().map(|s| s.to_string()).collect(), std::env::temp_dir(), Duration::from_secs(timeout));
        r.env = std::env::var_os("PATH").map(|p| ("PATH".into(), p)).into_iter().collect();
        r
    }

    #[tokio::test]
    async fn a_plain_process_gets_its_arguments_as_they_are_and_says_nothing_was_enforced() {
        let got = PlainExec.run(req(&["printf", "%s|", "a;b", "$(x)"], 5)).await.unwrap();
        assert_eq!(String::from_utf8_lossy(&got.stdout), "a;b|$(x)|");
        assert_eq!((got.code, got.timed_out, got.truncated), (Some(0), false, false));
        assert_eq!(got.enforced, Enforcement::none("plain"));
    }

    #[tokio::test]
    async fn output_is_cut_at_its_head_or_its_tail_and_says_so() {
        let mut r = req(&["sh", "-c", "printf 0123456789"], 5);
        r.keep = OutputKeep::Head(4);
        let got = PlainExec.run(r.clone()).await.unwrap();
        assert_eq!((got.stdout.as_slice(), got.truncated), (&b"0123"[..], true));
        r.keep = OutputKeep::Tail(4);
        let got = PlainExec.run(r).await.unwrap();
        assert_eq!((got.stdout.as_slice(), got.truncated), (&b"6789"[..], true));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_run_that_is_dropped_kills_the_whole_group() {
        let d = tempfile::tempdir().unwrap();
        let mut r = req(&["sh", "-c", "sleep 30 & echo $! > pid; wait"], 60);
        r.cwd = d.path().to_path_buf();
        // Run until the grandchild is there, then give up on it (the future is dropped).
        let waited = {
            let run = PlainExec.run(r);
            tokio::pin!(run);
            let appears = async {
                while !d.path().join("pid").is_file() || std::fs::read_to_string(d.path().join("pid")).unwrap_or_default().trim().is_empty() {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            };
            tokio::select! { _ = &mut run => false, _ = appears => true }
        };
        assert!(waited, "still running when given up on");
        let pid: i32 = std::fs::read_to_string(d.path().join("pid")).unwrap().trim().parse().unwrap();
        // SAFETY: signal 0 only asks whether the process is there.
        let alive = || unsafe { libc::kill(pid, 0) == 0 };
        for _ in 0..50 {
            if !alive() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(!alive(), "the grandchild is gone with its group");
    }

    #[tokio::test]
    async fn stdin_is_given_and_a_process_out_of_time_is_killed_with_its_group() {
        let mut r = req(&["cat"], 5);
        r.stdin = Some(b"fed".to_vec());
        assert_eq!(PlainExec.run(r).await.unwrap().stdout, b"fed");
        let t = Instant::now();
        let got = PlainExec.run(req(&["sh", "-c", "sleep 30 & sleep 30"], 1)).await.unwrap();
        assert!(got.timed_out && got.code.is_none(), "{got:?}");
        assert!(t.elapsed() < Duration::from_secs(10));
        assert!(matches!(PlainExec.run(req(&["no-such-program-here"], 5)).await, Err(ExecError::NotStarted(_))));
    }
}
