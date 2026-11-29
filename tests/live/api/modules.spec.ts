/**
 * The module contract (concept §4.2), through a real application binary.
 *
 * A module's methods are rows in the authorization table with the
 * principals it declared: nothing is open by default, a device reaches only
 * what was declared for devices, and one module reaches another only by
 * name. A module that fails anywhere is disabled alone.
 */

import { REFUSED, METHOD_NOT_FOUND, INVALID_PARAMS } from "@harnix/core/protocol";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";

import { type Backend, type TestClient, connect, expect, sleep, test } from "@harnix/testkit";

import { moduleStatus, startTestApp } from "./testapp";

const TAGS = { tag: ["@feature:modules", "@layer:api"] };

let backend: Backend;
let api: TestClient;

test.beforeAll(async () => {
  backend = await startTestApp();
});
test.afterAll(async () => { await backend?.dispose(); });
test.beforeEach(async () => {
  api = await connect(backend);
});
test.afterEach(() => api?.close());

test("a method declared for devices answers a device", TAGS, async () => {
  const answer = await api.call("probe.echo", { text: "hello" });
  expect(answer.text).toBe("hello");
  expect(answer.from.kind).toBe("device");
});

test("its params are checked against its type", TAGS, async () => {
  const error = await api.refused("probe.echo", { nope: 1 });
  expect(error?.code).toBe(INVALID_PARAMS);
});

test("a method declared only for the kernel is refused to a device", TAGS, async () => {
  const error = await api.refused("probe.internal", {});
  expect(error?.code).toBe(REFUSED);
  const { methods } = await api.call("harnix.reachable");
  expect(methods).toContain("probe.echo");
  expect(methods).not.toContain("probe.internal");
  expect(methods).not.toContain("probe.for_peer");
});

test("one module reaches another only where it was named", TAGS, async () => {
  // peer → probe.for_peer: declared for Module(peer).
  const allowed = await api.call("peer.relay", { method: "probe.for_peer" });
  expect(allowed.caller).toEqual({ kind: "extension", id: "peer" });
  // peer → probe.internal: the kernel's only.
  const refused = await api.refused("peer.relay", { method: "probe.internal" });
  expect(refused?.code).toBe(REFUSED);
  // probe → probe.for_peer: declared for peer, not for probe itself.
  const self = await api.refused("probe.call", { method: "probe.for_peer", params: {} });
  expect(self?.code).toBe(REFUSED);
});

test("a module calls the kernel's methods through the same door", TAGS, async () => {
  const sessions = await api.call("probe.call", { method: "harnix.sessions.list", params: {} });
  expect(Array.isArray(sessions.sessions)).toBe(true);
  // And what the hub owns stays the hub's, for a module too.
  const turn = await api.refused("probe.call", { method: "engine.session.run_turn", params: {} });
  expect(turn?.code).toBe(REFUSED);
  // A device may not write a provider; the settings module was granted it,
  // this one was not.
  const provider = await api.refused("probe.call", { method: "engine.config.setProvider", params: {} });
  expect(provider?.code).toBe(REFUSED);
});

test("config comes from its section, secrets through the credential source", TAGS, async () => {
  const config = await api.call("probe.config");
  expect(config.greeting).toBe("hi there");
  expect(config.key).toEqual({ Ok: "12 chars" });
  expect(config.data_dir).toMatch(/ext[\\/]probe[\\/]data$/);
});

test("a failed start disables that module and nothing else", TAGS, async () => {
  const status = await moduleStatus(api, "fails-start");
  expect(status.enabled).toBe(false);
  expect(status.phase).toBe("start");
  expect(status.reason).toContain("on purpose");
  const error = await api.refused("fails-start.ping", {});
  expect(error?.code).toBe(METHOD_NOT_FOUND);
  // Everything registered after it is up.
  expect((await moduleStatus(api, "peer")).enabled).toBe(true);
});

