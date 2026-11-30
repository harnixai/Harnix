/**
 * The run's main session — the flow's main Agent (xops-03), in `harnix-testapp`.
 *
 * `demo-main`: an external task, two session stations without a scene (turns of the main
 * session, which replays `flow-main`: each turn tries `TodoWrite`, then hands in with
 * `flow_submit`), and a confirmation. `draft` does not allow the write, `edit` does — the flow
 * answers the main session's question each time from the station being worked on.
 *
 * `demo-agent`: a sub-agent station; the main session is on `flow-harnix` in a directory of the
 * run's, and the host starts the task's sub-agent under it (`engine.session.startAgent`), no type
 * named. The main session calls no model; the sub-agent replays `flow-agent` (`StructuredOutput
 * {files: [README.md]}`, then a line of text). Nothing is written into that directory for it.
 *
 * Also: pause and resume, each station's time and tokens, a run's sessions, a flow's own
 * conversation and the general one, the guide.
 */

import { existsSync } from "node:fs";
import { join } from "node:path";

import { type Backend, type TestClient, connect, expect, test } from "@harnix/testkit";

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

async function start(flow: string): Promise<string> {
  const { run } = await api.call("flow.start", { flow, subject: "repo" });
  expect(run).toMatch(new RegExp(`^${flow}-`));
  return run;
}

/** The run's view once `ok` holds, from the `flow.run` topic. */
async function until(run: string, ok: (v: View) => boolean, describe: string): Promise<View> {
  const sub = await api.call("harnix.topics.subscribe", { topic: "flow.run", params: { run } });
  if (sub.value && ok(sub.value)) return sub.value;
  const frame = await api.waitFor(
    (f) =>
      f.method === "harnix.topic" &&
      f.params.topic === "flow.run" &&
      f.params.params?.run === run &&
      ok(f.params.value),
    { timeout: 60_000, describe: `${run}: ${describe}` },
  );
  return frame.params.value;
}

const station = (v: View, id: string) => v.record.stations[id];
const main = (v: View) => v.record.session_keys?.["@main"]?.id as string | undefined;
const ref = (session: string) => {
  const [instance, session_id] = session.split("/");
  return { instance, session_id };
};
const results = (messages: any[]) =>
  messages
    .flatMap((m: any) => (Array.isArray(m.content) ? m.content : []))
    .filter((b: any) => b.type === "tool_result");

