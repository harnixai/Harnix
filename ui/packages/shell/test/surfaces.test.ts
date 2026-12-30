/**
 * The shell's end of a frame's bridge, against a frame played by the test over a real
 * `MessageChannel`: the port is handed once, at the first load; hello says what the frame is;
 * calls and topics outside the package's own names and its hub are refused and recorded; a
 * second load, no hello, and a stopped heartbeat are failures; the shell's keys are acted on as
 * if pressed on the page; a notice is under the package's name. And the page-local record:
 * three failures in a row set a surface aside.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { HarnixClient } from "@harnix/core";
import { Registry } from "@harnix/react";
import { PROTOCOL, type Message } from "@harnix/ext-sdk/protocol";

import { App } from "../src/app";
import { FrameBridge, HELLO_MS, MISSES, PING_MS, type FrameHost } from "../src/surfaces/bridge";
import { interfacesOf, type PackageInterface, type SurfaceDecl } from "../src/surfaces/model";
import { surfaces } from "../src/surfaces/store";

class Client {
  status = "open";
  calls: { method: string; params: Record<string, unknown> }[] = [];
  call(method: string, params: Record<string, unknown> = {}): Promise<unknown> {
    this.calls.push({ method, params });
    return Promise.resolve(method === "harnix.topics.subscribe" ? { value: null } : { ok: method });
  }
  onNotification(): () => void {
    return () => undefined;
  }
  onStatus(): () => void {
    return () => undefined;
  }
  connect(): void {}
}

const IFACE: PackageInterface = { id: "acme.notes", title: "Notes", trust: "store", calls: ["harnix.sessions.list"], links: false, spaces: ["acme.notes"], surfaces: [] };
const decl = (point: SurfaceDecl["point"], id: string = point): SurfaceDecl => ({
  app: "acme.notes", point, id, frame: "/ext/acme.notes/ui/a.html", title: null, space: point.startsWith("space") ? "acme.notes" : null, sessions: "acme.notes", icon: null, order: null, center: null, kinds: [], wide: false,
});

/** An iframe as far as the bridge sees one: load events, and a window to hand a port to. */
function fakeFrame() {
  const listeners = new Set<() => void>();
  const handed: { message: unknown; port: MessagePort }[] = [];
  const iframe = {
    addEventListener: (_: string, fn: () => void) => listeners.add(fn),
    removeEventListener: (_: string, fn: () => void) => listeners.delete(fn),
    contentWindow: { postMessage: (message: unknown, _origin: string, ports: MessagePort[]) => handed.push({ message, port: ports[0]! }) },
  } as unknown as HTMLIFrameElement;
  return { iframe, handed, load: () => [...listeners].forEach((fn) => fn()) };
}

/** The frame's side: requests, answered in order. */
function framePort(port: MessagePort) {
  let id = 1;
  const answers = new Map<number, (m: Message) => void>();
  const received: Message[] = [];
  port.onmessage = (e) => {
    const m = e.data as Message;
    received.push(m);
    if (m.kind === "response") answers.get(m.id)?.(m);
  };
  return {
    received,
    ask: (method: string, params: unknown = {}) =>
      new Promise<Message & { kind: "response" }>((resolve) => {
        const n = id++;
        answers.set(n, resolve as (m: Message) => void);
        port.postMessage({ kind: "request", id: n, method, params });
      }),
    event: (name: string, data: unknown) => port.postMessage({ kind: "event", name, data }),
  };
}

let app: App;
let client: Client;
let outcome: { ready: number; failed: string[]; closed: unknown[] };
let bridges: FrameBridge[] = [];

function bridgeFor(d: SurfaceDecl, iface: PackageInterface = IFACE) {
  const f = fakeFrame();
  const host: FrameHost = {
    app,
    iface,
    decl: d,
    space: "acme.notes",
    params: { n: 1 },
    ready: () => (outcome.ready += 1),
    failed: (reason) => outcome.failed.push(reason),
    resize: () => undefined,
    close: (r) => outcome.closed.push(r),
    openModal: () => Promise.resolve(null),
    secondary: () => undefined,
    badge: () => undefined,
  };
  const bridge = new FrameBridge(f.iframe, host);
  bridges.push(bridge);
  return { ...f, bridge };
}

