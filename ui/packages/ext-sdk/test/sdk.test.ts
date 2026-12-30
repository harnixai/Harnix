/**
 * The SDK against its own mock host: what a page's tests would do, and what the shell relies on —
 * the hello, calls and their refusals, topics, the environment, sessions, the heartbeat, keys,
 * the auto-height reporter and modals closing themselves.
 */

import { readFileSync } from "node:fs";
import { resolve } from "node:path";

import { afterEach, describe, expect, it } from "vitest";

import { BridgeError, PROTOCOL, admits, connect, inDialog, shellKey, sizedToContent, type HarnixExt } from "../src/index.ts";
import { createMockHost, type MockHost } from "../src/mock.ts";

let open: { host: MockHost; ext: HarnixExt }[] = [];

async function connected(options: Parameters<typeof createMockHost>[0] = {}) {
  const host = createMockHost(options);
  const ext = await connect({ port: host.port, timeoutMs: 2000 });
  open.push({ host, ext });
  return { host, ext };
}

afterEach(() => {
  for (const { host, ext } of open) {
    ext.disconnect();
    host.close();
  }
  open = [];
});

const tick = () => new Promise((r) => setTimeout(r, 0));

describe("the bridge", () => {
  it("says hello and learns what it is", async () => {
    const { host, ext } = await connected({ ext: "acme.notes", point: "home.card", autoHeight: true, env: { theme: "dark", locale: "zh-CN" } });
    expect(PROTOCOL).toBe("harnix-ui-bridge@3");
    expect(host.requests[0]).toEqual({ method: "hello", params: { sdk: "0.1.0" } });
    expect(ext.surface).toMatchObject({ ext: "acme.notes", point: "home.card", autoHeight: true });
    expect(ext.env).toMatchObject({ theme: "dark", locale: "zh-CN", visible: true, modal: false });
  });

  it("calls its own methods, and is refused another's, with the reason", async () => {
    const { host, ext } = await connected({ methods: { "acme.notes.list": () => ({ notes: ["a"] }) }, calls: ["harnix.sessions.list"] });
    expect(await ext.call("acme.notes.list")).toEqual({ notes: ["a"] });
    const refused = await ext.call("packages.uninstall", { id: "acme.notes" }).catch((e: unknown) => e);
    expect(refused).toBeInstanceOf(BridgeError);
    expect((refused as BridgeError).code).toBe("refused");
    expect(host.refused.map((r) => r.name)).toEqual(["packages.uninstall"]);
    // A name in the calls goes through to the host (which has no such method here: a failure, not a refusal).
    const failed = (await ext.call("harnix.sessions.list").catch((e: unknown) => e)) as BridgeError;
    expect(failed.code).toBe("failed");
  });

  it("follows a topic until it unsubscribes, and is refused a topic not its own", async () => {
    const { host, ext } = await connected();
    const seen: unknown[] = [];
    const off = ext.subscribe("acme.notes.changed", {}, (v) => seen.push(v));
    await off.ready;
    host.publish("acme.notes.changed", { n: 1 });
    host.publish("acme.other.changed", { n: 9 });
    await tick();
    expect(seen).toEqual([{ n: 1 }]);
    off();
    await tick();
    host.publish("acme.notes.changed", { n: 2 });
    await tick();
    expect(seen).toEqual([{ n: 1 }]);
    expect(host.requests.some((r) => r.method === "unsubscribe")).toBe(true);
    const bad = ext.subscribe("harnix.sessions.status", {}, () => undefined);
    await expect(bad.ready).rejects.toMatchObject({ code: "refused" });
  });

  it("follows the environment and says what changed", async () => {
    const { host, ext } = await connected({ env: { tokens: { "--accent": "#2563eb" } } });
    const changes: string[][] = [];
    ext.onEnv((_env, changed) => changes.push(changed));
    host.setEnv({ theme: "dark", tokens: { "--accent": "#4f8cff" } });
    await tick();
    expect(ext.env.theme).toBe("dark");
    expect(ext.env.tokens["--accent"]).toBe("#4f8cff");
    expect(changes).toEqual([["theme", "tokens"]]);
  });

  it("knows its space's open session, and follows it", async () => {
    const { host, ext } = await connected({ current: { instance: "main", sessionId: "s1" } });
    expect(ext.session.current()).toEqual({ instance: "main", sessionId: "s1" });
    const seen: unknown[] = [];
    ext.session.onChange((c) => seen.push(c));
    host.setCurrent(null);
    await tick();
    expect(ext.session.current()).toBeNull();
    expect(seen).toEqual([null]);
  });

  it("answers the heartbeat", async () => {
    const { host } = await connected();
    expect(await host.ping()).toBe("pong");
  });

  it("asks the shell for its dialogs and answers what they answered", async () => {
    const { ext } = await connected({
      requests: {
        confirm: (p) => (p as { text: string }).text === "Delete it?",
        openModal: (p) => ({ opened: (p as { id: string }).id }),
      },
    });
    expect(await ext.confirm("Delete it?", { danger: true })).toBe(true);
    expect(await ext.confirm("Something else?")).toBe(false);
    expect(await ext.openModal("edit", { n: 1 })).toEqual({ opened: "edit" });
  });

  it("closes a modal with its result, and takes new params", async () => {
    const { host, ext } = await connected({ point: "modal", id: "edit", params: { n: 1 } });
    expect(ext.surface.params).toEqual({ n: 1 });
    const seen: unknown[] = [];
    ext.onParams((p) => seen.push(p));
    host.setParams({ n: 2 });
    await tick();
    expect(seen).toEqual([{ n: 2 }]);
    expect(ext.surface.params).toEqual({ n: 2 });
    ext.close({ saved: true });
    expect(await host.next("close")).toEqual({ result: { saved: true } });
  });

  it("uploads through the shell, the bytes moved over the port", async () => {
    let got: { name?: string; size?: number } = {};
    const { ext } = await connected({
      requests: {
        upload: (p) => {
          const { name, data } = p as { name: string; data: ArrayBuffer };
          got = { name, size: data.byteLength };
          return { path: `/uploads/${name}` };
        },
      },
    });
    const file = new File(["hello"], "note.txt", { type: "text/plain" });
    expect(await ext.upload(file)).toEqual({ path: "/uploads/note.txt" });
    expect(got).toEqual({ name: "note.txt", size: 5 });
  });

  it("rejects what is pending when it disconnects", async () => {
    const { ext } = await connected({ requests: { confirm: () => new Promise(() => undefined) } });
    const asked = ext.confirm("never answered");
    ext.disconnect();
    await expect(asked).rejects.toMatchObject({ code: "closed" });
  });
});

