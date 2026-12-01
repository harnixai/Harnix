//! docs/store-api.md (and its English twin) against the code: every sample the documents print is
//! read, signed and verified by the types the client uses, and both languages carry the same
//! samples. A sample is a fenced block whose info string is `json <kind>`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use harnix_pkg::signature::{PublicKey, Signatures};
use harnix_pkg::store::{
    compare_versions, format_utc, parse_utc, sign_catalog, sign_catalog_with, Index, CatalogSignature,
    INDEX_FORMAT,
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{json, Value};

/// The key the documents sign their samples with: a seed of thirty-two bytes `07`.
const SAMPLE_SEED: [u8; 32] = [7; 32];
/// The second key of the rotation sample: thirty-two bytes `08`.
const SECOND_SEED: [u8; 32] = [8; 32];

const DOCS: [&str; 2] = ["store-api.md", "store-api.en.md"];

fn doc(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The blocks of `kind` in `text`, in order.
fn blocks(text: &str, kind: &str) -> Vec<String> {
    let open = format!("```json {kind}");
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        match &mut current {
            None if line.trim_end() == open => current = Some(String::new()),
            Some(body) if line.starts_with("```") => {
                out.push(std::mem::take(body));
                current = None;
            }
            Some(body) => {
                body.push_str(line);
                body.push('\n');
            }
            None => {}
        }
    }
    out
}

fn sample_key() -> harnix_pkg::signature::SecretKey {
    harnix_pkg::signature::SecretKey::parse(&hex::encode(SAMPLE_SEED)).unwrap()
}

fn sample_public() -> PublicKey {
    public_of(&SAMPLE_SEED)
}

fn public_of(seed: &[u8; 32]) -> PublicKey {
    let pair = Ed25519KeyPair::from_seed_unchecked(seed).unwrap();
    PublicKey::parse(&hex::encode(pair.public_key().as_ref())).unwrap()
}

fn secret_of(seed: &[u8; 32]) -> harnix_pkg::signature::SecretKey {
    harnix_pkg::signature::SecretKey::parse(&hex::encode(seed)).unwrap()
}

/// The reference form of what a catalog signature is over: written here again, from the
/// documents' rule alone, so that the code is checked against the rule and not against itself.
fn canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).unwrap());
                out.push(':');
                canonical(&map[key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&serde_json::to_string(other).unwrap()),
    }
}

fn signed_bytes(unsigned: &Value) -> Vec<u8> {
    let mut text = String::from("harnix-store-index@1 catalog\n");
    canonical(unsigned, &mut text);
    text.into_bytes()
}

fn at(text: &str) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(parse_utc(text).unwrap())
}

fn unsigned(text: &str) -> Value {
    let mut value: Value = serde_json::from_str(text).unwrap();
    value.as_object_mut().unwrap().remove("signature");
    value
}

#[test]
fn both_languages_print_the_same_samples() {
    let (zh, en) = (doc(DOCS[0]), doc(DOCS[1]));
    for kind in ["index", "signature-block", "signed-bytes", "rotating", "signatures-file", "planned"] {
        let (a, b) = (blocks(&zh, kind), blocks(&en, kind));
        assert!(!a.is_empty(), "the Chinese document has no `{kind}` sample");
        let values = |blocks: &[String]| -> Vec<Value> {
            blocks
                .iter()
                .map(|b| serde_json::from_str(b).unwrap_or_else(|e| panic!("`{kind}`: {e}\n{b}")))
                .collect()
        };
        assert_eq!(values(&a), values(&b), "the `{kind}` samples differ between the languages");
    }
}

