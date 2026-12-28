import { expect, test } from "@harnix/testkit";
import { SHOWCASE_ID as id } from "./packages-host";
import { withSidecar } from "./sidecar-host";

const tags = { tag: ["@feature:packages", "@layer:api", "@native-consent"] };
test("signed WASM steps and checks bind results to the owner, revision and execution", tags, async () => {
  await withSidecar(true, true, async ({ api }) => {
    const flow = (target: string, input: object) => api.call(`${id}.workflow.call`, { target, input });
    await api.refused("packages.flow", { app: id, role: "flow_gate", method: "checks.spec" });
    await api.refused(`${id}.checks.spec`, {});
    await api.call("flow.part.save", { kind: "gate", name: "spec", text: `name: spec
kind: wasm
function: wasm:${id}/checks.spec` });
    await api.call("flow.save", { yaml: `name: spec
inputs: {revision: {schema: {type: integer}}}
stations:
  - id: check
    exit: [{kind: gate, gate: spec}]
  - id: review
    rework_to: [check]
    exit: [{kind: confirm, when: {gate: spec, fact: slices, equals: 1}}]` });
    await api.refused("flow.part.save", { kind: "gate", name: "bad", text: "name: bad\nkind: wasm\nfunction: ownerless" });
    const params = { flow: "spec", subject: "SR", inputs: { revision: 1 } };
    const check = async (run: string) => (await api.call("flow.get", { run })).record.stations.check.checks?.find((c: any) => c.kind === "gate");
    const { run } = await flow("flow.start", params);
    await expect.poll(() => check(run)).toMatchObject({ status: "pass", facts: { slices: 1 }, evidence: [{ path: "spec.json" }],
      metrics: { harnix_wasm: { digest: expect.stringMatching(/^[a-f0-9]{64}$/) } } });
    const first = await check(run);
    await api.call("flow.rework", { run, to: "check", reason: "new specification" });
    await expect.poll(() => check(run)).toMatchObject({ status: "error", round: first.round + 1, detail: "stale WASM reply" });
    for (const [name, target, why] of [
      ["foreign", "another.app/checks.spec", "owner"],
      ["wrong-role", id + "/steps.build", "undeclared"],
      ["unknown", id + "/missing", "undeclared"],
    ]) {
      await api.call("flow.part.save", { kind: "gate", name, text: "name: " + name + "\nkind: wasm\nfunction: wasm:" + target });
      await api.call("flow.save", { yaml: "name: " + name + "\nstations: [{id: check, exit: [{kind: gate, gate: " + name + "}]}]" });
      const next = await flow("flow.start", { flow: name, subject: "SR" });
      await expect.poll(() => check(next.run)).toMatchObject({ status: "error", detail: expect.stringContaining(why) });
    }
    const other = await api.call("flow.start", params);
    await expect.poll(() => check(other.run)).toMatchObject({ status: "error", detail: expect.stringContaining("owner") });
    for (const subject of ["replay", "invalid", "missing"]) {
      const next = await flow("flow.start", { ...params, subject, inputs: { revision: 2 } });
      await expect.poll(() => check(next.run)).toMatchObject({ status: subject === "invalid" ? "fail" : "error" });
    }
    const job = await flow("flow.start", { ...params, subject: "wait" });
    await expect.poll(() => api.call(`${id}.checks.last`)).toMatchObject({ phase: "poll", context: { run: job.run } });
    await flow("flow.cancel", { run: job.run, reason: "cancel job" });
    await expect.poll(() => api.call(`${id}.checks.last`)).toMatchObject({ phase: "cancel", context: { run: job.run } });
    await api.call("flow.save", { yaml: `name: build-spec
inputs: {revision: {schema: {type: integer}}}
stations:
  - id: build
    executor: {kind: program, step: "wasm:${id}/steps.build"}
    output: {type: object, required: [revision], properties: {revision: {const: 1}}}
    exit: [{kind: output}, {kind: confirm, when: {step: build, path: revision, equals: 2}}]` });
    const step = await flow("flow.start", { ...params, flow: "build-spec" });
    await expect.poll(async () => (await flow("flow.get", { run: step.run })).record).toMatchObject({ status: "finished", stations: { build: { tasks: [{ output: { revision: 1 } }] } } });
  });
});

test("a WASM check requires the Worker grant on the run project through completion", tags, async () => {
  test.skip(process.platform !== "darwin", "macOS native target");
  await withSidecar(true, true, async ({ api, project, sha256 }) => {
    await api.call("harnix-app.workspaces.create", { path: project, title: "Worker checks" });
    await api.call("harnix-app.projects.trust", { project_root: project, trusted: true });
    await api.call("flow.part.save", { kind: "gate", name: "worker", text: `name: worker
kind: wasm
function: wasm:${id}/checks.worker` });
    await api.call("flow.save", { yaml: "name: worker\nstations: [{id: check, exit: [{kind: gate, gate: worker}]}]" });
    const start = (subject: string) => api.call(`${id}.workflow.call`, { target: "flow.start", input: { flow: "worker", project_root: project, subject } });
    const check = async (run: string) => (await api.call("flow.get", { run })).record.stations.check.checks?.find((c: any) => c.kind === "gate");
    const denied = await start("denied");
    await expect.poll(() => check(denied.run)).toMatchObject({ status: "error" });
    const { grant } = await api.call("packages.sidecarGrant", { id, action: "authorize", project, program: "demo", sha256, unrestricted: true });
    const ok = await start("ok");
    await expect.poll(() => check(ok.run)).toMatchObject({ status: "pass", facts: { slices: 42 } });
    const untrusted = await start("wait");
    await expect.poll(() => api.call(id + ".checks.last")).toMatchObject({ phase: "poll", context: { run: untrusted.run } });
    await api.call("harnix-app.projects.trust", { project_root: project, trusted: false });
    await expect.poll(() => check(untrusted.run)).toMatchObject({ status: "error" });
    await api.call("harnix-app.projects.trust", { project_root: project, trusted: true });
    const pending = await start("wait");
    await expect.poll(() => api.call(`${id}.checks.last`)).toMatchObject({ phase: "poll", context: { run: pending.run } });
    await api.call("packages.sidecarGrant", { id, action: "revoke", grant });
    await expect.poll(() => check(pending.run)).toMatchObject({ status: "error" });
  });
});
