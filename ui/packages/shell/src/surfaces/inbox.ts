import type { App } from "../app.ts";
import { topicsOf } from "../topics.ts";
import type { PackageInterface } from "./model.ts";
import { navigateTo, validLocation } from "./navigation.ts";
import { surfaces } from "./store.ts";

interface Pending {
  id: string;
  owner: string;
  revision: number;
  token: string;
  project_root: string | null;
  title: string;
  level: string | null;
  space: string;
  expires_at: number | null;
}

/** Registered even when none of the package's frames have been mounted. */
export function packageInbox(app: App, iface: PackageInterface) {
  let pending: Pending[] = [];
  let opening = 0;
  const owner = iface.id;
  const available = () => app.snapshot.connection === "open" && !surfaces.isStopped(owner);
  const source = {
    id: owner + ".pending",
    items: () => pending.map((p) => ({
      id: JSON.stringify([p.project_root, p.id, p.revision, p.token]),
      kind: "package",
      label: owner,
      title: p.title,
      project_root: p.project_root,
      data: { owner, project_root: p.project_root, id: p.id, revision: p.revision, token: p.token },
    })),
    subscribe(changed: () => void) {
      let serial = 0;
      let timer: ReturnType<typeof setTimeout> | undefined;
      let stopped = false;
      let active = available();
      async function refresh() {
        if (stopped) return;
        const ticket = ++serial;
        clearTimeout(timer);
        let next: Pending[] = [];
        if (available()) {
          try {
            const snapshot = await app.call<{ items: Pending[] }>("packages.inbox.list", { owner });
            next = snapshot.items.filter((p) => p.owner === owner);
          } catch { /* Lose access on errors. A later snapshot restores the list. */ }
        }
        if (ticket !== serial || stopped) return;
        if (!available()) next = [];
        if (JSON.stringify(pending) !== JSON.stringify(next)) {
          pending = next;
          changed();
          app.redraw();
        }
        // A run may end, trust may change or an item may expire without an app write.
        if (available()) {
          const wait = next.reduce((n, p) => p.expires_at ? Math.min(n, p.expires_at - Date.now()) : n, next.length ? 3000 : 30000);
          timer = setTimeout(refresh, Math.max(250, wait));
        }
      }
      const off = topicsOf(app.conn).subscribe("packages.inbox.changed", {}, () => void refresh());
      function syncAvailability() {
        if (active === available()) return;
        active = available();
        if (!active) opening++;
        void refresh();
      }
      const status = app.subscribe(syncAvailability);
      const runtime = surfaces.subscribe(syncAvailability);
      void refresh();
      return () => { stopped = true; opening++; clearTimeout(timer); off(); status(); runtime(); };
    },
    async open(item: { data: unknown }) {
      const generation = app.navigation.generation;
      const ticket = ++opening;
      const target = await app.call<Pending & { location: unknown }>("packages.inbox.open", item.data);
      if (ticket !== opening || generation !== app.navigation.generation) return;
      if (target.owner !== owner || !validLocation(target.location)) throw new Error("Invalid pending item");
      await navigateTo(app, iface, target.space, target.location);
    },
  };
  app.registry.register("harnix-app.inbox", source, owner, { orElse: () => undefined });
  return (space: string) => pending.filter((p) => p.space === space).length || null;
}
