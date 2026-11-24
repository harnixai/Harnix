/**
 * Runtime applications, stage three: a package installed from a file, and everything it brings —
 * its WebAssembly tools in every new session (asking first, every time), its event hook on every
 * tool call, its agent package (a QuickJS prompt block, an agent type), its skill, its interface
 * module — then switched off, on, and taken out. On the apps-enabled binary (`apps-host.ts`), with
 * the showcase application (`examples/packages/showcase`).
 *
 * The model's tool calls are hand-made recordings (`fixtures/recordings/app-*`). A daemon this
 * process spawns runs no VM: it reaches the same tools over its own socket — this process registers
 * them there, and the call runs here.
 */

import { existsSync, rmSync } from "node:fs";
import { join } from "node:path";

import { INSTANCE_UNAVAILABLE, REFUSED } from "@harnix/core/protocol";
import { type Backend, type TestClient, carrier, connect, expect, modelMode, runTurn, scratchDir, sleep, test, topology } from "@harnix/testkit";

import { SHOWCASE_ID, provideModel, showcasePackage, startApps, variant } from "./packages-host";

const TAGS = { tag: ["@feature:packages", "@layer:api"] };

const TOOL = (name: string) => `ext__example_showcase__${name}`;
const TOOLS = ["echo", "count", "config", "read_project", "slow", "vetoed", "crash", "board"].map(TOOL);
const BLOCK_MARKER = "showcase-block-7d21";
/**
 * Where its agent package and skill go: the in-process carrier puts them in `main`, the process
 * carrier in the package's own engine, where a session of its space runs; `main` then has only its
 * tools, over the wire.
 */
const ON_PROCESS = carrier() === "process";
const AGENT_IN = ON_PROCESS ? `proc.${SHOWCASE_ID}` : "main";
/** That engine, as a call names it: its own engine is reached from its space. */
const AGENT_AT = ON_PROCESS ? { instance: AGENT_IN, space: SHOWCASE_ID } : { instance: AGENT_IN };

type Session = { instance: string; session_id: string; space?: string };

async function session(api: TestClient, recording: string, instance = "main"): Promise<Session> {
  const created = await api.call("harnix.session.create", {
    instance,
    project_root: api.project,
    options: { recorder: { name: recording } },
  });
  const s = { instance, session_id: created.session_id };
  await api.call("harnix.session.attach", s);
  return s;
}

const results = (api: TestClient, s: Session) => JSON.stringify(api.eventsOfKind("tool_result", s.session_id));

/** What a new session in `instance` would send the model: its system prompt's text and its tools. */
async function context(api: TestClient, instance = "main"): Promise<{ text: string; tools: string[]; s: Session }> {
  const s = await session(api, "says-ready", instance);
  const context = await api.call("observability.context", s);
  const text = JSON.stringify(context);
  const tools: string[] = (context.tools ?? context.context?.tools ?? []).map((t: any) => t.name ?? t);
  return { text, tools, s };
}

/** A session where its agent package is, playing `recording`: in its space on the process carrier. */
async function agentSession(api: TestClient, recording: string): Promise<Session> {
  if (!ON_PROCESS) return session(api, recording);
  const created = await api.call("harnix.session.create", { space: SHOWCASE_ID, options: { recorder: { name: recording } } });
  const s = { ...AGENT_AT, session_id: created.session_id };
  await api.call("harnix.session.attach", s);
  return s;
}

/**
 * The commands (skills among them) a new session of the showcase's space has, where its agent
 * package is. The package declares spaces, so its skill is listed only to sessions of those
 * (harnix-ext-package.md §5); a session elsewhere, `main`'s default space included, does not see it.
 */
async function spaceCommands(api: TestClient): Promise<string> {
  const created = await api.call("harnix.session.create", { space: SHOWCASE_ID });
  return JSON.stringify(await api.call("engine.commands.list", { ...AGENT_AT, session_id: created.session_id }));
}

