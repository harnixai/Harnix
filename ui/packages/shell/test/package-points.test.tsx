/**
 * What a store package's manifest reaches in the shell without running its code: its surfaces on
 * the right sidebar, the centre and another extension's page (only where the definer said it
 * accepts them), and its declared session actions and shortcuts.
 */

import { describe, expect, it } from "vitest";
import { Registry, type ActionTarget } from "@harnix/react";

import { registerInline } from "../src/inline/index";
import type { RuntimePackage } from "../src/inline/packages";
import { followSurfaces } from "../src/surfaces/register";
import { openSurface } from "../src/surfaces/register";
import { scriptedApp, tick } from "./scripted";

const iface = { calls: [], links: false, trust: "store", title: "Notes", spaces: ["acme.notes"] };
const entry = (point: string, surface: Record<string, unknown>) => ({ plugin: "acme.notes", point, api_version: 4, frame: "/ext/acme.notes/ui/a.html", surface, interface: iface });

describe("a package's surfaces on more points", () => {
  it("become a sidebar tab type with a guide entry, and a view of the centre in the package's own spaces", async () => {
    const { app } = scriptedApp();
    await followSurfaces(app, {
      contributions: [
        entry("space", { id: "space", space: "acme.notes", title: { en: "Notes" } }),
        entry("sidebar.tab", { id: "board", title: { en: "Board" }, icon: "file", order: 5 }),
        entry("conversation.view", { id: "conversation.view", title: { en: "Trace" }, order: 30 }),
      ],
    });
    const tabs = app.registry.at("sidebar.tab");
    expect(tabs.map((t) => [t.id, t.kind, t.owner, t.title()])).toEqual([["acme.notes.board", "acme.notes.board", "acme.notes", "Board"]]);
    expect(tabs[0]!.guide?.map((g) => [g.id, g.icon, g.order])).toEqual([["board", "file", 5]]);
    const view = app.registry.at("conversation.view")[0]!;
    expect([view.id, view.order, view.title()]).toEqual(["acme.notes.conversation.view", 30, "Trace"]);
    // Only while one of the package's own spaces is in front.
    expect(view.match?.({ instance: "main", sessionId: "s" })).toBe(false);
    app.set({ space: "acme.notes" } as never);
    expect(view.match?.({ instance: "main", sessionId: "s" })).toBe(true);
  });

  it("are placed on another extension's point only if its definer accepts surfaces, with the data part of its context", async () => {
    const { app } = scriptedApp();
    const r = app.registry;
    r.activate("harnix-app", () => {
      r.definePoint("harnix-app.home.panels", { kind: "render", accepts: { surface: true } });
      r.definePoint("harnix-app.inbox", { kind: "register" });
    });
    await followSurfaces(app, {
      contributions: [
        entry("harnix-app.home.panels", { id: "notes", title: { en: "Notes" }, order: 40, wide: true }),
        entry("harnix-app.inbox", { id: "mine", title: { en: "Mine" } }),
        entry("nobody.point", { id: "lost" }),
      ],
    });
    r.settle();
    const panels = r.list<{ id: string; title(): string; order?: number; wide?: boolean; render(context: unknown): unknown }>("harnix-app.home.panels");
    expect(panels.map((p) => [p.id, p.owner, p.title(), p.order, p.wide])).toEqual([["acme.notes.notes", "acme.notes", "Notes", 40, true]]);
    expect(r.list("harnix-app.inbox")).toEqual([]);
    expect(r.refusals().map((x) => [x.point, x.owner])).toEqual([
      ["harnix-app.inbox", "acme.notes"],
      ["nobody.point", "acme.notes"],
    ]);
    // What the page hands a panel reaches the frame as data only.
    const drawn = panels[0]!.render({ waiting: 3, openWaiting: () => undefined }) as { props: { params: unknown } };
    expect(drawn.props.params).toEqual({ waiting: 3 });
  });
});

