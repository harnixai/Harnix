/**
 * The packages whose interface runs in isolated frames, put on the page: each surface its
 * package declares becomes the contribution the shell already knows how to place — a space
 * (its entry, centre, left column, tabs, second panel), a `home.card`, a `settings.section`, a
 * `details.panel`, a `sidebar.tab`, a `conversation.view` — whose drawing is a frame (`frame.tsx`),
 * registered under the package's id like an installed module's. A surface on a point another
 * extension defines (`harnix-app.home.panels`) is registered there as `{ id, title(), order?,
 * wide?, render(context) }`, marked `declared: "surface"` so the registry refuses it unless the
 * definer said the point `accepts` surfaces. Modals open through the shell's dialog when a frame asks.
 *
 * When each is made and gone (harnix-ext-package.md §6.2): a space's centre and left column when the space
 * is first entered, its tabs when first selected — kept, hidden, while away (`keeper.tsx`) — and
 * gone when the package stops; a second panel, a settings section, a card, a modal for as long
 * as they are shown.
 *
 * The package's state follows `packages.list`: one that stops loses its frames, and an unsigned
 * one under `[ext.packages] dev = true` whose `ui/` changed (`runtime.ui_rev`) has its frames reloaded.
 */

import { createRoot } from "react-dom/client";
import type { PackagesList, UiView } from "@harnix/core";
import type { ReactNode } from "react";
import { useTabInfo, type SpaceSecondary, type SpaceTab } from "@harnix/react";
import type { SidebarTabParams } from "@harnix/ext-sdk/protocol";

import type { App } from "../app.ts";
import { Body } from "../dialogs.tsx";
import { packageInbox } from "./inbox.ts";
import { topicsOf } from "../topics.ts";
import { QuestionLayer } from "./confirm.tsx";
import { SurfaceView, type SurfaceActions } from "./frame.tsx";
import { KeeperLayer, KeptSlot, keeper } from "./keeper.tsx";
import { openTab } from "../sidebar/controller.ts";
import { interfacesOf, titleOf, type PackageInterface, type SurfaceDecl } from "./model.ts";
import { surfaces } from "./store.ts";

/** Each space's second panel, while it is open: what its frame was opened with. */
const secondaries = new Map<string, { params: unknown; title?: string }>();
/** Each package space's badge. */
const badges = new Map<string, string | number>();

let layer = false;

/** The page's one layer for what is drawn outside the shell's tree: kept frames, the shell's questions. */
function mountLayer(): void {
  if (layer || typeof document === "undefined") return;
  layer = true;
  const root = document.createElement("div");
  root.id = "hx-surfaces";
  document.body.append(root);
  createRoot(root).render(
    <>
      <KeeperLayer />
      <QuestionLayer />
    </>,
  );
}

/** What a frame of `iface` may have the shell do for it, in the space `space`. */
function actionsFor(app: App, iface: PackageInterface, space: string | null): SurfaceActions {
  return {
    space,
    openModal: (id, params) => openModal(app, iface, id, params),
    secondary(open) {
      if (!space) return;
      if (open) secondaries.set(space, open);
      else secondaries.delete(space);
      app.redraw();
    },
    badge(value) {
      if (!space) return;
      if (value === null || value === 0 || value === "") badges.delete(space);
      else badges.set(space, value);
      app.redraw();
    },
  };
}

/** One of the package's modals, in the shell's dialog; what it closed with (null: dismissed). */
function openModal(app: App, iface: PackageInterface, id: string, params: unknown): Promise<unknown> {
  const decl = iface.surfaces.find((s) => s.point === "modal" && s.id === id);
  if (!decl) return Promise.resolve(null);
  return new Promise((resolve) => {
    let settled = false;
    const settle = (value: unknown) => {
      if (settled) return;
      settled = true;
      resolve(value);
    };
    const actions = actionsFor(app, iface, firstSpace(iface));
    app.openModal({
      title: titleOf(iface, decl),
      wide: decl.wide,
      content: (
        <Body>
          <Gone onGone={() => settle(null)}>
            <SurfaceView
              app={app}
              iface={iface}
              decl={decl}
              actions={actions}
              params={params}
              onClose={(result) => {
                settle(result);
                app.closeModal();
              }}
            />
          </Gone>
        </Body>
      ),
    });
  });
}

/** Calls `onGone` when it leaves the page: a dialog closed by the shell (Escape, its ×, another). */
function Gone({ onGone, children }: { onGone: () => void; children: ReactNode }) {
  return (
    <div
      className="hx-modal-surface"
      ref={(el) => {
        if (!el) onGone();
      }}
    >
      {children}
    </div>
  );
}

function firstSpace(iface: PackageInterface): string | null {
  return iface.surfaces.find((s) => s.point === "space")?.space ?? null;
}

