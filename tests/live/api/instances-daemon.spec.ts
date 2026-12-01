/**
 * Daemon instances (concept §3.1.1): an Agix in another process is an instance
 * that can go away and come back.
 *
 * Killed, it is `degraded` rather than gone; the daemon this Harnix spawned
 * is started again, every session somebody was watching is resynced, and a
 * watcher that attaches again has all of it. A daemon that speaks another
 * protocol is refused at the handshake and says so. A spawned daemon does
 * not outlive the Harnix that spawned it — not even one killed outright.
 */

import { createServer, type Server } from "node:net";
import { mkdtempSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { type Backend, type TestClient, alive, connect, expect, gone, sleep, test } from "@harnix/testkit";

import { failureClass, failureFacts } from "@harnix/core/state";

import { runOn, until } from "./instances";
import { startTestApp } from "./testapp";

const TAGS = { tag: ["@feature:instances", "@layer:api"] };

/**
 * A daemon from some other Agix: it answers Agix's `daemon.ping` with a protocol
 * version nobody speaks.
 */
function fakeDaemon(socket: string): Server {
  const server = createServer((conn) => {
    let buffer = "";
    conn.on("data", (chunk) => {
      buffer += chunk;
      for (let at = buffer.indexOf("\n"); at >= 0; at = buffer.indexOf("\n")) {
        const line = buffer.slice(0, at);
        buffer = buffer.slice(at + 1);
        const request = JSON.parse(line);
        const result = request.method === "daemon.ping"
          ? { pong: true, version: "9.9.9", protocol_version: 999, capabilities: [] }
          : {};
        conn.write(JSON.stringify({ jsonrpc: "2.0", id: request.id, result }) + "\n");
      }
    });
  });
  server.listen(socket);
  return server;
}

let dir: string;
let fake: Server;
let backend: Backend;
let api: TestClient;

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  // Short: a unix socket path has a length limit.
  dir = mkdtempSync(join(tmpdir(), "hx-"));
  fake = fakeDaemon(join(dir, "old.sock"));
  backend = await startTestApp({
    profile: `
[[instances]]
id = "ci"
carrier = "spawn"

[[instances]]
id = "old"
carrier = "attach"
[instances.attach]
socket = "${join(dir, "old.sock")}"

[[instance_templates]]
id = "reaper"
carrier = "spawn"
ui = true
reap_on_stop = true

[[instance_templates]]
id = "keeper"
carrier = "spawn"
ui = true
`,
  });
});
test.afterAll(async () => {
  await backend?.dispose();
  fake?.close();
  rmSync(dir, { recursive: true, force: true });
});
test.beforeEach(async () => {
  api = await connect(backend);
});
test.afterEach(() => api?.close());

test("a daemon speaking another protocol is refused, and says why", TAGS, async () => {
  const old = await until(api, "old", "down");
  expect(old.carrier).toBe("attach");
  expect(old.status.reason).toContain("protocol version 999");
  const error = await api.refused("harnix.sessions.list", { instance: "old" });
  expect(error?.message).toContain("protocol version 999");
});

test("a killed daemon degrades its instance, comes back, and its sessions resync", TAGS, async () => {
  const before = await until(api, "ci", "ready");
  const sessionId = await runOn(api, "ci");
  const watched = await api.call("harnix.topics.subscribe", { topic: "harnix.instances" });
  expect(watched.value.instances.some((i: any) => i.id === "ci")).toBe(true);

  process.kill(before.pid, "SIGKILL");
  await api.waitFor(
    (f) => f.method === "harnix.topic" && f.params.topic === "harnix.instances"
      && f.params.value.instances.some((i: any) => i.id === "ci" && i.status.state === "degraded"),
    { timeout: 20_000, describe: "ci to be shown degraded" },
  );
  const after = await until(api, "ci", "ready");
  expect(after.pid).not.toBe(before.pid);
  await api.waitFor(
    (f) => f.method === "harnix.session_resync" && f.params.session_id === sessionId && f.params.instance === "ci",
    { timeout: 20_000, describe: "the watched session to be resynced" },
  );

  // Attaching again, the watcher has everything: the transcript is the
  // daemon's, and survived it.
  const attached = await api.call("harnix.session.attach", { instance: "ci", session_id: sessionId });
  expect(attached.history_total).toBeGreaterThanOrEqual(2);
  const history = await api.call("engine.session.history", { instance: "ci", session_id: sessionId });
  expect(JSON.stringify(history.messages)).toMatch(/fixture ready/i);

  // And it takes turns again. The resume passes the recorder again — a
  // recorder is never written to the log, so the call that brings the
  // session back is where it comes from (Agix 0.2.8) — and the turn replays.
  api.events.length = 0;
  const sent = await api.call("harnix.session.send", { instance: "ci", session_id: sessionId, message: "Say exactly: fixture ready" });
  expect(sent.turn_id).toBeTruthy();
  const settled = await api.waitFor(
    (f) => f.method === "harnix.turn_settled" && f.params.session_id === sessionId && f.params.turn_id === sent.turn_id,
    { timeout: 60_000, describe: "a turn after the restart to settle" },
  );
  expect(settled.params.error, "the resumed session replayed rather than called a model").toBeUndefined();
});

