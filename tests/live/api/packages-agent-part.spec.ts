/**
 * A package's Agent part, as its backend and a session reach it (harnix-ext-package.md §5): the
 * showcase (`examples/packages/showcase`) carries an Agix plugin, `example-showcase`, with a
 * function and a command beside its prompt block and agent type.
 *
 *   function  `describe`: the backend's `agent.describe` calls it (`host.call-function`, which the
 *             product runs as `engine.plugin.call`), outside any session or in one of the
 *             showcase's own spaces; a session of another space is refused. The plugin never calls
 *             the backend or Harnix: calls go one way.
 *   command   `showcase-steps`, read-only: a person's `/showcase-steps step 2` runs without a model
 *             call (`command_executed`), and the model's `RunExt` call runs it too (the hand-made
 *             recording `app-runext`).
 *   turns     the backend's event hook is told when a turn of its own space settles, with how it
 *             ended (`[events] on = ["turn.settled"]`), and keeps the last one for `state`.
 *
 * On the process carrier the agent package is in the showcase's own engine, `proc.<id>`, reached
 * from its space; in this process it is in `main`.
 */

import { type Backend, type TestClient, carrier, connect, expect, runTurn, sleep, test, topology } from "@harnix/testkit";

import { SHOWCASE_ID, showcasePackage, startApps } from "./packages-host";

const TAGS = { tag: ["@feature:packages", "@layer:api"] };

const M = (name: string) => `${SHOWCASE_ID}.${name}`;
const PLUGIN = "example-showcase";
const FN_MARKER = "showcase-fn-3c9e";
const CMD_MARKER = "showcase-cmd-5b1f";
/** Where its agent package is, as a call names it. */
const AGENT_AT = carrier() === "process" ? { instance: `proc.${SHOWCASE_ID}`, space: SHOWCASE_ID } : { instance: "main" };

type Session = { instance: string; session_id: string; space: string };

/** A session of the showcase's own space, attached, replaying `recording` when it calls the model. */
async function ownSession(api: TestClient, recording = "says-ready"): Promise<Session> {
  const created = await api.call("harnix.session.create", { space: SHOWCASE_ID, project_root: api.project, options: { recorder: { name: recording } } });
  const s = { instance: created.instance as string, session_id: created.session_id as string, space: SHOWCASE_ID };
  await api.call("harnix.session.attach", s);
  return s;
}

test.describe("a package's Agent part", () => {
  test.describe.configure({ mode: "serial" });

  let backend: Backend;
  let api: TestClient;

  test.beforeAll(async () => {
    test.setTimeout(600_000);
    showcasePackage();
    backend = await startApps();
    const client = await connect(backend);
    try {
      await client.call("packages.installFile", { path: showcasePackage().path });
    } finally {
      client.close();
    }
  });
  test.afterAll(async () => {
    await backend?.dispose();
  });
  test.beforeEach(async () => {
    api = await connect(backend, { topology: topology() });
  });
  test.afterEach(() => api?.close());

  test("its plugin's function and command are the engine's, where its agent package is", TAGS, async () => {
    const functions = (await api.call("engine.plugin.functions", AGENT_AT)).functions;
    expect(functions.map((f: any) => f.name)).toContain(`${PLUGIN}.describe`);
    const s = await ownSession(api);
    const commands = (await api.call("engine.commands.list", s)).commands;
    expect(commands.find((c: any) => c.name === "showcase-steps")).toMatchObject({ kind: "ext", source: "plugin" });
    // The function is the host's to call: never in the model's tools.
    const context = JSON.stringify(await api.call("observability.context", s));
    expect(context).not.toContain(`${PLUGIN}.describe`);
  });

  test("the backend calls its own function, outside any session: the host's call, answered with its value", TAGS, async () => {
    const answered = await api.call(M("agent.describe"), { text: "from outside" });
    expect(answered).toMatchObject({ tag: FN_MARKER, received: { text: "from outside" }, session: null, via: "host", function: `${PLUGIN}.describe` });
  });

  test("the backend calls its own function in a session of its own space, and is refused a session of any other", TAGS, async () => {
    const s = await ownSession(api);
    const answered = await api.call(M("agent.describe"), { text: "in its space", session_id: s.session_id });
    expect(answered).toMatchObject({ tag: FN_MARKER, received: { text: "in its space" }, session: s.session_id, via: "host" });
    // Not a turn, not in the conversation: the session says nothing of it.
    expect(api.text(s.session_id)).not.toContain(FN_MARKER);

    const elsewhere = await api.call("harnix.session.create", { instance: "main", project_root: api.project });
    const refused = await api.refused(M("agent.describe"), { text: "elsewhere", session_id: elsewhere.session_id });
    expect(refused, "a session of another space was let through").not.toBeNull();
    expect(refused.message, JSON.stringify(refused)).toContain("not a session of");
  });

  test("a person's /showcase-steps runs its command without a model call, and the backend's hook hears the turn settle", TAGS, async () => {
    const s = await ownSession(api);
    const { settled } = await runTurn(api, s, "/showcase-steps step 2", { timeout: 30_000 });
    expect(settled.params.outcome?.stop_reason).toBe("command_executed");
    expect(settled.params.outcome?.text).toContain(`${CMD_MARKER} step 2:`);
    expect(settled.params.result?.api_calls ?? 0).toBe(0);

    // The showcase keeps the last settled turn of its space it was told of, outcome and all.
    const deadline = Date.now() + 10_000;
    let last: any = null;
    for (; Date.now() < deadline; await sleep(100)) {
      last = (await api.call(M("state"))).last_turn_settled;
      if (last?.turn_id === settled.params.turn_id) break;
    }
    expect(last, JSON.stringify(last)).toMatchObject({ session_id: s.session_id, turn_id: settled.params.turn_id });
    expect(last.outcome?.stop_reason, JSON.stringify(last)).toBe("command_executed");
  });

  test("the model runs its command through RunExt: read-only, so nobody is asked", TAGS, async () => {
    const s = await ownSession(api, "app-runext");
    const { asks } = await runTurn(api, s, "Run showcase-steps step 1 through RunExt.", { decision: "deny" });
    expect(asks, "a read-only command was asked about").toEqual([]);
    const result = JSON.stringify(api.eventsOfKind("tool_result", s.session_id));
    expect(result).toContain(`${CMD_MARKER} step 1: echo`);
    const used = api.eventsOfKind("tool_use", s.session_id).map((e: any) => e.name);
    expect(used).toContain("RunExt");
  });
});
