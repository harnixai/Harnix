/**
 * The parts of a flow pack besides flows (xops-04), in `harnix-testapp`: rules, policies and
 * their permissions, gates, hooks.
 *
 * `demo-asked`: one station in the run's main session, under the policy `ask-todo` (a person is
 * asked before `TodoWrite`) and the rule `review-rules`; its exit is the tool gate `open-high`,
 * and the next station's the command gate `self-test`. The main session replays `flow-asked`:
 * `TodoWrite`, then `flow_submit {edited: true}`.
 *
 * Hooks: a webhook put in the pack is told a run's events, filtered by event and by flow, while
 * no flow names it.
 */

import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { createServer, type IncomingHttpHeaders, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { type Backend, SCRATCH_ROOT, type TestClient, connect, expect, sleep, test } from "@harnix/testkit";

import { startTestApp } from "./testapp";

const TAGS = { tag: ["@feature:flow", "@layer:api"] };

type View = { record: any; unmet: Record<string, any[]> };

let backend: Backend;
let api: TestClient;

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  backend = await startTestApp();
});
test.afterAll(async () => { await backend?.dispose(); });
test.beforeEach(async () => {
  api = await connect(backend);
});
test.afterEach(() => api?.close());

async function until(run: string, ok: (v: View) => boolean, describe: string): Promise<View> {
  const sub = await api.call("harnix.topics.subscribe", { topic: "flow.run", params: { run } });
  if (sub.value && ok(sub.value)) return sub.value;
  const frame = await api.waitFor(
    (f) => f.method === "harnix.topic" && f.params.topic === "flow.run" && f.params.params?.run === run && ok(f.params.value),
    { timeout: 60_000, describe: `${run}: ${describe}` },
  );
  return frame.params.value;
}

const station = (v: View, id: string) => v.record.stations[id];

test("a call a policy asks about waits for a person, the run waits for approval, then the gates judge", TAGS, async () => {
  const { run } = await api.call("flow.start", { flow: "demo-asked", subject: "repo" });
  const held = await until(run, (v) => !!station(v, "edit")?.tasks?.[0]?.asking, "the TodoWrite call is held");
  expect(held.record.stations.edit.tasks[0].asking).toMatchObject({
    tool: "TodoWrite",
    reason: "the todo list is a person's call here",
    since: expect.any(Number),
  });
  // The policy and gates were pinned with the run.
  expect(Object.keys(held.record.parts.policies)).toEqual(["ask-todo"]);
  expect(Object.keys(held.record.parts.gates).sort()).toEqual(["open-high", "self-test"]);
  const summary = (await api.call("flow.list", { flow: "demo-asked" })).find((s: any) => s.id === run);
  expect(summary.phase).toMatchObject({ state: "waiting", reason: "approval", stations: ["edit"] });

  // The person answers in the main session.
  const session = held.record.session_keys["@main"].id as string;
  const [instance, session_id] = session.split("/");
  const attached = await api.call("harnix.session.attach", { session_id });
  const ask = attached.pending_prompts.find((p: any) => p.tool_name === "TodoWrite");
  expect(ask, JSON.stringify(attached.pending_prompts)).toBeTruthy();
  await api.call("harnix.session.respond", { session_id, prompt_id: ask.prompt_id, decision: { type: "permit" } });

  const done = await until(run, (v) => v.record.status === "finished", "the run finishes");
  expect(station(done, "edit").tasks[0].asking).toBeUndefined();
  expect(station(done, "edit").tasks[0].output).toEqual({ edited: true });
  // The tool gate passed on the spot; the command gate ran in the run's workspace.
  const gate = (id: string) => station(done, id).checks.find((c: any) => c.kind === "gate");
  expect(gate("edit")).toMatchObject({ status: "pass", label: "gate open-high" });
  expect(gate("test")).toMatchObject({ status: "pass" });
  expect(gate("test").detail).toContain("self-test passed");
  // The call went through: its result is no error. The rule was in the task's message.
  const { messages } = await api.call("engine.session.history", { instance, session_id });
  const text = JSON.stringify(messages);
  expect(text).toContain("### Review rules (`review-rules`)");
  const result = messages
    .flatMap((m: any) => (Array.isArray(m.content) ? m.content : []))
    .find((b: any) => b.type === "tool_result" && String(b.tool_use_id).includes("TodoWrite"));
  expect(result?.is_error ?? false, JSON.stringify(result)).toBe(false);
  const history = await api.call("flow.history", { run });
  expect(history.map((h: any) => h.op)).toContain("finish");
});

