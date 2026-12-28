//! macOS: the child is exec'd as `sandbox-exec -p <profile> <program> …`, so it starts inside the
//! sandbox and cannot leave it; what it starts inherits it. Descriptors it inherited survive both
//! execs.
//!
//! `sandbox-exec` is marked deprecated by Apple and still ships. Were it taken away, a sandboxed
//! spawn fails saying so, and this becomes a call to `sandbox_init`.

use std::io;
use std::path::{Path, PathBuf};

use super::{text, SandboxSpec};

/// The tool, at the one place it is ever installed.
pub const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

/// Where the shells and tools the child starts are: run inside its sandbox, read and executed.
const SYSTEM_TOOLS: &[&str] = &["/bin", "/usr/bin"];

/// What the system's tools read to find their way, read only: `xcode-select`'s choice of developer
/// directory, which `/usr/bin/git` and the other shims in `/usr/bin` go through, and
/// `/private/var/select`, where `/bin/sh` learns which shell it is.
const SYSTEM_READ: &[&str] = &["/private/var/db/xcode_select_link", "/private/var/select"];

/// The one unix socket outside its own paths the child connects to: the system's name resolver.
const SYSTEM_SOCKETS: &[&str] = &["/private/var/run/mDNSResponder"];

/// Mach services the child looks up: certificate trust (`trustd`) and name resolution
/// (`mDNSResponder`), for the model its own engine calls.
const MACH_SERVICES: &[&str] = &[
    "com.apple.trustd",
    "com.apple.trustd.agent",
    "com.apple.dnssd.service",
    "com.apple.mDNSResponder",
];

#[cfg(target_os = "macos")]
pub(crate) fn available() -> Result<(), super::Unavailable> {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::metadata(SANDBOX_EXEC) {
        Ok(m) if m.is_file() && m.permissions().mode() & 0o111 != 0 => Ok(()),
        _ => Err(super::Unavailable(format!(
            "{SANDBOX_EXEC} is not on this system, so child processes cannot be sandboxed"
        ))),
    }
}

/// The developer directory the shims in `/usr/bin` run their tools from (`xcode-select -p`, asked
/// once, with nothing of this process's environment, as the child has none of it): read and
/// executed in the sandbox. `None` when there is none, and then a shim fails as it would anywhere.
fn developer_dir() -> Option<&'static Path> {
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        if !cfg!(target_os = "macos") {
            return None;
        }
        let out = std::process::Command::new("/usr/bin/xcode-select").arg("-p").env_clear().output().ok()?;
        let dir = String::from_utf8(out.stdout).ok()?;
        let dir = Path::new(dir.trim());
        (out.status.success() && dir.is_absolute()).then(|| std::fs::canonicalize(dir).ok()).flatten()
    })
    .as_deref()
}

/// Xcode's git shim starts xcodebuild, which loads libraries outside Developer.
/// Standalone Command Line Tools have no such sibling directories.
fn xcode_frameworks(dir: &Path) -> Vec<PathBuf> {
    if !dir.ends_with("Contents/Developer") {
        return Vec::new();
    }
    let Some(bundle) = dir.ancestors().nth(2).filter(|p| p.extension().is_some_and(|ext| ext == "app")) else {
        return Vec::new();
    };
    ["Frameworks", "SharedFrameworks"].map(|name| bundle.join("Contents").join(name)).into()
}

/// The profile `program` runs under: everything denied but what `bsd.sb` lets any program do
/// (the system's libraries, the dyld cache, `/dev/null`, `/dev/urandom`, file metadata) and what
/// is added here. A path is named by its real path, which is what the sandbox compares
/// (`/var/folders/…` is `/private/var/folders/…`); `program` is taken to be one already.
///
/// The network is IP out to anywhere, and nothing in: no address of this machine's is bound or
/// listened on, so no port of it is taken from under a server the product sends to (a model
/// provider on `localhost`, with its key). The child talks to the product over the descriptors it
/// inherited, and serves nothing. A unix socket is not reached by its
/// address but by a path, and the paths are this user's — the product's daemons, an agent, a
/// container runtime: the child binds and connects to one only under the paths it writes, and to
/// the system's name resolver ([`SYSTEM_SOCKETS`]). What it inherited is not connected to, and
/// stays open to it.
pub fn profile(spec: &SandboxSpec, program: &Path) -> io::Result<String> {
    let program = quote(text(program)?);
    let subpaths = |paths: &[PathBuf]| -> io::Result<String> {
        let mut out = String::new();
        for path in paths {
            let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
            out.push_str(&format!(" (subpath {})", quote(text(&real)?)));
        }
        Ok(out)
    };
    let mut tools: String = SYSTEM_TOOLS.iter().map(|t| format!(" (subpath {})", quote(t))).collect();
    let mut system: String = SYSTEM_READ.iter().map(|p| format!(" (subpath {})", quote(p))).collect();
    if let Some(dir) = developer_dir() {
        tools.push_str(&format!(" (subpath {})", quote(text(dir)?)));
        for path in xcode_frameworks(dir) {
            system.push_str(&format!(" (subpath {})", quote(text(&path)?)));
        }
    }
    let read_write = subpaths(&spec.read_write)?;
    let read_only = subpaths(&spec.read_only)?;
    let own_sockets = |side: &str| -> io::Result<String> {
        let mut out = String::new();
        for path in &spec.read_write {
            let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
            out.push_str(&format!(" ({side} unix-socket (subpath {}))", quote(text(&real)?)));
        }
        Ok(out)
    };
    let system_sockets: String = SYSTEM_SOCKETS.iter().map(|p| format!(" (remote unix-socket (path-literal {}))", quote(p))).collect();
    let services: String = MACH_SERVICES.iter().map(|s| format!(" (global-name {})", quote(s))).collect();

    let mut p = String::from("(version 1)\n(deny default)\n(import \"bsd.sb\")\n");
    p.push_str("(allow process-fork)\n");
    p.push_str(&format!("(allow process-exec (literal {program}){tools})\n"));
    p.push_str(&format!("(allow file-read* (literal {program}){tools}{system}{read_only}{read_write})\n"));
    // A rule with no filter allows everything: none at all when there is nothing to write.
    if !read_write.is_empty() {
        p.push_str(&format!("(allow file-write*{read_write})\n"));
    }
    p.push_str("(allow file-read* file-write-data (literal \"/dev/null\") (literal \"/dev/urandom\"))\n");
    p.push_str("(allow network-outbound (remote ip))\n");
    p.push_str(&format!("(allow network-outbound{}{system_sockets})\n", own_sockets("remote")?));
    // A rule with no filter allows everything: none at all when there is nothing to write.
    if !spec.read_write.is_empty() {
        p.push_str(&format!("(allow network-bind{})\n", own_sockets("local")?));
    }
    p.push_str(&format!("(allow mach-lookup{services})\n"));
    p.push_str("(allow sysctl-read)\n");
    p.push_str("(allow process-info* (target self))\n");
    // Its own children, which share this sandbox; not the product, nor anything else.
    p.push_str("(allow signal (target same-sandbox))\n");
    Ok(p)
}

