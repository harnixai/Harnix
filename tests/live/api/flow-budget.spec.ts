/**
 * Token budgets (`token_budget`), in `harnix-testapp`. Both limits are soft and are as small as a
 * budget can be (one token), so the first turn that is counted reaches them.
 *
 * - On a station: its own session is opened with the budget as the engine's `session.token_budget`;
 *   the turn the engine stops there fails the task, saying the budget is used up, and it is not tried
 *   again however many retries the station allows. A budget of one token cannot pay for a model call,
 *   so the engine calls none: its turn ends `budget_exceeded` at once, nothing spent (Agix's
 *   `session.token_budget`, agix/docs/README.zh-CN.md).
 * - On the flow: the run is paused once, by the flow itself with the reason `budget`, when the turn
 *   that reaches it ends (what that turn handed in has moved the run on already); resumed, it goes
 *   on and is not paused for it again.
 *
 * The run's station replays `flow-analyze` (one `flow_submit`, then a line of text), so what is
 * counted is that recording's usage.
 */

import { type Backend, type TestClient, connect, expect, sleep, test } from "@harnix/testkit";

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

const ANALYZE = (extra: string) => `  - id: analyze
    executor: {kind: session, scene: flow-harnix}
    skill: analyze
${extra}    output: {type: object, required: [findings], properties: {findings: {type: array}}}
    exit: [{kind: output}]`;

const STATION_BUDGET = `name: budget-station
stations:
${ANALYZE("    retry: {max: 2}\n    token_budget: 1\n")}
`;

const RUN_BUDGET = `name: budget-run
token_budget: 1
stations:
${ANALYZE("")}
  - id: sign
    exit: [{kind: confirm}]
`;

test("a task over its station's token budget fails saying so and is not tried again, retries or not", TAGS, async () => {
  await api.call("flow.save", { yaml: STATION_BUDGET });
  try {
    const { run } = await api.call("flow.start", { flow: "budget-station", subject: "repo" });
    const failed = await until(run, (v) => station(v, "analyze")?.tasks?.[0]?.status === "failed", "the task fails");
    const task = station(failed, "analyze").tasks[0];
    expect(task.error, JSON.stringify(task)).toMatch(/token budget/i);
    expect(task.attempt).toBe(1);
    // Retried it would be by now: the station says max 2, the budget says no.
    await sleep(3_000);
    const later = (await api.call("flow.get", { run })).record;
    expect(later.stations.analyze.tasks[0]).toMatchObject({ status: "failed", attempt: 1 });
    // Its one turn is counted on the task, with nothing spent: the engine called no model. The run
    // is not paused (it has no budget of its own).
    expect(later.stations.analyze.tasks[0].usage).toMatchObject({ turns: 1, input_tokens: 0, output_tokens: 0 });
    expect(later.paused).toBeUndefined();
    await api.call("flow.cancel", { run, reason: "seen" }).catch(() => {});
  } finally {
    await api.call("flow.delete", { name: "budget-station" }).catch(() => {});
  }
});

test("a run over its flow's token budget is paused once, by the flow, with the reason budget; resumed, it is not paused again", TAGS, async () => {
  await api.call("flow.save", { yaml: RUN_BUDGET });
  try {
    const { run } = await api.call("flow.start", { flow: "budget-run", subject: "repo" });
    const paused = await until(run, (v) => !!v.record.paused && station(v, "analyze")?.status === "passed", "the run is paused after analyze");
    expect(paused.record.paused.by).toMatchObject({ kind: "flow", id: "budget" });
    expect(paused.record.budget_paused_at).toEqual(expect.any(Number));
    // The pause comes when the turn's tokens are counted, as it ends; `flow_submit` handed in
    // during it, so `sign` was entered already, and the pause does not take that back.
    expect(station(paused, "sign").status).toBe("working");
    const summary = (await api.call("flow.list", { flow: "budget-run" })).find((s: any) => s.id === run);
    expect(summary.phase.state).toBe("paused");
    const first = (await api.call("flow.history", { run })).filter((h: any) => h.op === "pause");
    expect(first).toHaveLength(1);
    expect(first[0]).toMatchObject({ by: { kind: "flow", id: "budget" }, detail: { reason: "budget", budget: 1 } });
    expect(first[0].detail.used).toBeGreaterThanOrEqual(1);

    await api.call("flow.resume", { run });
    // `budget_paused_at` tells the resumed run from a frame before the pause, which `until` also sees.
    const going = await until(run, (v) => !v.record.paused && !!v.record.budget_paused_at && station(v, "sign")?.status === "working", "the run is resumed at sign");
    expect(going.record.paused).toBeUndefined();
    expect(going.record.budget_paused_at).toBe(paused.record.budget_paused_at);
    await api.call("flow.confirm", { run, station: "sign", pass: true });
    const done = await until(run, (v) => v.record.status === "finished", "the run finishes");
    // Paused for the budget once, though more was spent since.
    expect(done.record.paused).toBeUndefined();
    const pauses = (await api.call("flow.history", { run })).filter((h: any) => h.op === "pause");
    expect(pauses).toHaveLength(1);
  } finally {
    await api.call("flow.delete", { name: "budget-run" }).catch(() => {});
  }
});