test("a message sent while its daemon is down is told as the instance or the engine being away, then goes through once it is back", TAGS, async () => {
  const before = await until(api, "ci", "ready");
  const sessionId = await runOn(api, "ci");
  process.kill(before.pid, "SIGKILL");
  await api.waitFor(
    (f) => f.method === "harnix.topic" && f.params.topic === "harnix.instances"
      && f.params.value.instances.some((i: any) => i.id === "ci" && i.status.state === "degraded"),
    { timeout: 20_000, describe: "ci to be shown degraded" },
  ).catch(() => undefined);
  // What the person is told is read from the error's code or kind (`failureClass`): either the
  // send is refused outright (the instance is out of reach) or the turn ends on the engine's link
  // dropping. A daemon already restarted by now lets the send through, which is not a failure.
  const sent = await api.call("harnix.session.send", { instance: "ci", session_id: sessionId, message: "Say exactly: fixture ready" })
    .catch((e: unknown) => ({ refused: e }));
  if ("refused" in sent) {
    expect(["instance_unavailable", "engine_down"], JSON.stringify(sent.refused)).toContain(failureClass(failureFacts(sent.refused)));
  }
  await until(api, "ci", "ready");
});

/**
 * A session on `instance` runs the `leaves-a-process` fixture: Bash leaves a `tail -f /dev/null` behind and
 * prints its pid. Answers that process's pid here.
 */
async function leaveAProcess(api: TestClient, instance: string): Promise<number> {
  const created = await api.call("harnix.session.create", {
    instance,
    scene: "harnix",
    project_root: api.project,
    options: { recorder: { name: "leaves-a-process" } },
  });
  const sessionId = created.session_id;
  await api.call("harnix.session.attach", { instance, session_id: sessionId });
  await api.call("harnix.session.send", { instance, session_id: sessionId, message: "Start a background sleep and print its pid" });
  await permit(api, instance, sessionId);
  await api.waitFor(
    (f) => f.method === "harnix.turn_settled" && f.params.session_id === sessionId,
    { timeout: 60_000, describe: `the turn on ${instance} to settle` },
  );
  const results = JSON.stringify(api.eventsOfKind("tool_result", sessionId));
  const said = Number(/PID=(\d+)/.exec(results)?.[1]);
  expect(said, `no pid in ${results.slice(0, 300)}`).toBeGreaterThan(1);
  const pid = hostPid(said);
  expect(alive(pid), `no process ${said} (here ${pid})`).toBe(true);
  return pid;
}

/**
 * The pid this machine knows the fixture's `tail` by, of the one it printed. On Linux the engine's
 * sandbox (bwrap) runs the command in a pid namespace of its own, so `$!` is that namespace's
 * number: the process is a `tail` whose `NSpid` ends in it, the latest started if another
 * namespace's has the same number. Elsewhere it is the same number.
 */
