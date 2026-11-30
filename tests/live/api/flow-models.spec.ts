/**
 * A flow whose tasks run on different models, against the real ones (`pnpm live --live
 * api/flow-models.spec.ts`; docs/testing.md, "多模型").
 *
 * Two providers written into the backend's settings (`models.ts`): the main one
 * (`HARNIX_LIVE_PRIMARY`, `cc` — Claude sonnet — unless it says `ds`), and the second one (`ds`,
 * DeepSeek flash, when `cc` is the main). A session task of its own can name its provider and model,
 * so each call of its session is served by that provider. A sub-agent (`kind: agent`) runs inside the
 * run's main session: without a `provider` its `model` (a tier) is the main session's provider's; with
 * one (one of the session's `model.order`) it is served by that provider first (Agix#101).
 *
 * The host starts each sub-agent itself (`engine.session.startAgent`, tag `flow:<run>/<station>/<task>@<token>`):
 * it is a task of the main session, its own session is the flow task's (`task.session`) and a side chain
 * of the main one, and what it spent is counted on the station's task (`subAgentFacts` below). The
 * `served` annotations say which provider and model served each.
 *
 * What a run read through `observability.trace`: each model call, with the provider and the model
 * that served it, and (for the sub-agents) the session it was made in. The main provider is required;
 * a second provider whose environment is missing or whose key the endpoint rejects is skipped with
 * the reason (`probe`), not failed, and the cases that need only the main one still run.
 */

import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { type Backend, type TestClient, connect, expect, launchFor, startHarnix, test } from "@harnix/testkit";

import { type LiveProvider, liveProviders, mainProvider, provideModels, requireUsable, secondProvider } from "./models";

const TAGS = { tag: ["@feature:flow", "@layer:api"] };

type View = { record: any; unmet: Record<string, any[]> };

let backend: Backend;
let api: TestClient;
/** The main provider, and the second one when its environment is there. */
let main: LiveProvider;
let second: LiveProvider | undefined;
let root = "";
let workspace = "";

test.describe.configure({ mode: "serial" });

/** Each task hands in `{ok: true}`; one short sentence is all it is asked for. What a task is told
 * to do is its skill's (`say-ok`): a station's `description` is for people, not in the protocol. The
 * skill names handing in as the one tool call: told to use no tools, a model may not hand in at all.
 * A real model still now and then ends without handing in: another sub-agent is told so. */
const OUTPUT = "output: {type: object, required: [ok], properties: {ok: {type: boolean}}}";
const ASK = 'description: "Reply with one short sentence, then hand in ok as true."';

/** The main session on the main provider; one sub-agent on its tier, one named on the second provider. */
function subAgentsYaml(m: LiveProvider, other: LiveProvider): string {
  return `name: models-sub
title: Sub-agents on different providers
main: {scene: flow-harnix, provider: ${m.id}, model: ${m.model}}
stations:
  - id: agents
    ${ASK}
    tasks:
      - {id: a_main, executor: {kind: agent, model: strong, description: one short sentence}, skill: say-ok}
      - {id: a_second, executor: {kind: agent, model: strong, provider: ${other.id}, description: one short sentence}, skill: say-ok}
    ${OUTPUT}
    exit: [{kind: output}]
`;
}