test("the parts are read and saved by kind; a part a flow needs cannot go without the flow saying so", TAGS, async () => {
  const gates = await api.call("flow.parts", { kind: "gate" });
  expect(gates.map((g: any) => g.name)).toEqual(["lint", "open-high", "self-test", "task-check"]);
  expect(gates.find((g: any) => g.name === "open-high")).toMatchObject({ title: "No open high findings", origin: "builtin" });
  expect(gates.find((g: any) => g.name === "open-high").flows.sort()).toEqual(["demo-asked", "demo-review"]);
  const policy = await api.call("flow.part", { kind: "policy", name: "ask-todo" });
  expect(policy).toMatchObject({ kind: "policy", origin: "builtin", problems: [], flows: ["demo-asked"] });
  expect(policy.parsed.permissions[0]).toMatchObject({ effect: "ask", tools: ["TodoWrite"] });
  const rule = await api.call("flow.part", { kind: "rule", name: "review-rules" });
  expect(rule.title).toBe("Review rules");

  // A part with problems is not saved.
  const bad = await api.refused("flow.part.save", { kind: "gate", name: "broken", text: "name: broken\nkind: command\n" });
  expect(bad?.message).toContain("needs its command");
  const host = await api.refused("flow.part.save", { kind: "gate", name: "nobody", text: "name: nobody\nkind: host\n" });
  expect(host?.message).toContain("no check named nobody");
  // A flow on a part of its own: the part goes, the flow is said to be broken.
  await api.call("flow.part.save", { kind: "rule", name: "mine", text: "# Mine\n\nKeep it short." });
  await api.call("flow.save", { yaml: "name: ruled\nrules: [mine]\nstations: [{id: a, exit: [{kind: confirm}]}]" });
  const gone = await api.call("flow.part.delete", { kind: "rule", name: "mine" });
  expect(gone.broken).toEqual([{ flow: "ruled", problems: ["rule mine is not in the packs"] }]);
  expect((await api.call("flow.defs")).find((d: any) => d.name === "ruled").valid).toBe(false);
  await api.call("flow.delete", { name: "ruled" });
});

test("a command gate runs with none of the application's secrets, the run's context in a file", TAGS, async () => {
  // The test application is started with HARNIX_CREDENTIAL_PROBE_KEY in its environment.
  await api.call("flow.part.save", {
    kind: "gate",
    name: "clean-env",
    text: [
      "name: clean-env",
      "kind: command",
      "cwd: sub",
      `command: 'test -z "$HARNIX_CREDENTIAL_PROBE_KEY" && test -s "$FLOW_CONTEXT_FILE" && grep -q clean-subject "$FLOW_CONTEXT_FILE" && test "$(basename "$PWD")" = sub && echo clean'`,
      "",
    ].join("\n"),
  });
  await api.call("flow.save", { yaml: "name: env-gated\nstations: [{id: a, exit: [{kind: gate, gate: clean-env}]}]" });
  try {
    const { run } = await api.call("flow.start", { flow: "env-gated", subject: "clean-subject" });
    const done = await until(run, (v) => v.record.status === "finished" || station(v, "a")?.status === "unmet", "the gate is judged");
    const check = station(done, "a").checks.find((c: any) => c.kind === "gate");
    expect(check, JSON.stringify(station(done, "a"))).toMatchObject({ status: "pass" });
    expect(check.detail).toContain("clean");
  } finally {
    await api.call("flow.delete", { name: "env-gated" }).catch(() => {});
    await api.call("flow.part.delete", { kind: "gate", name: "clean-env" }).catch(() => {});
  }
});

// ── where a command gate runs, and what it may write ─────────────────────────

// Outside the project and outside `/tmp`: on Linux the engine's sandbox (bwrap) gives each command
// a `/tmp` of its own, where a write goes through and is thrown away, never reaching this one.
const OUTSIDE_PROBE = join(SCRATCH_ROOT, "harnix-gate-outside-probe.txt");