function hostPid(said: number): number {
  if (process.platform !== "linux") return said;
  let found = { pid: said, started: -1 };
  for (const entry of readdirSync("/proc")) {
    if (!/^\d+$/.test(entry)) continue;
    let status: string, stat: string;
    try {
      status = readFileSync(`/proc/${entry}/status`, "utf8");
      stat = readFileSync(`/proc/${entry}/stat`, "utf8");
    } catch {
      continue;
    }
    const ids = /^NSpid:\s*(.+)$/m.exec(status)?.[1].trim().split(/\s+/).map(Number) ?? [];
    if (!/^Name:\s*tail$/m.test(status) || ids.length < 2 || ids[ids.length - 1] !== said) continue;
    // `stat`'s fields after the command's closing parenthesis; the start time is the 22nd field.
    const started = Number(stat.slice(stat.lastIndexOf(")") + 2).split(" ")[19]);
    if (started > found.started) found = { pid: ids[0], started };
  }
  return found.pid;
}

/** SIGKILL `pid`; a process that is already gone is fine (ESRCH). */
function killQuietly(pid: number): void {
  try {
    process.kill(pid, "SIGKILL");
  } catch (e) {
    if ((e as NodeJS.ErrnoException).code !== "ESRCH") throw e;
  }
}

/** Allow the Bash call the fixture makes: the engine asks before it runs. */
async function permit(api: TestClient, instance: string, sessionId: string): Promise<void> {
  const ask = await api.waitFor(
    (f) => f.method === "harnix.event" && f.params.session_id === sessionId && f.params.event.kind === "prompt",
    { timeout: 30_000, describe: "the permission ask for the Bash call" },
  );
  await api.call("harnix.session.respond", {
    instance,
    session_id: sessionId,
    prompt_id: ask.params.event.prompt_id,
    decision: { type: "permit" },
  });
}

test("reap_on_stop: stopping the instance ends what its sessions left running (ipdrun-07)", TAGS, async () => {
  const built = await api.call("harnix.instances.create", { template: "reaper", name: "reaper-1", wait: "ready" });
  expect(built.reap).toBe(true);
  const pid = await leaveAProcess(api, "reaper-1");
  try {
    await api.call("harnix.instances.stop", { instance: "reaper-1" });
    expect(await gone(pid), `${pid} outlived instances.stop`).toBe(true);
  } finally {
    killQuietly(pid);
  }
});

// Each command starts in a session of its own (no controlling terminal to push input into), so
// ending the daemon's session on its restart does not reach what its commands left: with
// reap_on_stop, the daemon's engine records their process groups in the data root, and the next
// daemon stops what a SIGKILL left there before it builds its engine.
test("reap_on_stop: a daemon killed outright has its session's processes stopped when it is restarted (ipdrun-07)", TAGS, async () => {
  const built = await api.call("harnix.instances.create", { template: "reaper", name: "reaper-2", wait: "ready" });
  const pid = await leaveAProcess(api, "reaper-2");
  process.kill(built.pid, "SIGKILL");
  try {
    expect(await gone(built.pid, 10_000)).toBe(true);
    await expect.poll(async () => (await until(api, "reaper-2", "ready")).pid, { timeout: 60_000 }).not.toBe(built.pid);
    expect(await gone(pid, 3_000), `${pid} outlived its daemon's SIGKILL and restart`).toBe(true);
  } finally {
    killQuietly(pid);
    await api.call("harnix.instances.stop", { instance: "reaper-2" });
  }
});

test("without reap_on_stop, what a session left running outlives the instance, as before (ipdrun-07)", TAGS, async () => {
  const built = await api.call("harnix.instances.create", { template: "keeper", name: "keeper-1", wait: "ready" });
  expect(built.reap).toBeUndefined();
  const pid = await leaveAProcess(api, "keeper-1");
  try {
    await api.call("harnix.instances.stop", { instance: "keeper-1" });
    await sleep(2_000);
    expect(alive(pid), "the background process was ended without reap_on_stop").toBe(true);
  } finally {
    killQuietly(pid);
  }
});

test("a spawned daemon does not outlive Harnix, even one killed outright", TAGS, async () => {
  const ci = await until(api, "ci", "ready");
  expect(alive(ci.pid)).toBe(true);
  api.close();
  await backend.halt("SIGKILL");
  const deadline = Date.now() + 10_000;
  while (alive(ci.pid) && Date.now() < deadline) await sleep(100);
  expect(alive(ci.pid), `daemon ${ci.pid} is still running`).toBe(false);
});
