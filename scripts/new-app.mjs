#!/usr/bin/env node
// A new application from `templates/app`.
//
//   node harnix/scripts/new-app.mjs <name> <dir> [--link-harnix] [--offline-lock]
//
// Copies the template into <dir> (new, or empty), renames `myapp` to <name> everywhere it appears
// (the crate, the profile, the build script, the README), sets the profile's `[brand]`, and writes
// the dependency block with `sync-app-deps.mjs`. When `harnix/` is there it also runs
// `check-pins.mjs`; when it is not, it prints the commands that add it.
//
//   --link-harnix   put a symlink to this checkout at <dir>/harnix instead of a submodule (the
//                   template test builds that way: no network, no git); check-pins is skipped, as a
//                   link is not a pinned submodule
//   --offline-lock  start from this checkout's Cargo.lock, so a build needs nothing the registry
//                   cache does not already have

import { execFileSync } from "node:child_process";
import { copyFileSync, cpSync, existsSync, readdirSync, readFileSync, renameSync, symlinkSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const harnixRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const USAGE = "usage: node scripts/new-app.mjs <name> <dir> [--link-harnix] [--offline-lock]";

const HELP = `${USAGE}

  <name>  the application's name: an ASCII letter, then letters, digits, '-' or '_'.
          The crate and binary are its lower case; [brand] name is <name> as written,
          product_id its lower case with '-' kept.
  <dir>   where the application goes; must not exist or be empty.

Copies templates/app, renames myapp to <name>, sets [brand], writes the dependency block
(sync-app-deps.mjs) and, when <dir>/harnix is a checkout, runs check-pins.mjs. Without harnix/ it
prints how to add the submodule.`;

/** Every file under a directory, as paths relative to it. */
function filesUnder(dir, base = dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? filesUnder(join(dir, e.name), base) : [join(dir, e.name).slice(base.length + 1)]));
}

/** The template's files with `myapp` / `MyApp` renamed: the crate and the profile's file name follow `crate`. */
export function newApp(name, dir, { linkHarnix = false, offlineLock = false } = {}) {
  if (!/^[A-Za-z][A-Za-z0-9_-]*$/.test(name)) throw new Error(`name "${name}" is not an ASCII letter followed by letters, digits, '-' or '_'`);
  if (existsSync(dir) && readdirSync(dir).length) throw new Error(`${dir} is not empty`);
  const crate = name.toLowerCase();
  cpSync(join(harnixRoot, "templates", "app"), dir, { recursive: true });
  renameSync(join(dir, "profiles", "myapp.toml"), join(dir, "profiles", `${crate}.toml`));
  for (const file of filesUnder(dir)) {
    const path = join(dir, file);
    const text = readFileSync(path, "utf8");
    // `MyApp` is the brand name, `myapp` the crate, binary, product id and state directory.
    const next = text.replaceAll("MyApp", name).replaceAll("myapp", crate);
    if (next !== text) writeFileSync(path, next);
  }
  if (linkHarnix) symlinkSync(harnixRoot, join(dir, "harnix"));
  if (offlineLock) copyFileSync(join(harnixRoot, "Cargo.lock"), join(dir, "Cargo.lock"));
  const out = [];
  const node = (script, ...args) => execFileSync("node", [join(harnixRoot, "scripts", script), dir, ...args], { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] }).trim();
  out.push(node("sync-app-deps.mjs"), node("sync-app-deps.mjs", "--check"));
  if (!linkHarnix && existsSync(join(dir, "harnix", ".git"))) out.push(node("check-pins.mjs"));
  else if (!linkHarnix) {
    out.push(
      `next: cd ${dir} && git init`,
      "      git submodule add https://github.com/harnixai/Harnix.git harnix",
      "      git submodule update --init --recursive        # Harnix brings the engine as harnix/agix",
      "      node harnix/scripts/check-pins.mjs .",
      `      scripts/build.sh && ./target/release/${crate} --profile profiles/${crate}.toml`,
    );
  }
  return out;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  if (args.includes("--help") || args.includes("-h")) {
    console.log(HELP);
  } else {
    const flags = args.filter((a) => a.startsWith("--"));
    const [name, dir] = args.filter((a) => !a.startsWith("--"));
    const known = new Set(["--link-harnix", "--offline-lock"]);
    const unknown = flags.find((f) => !known.has(f));
    if (!name || !dir || unknown) {
      console.error(unknown ? `new-app: unknown option ${unknown}\n${USAGE}` : USAGE);
      process.exit(2);
    }
    try {
      for (const line of newApp(name, resolve(dir), { linkHarnix: flags.includes("--link-harnix"), offlineLock: flags.includes("--offline-lock") })) console.log(line);
    } catch (e) {
      console.error(`new-app: ${e.message}`);
      process.exit(1);
    }
  }
}
