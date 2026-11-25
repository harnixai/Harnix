//! What a package is allowed, and what it is given.
//!
//! An [`PackageSpec`] is the manifest's `[capabilities]` and `[[component]]`
//! limits after the person installing the package agreed to them. It is
//! resolved once, when the VM starts — paths expanded and checked — so no
//! decision at call time depends on anything a component
//! could influence between the check and the use.
//!
//! # Nothing is granted by omission
//!
//! [`Capabilities::default`] grants nothing: no environment, no storage, no
//! files (and the network is the lender's: [`crate::HttpFetcher`]). A component that declares nothing can compute and call
//! the hub methods the hub's own admission lets it call, and no more.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

/// Everything the VM needs to know about one package.
#[derive(Debug, Clone)]
pub struct PackageSpec {
    /// `<publisher>.<name>`; how the host's services are told which
    /// package is asking.
    pub id: String,
    pub capabilities: Capabilities,
    pub limits: Limits,
    pub dirs: PackageDirs,
    /// Handed to the backend's `init`.
    pub config: serde_json::Value,
}

/// The manifest's `[capabilities]`, as agreed to at install.
///
/// `calls` (which hub methods and topics the package may use) is not here:
/// it is the hub's admission that enforces it, against the subject
/// `ext:<package id>`, exactly as for a native extension's grants. Nor is `net`:
/// the hosts `http-request` may reach are judged by whoever the VM is lent
/// its network by ([`crate::HttpFetcher`]), where the request is made.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    /// The names `secret` may read, matched exactly: secrets the host keeps for the package
    /// (Harnix: the profile's `[ext.packages.secrets."<id>"]`), not the process's environment.
    pub env: Vec<String>,
    /// Ceiling on the key-value store, keys and values both counted.
    pub storage_bytes: u64,
    /// Directories preopened through WASI.
    pub fs: Vec<FsGrant>,
}

/// One preopened directory.
///
/// `path` must start at an anchor — `${data}` (the package's own data
/// directory) or `${project}` (read-only) — and may not contain `..`. An
/// unanchored path is refused rather than taken literally: `/` would read as
/// a grant of the whole machine, which is exactly the line a reviewer skims.
///
/// `${project}` has no single value for a package: it is the project of
/// the session whose tool call is running, so it is resolved per call
/// ([`crate::PackageVm::call_tool`]'s `project`), and the backend, which serves
/// every session at once, never has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsGrant {
    pub path: String,
    #[serde(default)]
    pub writable: bool,
}

/// Where the `${data}` anchor of [`FsGrant`] points for this package.
/// (`${project}` is the calling session's, given per tool call.)
#[derive(Debug, Clone, Default)]
pub struct PackageDirs {
    /// `${data}`. Created if it does not exist. Keep the key-value store
    /// ([`crate::FileKv`]) outside it: anything under `${data}` is the
    /// component's to rewrite when it is granted writable.
    pub data: PathBuf,
}

/// The manifest's `[[component]]` limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Linear memory for the whole package: the resident backend and
    /// every tool call running at the same moment, together.
    pub memory_bytes: u64,
    /// How long one call (a method, a tool, an event, `init`, `stop`) may
    /// take, waits on the host included.
    pub timeout: Duration,
}

impl Default for Limits {
    /// The manifest's defaults: 64 MiB, 30 s.
    fn default() -> Self {
        Self {
            memory_bytes: 64 * 1024 * 1024,
            timeout: Duration::from_secs(30),
        }
    }
}

/// Capabilities resolved against this package's directories.
#[derive(Debug, Clone, Default)]
pub(crate) struct Resolved {
    env: HashSet<String>,
    pub storage_bytes: u64,
    /// `${data}` grants, the same for every instance.
    pub preopens: Vec<Preopen>,
    /// `${project}` grants, checked here and placed per tool call.
    project: Vec<ProjectGrant>,
}

/// A `${project}` grant, checked but not yet placed: `rest` is the path
/// below the project (empty for the project itself).
#[derive(Debug, Clone)]
struct ProjectGrant {
    rest: String,
    guest: String,
}

#[derive(Debug, Clone)]
pub(crate) struct Preopen {
    pub host: PathBuf,
    /// Where the component sees it: `/data/…` or `/project/…`. Never the
    /// host's own path — where the package's files live on this machine
    /// is none of its business, and a stable name is what its code can be
    /// written against.
    pub guest: String,
    pub writable: bool,
}

impl Resolved {
    pub fn resolve(caps: &Capabilities, dirs: &PackageDirs) -> Result<Self> {
        let mut preopens = Vec::new();
        let mut project = Vec::new();
        for grant in &caps.fs {
            match resolve_grant(grant, dirs)? {
                Grant::Data(p) => preopens.push(p),
                Grant::Project(p) => project.push(p),
            }
        }
        Ok(Self {
            env: caps.env.iter().cloned().collect(),
            storage_bytes: caps.storage_bytes,
            preopens,
            project,
        })
    }

    /// The `${project}` grants placed under `project`, read-only. A granted
    /// subdirectory this project does not have is left out (the component
    /// sees it as absent) rather than failing the call: projects differ, and
    /// the grant was checked when the package started.
    pub fn project_preopens(&self, project: &Path) -> Vec<Preopen> {
        self.project
            .iter()
            .filter_map(|g| {
                let host = project.join(&g.rest);
                if host.is_dir() {
                    Some(Preopen {
                        host,
                        guest: g.guest.clone(),
                        writable: false,
                    })
                } else {
                    tracing::debug!(dir = %host.display(), "a granted project directory is absent here");
                    None
                }
            })
            .collect()
    }

