//! A package's skills, at `<state>/ext/<id>/skills/`: the directory the hub lists to the sessions
//! that see the package (`harnix_hub`'s `skills.rs`).
//!
//! The directory is written here, from the version unpacked, and is the engine's to read: it
//! watches the directory itself. So it is never replaced as a whole — what moves is what is in it.

use std::path::Path;

use harnix_host_api::SkillSource;
use harnix_pkg::acquire::internal;
use harnix_pkg::package;

use crate::records::InstallRecord;
use crate::State;

pub(crate) const SKILLS: &str = "skills";
const NEW: &str = "skills.new";
const OLD: &str = "skills.old";

type Rpc<T> = harnix_ext::Rpc<T>;

fn io(path: &Path, e: std::io::Error) -> harnix_ext::RpcError {
    internal(format!("{}: {e}", path.display()))
}

fn remove(path: &Path) -> Rpc<()> {
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io(path, e)),
    }
}

/// The package's skills, from the version unpacked at `root`, put at `<package_dir>/skills`. Written
/// beside it first and moved in entry by entry: a skill directory the engine watches stays the
/// same directory (the watch follows it, on Linux by its inode, so a directory renamed over it
/// would go unwatched).
pub(crate) fn sync(package_dir: &Path, root: &Path) -> Rpc<()> {
    let target = package_dir.join(SKILLS);
    let (new, old) = (package_dir.join(NEW), package_dir.join(OLD));
    // What an interrupted run left.
    remove(&new)?;
    remove(&old)?;
    let inspected = package::inspect_dir(root).map_err(|e| internal(format!("{}: {e}", root.display())))?;
    if inspected.skills.is_empty() {
        return remove(&target);
    }
    let source = root.join("agent").join(SKILLS);
    for name in &inspected.skills {
        let from = source.join(name);
        let mut files = Vec::new();
        package::walk(&from, &from, &mut files).map_err(|e| io(&from, e))?;
        // A skill that is an empty directory is still a skill directory.
        std::fs::create_dir_all(new.join(name)).map_err(|e| io(&new, e))?;
        for (relative, path) in files {
            let to = new.join(name).join(&relative);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|e| io(parent, e))?;
            }
            std::fs::copy(&path, &to).map_err(|e| io(&to, e))?;
        }
    }
    if !target.is_dir() {
        return std::fs::rename(&new, &target).map_err(|e| io(&target, e));
    }
    std::fs::create_dir_all(&old).map_err(|e| io(&old, e))?;
    for entry in std::fs::read_dir(&target).map_err(|e| io(&target, e))?.flatten() {
        std::fs::rename(entry.path(), old.join(entry.file_name())).map_err(|e| io(&entry.path(), e))?;
    }
    for entry in std::fs::read_dir(&new).map_err(|e| io(&new, e))?.flatten() {
        std::fs::rename(entry.path(), target.join(entry.file_name())).map_err(|e| io(&entry.path(), e))?;
    }
    remove(&old)?;
    remove(&new)
}

/// Whether the package has skills here.
pub(crate) fn has(package_dir: &Path) -> bool {
    package_dir.join(SKILLS).is_dir()
}

/// The skills of the packages that are switched on, and the spaces each declared, as the hub is
/// told them: replaces the last. A package switched off lists none.
pub(crate) fn publish(state: &State) {
    let (records, _) = crate::records::read_all(&state.dir);
    let sources = records.iter().filter(|r| r.enabled).filter_map(|r| source(state, r)).collect();
    state.host.skill_sources(sources);
}

fn source(state: &State, record: &InstallRecord) -> Option<SkillSource> {
    let package_dir = state.package_dir(&record.id);
    if !has(&package_dir) {
        return None;
    }
    let manifest = harnix_pkg::acquire::manifest_in(&package_dir.join(&record.version)).ok()?;
    let spaces = manifest.spaces.iter().map(|s| s.id.clone()).collect();
    Some(SkillSource::new(record.id.clone(), package_dir.join(SKILLS), spaces))
}