test("a run has its main session from the start; paused, it lets the work in hand finish and starts nothing", TAGS, async () => {
  const run = await start("demo-main");
  const opened = await until(run, (v) => !!main(v), "the main session is opened");
  expect(opened.record.stations.wait.status).toBe("working");
  const { summary } = { summary: (await api.call("flow.list", { flow: "demo-main" })).find((s: any) => s.id === run) };
  expect(summary.phase).toMatchObject({ state: "waiting", reason: "external" });

  // Claimed before the pause, it may still be handed in; someone outside has it, so the run is
  // paused at once (only the flow's own work in hand keeps it pausing).
  const { token } = await api.call("flow.claim", { run, station: "wait", task: "wait" });
  await api.call("flow.pause", { run });
  expect((await api.call("flow.list", { flow: "demo-main" })).find((s: any) => s.id === run).phase.state).toBe("paused");
  await api.call("flow.submit", { run, station: "wait", task: "wait", token, output: {} });
  const paused = await until(run, (v) => station(v, "wait").status === "passed", "wait passes while paused");
  expect(paused.record.paused).toBeTruthy();
  expect(station(paused, "draft").status).toBe("pending");
  expect(paused.record.stations.wait.tasks[0]).toMatchObject({ started_at: expect.any(Number), ended_at: expect.any(Number) });
  const list = await api.call("flow.list", { flow: "demo-main" });
  expect(list.find((s: any) => s.id === run).phase.state).toBe("paused");

  await api.call("flow.resume", { run });
  const done = await until(run, (v) => station(v, "sign")?.status === "working", "both main-session stations hand in");
  expect(done.record.paused).toBeUndefined();
  // Both turns were the main session's.
  const session = main(done)!;
  expect(station(done, "draft").tasks[0].session).toBe(session);
  expect(station(done, "edit").tasks[0].session).toBe(session);
  expect(station(done, "draft").tasks[0].output).toEqual({ text: "a draft" });
  expect(station(done, "edit").tasks[0].output).toEqual({ edited: true });
  // The flow answered each TodoWrite from the station being worked on.
  const { messages } = await api.call("engine.session.history", ref(session));
  const todo = results(messages).filter((b: any) => JSON.stringify(b).includes("flow-write-probe") || b.is_error);
  const refused = results(messages).find((b: any) => JSON.stringify(b).includes("station draft of the flow does not allow TodoWrite"));
  expect(refused, `draft's TodoWrite was not refused: ${JSON.stringify(results(messages)).slice(0, 800)}`).toBeTruthy();
  expect(refused.is_error).toBe(true);
  expect(results(messages).filter((b: any) => b.is_error).length, JSON.stringify(todo).slice(0, 800)).toBe(1);
  // Tokens: each station's turn, counted on its task once the turn is over (it handed in during it).
  const counted = await until(run, (v) => !!station(v, "edit")?.tasks?.[0]?.usage, "edit's turn is counted");
  expect(station(counted, "draft").tasks[0].usage.turns).toBeGreaterThanOrEqual(1);
  expect(station(counted, "edit").tasks[0].usage.input_tokens).toBeGreaterThan(0);
  const phase = (await api.call("flow.list", { flow: "demo-main" })).find((s: any) => s.id === run);
  expect(phase.phase).toMatchObject({ state: "waiting", reason: "confirm" });
  expect(phase.usage.input_tokens).toBeGreaterThan(0);

  // Its sessions: the main one, nothing of its own.
  const sessions = await api.call("flow.sessions", { run });
  expect(sessions.main).toEqual(ref(session));
  expect(sessions.own).toEqual([]);
  await api.call("flow.confirm", { run, station: "sign", pass: true });
  await until(run, (v) => v.record.status === "finished", "finished");
});

test("a sub-agent station: the host starts the task's sub-agent under the main session, no turn of it", TAGS, async () => {
  const run = await start("demo-agent");
  expect(run).toBe("demo-agent-1"); // the tag names it
  const v = await until(run, (v) => station(v, "check")?.status === "passed", "the sub-agent's result is handed in");
  const task = station(v, "check").tasks[0];
  expect(task.output).toEqual({ files: ["README.md"] });
  const session = main(v)!;
  const info = await api.call("engine.session.get", ref(session));
  expect(info.scene_layer).toBe("flow-harnix");
  // The station names no agent type: the engine's plain sub-agent, with no definition written
  // into the run's directory (which may be a person's project).
  expect(info.project_root).toEqual(expect.any(String));
  expect(existsSync(join(info.project_root, ".harnix", "agents"))).toBe(false);

  // The task's session is the sub-agent's own, not the main session's; the main session was never
  // told the task as a message (its history has no turn for it).
  expect(task.session).toEqual(expect.any(String));
  expect(task.session).not.toBe(session);
  const { messages } = await api.call("engine.session.history", ref(session));
  const asked = messages.filter((m: any) => m.role === "user" && JSON.stringify(m).includes("Your flow task"));
  expect(asked, JSON.stringify(asked).slice(0, 400)).toEqual([]);

  // The main session's task frames: one agent task, tagged `flow:<run>/<station>/<task>@<token>` —
  // while the engine still has the main session in memory; once it lets it go it lists none
  // (`engine.session.tasks`'s `active`), and the run's own record below is what says it.
  const sessions = await api.call("flow.sessions", { run });
  expect(sessions.main).toEqual(ref(session));
  expect(typeof sessions.tasks_active).toBe("boolean");
  if (sessions.tasks_active) {
    const frame = sessions.tasks.find((t: any) => t.kind === "agent");
    expect(frame, JSON.stringify(sessions.tasks)).toBeTruthy();
    expect(frame.detail.tag).toMatch(/^flow:demo-agent-1\/check\/check@\S+$/);
    expect(frame.flow).toBeUndefined(); // the legacy description-based tie is not what finds it now
  }
  // The run lists it, tied to the flow task, with its own session (a side chain of the main one).
  const agent = sessions.agents[0];
  expect(agent, JSON.stringify(sessions)).toBeTruthy();
  expect(agent.agent_session_id).toEqual(expect.any(String));
  expect(`${agent.instance}/${agent.agent_session_id}`).toBe(task.session);
  expect(agent.flow).toEqual({ station: "check", task: "check" });
  expect(agent.description).toBe("lists the files");
  expect(agent.status).toBe("done");
  expect(sessions.sidechains.map((c: any) => c.session_id ?? c.id)).toContain(agent.agent_session_id);

  // What the sub-agent spent is on the station's task, once; the run's usage holds it.
  const counted = await until(run, (v) => !!station(v, "check").tasks[0].usage, "the sub-agent's usage is counted");
  expect(station(counted, "check").tasks[0].usage.input_tokens).toBeGreaterThan(0);
  const summary = (await api.call("flow.list", { flow: "demo-agent" })).find((s: any) => s.id === run);
  expect(summary.usage.input_tokens).toBeGreaterThanOrEqual(station(counted, "check").tasks[0].usage.input_tokens);
});

