/**
 * What the page is told of the packages whose interface runs in isolated frames: their
 * surfaces (`[[surface]]`), what their frames may reach (`[interface]`), and the in-page modules
 * that will not run because of who signed them. Read off `harnix.ui`'s `contributions`, where the
 * backend lists each running package's interface — modules for a trusted publisher's, which
 * `packages.ts` imports; surfaces for everyone else's, which this directory draws.
 */

import type { UiView } from "@harnix/core";
import { currentLocale } from "@harnix/react";
import { sizedToContent, type KernelSurfacePoint, type SurfacePoint } from "@harnix/ext-sdk/protocol";

/** One package drawn in frames. */
export interface PackageInterface {
  id: string;
  title: string | null;
  trust: string;
  /** `[interface] calls`: what its frames may reach beyond `<id>.*`. */
  calls: string[];
  links: boolean;
  /** Its backend spaces (`[[space]]`), in order: where its frames' new sessions land. */
  spaces: string[];
  surfaces: SurfaceDecl[];
}

/** One `[[surface]]`, as the backend tells it. */
export interface SurfaceDecl {
  app: string;
  point: SurfacePoint;
  id: string;
  /** Its page, `/ext/<id>/ui/<page>`; null for a space whose centre is the conversation. */
  frame: string | null;
  title: Record<string, string> | null;
  space: string | null;
  /** The backend space a space's sessions are in. */
  sessions: string | null;
  icon: string | null;
  order: number | null;
  center: "hidden" | "minimized" | "chat" | null;
  kinds: string[];
  wide: boolean;
}

/** A module that runs in the page, refused for a package that is not a trusted publisher's. */
export interface RefusedModule {
  app: string;
  point: string;
  module: string;
  reason: string;
}

const POINTS = new Set<KernelSurfacePoint>(["space", "space.sidebar", "space.tab", "space.secondary", "details.panel", "settings.section", "home.card", "sidebar.tab", "conversation.view", "modal"]);

/** The kernel's points that are not a surface's to be on: another name written like a point is
 *  one an extension defines, and the registry decides whether it takes surfaces. */
const NOT_SURFACES = new Set(["tool.row", "flow.block", "sidebar.group", "command", "session.action", "shortcut"]);

/** Whether a point name is one a package's surface may name: the kernel's, or `<extension>.<name>`. */
export function isSurfacePoint(point: unknown): point is SurfacePoint {
  if (typeof point !== "string") return false;
  if (POINTS.has(point as KernelSurfacePoint)) return true;
  return /^[A-Za-z0-9_-]+(\.[A-Za-z0-9_-]+)+$/.test(point) && !NOT_SURFACES.has(point);
}

interface Entry {
  plugin?: string;
  point?: string;
  frame?: string | null;
  refused?: string;
  reason?: string;
  surface?: Partial<Omit<SurfaceDecl, "app" | "point" | "frame">>;
  interface?: { calls?: string[]; links?: boolean; trust?: string; title?: string | null; spaces?: string[] };
}

const strings = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);

/** The packages `harnix.ui` lists surfaces for, and the modules it says will not run. */
export function interfacesOf(view: Pick<UiView, "contributions">): { packages: PackageInterface[]; refused: RefusedModule[] } {
  const entries = (Array.isArray(view.contributions) ? view.contributions : []) as Entry[];
  const packages = new Map<string, PackageInterface>();
  const refused: RefusedModule[] = [];
  for (const entry of entries) {
    const id = entry.plugin;
    if (typeof id !== "string") continue;
    if (typeof entry.refused === "string") {
      refused.push({ app: id, point: entry.point ?? "?", module: entry.refused, reason: entry.reason ?? "" });
      continue;
    }
    const s = entry.surface;
    if (!s || !isSurfacePoint(entry.point)) continue;
    const i = entry.interface ?? {};
    let app = packages.get(id);
    if (!app) {
      app = { id, title: i.title ?? null, trust: i.trust ?? "store", calls: strings(i.calls), links: Boolean(i.links), spaces: strings(i.spaces), surfaces: [] };
      packages.set(id, app);
    }
    // A frame is only ever this package's own files.
    const frame = typeof entry.frame === "string" && entry.frame.startsWith(`/ext/${id}/ui/`) ? entry.frame : null;
    app.surfaces.push({
      app: id,
      point: entry.point as SurfacePoint,
      id: typeof s.id === "string" ? s.id : String(entry.point),
      frame,
      title: s.title && typeof s.title === "object" ? (s.title as Record<string, string>) : null,
      space: typeof s.space === "string" ? s.space : null,
      sessions: typeof s.sessions === "string" ? s.sessions : null,
      icon: typeof s.icon === "string" ? s.icon : null,
      order: typeof s.order === "number" ? s.order : null,
      center: s.center === "minimized" || s.center === "chat" || s.center === "hidden" ? s.center : null,
      kinds: strings(s.kinds),
      wide: Boolean(s.wide),
    });
  }
  return { packages: [...packages.values()], refused };
}

/** What a surface is called here: its own title in this language, else in English, else the app's. */
export function titleOf(app: PackageInterface, decl?: SurfaceDecl): string {
  const titles = decl?.title;
  return titles?.[currentLocale()] ?? titles?.en ?? Object.values(titles ?? {})[0] ?? app.title ?? app.id;
}

/** A surface's identity on this page: one frame per key. */
export function surfaceKey(decl: SurfaceDecl): string {
  return `${decl.app}/${decl.point}/${decl.space ?? ""}/${decl.id}`;
}

/** Whether the shell sizes a point's frame to its content. */
export function autoHeight(point: SurfacePoint): boolean {
  return sizedToContent(point);
}