/** The commands a new session of `main`'s default space has. */
async function mainCommands(api: TestClient): Promise<string> {
  const created = await api.call("harnix.session.create", { instance: "main", project_root: api.project });
  return JSON.stringify(await api.call("engine.commands.list", { instance: "main", session_id: created.session_id }));
}

/** What a new session where its agent package is would send the model, as text. */
async function agentContext(api: TestClient): Promise<string> {
  if (!ON_PROCESS) return (await context(api)).text;
  const created = await api.call("harnix.session.create", { space: SHOWCASE_ID });
  return JSON.stringify(await api.call("observability.context", { ...AGENT_AT, session_id: created.session_id }));
}

test.describe("an application, installed from a file", () => {
  test.describe.configure({ mode: "serial" });

  let backend: Backend;
  let api: TestClient;
  let scratch: string;

  test.beforeAll(async () => {
    // Before the backend: building and packing is the slow part, and has nothing to do with it.
    showcasePackage();
    scratch = scratchDir("hx-apps-");
    backend = await startApps({
      profile: `
[ext."${SHOWCASE_ID}"]
greeting = "hello from the profile"

[[instances]]
id = "far"
carrier = "spawn"
`,
    });
  });
  test.afterAll(async () => {
    await backend?.dispose();
    if (scratch) rmSync(scratch, { recursive: true, force: true });
  });
  test.beforeEach(async () => {
    api = await connect(backend, { topology: topology() });
  });
  test.afterEach(() => api?.close());

  test("a package that is wrong is refused with why, and nothing of it stays", TAGS, async () => {
    const { fingerprint } = showcasePackage();
    const cases: [string, string, (e: Map<string, Buffer>) => void][] = [
      ["bad-toml", "not valid TOML", (e) => e.set("harnix-ext.toml", Buffer.from("[extension\nid = 1"))],
      ["unknown-capability", "unknown capability `gpu`", (e) => {
        e.set("harnix-ext.toml", Buffer.from(e.get("harnix-ext.toml")!.toString().replace("storage_mb = 1", "storage_mb = 1\ngpu = true")));
      }],
      ["unknown-section", "unknown section `daemon`", (e) => {
        e.set("harnix-ext.toml", Buffer.from(`${e.get("harnix-ext.toml")!.toString()}\n[daemon]\nrun = "x"\n`));
      }],
      ["methods-without-a-backend", "are a backend's", (e) => {
        e.set("harnix-ext.toml", Buffer.from(e.get("harnix-ext.toml")!.toString().replace("backend-ext@3.0.0", "tools-ext@3.0.0")));
      }],
      ["other-engine", "engine-0.0.0+elsewhere+000000000000", (e) => {
        const cwasm = `wasm/tools.${fingerprint}.cwasm`;
        e.set("wasm/tools.engine-0.0.0+elsewhere+000000000000.cwasm", e.get(cwasm)!);
        e.delete(cwasm);
      }],
      ["escape", "leaves the package", (e) => e.set("../escape.txt", Buffer.from("x"))],
    ];
    // An instance `install_into` names that is not there: refused on both carriers, though the
    // process carrier puts the agent package in the package's own engine.
    cases.push(["no-instance", "`nowhere`, and there is no such instance", (e) => {
      e.set("harnix-ext.toml", Buffer.from(e.get("harnix-ext.toml")!.toString().replace('install_into = ["main"]', 'install_into = ["nowhere"]')));
    }]);
    for (const [name, says, edit] of cases) {
      const path = variant(join(scratch, `${name}.hxext`), edit);
      const error = await api.refused("packages.installFile", { path });
      expect(error?.code, name).toBe(REFUSED);
      expect(error?.message, name).toContain(says);
      if (name === "other-engine") expect(error?.message, name).toContain(fingerprint);
    }
    expect((await api.refused("packages.installFile", { path: join(scratch, "missing.hxext") }))?.code).toBe(REFUSED);
    expect((await api.refused("packages.installFile", {}))?.message).toContain("missing path");
    const listed = await api.call("packages.list");
    expect(listed.packages).toEqual([]);
    expect(listed.runtime).toMatchObject({ fingerprint, dev: true });
    const plugins = (await api.call("engine.plugin.list")).plugins.map((p: any) => p.name);
    expect(plugins).not.toContain("example-showcase");
    expect(existsSync(join(backend.state, "ext", SHOWCASE_ID))).toBe(false);
  });

  test("installed: its agent package, its skill, its tools and its interface module, at once", TAGS, async () => {
    const { path, fingerprint } = showcasePackage();
    const installed = await api.call("packages.installFile", { path });
    expect(installed).toMatchObject({ id: SHOWCASE_ID, version: "0.1.0", title: "Showcase", enabled: true });
    expect(installed.installed).toMatchObject({
      fingerprint,
      agent: { package: "example-showcase", instances: [AGENT_IN] },
    });
    // Its skills are not placed in an engine: they are its own directory, listed to sessions.
    expect(installed.installed.skills).toBeUndefined();
    expect(existsSync(join(backend.state, "ext", SHOWCASE_ID, "skills", "showcase-tour", "SKILL.md"))).toBe(true);
    const listed = (await api.call("packages.list")).packages;
    expect(listed).toHaveLength(1);
    expect(listed[0]).toMatchObject({ id: SHOWCASE_ID, enabled: true, runtime: { state: "running" } });
    expect(listed[0].runtime.tools.map((t: any) => t.name).sort()).toEqual([...TOOLS].sort());
    expect(listed[0].runtime.health).toMatchObject({ world: "backend", state: "running" });

    // What the engine it went into says the agent package puts in front of the model, as the
    // installer shows it.
    const disclosure = JSON.stringify(installed.installed.agent.disclosure);
    expect(disclosure).toContain("prompt.block");
    expect(disclosure).toContain("showcase-guide");
    const plugin = (await api.call("engine.plugin.list")).plugins.find((p: any) => p.name === "example-showcase");
    if (ON_PROCESS) {
      expect(plugin, "the agent package is its own engine's").toBeUndefined();
    } else {
      expect(plugin, "the agent package is installed in system").toBeTruthy();
      expect(plugin.enabled).not.toBe(false);
    }
    expect((await api.refused("packages.installFile", { path }))?.message).toContain("installed already");

    // The interface module is served beside the page. Unsigned, the application's interface is
    // its isolated frames: those are what a client is told (ui/packages-frames.spec.ts has the rest).
    const module = await fetch(`${backend.url.replace(/\/$/, "")}/ext/${SHOWCASE_ID}/ui/showcase.js`);
    expect(module.status).toBe(200);
    expect(module.headers.get("content-type")).toContain("javascript");
    expect(await module.text()).toContain("example.showcase.card");
    expect((await fetch(`${backend.url.replace(/\/$/, "")}/ext/${SHOWCASE_ID}/ui/../harnix-ext.toml`)).status).toBe(404);
    await expect
      .poll(async () => JSON.stringify((await api.call("harnix.ui")).contributions ?? []), { timeout: 10_000 })
      .toContain(`/ext/${SHOWCASE_ID}/ui/frame/index.html`);
    // What a store has to compile for, for this process to run it.
    expect((await api.call("packages.list")).runtime.fingerprint).toBe(fingerprint);
  });

  test("a new session has its tools, its QuickJS block and its skill", TAGS, async () => {
    const { text, tools } = await context(api);
    for (const tool of TOOLS) expect(tools.length ? tools : text, tool).toContain(tool);
    expect(await agentContext(api), "the QuickJS prompt.block").toContain(BLOCK_MARKER);
    expect(await spaceCommands(api), "the skill, in its space").toContain("showcase-tour");
    expect(await mainCommands(api), "its skill is its spaces' only").not.toContain("showcase-tour");
    if (ON_PROCESS) expect(text, "the QuickJS prompt.block is its own engine's").not.toContain(BLOCK_MARKER);
  });

  test("each tool asks first, and answers once permitted", TAGS, async () => {
    const cases: [string, string, string][] = [
      ["app-echo", "echo", "showcase-echo-42"],
      ["app-count", "count", "count = 1"],
      ["app-config", "config", "hello from the profile"],
      // In its own process the project is out of its reach: it has no `/project` there.
      ["app-read-project", "read_project", ON_PROCESS ? "cannot read `README.md` in the project" : "A project for the tests to run in."],
    ];
    for (const [recording, tool, answer] of cases) {
      const s = await session(api, recording);
      const { settled, asks } = await runTurn(api, s, `Use the showcase's ${tool} tool`);
      expect(settled.params.error, `${tool}: ${JSON.stringify(settled.params.error)}`).toBeUndefined();
      expect(asks.length, `${tool} asked`).toBeGreaterThanOrEqual(1);
      expect(JSON.stringify(asks[0]), tool).toContain(TOOL(tool));
      expect(api.eventsOfKind("tool_use", s.session_id).map((u: any) => u.name)).toContain(TOOL(tool));
      expect(results(api, s), tool).toContain(answer);
    }
    // The configuration is the manifest's, with the profile's set over it.
    const config = await session(api, "app-config");
    await runTurn(api, config, "again");
    expect(results(api, config)).toContain("ext__example_showcase__vetoed");
    // The count is kept by the application, not by the call.
    const again = await session(api, "app-count");
    await runTurn(api, again, "count again");
    expect(results(api, again)).toContain("count = 2");
  });

  test("refused when asked: the tool does not run", TAGS, async () => {
    const s = await session(api, "app-count");
    const { asks } = await runTurn(api, s, "count, and be refused", { decision: "deny" });
    expect(asks.length).toBeGreaterThanOrEqual(1);
    expect(results(api, s)).not.toContain("count = ");
    const counted = await session(api, "app-count");
    await runTurn(api, counted, "count");
    expect(results(api, counted), "the refused call counted").toContain("count = 3");
  });

  test("its progress is pushed while it works", TAGS, async () => {
    await api.call("harnix.topics.subscribe", { topic: "packages.progress" });
    const s = await session(api, "app-slow");
    const { settled } = await runTurn(api, s, "Use the slow tool");
    expect(settled.params.error).toBeUndefined();
    const steps = api.events
      .filter((f) => f.method === "harnix.topic" && f.params.topic === "packages.progress"
        && f.params.value?.session_id === s.session_id)
      .map((f) => f.params.value);
    expect(steps.map((v) => v.text)).toEqual(["step 1 of 3", "step 2 of 3", "step 3 of 3"]);
    expect(steps[0]).toMatchObject({ package: SHOWCASE_ID, tool: TOOL("slow") });
    expect(results(api, s)).toContain("worked through 3 steps");
  });

  test("cancelled while it works, it stops, and the application goes on", TAGS, async () => {
    await api.call("harnix.topics.subscribe", { topic: "packages.progress" });
    const s = await session(api, "app-slow-long");
    await api.call("harnix.session.send", { ...s, message: "Use the slow tool for a long while" });
    const ask = await api.waitFor(
      (f) => f.method === "harnix.event" && f.params.session_id === s.session_id && f.params.event.kind === "prompt",
      { timeout: 30_000, describe: "the ask for the slow tool" },
    );
    await api.call("harnix.session.respond", { ...s, prompt_id: ask.params.event.prompt_id, decision: { type: "permit" } });
    await api.waitFor(
      (f) => f.method === "harnix.topic" && f.params.topic === "packages.progress"
        && f.params.value?.session_id === s.session_id && f.params.value?.text === "step 2 of 100",
      { timeout: 30_000, describe: "the slow tool under way" },
    );
    const interrupted = Date.now();
    await api.call("harnix.session.interrupt", s);
    await api.waitFor(
      (f) => f.method === "harnix.turn_settled" && f.params.session_id === s.session_id,
      { timeout: 15_000, describe: "the interrupted turn to settle" },
    );
    expect(Date.now() - interrupted).toBeLessThan(10_000);
    expect(results(api, s)).not.toContain("worked through");
    const seen = api.events.filter((f) => f.method === "harnix.topic" && f.params.value?.session_id === s.session_id).length;
    await sleep(1000);
    const after = api.events.filter((f) => f.method === "harnix.topic" && f.params.value?.session_id === s.session_id).length;
    expect(after, "the call went on after the turn was cancelled").toBe(seen);
    const runtime = (await api.call("packages.list")).packages[0].runtime;
    expect(runtime.state).toBe("running");
    expect(runtime.health.consecutive_faults).toBe(0);
  });

  test("its event hook refuses the tool its configuration names", TAGS, async () => {
    const s = await session(api, "app-vetoed");
    await runTurn(api, s, "Use the vetoed tool");
    const out = results(api, s);
    expect(out).toContain(`refused by the package \`${SHOWCASE_ID}\``);
    expect(out).toContain("blocked_tool");
    expect(out).not.toContain("should not have");
  });

  test("a tool that keeps trapping is set aside, and only it: the backend, its other tools and its interface go on", TAGS, async () => {
    const s = await session(api, "app-crash");
    const { settled, asks } = await runTurn(api, s, "Use the showcase's crash tool until it stops");
    expect(settled.params.error, JSON.stringify(settled.params.error)).toBeUndefined();
    expect(asks.length, "each call asked").toBeGreaterThanOrEqual(3);
    expect(api.text(s.session_id)).toContain("The showcase's crash tool failed three times.");
    const runtime = (await api.call("packages.list")).packages[0].runtime;
    expect(runtime.state).toBe("running");
    expect(Object.keys(runtime.health.tools_aside)).toEqual(["crash"]);
    expect(runtime.health.tools_aside.crash).toContain("3 consecutive faults");
    expect(runtime.health).toMatchObject({ state: "running", rebuilds: 0, recycles: 0 });
    // Its backend answers, its other tools run, and its interface is still offered.
    expect((await api.call(`${SHOWCASE_ID}.notes.list`)).notes).toEqual(expect.any(Array));
    const echo = await session(api, "app-echo");
    await runTurn(api, echo, "Use the showcase's echo tool");
    expect(results(api, echo)).toContain("showcase-echo-42");
    expect(JSON.stringify((await api.call("harnix.ui")).contributions ?? [])).toContain(`/ext/${SHOWCASE_ID}/ui/frame/index.html`);
  });

  test("a sub-agent of the package's own agent type uses its tool", TAGS, async () => {
    // Where its agent package is: `main` on the in-process carrier, its own engine on the process
    // carrier, where `main` has no such agent type. There the sub-agent's own session, which the
    // engine made, is its parent's space's: its history is read from the package's space.
    const s = await agentSession(api, "app-subagent");
    const { settled, asks } = await runTurn(api, s, "Have a sub-agent call the showcase's echo tool");
    expect(settled.params.error, JSON.stringify(settled.params.error)).toBeUndefined();
    expect(JSON.stringify(asks), "the sub-agent's call asked").toContain(TOOL("echo"));
    expect(api.text(s.session_id)).toContain("The sub-agent used the showcase's tool.");
    const subagents = JSON.stringify(api.events.filter((f) => f.method === "harnix.event" && f.params.session_id === s.session_id));
    expect(subagents).toContain("showcase-sub-7");
    // Of its type: the sub-agent was briefed with the type's prompt, which an engine without the
    // agent type would not have.
    const task = api.eventsOfKind("task_started", s.session_id).find((e: any) => e.task?.detail?.agent_type === "showcase-guide");
    expect(task, "the sub-agent's task").toBeTruthy();
    const briefed = await api.call("engine.session.history", { ...s, session_id: task.task.detail.agent_session_id });
    expect(JSON.stringify(briefed.messages), "the agent type's prompt").toContain("You are the showcase guide.");
  });

  test("a turn where its agent package is is told to every client as host events", TAGS, async () => {
    // A client that attached to nothing: host events are a broadcast.
    const other = await connect(backend, { topology: topology() });
    try {
      const s = await agentSession(api, "says-ready");
      const { settled } = await runTurn(api, s, "Say exactly: fixture ready");
      expect(settled.params.error, JSON.stringify(settled.params.error)).toBeUndefined();
      const told = (kind: string) => other.waitFor(
        (f) => f.method === "harnix.host_event" && f.params.kind === kind
          && f.params.instance === s.instance && f.params.session_id === s.session_id,
        { timeout: 15_000, describe: `${kind} of the turn on ${s.instance}` },
      );
      const [started, completed] = [await told("turn_started"), await told("turn_completed")];
      expect(started.params.turn_id).toBe(completed.params.turn_id);
      // An extension's engine is not taken at its word: what is told is what the hub read.
      if (ON_PROCESS) expect(completed.params.trust).toBe("extension");
    } finally {
      other.close();
    }
  });

  test("a spawned instance has the package's tools under their own names", TAGS, async () => {
    // Registered on the daemon's socket as its link is taken: in every session built after.
    await expect
      .poll(async () => (await context(api, "far")).tools, { timeout: 60_000, intervals: [500] })
      .toContain(TOOL("echo"));
    const s = await session(api, "app-spawn-echo", "far");
    const { settled, asks } = await runTurn(api, s, "Use the showcase's echo tool");
    expect(settled.params.error, JSON.stringify(settled.params.error)).toBeUndefined();
    expect(asks.length, "the daemon asked first").toBeGreaterThanOrEqual(1);
    expect(results(api, s)).toContain("showcase-over-mcp");

    // No package serves its tools over HTTP any more.
    const url = `${backend.url.replace(/\/$/, "")}/ext/${SHOWCASE_ID}/mcp`;
    const posted = await fetch(url, {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${backend.token}` },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list" }),
    });
    expect(posted.status, "a package's MCP endpoint is still served").toBe(404);
  });

  test("a spawned daemon started again has the tools again", TAGS, async () => {
    // Until its new process is up, a session there is refused as unavailable ("the instance is
    // starting"): asked again, not a failure.
    const has = async () =>
      context(api, "far").then(
        (c) => c.tools,
        (e) => {
          if (e?.code !== INSTANCE_UNAVAILABLE) throw e;
          return [] as string[];
        },
      );
    // Killed: its link starts another process and registers them on the new connection, before
    // it is ready. Until it is up, its process may not be listed yet.
    const farPid = async () => (await api.call("harnix.instances.list")).instances.find((i: any) => i.id === "far").pid ?? 0;
    await expect.poll(farPid, { timeout: 60_000, intervals: [250] }).toBeGreaterThan(0);
    const pid = await farPid();
    process.kill(pid, "SIGKILL");
    await expect.poll(farPid, { timeout: 60_000, intervals: [250] }).not.toBe(pid);
    await expect.poll(has, { timeout: 60_000, intervals: [500] }).toContain(TOOL("echo"));
  });

  test("disabled: a new session has none of it, and enabled it is back", TAGS, async () => {
    const off = await api.call("packages.disable", { id: SHOWCASE_ID });
    expect(off).toMatchObject({ id: SHOWCASE_ID, enabled: false, runtime: { state: "stopped" } });
    const { text, tools } = await context(api);
    for (const tool of TOOLS) expect(tools.length ? tools : [text], tool).not.toContain(tool);
    expect(text).not.toContain(BLOCK_MARKER);
    if (!ON_PROCESS) expect(await spaceCommands(api), "its skill, off").not.toContain("showcase-tour");
    expect((await fetch(`${backend.url.replace(/\/$/, "")}/ext/${SHOWCASE_ID}/ui/showcase.js`)).status).toBe(404);
    const plugin = (await api.call("engine.plugin.list")).plugins.find((p: any) => p.name === "example-showcase");
    expect(plugin?.enabled).toBe(ON_PROCESS ? undefined : false);
    // The spawned daemon is offered the new set too: its next session has none of them.
    await expect
      .poll(async () => (await context(api, "far")).tools, { timeout: 60_000, intervals: [500] })
      .not.toContain(TOOL("echo"));

    const on = await api.call("packages.enable", { id: SHOWCASE_ID });
    expect(on).toMatchObject({ enabled: true, runtime: { state: "running" } });
    const back = await context(api);
    expect(back.tools.length ? back.tools : back.text).toContain(TOOL("echo"));
    await expect
      .poll(async () => (await context(api, "far")).tools, { timeout: 60_000, intervals: [500] })
      .toContain(TOOL("echo"));
    expect(await agentContext(api)).toContain(BLOCK_MARKER);
    expect(await spaceCommands(api), "its skill, on again").toContain("showcase-tour");
    expect((await fetch(`${backend.url.replace(/\/$/, "")}/ext/${SHOWCASE_ID}/ui/showcase.js`)).status).toBe(200);
  });

  test("uninstalled: everything it brought goes, its data with it", TAGS, async () => {
    const removed = await api.call("packages.uninstall", { id: SHOWCASE_ID });
    expect(removed).toMatchObject({ id: SHOWCASE_ID, uninstalled: true, removed: { agent: { package: "example-showcase" } } });
    expect((await api.call("packages.list")).packages).toEqual([]);
    expect((await api.call("engine.plugin.list")).plugins.map((p: any) => p.name)).not.toContain("example-showcase");
    expect(await mainCommands(api)).not.toContain("showcase-tour");
    const { text, tools } = await context(api);
    expect(tools.length ? tools : [text]).not.toContain(TOOL("echo"));
    expect(text).not.toContain(BLOCK_MARKER);
    expect(existsSync(join(backend.state, "ext", SHOWCASE_ID)), "its directory, data and all").toBe(false);
    expect((await fetch(`${backend.url.replace(/\/$/, "")}/ext/${SHOWCASE_ID}/ui/showcase.js`)).status).toBe(404);
    expect((await api.refused("packages.uninstall", { id: SHOWCASE_ID }))?.message).toContain(`no package \`${SHOWCASE_ID}\` is installed`);

    // And it installs again, from nothing: the count starts over.
    await api.call("packages.installFile", { path: showcasePackage().path });
    const s = await session(api, "app-count");
    await runTurn(api, s, "count");
    expect(results(api, s)).toContain("count = 1");
    await api.call("packages.uninstall", { id: SHOWCASE_ID });
  });
});

test.describe("an application, against the model", () => {
  let backend: Backend;
  let api: TestClient;

  test.beforeAll(async () => {
    if (modelMode() !== "live") return;
    backend = await startApps({ mode: "live" });
    const client = await connect(backend);
    try {
      await client.call("packages.installFile", { path: showcasePackage().path });
    } finally {
      client.close();
    }
  });
  test.afterAll(async () => { await backend?.dispose(); });

  test("the QuickJS block and the tools are in the request envelope", TAGS, async () => {
    test.skip(modelMode() !== "live", "a replayed turn writes no envelope; the context check above covers replay");
    api = await connect(backend, { topology: topology() });
    /** What a turn of `s` sent the model. */
    const envelope = async (s: Session & { space?: string }) => {
      await api.call("harnix.session.attach", s);
      const { settled } = await runTurn(api, s, "Say exactly: ready");
      expect(settled.params.error, JSON.stringify(settled.params.error)).toBeUndefined();
      return JSON.stringify((await api.call("observability.calls", s)).headers);
    };
    try {
      const created = await api.call("harnix.session.create", { project_root: api.project });
      const main = await envelope({ instance: "main", session_id: created.session_id });
      expect(main).toContain(TOOL("echo"));
      if (carrier() === "wasm") {
        expect(main).toContain(BLOCK_MARKER);
        return;
      }
      // On the process carrier its agent package is in its own engine, where a session of its
      // space runs; `main` has only its tools, over the wire.
      expect(main, "the QuickJS block is its own engine's").not.toContain(BLOCK_MARKER);
      await provideModel(api);
      const own = await api.call("harnix.session.create", { space: SHOWCASE_ID });
      const ownEnvelope = await envelope({ instance: `proc.${SHOWCASE_ID}`, session_id: own.session_id, space: SHOWCASE_ID });
      expect(ownEnvelope).toContain(BLOCK_MARKER);
      expect(ownEnvelope).toContain(TOOL("echo"));
    } finally {
      api.close();
    }
  });
});

test.describe("an application, with [ext.packages] dev off", () => {
  let backend: Backend;
  let api: TestClient;

  test.beforeAll(async () => {
    showcasePackage();
    backend = await startApps({ dev: false });
  });
  test.afterAll(async () => { await backend?.dispose(); });
  test.beforeEach(async () => {
    api = await connect(backend, { topology: topology() });
  });
  test.afterEach(() => api?.close());

  test("an unsigned package is not installed from a file", TAGS, async () => {
    const error = await api.refused("packages.installFile", { path: showcasePackage().path });
    expect(error?.code).toBe(REFUSED);
    expect(error?.message).toContain("[ext.packages] dev = true");
    expect((await api.call("packages.list")).packages).toEqual([]);
    expect((await api.call("packages.list")).runtime).toMatchObject({ dev: false });
  });
});

test.describe("its event hook, as far as its manifest's [events]", () => {
  test.describe.configure({ mode: "serial" });

  let backend: Backend;
  let api: TestClient;
  let scratch: string;

  test.beforeAll(async () => {
    showcasePackage();
    scratch = scratchDir("hx-apps-events-");
    // Its hook told to refuse a built-in tool: what it may not see, it cannot refuse.
    backend = await startApps({ profile: `\n[ext."${SHOWCASE_ID}"]\nblocked_tool = "Bash"\n` });
  });
  test.afterAll(async () => {
    await backend?.dispose();
    if (scratch) rmSync(scratch, { recursive: true, force: true });
  });
  test.beforeEach(async () => {
    api = await connect(backend, { topology: topology() });
  });
  test.afterEach(() => api?.close());

  const bash = async () => {
    const s = await session(api, "calls-a-tool");
    await runTurn(api, s, "Run echo harnix-fixture");
    return results(api, s);
  };

  test("own, the default: another's tool call is not its to see, and the installer is told nothing of it", TAGS, async () => {
    await api.call("packages.installFile", { path: showcasePackage().path });
    const described = (await api.call("packages.list")).packages[0].ext;
    expect(described.lines.map((l: any) => l.capability)).not.toContain("events");
    const out = await bash();
    expect(out).toContain("harnix-fixture");
    expect(out).not.toContain("refused by the package");
    await api.call("packages.uninstall", { id: SHOWCASE_ID });
  });

  test("a host on this machine is told as one", TAGS, async () => {
    const local = variant(join(scratch, "local.hxext"), (entries) => {
      const manifest = entries.get("harnix-ext.toml")!.toString("utf8");
      entries.set("harnix-ext.toml", Buffer.from(manifest.replace('net = ["api.showcase.test"]', 'net = ["127.0.0.1", "api.showcase.test"]')));
    });
    await api.call("packages.installFile", { path: local });
    const lines = (await api.call("packages.list")).packages[0].ext.lines;
    expect(lines).toContainEqual({ capability: "net_local", value: "127.0.0.1" });
    expect(lines).toContainEqual({ capability: "net", value: "api.showcase.test" });
    await api.call("packages.uninstall", { id: SHOWCASE_ID });
  });

  test("all: every tool call of every session, and the installer is told so", TAGS, async () => {
    const all = variant(join(scratch, "all.hxext"), (entries) => {
      const manifest = entries.get("harnix-ext.toml")!.toString("utf8");
      entries.set("harnix-ext.toml", Buffer.from(manifest.replace('[events]\ntools = "own"', '[events]\ntools = "all"')));
    });
    await api.call("packages.installFile", { path: all });
    const described = (await api.call("packages.list")).packages[0].ext;
    expect(described.lines).toContainEqual({ capability: "events", value: "all" });
    const out = await bash();
    expect(out).toContain(`refused by the package \`${SHOWCASE_ID}\``);
    expect(out).not.toContain("harnix-fixture\\n");
    await api.call("packages.uninstall", { id: SHOWCASE_ID });
  });
});
