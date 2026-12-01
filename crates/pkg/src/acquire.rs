//! Getting a package: verifying a package (or an unpacked one) against the keys a process
//! trusts, disclosing it to the person about to install it, the store's catalog and downloads,
//! and describing an installed one from its own manifest.
//!
//! A package is verified before anything of it is unpacked ([`Admission::admit_zip`]), and an
//! installed one again, over its files as they are on disk, every time it starts
//! ([`Admission::admit_root`]). Unsigned code goes no further than this unless the process trusts
//! it (`[ext.packages] dev = true`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use harnix_contract::{codes, RpcError};
use serde_json::{json, Value};

use crate::disclosure;
use crate::manifest::{Manifest, MANIFEST};
use crate::package;
use crate::signature::{self, Keys, Signatures, Trust, Verified};
use crate::store::{self, Store};

pub fn refused(message: impl Into<String>) -> RpcError {
    RpcError::refused(message)
}

pub fn internal(message: impl Into<String>) -> RpcError {
    RpcError::new(codes::INTERNAL_ERROR, message)
}

/// `[agent] install_into` names an instance there is none of: the same refusal whichever carrier
/// the package is installed on.
pub fn no_such_instance(id: &str, instance: &str) -> RpcError {
    refused(format!("`{id}` installs its agent package into `{instance}`, and there is no such instance"))
}

impl Trust {
    /// As a record keeps it; anything else is unsigned.
    pub fn parse(text: &str) -> Self {
        match text {
            "store" => Trust::Store,
            "trusted" => Trust::Trusted,
            _ => Trust::Unsigned,
        }
    }
}

/// What a process admits packages by: the keys it verifies with, and whether it runs unsigned
/// code (`[ext.packages] dev`).
#[derive(Debug, Clone, Default)]
pub struct Admission {
    pub keys: Keys,
    pub dev: bool,
}

/// The keys a process verifies packages with: the store's (`store_hex`, or the one built in), and
/// the trusted publishers', each in hex. A key that does not read is named: a typo here would
/// otherwise quietly trust nobody.
pub fn keys(store_hex: Option<&[String]>, trusted_hex: &BTreeMap<String, Vec<String>>) -> Result<Keys, String> {
    use crate::signature::PublicKey;
    let store = match store_hex {
        Some(keys) => keys.iter().map(|k| PublicKey::parse(k)).collect::<Result<Vec<_>, _>>()?,
        None => store::store_keys(),
    };
    let mut trusted = BTreeMap::new();
    for (publisher, keys) in trusted_hex {
        let keys = keys
            .iter()
            .map(|k| PublicKey::parse(k).map_err(|e| format!("trusted_publishers.{publisher}: {e}")))
            .collect::<Result<Vec<_>, _>>()?;
        trusted.insert(publisher.clone(), keys);
    }
    Ok(Keys { store, trusted, user: BTreeMap::new() })
}

/// A package file, disclosed: what it is, how far it is trusted, what it asks for, and the digest
/// a consent names.
#[derive(Debug, Clone)]
pub struct Disclosure {
    pub id: String,
    pub version: String,
    pub title: Option<String>,
    pub trust: Trust,
    pub disclosure: Value,
    pub digest: String,
    pub needs_consent: bool,
    /// It is older than the version it would replace.
    pub downgrade: bool,
    /// Its signature is true and nothing but the trust is missing: the person may trust its
    /// publisher, from this disclosure. The disclosure is of the package as it would be after
    /// that — a store's tier, never a trusted publisher's — and the digest is the one that
    /// consent to it names.
    pub offer: Option<TrustOffer>,
}

/// A publisher a person may be offered to trust: its id, and the key its package is signed with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustOffer {
    pub publisher: String,
    pub key: crate::signature::PublicKey,
}

type Signed = Result<(BTreeMap<String, String>, Option<Signatures>), String>;

impl Admission {
    /// This admission, and also the publisher `publisher`'s `key` trusted as the person's.
    pub fn with_user(&self, publisher: &str, key: crate::signature::PublicKey) -> Admission {
        let mut with = self.clone();
        with.keys.user.entry(publisher.to_string()).or_default().push(key);
        with
    }