// `demo-main-propose`: its one station is a turn of the run's main session, replaying the hand-made
// `flow-main-propose` (`flow_propose {kind: rework, to: draft}`, then `flow_submit`).
test("a proposal of the main session is the run's, open while its station waits; accepted, the main session's station goes again, once", TAGS, async () => {
  const run = await start("demo-main-propose");
  const v = await until(run, (v) => !!main(v) && station(v, "draft")?.tasks?.[0]?.status === "submitted" && v.record.proposals?.length > 0, "the turn handed in with a proposal");
  const session = main(v)!;
  // Proposed by the main session, for the station it worked on; open, the station waiting for its confirmation.
  expect(v.record.proposals[0]).toMatchObject({ id: "p1", station: "draft", kind: "rework", to: "draft", status: "open", by: { kind: "agent", id: session } });
  expect(v.unmet.draft.map((c: any) => c.kind)).toEqual(["confirm"]);
  // The conversation has the card, naming the run's proposal.
  const { entries } = await api.call("engine.session.entries", ref(session));
  const card = entries.find((e: any) => e.ns === "flow" && e.event === "proposal");
  expect(card, JSON.stringify(entries).slice(0, 600)).toBeTruthy();
  expect(card.payload).toMatchObject({ run, station: "draft", kind: "rework", id: "p1" });

  expect(await api.call("flow.proposal.accept", { run, id: "p1" })).toEqual({ run, proposal: "p1", did: "rework" });
  const again = await until(run, (v) => station(v, "draft").round === 2, "the station goes again");
  expect(again.record.proposals[0]).toMatchObject({ id: "p1", status: "accepted" });
  expect((await api.call("flow.history", { run })).filter((h: any) => h.op === "rework")).toHaveLength(1);
  await api.call("flow.cancel", { run, reason: "done" });
});

test("each flow has a conversation of its own, the general one is apart; the guide is there in two languages", TAGS, async () => {
  const general = await api.call("flow.session", {});
  expect(general.flow).toBeNull();
  expect(await api.call("flow.session", {})).toEqual(general);
  const mine = await api.call("flow.session", { flow: "demo-main" });
  expect(mine).toMatchObject({ flow: "demo-main" });
  expect(mine.session_id).not.toBe(general.session_id);
  expect(await api.call("flow.session", { flow: "demo-main" })).toEqual(mine);
  expect((await api.call("engine.session.get", { instance: mine.instance, session_id: mine.session_id })).scene_layer).toBe("flow-author");
  // Its flow does not change.
  const fixed = await api.refused("flow.focus", { instance: mine.instance, session_id: mine.session_id, flow: "demo-linear" });
  expect(fixed?.message).toMatch(/does not change/);
  expect((await api.refused("flow.session", { flow: "nope" }))?.message).toMatch(/flow nope/);

  const en = await api.call("flow.guide", { lang: "en" });
  expect(en.text).toContain("# Flow guide");
  const zh = await api.call("flow.guide", { lang: "zh-CN" });
  expect(zh).toMatchObject({ lang: "zh-CN" });
  expect(zh.text).toContain("主会话");
});
