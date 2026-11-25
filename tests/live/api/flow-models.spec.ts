/**
 * A flow whose tasks run on different models, against the real ones (`pnpm live --live
 * api/flow-models.spec.ts`; docs/testing.md, "多模型").
 *
 * Two providers, `ds` (DeepSeek flash) and `cc` (Claude sonnet), written into the backend's
 * settings (`models.ts`). A session task of its own can name its provider and model, so each call of
 * its session is served by that provider. A sub-agent (`kind: agent`) runs inside the run's main
 * session: without a `provider` its `model` (a tier) is the main session's provider's; with one
 * (one of the session's `model.order`) it is served by that provider first (Agix#101).
 *
 * The host starts each sub-agent itself (`engine.session.startAgent`, tag `flow:<run>/<station>/<task>@<token>`):
 * it is a task of the main session, its own session is the flow task's (`task.session`) and a side chain
 * of the main one, and what it spent is counted on the station's task (`subAgentFacts` below). The
 * sub-agent cases are written for that and have not run against it yet: run them with `--live` and
 * look at the `served` annotations.
 *
 * What a run read through `observability.trace`: each model call, with the provider and the model
 * that served it, and (for the sub-agents) the session it was made in. A provider whose key the
 * endpoint rejects is skipped with the reason (`probe`), not failed, and the cases that need only
 * `ds` still run.
 */

import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { type Backend, type TestClient, connect, expect, launchFor, startHarnix, test } from "@harnix/testkit";

import { type LiveProvider, liveProviders, provideModels, requireUsable } from "./models";

const TAGS = { tag: ["@feature:flow", "@layer:api"] };

type View = { record: any; unmet: Record<string, any[]> };

let backend: Backend;
let api: TestClient;
let providers: { ds: LiveProvider; cc?: LiveProvider };
let root = "";
let workspace = "";

test.describe.configure({ mode: "serial" });

/** Each task hands in `{ok: true}`; one short sentence is all it is asked for. What a task is told
 * to do is its skill's (`say-ok`): a station's `description` is for people, not in the protocol. The
 * skill names handing in as the one tool call: told to use no tools, a model may not hand in at all.
 * A real model still now and then ends without handing in: another sub-agent is told so. */
const OUTPUT = "output: {type: object, required: [ok], properties: {ok: {type: boolean}}}";
const ASK = 'description: "Reply with one short sentence, then hand in ok as true."';

/** The main session on ds; one sub-agent on its tier, one named on cc. */
function subAgentsYaml(ds: LiveProvider): string {
  return `name: models-sub
title: Sub-agents on different providers
main: {scene: flow-harnix, provider: ds, model: ${ds.model}}
stations:
  - id: agents
    ${ASK}
    tasks:
      - {id: a_ds, executor: {kind: agent, model: strong, description: one short sentence}, skill: say-ok}
      - {id: a_cc, executor: {kind: agent, model: strong, provider: cc, description: one short sentence}, skill: say-ok}
    ${OUTPUT}
    exit: [{kind: output}]
`;
}

function flowYaml(name: string, ds: LiveProvider, cc: LiveProvider | null): string {
  const fanout = [
    `      - {id: t_ds, executor: {kind: session, scene: flow-harnix, provider: ds, model: ${ds.model}}, skill: say-ok}`,
    ...(cc ? [`      - {id: t_cc, executor: {kind: session, scene: flow-harnix, provider: cc, model: ${cc.model}}, skill: say-ok}`] : []),
  ].join("\n");
  const agents = `  - id: agents
    ${ASK}
    tasks:
      - {id: a_strong, executor: {kind: agent, model: strong, description: one short sentence}, skill: say-ok}
      - {id: a_fast, executor: {kind: agent, model: fast, description: one short sentence}, skill: say-ok}
    ${OUTPUT}
    exit: [{kind: output}]`;
  return `name: ${name}
title: Tasks on different models
main: {scene: flow-harnix, provider: ds, model: ${ds.model}}
stations:
  - id: fanout
    ${ASK}
    tasks:
${fanout}
    ${OUTPUT}
    exit: [{kind: output}]
${cc ? "" : agents}
`;
}

test.beforeAll(async ({ mode }) => {
  test.skip(mode !== "live", "needs --live: the tasks call real models");
  backend = await startHarnix(launchFor("live"));
  api = await connect(backend);
  // cc is written when its environment is there, so its cases can probe it; ds is required.
  const withCc = liveProviders().cc !== null;
  const set = await provideModels(api, withCc ? ["ds", "cc"] : ["ds"]);
  providers = { ds: set.ds, cc: set.cc };
  root = realpathSync(mkdtempSync(join(tmpdir(), "harnix-flow-models-")));
  const dir = join(root, ".harnix", "flows");
  mkdirSync(dir, { recursive: true });
  // The skill a session task works from: the project's own, beside its flows.
  mkdirSync(join(dir, "skills", "say-ok"), { recursive: true });
  writeFileSync(
    join(dir, "skills", "say-ok", "SKILL.md"),
    "---\nname: say-ok\ndescription: Say one short sentence and hand in ok.\n---\n\nSay one short sentence. Then hand in `ok` as true: handing it in is the one tool call to make.\n",
  );
  writeFileSync(join(dir, "models-ds.yaml"), flowYaml("models-ds", set.ds, null));
  writeFileSync(join(dir, "models-mixed.yaml"), flowYaml("models-mixed", set.ds, set.cc ?? null));
  writeFileSync(join(dir, "models-sub.yaml"), subAgentsYaml(set.ds));
  workspace = (await api.call("harnix-app.workspaces.create", { path: root, title: "flow models" })).workspace.id;
  await api.call("harnix-app.projects.trust", { project_root: root, trusted: true });
  api.close();
});

