# The store interface (`store.harnix.app`)

[中文](store-api.md)

This document specifies the interface between Harnix and the store's cloud service. What the client **reads and writes today** is defined by the code of `harnix-pkg`
(`crates/pkg/src/store.rs`, `signature.rs`, `publish.rs`) and is marked "implemented". The interfaces the cloud service has to provide but the client does not use yet
are collected in §11, "Planned"; each one is marked **planned**, has no code behind it, and is not checked by tests.
The package format, trust levels and install flow are in [extension packages](harnix-ext-package.en.md) (§7 trust, §8 signatures, §9 store and consent); this document does not repeat them and only covers the store's wire format.

The JSON samples are checked by `crates/pkg/tests/store_api.rs`: samples tagged `json index`, `json signature-block`, `json signed-bytes`, `json rotating` and `json signatures-file` are read, verified and written back
by the types the client uses; samples tagged `json planned` are only checked to be valid JSON. The samples in the two languages must be identical, or the test fails.

MUST, SHOULD and MAY mean what RFC 2119 says: MUST is what the client refuses or fails without; SHOULD is what gets you the behaviour described.

## 1. Overview

The store is **one static catalog**, `index.json`, plus the package files the catalog lists. There is no other online interface (in the implemented part):

```
https://store.harnix.app/index.json                              the catalog: signed, expires
https://store.harnix.app/packages/<id>-<version>.<engine>.hxext   a package (a relative address in the catalog; §3.4)
```

| Object | What it is | Written by | Read by |
|---|---|---|---|
| The catalog `index.json` (§3) | Packages, versions, one package per engine, revocations, when it was issued and its sequence; signed by the store as a whole | the store (`harnix-pack index` / `sign-index`) | every Harnix client, afresh on every question |
| Entries (§3.2–§3.4) | The packages, versions and artifacts in the catalog | same, generated from the `.hxext` manifests and signatures | same |
| The signature block (§4) | The store's ed25519 signature over the whole catalog (during a key rotation, one per key, §4.1) | the store | same |
| The revocation table (§6) | A version's `revoked` and a package's `min_version`, inside the catalog and covered by its signature | the store | same |
| A package `.hxext` (§7) | A zip with its own `SIGNATURES` (signed by the publisher, countersigned by the store) | publisher, store | the client verifies it again after downloading |

The two layers of trust do not replace each other: **the catalog's signature** says "this list is the store's, and it has not expired"; **the package's own `SIGNATURES`** says "this package is the one the store countersigned".
The catalog's `capabilities` and `signatures` are only shown to a person before a download; the client never lets anything through on their account (§8).

## 2. Transport

Implemented, `Store` in `crates/pkg/src/store.rs`:

