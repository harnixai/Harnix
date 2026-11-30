#!/usr/bin/env node
// The third-party license list that goes into a release: `THIRD_PARTY_NOTICES`.
//
//   node scripts/third-party-notices.mjs [out-file]      (default: THIRD_PARTY_NOTICES in the cwd)
//
// Rust: what the shipped programs link (`harnix-cli`, and `harnix-pkg` with its `dev` features, which
// is `harnix-pack`) — normal and build dependencies, read with `cargo tree` and given their license
// and repository by `cargo metadata`; the workspace's own crates and Agix's are not listed (they are
// Apache-2.0, and NOTICE reproduces Agix's). npm: the production dependencies the interface bundles
// in, from `pnpm licenses list --prod`. Needs `cargo` and `pnpm`, a populated `node_modules`, and
// no network. It fails rather than write a list with a package whose license is not stated.

import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const out = resolve(process.argv[2] ?? "THIRD_PARTY_NOTICES");
const run = (cmd, args) =>
  execFileSync(cmd, args, { cwd: root, encoding: "utf8", maxBuffer: 256 << 20, stdio: ["ignore", "pipe", "inherit"] });

// ── Rust ─────────────────────────────────────────────────────────────────────
const meta = JSON.parse(run("cargo", ["metadata", "--format-version", "1", "--locked", "--all-features"]));
const byId = new Map(meta.packages.map((p) => [`${p.name} ${p.version}`, p]));
const rust = new Map();
for (const args of [
  ["-p", "harnix-cli"],
  ["-p", "harnix-pkg", "--features", "dev"],
]) {
  const tree = run("cargo", ["tree", ...args, "-e", "normal,build", "--prefix", "none", "--locked", "--format", "{p}"]);
  for (const line of tree.split("\n")) {
    // `name vX.Y.Z`, with `(/path)` for a path crate and `(*)` for one shown before.
    const m = /^(\S+) v(\S+)(.*)$/.exec(line.trim());
    if (!m || m[3].includes("(/")) continue;
    const pkg = byId.get(`${m[1]} ${m[2]}`);
    if (!pkg) throw new Error(`cargo tree names ${m[1]} ${m[2]}, which cargo metadata does not know`);
    if (pkg.source) rust.set(`${pkg.name}@${pkg.version}`, pkg);
  }
}

// ── npm ──────────────────────────────────────────────────────────────────────
const npm = new Map();
const licenses = JSON.parse(run("pnpm", ["licenses", "list", "--prod", "--json"]));
for (const [license, pkgs] of Object.entries(licenses)) {
  for (const p of pkgs) for (const v of p.versions) npm.set(`${p.name}@${v}`, { name: p.name, version: v, license, homepage: p.homepage ?? "" });
}

// ── write ────────────────────────────────────────────────────────────────────
const unknown = [...rust.values()].filter((p) => !p.license).map((p) => `${p.name}@${p.version}`);
for (const [k, p] of npm) if (!p.license || /unknown/i.test(p.license)) unknown.push(k);
if (unknown.length) throw new Error(`no license stated for: ${unknown.join(", ")}`);

const lines = [
  "Harnix — third-party components",
  "",
  "Harnix is licensed under the Apache License 2.0 (LICENSE); the Agix engine it embeds is too (NOTICE).",
  "It links or bundles the components below, each under the license named beside it (an SPDX",
  "expression: `A OR B` is the recipient's choice of either). The full text of each license is in the",
  "component's own source package.",
  "",
  `Rust crates (${rust.size})`,
  "-".repeat(40),
];
for (const p of [...rust.values()].sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version))) {
  lines.push(`${p.name} ${p.version} — ${p.license}${p.repository ? ` — ${p.repository}` : ""}`);
}
lines.push("", `npm packages bundled into the interface (${npm.size})`, "-".repeat(40));
for (const p of [...npm.values()].sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version))) {
  lines.push(`${p.name} ${p.version} — ${p.license}${p.homepage ? ` — ${p.homepage}` : ""}`);
}
writeFileSync(out, lines.join("\n") + "\n");
console.log(`${out}: ${rust.size} crates, ${npm.size} npm packages`);