/// `s` as a profile's string literal.
fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framework_access_is_limited_to_the_selected_xcode_bundle() {
        let contents = Path::new("/Applications/Xcode Beta.app/Contents");
        assert_eq!(xcode_frameworks(&contents.join("Developer")), [contents.join("Frameworks"), contents.join("SharedFrameworks")]);
        assert!(xcode_frameworks(Path::new("/Library/Developer/CommandLineTools")).is_empty());
        assert!(xcode_frameworks(Path::new("/tmp/Contents/Developer")).is_empty());
    }

    #[test]
    fn the_profile_lets_the_child_reach_its_own_paths_and_no_others() {
        let spec = SandboxSpec::new().read_write("/s/ext/a.b/run").read_only("/s/ext/a.b/0.1.0");
        let p = profile(&spec, Path::new("/opt/product")).unwrap();
        assert!(p.starts_with("(version 1)\n(deny default)\n"), "{p}");
        assert!(p.contains("(allow process-exec (literal \"/opt/product\") (subpath \"/bin\") (subpath \"/usr/bin\")"), "{p}");
        assert!(p.contains("(allow file-write* (subpath \"/s/ext/a.b/run\"))"), "{p}");
        assert!(p.contains("(subpath \"/s/ext/a.b/0.1.0\") (subpath \"/s/ext/a.b/run\"))"), "{p}");
        assert!(!p.contains("file-write* (subpath \"/s/ext/a.b/0.1.0\")"), "{p}");
    }

    #[test]
    fn what_the_systems_tools_read_is_read_only() {
        let p = profile(&SandboxSpec::new().read_write("/run"), Path::new("/opt/product")).unwrap();
        let rule = |allow: &str| p.lines().find(|l| l.starts_with(allow)).unwrap_or_default().to_string();
        let mut paths: Vec<PathBuf> = SYSTEM_READ.iter().map(PathBuf::from).collect();
        if let Some(dir) = developer_dir() {
            paths.extend(xcode_frameworks(dir));
        }
        for path in paths {
            let path = format!("(subpath {})", quote(text(&path).unwrap()));
            assert!(rule("(allow file-read*").contains(&path), "{p}");
            assert!(!rule("(allow file-write*").contains(&path), "{p}");
            assert!(!rule("(allow process-exec").contains(&path), "{p}");
        }
    }

    #[test]
    fn nothing_to_write_is_no_write_rule_at_all() {
        let p = profile(&SandboxSpec::new().read_only("/pkg"), Path::new("/opt/product")).unwrap();
        assert!(!p.contains("(allow file-write*"), "{p}");
        assert!(!p.lines().any(|l| l == "(allow network-bind)"), "{p}");
    }

    /// IP is open going out and closed coming in; a unix socket only under its own paths, and the
    /// system's name resolver: not the product's daemons', nor any other of this user's.
    #[test]
    fn a_unix_socket_is_reached_only_under_its_own_paths() {
        let p = profile(&SandboxSpec::new().read_write("/s/ext/a.b/run").read_only("/pkg"), Path::new("/opt/product")).unwrap();
        assert!(!p.contains("(allow network*)"), "{p}");
        assert!(p.contains("(allow network-outbound (remote ip))\n"), "{p}");
        assert!(!p.contains("(local ip)"), "an address of this machine's is bound or listened on: {p}");
        assert!(!p.contains("network-inbound"), "{p}");
        assert!(p.contains("(allow network-outbound (remote unix-socket (subpath \"/s/ext/a.b/run\")) (remote unix-socket (path-literal \"/private/var/run/mDNSResponder\")))"), "{p}");
        assert!(p.contains("(allow network-bind (local unix-socket (subpath \"/s/ext/a.b/run\")))"), "{p}");
        assert!(!p.contains("unix-socket (subpath \"/pkg\")"), "{p}");
    }

    #[test]
    fn a_path_is_quoted() {
        let p = profile(&SandboxSpec::new().read_write("/a \"b\"\\c"), Path::new("/p")).unwrap();
        assert!(p.contains(r#"(subpath "/a \"b\"\\c")"#), "{p}");
    }
}