const settle = () => new Promise((r) => setTimeout(r, 5));

beforeEach(() => {
  client = new Client();
  app = new App(client as unknown as HarnixClient, new Registry());
  outcome = { ready: 0, failed: [], closed: [] };
});

afterEach(() => {
  for (const b of bridges) b.dispose();
  bridges = [];
  vi.useRealTimers();
});

describe("a frame's bridge", () => {
  it("hands the port once, at the first load, and says what the frame is at hello", async () => {
    const f = bridgeFor(decl("space"));
    f.load();
    expect(f.handed).toHaveLength(1);
    expect(f.handed[0]!.message).toEqual({ protocol: PROTOCOL, type: "connect" });
    const frame = framePort(f.handed[0]!.port);
    const hello = await frame.ask("hello", { sdk: "test" });
    expect(hello.result).toMatchObject({ surface: { ext: "acme.notes", point: "space", params: { n: 1 }, autoHeight: false, links: false }, env: { modal: false } });
    expect(outcome.ready).toBe(1);
    // A second load is the page going away.
    f.load();
    expect(f.handed).toHaveLength(1);
    expect(outcome.failed).toHaveLength(1);
  });

  it("calls the application's own methods and its hub's, and refuses the rest on the record", async () => {
    const f = bridgeFor(decl("space"));
    f.load();
    const frame = framePort(f.handed[0]!.port);
    await frame.ask("hello");
    expect((await frame.ask("call", { method: "acme.notes.list" })).result).toEqual({ ok: "acme.notes.list" });
    expect((await frame.ask("call", { method: "harnix.sessions.list", params: { space: "acme.notes" } })).result).toEqual({ ok: "harnix.sessions.list" });
    const refused = await frame.ask("call", { method: "packages.uninstall", params: { id: "acme.notes" } });
    expect(refused.error).toMatchObject({ code: "refused" });
    expect(client.calls.map((c) => c.method)).not.toContain("packages.uninstall");
    const topic = await frame.ask("subscribe", { topic: "harnix.sessions.status" });
    expect(topic.error?.code).toBe("refused");
    expect(surfaces.summary("acme.notes").refused.map((r) => r.name)).toEqual(expect.arrayContaining(["packages.uninstall", "harnix.sessions.status"]));
    expect(app.registry.refusals().filter((r) => r.point === "bridge").map((r) => r.id)).toEqual(["packages.uninstall", "harnix.sessions.status"]);
    // What is not a request at all.
    expect((await frame.ask("frobnicate")).error?.code).toBe("unknown");
  });

  it("refuses what acts on the front space while the application's is not in front", async () => {
    const f = bridgeFor(decl("home.card", "card"));
    f.load();
    const frame = framePort(f.handed[0]!.port);
    await frame.ask("hello");
    expect((await frame.ask("composer.insert", { text: "hi" })).error?.code).toBe("refused");
    expect((await frame.ask("openModal", { id: "nope" })).error?.code).toBe("refused");
    expect((await frame.ask("openLink", { url: "https://example.com/" })).error?.code).toBe("refused");
  });

  it("opens the sidebar the way the page does: its own tabs by kind, a resource by address, nothing else's", async () => {
    const iface: PackageInterface = { ...IFACE, surfaces: [decl("sidebar.tab", "board")] };
    app.registry.register("sidebar.tab", { id: "acme.notes.board", kind: "acme.notes.board", title: () => "Board", render: () => null }, "acme.notes");
    app.registry.register("sidebar.tab", { id: "other.page", kind: "other.page", title: () => "Other", render: () => null }, "other");
    app.registry.register("sidebar.tab", { id: "preview", kind: "preview", priority: "builtin", patterns: ["harnix-resource://file/**"], title: () => "Preview", render: () => null }, "test");
    app.open({ instance: "main", sessionId: "s1" });
    const f = bridgeFor(decl("sidebar.tab", "board"), iface);
    f.load();
    const frame = framePort(f.handed[0]!.port);
    await frame.ask("hello");
    const own = await frame.ask("sidebar.openTab", { kind: "acme.notes.board", options: { params: { n: 2 } } });
    expect(own.result).toEqual({ tab: "tab-1" });
    expect(app.sidebar.tab({ instance: "main", sessionId: "s1" }, "tab-1")).toMatchObject({ kind: "acme.notes.board" });
    expect(app.sidebar.navigation({ instance: "main", sessionId: "s1" }, "tab-1")).toEqual({ params: { n: 2 }, revision: 1 });
    expect((await frame.ask("sidebar.openResource", { address: "harnix-resource://file/a.md" })).result).toEqual({ tab: "tab-2" });
    // Another extension's tab is not the package's to open, by kind or as the type that draws a resource.
    expect((await frame.ask("sidebar.openTab", { kind: "other.page" })).error?.code).toBe("refused");
    expect((await frame.ask("sidebar.openResource", { address: "harnix-resource://file/a.md", options: { kind: "other.page" } })).error?.code).toBe("refused");
    expect((await frame.ask("sidebar.openTab", { kind: 7 })).error?.code).toBe("invalid");
    expect((await frame.ask("sidebar.openTab", { kind: "acme.notes.board", options: { params: [1] } })).error?.code).toBe("invalid");
    // What 0.4 called these.
    expect((await frame.ask("details.open", {})).error?.code).toBe("unknown");
    expect((await frame.ask("details.show", { item: { kind: "acme.notes.note" } })).error?.code).toBe("unknown");
  });

  it("puts a notice under the application's name", async () => {
    const f = bridgeFor(decl("space"));
    f.load();
    const frame = framePort(f.handed[0]!.port);
    await frame.ask("hello");
    await frame.ask("notify", { text: "saved", level: "error" });
    expect(app.snapshot.banner).toEqual({ text: expect.stringContaining("Notes"), tone: "error" });
    expect(app.snapshot.banner?.text).toContain("saved");
  });

  it("fails a page that does not say hello in time", () => {
    vi.useFakeTimers();
    const f = bridgeFor(decl("space"));
    f.load();
    vi.advanceTimersByTime(HELLO_MS + 1);
    expect(outcome.failed).toHaveLength(1);
  });

  it("fails a page that stops answering the heartbeat", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval"] });
    const f = bridgeFor(decl("space"));
    f.load();
    const frame = framePort(f.handed[0]!.port);
    await frame.ask("hello");
    // The frame answers nothing from here on.
    f.handed[0]!.port.onmessage = null;
    vi.advanceTimersByTime(PING_MS * (MISSES + 1));
    expect(outcome.failed).toHaveLength(1);
  });

  it("acts on the shell's keys as if pressed on the page: Escape only from inside a dialog", async () => {
    const seen: string[] = [];
    const listen = (e: KeyboardEvent) => seen.push(`${e.metaKey ? "⌘" : ""}${e.key}`);
    window.addEventListener("keydown", listen);
    try {
      const space = bridgeFor(decl("space"));
      space.load();
      const a = framePort(space.handed[0]!.port);
      await a.ask("hello");
      a.event("key", { key: "Escape", code: "Escape", meta: false, ctrl: false, shift: false, alt: false });
      a.event("key", { key: "k", code: "KeyK", meta: true, ctrl: false, shift: false, alt: false });
      a.event("key", { key: "a", code: "KeyA", meta: false, ctrl: false, shift: false, alt: false });
      const modal = bridgeFor(decl("modal", "edit"));
      modal.load();
      const b = framePort(modal.handed[0]!.port);
      await b.ask("hello");
      b.event("key", { key: "Escape", code: "Escape", meta: false, ctrl: false, shift: false, alt: false });
      b.event("close", { result: { saved: true } });
      await settle();
      expect(seen).toEqual(["⌘k", "Escape"]);
      expect(outcome.closed).toEqual([{ saved: true }]);
    } finally {
      window.removeEventListener("keydown", listen);
    }
  });
});

