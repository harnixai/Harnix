//! The publisher's and the store's side of a package: signing it, countersigning it, and listing
//! a directory of packages as a store's `index.json`, signed. What `harnix-pack sign`,
//! `countersign`, `index` and `sign-index` do; nothing in a running Harnix calls these.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::path::Path;

use serde_json::{json, Value};

use crate::manifest::{Manifest, MANIFEST};
use crate::signature::{self, sha256, SecretKey, Signatures};
use crate::store::{
    compare_versions, format_utc, sign_catalog_with, Artifact, CatalogPackage, CatalogVersion, Index,
    ANY_ENGINE, INDEX_FORMAT,
};

/// Every entry of a zip, in its order.
fn entries(path: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("{} is not a package (a zip): {e}", path.display()))?;
    let mut out = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("reading the package: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let (name, declared) = (crate::package::entry_name(&entry)?, entry.size());
        let bytes = crate::package::read_entry(&mut entry, declared, &name)?;
        out.push((name, bytes));
    }
    Ok(out)
}

/// Write `entries` as a zip at `out`, through a temporary file beside it (`out` may be the zip
/// they were read from).
fn write(out: &Path, entries: &[(String, Vec<u8>)]) -> Result<(), String> {
    let tmp = out.with_extension("hxp.tmp");
    {
        let file = File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in entries {
            zip.start_file(name.as_str(), options)
                .map_err(|e| e.to_string())?;
            zip.write_all(bytes).map_err(|e| e.to_string())?;
        }
        zip.finish().map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, out).map_err(|e| format!("{}: {e}", out.display()))
}

fn manifest_of(entries: &[(String, Vec<u8>)]) -> Result<Manifest, String> {
    let (_, bytes) = entries
        .iter()
        .find(|(n, _)| n == MANIFEST)
        .ok_or_else(|| format!("the package has no `{MANIFEST}`"))?;
    Manifest::parse(&String::from_utf8_lossy(bytes))
}

fn hashes(entries: &[(String, Vec<u8>)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .filter(|(n, _)| n != signature::FILE)
        .map(|(n, b)| (n.clone(), sha256(b)))
        .collect()
}

/// The publisher signs every file of the package at `package`, writing the signed package to
/// `out`. A `SIGNATURES` already there is replaced.
pub fn sign(package: &Path, key: &SecretKey, out: &Path) -> Result<Signatures, String> {
    let mut entries = entries(package)?;
    let manifest = manifest_of(&entries)?;
    let package = (manifest.package.id.as_str(), manifest.package.version.as_str());
    let signatures = Signatures::sign(package, &manifest.package.publisher, key, hashes(&entries));
    entries.retain(|(n, _)| n != signature::FILE);
    entries.push((signature::FILE.into(), signatures.to_json().into_bytes()));
    write(out, &entries)?;
    Ok(signatures)
}

/// The store adds the compiled components it built (`artifacts`: each placed at
/// `wasm/<its file name>`) and countersigns the package. The publisher's signature must verify
/// first.
pub fn countersign(
    package: &Path,
    key: &SecretKey,
    artifacts: &[&Path],
    out: &Path,
) -> Result<Signatures, String> {
    let mut entries = entries(package)?;
    let manifest = manifest_of(&entries)?;
    let package = (manifest.package.id.as_str(), manifest.package.version.as_str());
    // The store's policy: what it vouches for reaches the internet, not the machine it is
    // installed on. A package that needs a service there is a trusted publisher's to ship.
    if let Some(host) = manifest
        .capabilities
        .net
        .iter()
        .find(|h| crate::manifest::local_host(h))
    {
        return Err(format!(
            "the store does not countersign `{}`: its `net` lists `{host}`, which is this machine \
             or its local network",
            manifest.package.id
        ));
    }
    let (_, existing) = entries
        .iter()
        .find(|(n, _)| n == signature::FILE)
        .ok_or("the package is not signed by its publisher; `harnix-pack sign` it first")?;
    let existing = Signatures::parse(&String::from_utf8_lossy(existing))?;
    entries.retain(|(n, _)| n != signature::FILE);
    for artifact in artifacts {
        let name = artifact
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("{} has no file name", artifact.display()))?;
        let bytes = std::fs::read(artifact).map_err(|e| format!("{}: {e}", artifact.display()))?;
        let path = format!("wasm/{name}");
        entries.retain(|(n, _)| *n != path);
        entries.push((path, bytes));
    }
    let countersigned = existing.countersign(package, key, hashes(&entries))?;
    entries.push((signature::FILE.into(), countersigned.to_json().into_bytes()));
    write(out, &entries)?;
    Ok(countersigned)
}