/** A project of its own, added and trusted (a project's command gates run only then); `git`: a repository ignoring `target/`. */
async function trustedProject(git = false): Promise<{ project: string; done: () => Promise<void> }> {
  const project = realpathSync(mkdtempSync(join(tmpdir(), "harnix-gate-")));
  if (git) {
    const run = (...args: string[]) => execFileSync("git", args, { cwd: project, stdio: "pipe" });
    run("init", "-q", "-b", "main");
    writeFileSync(join(project, ".gitignore"), "target/\n");
  }
  const { workspace } = await api.call("harnix-app.workspaces.create", { path: project, title: "gates" });
  await api.call("harnix-app.projects.trust", { project_root: project, trusted: true });
  return {
    project,
    done: async () => {
      await api.call("harnix-app.projects.trust", { project_root: project, trusted: false }).catch(() => undefined);
      await api.call("harnix-app.workspaces.remove", { id: workspace.id }).catch(() => undefined);
      rmSync(project, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
    },
  };
}

/** One command gate on a flow of one station, run in a project of its own: the check it left. */
async function gateRun(name: string, gate: string, project: string): Promise<{ done: View; check: any }> {
  await api.call("flow.part.save", { kind: "gate", name, text: gate });
  await api.call("flow.save", { yaml: `name: ${name}\nstations: [{id: a, exit: [{kind: gate, gate: ${name}}]}]` });
  try {
    const { run } = await api.call("flow.start", { flow: name, subject: "gate", project_root: project });
    const done = await until(run, (v) => v.record.status === "finished" || station(v, "a")?.status === "unmet", "the gate is judged");
    return { done, check: station(done, "a").checks.find((c: any) => c.kind === "gate") };
  } finally {
    await api.call("flow.delete", { name }).catch(() => {});
    await api.call("flow.part.delete", { kind: "gate", name }).catch(() => {});
  }
}

test("a command gate runs in the engine with no note, whether its timeout is short or a few minutes", TAGS, async () => {
  const { project, done } = await trustedProject();
  try {
    // Where it ran is told by the note alone. The environment tells nothing here: the engine's Bash
    // has what the engine was started with less the engine's own credentials (Agix's
    // `sandbox.env.mode`, `inherit` by default: agix/docs/settings.md), and the engine runs with the
    // application's environment, so the application's variables are there too.
    const engine = await gateRun(
      "gate-in-engine",
      "name: gate-in-engine\nkind: command\ntimeout_seconds: 30\ncommand: echo in the engine\n",
      project,
    );
    expect(engine.check, JSON.stringify(station(engine.done, "a"))).toMatchObject({ status: "pass" });
    expect(engine.check.detail).toContain("in the engine");
    expect(engine.check.detail).not.toContain("ran in the flow extension's process");
    expect(engine.check.detail).not.toContain("not in the engine");

    // A longer time (the engine takes calls up to 600 s) is the engine's too.
    const long = await gateRun(
      "gate-long",
      "name: gate-long\nkind: command\ntimeout_seconds: 300\ncommand: echo also in the engine\n",
      project,
    );
    expect(long.check, JSON.stringify(station(long.done, "a"))).toMatchObject({ status: "pass" });
    expect(long.check.detail).toContain("also in the engine");
    expect(long.check.detail).not.toContain("ran in the flow extension's process");
    expect(long.check.detail).not.toContain("not in the engine");
  } finally {
    await done();
  }
});

test("a command gate reads the project but writes only the git-ignored directories it declares (writable), never outside", TAGS, async () => {
  const { project, done } = await trustedProject(true);
  rmSync(OUTSIDE_PROBE, { force: true });
  try {
    // Declared, and ignored by the project's repository: written, the directory made if missing.
    const inside = await gateRun(
      "gate-writes-target",
      "name: gate-writes-target\nkind: command\ntimeout_seconds: 60\nwritable: [target]\ncommand: 'echo built > target/gate-out.txt && echo wrote target'\n",
      project,
    );
    expect(inside.check, JSON.stringify(station(inside.done, "a"))).toMatchObject({ status: "pass" });
    expect(inside.check.detail).toContain("wrote target");
    expect(readFileSync(join(project, "target", "gate-out.txt"), "utf8")).toBe("built\n");

    // Read-only by default: the same write without `writable` is refused by the sandbox, and the
    // gate fails; what it reads (the project's own files) it reads.
    const plain = await gateRun(
      "gate-read-only",
      "name: gate-read-only\nkind: command\ntimeout_seconds: 60\ncommand: 'test -f .gitignore && echo read && echo no > target/plain.txt && echo wrote plain'\n",
      project,
    );
    expect(plain.check, JSON.stringify(station(plain.done, "a"))).toMatchObject({ status: "fail" });
    const said = plain.check.detail.split("` exited with ")[1];
    expect(said, plain.check.detail).toContain("read");
    expect(said).not.toContain("wrote plain");
    expect(existsSync(join(project, "target", "plain.txt"))).toBe(false);

    // Outside the project, never, whatever it declares.
    const outside = await gateRun(
      "gate-writes-outside",
      `name: gate-writes-outside\nkind: command\ntimeout_seconds: 60\nwritable: [target]\ncommand: 'echo no > ${OUTSIDE_PROBE} && echo wrote outside'\n`,
      project,
    );
    expect(outside.check, JSON.stringify(station(outside.done, "a"))).toMatchObject({ status: "fail" });
    // The detail quotes the command, then what it printed: the echo after the write never ran.
    const printed = outside.check.detail.split("` exited with ")[1];
    expect(printed, outside.check.detail).toEqual(expect.any(String));
    expect(printed).not.toContain("wrote outside");
    expect(outside.check.detail).not.toContain("not in the engine");
    expect(existsSync(OUTSIDE_PROBE)).toBe(false);
  } finally {
    rmSync(OUTSIDE_PROBE, { force: true });
    await done();
  }
});

type Delivery = { headers: IncomingHttpHeaders; body: any };

test("a hook put in the pack is told a run's events, filtered by event and flow; no flow names it", TAGS, async () => {
  const got: Delivery[] = [];
  const server: Server = createServer((req, res) => {
    let data = "";
    req.on("data", (c) => (data += c));
    req.on("end", () => {
      got.push({ headers: req.headers, body: JSON.parse(data) });
      res.writeHead(204).end();
    });
  });
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
  const port = (server.address() as AddressInfo).port;
  try {
    await api.call("flow.save", { yaml: "name: hooked\nstations: [{id: a, exit: [{kind: confirm}]}, {id: b, exit: [{kind: confirm}]}]" });
    await api.call("flow.part.save", {
      kind: "hook",
      name: "live-hook",
      text: `name: live-hook\non: ["run.*", station.passed]\nflows: [hooked]\nkind: webhook\naction: http://127.0.0.1:${port}/flow\n`,
    });
    // Another flow's run is not this hook's.
    const other = await api.call("flow.start", { flow: "demo-misplaced", subject: "elsewhere" });
    const { run } = await api.call("flow.start", { flow: "hooked", subject: "repo" });
    await until(run, (v) => station(v, "a")?.status === "working", "a waits");
    await api.call("flow.confirm", { run, station: "a", pass: true });
    await until(run, (v) => station(v, "b")?.status === "working", "b waits");
    await api.call("flow.confirm", { run, station: "b", pass: true });
    for (let i = 0; i < 100 && !got.some((d) => d.body.event.kind === "run.finished"); i++) await sleep(100);

    const kinds = got.map((d) => `${d.body.event.kind}${d.body.event.station ? `:${d.body.event.station}` : ""}`);
    expect(kinds).toEqual(["run.created", "station.passed:a", "station.passed:b", "run.finished"]);
    for (const d of got) {
      expect(d.body).toMatchObject({ hook: "live-hook", event: { run, flow: "hooked" }, run: { id: run, flow: "hooked" } });
      expect(d.headers["x-harnix-event"]).toBe(d.body.event.kind);
      expect(d.headers["x-harnix-delivery"]).toBe(d.body.delivery);
      expect(Number(d.headers["x-harnix-timestamp"])).toBeGreaterThan(Date.now() - 600_000);
      expect(d.headers["x-harnix-signature"]).toBeUndefined();
    }
    expect(new Set(got.map((d) => d.body.delivery)).size).toBe(got.length);
    expect(got.at(-1)!.body.run).toMatchObject({ status: "finished", phase: { state: "finished" } });

    const hooks = await api.call("flow.hooks");
    expect(hooks.find((h: any) => h.name === "live-hook")).toMatchObject({
      kind: "webhook", signed: false, last: { status: "delivered", code: 204, event: "run.finished", run, tries: 1 },
    });
    await api.call("flow.cancel", { run: other.run, reason: "done" });
  } finally {
    server.close();
    await api.call("flow.part.delete", { kind: "hook", name: "live-hook" }).catch(() => {});
    await api.call("flow.delete", { name: "hooked" }).catch(() => {});
  }
});