#[test]
fn the_sample_catalog_is_one_the_client_reads_and_believes() {
    for name in DOCS {
        let text = doc(name);
        let samples = blocks(&text, "index");
        assert_eq!(samples.len(), 1, "{name}: one `index` sample");
        let sample = &samples[0];
        // Read, and written back, it is the same document: no field the document names is one the
        // types would drop or rename.
        let index = Index::parse(sample.as_bytes()).unwrap();
        let again = serde_json::to_value(&index).unwrap();
        assert_eq!(again, serde_json::from_str::<Value>(sample).unwrap(), "{name}");
        // Signed with the documented key, believed before `expires`, and not at or after it.
        let keys = [sample_public()];
        let expires = at(&index.expires);
        Index::verify(sample.as_bytes(), &keys, expires - Duration::from_secs(1)).unwrap();
        let late = Index::verify(sample.as_bytes(), &keys, expires).unwrap_err();
        assert!(late.contains("expired at"), "{late}");
        // The signature is over the rule's bytes, not only over what the code happens to make.
        let signature = index.signature.clone().unwrap();
        assert_eq!(signature.key, sample_public().hex());
        let mut tampered: Value = serde_json::from_str(sample).unwrap();
        tampered["packages"][0]["versions"][0]["revoked"] = json!("removed by someone on the path");
        let error = Index::verify(tampered.to_string().as_bytes(), &keys, expires - Duration::from_secs(1)).unwrap_err();
        assert!(error.contains("does not verify"), "{error}");
        // The sample says what it shows: the older version is revoked, the newest is chosen.
        let package = &index.packages[0];
        assert!(package.withdrawn("1.0.0").is_some());
        assert!(package.withdrawn("1.2.0").is_none());
    }
}

#[test]
fn the_signature_block_is_the_one_the_code_writes() {
    for name in DOCS {
        let text = doc(name);
        let block: Value = serde_json::from_str(&blocks(&text, "signature-block")[0]).unwrap();
        let typed: CatalogSignature = serde_json::from_value(block.clone()).unwrap();
        assert_eq!(serde_json::to_value(&typed).unwrap(), block);
        // A field it does not name is refused: the block is closed.
        let mut extra = block.clone();
        extra["alg"] = json!("ed25519");
        assert!(serde_json::from_value::<CatalogSignature>(extra).is_err());
    }
}

#[test]
fn the_signed_bytes_are_what_the_documents_say() {
    for name in DOCS {
        let text = doc(name);
        let worked = blocks(&text, "signed-bytes");
        // The sample is `{"catalog": <a small catalog>, "bytes": "<the bytes, \n written out>", "signature": "<hex>"}`.
        let sample: Value = serde_json::from_str(&worked[0]).unwrap();
        let catalog = sample["catalog"].clone();
        let bytes = signed_bytes(&catalog);
        assert_eq!(String::from_utf8(bytes.clone()).unwrap(), sample["bytes"].as_str().unwrap(), "{name}");
        // Signed by anybody who follows the rule, the catalog is believed.
        let pair = Ed25519KeyPair::from_seed_unchecked(&SAMPLE_SEED).unwrap();
        assert_eq!(hex::encode(pair.sign(&bytes).as_ref()), sample["signature"].as_str().unwrap(), "{name}");
        let mut signed = catalog.clone();
        signed["signature"] = json!({"key": sample_public().hex(), "signature": sample["signature"]});
        Index::verify(signed.to_string().as_bytes(), &[sample_public()], at("2026-12-13T00:00:00Z") - Duration::from_secs(1)).unwrap();
        // And the code signs the same bytes: ed25519 is deterministic.
        let mut by_code = catalog;
        sign_catalog(&mut by_code, &sample_key()).unwrap();
        assert_eq!(by_code["signature"]["signature"], sample["signature"], "{name}");
    }
}

/// Verify `signature` over `bytes` with the key `key` (hex), by the rule alone.
fn holds(key: &str, bytes: &[u8], signature: &str) -> bool {
    let key = hex::decode(key).unwrap();
    let signature = hex::decode(signature).unwrap();
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key).verify(bytes, &signature).is_ok()
}