/// The engines a package has a compiled component for (by the artifacts' file names), or
/// [`ANY_ENGINE`] when it declares no component.
fn engines(manifest: &Manifest, entries: &[(String, Vec<u8>)]) -> Vec<String> {
    let Some(component) = &manifest.component else {
        return vec![ANY_ENGINE.to_string()];
    };
    let prefix = format!("wasm/{}.", component.name);
    entries
        .iter()
        .filter_map(|(n, _)| n.strip_prefix(&prefix)?.strip_suffix(".cwasm"))
        .map(str::to_string)
        .collect()
}

/// How long a catalog is believed when its store does not say: long enough that a store published
/// by hand is not refused next week, short enough that an old copy does not outlive a revocation
/// for long.
pub const CATALOG_VALID: std::time::Duration = std::time::Duration::from_secs(14 * 24 * 3600);

/// The largest `sequence` a catalog may carry: a number the signed form writes exactly
/// (store-api §4.2).
pub const MAX_SEQUENCE: u64 = (1 << 53) - 1;

/// List every `.hxp` under `store/packages/` as the store's index, signed with `keys` and valid
/// for `valid` from now, written to `store/index.json`. Each package is listed under every engine
/// it has a component for; the URLs are relative to the index. Its `sequence` is `sequence`, or
/// one more than the catalog it replaces ([`sign_index`]).
pub fn index(
    store: &Path,
    name: Option<&str>,
    keys: &[SecretKey],
    valid: std::time::Duration,
    sequence: Option<u64>,
) -> Result<Index, String> {
    let out = store.join("index.json");
    // Listed again, the catalog still goes forward: a Harnix refuses one older than it has seen.
    let previous = std::fs::read(&out).ok().and_then(|b| Index::parse(&b).ok()).and_then(|i| i.sequence);
    let packages = store.join("packages");
    let mut files: Vec<_> = std::fs::read_dir(&packages)
        .map_err(|e| format!("{}: {e}", packages.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "hxp" || e == "hxext"))
        .collect();
    files.sort();
    let mut packages: BTreeMap<String, CatalogPackage> = BTreeMap::new();
    for path in files {
        let file_name = path.file_name().unwrap().to_string_lossy().to_string();
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let entries = entries(&path)?;
        let manifest = manifest_of(&entries).map_err(|e| format!("{file_name}: {e}"))?;
        let signatures: Value = entries
            .iter()
            .find(|(n, _)| n == signature::FILE)
            .map(|(_, b)| Signatures::parse(&String::from_utf8_lossy(b)))
            .transpose()
            .map_err(|e| format!("{file_name}: {e}"))?
            .map(|s| json!({"publisher": s.publisher.key, "store": s.store.map(|s| s.key)}))
            .unwrap_or(Value::Null);
        let package = packages
            .entry(manifest.package.id.clone())
            .or_insert_with(|| CatalogPackage {
                id: manifest.package.id.clone(),
                title: None,
                publisher: manifest.package.publisher.clone(),
                description: None,
                min_version: None,
                versions: Vec::new(),
            });
        // The newest version's title and description are the package's.
        let newest = package
            .versions
            .iter()
            .all(|v| compare_versions(&manifest.package.version, &v.version).is_ge());
        if newest {
            package.title = manifest.package.title.clone();
            package.description = manifest.package.description.clone();
        }
        let position = package
            .versions
            .iter()
            .position(|v| v.version == manifest.package.version);
        let version = match position {
            Some(i) => &mut package.versions[i],
            None => {
                let caps = &manifest.capabilities;
                package.versions.push(CatalogVersion {
                    version: manifest.package.version.clone(),
                    harnix_api: manifest.package.harnix_api,
                    capabilities: json!({
                        "net": caps.net, "env": caps.env, "storage_mb": caps.storage_mb, "calls": caps.calls, "fs": caps.fs,
                    }),
                    signatures: signatures.clone(),
                    revoked: None,
                    artifacts: BTreeMap::new(),
                });
                package.versions.last_mut().unwrap()
            }
        };
        for engine in engines(&manifest, &entries) {
            version.artifacts.insert(
                engine,
                Artifact {
                    url: format!("packages/{file_name}"),
                    sha256: sha256(&bytes),
                    size: Some(bytes.len() as u64),
                },
            );
        }
    }
    let mut packages: Vec<CatalogPackage> = packages.into_values().collect();
    for package in &mut packages {
        package.versions
            .sort_by(|a, b| compare_versions(&a.version, &b.version));
    }
    let index = Index {
        format: INDEX_FORMAT.into(),
        name: name.map(str::to_string),
        issued: None,
        sequence: previous,
        expires: String::new(),
        packages,
        signature: None,
        signatures: Vec::new(),
    };
    std::fs::write(&out, serde_json::to_string_pretty(&index).unwrap())
        .map_err(|e| format!("{}: {e}", out.display()))?;
    sign_index(&out, keys, std::time::SystemTime::now() + valid, sequence)
}