/** Register one package's surfaces. */
function register(app: App, iface: PackageInterface): void {
  const owner = iface.id;
  const reg = app.registry;
  const of = (point: SurfaceDecl["point"], space?: string | null) => iface.surfaces.filter((s) => s.point === point && (space === undefined || s.space === space));

  const pending = app.snapshot.reachable.includes("packages.inbox.list") ? packageInbox(app, iface) : () => null;
  for (const centre of of("space")) {
    const space = centre.space!;
    const actions = actionsFor(app, iface, space);
    const sidebar = of("space.sidebar", space)[0];
    const secondary = of("space.secondary", space)[0];
    const tabs: SpaceTab[] = of("space.tab", space).map((tab) => ({
      id: tab.id,
      title: () => titleOf(iface, tab),
      render: () => <KeptSlot app={app} iface={iface} decl={tab} actions={actions} />,
    }));
    const center = centre.center ?? "hidden";
    reg.register(
      "space",
      {
        id: space,
        icon: centre.icon ?? "file",
        order: centre.order ?? 60,
        title: () => titleOf(iface, centre),
        ...(centre.sessions ? { sessions: centre.sessions } : { conversation: { newSession: false } }),
        sidebar: {
          ...(sidebar ? { render: () => <KeptSlot app={app} iface={iface} decl={sidebar} actions={actions} /> } : {}),
          badge: () => pending(space) ?? badges.get(space) ?? null,
        },
        ...(tabs.length ? { details: { tabs } } : {}),
        center: {
          mode: center,
          ...(center !== "chat" && centre.frame ? { overview: () => <KeptSlot app={app} iface={iface} decl={centre} actions={actions} /> } : {}),
          ...(secondary
          ? {
              secondary: (): SpaceSecondary | null => {
                const open = secondaries.get(space);
                if (!open) return null;
                return {
                  key: `${owner}:secondary`,
                  title: () => open.title ?? titleOf(iface, secondary),
                  render: () => <SurfaceView app={app} iface={iface} decl={secondary} actions={actions} params={open.params} />,
                  onClose: () => {
                    secondaries.delete(space);
                    app.redraw();
                  },
                };
              },
            }
          : {}),
        },
      },
      owner,
    );
  }

  const elsewhere = actionsFor(app, iface, firstSpace(iface));
  for (const card of of("home.card")) {
    reg.register(
      "home.card",
      {
        id: `${owner}.${card.id}`,
        order: card.order ?? 50,
        ...(card.title ? { title: () => titleOf(iface, card) } : {}),
        render: () => <SurfaceView app={app} iface={iface} decl={card} actions={elsewhere} />,
      },
      owner,
    );
  }
  for (const section of of("settings.section")) {
    reg.register(
      "settings.section",
      {
        id: `${owner}.${section.id}`,
        label: () => titleOf(iface, section),
        render: () => <SurfaceView app={app} iface={iface} decl={section} actions={elsewhere} />,
      },
      owner,
    );
  }
  for (const panel of of("details.panel")) {
    reg.register(
      "details.panel",
      {
        id: `${owner}.${panel.id}`,
        match: (item) => panel.kinds.includes(item.kind),
        title: () => titleOf(iface, panel),
        render: (item) => <SurfaceView app={app} iface={iface} decl={panel} actions={elsewhere} params={item} />,
      },
      owner,
    );
  }
  for (const tab of of("sidebar.tab")) {
    reg.register(
      "sidebar.tab",
      {
        id: `${owner}.${tab.id}`,
        kind: tabKind(owner, tab),
        title: () => titleOf(iface, tab),
        // The guide page is how a person reaches a tab no address claims.
        guide: [{ id: tab.id, title: () => titleOf(iface, tab), ...(tab.icon ? { icon: tab.icon } : {}), ...(tab.order !== null ? { order: tab.order } : {}) }],
        render: () => <SidebarFrame app={app} iface={iface} decl={tab} actions={elsewhere} />,
      },
      owner,
    );
  }
  // The package's own spaces: its frame can reach nothing in another, so the view is not offered there.
  const own = new Set(of("space").map((s) => s.space));
  for (const view of of("conversation.view")) {
    reg.register(
      "conversation.view",
      {
        id: `${owner}.${view.id}`,
        order: view.order ?? 100,
        title: () => titleOf(iface, view),
        match: () => own.has(app.snapshot.space),
        render: (session) => <SurfaceView app={app} iface={iface} decl={view} actions={elsewhere} params={session} />,
      },
      owner,
    );
  }
  // A point another extension defines: its definer reads `{ id, title(), order?, wide?, render(context) }`.
  for (const panel of iface.surfaces.filter((s) => !KERNEL.has(s.point))) {
    reg.register(
      panel.point,
      {
        id: `${owner}.${panel.id}`,
        title: () => titleOf(iface, panel),
        ...(panel.order !== null ? { order: panel.order } : {}),
        ...(panel.wide ? { wide: true } : {}),
        render: (context: unknown) => <SurfaceView app={app} iface={iface} decl={panel} actions={elsewhere} params={dataOf(context)} />,
      },
      owner,
      { declared: "surface" },
    );
  }
}