describe("keys", () => {
  const press = (key: string, init: KeyboardEventInit = {}) => {
    const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init });
    document.body.dispatchEvent(event);
    return event;
  };

  it("hands the shell its shortcuts, and keeps Escape the page's outside a dialog", async () => {
    const { host } = await connected({ point: "space" });
    const page: string[] = [];
    const listen = (e: KeyboardEvent) => page.push(e.key);
    window.addEventListener("keydown", listen);
    try {
      expect(press("k", { metaKey: true }).defaultPrevented).toBe(true);
      expect(press("Escape").defaultPrevented).toBe(false);
      expect(press("a").defaultPrevented).toBe(false);
      await tick();
      expect(host.events.filter((e) => e.name === "key").map((e) => (e.data as { key: string }).key)).toEqual(["k"]);
      expect(page).toEqual(["Escape", "a"]);
    } finally {
      window.removeEventListener("keydown", listen);
    }
  });

  it("hands over the keys the shell says it has now, and not the first three any more", async () => {
    const { host } = await connected({ point: "space" });
    host.setEnv({ keys: ["Ctrl+Alt+KeyJ", "Meta+Slash"] });
    await tick();
    expect(press("j", { code: "KeyJ", ctrlKey: true, altKey: true }).defaultPrevented).toBe(true);
    expect(press("/", { code: "Slash", metaKey: true }).defaultPrevented).toBe(true);
    expect(press("k", { code: "KeyK", metaKey: true }).defaultPrevented).toBe(false);
    await tick();
    expect(host.events.filter((e) => e.name === "key").map((e) => (e.data as { code: string }).code)).toEqual(["KeyJ", "Slash"]);
  });

  it("in a dialog, gives Escape to the shell and to nobody else", async () => {
    const { host } = await connected({ point: "modal", id: "edit" });
    const page: string[] = [];
    const listen = (e: KeyboardEvent) => page.push(e.key);
    document.addEventListener("keydown", listen);
    try {
      expect(press("Escape").defaultPrevented).toBe(true);
      await tick();
      expect(host.events.map((e) => e.name)).toContain("key");
      expect(page).toEqual([]);
    } finally {
      document.removeEventListener("keydown", listen);
    }
  });

  it("passes no key at all while a dialog of the shell is over the frame", async () => {
    const { host } = await connected({ point: "space" });
    host.setEnv({ modal: true });
    await tick();
    const page: string[] = [];
    const listen = (e: KeyboardEvent) => page.push(e.key);
    document.addEventListener("keydown", listen);
    try {
      press("a");
      press("Escape");
      press("k", { ctrlKey: true });
      await tick();
      expect(page).toEqual([]);
      expect(host.events.filter((e) => e.name === "key")).toEqual([]);
    } finally {
      document.removeEventListener("keydown", listen);
    }
  });

  it("knows which keys are the shell's", () => {
    const key = (k: string, mods: Partial<{ meta: boolean; ctrl: boolean; alt: boolean }> = {}) =>
      shellKey({ key: k, code: "", meta: false, ctrl: false, shift: false, alt: false, ...mods });
    expect(key("Escape")).toBe("escape");
    expect(key("K", { ctrl: true })).toBe("new");
    expect(key("\\", { meta: true })).toBe("sidebar");
    expect(key("/", { meta: true })).toBe("composer");
    expect(key("k")).toBeNull();
    expect(key("k", { meta: true, alt: true })).toBeNull();
    expect(inDialog("modal") && inDialog("settings.section") && !inDialog("space")).toBe(true);
  });
});