    fn verify(&self, signed: Signed, manifest: &Manifest) -> Result<Verified, RpcError> {
        let package = &manifest.package;
        let (files, signatures) = signed.map_err(|e| refused(format!("`{}`: {e}", package.id)))?;
        signature::verify(
            signatures.as_ref(),
            &files,
            (&package.id, &package.version),
            &package.publisher,
            &self.keys,
        )
        .map_err(|e| refused(format!("`{}` {} is refused: {e}", package.id, package.version)))
    }

    /// Unsigned code goes no further than this unless the process trusts it.
    fn admit(&self, verified: Verified, manifest: &Manifest) -> Result<Verified, RpcError> {
        if !verified.trust.signed() && !self.dev {
            return Err(refused(format!(
                "`{}` is unsigned, and an unsigned package is installed and started only with \
                 `[ext.packages] dev = true`",
                manifest.package.id
            )));
        }
        Ok(verified)
    }

    /// The package file's signatures, over its files as they are in the zip: before any of it is
    /// unpacked.
    pub fn admit_zip(&self, path: &Path, manifest: &Manifest) -> Result<Verified, RpcError> {
        let verified = self.verify(signature::of_zip(path), manifest)?;
        if let Some(agent) = package::agent_of(path).map_err(refused)? {
            disclosure::check_agent(&manifest.package.id, &agent, verified.trust).map_err(refused)?;
        }
        self.admit(verified, manifest)
    }

    /// An installed version's signatures, over its files as they are on disk: before it starts.
    pub fn admit_root(&self, root: &Path, manifest: &Manifest) -> Result<Verified, RpcError> {
        let verified = self.verify(signature::of_dir(root), manifest)?;
        if let Some(agent) = package::inspect_dir(root).ok().and_then(|i| i.agent) {
            disclosure::check_agent(&manifest.package.id, &agent, verified.trust).map_err(refused)?;
        }
        self.admit(verified, manifest)
    }

    /// Read, verify and describe a package file for an engine whose fingerprint is `fingerprint`;
    /// `installed`, the version it would replace and the package's directory.
    pub fn disclose(
        &self,
        path: &Path,
        installed: Option<(&str, &Path)>,
        fingerprint: &str,
    ) -> Result<Disclosure, RpcError> {
        let inspected = package::inspect(path, fingerprint).map_err(refused)?;
        let signed = signature::of_zip(path);
        // A package that is true in every way but for whom nobody trusts is disclosed as it would
        // be once the person trusted its publisher, with the offer to.
        let mut offered = None;
        let verified = match self.verify(signed.clone(), &inspected.manifest) {
            Ok(verified) => verified,
            Err(refusal) => {
                let package = &inspected.manifest.package;
                let key = signed.as_ref().ok().and_then(|(files, signatures)| {
                    signature::offer(signatures.as_ref(), files, (&package.id, &package.version), &package.publisher, &self.keys)
                });
                let Some(key) = key else { return Err(refusal) };
                offered = Some(TrustOffer { publisher: package.publisher.clone(), key });
                self.with_user(&package.publisher, key).verify(signed, &inspected.manifest)?
            }
        };
        if let Some(agent) = &inspected.agent {
            disclosure::check_agent(&inspected.manifest.package.id, agent, verified.trust).map_err(refused)?;
        }
        let previous = match installed {
            Some((version, package_dir)) => Some(
                package::inspect_dir(&package_dir.join(version)).map_err(|e| {
                    internal(format!("the installed `{}`: {e}", inspected.manifest.package.id))
                })?,
            ),
            None => None,
        };
        let mut disclosure = disclosure::disclose(
            &inspected,
            &verified,
            previous.as_ref().map(|p| (&p.manifest, p.agent.as_ref())),
        );
        if let Some(offer) = &offered {
            disclosure["trust_offer"] = json!({"publisher": offer.publisher, "key": offer.key.hex()});
        }
        let bytes = std::fs::read(path).map_err(|e| refused(format!("{}: {e}", path.display())))?;
        let needs_consent =
            previous.is_none() || disclosure["update"]["needs_consent"] == json!(true);
        let downgrade = disclosure["update"]["downgrade"] == json!(true);
        let package = inspected.manifest.package;
        Ok(Disclosure {
            id: package.id,
            version: package.version,
            title: package.title,
            trust: verified.trust,
            digest: disclosure::digest(&bytes, &verified, installed.map(|(version, _)| version)),
            disclosure,
            needs_consent,
            downgrade,
            offer: offered,
        })
    }
}

