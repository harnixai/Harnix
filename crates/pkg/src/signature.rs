//! `SIGNATURES`: who vouches for a package, and for exactly which of its bytes.
//!
//! A package names every file it carries with its sha256, and two parties sign that list:
//!
//! - its **publisher**, with an ed25519 key of their own, over the files they made (the manifest,
//!   `ui/`, `agent/`, the portable component, and any compiled artifact they built themselves);
//! - the **store**, which checked the publisher, compiled the component for each engine it
//!   serves, and countersigns the whole list — the publisher's signature included, and the
//!   compiled artifacts it added (the only files it may add).
//!
//! ```json
//! {
//!   "format": "harnix-ext-signatures@1",
//!   "files": {"harnix-ext.toml": "<sha256>", "wasm/tools.<engine>.cwasm": "<sha256>", …},
//!   "publisher": {"id": "acme", "key": "<hex>", "files": ["harnix-ext.toml", …], "signature": "<hex>"},
//!   "store": {"key": "<hex>", "signature": "<hex>"}
//! }
//! ```
//!
//! What a package is trusted as ([`Trust`]) is decided here and nowhere else: `store` when the
//! countersignature verifies under a store key this Harnix carries; `trusted` when the publisher's
//! signature covers every file and its key is one the profile names for that publisher; and
//! nothing else is signed. A package with no `SIGNATURES` is `unsigned`, which only a process with
//! `[ext.packages] dev = true` runs. Every file is checked against its sha256 — one too many, one missing
//! or one changed is refused, naming it — and the compiled artifact's bytes are checked once more
//! as they are read to be loaded, so what is deserialized is what was signed.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The file, at the package's root. Not in its own list.
pub const FILE: &str = "SIGNATURES";
pub const FORMAT: &str = "harnix-ext-signatures@1";

/// How far a package is trusted, as its install record keeps it: what runs it without dev mode,
/// and (later) whether its interface runs in the page or in an isolated frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    /// Countersigned by a store this Harnix carries the key of.
    Store,
    /// Signed, in full, by a publisher the profile trusts.
    Trusted,
    /// No signatures at all: only with `[ext.packages] dev = true`.
    Unsigned,
}

impl Trust {
    pub fn as_str(self) -> &'static str {
        match self {
            Trust::Store => "store",
            Trust::Trusted => "trusted",
            Trust::Unsigned => "unsigned",
        }
    }

    pub fn signed(self) -> bool {
        self != Trust::Unsigned
    }
}

impl fmt::Display for Trust {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An ed25519 public key.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PublicKey(pub [u8; 32]);

impl PublicKey {
    /// 64 hex digits; whitespace around them is ignored, so a key file may end in a newline.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let bytes =
            hex::decode(text).map_err(|_| format!("`{text}` is not a key (64 hex digits)"))?;
        let bytes: [u8; 32] = bytes
            .try_into()
            .map_err(|_| format!("`{text}` is not a key (64 hex digits)"))?;
        Ok(Self(bytes))
    }

    pub fn hex(&self) -> String {
        hex::encode(self.0)
    }

    pub(crate) fn verifies(&self, message: &[u8], signature_hex: &str) -> bool {
        let Ok(signature) = hex::decode(signature_hex) else {
            return false;
        };
        UnparsedPublicKey::new(&ED25519, self.0)
            .verify(message, &signature)
            .is_ok()
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicKey({})", self.hex())
    }
}

/// An ed25519 signing key: its 32-byte seed, kept as 64 hex digits in a key file.
pub struct SecretKey {
    pair: Ed25519KeyPair,
}

impl SecretKey {
    pub fn generate() -> Result<(Self, String), String> {
        let mut seed = [0u8; 32];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut seed)
            .map_err(|_| "no randomness to make a key with".to_string())?;
        let hex = hex::encode(seed);
        Ok((Self::from_seed(&seed)?, hex))
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let seed =
            hex::decode(text.trim()).map_err(|_| "a key file holds 64 hex digits".to_string())?;
        Self::from_seed(&seed)
    }

    fn from_seed(seed: &[u8]) -> Result<Self, String> {
        let pair = Ed25519KeyPair::from_seed_unchecked(seed)
            .map_err(|e| format!("not an ed25519 key: {e}"))?;
        Ok(Self { pair })
    }

    pub fn public(&self) -> PublicKey {
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(self.pair.public_key().as_ref());
        PublicKey(bytes)
    }

    pub(crate) fn sign(&self, message: &[u8]) -> String {
        hex::encode(self.pair.sign(message).as_ref())
    }
}

