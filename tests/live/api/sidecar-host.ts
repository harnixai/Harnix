import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { connect, ROOT, scratchDir, topology } from "@harnix/testkit";
import { appsTools, installFile, readZip, writeZip, SHOWCASE_ID as id, startApps, variant } from "./packages-host";
import { MOCK_PUBLISHER, STORE_FIXTURE, sha256 as fileDigest } from "./packages-store";

const platform = process.arch === "arm64" ? "aarch64-apple-darwin" : "x86_64-apple-darwin";

// The ZIP and the native executable have separate signatures. Compile once per worker.
let binary: Buffer | undefined;
function executable(dir: string) {
  if (binary) return binary;
  // Non-Mac workers exercise disclosure and Flow, never execution.
  if (process.platform !== "darwin") return Buffer.from("unsupported target");
  const path = join(dir, "helper");
  execFileSync("clang", ["-Wall", "-Werror", join(ROOT, "tests/live/fixtures/sidecar.c"), "-o", path]);
  execFileSync("codesign", ["--force", "--sign", "-", path]);
  execFileSync("codesign", ["--verify", "--strict", path]);
  const unsigned = join(dir, "unsigned");
  copyFileSync(path, unsigned);
  execFileSync("codesign", ["--remove-signature", unsigned]);
  const check = spawnSync("codesign", ["--verify", "--strict", unsigned]);
  if (check.error || check.status !== 1) throw new Error("The unsigned control must fail code signature verification");
  return binary = readFileSync(path);
}

export function app(dir: string, bad = false) {
  const fixture = executable(dir);
  const sha256 = createHash("sha256").update(fixture).digest("hex");
  return variant(join(dir, bad ? "bad.hxp" : "app.hxp"), (entries) => {
    const manifest = entries.get("harnix-ext.toml")!.toString("utf8");
    const file = `sidecars/demo/${platform}/demo`;
    entries.set(`sidecars/report/${platform}/demo`, fixture);
    entries.set(file, bad ? Buffer.from("changed") : fixture);
    entries.set("harnix-ext.toml", Buffer.from(manifest.replace("calls = [", 'calls = ["packages.inbox.upsert", "packages.inbox.resolve", "packages.sidecar", "flow.start", "flow.list", "flow.get", "flow.cancel", ') + `
[[method]]
name = "review.update"
[[method]]
name = "checks.spec"
subject = "flow_gate"
[[method]]
name = "checks.worker"
subject = "flow_gate"
flow_sidecar = "demo"
[[method]]
name = "checks.last"
[[method]]
name = "steps.build"
subject = "flow_step"
[[method]]
name = "workflow.call"
description = "Exercise Flow"
[[method]]
name = "native.call"
description = "Exercise sidecar"
[[method]]
name = "native.event"
description = "Last private event"
[[method]]
name = "native.watch"
description = "Subscribe one space to project changes"
[[method]]
name = "native.unwatch"
description = "Remove one space subscription"
[[method]]
name = "native.events"
description = "Read a space inbox"
[[sidecar]]
id = "demo"
mode = "persistent"
project = "read-write"
[[sidecar.target]]
platform = "${platform}"
path = "${file}"
sha256 = "${sha256}"
[[sidecar]]
id = "report"
mode = "oneshot"
project = "read"
[[sidecar.target]]
platform = "${platform}"
path = "sidecars/report/${platform}/demo"
sha256 = "${sha256}"
`));
  });
}


// Recompute the declared digest too. Only the package signature can detect this replacement.
export function tamper(dir: string, file: string) {
  const signed = join(dir, "original.hxp");
  execFileSync(appsTools().pack, ["sign", file, "--key", join(STORE_FIXTURE, "mock-publisher.key"), "-o", signed]);
  const entries = readZip(signed);
  const replacement = Buffer.from("not a signed program");
  const manifest = entries.get("harnix-ext.toml")!.toString("utf8");
  entries.set(`sidecars/demo/${platform}/demo`, replacement);
  entries.set("harnix-ext.toml", Buffer.from(manifest.replace(createHash("sha256").update(executable(dir)).digest("hex"),
    createHash("sha256").update(replacement).digest("hex"))));
  const path = join(dir, "tampered.hxp");
  writeZip(path, entries);
  return path;
}

export async function withSidecar(
  preinstall: boolean,
  unrestricted: boolean,
  run: (fixture: {
    backend: Awaited<ReturnType<typeof startApps>>;
    api: Awaited<ReturnType<typeof connect>>;
    project: string;
    sha256: string;
  }) => Promise<void>,
) {
  const root = scratchDir("hx-native-");
  try {
    const project = join(root, "project");
    mkdirSync(project);
    writeFileSync(join(project, "scope.txt"), "inside");
    writeFileSync(join(root, "outside.txt"), "sibling");
    const file = app(root);
    const sha256 = createHash("sha256").update(executable(root)).digest("hex");
    const signed = join(root, "signed.hxp");
    let profile = unrestricted ? 'sandbox = "off"\nallow_unrestricted_sidecars = true\n' : "";
    if (preinstall) {
      execFileSync(appsTools().pack, ["sign", file, "--key", join(STORE_FIXTURE, "mock-publisher.key"), "-o", signed]);
      profile += `[ext.packages.trusted_publishers]
    example = ["${MOCK_PUBLISHER}"]
    [ext.packages.preinstall]
    "${signed}" = "${fileDigest(signed)}"
    `;
    }
    const backend = await startApps({ profile, dev: !preinstall });
    try {
      const api = await connect(backend, { topology: topology() });
      try {
        if (!preinstall) await installFile(api, { path: file });
        await run({ backend, api, project, sha256 });
      } finally {
        api.close();
      }
    } finally {
      await backend.dispose();
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}