function flowYaml(name: string, m: LiveProvider, other: LiveProvider | null): string {
  const fanout = [
    `      - {id: t_main, executor: {kind: session, scene: flow-harnix, provider: ${m.id}, model: ${m.model}}, skill: say-ok}`,
    ...(other ? [`      - {id: t_second, executor: {kind: session, scene: flow-harnix, provider: ${other.id}, model: ${other.model}}, skill: say-ok}`] : []),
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
main: {scene: flow-harnix, provider: ${m.id}, model: ${m.model}}
stations:
  - id: fanout
    ${ASK}
    tasks:
${fanout}
    ${OUTPUT}
    exit: [{kind: output}]
${other ? "" : agents}
`;
}

test.beforeAll(async ({ mode }) => {
  test.skip(mode !== "live", "needs --live: the tasks call real models");
  backend = await startHarnix(launchFor("live"));
  api = await connect(backend);
  // The second provider is written when its environment is there, so its cases can probe it; the
  // main one is required, and the first in `model.order`.
  const [m, o] = [mainProvider(), secondProvider()];
  const withSecond = liveProviders()[o] !== null;
  const set = await provideModels(api, withSecond ? [m, o] : [m]);
  main = set[m];
  second = withSecond ? set[o] : undefined;
  root = realpathSync(mkdtempSync(join(tmpdir(), "harnix-flow-models-")));
  const dir = join(root, ".harnix", "flows");
  mkdirSync(dir, { recursive: true });
  // The skill a session task works from: the project's own, beside its flows.
  mkdirSync(join(dir, "skills", "say-ok"), { recursive: true });
  writeFileSync(
    join(dir, "skills", "say-ok", "SKILL.md"),
    "---\nname: say-ok\ndescription: Say one short sentence and hand in ok.\n---\n\nSay one short sentence. Then hand in `ok` as true: handing it in is the one tool call to make.\n",
  );
  writeFileSync(join(dir, "models-main.yaml"), flowYaml("models-main", main, null));
  if (second) {
    writeFileSync(join(dir, "models-mixed.yaml"), flowYaml("models-mixed", main, second));
    writeFileSync(join(dir, "models-sub.yaml"), subAgentsYaml(main, second));
  }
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

const needSecond = () => `the second provider (${secondProvider()}): its environment is not there`;

test("a session task of its own on the main provider is served by it with its model; sub-agents of the main session on its tiers are served by it", TAGS, async () => {
  const done = await runFlow("models-main");

  const t = task(done, "fanout", "t_main");
  expect(t.output).toMatchObject({ ok: true });
  const own = await calls(t.session);
  expect(answered(own).length, "the task's session made no answered call").toBeGreaterThan(0);
  // Every call of that session, the engine's own helpers too, went to the main provider; the conversation's with its model.
  expect(own.map((c) => c.provider)).toEqual(own.map(() => main.id));
  expect(answered(own).map((c) => c.model)).toEqual(answered(own).map(() => main.model));
  report("t_main", served(own));

  // The sub-agents ran under the main session, one each, named by their task.
  await subAgentFacts(done, "agents", ["a_strong", "a_fast"]);
  const mainRef = done.record.session_keys["@main"].id as string;
  const agents = (await api.call("flow.sessions", { run: done.record.id })).agents;
  expect([...new Set(agents.map((a: any) => a.flow.task))].sort(), JSON.stringify(agents)).toEqual(["a_fast", "a_strong"]);
  // The trace of a session holds its own calls; the usage reader folds the whole tree, a row for
  // each sub-agent with the models that served it (it names no provider: the model is the main one's).
  const mainId = ref(mainRef).session_id;
  const usage = (await api.call("observability.usage", { session_ids: [mainId] })).sessions[mainId];
  expect(usage.recording).toBe(true);
  const subs = usage.agents.filter((a: any) => a.parent_session_id === mainId);
  expect(subs.length, `one sub-agent each for a_strong and a_fast: ${JSON.stringify(usage.agents)}`).toBeGreaterThanOrEqual(2);
  for (const sub of subs) {
    expect(sub.calls).toBeGreaterThan(0);
    // Named by tier and no provider: the main session's provider's. It is configured with one
    // model, in every tier, so that one serves both, whichever tier (`strong`, `fast`) the task asked for.
    expect(sub.models, sub.session_id).toEqual([main.model]);
  }
  report("sub-agents", subs.map((a: any) => a.models));
  // The main session's own calls went to the main provider.
  const mainCalls = await calls(mainRef);
  expect(mainCalls.map((c) => c.provider)).toEqual(mainCalls.map(() => main.id));
});

test("tasks in sessions of their own, in parallel, on the main and the second provider: each call is served by its task's provider and model", TAGS, async () => {
  test.skip(!second, needSecond());
  await requireUsable(api, second!.id);
  const done = await runFlow("models-mixed");
  for (const [id, who] of [["t_main", main], ["t_second", second!]] as const) {
    const t = task(done, "fanout", id);
    expect(t.output, id).toMatchObject({ ok: true });
    const rows = await calls(t.session);
    expect(answered(rows).length, `${id} made no answered call`).toBeGreaterThan(0);
    expect(rows.map((c) => c.provider), id).toEqual(rows.map(() => who.id));
    expect(answered(rows).map((c) => c.model), id).toEqual(answered(rows).map(() => who.model));
    report(`${id} (${who.id})`, served(rows));
  }
  // Two sessions of their own, not one shared.
  expect(task(done, "fanout", "t_main").session).not.toBe(task(done, "fanout", "t_second").session);
});

// A sub-agent named on another provider than its main session's (Agix#101): the main session on the
// main provider, both providers in its `model.order`.
test("sub-agents of a main session on the main provider: one on its tier is served by it, one named on the second provider by that one", TAGS, async () => {
  test.skip(!second, needSecond());
  await requireUsable(api, second!.id);
  const done = await runFlow("models-sub");
  for (const id of ["a_main", "a_second"]) expect(task(done, "agents", id).output, id).toMatchObject({ ok: true });
  const agents = (await api.call("flow.sessions", { run: done.record.id })).agents;
  expect([...new Set(agents.map((a: any) => a.flow.task))].sort(), JSON.stringify(agents)).toEqual(["a_main", "a_second"]);

  await subAgentFacts(done, "agents", ["a_main", "a_second"]);
  const mainRef = done.record.session_keys["@main"].id as string;
  const mainId = ref(mainRef).session_id;
  const usage = (await api.call("observability.usage", { session_ids: [mainId] })).sessions[mainId];
  const subs = usage.agents.filter((a: any) => a.parent_session_id === mainId);
  // The two providers' models differ, so a sub-agent's models say which served it.
  const models = subs.map((a: any) => a.models);
  report("sub-agents", models);
  expect(models, JSON.stringify(usage.agents)).toContainEqual([main.model]);
  expect(models, JSON.stringify(usage.agents)).toContainEqual([second!.model]);
  for (const sub of subs) expect(sub.calls, sub.session_id).toBeGreaterThan(0);
  // The main session itself stayed on the main provider.
  const own = await calls(mainRef);
  expect(own.map((c) => c.provider)).toEqual(own.map(() => main.id));
});