    pub fn allows_env(&self, key: &str) -> bool {
        self.env.contains(key)
    }
}

enum Grant {
    Data(Preopen),
    Project(ProjectGrant),
}

fn resolve_grant(grant: &FsGrant, dirs: &PackageDirs) -> Result<Grant> {
    let raw = grant.path.as_str();
    let (anchor, rest, guest_root) = if let Some(rest) = raw.strip_prefix("${data}") {
        (Some(dirs.data.clone()), rest, "/data")
    } else if let Some(rest) = raw.strip_prefix("${project}") {
        if grant.writable {
            bail!("`{raw}`: the project is offered read-only");
        }
        (None, rest, "/project")
    } else {
        bail!(
            "capability path `{raw}` must start with ${{data}} or ${{project}} — an unanchored \
             path would grant more than a reviewer can judge"
        );
    };
    if !rest.is_empty() && !rest.starts_with('/') {
        bail!("capability path `{raw}`: expected a `/` after the anchor");
    }
    let rest = rest.trim_start_matches('/');
    if Path::new(rest)
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        bail!("capability path `{raw}` may not contain `..`, `.` or a root");
    }
    let guest = if rest.is_empty() {
        guest_root.to_string()
    } else {
        format!("{guest_root}/{rest}")
    };
    let Some(anchor) = anchor else {
        return Ok(Grant::Project(ProjectGrant {
            rest: rest.to_string(),
            guest,
        }));
    };
    let host = anchor.join(rest);
    std::fs::create_dir_all(&host)
        .with_context(|| format!("creating {} for `{raw}`", host.display()))?;
    Ok(Grant::Data(Preopen {
        host,
        guest,
        writable: grant.writable,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(caps: Capabilities, dirs: &PackageDirs) -> Result<Resolved> {
        Resolved::resolve(&caps, dirs)
    }

    fn dirs() -> (tempfile::TempDir, PackageDirs, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("project");
        std::fs::create_dir_all(project.join("src")).unwrap();
        let dirs = PackageDirs {
            data: tmp.path().join("data"),
        };
        (tmp, dirs, project)
    }

    #[test]
    fn nothing_declared_grants_nothing() {
        let r = resolve(Capabilities::default(), &PackageDirs::default()).unwrap();
        assert!(!r.allows_env("PATH"));
        assert!(r.preopens.is_empty());
        assert_eq!(r.storage_bytes, 0);
    }

    #[test]
    fn env_is_exact_and_case_sensitive() {
        let r = resolve(
            Capabilities {
                env: vec!["TOKEN".into()],
                ..Default::default()
            },
            &PackageDirs::default(),
        )
        .unwrap();
        assert!(r.allows_env("TOKEN"));
        assert!(!r.allows_env("token"));
        assert!(!r.allows_env("TOKEN_2"));
    }

    #[test]
    fn grants_resolve_under_their_anchor_and_hide_the_host_path() {
        let (_tmp, dirs, project) = dirs();
        let r = resolve(
            Capabilities {
                fs: vec![
                    FsGrant {
                        path: "${data}".into(),
                        writable: true,
                    },
                    FsGrant {
                        path: "${data}/cache".into(),
                        writable: true,
                    },
                    FsGrant {
                        path: "${project}/src".into(),
                        writable: false,
                    },
                ],
                ..Default::default()
            },
            &dirs,
        )
        .unwrap();
        let guests: Vec<&str> = r.preopens.iter().map(|p| p.guest.as_str()).collect();
        assert_eq!(
            guests,
            ["/data", "/data/cache"],
            "the project is not the backend's"
        );
        assert!(
            dirs.data.join("cache").is_dir(),
            "the data directory is created"
        );
        let placed = r.project_preopens(&project);
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].guest, "/project/src");
        assert_eq!(placed[0].host, project.join("src"));
        assert!(!placed[0].writable);
    }

    #[test]
    fn a_project_grant_is_placed_per_call_and_left_out_where_absent() {
        let (tmp, dirs, project) = dirs();
        let r = resolve(
            Capabilities {
                fs: vec![
                    FsGrant {
                        path: "${project}".into(),
                        writable: false,
                    },
                    FsGrant {
                        path: "${project}/docs".into(),
                        writable: false,
                    },
                ],
                ..Default::default()
            },
            &dirs,
        )
        .unwrap();
        assert!(r.preopens.is_empty());
        let placed = r.project_preopens(&project);
        assert_eq!(placed.len(), 1, "this project has no docs/");
        assert_eq!(placed[0].guest, "/project");
        let other = tmp.path().join("other");
        std::fs::create_dir_all(other.join("docs")).unwrap();
        let placed: Vec<String> = r
            .project_preopens(&other)
            .into_iter()
            .map(|p| p.guest)
            .collect();
        assert_eq!(placed, ["/project", "/project/docs"]);
    }

    #[test]
    fn unanchored_traversing_and_writable_project_grants_are_refused() {
        let (_tmp, dirs, _project) = dirs();
        for (path, writable, says) in [
            ("/", false, "must start with"),
            ("${data}/../..", true, "may not contain"),
            ("${data}/./x", true, "may not contain"),
            ("${data}x", true, "expected a `/`"),
            ("${project}", true, "read-only"),
            ("${project}/../x", false, "may not contain"),
        ] {
            let err = resolve(
                Capabilities {
                    fs: vec![FsGrant {
                        path: path.into(),
                        writable,
                    }],
                    ..Default::default()
                },
                &dirs,
            )
            .err()
            .unwrap_or_else(|| panic!("`{path}` should be refused"))
            .to_string();
            assert!(err.contains(says), "`{path}`: {err}");
        }
    }
}