describe("what a frame may reach", () => {
  it("is its own names and its calls, nothing like them", () => {
    expect(admits("acme.notes", [], "acme.notes.list", false)).toBe(true);
    expect(admits("acme.notes", [], "acme.notesx.list", false)).toBe(false);
    expect(admits("acme.notes", ["harnix.sessions.list"], "harnix.sessions.list", false)).toBe(true);
    expect(admits("acme.notes", ["harnix.sessions.list"], "harnix.sessions.list", true)).toBe(false);
    expect(admits("acme.notes", ["topic:harnix.session.tasks"], "harnix.session.tasks", true)).toBe(true);
  });

  it("is what the calls list, as a method or as a topic, and the server narrows the rest", () => {
    expect(admits("acme.notes", ["topic:harnix.sessions.status"], "harnix.sessions.status", true)).toBe(true);
    expect(admits("acme.notes", ["topic:harnix.sessions.status"], "harnix.sessions.status", false)).toBe(false);
    expect(admits("acme.notes", [], "packages.list", false)).toBe(false);
  });
});

describe("the rule Rust holds too", () => {
  it("agrees with the shared vectors (crates/pkg/tests/vectors/admits.json)", () => {
    // vitest runs in the package directory.
    const file = resolve(process.cwd(), "../../../crates/pkg/tests/vectors/admits.json");
    const { cases } = JSON.parse(readFileSync(file, "utf8")) as {
      cases: { ext: string; calls: string[]; name: string; topic: boolean; admits: boolean }[];
    };
    expect(cases.length).toBeGreaterThanOrEqual(10);
    for (const c of cases) expect(admits(c.ext, c.calls, c.name, c.topic), JSON.stringify(c)).toBe(c.admits);
  });
});

describe("the auto-height reporter", () => {
  it("reports the content's height when the shell sizes the frame to it", async () => {
    const { host } = await connected({ point: "home.card", autoHeight: true });
    const reported = (await host.next("resize")) as { height: number };
    expect(typeof reported.height).toBe("number");
  });
});

describe("the right sidebar", () => {
  it("opens a resource or a tab by the shell's request, and answers the tab", async () => {
    const { host, ext } = await connected();
    expect(await ext.sidebar.openResource("harnix-resource://file/a.md", { params: { line: 3 } })).toBe("tab-1");
    expect(await ext.sidebar.openTab("acme.notes.board", { revealIfOpened: false })).toBe("tab-1");
    const sent = host.requests.filter((r) => r.method.startsWith("sidebar."));
    expect(sent).toEqual([
      { method: "sidebar.openResource", params: { address: "harnix-resource://file/a.md", options: { params: { line: 3 } } } },
      { method: "sidebar.openTab", params: { kind: "acme.notes.board", options: { revealIfOpened: false } } },
    ]);
  });

  it("has no details.open or details.show any more", async () => {
    const { ext } = await connected();
    expect("details" in ext).toBe(false);
  });
});

describe("where a frame is sized to its content", () => {
  it("is a card, a section, a dialog and a panel on another extension's page; a place's own is filled", () => {
    for (const point of ["home.card", "settings.section", "modal", "harnix-app.home.panels"]) expect(sizedToContent(point)).toBe(true);
    for (const point of ["space", "space.tab", "details.panel", "sidebar.tab", "conversation.view"]) expect(sizedToContent(point)).toBe(false);
  });
});

it("hands off the newest cold navigation once and cancels obsolete lookups", async () => {
  const { host, ext } = await connected();
  host.navigate({ revision: 1 });
  host.navigate({ revision: 2 });
  await host.ping();
  const seen: number[] = [];
  const signals: AbortSignal[] = [];
  const off = ext.spaces.onNavigate(({ location, signal }) => {
    seen.push(Number(location.revision));
    signals.push(signal);
  });
  expect(seen).toEqual([2]);
  host.navigate({ revision: 3 });
  await host.ping();
  expect(signals.map(s => s.aborted)).toEqual([true, false]);
  host.navigate(null);
  await host.ping();
  expect(signals[1]?.aborted).toBe(true);
  off();
  ext.spaces.onNavigate(() => seen.push(4));
  await ext.spaces.switch("acme.notes", { location: { object: "A" } });
  await ext.spaces.switch("acme.notes");
  expect(host.requests.slice(-2).map(r => r.params)).toEqual([{ space: "acme.notes", location: { object: "A" } }, { space: "acme.notes" }]);
  expect(seen).toEqual([2, 3]);
});
