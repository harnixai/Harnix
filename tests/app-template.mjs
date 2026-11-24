// `templates/app` builds, offline, as a fresh application would.
//
// `scripts/new-app.mjs` makes the application in a scratch directory, with
// `harnix/` a link to this checkout (which brings the engine as
// `harnix/agix`) and Harnix's lock file as its start; the application is built with
// `--offline`: a layout that needed the network to resolve the engine (a git
// dependency, even one patched to a path) fails here rather than in
// someone's CI. Then the binary is asked its versions, and the lock file is
// compared with Harnix's.

import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const scratch = mkdtempSync(join(tmpdir(), "harnix-app-"));
const app = join(scratch, "myapp");
const run = (cmd, args, cwd = app) =>
  execFileSync(cmd, args, { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });

try {
  // `--offline-lock`: start from Harnix's lock, as an application that just added the
  // submodules would after its first `cargo generate-lockfile` — and so the build needs
  // nothing the registry cache does not already have.
  console.log(run("node", [join(root, "scripts", "new-app.mjs"), "myapp", app, "--link-harnix", "--offline-lock"], root).trim());
  execFileSync("cargo", ["build", "--offline", "-p", "myapp"], {
    cwd: app,
    stdio: "inherit",
    env: { ...process.env, CARGO_TARGET_DIR: process.env.HARNIX_TEMPLATE_TARGET ?? join(app, "target") },
  });
  const target = process.env.HARNIX_TEMPLATE_TARGET ?? join(app, "target");
  const versions = run(join(target, "debug", "myapp"), ["--version"]);
  for (const line of ["myapp 0.1.0\n", "harnix ", "agix ", "extension API ", "contribution API ", "protocol "]) {
    if (!versions.includes(line)) throw new Error(`--version does not say "${line}":\n${versions}`);
  }
  console.log("ok — the application builds offline and says every version:");
  console.log(versions.replace(/^/gm, "    "));
  console.log(run("node", [join(root, "scripts", "check-lock.mjs"), app]).trim());
  console.log("\nAPP TEMPLATE PASSED");
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