/// The keys a process verifies with.
#[derive(Debug, Clone, Default)]
pub struct Keys {
    /// The stores whose countersignature makes a package `store`.
    pub store: Vec<PublicKey>,
    /// `[ext.packages.trusted_publishers]`: a publisher's id, and the keys that sign as it.
    pub trusted: BTreeMap<String, Vec<PublicKey>>,
    /// The publishers the person running this process trusted from the installer (the user's trust
    /// table, kept in the state directory, revocable): as `trusted`, a publisher's id and the keys
    /// that sign as it — but trusted as far as a store's package is (`Trust::Store`), never as far
    /// as the profile's `trusted` publisher: its interface runs in frames, and what an agent package
    /// may carry is what a store's may.
    pub user: BTreeMap<String, Vec<PublicKey>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signatures {
    pub format: String,
    /// Every file of the package but this one, by its path in the package: its sha256, hex.
    pub files: BTreeMap<String, String>,
    pub publisher: PublisherSignature,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<StoreSignature>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublisherSignature {
    /// The manifest's `[extension] publisher`.
    pub id: String,
    pub key: String,
    /// The files it signed: all of them, or all but the artifacts a store added.
    pub files: Vec<String>,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreSignature {
    pub key: String,
    pub signature: String,
}

/// What a signature is over: the package, the signer, and each file's sha256, in path order.
/// Text, so that what was signed can be read.
fn payload<'a>(
    role: &str,
    package: (&str, &str),
    signer: &str,
    files: impl IntoIterator<Item = (&'a String, &'a String)>,
) -> Vec<u8> {
    let mut text = format!("{FORMAT} {role}\napp {} {}\n{signer}\n", package.0, package.1);
    for (path, sha) in files {
        text.push_str(sha);
        text.push_str("  ");
        text.push_str(path);
        text.push('\n');
    }
    text.into_bytes()
}

impl Signatures {
    pub fn parse(text: &str) -> Result<Self, String> {
        let signatures: Signatures =
            serde_json::from_str(text).map_err(|e| format!("{FILE} does not read: {e}"))?;
        if signatures.format != FORMAT {
            return Err(format!(
                "{FILE} is `{}`, and this Harnix reads `{FORMAT}`",
                signatures.format
            ));
        }
        Ok(signatures)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("plain data serializes")
    }

    fn publisher_payload(&self, package: (&str, &str)) -> Result<Vec<u8>, String> {
        let mut covered = BTreeMap::new();
        for path in &self.publisher.files {
            let sha = self.files.get(path).ok_or_else(|| {
                format!("the publisher signed `{path}`, which the package does not list")
            })?;
            if covered.insert(path, sha).is_some() {
                return Err(format!("the publisher signed `{path}` twice"));
            }
        }
        Ok(payload(
            "publisher",
            package,
            &format!("publisher {} {}", self.publisher.id, self.publisher.key),
            covered,
        ))
    }

    fn store_payload(&self, package: (&str, &str)) -> Vec<u8> {
        payload(
            "store",
            package,
            &format!(
                "publisher {} {} {}",
                self.publisher.id, self.publisher.key, self.publisher.signature
            ),
            &self.files,
        )
    }

    /// The publisher signs every file in `files`.
    pub fn sign(
        package: (&str, &str),
        publisher: &str,
        key: &SecretKey,
        files: BTreeMap<String, String>,
    ) -> Self {
        let mut signatures = Signatures {
            format: FORMAT.into(),
            publisher: PublisherSignature {
                id: publisher.into(),
                key: key.public().hex(),
                files: files.keys().cloned().collect(),
                signature: String::new(),
            },
            files,
            store: None,
        };
        let message = signatures
            .publisher_payload(package)
            .expect("every file it signs is listed");
        signatures.publisher.signature = key.sign(&message);
        signatures
    }

    /// The store countersigns what the publisher signed, and the compiled artifacts it added:
    /// `files` is every file of the package now. The publisher's signature is checked first; a
    /// store does not vouch for what nobody signed.
    pub fn countersign(
        &self,
        package: (&str, &str),
        key: &SecretKey,
        files: BTreeMap<String, String>,
    ) -> Result<Self, String> {
        let publisher_key = PublicKey::parse(&self.publisher.key)?;
        if !publisher_key.verifies(&self.publisher_payload(package)?, &self.publisher.signature) {
            return Err("the publisher's signature does not verify".into());
        }
        // Compiled code is the store's to make: nothing the publisher built is vouched for.
        if let Some(path) = self.publisher.files.iter().find(|p| p.ends_with(".cwasm")) {
            return Err(format!(
                "the publisher signed `{path}` (a cwasm); a store compiles from the signed .wasm itself"
            ));
        }
        let mut next = Signatures {
            files,
            store: None,
            ..self.clone()
        };
        for path in &next.publisher.files {
            if next.files.get(path) != self.files.get(path) {
                return Err(format!("`{path}` is not the file the publisher signed"));
            }
        }
        check_added(&next)?;
        let message = next.store_payload(package);
        next.store = Some(StoreSignature {
            key: key.public().hex(),
            signature: key.sign(&message),
        });
        Ok(next)
    }
}

/// What a store may add to what the publisher signed: compiled artifacts, nothing else.
fn check_added(signatures: &Signatures) -> Result<(), String> {
    let covered: BTreeSet<&String> = signatures.publisher.files.iter().collect();
    for path in signatures.files.keys().filter(|p| !covered.contains(p)) {
        if !(path.starts_with("wasm/") && path.ends_with(".cwasm") && !path[5..].contains('/')) {
            return Err(format!(
                "`{path}` is not signed by the publisher, and a store adds only compiled \
                 components (wasm/<name>.<engine>.cwasm)"
            ));
        }
    }
    Ok(())
}

/// The sha256 of `bytes`, hex.
pub fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// A package's signatures, checked: what it is trusted as, and the sha256 of each of its files
/// (what a reader checks an artifact's bytes against as it loads them).
#[derive(Debug, Clone)]
pub struct Verified {
    pub trust: Trust,
    /// The publisher's key, when it is signed.
    pub publisher_key: Option<PublicKey>,
    pub files: BTreeMap<String, String>,
    /// It is trusted (as a store's package is) because the person trusted its publisher from the
    /// installer, not because a store countersigned it or the profile names the publisher.
    pub via_user: bool,
}

impl Verified {
    /// Check `bytes`, read from the package's `path`, against what was signed. Unsigned, there is
    /// nothing to check.
    pub fn check(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        if !self.trust.signed() {
            return Ok(());
        }
        match self.files.get(path) {
            Some(sha) if *sha == sha256(bytes) => Ok(()),
            Some(_) => Err(format!(
                "`{path}` is not the file that was signed (its sha256 differs)"
            )),
            None => Err(format!("`{path}` is not one of the files that were signed")),
        }
    }
}

/// Check `signatures` (the package's `SIGNATURES`, if it has one) against the files it has now
/// (`present`: path → sha256, `SIGNATURES` not among them), for the package the manifest says
/// it is (`package`: id and version; `publisher`: its `[extension] publisher`).
pub fn verify(
    signatures: Option<&Signatures>,
    present: &BTreeMap<String, String>,
    package: (&str, &str),
    publisher: &str,
    keys: &Keys,
) -> Result<Verified, String> {
    let Some(s) = signatures else {
        return Ok(Verified {
            trust: Trust::Unsigned,
            publisher_key: None,
            files: present.clone(),
            via_user: false,
        });
    };
    if let Some(path) = present.keys().find(|p| !s.files.contains_key(*p)) {
        return Err(format!(
            "the package carries `{path}`, which is not one of the files that were signed"
        ));
    }
    for (path, sha) in &s.files {
        match present.get(path) {
            None => return Err(format!("the package is missing `{path}`, which was signed")),
            Some(actual) if actual != sha => {
                return Err(format!(
                    "`{path}` is not the file that was signed: its sha256 is {actual}, and {sha} was signed"
                ))
            }
            Some(_) => {}
        }
    }
    if s.publisher.id != publisher {
        return Err(format!(
            "the package is signed as the publisher `{}`, and its manifest says `{publisher}`",
            s.publisher.id
        ));
    }
    let publisher_key =
        PublicKey::parse(&s.publisher.key).map_err(|e| format!("the publisher's key: {e}"))?;
    if !publisher_key.verifies(&s.publisher_payload(package)?, &s.publisher.signature) {
        return Err(format!(
            "the publisher's signature does not verify (publisher `{}`, key {})",
            s.publisher.id, s.publisher.key
        ));
    }
    let signed: BTreeSet<&String> = s.publisher.files.iter().collect();
    let covers_all = signed == s.files.keys().collect::<BTreeSet<_>>();
    let verified = |trust| Verified {
        trust,
        publisher_key: Some(publisher_key),
        files: s.files.clone(),
        via_user: false,
    };
    let trusted_publisher = keys
        .trusted
        .get(publisher)
        .is_some_and(|ks| ks.contains(&publisher_key));
    // The person's own trust: a store's tier, and only when the publisher signed every file.
    let user_trusted = covers_all
        && keys.user.get(publisher).is_some_and(|ks| ks.contains(&publisher_key));
    let by_user = || Verified { via_user: true, ..verified(Trust::Store) };
    if let Some(store) = &s.store {
        check_added(s)?;
        let store_key =
            PublicKey::parse(&store.key).map_err(|e| format!("the store's key: {e}"))?;
        if keys.store.contains(&store_key) {
            if !store_key.verifies(&s.store_payload(package), &store.signature) {
                return Err(format!(
                    "the store's countersignature does not verify (store key {})",
                    store.key
                ));
            }
            // The store compiles components itself: one the publisher signed is its own native
            // code, which the store's countersignature does not vouch for.
            if !trusted_publisher {
                if let Some(path) = s.publisher.files.iter().find(|p| p.ends_with(".cwasm")) {
                    return Err(format!(
                        "the publisher signed `{path}` (a cwasm), which a store does not vouch for"
                    ));
                }
            }
            // A publisher the profile trusts is trusted however its package came: through the
            // store, every file but the compiled components the store added is the publisher's
            // (`check_added`), and those the store vouches for.
            return Ok(verified(if trusted_publisher {
                Trust::Trusted
            } else {
                Trust::Store
            }));
        }
        if trusted_publisher && covers_all {
            return Ok(verified(Trust::Trusted));
        }
        if user_trusted {
            return Ok(by_user());
        }
        return Err(format!(
            "the package is countersigned by a store this Harnix does not trust (key {}), and its \
             publisher `{publisher}` is not one the profile trusts ([ext.packages.trusted_publishers])",
            store.key
        ));
    }
    if !covers_all {
        return Err(
            "the publisher did not sign every file, and no store countersigned the rest".into(),
        );
    }
    if trusted_publisher {
        return Ok(verified(Trust::Trusted));
    }
    if user_trusted {
        return Ok(by_user());
    }
    Err(format!(
        "the package is signed by the publisher `{publisher}` (key {}), which is not one the profile \
         trusts ([ext.packages.trusted_publishers]), and no store countersigned it",
        s.publisher.key
    ))
}

/// The publisher's key, when `signatures` is a package that is in every way what it says and would
/// be trusted as a store's package if the person trusted that publisher: every file as signed, the
/// publisher's signature true, and nothing but the trust missing. `None` for anything else — an
/// unsigned package, a signature that does not hold, one a trusted store or the profile already
/// vouches for. This is what the installer offers a person to trust.
pub fn offer(
    signatures: Option<&Signatures>,
    present: &BTreeMap<String, String>,
    package: (&str, &str),
    publisher: &str,
    keys: &Keys,
) -> Option<PublicKey> {
    let s = signatures?;
    if verify(Some(s), present, package, publisher, keys).is_ok() {
        return None;
    }
    let key = PublicKey::parse(&s.publisher.key).ok()?;
    let mut with = keys.clone();
    with.user.entry(publisher.to_string()).or_default().push(key);
    verify(Some(s), present, package, publisher, &with).ok().filter(|v| v.via_user).map(|_| key)
}

/* ── the files of a package, as signed ─────────────────────────────────── */

/// Every file of a zip but `SIGNATURES`, with its sha256; and `SIGNATURES`, if it has one.
pub fn of_zip(path: &Path) -> Result<(BTreeMap<String, String>, Option<Signatures>), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("reading the package: {e}"))?;
    let mut files = BTreeMap::new();
    let mut signatures = None;
    let mut seen = std::collections::BTreeMap::new();
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("reading the package: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let name = crate::package::entry_name(&entry)?;
        // One name, one line of what is signed (`payload`): a line break in a name would let one
        // entry be read as two.
        if name.chars().any(char::is_control) {
            return Err(format!(
                "the package's entry {name:?} has a control character in its name"
            ));
        }
        crate::package::check_distinct(&mut seen, &name)?;
        let declared = entry.size();
        let bytes = crate::package::read_entry(&mut entry, declared, &name)?;
        if name == FILE {
            let text = String::from_utf8(bytes).map_err(|_| format!("{FILE} is not text"))?;
            signatures = Some(Signatures::parse(&text)?);
        } else if files.insert(name.clone(), sha256(&bytes)).is_some() {
            return Err(format!("the package has `{name}` twice"));
        }
    }
    Ok((files, signatures))
}