#[test]
fn the_rotation_sample_is_believed_with_either_key_and_by_the_rule() {
    for name in DOCS {
        let text = doc(name);
        let sample = &blocks(&text, "rotating")[0];
        let catalog: Value = serde_json::from_str(sample).unwrap();
        let now = at(catalog["expires"].as_str().unwrap()) - Duration::from_secs(1);
        let (first, second) = (public_of(&SAMPLE_SEED), public_of(&SECOND_SEED));
        // A Harnix carrying either key believes it; one carrying neither does not.
        Index::verify(sample.as_bytes(), &[first], now).unwrap();
        Index::verify(sample.as_bytes(), &[second], now).unwrap();
        let other = PublicKey::parse(&hex::encode([9u8; 32])).unwrap();
        let err = Index::verify(sample.as_bytes(), &[other], now).unwrap_err();
        assert!(err.contains("a key this Harnix does not carry"), "{err}");
        // By the rule: each of `signatures` over the catalog without either; `signature` over the
        // catalog without itself, `signatures` included.
        let mut bare = catalog.clone();
        let object = bare.as_object_mut().unwrap();
        let single = object.remove("signature").unwrap();
        let several = object.remove("signatures").unwrap();
        let keys: Vec<&str> = several.as_array().unwrap().iter().map(|s| s["key"].as_str().unwrap()).collect();
        assert_eq!(keys, [first.hex(), second.hex()], "{name}");
        for s in several.as_array().unwrap() {
            assert!(holds(s["key"].as_str().unwrap(), &signed_bytes(&bare), s["signature"].as_str().unwrap()), "{name}");
        }
        let mut with_several = bare.clone();
        with_several["signatures"] = several.clone();
        assert_eq!(single["key"], json!(first.hex()));
        assert!(holds(single["key"].as_str().unwrap(), &signed_bytes(&with_several), single["signature"].as_str().unwrap()), "{name}");
        // And the code signs it the same way.
        let mut by_code = bare;
        sign_catalog_with(&mut by_code, &[secret_of(&SAMPLE_SEED), secret_of(&SECOND_SEED)]).unwrap();
        assert_eq!(by_code, catalog, "{name}");
    }
}

#[test]
fn a_field_the_client_does_not_know_is_ignored_and_still_signed() {
    let text = doc(DOCS[0]);
    let mut catalog = unsigned(&blocks(&text, "index")[0]);
    catalog["packages"][0]["versions"][0]["review"] = json!({"by": "someone"});
    catalog["added_later"] = json!(true);
    sign_catalog(&mut catalog, &sample_key()).unwrap();
    let bytes = catalog.to_string();
    Index::verify(bytes.as_bytes(), &[sample_public()], at("2026-12-01T00:00:00Z")).unwrap();
    // Taking the added field out breaks the signature: it is covered.
    let mut stripped = catalog;
    stripped.as_object_mut().unwrap().remove("added_later");
    let error = Index::verify(stripped.to_string().as_bytes(), &[sample_public()], at("2026-12-01T00:00:00Z")).unwrap_err();
    assert!(error.contains("does not verify"), "{error}");
}

/// Every refusal the table in the documents lists, made, with the words the client says it in.
#[test]
fn the_refusals_the_documents_list_are_the_ones_the_client_makes() {
    let text = doc(DOCS[0]);
    let sample = blocks(&text, "index").remove(0);
    let keys = [sample_public()];
    let now = at("2026-12-01T00:00:00Z");
    let refused = |bytes: &[u8], keys: &[PublicKey], now| Index::verify(bytes, keys, now).unwrap_err();
    let resign = |edit: &dyn Fn(&mut Value)| -> String {
        let mut catalog = unsigned(&sample);
        edit(&mut catalog);
        sign_catalog(&mut catalog, &sample_key()).unwrap();
        catalog.to_string()
    };

    assert!(refused(b"not json", &keys, now).contains("does not read"));
    assert!(refused(unsigned(&sample).to_string().as_bytes(), &keys, now).contains("is not signed"));
    let other = PublicKey::parse(&hex::encode([9u8; 32])).unwrap();
    assert!(refused(sample.as_bytes(), &[other], now).contains("a key this Harnix does not carry"));
    let mut unreadable: Value = serde_json::from_str(&sample).unwrap();
    unreadable["signature"] = json!(3);
    assert!(refused(unreadable.to_string().as_bytes(), &keys, now).contains("signature does not read"));
    let mut forged: Value = serde_json::from_str(&sample).unwrap();
    forged["name"] = json!("Another store");
    assert!(refused(forged.to_string().as_bytes(), &keys, now).contains("does not verify"));
    assert!(refused(resign(&|c| c["format"] = json!("harnix-store-index@2")).as_bytes(), &keys, now)
        .contains("this Harnix reads `harnix-store-index@1`"));
    assert!(refused(resign(&|c| { c.as_object_mut().unwrap().remove("expires"); }).as_bytes(), &keys, now)
        .contains("no expiry it can be held to"));
    assert!(refused(resign(&|c| c["expires"] = json!("2026-12-01")).as_bytes(), &keys, now)
        .contains("no expiry it can be held to"));
    assert!(refused(sample.as_bytes(), &keys, at("2027-01-01T00:00:00Z")).contains("expired at 2026-12-13T00:00:00Z"));
    assert_eq!(INDEX_FORMAT, "harnix-store-index@1");
}

