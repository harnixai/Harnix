//! A child started with a sandbox: on macOS inside `sandbox-exec`, on Linux under Landlock applied
//! between fork and exec. What a real extension process can reach under it is
//! `crates/pkg-proc/tests/sandbox.rs`.

use std::time::Duration;

use harnix_supervise::{ChildSpec, SandboxSpec};

/// What `/bin/sh -c <script>` wrote to `out` in `dir`, run under `spec`.
async fn run(spec: SandboxSpec, script: &str, out: &std::path::Path) -> String {
    let mut child = ChildSpec::new("/bin/sh").args(["-c", script]).sandbox(spec).spawn().expect("it starts sandboxed");
    tokio::time::timeout(Duration::from_secs(10), child.wait()).await.unwrap().unwrap();
    std::fs::read_to_string(out).unwrap_or_default()
}

/// macOS always runs it; Linux when Landlock and Yama are there, and otherwise says it did not.
#[tokio::test]
async fn a_sandboxed_child_reaches_its_own_directory_and_not_the_one_beside_it() {
    if let Err(why) = harnix_supervise::sandbox::available() {
        if cfg!(target_os = "macos") {
            panic!("macOS has `sandbox-exec`: {why}");
        }
        eprintln!("not run: {why}");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let (own, beside) = (root.join("own"), root.join("beside"));
    std::fs::create_dir_all(&own).unwrap();
    std::fs::create_dir_all(&beside).unwrap();
    std::fs::write(beside.join("secret"), "s").unwrap();
    let out = own.join("out");
    // The write in a subshell: a redirection that fails on `:` (a special built-in) ends a POSIX
    // shell such as dash, Linux's `/bin/sh`, before it could say so.
    let script = format!(
        "cat {secret} >/dev/null 2>&1 && echo read >> {out} || echo refused >> {out}; ( : > {beside}/x ) 2>/dev/null && echo wrote >> {out} || echo refused >> {out}",
        secret = beside.join("secret").display(),
        beside = beside.display(),
        out = out.display(),
    );
    assert_eq!(run(SandboxSpec::new().read_write(&own), &script, &out).await, "refused\nrefused\n");
    assert!(!beside.join("x").exists());
}

#[tokio::test]
async fn a_relative_sandbox_path_is_refused_before_anything_starts() {
    let e = ChildSpec::new("/bin/sh").args(["-c", "true"]).sandbox(SandboxSpec::new().read_only("pkg")).spawn().err().unwrap();
    assert!(e.to_string().contains("not absolute"), "{e}");
}

/// A unix socket is reached by its path, and a path of this user's reaches whatever listens on it
/// — the product's own daemons, an agent, a container runtime: on macOS a sandboxed child connects
/// to one only under the paths it writes. Linux has no rule for it (Landlock), and runs none.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_sandboxed_child_connects_to_a_unix_socket_only_under_its_own_paths() {
    use std::io::Write as _;
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let (own, beside) = (root.join("own"), root.join("beside"));
    std::fs::create_dir_all(&own).unwrap();
    std::fs::create_dir_all(&beside).unwrap();
    for dir in [&own, &beside] {
        let listener = std::os::unix::net::UnixListener::bind(dir.join("s.sock")).unwrap();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let _ = stream.write_all(b"reached\n");
            }
        });
    }
    let out = own.join("out");
    let script = format!(
        "/usr/bin/nc -U {own} </dev/null >> {out} 2>/dev/null; echo - >> {out}; /usr/bin/nc -U {beside} </dev/null >> {out} 2>/dev/null; echo - >> {out}",
        own = own.join("s.sock").display(),
        beside = beside.join("s.sock").display(),
        out = out.display(),
    );
    // Unsandboxed, both are reached: the test tells them apart.
    let plain = ChildSpec::new("/bin/sh").args(["-c", &script]).spawn().expect("it starts");
    let mut plain = plain;
    tokio::time::timeout(Duration::from_secs(10), plain.wait()).await.unwrap().unwrap();
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "reached\n-\nreached\n-\n");
    std::fs::remove_file(&out).unwrap();
    assert_eq!(run(SandboxSpec::new().read_write(&own), &script, &out).await, "reached\n-\n-\n");
}

/// A sandboxed child listens on no IP address: a port of this machine's it took could be where
/// the product sends a model provider's key (`harnix-ext-package.md` §1). Going out stays open:
/// it reaches a listener of the test's.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_sandboxed_child_listens_on_no_ip_address_and_still_connects_out() {
    let tmp = tempfile::tempdir().unwrap();
    let own = std::fs::canonicalize(tmp.path()).unwrap();
    let theirs = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let reach = theirs.local_addr().unwrap().port();
    std::thread::spawn(move || while theirs.accept().is_ok() {});
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let out = own.join("out");
    let script = format!(
        "(/usr/bin/nc -l 127.0.0.1 {free} </dev/null >/dev/null 2>&1; echo \"listen exited $?\" >> {out}) & sleep 1; echo waited >> {out}; kill $! 2>/dev/null; \
         /usr/bin/nc -z -G 5 127.0.0.1 {reach} >/dev/null 2>&1 && echo reached >> {out} || echo unreached >> {out}",
        out = out.display(),
    );
    let said = run(SandboxSpec::new().read_write(&own), &script, &out).await;
    assert_eq!(said.lines().next(), Some("listen exited 1"), "{said}");
    assert!(said.contains("reached\n") && !said.contains("unreached"), "{said}");
}