test.afterAll(async () => {
  const last = await connect(backend).catch(() => null);
  if (last) {
    await last.call("harnix-app.projects.trust", { project_root: root, trusted: false }).catch(() => undefined);
    await last.call("harnix-app.workspaces.remove", { id: workspace }).catch(() => undefined);
    last.close();
  }
  await backend?.dispose();
  if (root) rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
});

test.beforeEach(async () => {
  api = await connect(backend);
});
test.afterEach(() => api?.close());

async function until(run: string, ok: (v: View) => boolean, describe: string): Promise<View> {
  const sub = await api.call("harnix.topics.subscribe", { topic: "flow.run", params: { run } });
  if (sub.value && ok(sub.value)) return sub.value;
  const frame = await api.waitFor(
    (f) => f.method === "harnix.topic" && f.params.topic === "flow.run" && f.params.params?.run === run && ok(f.params.value),
    { timeout: 240_000, describe: `${run}: ${describe}` },
  );
  return frame.params.value;
}

const finishedOrFailed = (v: View) => v.record.status === "finished" || v.record.status === "failed" || v.record.status === "cancelled";

/** A finished run: the flow started in the project, waited for. */
async function runFlow(flow: string): Promise<View> {
  const { run } = await api.call("flow.start", { flow, subject: "models", project_root: root });
  const done = await until(run, finishedOrFailed, "the run ends");
  const tasks = Object.values<any>(done.record.stations).flatMap((s: any) => s.tasks ?? []);
  expect(done.record.status, JSON.stringify(tasks.map((t: any) => [t.id, t.status, t.error])).slice(0, 800)).toBe("finished");
  return done;
}

const ref = (session: string) => {
  const [instance, session_id] = session.split("/");
  return { instance, session_id };
};
const task = (v: View, station: string, id: string) => v.record.stations[station].tasks.find((t: any) => t.id === id);

/** Every model call recorded under a session (a sub-agent's included, with the session it was made in). */
async function calls(session: string): Promise<any[]> {
  const trace = await api.call("observability.trace", ref(session));
  expect(trace.recording, `${session} has no recording`).toBe(true);
  return trace.calls;
}

/** The conversation calls (not the engine's own helpers, a title or a summary) that did answer. */
const answered = (rows: any[]) => rows.filter((c) => c.purpose == null && c.status === "ok");

/** What served a session's calls, for the test's report. */
const served = (rows: any[]) => [...new Set(rows.map((c) => `${c.provider}/${c.model}`))];

/**
 * What a run's host-started sub-agents leave, for each task of `station` named in `ids`: the engine's
 * agent task under the main session, tagged for the flow task, while the engine still has that
 * session in memory; the task's own session, the sub-agent's,
 * listed among the run's agents and not the main session; and the tokens counted on the task.
 */
async function subAgentFacts(done: View, station: string, ids: string[]): Promise<any[]> {
  const run = done.record.id as string;
  const mainRef = done.record.session_keys["@main"].id as string;
  const sessions = await api.call("flow.sessions", { run });
  const frames = sessions.tasks.filter((t: any) => t.kind === "agent");
  const agents: any[] = sessions.agents;
  const rows: any[] = [];
  for (const id of ids) {
    const t = task(done, station, id);
    expect(t.session, `${id} has no session of its own`).toEqual(expect.any(String));
    expect(t.session, id).not.toBe(mainRef);
    // The engine lists the main session's agent tasks only while it has the session in memory.
    const tag = frames.map((f: any) => f.detail?.tag as string).find((g: string) => g?.startsWith(`flow:${run}/${station}/${id}@`));
    if (sessions.tasks_active) expect(tag, `${id}: no agent task tagged for it in ${JSON.stringify(frames).slice(0, 600)}`).toBeTruthy();
    // The one that handed in: a sub-agent that ended without handing in is followed by another.
    const agent = agents.find((a: any) => a.flow?.task === id && `${a.instance}/${a.agent_session_id}` === t.session);
    expect(agent, `${id}: its session ${t.session} not among the run's agents ${JSON.stringify(agents)}`).toBeTruthy();
    expect(t.usage?.input_tokens, `${id}: no usage on the task`).toBeGreaterThan(0);
    rows.push({ id, session: t.session, tag, usage: t.usage });
  }
  return rows;
}

function report(what: string, value: unknown): void {
  test.info().annotations.push({ type: "served", description: `${what}: ${JSON.stringify(value)}` });
  console.log(`served ${what}: ${JSON.stringify(value)}`);
}