const running = (inline: RuntimePackage["inline"]): RuntimePackage => ({ id: "acme.notes", title: "Notes", trust: "store", running: true, inline });
const session: ActionTarget = { kind: "session", session: { instance: "main", sessionId: "s1" }, space: "acme.notes" };

describe("a package's declared session actions and shortcuts", () => {
  it("register for the package, and a session action calls its method with the session", async () => {
    const { app, client } = scriptedApp();
    const made = registerInline(
      app,
      running({
        session_action: [{ id: "archive", title: { en: "Archive notes" }, icon: "file", method: "notes.archive", at: ["header", "menu"] }, { id: "plain", title: "Plain", method: "notes.plain" }],
      }),
    );
    expect(made).toEqual([
      ["session.action", "acme.notes.archive"],
      ["session.action", "acme.notes.plain"],
    ]);
    const [archive, plain] = app.registry.at("session.action");
    expect(archive).toMatchObject({ owner: "acme.notes", at: ["header", "menu"], icon: "file" });
    expect(archive!.label(session)).toBe("Archive notes");
    expect(plain!.at).toEqual(["menu"]);
    // A session's, not a tool call's or a message's.
    expect(archive!.match(session)).toBe(true);
    expect(archive!.match({ kind: "message", session: session.session, space: "x", turnId: "t", text: "hi" })).toBe(false);
    await archive!.run(session);
    expect(client.calls.at(-1)).toEqual({ method: "acme.notes.notes.archive", params: { instance: "main", session_id: "s1", space: "acme.notes" } });
  });

  it("register a shortcut that calls a method with where it was pressed, or opens a surface of its own", async () => {
    const { app, client } = scriptedApp();
    registerInline(
      app,
      running({
        shortcut: [
          { id: "add", title: "Add a note", keys: { mac: "Meta+Alt+N", other: "Ctrl+Alt+N" }, scope: "sidebar", method: "notes.add" },
          { id: "board", title: { en: "Open the board" }, keys: "Mod+Shift+B", surface: "sidebar.tab:board" },
          { id: "bad", title: "Bad", keys: "Mod+Nope", method: "notes.add" },
        ],
      }),
    );
    const [add, board] = app.registry.at("shortcut");
    // The registry refused the key it could not read, and kept the others.
    expect(app.registry.at("shortcut")).toHaveLength(2);
    expect(app.registry.refusals().map((x) => x.id)).toEqual(["acme.notes.bad"]);
    expect([add!.id, add!.title(), add!.scope, add!.keys]).toEqual(["acme.notes.add", "Add a note", "sidebar", { mac: "Meta+Alt+N", other: "Ctrl+Alt+N" }]);
    await add!.run({ space: "acme.notes", session: { instance: "main", sessionId: "s1" }, scope: "sidebar" });
    expect(client.calls.at(-1)).toEqual({ method: "acme.notes.notes.add", params: { space: "acme.notes", session: { instance: "main", session_id: "s1" } } });
    // Its tab is not there (the package is not in frames on this page): a line, not a silent key.
    await board!.run({ space: "acme.notes", session: null, scope: "global" });
    expect(app.snapshot.notices.at(-1)?.text).toContain("sidebar.tab:board");
    expect(openSurface(app, "acme.notes", "sidebar.tab:board")).toBe(false);
  });

  it("open a tab of the package's own sidebar surface", async () => {
    const { app } = scriptedApp();
    await followSurfaces(app, { contributions: [entry("sidebar.tab", { id: "board", title: { en: "Board" } })] });
    app.open({ instance: "main", sessionId: "s1" });
    expect(openSurface(app, "acme.notes", "sidebar.tab:board")).toBe(true);
    expect(app.sidebar.tabs({ instance: "main", sessionId: "s1" }).map((t) => t.kind)).toContain("acme.notes.board");
    expect(openSurface(app, "acme.notes", "sidebar.tab:nope")).toBe(false);
    await tick();
  });
});
