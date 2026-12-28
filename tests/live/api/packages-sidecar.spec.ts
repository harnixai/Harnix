import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { connect, expect, scratchDir, test, topology } from "@harnix/testkit";
import { appsTools, installFile, installFileRefused, SHOWCASE_ID as id, startApps, variant } from "./packages-host";

import { MOCK_PUBLISHER, STORE_FIXTURE, sha256 as fileDigest } from "./packages-store";

const tags = { tag: ["@feature:packages", "@layer:api"] };
const platform = process.arch === "arm64" ? "aarch64-apple-darwin" : "x86_64-apple-darwin";
const fixture = Buffer.from(String.raw`#!/usr/bin/awk -f
{
 if ($0 ~ /"method":"probe"/) {
   inside = (getline content < "scope.txt")
   outside = (getline sibling < "../outside.txt")
   if (inside != 1 || content != "inside") exit 3
   if (!match($0, /"id":"[a-f0-9-]+"/)) exit 2
   print "{\"jsonrpc\":\"2.0\"," substr($0,RSTART,RLENGTH) ",\"result\":" (outside == 1 ? "true" : "false") "}"
   fflush()
   next
 }
 if (!match($0, /"id":"[a-f0-9-]+"/)) exit 2
 print "{\"jsonrpc\":\"2.0\",\"method\":\"tick\",\"params\":{\"n\":1}}"
 print "{\"jsonrpc\":\"2.0\"," substr($0,RSTART,RLENGTH) ",\"result\":42}"
 fflush()
}
`);
const sha256 = createHash("sha256").update(fixture).digest("hex");
function app(dir: string, bad = false) {
  return variant(join(dir, bad ? "bad.hxp" : "app.hxp"), (entries) => {
    const manifest = entries.get("harnix-ext.toml")!.toString("utf8");
    const file = `sidecars/demo/${platform}/demo`;
    entries.set(`sidecars/report/${platform}/demo`, fixture);
    entries.set(file, bad ? Buffer.from("changed") : fixture);
    entries.set("harnix-ext.toml", Buffer.from(manifest.replace("calls = [", 'calls = ["packages.sidecar", "flow.start", "flow.list", "flow.get", "flow.cancel", ') + `
[[method]]
name = "workflow.call"
description = "Exercise Flow"
[[method]]
name = "native.call"
description = "Exercise sidecar"
[[method]]
name = "native.event"
description = "Last private event"
[[sidecar]]
id = "demo"
mode = "persistent"
project = "read"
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

test("WASM can operate its own Flow runs, with native execution separately gated", tags, async () => {
  const project = scratchDir("hx-flow-");
  const backend = await startApps({ profile: 'sandbox = "off"\n' });
  const api = await connect(backend, { topology: topology() });
  try {
    expect((await installFileRefused(api, { path: app(project, true) }))?.message).toContain("sidecar digest");
    await installFile(api, { path: app(project) });
    expect(await api.call(`${id}.native.call`, { input: { action: "list" } })).toEqual([]);
    await api.refused(`${id}.native.call`, { input: { action: "open", grant: "fake" } });
    await api.refused("packages.sidecarGrant", { id, action: "authorize", project, program: "demo", sha256, unrestricted: true });
    const flow = (target: string, input: object) => api.call(`${id}.workflow.call`, { target, input });
    await api.call("flow.save", { yaml: "name: app-step\nstations:\n  - id: check\n    exit: [{kind: confirm}]\n" });
    const params = { flow: "app-step", subject: "repo" };
    const other = await api.call("flow.start", params);
    const { run } = await flow("flow.start", params);
    expect((await flow("flow.list", {})).map((r: any) => r.id)).toEqual([run]);
    expect((await flow("flow.get", { run })).record.id).toBe(run);
    for (const target of ["flow.get", "flow.cancel"]) await api.refused(`${id}.workflow.call`, { target, input: { run: other.run } });
    await api.refused(`${id}.workflow.call`, { target: "flow.confirm", input: { run, station: "check" } });
    await flow("flow.cancel", { run, reason: "done" });
    await api.call("flow.cancel", { run: other.run, reason: "done" });
  } finally {
    api.close();
    await backend.dispose();
    rmSync(project, { recursive: true, force: true });
  }
});

for (const preinstall of [false, true]) {
  for (const unrestricted of [true, false]) {
    test(`private native callbacks, unsubscribe and revocation (unrestricted=${unrestricted}, preinstall=${preinstall})`, tags, async () => {
      test.skip(process.platform !== "darwin", "macOS native target");
      const root = scratchDir("hx-native-");
      const project = join(root, "project");
      mkdirSync(project);
      writeFileSync(join(project, "scope.txt"), "inside");
      writeFileSync(join(root, "outside.txt"), "sibling");
      const file = app(root);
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
      const api = await connect(backend, { topology: topology() });
      try {
        if (!preinstall) await installFile(api, { path: file });
        expect((await api.call("packages.list")).packages[0]).toMatchObject({ id, enabled: true, source: preinstall ? "preinstall" : "file" });
        const auth = { id, action: "authorize", project, program: "demo", sha256, unrestricted };
        await api.refused("packages.sidecarGrant", { ...auth, sha256: "0".repeat(64) });
        const { grant } = await api.call("packages.sidecarGrant", auth);
        const native = (action: string, args = {}) => api.call(`${id}.native.call`, { input: { action, grant, ...args } });
        const { handle } = await native("open");
        expect(await native("invoke", { handle, method: "probe" })).toEqual({ state: "done", result: unrestricted });
        const { subscription } = await native("subscribe", { handle, event: "tick" });
        const { request } = await native("request", { handle, method: "work" });
        await expect.poll(() => native("status", { handle, request })).toMatchObject({ state: "done", result: 42 });
        await expect.poll(() => api.call(`${id}.native.event`)).toMatchObject({ handle, grant, subscription, event: "tick", seq: 1, params: { n: 1 } });
        expect(await native("unsubscribe", { handle, subscription })).toEqual({ removed: true });
        expect(await native("invoke", { handle, method: "work" })).toMatchObject({ result: 42 });
        expect(await native("status", { handle })).toMatchObject({ seq: 1 });
        await api.call("packages.sidecarGrant", { id, action: "revoke", grant });
        expect(await native("list")).toEqual([]);
        const report = await api.call("packages.sidecarGrant", { ...auth, program: "report" });
        expect(await native("run", { grant: report.grant, method: "report" })).toEqual({ state: "done", result: 42 });
        await api.refused(`${id}.native.call`, { input: { action: "status", grant, handle } });
        await api.call("packages.disable", { id });
        expect((await api.call("packages.sidecarGrant", { id, action: "list" })).grants).toEqual([]);
      } finally {
        api.close();
        await backend.dispose();
        rmSync(root, { recursive: true, force: true });
      }
    });
  }
}