/** The points the shell itself places surfaces on; any other name is another extension's. */
const KERNEL = new Set(["space", "space.sidebar", "space.tab", "space.secondary", "details.panel", "settings.section", "home.card", "sidebar.tab", "conversation.view", "modal"]);

/** The data part of what a page hands its panels: what survives JSON, so no function reaches a frame. */
function dataOf(context: unknown): unknown {
  if (context === undefined) return null;
  try {
    return JSON.parse(JSON.stringify(context ?? null));
  } catch {
    return null;
  }
}

/** A sidebar tab surface's kind. */
function tabKind(owner: string, decl: SurfaceDecl): string {
  return `${owner}.${decl.id}`;
}

/** A sidebar tab's body: the package's frame, told what the tab was opened for and in which session. */
function SidebarFrame({ app, iface, decl, actions }: { app: App; iface: PackageInterface; decl: SurfaceDecl; actions: SurfaceActions }) {
  const { tab } = useTabInfo();
  const params: SidebarTabParams = { address: tab.address, params: tab.navigation.params, session: tab.session };
  return <SurfaceView app={app} iface={iface} decl={decl} actions={actions} params={params} visible={tab.visible} />;
}

/** Each page's packages in frames, by id: what a shortcut that opens a surface looks one up in. */
const known = new WeakMap<App, Map<string, PackageInterface>>();

/**
 * Open one of a package's surfaces by the manifest's `<point>:<id>` — a dialog, or a tab of the
 * right sidebar — as a shortcut declared there asks. False when the package is not in frames here
 * or has no such surface (the manifest was checked, but a package can be stopped or updated).
 */
export function openSurface(app: App, owner: string, ref: string): boolean {
  const iface = known.get(app)?.get(owner);
  const [point, id] = ref.split(/:(.*)/s, 2);
  const decl = iface?.surfaces.find((s) => s.point === point && s.id === id);
  if (!iface || !decl) return false;
  if (decl.point === "modal") {
    void openModal(app, iface, decl.id, null);
    return true;
  }
  if (decl.point === "sidebar.tab") {
    openTab(app, tabKind(owner, decl));
    return true;
  }
  return false;
}

/** Follow the packages' state: frames go with a stopped package, reload with a changed `ui/`. */
function follow(app: App, ids: Set<string>): void {
  if (!app.snapshot.reachable.includes("packages.list")) return;
  const revs = new Map<string, string>();
  topicsOf(app.conn).subscribe("packages.list", {}, (value) => {
    for (const row of (value as PackagesList | null)?.packages ?? []) {
      if (!ids.has(row.id)) continue;
      const running = Boolean(row.enabled) && row.runtime?.state === "running";
      surfaces.setStopped(row.id, !running);
      if (!running) { app.navigation.drop(row.id); keeper.drop(row.id); }
      const rev = row.runtime?.ui_rev;
      if (!rev) continue;
      const was = revs.get(row.id);
      revs.set(row.id, rev);
      // Every frame of it, made again from its files.
      if (was !== undefined && was !== rev) surfaces.bump(row.id);
    }
  });
}

/** The packages whose frames are on this page, and the record of the state they follow. */
const placed = new WeakMap<App, { ids: Set<string>; declared: Map<string, string> }>();

/**
 * Put the isolated packages `harnix.ui` lists on the page, as it changes: one that appears is
 * registered, one that goes takes its frames and everything registered for it, one whose
 * declaration changed is registered again.
 */
export async function followSurfaces(app: App, view: Pick<UiView, "contributions">): Promise<void> {
  const { packages, refused } = interfacesOf(view);
  known.set(app, new Map(packages.map((iface) => [iface.id, iface])));
  for (const r of refused) app.registry.note({ point: r.point, owner: r.app, id: r.module, reason: r.reason });
  let state = placed.get(app);
  if (!state) {
    state = { ids: new Set(), declared: new Map() };
    placed.set(app, state);
    follow(app, state.ids);
  }
  const now = new Map(packages.map((iface) => [iface.id, JSON.stringify(iface)]));
  for (const id of [...state.ids]) {
    if (now.get(id) === state.declared.get(id)) continue;
    state.ids.delete(id);
    state.declared.delete(id);
    app.navigation.drop(id);
    keeper.drop(id);
    app.registry.withdraw(id);
  }
  if (!packages.length) return;
  mountLayer();
  for (const iface of packages) {
    if (state.ids.has(iface.id)) continue;
    state.ids.add(iface.id);
    state.declared.set(iface.id, now.get(iface.id)!);
    try {
      app.registry.activate(iface.id, () => register(app, iface));
    } catch (e) {
      app.registry.note({ point: "surface", owner: iface.id, reason: e instanceof Error ? e.message : String(e) });
    }
  }
}