test("a second module with a taken id is refused at registration", TAGS, async () => {
  const report = await api.call("harnix.diagnostics");
  const second = report.modules.find((m: any) => m.id === "probe" && m.version === "9.9.9");
  expect(second.enabled).toBe(false);
  expect(second.phase).toBe("registration");
  // The first one's method is still the first one's.
  expect((await api.call("probe.echo", { text: "x" })).text).toBe("x");
});

test("the diagnostics page says what is there and what is not", TAGS, async () => {
  const report = await api.call("harnix.diagnostics");
  expect(report.versions.ext_api).toBe(3);
  expect(report.versions.app.name).toBe("harnix-testapp");
  expect(report.versions.agix.version).toBeTruthy();
  // The engine's own account of itself, from `main`'s handshake: what it can do and its modules.
  expect(report.versions.agix.protocol_version).toBeTruthy();
  expect(typeof report.versions.agix.capabilities).toBe("object");
  expect(Array.isArray(report.versions.agix.modules)).toBe(true);
  const settings = report.modules.find((m: any) => m.id === "settings");
  expect(settings).toMatchObject({ trust: "origin", carrier: "native" });
  expect(settings.granted).toContain("engine.config.write");
  const probe = await moduleStatus(api, "probe");
  const echo = probe.methods.find((m: any) => m.name === "probe.echo");
  // A device's row is open to every extension and the kernel as well, each said once.
  expect(echo.principals).toEqual(["device", "kernel", "module:*"]);
  expect(echo.schema.required).toEqual(["text"]);
});

test("a topic hands a subscriber the current value, then every new one", TAGS, async () => {
  const first = await api.call("harnix.topics.subscribe", { topic: "probe.counter" });
  expect(first.value).toEqual({ n: 0 });
  await api.call("probe.bump");
  const pushed = await api.waitFor(
    (f) => f.method === "harnix.topic" && f.params.topic === "probe.counter" && f.params.value.n === 1,
    { describe: "the counter's new value" },
  );
  expect(pushed.params.value).toEqual({ n: 1 });
});

test("a parameterised topic is one value per parameter set", TAGS, async () => {
  const missing = await api.refused("harnix.topics.subscribe", { topic: "probe.job" });
  expect(missing?.code).toBe(INVALID_PARAMS);
  await api.call("harnix.topics.subscribe", { topic: "probe.job", params: { job_id: "a" } });
  await api.call("probe.bump", { job_id: "b" });
  await api.call("probe.bump", { job_id: "a" });
  const seen = await api.waitFor(
    (f) => f.method === "harnix.topic" && f.params.topic === "probe.job",
    { describe: "job a" },
  );
  expect(seen.params.params).toEqual({ job_id: "a" });
  expect(api.events.filter((f) => f.method === "harnix.topic" && f.params.params?.job_id === "b")).toEqual([]);
});

test("a topic declared for the kernel is not a device's to subscribe to", TAGS, async () => {
  const error = await api.refused("harnix.topics.subscribe", { topic: "probe.secret" });
  expect(error?.code).toBe(REFUSED);
  const unknown = await api.refused("harnix.topics.subscribe", { topic: "probe.nothing" });
  expect(unknown?.code).toBe(METHOD_NOT_FOUND);
  const { topics } = await api.call("harnix.reachable");
  expect(topics).toContain("probe.counter");
  expect(topics).not.toContain("probe.secret");
});

test("a module learns where the process listens, once it does", TAGS, async () => {
  // `lifecycle` writes down what `listen()` said during `start`, and what `listening()` said later.
  const dir = join(backend.state, "ext", "lifecycle", "data");
  const atStart = JSON.parse(readFileSync(join(dir, "listen-at-start.json"), "utf8"));
  expect(atStart.listen).toBeNull();
  let listen: any = null;
  for (let i = 0; i < 100 && !listen; i += 1) {
    if (existsSync(join(dir, "listen.json"))) listen = JSON.parse(readFileSync(join(dir, "listen.json"), "utf8"));
    else await sleep(50);
  }
  expect(listen?.url).toBe(backend.url);
  expect(listen.addrs).toContain(`127.0.0.1:${backend.port}`);
});