/// At start: a package whose skills are not at their place (one installed before they were, or
/// whose last write was cut short) has them written from its files.
pub(crate) fn settle(state: &State, record: &InstallRecord) {
    let package_dir = state.package_dir(&record.id);
    let root = package_dir.join(&record.version);
    let wanted = package::inspect_dir(&root).map(|i| !i.skills.is_empty()).unwrap_or(false);
    if wanted != has(&package_dir) || package_dir.join("skills.new").exists() || package_dir.join("skills.old").exists() {
        if let Err(e) = sync(&package_dir, &root) {
            tracing::warn!(package = %record.id, error = %e.message, "the package's skills were not written");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> tempfile::TempDir {
        // Not the system's temporary directory: the engine refuses skills there.
        let base = std::env::current_exe().unwrap().ancestors().nth(3).unwrap().join("tmp");
        std::fs::create_dir_all(&base).unwrap();
        tempfile::tempdir_in(base).unwrap()
    }

    fn put_package(root: &Path, skills: &[(&str, &str)]) {
        std::fs::create_dir_all(root).unwrap();
        std::fs::write(
            root.join("harnix-ext.toml"),
            "[extension]\nid = \"acme.notes\"\nversion = \"1.0.0\"\nharnix_api = 3\ntitle = \"Notes\"\npublisher = \"acme\"\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("agent")).unwrap();
        std::fs::write(root.join("agent/plugin.toml"), "[plugin]\nname = \"acme-notes\"\nversion = \"1.0.0\"\n").unwrap();
        for (name, text) in skills {
            let dir = root.join("agent/skills").join(name);
            std::fs::create_dir_all(dir.join("files")).unwrap();
            std::fs::write(dir.join("SKILL.md"), text).unwrap();
            std::fs::write(dir.join("files/note.txt"), "x").unwrap();
        }
    }

    fn read(dir: &Path, name: &str) -> String {
        std::fs::read_to_string(dir.join(SKILLS).join(name).join("SKILL.md")).unwrap()
    }

    #[cfg(unix)]
    fn inode(path: &Path) -> u64 {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(path).unwrap().ino()
    }

    #[test]
    fn the_first_write_puts_the_skills_in_place() {
        let tmp = scratch();
        let (package, root) = (tmp.path().join("package"), tmp.path().join("package/1.0.0"));
        put_package(&root, &[("tour", "one"), ("guide", "two")]);
        sync(&package, &root).unwrap();
        assert_eq!(read(&package, "tour"), "one");
        assert!(package.join(SKILLS).join("guide/files/note.txt").is_file());
        assert!(!package.join(NEW).exists() && !package.join(OLD).exists());
    }

    #[test]
    fn an_upgrade_replaces_what_is_in_the_directory_and_not_the_directory() {
        let tmp = scratch();
        let (package, root) = (tmp.path().join("package"), tmp.path().join("package/1.0.0"));
        put_package(&root, &[("tour", "one"), ("gone", "bye")]);
        sync(&package, &root).unwrap();
        #[cfg(unix)]
        let before = inode(&package.join(SKILLS));
        let next = tmp.path().join("package/1.1.0");
        put_package(&next, &[("tour", "newer"), ("added", "new")]);
        sync(&package, &next).unwrap();
        assert_eq!(read(&package, "tour"), "newer");
        assert!(package.join(SKILLS).join("added").is_dir() && !package.join(SKILLS).join("gone").exists());
        #[cfg(unix)]
        assert_eq!(inode(&package.join(SKILLS)), before);
    }

    #[test]
    fn a_package_without_skills_has_none_and_what_was_cut_short_is_cleared() {
        let tmp = scratch();
        let (package, root) = (tmp.path().join("package"), tmp.path().join("package/1.0.0"));
        put_package(&root, &[("tour", "one")]);
        sync(&package, &root).unwrap();
        std::fs::create_dir_all(package.join(NEW).join("half")).unwrap();
        std::fs::create_dir_all(package.join(OLD).join("half")).unwrap();
        let bare = tmp.path().join("package/2.0.0");
        put_package(&bare, &[]);
        sync(&package, &bare).unwrap();
        assert!(!has(&package) && !package.join(NEW).exists() && !package.join(OLD).exists());
        // And again from the first, with the leftovers of a run that was cut short in the way.
        std::fs::create_dir_all(package.join(NEW).join("half")).unwrap();
        sync(&package, &root).unwrap();
        assert_eq!(read(&package, "tour"), "one");
        assert!(!package.join(NEW).exists());
    }
}
