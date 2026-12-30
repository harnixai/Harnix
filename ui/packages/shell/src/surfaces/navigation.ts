import type { Navigation } from "@harnix/ext-sdk/protocol";
import type { App } from "../app.ts";
import type { PackageInterface } from "./model.ts";
import { surfaces } from "./store.ts";

export interface SpaceTarget {
  owner: string;
  location: Navigation["location"];
}

export function validLocation(value: unknown): value is Navigation["location"] {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  try {
    const json = JSON.stringify(value, (_, v) => {
      if (v && typeof v === "object" && !Array.isArray(v) && Object.getPrototypeOf(v) !== Object.prototype) throw new Error();
      if (typeof v === "undefined" || (typeof v === "number" && !Number.isFinite(v))) throw new Error();
      return v;
    });
    return new TextEncoder().encode(json).length <= 16384;
  } catch { return false; }
}

/** Owned by a single shell. Only the newest switch can await a cold frame's hello. */
export class SpaceNavigation {
  private readonly pages = new Map<string, { owner: string; send: (data: Navigation | null) => void }>();
  private current?: { owner: string; space: string; pending?: Navigation };
  private sequence = 0;
  get generation() { return this.sequence; }

  listen(owner: string, space: string, send: (data: Navigation | null) => void): () => void {
    const page = { owner, send };
    this.pages.set(space, page);
    this.deliver();
    return () => { if (this.pages.get(space) === page) this.pages.delete(space); };
  }

  switch(space: string, target?: SpaceTarget): void {
    const previous = this.current;
    const requestId = ++this.sequence;
    if (previous) {
      const page = this.pages.get(previous.space);
      if (page?.owner === previous.owner) page.send(null);
    }
    this.current = target ? { owner: target.owner, space, pending: { requestId, location: target.location } } : undefined;
    this.deliver();
  }

  leaveUnless(space: string): void {
    if (this.current && this.current.space !== space) this.switch(space);
  }

  drop(owner: string): void {
    if (this.current?.owner === owner) this.switch("");
    for (const [space, page] of this.pages) if (page.owner === owner) this.pages.delete(space);
  }

  private deliver(): void {
    const current = this.current;
    if (!current?.pending) return;
    const page = this.pages.get(current.space);
    if (page?.owner !== current.owner) return;
    const data = current.pending;
    delete current.pending;
    page.send(data);
  }
}

export async function navigateTo(app: App, iface: PackageInterface, space: string, location: Navigation["location"]) {
  const entry = app.registry.at("space").find((s) => s.id === space && s.owner === iface.id);
  if (!entry || entry.sidebar?.disabled?.() || surfaces.isStopped(iface.id) ||
      !iface.surfaces.some((s) => s.point === "space" && s.space === space && s.frame && s.center !== "chat")) {
    throw new Error("SPACE unavailable");
  }
  await app.switchSpace(space, { owner: iface.id, location });
}