test("a session task of its own on ds is served by ds with ds's model; sub-agents of the main session on ds's tiers are served by ds", TAGS, async () => {
  const done = await runFlow("models-ds");

  const t = task(done, "fanout", "t_ds");
  expect(t.output).toMatchObject({ ok: true });
  const own = await calls(t.session);
  expect(answered(own).length, "the task's session made no answered call").toBeGreaterThan(0);
  // Every call of that session, the engine's own helpers too, went to ds; the conversation's with ds's model.
  expect(own.map((c) => c.provider)).toEqual(own.map(() => "ds"));
  expect(answered(own).map((c) => c.model)).toEqual(answered(own).map(() => providers.ds.model));
  report("t_ds", served(own));

  // The sub-agents ran under the main session, one each, named by their task.
  await subAgentFacts(done, "agents", ["a_strong", "a_fast"]);
  const mainRef = done.record.session_keys["@main"].id as string;
  const agents = (await api.call("flow.sessions", { run: done.record.id })).agents;
  expect([...new Set(agents.map((a: any) => a.flow.task))].sort(), JSON.stringify(agents)).toEqual(["a_fast", "a_strong"]);
  // The trace of a session holds its own calls; the usage reader folds the whole tree, a row for
  // each sub-agent with the models that served it (it names no provider: the model is ds's).
  const mainId = ref(mainRef).session_id;
  const usage = (await api.call("observability.usage", { session_ids: [mainId] })).sessions[mainId];
  expect(usage.recording).toBe(true);
  const subs = usage.agents.filter((a: any) => a.parent_session_id === mainId);
  expect(subs.length, `one sub-agent each for a_strong and a_fast: ${JSON.stringify(usage.agents)}`).toBeGreaterThanOrEqual(2);
  for (const sub of subs) {
    expect(sub.calls).toBeGreaterThan(0);
    // Named by tier and no provider: the main session's provider's. ds has only its flash model,
    // in every tier, so it serves both, whichever tier (`strong`, `fast`) the task asked for.
    expect(sub.models, sub.session_id).toEqual([providers.ds.model]);
  }
  report("sub-agents", subs.map((a: any) => a.models));
  // The main session's own calls went to ds.
  expect((await calls(mainRef)).map((c) => c.provider)).toEqual((await calls(mainRef)).map(() => "ds"));
});

test("tasks in sessions of their own, in parallel, on ds and on cc: each call is served by its task's provider and model", TAGS, async () => {
  test.skip(!providers.cc, "provider cc: CLAUDE_API_KEY not in .env");
  await requireUsable(api, "cc");
  const done = await runFlow("models-mixed");
  for (const [id, who] of [["t_ds", providers.ds], ["t_cc", providers.cc!]] as const) {
    const t = task(done, "fanout", id);
    expect(t.output, id).toMatchObject({ ok: true });
    const rows = await calls(t.session);
    expect(answered(rows).length, `${id} made no answered call`).toBeGreaterThan(0);
    expect(rows.map((c) => c.provider), id).toEqual(rows.map(() => who.id));
    expect(answered(rows).map((c) => c.model), id).toEqual(answered(rows).map(() => who.model));
    report(id, served(rows));
  }
  // Two sessions of their own, not one shared.
  expect(task(done, "fanout", "t_ds").session).not.toBe(task(done, "fanout", "t_cc").session);
});

// A sub-agent named on another provider than its main session's (Agix#101): the main session
// on ds, both providers in its `model.order`.
test("sub-agents of a main session on ds: one on ds's tier is served by ds, one named on cc by cc", TAGS, async () => {
  test.skip(!providers.cc, "provider cc: CLAUDE_API_KEY not in .env");
  await requireUsable(api, "cc");
  const done = await runFlow("models-sub");
  for (const id of ["a_ds", "a_cc"]) expect(task(done, "agents", id).output, id).toMatchObject({ ok: true });
  const agents = (await api.call("flow.sessions", { run: done.record.id })).agents;
  expect([...new Set(agents.map((a: any) => a.flow.task))].sort(), JSON.stringify(agents)).toEqual(["a_cc", "a_ds"]);

  await subAgentFacts(done, "agents", ["a_ds", "a_cc"]);
  const mainRef = done.record.session_keys["@main"].id as string;
  const mainId = ref(mainRef).session_id;
  const usage = (await api.call("observability.usage", { session_ids: [mainId] })).sessions[mainId];
  const subs = usage.agents.filter((a: any) => a.parent_session_id === mainId);
  // The two providers' models differ, so a sub-agent's models say which served it.
  const models = subs.map((a: any) => a.models);
  report("sub-agents", models);
  expect(models, JSON.stringify(usage.agents)).toContainEqual([providers.ds.model]);
  expect(models, JSON.stringify(usage.agents)).toContainEqual([providers.cc!.model]);
  for (const sub of subs) expect(sub.calls, sub.session_id).toBeGreaterThan(0);
  // The main session itself stayed on ds.
  const own = await calls(mainRef);
  expect(own.map((c) => c.provider)).toEqual(own.map(() => "ds"));
});