/// Sign the catalog at `path` as the store, valid until `expires`, in place: what a store runs
/// after it edits its catalog (a version revoked, a `min_version` raised) and each time it
/// republishes it before it expires. It is `issued` now, and its `sequence` is `sequence`, or one
/// more than the one it has (1 when it has none). With more than one key (a store rotating its
/// key) each signs (`signatures`), and the first also as `signature`. Whatever else is in it is
/// kept as it is.
pub fn sign_index(
    path: &Path,
    keys: &[SecretKey],
    expires: std::time::SystemTime,
    sequence: Option<u64>,
) -> Result<Index, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let previous = Index::parse(&bytes)?.sequence;
    let mut catalog: Value = serde_json::from_slice(&bytes)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let secs = |at: std::time::SystemTime| {
        at.duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .map_err(|_| "a time before 1970".to_string())
    };
    let sequence = match sequence {
        Some(n) => n,
        None => previous.map_or(Some(1), |n| n.checked_add(1)).unwrap_or(u64::MAX),
    };
    if sequence > MAX_SEQUENCE {
        return Err(format!("a catalog's sequence is at most {MAX_SEQUENCE}, and this one would be {sequence}"));
    }
    catalog["issued"] = json!(format_utc(secs(std::time::SystemTime::now())?));
    catalog["sequence"] = json!(sequence);
    catalog["expires"] = json!(format_utc(secs(expires)?));
    sign_catalog_with(&mut catalog, keys)?;
    let text = serde_json::to_string_pretty(&catalog).expect("plain data serializes");
    std::fs::write(path, &text).map_err(|e| format!("{}: {e}", path.display()))?;
    Index::parse(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::tests::{zip_of, FP, MANIFEST_TEXT};
    use crate::signature::{verify, Keys, Trust};

    fn key(byte: u8) -> SecretKey {
        SecretKey::parse(&hex::encode([byte; 32])).unwrap()
    }

    fn package(dir: &Path) -> std::path::PathBuf {
        zip_of(
            dir,
            "pkg",
            &[
                (MANIFEST, MANIFEST_TEXT.as_bytes()),
                ("wasm/tools.wasm", b"portable"),
                ("ui/card.js", b"export function register() {}"),
            ],
        )
    }

    #[test]
    fn signed_countersigned_and_listed() {
        let dir = tempfile::tempdir().unwrap();
        let (publisher, store) = (key(1), key(2));
        let pkg = package(dir.path());
        sign(&pkg, &publisher, &pkg).unwrap();
        let (files, signatures) = signature::of_zip(&pkg).unwrap();
        let only_publisher = Keys {
            trusted: [("acme".to_string(), vec![publisher.public()])].into(),
            ..Keys::default()
        };
        let verified = verify(
            signatures.as_ref(),
            &files,
            ("acme.probe", "1.0.0"),
            "acme",
            &only_publisher,
        )
        .unwrap();
        assert_eq!(verified.trust, Trust::Trusted);

        // The store compiles the component for an engine and countersigns.
        let cwasm = dir.path().join(format!("tools.{FP}.cwasm"));
        std::fs::write(&cwasm, b"compiled").unwrap();
        let store_dir = dir.path().join("store");
        std::fs::create_dir_all(store_dir.join("packages")).unwrap();
        let out = store_dir.join("packages/acme.probe-1.0.0.hxp");
        countersign(&pkg, &store, &[cwasm.as_path()], &out).unwrap();
        let (files, signatures) = signature::of_zip(&out).unwrap();
        assert!(files.contains_key(&format!("wasm/tools.{FP}.cwasm")));
        let store_keys = Keys {
            store: vec![store.public()],
            ..Keys::default()
        };
        let verified = verify(
            signatures.as_ref(),
            &files,
            ("acme.probe", "1.0.0"),
            "acme",
            &store_keys,
        )
        .unwrap();
        assert_eq!(verified.trust, Trust::Store);
        // Signed by the publisher alone, the compiled component is nobody's.
        assert!(verify(
            signatures.as_ref(),
            &files,
            ("acme.probe", "1.0.0"),
            "acme",
            &only_publisher
        )
        .is_err());

        let index = index(&store_dir, Some("test"), std::slice::from_ref(&store), CATALOG_VALID, None).unwrap();
        let version = &index.packages[0].versions[0];
        assert_eq!(index.packages[0].id, "acme.probe");
        assert_eq!(version.artifacts.keys().collect::<Vec<_>>(), [FP]);
        assert_eq!(
            version.artifacts[FP].sha256,
            sha256(&std::fs::read(&out).unwrap())
        );
        assert_eq!(version.signatures["store"], json!(store.public().hex()));
        // Signed by the store, and believed until it expires.
        let bytes = std::fs::read(store_dir.join("index.json")).unwrap();
        let now = std::time::SystemTime::now();
        let written = Index::verify(&bytes, &[store.public()], now).unwrap();
        assert!(Index::verify(&bytes, &[store.public()], now + CATALOG_VALID).is_err());
        assert!(Index::verify(&bytes, &[publisher.public()], now).is_err());
        assert_eq!(
            written.packages[0].versions[0].artifacts[FP].url,
            "packages/acme.probe-1.0.0.hxp"
        );
    }

    #[test]
    fn a_catalog_signed_again_goes_forward_and_may_carry_two_keys() {
        let dir = tempfile::tempdir().unwrap();
        let store_dir = dir.path().join("store");
        std::fs::create_dir_all(store_dir.join("packages")).unwrap();
        let path = store_dir.join("index.json");
        let later = std::time::SystemTime::now() + CATALOG_VALID;
        // A new catalog is the first; listed again, the next.
        assert_eq!(index(&store_dir, None, &[key(2)], CATALOG_VALID, None).unwrap().sequence, Some(1));
        let listed = index(&store_dir, None, &[key(2)], CATALOG_VALID, None).unwrap();
        assert_eq!(listed.sequence, Some(2));
        assert!(listed.issued.is_some());
        // Signed again: one more, or what it is told.
        assert_eq!(sign_index(&path, &[key(2)], later, None).unwrap().sequence, Some(3));
        assert_eq!(sign_index(&path, &[key(2)], later, Some(40)).unwrap().sequence, Some(40));
        assert!(sign_index(&path, &[key(2)], later, Some(MAX_SEQUENCE + 1)).unwrap_err().contains("at most"));
        // Two keys: each signs, and a Harnix carrying either believes it.
        let both = sign_index(&path, &[key(2), key(3)], later, None).unwrap();
        assert_eq!(both.sequence, Some(41));
        assert_eq!(both.signatures.len(), 2);
        assert_eq!(both.signature.as_ref().unwrap().key, key(2).public().hex());
        let bytes = std::fs::read(&path).unwrap();
        let now = std::time::SystemTime::now();
        Index::verify(&bytes, &[key(3).public()], now).unwrap();
        Index::verify(&bytes, &[key(2).public()], now).unwrap();
        // Back to one key: `signatures` goes.
        assert!(sign_index(&path, &[key(3)], later, None).unwrap().signatures.is_empty());
    }

    #[test]
    fn a_package_that_reaches_this_machine_is_not_countersigned() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = format!("{MANIFEST_TEXT}\n[capabilities]\nnet = [\"127.0.0.1\"]\n");
        let pkg = zip_of(
            dir.path(),
            "local",
            &[
                (MANIFEST, manifest.as_bytes()),
                ("wasm/tools.wasm", b"portable"),
                ("ui/card.js", b"export function register() {}"),
            ],
        );
        sign(&pkg, &key(1), &pkg).unwrap();
        let err = countersign(&pkg, &key(2), &[], &dir.path().join("out.hxp")).unwrap_err();
        assert!(err.contains("`127.0.0.1`") && err.contains("this machine"), "{err}");
    }

    #[test]
    fn a_package_its_publisher_did_not_sign_is_not_countersigned() {
        let dir = tempfile::tempdir().unwrap();
        let pkg = package(dir.path());
        let out = dir.path().join("out.hxp");
        assert!(countersign(&pkg, &key(2), &[], &out)
            .unwrap_err()
            .contains("not signed by its publisher"));
    }
}