#[test]
fn the_times_and_versions_follow_the_stated_forms() {
    assert_eq!(parse_utc("1970-01-01T00:00:00Z"), Ok(0));
    assert_eq!(format_utc(parse_utc("2026-12-13T00:00:00Z").unwrap()), "2026-12-13T00:00:00Z");
    for bad in ["2026-12-13", "2026-12-13T00:00:00", "2026-12-13T00:00:00+00:00", "2026-02-30T00:00:00Z", "2026-12-13 00:00:00Z", "2026-12-13T00:00:00.5Z"] {
        assert!(parse_utc(bad).is_err(), "{bad}");
    }
    use std::cmp::Ordering::{Equal, Greater, Less};
    assert_eq!(compare_versions("1.10.0", "1.2.0"), Greater);
    assert_eq!(compare_versions("1.0.0-rc.1", "1.0.0"), Less);
    assert_eq!(compare_versions("1.0.0+a", "1.0.0+b"), Equal);
}

#[test]
fn the_package_signatures_sample_is_what_a_package_carries() {
    for name in DOCS {
        let text = doc(name);
        let sample = &blocks(&text, "signatures-file")[0];
        let signatures = Signatures::parse(sample).unwrap();
        assert_eq!(serde_json::to_value(&signatures).unwrap(), serde_json::from_str::<Value>(sample).unwrap());
        assert!(signatures.store.is_some());
    }
}

#[test]
fn the_planned_samples_are_json_and_nothing_more() {
    // They have no type in the code: they are the proposal, and are marked so in the documents.
    let text = doc(DOCS[0]);
    let planned = blocks(&text, "planned");
    assert!(planned.len() >= 4);
    for block in planned {
        let value: Value = serde_json::from_str(&block).unwrap();
        assert!(value.is_object() || value.is_array());
    }
}

/// Prints the sample signatures a document edit needs again: `cargo test -p harnix-pkg --test
/// store_api -- --ignored --nocapture`.
#[test]
#[ignore]
fn print_the_sample_signatures() {
    let text = doc(DOCS[0]);
    let mut catalog = unsigned(&blocks(&text, "index")[0]);
    sign_catalog(&mut catalog, &sample_key()).unwrap();
    println!("public key {}", sample_public().hex());
    println!("index signature {}", catalog["signature"]["signature"]);
    let worked: Value = serde_json::from_str(&blocks(&text, "signed-bytes")[0]).unwrap();
    let bytes = signed_bytes(&worked["catalog"]);
    println!("bytes {:?}", String::from_utf8(bytes.clone()).unwrap());
    let pair = Ed25519KeyPair::from_seed_unchecked(&SAMPLE_SEED).unwrap();
    println!("signed-bytes signature {}", hex::encode(pair.sign(&bytes).as_ref()));
    let mut rotating = json!({
        "format": INDEX_FORMAT,
        "issued": "2026-11-29T00:00:00Z",
        "sequence": 42,
        "expires": "2026-12-13T00:00:00Z",
        "packages": [],
    });
    sign_catalog_with(&mut rotating, &[secret_of(&SAMPLE_SEED), secret_of(&SECOND_SEED)]).unwrap();
    println!("rotating sample\n{}", serde_json::to_string_pretty(&rotating).unwrap());
}