/// The store at `url` (the default store when none); `seen`, the file in the user's state where
/// the newest catalog believed from each store is remembered ([`Store::remembering`]).
fn store_at(url: Option<&str>, keys: &Keys, seen: Option<&Path>) -> Result<Store, RpcError> {
    let store = Store::new(url.unwrap_or(store::DEFAULT_STORE), keys.store.clone()).map_err(refused)?;
    Ok(match seen {
        Some(path) => store.remembering(path.to_path_buf()),
        None => store,
    })
}

/// What the store at `url` (the default store when none) offers an engine whose fingerprint is
/// `fingerprint`, its catalog verified with the store keys of `keys` and, with `seen`, no older
/// than one already seen; `installed`, what is installed here (id → version), each flagged if the
/// store has withdrawn it.
pub async fn catalog(
    url: Option<&str>,
    keys: &Keys,
    seen: Option<&Path>,
    fingerprint: &str,
    installed: &BTreeMap<String, String>,
) -> Result<Value, RpcError> {
    let store = store_at(url, keys, seen)?;
    let index = store.index().await.map_err(refused)?;
    let mut view = store::view(&index, fingerprint, installed);
    view["store"] = json!(store.url());
    view["fingerprint"] = json!(fingerprint);
    Ok(view)
}

/// Resolve `id` (at `version`, or the newest this engine runs) in the store and download it into
/// `staging`, checked against what the store's verified catalog lists (`seen` as [`catalog`]).
pub async fn fetch(
    url: Option<&str>,
    keys: &Keys,
    seen: Option<&Path>,
    id: &str,
    version: Option<&str>,
    fingerprint: &str,
    staging: &Path,
) -> Result<PathBuf, RpcError> {
    let store = store_at(url, keys, seen)?;
    let index = store.index().await.map_err(refused)?;
    let resolved = store
        .resolve(&index, id, version, fingerprint)
        .map_err(refused)?;
    let to = staging.join(format!("{id}-{}.hxext", resolved.version.version));
    store.download(&resolved, &to).await.map_err(refused)?;
    Ok(to)
}

/// The manifest unpacked at `root`: what a host starts an installed version from. A file that
/// cannot be read is this machine's problem; one that does not parse is the package's.
pub fn manifest_in(root: &Path) -> Result<Manifest, RpcError> {
    let path = root.join(MANIFEST);
    let text =
        std::fs::read_to_string(&path).map_err(|e| internal(format!("{}: {e}", path.display())))?;
    Manifest::parse(&text).map_err(refused)
}