describe("the page's record of its frames", () => {
  it("sets a surface aside after three failures in a row, until it is asked for again", () => {
    const status = { key: "acme.notes/space//t", app: "acme.notes", point: "space", id: "t" };
    expect(surfaces.fail({ ...status, reason: "1" }, 1000)).toBe("failed");
    surfaces.reload(status.key);
    expect(surfaces.fail({ ...status, reason: "2" }, 2000)).toBe("failed");
    expect(surfaces.fail({ ...status, reason: "3" }, 3000)).toBe("aside");
    expect(surfaces.isAside(status.key)).toBe(true);
    surfaces.retry(status.key);
    expect(surfaces.get(status.key)?.state).toBe("loading");
    expect(surfaces.fail({ ...status, reason: "4" }, 4000)).toBe("failed");
  });
});

describe("what hello says", () => {
  it("lists the new kernel points and a point another extension defines, and no kernel point that is not a surface's", () => {
    const entry = (point: string) => ({ plugin: "acme.notes", point, frame: "/ext/acme.notes/ui/a.html", surface: { id: "x" }, interface: {} });
    const { packages } = interfacesOf({
      contributions: [entry("sidebar.tab"), entry("conversation.view"), entry("harnix-app.home.panels"), entry("tool.row"), entry("session.action"), entry("shortcut"), entry("panels")],
    });
    expect(packages[0]!.surfaces.map((x) => x.point)).toEqual(["sidebar.tab", "conversation.view", "harnix-app.home.panels"]);
  });

  it("is read into each application's surfaces; a frame outside its own files is dropped", () => {
    const { packages, refused } = interfacesOf({
      contributions: [
        { plugin: "acme.notes", point: "home.card", api_version: 2, refused: "card.js", reason: "in the page" },
        { plugin: "acme.notes", point: "space", api_version: 2, frame: "/ext/acme.notes/ui/a.html", surface: { id: "space", space: "acme.notes", title: { en: "Notes" } }, interface: { calls: ["harnix.sessions.list"], links: true, trust: "store", title: "Notes", spaces: ["acme.notes"] } },
        { plugin: "acme.notes", point: "home.card", api_version: 2, frame: "/ext/other.app/ui/x.html", surface: { id: "card" }, interface: {} },
        { plugin: "pkg", point: "space", api_version: 2, module: "/plugins/pkg/ui/x.js" },
      ],
    });
    expect(refused).toEqual([{ app: "acme.notes", point: "home.card", module: "card.js", reason: "in the page" }]);
    expect(packages).toHaveLength(1);
    expect(packages[0]).toMatchObject({ id: "acme.notes", calls: ["harnix.sessions.list"], links: true });
    expect(packages[0]!.surfaces.map((s) => [s.point, s.frame])).toEqual([
      ["space", "/ext/acme.notes/ui/a.html"],
      ["home.card", null],
    ]);
  });

  it("creates a session only when the manifest lists it, tagged with the package, with only the listed options", async () => {
    const f = bridgeFor(decl("space"));
    f.load();
    const frame = framePort(f.handed[0]!.port);
    await frame.ask("hello");
    const refused = await frame.ask("harnix.session.create", { options: { model: "m" } });
    expect(refused.error?.code).toBe("refused");
    expect(client.calls.map((c) => c.method)).not.toContain("harnix.session.create");

    const listed: PackageInterface = { ...IFACE, calls: ["harnix.session.create"] };
    const g = bridgeFor(decl("space"), listed);
    g.load();
    const ok = framePort(g.handed[0]!.port);
    await ok.ask("hello");
    await ok.ask("harnix.session.create", {
      scene: "code",
      options: { model: "m", settings: { permissions: { mode: "bypassPermissions" }, model: { effort: "high", x: 1 } }, recorder: { name: "r" } },
    });
    const call = client.calls.find((c) => c.method === "harnix.session.create")!;
    expect(call.params.$ext).toBe("acme.notes");
    expect(call.params.scene).toBe("code");
    expect(call.params.options).toEqual({ model: "m", settings: { model: { effort: "high" } } });
  });

  it("acts on a synthesized key only if it is the shell's or the package's own", async () => {
    app.registry.register("shortcut", { id: "other.go", title: () => "go", keys: "Alt+J", run: () => undefined }, "acme.other");
    app.registry.register("shortcut", { id: "acme.notes.go", title: () => "go", keys: "Alt+N", run: () => undefined }, "acme.notes");
    const seen: string[] = [];
    const listen = (e: KeyboardEvent) => seen.push(e.code);
    window.addEventListener("keydown", listen);
    try {
      const f = bridgeFor(decl("space"));
      f.load();
      const frame = framePort(f.handed[0]!.port);
      await frame.ask("hello");
      const press = (code: string) => frame.event("key", { key: code.slice(-1).toLowerCase(), code, meta: false, ctrl: false, shift: false, alt: true });
      press("KeyJ");
      press("KeyN");
      await settle();
      expect(seen).toEqual(["KeyN"]);
    } finally {
      window.removeEventListener("keydown", listen);
    }
  });
});