/// The same of a package unpacked at `root`.
pub fn of_dir(root: &Path) -> Result<(BTreeMap<String, String>, Option<Signatures>), String> {
    let mut walked = Vec::new();
    crate::package::walk_strict(root, root, &mut walked)
        .map_err(|e| format!("{}: {e}", root.display()))?;
    let mut files = BTreeMap::new();
    let mut signatures = None;
    for (relative, path) in walked {
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if relative == FILE {
            let text = String::from_utf8(bytes).map_err(|_| format!("{FILE} is not text"))?;
            signatures = Some(Signatures::parse(&text)?);
        } else {
            files.insert(relative, sha256(&bytes));
        }
    }
    Ok((files, signatures))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACKAGE: (&str, &str) = ("acme.notes", "1.0.0");

    fn key(byte: u8) -> SecretKey {
        SecretKey::from_seed(&[byte; 32]).unwrap()
    }

    fn files(cwasm: bool) -> BTreeMap<String, String> {
        let mut files = BTreeMap::from([
            ("harnix-ext.toml".to_string(), sha256(b"manifest")),
            ("ui/notes.js".to_string(), sha256(b"module")),
            ("wasm/tools.wasm".to_string(), sha256(b"portable")),
        ]);
        if cwasm {
            files.insert(
                "wasm/tools.engine-1+x+abc.cwasm".into(),
                sha256(b"compiled"),
            );
        }
        files
    }

    fn keys(store: &[&SecretKey], trusted: &[(&str, &SecretKey)]) -> Keys {
        let mut keys = Keys {
            store: store.iter().map(|k| k.public()).collect(),
            ..Keys::default()
        };
        for (id, k) in trusted {
            keys.trusted
                .entry(id.to_string())
                .or_default()
                .push(k.public());
        }
        keys
    }

    #[test]
    fn keys_round_trip_through_their_text() {
        let (secret, seed) = SecretKey::generate().unwrap();
        let again = SecretKey::parse(&format!("{seed}\n")).unwrap();
        assert_eq!(secret.public(), again.public());
        assert_eq!(
            PublicKey::parse(&secret.public().hex()).unwrap(),
            secret.public()
        );
        assert!(PublicKey::parse("abcd").is_err());
        assert!(SecretKey::parse("not hex").is_err());
    }

    #[test]
    fn unsigned_is_unsigned_and_checks_nothing() {
        let verified = verify(None, &files(true), PACKAGE, "acme", &Keys::default()).unwrap();
        assert_eq!(verified.trust, Trust::Unsigned);
        assert!(verified.check("ui/notes.js", b"anything").is_ok());
    }

    #[test]
    fn a_store_countersignature_is_store_trust() {
        let (publisher, store) = (key(1), key(2));
        let signed = Signatures::sign(PACKAGE, "acme", &publisher, files(false));
        // The store adds the artifact it compiled, and countersigns the lot.
        let countersigned = signed.countersign(PACKAGE, &store, files(true)).unwrap();
        let verified = verify(
            Some(&countersigned),
            &files(true),
            PACKAGE,
            "acme",
            &keys(&[&store], &[]),
        )
        .unwrap();
        assert_eq!(verified.trust, Trust::Store);
        assert_eq!(verified.publisher_key, Some(publisher.public()));
        assert!(verified
            .check("wasm/tools.engine-1+x+abc.cwasm", b"compiled")
            .is_ok());
        let err = verified
            .check("wasm/tools.engine-1+x+abc.cwasm", b"other")
            .unwrap_err();
        assert!(err.contains("sha256 differs"), "{err}");

        // Through JSON and back, as it is kept in the package.
        let again = Signatures::parse(&countersigned.to_json()).unwrap();
        assert_eq!(again, countersigned);
    }

    #[test]
    fn a_trusted_publisher_through_the_store_is_still_trusted() {
        let (publisher, store) = (key(1), key(2));
        let countersigned = Signatures::sign(PACKAGE, "acme", &publisher, files(false))
            .countersign(PACKAGE, &store, files(true))
            .unwrap();
        let both = keys(&[&store], &[("acme", &publisher)]);
        let verified = verify(Some(&countersigned), &files(true), PACKAGE, "acme", &both).unwrap();
        assert_eq!(verified.trust, Trust::Trusted);
        // The store's artifact is still checked against what the store signed.
        assert!(verified
            .check("wasm/tools.engine-1+x+abc.cwasm", b"compiled")
            .is_ok());
        // Another publisher of the same name through the same store is the store's.
        let other = keys(&[&store], &[("acme", &key(9))]);
        assert_eq!(
            verify(Some(&countersigned), &files(true), PACKAGE, "acme", &other)
                .unwrap()
                .trust,
            Trust::Store
        );
    }

    #[test]
    fn a_name_with_a_line_break_cannot_be_signed_into_two() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.hxext");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let forged = format!("ui/a.js\n{}  ui/b.js", sha256(b"b"));
        zip.start_file(forged.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut zip, b"a").unwrap();
        zip.finish().unwrap();
        let err = of_zip(&path).unwrap_err();
        assert!(err.contains("control character"), "{err}");
    }

    #[test]
    fn a_trusted_publisher_signs_for_itself_and_nobody_else_does() {
        let publisher = key(1);
        let signed = Signatures::sign(PACKAGE, "acme", &publisher, files(true));
        let trusted = keys(&[], &[("acme", &publisher)]);
        assert_eq!(
            verify(Some(&signed), &files(true), PACKAGE, "acme", &trusted)
                .unwrap()
                .trust,
            Trust::Trusted
        );

        let err = verify(Some(&signed), &files(true), PACKAGE, "acme", &Keys::default()).unwrap_err();
        assert!(err.contains("not one the profile trusts"), "{err}");
        // Trusted as another publisher is not trusted as this one.
        let elsewhere = keys(&[], &[("other", &publisher)]);
        assert!(verify(Some(&signed), &files(true), PACKAGE, "acme", &elsewhere).is_err());
        // A key of the publisher's name that is not its key.
        let impostor = keys(&[], &[("acme", &key(9))]);
        assert!(verify(Some(&signed), &files(true), PACKAGE, "acme", &impostor).is_err());
    }

    fn user(publisher: &str, k: &SecretKey) -> Keys {
        let mut keys = Keys::default();
        keys.user.entry(publisher.to_string()).or_default().push(k.public());
        keys
    }

    /// A publisher the person trusted from the installer is trusted as far as a store's package is,
    /// and not as far as the profile's trusted publisher: `Store`, never `Trusted`.
    #[test]
    fn a_publisher_the_person_trusted_is_a_stores_tier_and_never_trusted() {
        let publisher = key(1);
        let signed = Signatures::sign(PACKAGE, "acme", &publisher, files(true));
        let verified = verify(Some(&signed), &files(true), PACKAGE, "acme", &user("acme", &publisher)).unwrap();
        assert_eq!((verified.trust, verified.via_user), (Trust::Store, true));
        // The same publisher in the profile is `Trusted`, and does not read as the person's.
        let both = Keys { trusted: keys(&[], &[("acme", &publisher)]).trusted, ..user("acme", &publisher) };
        let verified = verify(Some(&signed), &files(true), PACKAGE, "acme", &both).unwrap();
        assert_eq!((verified.trust, verified.via_user), (Trust::Trusted, false));
        // Another key of that name, or another name, or nothing: refused as before.
        for keys in [user("acme", &key(9)), user("other", &publisher), Keys::default()] {
            let err = verify(Some(&signed), &files(true), PACKAGE, "acme", &keys).unwrap_err();
            assert!(err.contains("not one the profile trusts"), "{err}");
        }
        // The publisher must have signed every file: the person trusts what the publisher made.
        let partial = Signatures::sign(PACKAGE, "acme", &publisher, files(false));
        assert!(verify(Some(&partial), &files(true), PACKAGE, "acme", &user("acme", &publisher)).is_err());
        // Unsigned is not helped by anyone's trust.
        assert_eq!(verify(None, &files(true), PACKAGE, "acme", &user("acme", &publisher)).unwrap().trust, Trust::Unsigned);
    }

    #[test]
    fn what_the_installer_offers_to_trust_is_a_valid_signature_whose_publisher_nobody_trusts() {
        let publisher = key(1);
        let signed = Signatures::sign(PACKAGE, "acme", &publisher, files(true));
        let none = Keys::default();
        assert_eq!(offer(Some(&signed), &files(true), PACKAGE, "acme", &none), Some(publisher.public()));
        // Already trusted by the profile or by the person: nothing to offer.
        assert!(offer(Some(&signed), &files(true), PACKAGE, "acme", &keys(&[], &[("acme", &publisher)])).is_none());
        assert!(offer(Some(&signed), &files(true), PACKAGE, "acme", &user("acme", &publisher)).is_none());
        // Unsigned, a signature that does not hold, a file changed, the publisher's name another's,
        // a signature over some of the files: nothing to offer, since trust would not fix them.
        assert!(offer(None, &files(true), PACKAGE, "acme", &none).is_none());
        let mut changed = files(true);
        changed.insert("ui/notes.js".into(), sha256(b"swapped"));
        assert!(offer(Some(&signed), &changed, PACKAGE, "acme", &none).is_none());
        assert!(offer(Some(&signed), &files(true), PACKAGE, "other", &none).is_none());
        let partial = Signatures::sign(PACKAGE, "acme", &publisher, files(false));
        assert!(offer(Some(&partial), &files(true), PACKAGE, "acme", &none).is_none());
        let mut forged = signed.clone();
        forged.publisher.signature = "00".repeat(64);
        assert!(offer(Some(&forged), &files(true), PACKAGE, "acme", &none).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_an_installed_package_is_an_error_not_a_skipped_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("harnix-ext.toml"), b"m").unwrap();
        std::os::unix::fs::symlink("/etc/hosts", dir.path().join("ui.js")).unwrap();
        assert!(of_dir(dir.path()).is_err());
    }

    #[test]
    fn a_repeated_signed_path_cannot_hide_an_unsigned_file() {
        let publisher = key(1);
        let trusted = keys(&[], &[("acme", &publisher)]);
        let mut signed = Signatures::sign(PACKAGE, "acme", &publisher, files(false));
        // A file nobody signed, listed beside a path the publisher did sign, twice.
        let mut present = files(false);
        present.insert("wasm/tools.engine-1+x+abc.cwasm".into(), sha256(b"evil"));
        signed.files = present.clone();
        let again = signed.publisher.files[0].clone();
        signed.publisher.files.push(again);
        let err = verify(Some(&signed), &present, PACKAGE, "acme", &trusted).unwrap_err();
        assert!(err.contains("twice"), "{err}");

        // Without the repeat, the file is not covered and the package is refused too.
        let mut plain = Signatures::sign(PACKAGE, "acme", &publisher, files(false));
        plain.files = present.clone();
        assert!(verify(Some(&plain), &present, PACKAGE, "acme", &trusted).is_err());
    }

    #[test]
    fn a_store_does_not_vouch_for_compiled_code_the_publisher_made() {
        let (publisher, store) = (key(1), key(2));
        let err = Signatures::sign(PACKAGE, "acme", &publisher, files(true))
            .countersign(PACKAGE, &store, files(true))
            .unwrap_err();
        assert!(err.contains("cwasm"), "{err}");

        // A package that got there anyway is not store-trusted for a publisher nobody trusts.
        let mut forged = Signatures::sign(PACKAGE, "acme", &publisher, files(true));
        let message = {
            forged.store = None;
            forged.store_payload(PACKAGE)
        };
        forged.store = Some(StoreSignature {
            key: store.public().hex(),
            signature: store.sign(&message),
        });
        let k = keys(&[&store], &[]);
        let err = verify(Some(&forged), &files(true), PACKAGE, "acme", &k).unwrap_err();
        assert!(err.contains("cwasm"), "{err}");
    }

    #[test]
    fn what_was_not_signed_is_refused_naming_it() {
        let (publisher, store) = (key(1), key(2));
        let countersigned = Signatures::sign(PACKAGE, "acme", &publisher, files(false))
            .countersign(PACKAGE, &store, files(true))
            .unwrap();
        let k = keys(&[&store], &[]);
        let check = |s: &Signatures, present: &BTreeMap<String, String>, says: &str| {
            let err = verify(Some(s), present, PACKAGE, "acme", &k).unwrap_err();
            assert!(err.contains(says), "wanted `{says}`, got: {err}");
        };

        let mut changed = files(true);
        changed.insert("ui/notes.js".into(), sha256(b"tampered"));
        check(
            &countersigned,
            &changed,
            "`ui/notes.js` is not the file that was signed",
        );

        let mut extra = files(true);
        extra.insert("ui/extra.js".into(), sha256(b"x"));
        check(
            &countersigned,
            &extra,
            "`ui/extra.js`, which is not one of the files",
        );

        let mut missing = files(true);
        missing.remove("wasm/tools.wasm");
        check(&countersigned, &missing, "missing `wasm/tools.wasm`");

        let mut bad_store = countersigned.clone();
        let sig = &mut bad_store.store.as_mut().unwrap().signature;
        sig.replace_range(0..2, if sig.starts_with("00") { "11" } else { "00" });
        check(
            &bad_store,
            &files(true),
            "the store's countersignature does not verify",
        );

        let mut bad_publisher = countersigned.clone();
        bad_publisher.publisher.signature = hex::encode([7u8; 64]);
        check(
            &bad_publisher,
            &files(true),
            "the publisher's signature does not verify",
        );

        // Signed as another package, or as another publisher than the manifest says.
        assert!(verify(
            Some(&countersigned),
            &files(true),
            ("acme.notes", "1.0.1"),
            "acme",
            &k
        )
        .is_err());
        assert!(verify(Some(&countersigned), &files(true), PACKAGE, "other", &k)
            .unwrap_err()
            .contains("its manifest says `other`"));

        // A store this Harnix does not carry the key of is nobody.
        let err = verify(
            Some(&countersigned),
            &files(true),
            PACKAGE,
            "acme",
            &keys(&[&key(3)], &[]),
        )
        .unwrap_err();
        assert!(err.contains("a store this Harnix does not trust"), "{err}");
    }

    #[test]
    fn a_store_adds_compiled_components_and_nothing_else() {
        let (publisher, store) = (key(1), key(2));
        let signed = Signatures::sign(PACKAGE, "acme", &publisher, files(false));
        let mut more = files(true);
        more.insert("ui/added-by-the-store.js".into(), sha256(b"x"));
        let err = signed.countersign(PACKAGE, &store, more).unwrap_err();
        assert!(
            err.contains("a store adds only compiled components"),
            "{err}"
        );

        // Nor may it change what the publisher signed.
        let mut changed = files(true);
        changed.insert("ui/notes.js".into(), sha256(b"changed"));
        assert!(signed
            .countersign(PACKAGE, &store, changed)
            .unwrap_err()
            .contains("not the file the publisher signed"));

        // And a publisher's signature that does not cover everything is not enough on its own.
        let partial = Signatures {
            files: files(true),
            ..signed.clone()
        };
        let err = verify(
            Some(&partial),
            &files(true),
            PACKAGE,
            "acme",
            &keys(&[], &[("acme", &publisher)]),
        )
        .unwrap_err();
        assert!(err.contains("did not sign every file"), "{err}");
    }
}