/// What an installed package is and asks for, from the manifest unpacked at `root`; null when
/// it does not read.
pub fn describe(root: &Path) -> Value {
    let Ok(inspected) = package::inspect_dir(root) else {
        return Value::Null;
    };
    let manifest = &inspected.manifest;
    let caps = &manifest.capabilities;
    json!({
        "publisher": manifest.package.publisher,
        "description": manifest.package.description,
        "capabilities": {
            "net": caps.net, "env": caps.env, "storage_mb": caps.storage_mb, "calls": caps.calls, "fs": caps.fs,
        },
        "events": manifest.events.tools,
        "lines": disclosure::lines(manifest, inspected.agent.as_ref()),
        "component": manifest.component.as_ref().map(|c| json!({"world": c.world, "memory_mb": c.memory_mb})),
        "ui": manifest.ui.iter().map(|u| json!({"point": u.point, "module": u.module})).collect::<Vec<_>>(),
        "inline": manifest.inline,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::tests::{zip_of, FP, MANIFEST_TEXT};

    fn package(dir: &Path, name: &str, agent_extra: &str) -> PathBuf {
        let plugin = format!("[plugin]\nname = \"acme-probe\"\nversion = \"1.0.0\"\n{agent_extra}");
        zip_of(
            dir,
            name,
            &[
                (MANIFEST, MANIFEST_TEXT.as_bytes()),
                (&format!("wasm/tools.{FP}.cwasm"), b"artifact"),
                ("ui/card.js", b"export function register() {}"),
                ("agent/plugin.toml", plugin.as_bytes()),
            ],
        )
    }

    /// A package signed by its publisher, whom nobody trusts yet.
    fn signed_by_a_stranger(dir: &Path) -> (PathBuf, crate::signature::PublicKey) {
        let entries: [(&str, &[u8]); 3] = [
            (MANIFEST, MANIFEST_TEXT.as_bytes()),
            (&format!("wasm/tools.{FP}.cwasm"), b"artifact"),
            ("ui/card.js", b"export function register() {}"),
        ];
        let plain = zip_of(dir, "plain", &entries);
        let (files, _) = signature::of_zip(&plain).unwrap();
        let (secret, _) = crate::signature::SecretKey::generate().unwrap();
        let signed = Signatures::sign(("acme.probe", "1.0.0"), "acme", &secret, files).to_json();
        let mut all = entries.to_vec();
        all.push((signature::FILE, signed.as_bytes()));
        (zip_of(dir, "signed", &all), secret.public())
    }

    /// A valid signature of a publisher nobody trusts is disclosed, as the package would be after
    /// trusting him — a store's tier — with the offer; once he is trusted it is disclosed the same,
    /// with the same digest, and without the offer. A tampered one is refused, with no offer.
    #[test]
    fn a_stranger_whose_signature_is_true_is_disclosed_with_an_offer_to_trust_him() {
        let dir = tempfile::tempdir().unwrap();
        let (path, key) = signed_by_a_stranger(dir.path());
        let admission = Admission::default();
        let offered = admission.disclose(&path, None, FP).unwrap();
        assert_eq!(offered.trust, Trust::Store);
        assert_eq!(offered.offer, Some(TrustOffer { publisher: "acme".into(), key }));
        assert_eq!(offered.disclosure["trust_offer"], json!({"publisher": "acme", "key": key.hex()}));
        let manifest = package::manifest_of(&path).unwrap();
        // Disclosed is not admitted: installing it needs the trust first.
        let refused = admission.admit_zip(&path, &manifest).unwrap_err();
        assert!(refused.message.contains("not one the profile trusts"), "{}", refused.message);
        let trusted = admission.with_user("acme", key);
        let verified = trusted.admit_zip(&path, &manifest).unwrap();
        assert_eq!((verified.trust, verified.via_user), (Trust::Store, true));
        let after = trusted.disclose(&path, None, FP).unwrap();
        assert!(after.offer.is_none() && after.disclosure.get("trust_offer").is_none());
        assert_eq!(after.digest, offered.digest, "the consent given to the offer is the consent to the install");
        // The tier is a store's: an agent part that reaches further is refused as it is for any.
        // A package changed after it was signed is refused outright.
        let tampered = zip_of(dir.path(), "tampered", &[(MANIFEST, MANIFEST_TEXT.as_bytes()), ("ui/card.js", b"evil")]);
        assert!(Admission::default().disclose(&tampered, None, FP).is_err());
    }

    #[test]
    fn a_package_below_trusted_is_not_installed_with_an_agent_part_that_reaches_further() {
        let dir = tempfile::tempdir().unwrap();
        let admission = Admission { dev: true, ..Admission::default() };
        let plain = package(dir.path(), "plain", "[[command]]\nname = \"go\"\nentry = \"a.js:f\"\ndescription = \"d\"\n");
        let ok = admission.disclose(&plain, None, FP).unwrap();
        assert!(ok.disclosure["lines"].as_array().unwrap().iter().any(|l| l["capability"] == "agent_command"));
        for risky in [
            "[[mcp]]\nname = \"gh\"\nkind = \"stdio\"\n",
            "[[script]]\npoint = \"tool.around\"\nentry = \"a.js:f\"\n",
            "[[x-harnix-ui]]\npoint = \"home.card\"\nmodule = \"c.js\"\n",
        ] {
            let path = package(dir.path(), "risky", risky);
            let manifest = package::manifest_of(&path).unwrap();
            let err = admission.disclose(&path, None, FP).unwrap_err();
            assert!(err.message.contains("trusted publisher") && err.message.contains("agent_"), "{}", err.message);
            let err = admission.admit_zip(&path, &manifest).unwrap_err();
            assert!(err.message.contains("trusted publisher"), "{}", err.message);
        }
    }
}