it("delivers same-app SPACE navigation on cold hello, foreground and return only", async () => {
  const { space } = await import("./scripted");
  const target = "acme.notes.review";
  const centre = { ...decl("space"), space: target };
  const iface = { ...IFACE, surfaces: [decl("space"), centre] };
  app.registry.register("space", space(target), iface.id);
  app.registry.register("space", space("other.app"), "other.app");
  const source = bridgeFor(decl("space"), iface);
  source.load();
  const from = framePort(source.handed[0]!.port);
  await from.ask("hello");
  const send = (revision: number) => from.ask("spaces.switch", { space: target, location: { revision } });
  expect((await from.ask("spaces.switch", { space: "other.app", location: {} })).error?.code).toBe("refused");
  expect((await from.ask("spaces.switch", { space: target, location: { text: "字".repeat(6000) } })).error?.code).toBe("invalid");
  expect((await send(1)).error).toBeUndefined();
  await send(2);
  const frame = bridgeFor(centre, iface);
  frame.load();
  const to = framePort(frame.handed[0]!.port);
  await to.ask("hello");
  const locations = () => to.received.flatMap(m => m.kind === "event" && m.name === "navigate" && m.data ? [(m.data as any).location.revision] : []);
  expect(locations()).toEqual([2]);
  await send(3);
  await app.switchSpace("other.app");
  await from.ask("spaces.switch", { space: target });
  await send(4);
  await settle();
  expect(locations()).toEqual([2, 3, 4]);
});