- **Method**: `GET` only; no request body, no authentication header, no conditional request (no `If-None-Match`), no retry.
- **Scheme**: `https://`; or `file://` (a directory on this machine, for tests and mirrors; it must be signed just the same). `http://` and every other scheme are refused outright.
- **Redirects**: followed only to `https://`, at most 5; a redirect to `http://` or past the limit is an error (reqwest's default would follow `https://` to `http://`; it is replaced here).
- **Timeout**: 120 seconds for one request, the body included.
- **Size**: the catalog at most 16 MiB, a package at most 256 MiB (the same number as the unpacked limit). A `Content-Length` over the limit is refused at once; without one the body is counted as it arrives and given up on past the limit.
- **Status**: only 2xx is accepted; any other status is an error (§9), 404 and 5xx are not told apart, and the body of an error response is not read.
- **Caching**: the client keeps nothing; every question (`catalog`, `install`, `update`) reads the catalog afresh. The server SHOULD give `index.json` a short `Cache-Control` (`max-age` of no more than 300 seconds is suggested) and package files `immutable`; the client uses neither `ETag` nor `Last-Modified`.
- **Type**: the server SHOULD answer `Content-Type: application/json` for `index.json`; the client does not look at it, it reads the bytes.
- **Encoding**: the catalog is UTF-8 JSON text (RFC 8259); key order and whitespace are free (the signature is over a canonical form, §4).

## 3. The catalog `index.json`

Implemented: `harnix_pkg::store::Index`, `CatalogPackage`, `CatalogVersion`, `Artifact`, `CatalogSignature`.

### 3.1 Sample

The sample is signed with the sample key of §4.3 and its `expires` is 2026-12-13; the test verifies it before that moment and refuses it after.

```json index
{
  "format": "harnix-store-index@1",
  "name": "Harnix Store",
  "issued": "2026-11-29T00:00:00Z",
  "sequence": 42,
  "expires": "2026-12-13T00:00:00Z",
  "packages": [
    {
      "id": "acme.notes",
      "title": "Notes",
      "publisher": "acme",
      "description": "Notes for sessions",
      "min_version": "1.1.0",
      "versions": [
        {
          "version": "1.0.0",
          "harnix_api": 3,
          "capabilities": {
            "net": [],
            "env": [],
            "storage_mb": 0,
            "calls": [],
            "fs": []
          },
          "signatures": {
            "publisher": "1111111111111111111111111111111111111111111111111111111111111111",
            "store": "2222222222222222222222222222222222222222222222222222222222222222"
          },
          "revoked": "the notes were readable by other extensions",
          "artifacts": {
            "*": {
              "url": "packages/acme.notes-1.0.0.hxext",
              "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
              "size": 8120
            }
          }
        },
        {
          "version": "1.2.0",
          "harnix_api": 3,
          "capabilities": {
            "net": [
              "api.acme.com"
            ],
            "env": [
              "ACME_TOKEN"
            ],
            "storage_mb": 10,
            "calls": [
              "kv.get",
              "kv.set"
            ],
            "fs": []
          },
          "signatures": {
            "publisher": "1111111111111111111111111111111111111111111111111111111111111111",
            "store": "2222222222222222222222222222222222222222222222222222222222222222"
          },
          "artifacts": {
            "wasmtime-50.0.3+aarch64-apple-darwin+bcbed0091835": {
              "url": "packages/acme.notes-1.2.0.hxext",
              "sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
              "size": 412345
            },
            "wasmtime-50.0.3+x86_64-unknown-linux-gnu+bcbed0091835": {
              "url": "packages/acme.notes-1.2.0.hxext",
              "sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
              "size": 412345
            }
          }
        }
      ]
    }
  ],
  "signature": {
    "key": "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c",
    "signature": "4805d73db34113b1b3d56fdfbfe4f12a02be4f79fd28a1f0216a15c3a92e4acce8522310bc81b67c6b8d3ffdd5bf6bd7489286d430383d3e39e54efe72924c0a"
  }
}
```

### 3.2 The catalog (root object)

| Field | Type | Required | Meaning |
|---|---|---|---|
| `format` | string | yes | MUST be `harnix-store-index@1`, or the catalog is refused (§10) |
| `name` | string | no | The store's name, shown to people only |
| `issued` | string | no | When it was signed, written as `expires` is; if present it MUST read, and it is only shown (§5) |
| `sequence` | integer | no | Goes up with every catalog the store signs, at most 2^53 − 1; the client refuses one lower than it has seen (§5) |
| `expires` | string | **yes** (refused if missing) | Until when the catalog is believed, `YYYY-MM-DDTHH:MM:SSZ`, UTC, in this one form only (§5) |
| `packages` | array of package entries | no (empty by default) | The packages on the store |
| `signature` | object, §4.1 | **yes** (refused if missing; `signatures` alone is read too) | The store's signature over everything else |
| `signatures` | array of §4.1 blocks | no | One signature per store key during a key rotation (§4.1) |

### 3.3 Package and version entries

A package entry (`packages[]`):

| Field | Type | Required | Meaning |
|---|---|---|---|
| `id` | string | yes | The package id, `<publisher>.<name>`; MUST be unique in a catalog (the client takes the first on a duplicate) |
| `title` | string | no | Display name |
| `publisher` | string | yes | The publisher id; SHOULD equal the manifest's `[extension] publisher` (the client checks the package's own manifest and signatures again when it installs) |
| `description` | string | no | One line |
| `min_version` | string, semver | no | The store supports this version and later only (§6) |
| `versions` | array of version entries | no (empty by default) | The package's versions; a `version` MUST appear once (the client takes the first on a duplicate) |

A version entry (`packages[].versions[]`):

| Field | Type | Required | Meaning |
|---|---|---|---|
| `version` | string, `x.y.z[-pre][+build]` | yes | The version, compared as semver (§8.2) |
| `harnix_api` | integer | yes | The extension interface the package is written for (the manifest's `[extension] harnix_api`), §10.2 |
| `capabilities` | any JSON | no | What the manifest asks for, e.g. `{"net":[…],"env":[…],"storage_mb":10,"calls":[…],"fs":[…]}`; for a catalog page to show before a download only |
| `signatures` | any JSON | no | The keys this version is signed with, e.g. `{"publisher":"<key>","store":"<key>"}`; likewise for people to read |
| `revoked` | string | no | The store withdrew this version, and the string is why (an empty string counts as withdrawn); `null` or absent means not withdrawn |
| `artifacts` | object: engine fingerprint → artifact | no (empty by default) | One package per engine; a package with no component uses the key `"*"`, for every engine |

An artifact (a value of `artifacts`):

| Field | Type | Required | Meaning |
|---|---|---|---|
| `url` | string | yes | The package's address: relative to the catalog's address (§3.4), or an absolute `https://` |
| `sha256` | string, 64 hex digits | yes | The sha256 of the whole `.hxext` file; the client compares it case-insensitively |
| `size` | integer, bytes | no | The file's size, for people to read only; the client does not decide on it (the limit is §2's) |