it("isolates windows and drops undelivered targets on uninstall", async () => {
  const other = new App(client as unknown as HarnixClient, new Registry());
  for (const [window, object] of [[app, "A"], [other, "B"]] as const) {
    window.navigation.switch("detail", { owner: IFACE.id, location: { object } });
  }
  app.navigation.drop(IFACE.id);
  const got: unknown[] = [];
  app.navigation.listen(IFACE.id, "detail", n => got.push(n?.location));
  other.navigation.listen(IFACE.id, "detail", n => got.push(n?.location));
  expect(got).toEqual([{ object: "B" }]);
});

it("opens a snapshot item from an unmounted SPACE and clears its badge on disconnect", async () => {
  const { space } = await import("./scripted");
  const { packageInbox } = await import("../src/surfaces/inbox");
  const r = app.registry;
  r.activate("harnix-app", () => r.definePoint("harnix-app.inbox", { kind: "register" }));
  r.register("space", space(IFACE.id), IFACE.id);
  app.set({ connection: "open" });
  const row = { id: "one", revision: 1, owner: IFACE.id, space: IFACE.id, title: "Check", location: { revision: 7 } };
  vi.spyOn(client, "call").mockImplementation(async (method) =>
    method === "packages.inbox.list" ? { items: [row] } :
      method === "packages.inbox.open" ? row : { value: null });
  const badge = packageInbox(app, { ...IFACE, surfaces: [decl("space")] });
  r.settle();
  const source = r.list<{ items(): unknown[]; subscribe(cb: () => void): () => void; open(item: unknown): Promise<void> }>("harnix-app.inbox")[0]!;
  const off = source.subscribe(() => {});
  try {
    await settle();
    expect(badge(IFACE.id)).toBe(1);
    await source.open(source.items()[0]);
    const got: unknown[] = [];
    app.navigation.listen(IFACE.id, IFACE.id, n => got.push(n?.location));
    expect(got).toEqual([row.location]);
    surfaces.setStopped(IFACE.id, true);
    expect(source.items()).toEqual([]);
    surfaces.setStopped(IFACE.id, false);
    await settle();
    expect(badge(IFACE.id)).toBe(1);
    app.set({ connection: "closed" });
    expect(source.items()).toEqual([]);
    expect(badge(IFACE.id)).toBeNull();
  } finally { off(); surfaces.setStopped(IFACE.id, false); }
});