An engine fingerprint identifies the client's WebAssembly engine and target, like `wasmtime-50.0.3+aarch64-apple-darwin+bcbed0091835`; `harnix-pack fingerprint` prints this machine's.
One `.hxext` may hold the compiled components of several engines, in which case the catalog lists those engines' artifacts with the same `url`. The client looks for its own engine's fingerprint, then for `"*"`, and if neither is there it fails and lists the engines the store has (§9).

### 3.4 Where things are

- The catalog is at `https://store.harnix.app/index.json` (the built-in default, `harnix_pkg::store::DEFAULT_STORE`; a product can change it in the profile's `[ext.packages] store`).
- An artifact's `url` is resolved against **the catalog's address** (RFC 3986): `packages/acme.notes-1.2.0.hxext` becomes `https://store.harnix.app/packages/acme.notes-1.2.0.hxext`;
  an absolute `https://cdn.example.com/…` also works (packages on a CDN). The result SHOULD be `https://`: the client checks that the scheme is `https` or `file`, and when the catalog was fetched over `https://` an artifact must be `https://` too (`file://` is allowed only when the catalog itself is a local `file://`: tests and mirrors); it does not limit the host,
  since the catalog is the store's signed word and the store chooses the host; the cloud service's catalog writes `https://` only.
- What `harnix-pack index` writes: every package under `packages/` beside the catalog, named `<id>-<version>[.<engine>].hxext`; when one file holds several engines, those engines' `url`s are the same.
- There is no other interface between versions and files: no list, search, paging, fetch-by-id, or `latest` alias; the client reads the whole catalog and chooses.

## 4. The catalog's signature

Implemented: `Index::verify`, `sign_catalog`, `sign_catalog_with`.

### 4.1 The signature block

```json signature-block
{
  "key": "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c",
  "signature": "4805d73db34113b1b3d56fdfbfe4f12a02be4f79fd28a1f0216a15c3a92e4acce8522310bc81b67c6b8d3ffdd5bf6bd7489286d430383d3e39e54efe72924c0a"
}
```

| Field | Type | Meaning |
|---|---|---|
| `key` | string, 64 hex digits | The ed25519 **public key** (32 bytes) that signed |
| `signature` | string, 128 hex digits | The ed25519 signature (64 bytes) |

The object is closed: with one more field the client cannot read it (`signature does not read`, and the catalog is refused, §9).

**Several keys (`signatures`)**: while the store rotates its key, the catalog's root also carries `signatures`, an array of signature blocks, one per key; each signs the catalog without `signature` and `signatures` (§4.2).
`signature` is still written (with the first key), and it signs the catalog without `signature` itself, **with `signatures` in it**, so a client that reads only `signature` still verifies it.
The client looks for a key it carries among `signature` and `signatures`, and believes the catalog if one of them verifies (§8.1). With a single key there is no `signatures`.
The sample below is signed by the sample key of §4.3 and by a second sample key (seed: 32 bytes of `08`); a client carrying either one believes it:

```json rotating
{
  "format": "harnix-store-index@1",
  "issued": "2026-11-29T00:00:00Z",
  "sequence": 42,
  "expires": "2026-12-13T00:00:00Z",
  "packages": [],
  "signatures": [
    {
      "key": "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c",
      "signature": "3cce7acd6f612a477d09810a0448255745c583bb09f38b5d765958446b0b4754d93503b677e80a836899bba147c78ec236440a5b1a2988a0982fa5106ec50305"
    },
    {
      "key": "1398f62c6d1a457c51ba6a4b5f3dbd2f69fca93216218dc8997e416bd17d93ca",
      "signature": "b595348a9088969c6e11fe025ad9ff2fddb3309d4cf150935882bc934c05f80fe99fdbc3d54b44e04b0b38da1c8246027effe1bb04d870dddf59bab5f90d4c0a"
    }
  ],
  "signature": {
    "key": "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c",
    "signature": "91c3dce2627d96dd5468c5dac3bef5c99362a2247a8d359c8018b756507f0d20229fc9c7093164e87f2a6144cd58de85f755dac7e23b8bfd85e25d9329d42a0f"
  }
}
```

### 4.2 What the signature covers

What is signed is these bytes:

```
harnix-store-index@1 catalog⏎
<the catalog in canonical form, without its top-level signature>
```

`⏎` is one newline (`\n`, 0x0A). The canonical form (one way to write it, so that the same bytes come out however either side's JSON library orders keys):

1. Take the whole catalog's JSON value, **remove the top-level `signature`** (for a signature in `signatures`, remove `signatures` too, §4.1), and keep all the rest, including the fields the client does not know (§10.3);
2. Sort every object's keys ascending by their **UTF-8 bytes**; keep arrays in order;
3. Write no whitespace at all (none around the colons or commas);
4. Write strings as JSON, escaping **only** what must be: `"` → `\"`, `\` → `\\`, `\b \f \n \r \t`, and every other character below 0x20 as `\u00xx` (lower-case hex);
   `/`, non-ASCII characters and 0x7F are **not** escaped and are written as UTF-8;
5. Numbers MUST be integers (the catalog only has `harnix_api`, `size`, `storage_mb`, `sequence` and the like), written in decimal with no sign, decimal point, exponent or leading zero, and no larger than 2^53 − 1;
   booleans and `null` are written literally as `true`, `false`, `null`.

Sign those bytes with ed25519 (RFC 8032, pure EdDSA, no pre-hashing); the public key and the signature are written in lower-case hex.

A minimal example follows (`bytes` is what is signed, with `⏎` written as `\n` in JSON), signed with the sample key of §4.3; the test recomputes it with a second implementation written from the rules above and independent of the code:

```json signed-bytes
{
  "catalog": {
    "format": "harnix-store-index@1",
    "expires": "2026-12-13T00:00:00Z",
    "packages": []
  },
  "bytes": "harnix-store-index@1 catalog\n{\"expires\":\"2026-12-13T00:00:00Z\",\"format\":\"harnix-store-index@1\",\"packages\":[]}",
  "signature": "895dd40753fbffb399c8044d934fe99d3457dc6121c539027c838a5acc6c2d922dd126a789d79ba82b7d98f15e4d73243d7cf5a2411c6825f967cea92842c00e"
}
```

### 4.3 The sample key

The samples in the documents are signed with a public key that **is not any store's, and no client trusts it**: its seed is 32 bytes of `07` (hex `0707…07`), and its public key is

```
ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c
```

When building the cloud service's signing side, check it against the samples first: the same seed and the same rules give the same signature (ed25519 is deterministic).

### 4.4 Whose key counts

The client carries a list of store public keys (`harnix_pkg::store::STORE_KEYS`, one key today); the catalog's `signature.key`, or one of the keys in `signatures`, MUST be in it; a profile cannot add to it (it can only name trusted publishers).
The same key is also the one that **countersigns packages**: a package's `SIGNATURES` `store.key` has to be in the same list for the package to have `store` trust.
Rotating the key takes two steps: a new Harnix release first carries both the old and the new key; during the transition the store signs the catalog with both (`signatures`, the old key first, which is also `signature`), so old clients carrying the old key and new ones carrying the new key both believe it; once the old clients have upgraded, the store signs with the new key alone. Revoking a key still means a new Harnix release (§11.4).

## 5. Expiry and the clock

Implemented.

- The catalog is believed only before `expires`: the client judges by **this machine's wall clock** (`SystemTime::now()`) and refuses when `now >= expires` (the second of `expires` itself is already expired). There is no tolerance for clock skew and no detection of the clock being set back.
- The only form is `YYYY-MM-DDTHH:MM:SSZ`: a four-digit year (1970 or later), two-digit month, day, hour, minute and second, capital `T` and `Z`, UTC;
  no fractional seconds, no `+00:00`, no date alone; a day the month does not have (30 February) is refused, not rolled over into another date. An `expires` that cannot be read is the same as a missing one (§9).
- The default validity is **14 days** (`--days` of `harnix-pack index` and `sign-index`, default `harnix_pkg::publish::CATALOG_VALID`): long enough that a store published by hand is not refused after a week, short enough that an old copy cannot pass for the catalog for long.
- **The store SHOULD** re-sign and re-publish before `expires` (half the validity is suggested), even when the content has not changed: once the catalog expires, every client's store tab, `install` and `update` stop.
- **Freshness**: the catalog carries `issued` (when it was signed) and `sequence` (an integer that goes up with every catalog the store signs; written by `harnix-pack index` and `sign-index`, one more than the previous one by default).
  The client keeps the greatest `sequence` it has seen from each store, by the store's address, in the user's state directory (`<state dir>/ext/packages/data/store-sequence.json`), so it survives a restart; afterwards it refuses a lower one (`store catalog older than one already seen`),
  and, once it has seen a catalog with a `sequence`, one without any (it can only be older). A store that has never given a `sequence` still has its catalogs without one accepted. `issued` is only checked to read and shown; old and new are told by `sequence` alone.
- So a man in the middle (a CDN, a mirror) cannot hand **an older, unexpired** catalog to a client that **has read a newer one**; but a client reading this store for the first time (or one whose state directory was cleared) has `expires` as its only bound:
  a store that needs revocations to bite quickly SHOULD still use a shorter validity (`--days`), at the price of re-signing more often.

## 6. The revocation table

Implemented. Revocation is not a separate file: it is two fields of the catalog, covered by its signature, so a man in the middle **cannot drop** a revocation, only swap the whole catalog for an older one (§5).

- **A version withdrawn**: the version entry's `revoked: "<why>"`.
- **A version too old**: the package entry's `min_version`: a version older than it (compared as semver) is treated as withdrawn, with the reason "the store supports `<id>` from <min> on". A version the catalog does not list at all is also held to `min_version` (a version installed on a client may have been taken down from the catalog).

The client treats both alike (`CatalogPackage::withdrawn`):

- it is not installed from the store again, by name or not (`install` and `update` with a `version` answer `REFUSED` too);
- it is not offered as "latest": the newest of the rest is;
- where it is already installed, `catalog` shows `installed_revoked` (the reason) on that row and the install record keeps it too (`revoked` in `packages.list`), but it is **not stopped automatically**: whether to stop it is for the person to decide.

A revocation takes effect when the client next reads the catalog: that is every time, so the delay is the moment the store publishes the new catalog plus the CDN's cache. To undo one, remove the field and sign again.

## 7. Downloading a package

Implemented, `Store::download`:

1. `GET` the artifact's `url` (the transport rules of §2, limit 256 MiB);
2. compute the sha256 of the whole file and compare it to the artifact's `sha256` (case-insensitively); on a mismatch refuse, naming both values (§9), and write nothing;
3. only then write it to the staging directory, after which the install flow verifies **the package's own `SIGNATURES`**, computes the digest and unpacks (extension packages §8, §9).

So a CDN or mirror that changes the package's bytes is caught at step 2; and if the store signed a wrong sha256 into the catalog, the package's own signatures are still there at step 3.

## 8. How the client verifies and chooses

### 8.1 Verifying the catalog (`Index::verify`, in this order)

1. Read it as JSON; refuse if it does not read;
2. take out the top-level `signature` and `signatures`; refuse if there is neither;
3. they read as the blocks of §4.1 (`signatures` is an array of them); refuse if they do not;
4. every `key` is a hex 32-byte public key, and at least one of them is a store key the client carries; refuse if not;
5. verify, with the keys carried, the bytes each one signs (§4.1, §4.2); one that verifies is enough, and if none does, refuse;
6. read the whole as a catalog; `format` MUST be `harnix-store-index@1`;
7. `expires` reads and `now < expires`; otherwise refuse;
8. `issued`, if present, reads;
9. (`Store::index`, when it remembers what it has seen, which the product always does) `sequence` is not lower than the greatest seen from this store, and is not missing once one has been seen; a greater one is remembered (§5).

If any step fails, **the whole catalog goes unused**: there is no falling back to showing what was not verified.

### 8.2 Choosing a version (`Store::resolve`)

- **By name** (`install {id, version}`): the package is in the catalog; the version is in the package; its `harnix_api` is in the range the client accepts (§10.2); it is not withdrawn or older than `min_version` (§6); only then is the artifact looked for. Each step has its own error (§9).
- **Not by name**: among the versions whose `harnix_api` is in range and that are not withdrawn, take the **greatest by semver**. A pre-release (`1.3.0-rc.1`) is treated like any other: if it is the greatest it is chosen; a store that does not want one taken as the latest should not put it in the catalog.
- **Comparing versions**: the core `x.y.z` as numbers (`1.10.0` is greater than `1.2.0`); a pre-release is less than the release; pre-release identifiers compared one by one (numbers below words); build metadata (`+…`) ignored. A part of the core that is not a number counts as 0.
- **Finding the artifact**: the client's engine fingerprint first, then `"*"`; if neither is there it fails and says which engines the store has (upgrade Harnix, or wait for the store to build this version for it).

## 9. How errors are reported

The catalog's errors are made **by the client**, not answered by the server: the store side has only HTTP status codes. The client turns each of the following into a text message and answers the caller (`packages.catalog`, `install`, `update`) with JSON-RPC `REFUSED` (-31000),
the message shown to the person as it is. When the store **cannot be reached** (not stood up, a domain that does not resolve, no network), the Store tab in Settings says "the store is coming soon"; the other errors are shown as they are.

| Case | The client's message (excerpt) | What the server does to avoid it |
|---|---|---|
| Cannot connect, timeout | `the store did not answer (<url>): …` | — |
| Not 2xx | `the store answered <status> for <url>` | Answer 200 for the catalog and packages |
| Too large | `<url> is larger than <n> MiB` | Catalog ≤ 16 MiB, package ≤ 256 MiB |
| Redirect to `http://` / too many | `the store redirected to …, and a store is read over https:// only` / `…more than 5 times` | Redirect only to `https://`, at most 5 times |
| Wrong scheme | `` `<url>` is <scheme>://, and a store is https:// (or file:// on this machine) `` | — |
| Catalog is not JSON / does not fit | `the store's index does not read: …` | — |
| No signature | `the store's catalog is not signed, and a catalog is believed only as its store signed it` | Always sign |
| Signature block does not read | `the store's catalog signature does not read: …` / `the store's catalog signatures do not read: …` | The block has only `key` and `signature`; `signatures` is an array of them |
| Key is not one the client carries | `the store's catalog is signed by a key this Harnix does not carry (<key>, …)` | Sign with a store key the client carries (§4.4) |
| Signature does not verify | `the store's catalog signature does not verify: it is not the catalog the store signed` | Sign the bytes of §4.2; do not alter the catalog in transit |
| Format is not `@1` | `` the store's index is `<format>`, and this Harnix reads `harnix-store-index@1` `` | See §10.1 |
| `expires` missing or unreadable | `` the store's catalog has no expiry it can be held to (`expires`: …) `` | Write `YYYY-MM-DDTHH:MM:SSZ` |
| Expired | `the store's catalog expired at <time>: the store has not published a fresh one, or this is an old copy of it` | Re-sign and re-publish before it expires |
| `issued` does not read | ``the store's catalog `issued`: …`` | Write `YYYY-MM-DDTHH:MM:SSZ` |
| Older than one seen | `store catalog older than one already seen: its sequence is <n>, and <m> has been seen from this store …` / `…: it has no sequence, and <m> has been seen from this store` | `sequence` only goes up; running `harnix-pack index` again continues from the previous one |
| No such package | `` the store has no package `<id>` `` | — |
| No such version | `` the store has no version <v> of `<id>` (it has …) `` | — |
| `harnix_api` out of range | `` `<id>` <v> is written for extension interface <n> and this Harnix implements <min> to <cur> `` | See §10.2 |
| Withdrawn or too old | `` `<id>` <v> is not installed from this store: the store revoked it: <why> `` / `` the store supports `<id>` from <min> on `` | — |
| No suitable version | `` the store has no version of `<id>` for extension interface <range> `` | — |
| No artifact for this engine | `` `<id>` <v> has no build for this Harnix's engine (`<fingerprint>`)… `` | Build for the client's engine, or use `"*"` |
| Bad artifact address | `` the artifact's URL `<url>`: … `` | `url` is a valid relative or absolute URL |
| sha256 mismatch | `the package downloaded from <url> is not the one the store lists: its sha256 is <actual>, and the index says <listed>` | The catalog's sha256 matches the bytes served |

Errors after the download (the package's signatures, manifest, capabilities, consent) belong to the install flow; see extension packages §9 and §21.

## 10. Versions and compatibility

### 10.1 The catalog `format`

There is only `harnix-store-index@1` today. The number goes up (`@2`) only for an incompatible change of the format (a changed signing rule, a changed meaning of a field, a removed required field); an old client that reads `@2` refuses it and says it reads `@1`.
So the moment the store publishes `@2`, old clients stop: during a transition the store SHOULD publish **both**, `index.json` (`@1`) and the new address. The new address and how a client chooses are for a later agreement; today the client reads the default address or the one the profile names.

### 10.2 The `harnix_api` range

A version's `harnix_api` is the extension interface number its manifest states. The client accepts a **range** `[HARNIX_API_MIN, HARNIX_API]` (today `3` to `3`, in `harnix_pkg::manifest`):

- only versions in the range are chosen and installed; versions outside it are still listed in the catalog, the catalog page marks them as not installable, and installing one by name answers "written for extension interface n, and this Harnix implements …";
- when no name is given, versions outside the range are skipped and "latest" is the newest inside it; a package with no version in range answers "no version … for extension interface …";
- the store SHOULD state each version's `harnix_api` truthfully and not change it to let an old client install it: at install time the client checks the `harnix_api` in the package's own manifest again;
- one catalog can list versions of old and new interfaces together, each client taking those in its own range: the store need not publish a catalog per Harnix version.

### 10.3 Adding and removing fields

- **The client ignores fields it does not know** (at any level of the catalog, the signature block excepted, §4.1), but they are **still covered by the signature** (§4.2): the store can add a field without raising `format`, and an old client verifies and uses the catalog as before, only not looking at it.
  Removing a signed field breaks the signature.
- Required fields (§3) cannot be removed. A new field MUST be optional for old clients: the client never changes a decision to let something through because it did not see it.
- The signature block and `SIGNATURES` (`harnix-ext-signatures@1`) are closed; adding a field raises the format.

## 11. Planned: what the cloud service provides and the client does not use yet

Everything in this section is **planned** (the first point of §11.4 and the first half of §11.5 are implemented, which they say, pointing back to the body): the client does not call or read it today, the code has no type for it, and the samples (`json planned`) are only guaranteed to be valid JSON.
Paths, fields and error codes are suggestions; when one is built, the implementation rules, and this document is updated to match. Authentication, rate limiting and audit logs are the cloud service's own operations and are not expanded here.

Common conventions (planned): the cloud service's write interfaces are under `https://store.harnix.app/v1/`, JSON in and JSON out; publishers authenticate with a token (`Authorization: Bearer …`; a token and a signing key are different things: the token proves who is submitting, the key proves who made the package).
Errors share this envelope; `code` is for machines and `message` for people:

```json planned
{"error": {"code": "key_unregistered", "message": "the publisher key 1a2b… is not registered for acme", "request_id": "r-8f3c"}}
```

### 11.1 Publisher submission (planned)

Corresponds to `harnix-pack publish` (not implemented). A publisher hands the store a **signed** package (the output of `harnix-pack sign`, whose `SIGNATURES` has only the publisher's signature); the store reviews it, compiles the components for each engine, countersigns, and writes it into the catalog.

`POST /v1/submissions`, `Content-Type: application/octet-stream`, the body is the `.hxext`. Answers `202` synchronously:

```json planned
{"submission": "sub_01hx", "package": "acme.notes", "version": "1.2.0", "status": "queued", "poll": "/v1/submissions/sub_01hx"}
```

What the store can check on receipt it checks and refuses synchronously (`400`/`409`/`413`/`422`): the package reads and its manifest is valid; `publisher` matches the token; the publisher's signature verifies against a key that is **registered and active** (§11.3);
`id` + `version` has not been published before (a published version number can never change; to change something, raise the version: `version_exists`); `harnix_api` is in the range the store accepts now; the size is at most 256 MiB; the package has no `.cwasm` the publisher signed itself (the store countersigns only what it compiled).

### 11.2 Review status (planned)

`GET /v1/submissions/{id}` answers where the submission is; `status` is one of:

| `status` | Meaning |
|---|---|
| `queued` | Received, waiting for review |
| `reviewing` | Under review: automatic checks (signature, capabilities, static scan) and possibly a human |
| `building` | Compiling the components for each engine |
| `published` | Countersigned and in the catalog, installable from now on; `index_expires` is that catalog's validity |
| `rejected` | Rejected; `reasons` are for the publisher; the same version number cannot be submitted again, raise the version |
| `withdrawn` | The publisher withdrew it (only possible before publication; a published one is revoked, §11.6) |

```json planned
{"submission": "sub_01hx", "status": "rejected", "package": "acme.notes", "version": "1.2.0", "reasons": [{"code": "capability_unjustified", "message": "net: api.unknown.example is not explained in the README"}], "updated": "2026-12-02T08:00:00Z"}
```

`GET /v1/packages/{id}/versions` MAY also be offered (a publisher sees their own versions and their state, revoked ones included), apart from the catalog: the catalog is for clients to read and has no state machine.

### 11.3 Registering and rotating publisher keys (planned)

Today the store has no register of publishers' keys: `harnix-pack countersign` only checks that the publisher's signature is self-consistent, and whether to trust the publisher is the store's people's job. The cloud service SHOULD have a **publisher → key** register:

- `PUT /v1/publishers/{id}/keys/{key}` registers a new key (needs the token; a high-risk action SHOULD ask for an out-of-band confirmation as well); `GET /v1/publishers/{id}/keys` lists each key's `status` (`active`, `retired`, `revoked`) and times;
- **Rotation**: register the new key first (`active`), then sign new versions with it; set the old key `retired`: **the published versions it signed stay valid**, it just can no longer sign new versions;
- **Compromise**: set the old key `revoked`; the store marks **every published version** it signed `revoked` in the next catalog (the reason says key compromise) and signs the catalog again (§6). Clients that have them installed show it in Settings;
- trusted publishers (the profile's `trusted_publishers` and the user's trust table) are recorded by **key**: after a rotation, a user who trusted only the old key does not get the "trusted" level for the new versions and has to add the new key; a package countersigned by the store is still at `store` level and is not affected.

```json planned
{"publisher": "acme", "keys": [
  {"key": "9f1c…e2", "status": "active", "added": "2026-11-01T00:00:00Z"},
  {"key": "03aa…7d", "status": "retired", "added": "2025-06-01T00:00:00Z", "retired": "2026-11-01T00:00:00Z"}
]}
```

### 11.4 Rotating and revoking the store's key (the first point implemented, the rest planned)

Today: the store key is a list built into Harnix (§4.4); a catalog can be signed by several keys, so a rotation can have a transition, but a leaked key still means a new Harnix release. The cloud service and the client still need to do this together:

- **Several signatures on a catalog** (implemented): the root's `signatures: [{key, signature}, …]`, the old and the new key each signing the same catalog, believed if one of them verifies; `signature` is still written for a client that reads only it. The format and the bytes signed are in §4.1, the steps of a rotation in §4.4, and `harnix-pack sign-index` signs with as many keys as it is given `--key` (§12);
- **Revoking a store key**: each key in the client's built-in list carries a `not_after`, and the client can be told "this key is no longer trusted from such a time" (`revoked_keys`, inside a catalog that verifies). A revocation works only for a client that has read it, so it exists alongside "a stolen key means a new Harnix release";
- **An offline root key**: what is built in is a root key kept offline, which signs only "the list of store signing keys now valid" (`keys.json`, with start and end times), and day-to-day catalog signing is done by the keys in that list. Replacing the root key itself can only be done by a new Harnix release;
- the countersignature in packages uses the same list (§4.4): remove a key from it and a package it countersigned is no longer verified at `store` level the next time it starts.

```json planned
{"format": "harnix-store-keys@1", "keys": [
  {"key": "c7a9…05", "not_before": "2026-01-01T00:00:00Z", "not_after": "2027-01-01T00:00:00Z"},
  {"key": "5d10…b4", "not_before": "2026-12-01T00:00:00Z"}
], "revoked_keys": [{"key": "aa01…9e", "since": "2026-10-01T00:00:00Z", "reason": "compromised"}], "expires": "2027-01-01T00:00:00Z"}
```

### 11.5 The catalog's freshness (rollback protection implemented, conditional requests planned)

`issued`, a monotonically increasing `sequence` and the client's rollback protection are implemented; see §3.2, §5 and §8.1. Still planned: conditional requests (`ETag` / `If-None-Match`), so a client downloads an unchanged catalog less often.

### 11.6 A revocation interface (planned)

Today a revocation is the store's people editing the catalog and running `harnix-pack sign-index` (`revoked`, `min_version`, §6). The cloud service SHOULD offer `POST /v1/packages/{id}/versions/{version}/revoke {"reason": "…"}`
and its counterpart for undoing it, and publish the newly signed catalog **within minutes**; for a bulk revocation such as a leaked key, one `POST /v1/publishers/{id}/keys/{key}/revoke` revokes every version it signed (§11.3).

### 11.7 Error codes (planned)

| `code` | HTTP | Meaning |
|---|---|---|
| `unauthorized` | 401 | No token, or an invalid one |
| `forbidden` | 403 | The token does not belong to this publisher |
| `package_invalid` | 422 | The package does not read, the manifest is invalid, or `publisher` does not match the token |
| `signature_invalid` | 422 | The publisher's signature does not verify, or does not cover what it should |
| `key_unregistered` | 422 | The signing key is not in this publisher's register |
| `key_revoked` | 422 | The signing key has been revoked |
| `version_exists` | 409 | This `id` + `version` was submitted before; a version number cannot be reused |
| `harnix_api_unsupported` | 422 | `harnix_api` is not in the range the store accepts now |
| `too_large` | 413 | Over 256 MiB |
| `rate_limited` | 429 | Too often; `Retry-After` says how long to wait |
| `review_rejected` | 200 (inside the submission's status) | Review did not pass; the reasons are in `reasons` |

## 12. How a store runs today (implemented)

The store publishes with `harnix-pack` (extension packages §10) today; there is no server program:

1. The publisher runs `harnix-pack sign` and hands the package to the store (out of band);
2. the store runs `harnix-pack countersign <package> --key <store key> [--artifact <x.cwasm>]…`: it checks the publisher's signature, adds the components it built for each engine, and countersigns;
3. the countersigned `.hxext` goes into the store directory's `packages/`; `harnix-pack index <store directory> --key <store key> [--name <name>] [--days <days>] [--sequence <n>]` writes and signs `index.json`
   (each package gets one artifact per engine it has a component for, with relative addresses; it expires after 14 days by default; `issued` is now, and `sequence` is one more than the existing `index.json`'s, or 1 without one);
4. to revoke a version or raise `min_version`: edit `index.json` directly, then `harnix-pack sign-index <index.json> --key <store key> [--days <days> | --expires <time>] [--sequence <n>]` to sign again (`sequence` goes up by one by default);
   during a key rotation give `--key` twice, the old key first (§4.4);
5. even without a change, repeat step 4 before it expires (§5);
6. put the catalog and `packages/` under `https://store.harnix.app/`.

The format of a package's `SIGNATURES` (signed by the publisher, countersigned by the store) is in extension packages §8; its shape is below, the values in the sample are placeholders and only the structure is checked:

```json signatures-file
{
  "format": "harnix-ext-signatures@1",
  "files": {
    "harnix-ext.toml": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
    "ui/card.js": "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
    "wasm/tools.wasm": "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee",
    "wasm/tools.wasmtime-50.0.3+aarch64-apple-darwin+bcbed0091835.cwasm": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"
  },
  "publisher": {
    "id": "acme",
    "key": "1111111111111111111111111111111111111111111111111111111111111111",
    "files": [
      "harnix-ext.toml",
      "ui/card.js",
      "wasm/tools.wasm"
    ],
    "signature": "00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"
  },
  "store": {
    "key": "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c",
    "signature": "00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"
  }
}
```
