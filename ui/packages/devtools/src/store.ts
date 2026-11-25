/** What the space's parts share: the pane in front, the session chosen and the recorded call picked, followed by the shell. */

import type { RerunTarget } from "./model.ts";

export type Pane = "frames" | "plugins" | "rerun" | "turns";
export const PANES: readonly Pane[] = ["frames", "plugins", "rerun", "turns"];

export interface ChosenSession {
  instance: string;
  sessionId: string;
}

/** A recorded call of the chosen session: its place in the recording, and the recording's generation when known. */
export interface PickedCall {
  index: number;
  generation?: number;
}

export interface DevtoolsSnapshot {
  pane: Pane;
  session: ChosenSession | null;
  call: PickedCall | null;
}

export class DevtoolsStore {
  private snapshot: DevtoolsSnapshot = { pane: "frames", session: null, call: null };
  private readonly listeners = new Set<() => void>();

  subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  };

  getSnapshot = (): DevtoolsSnapshot => this.snapshot;

  show(pane: Pane): void {
    if (pane !== this.snapshot.pane) this.set({ ...this.snapshot, pane });
  }

  /** Choose a session, or none: a call picked of another goes. */
  choose(session: ChosenSession | null): void {
    const was = this.snapshot.session;
    if (was && session && was.instance === session.instance && was.sessionId === session.sessionId) return;
    this.set({ ...this.snapshot, session, call: null });
  }

  /** Pick one of the chosen session's recorded calls, or none. */
  pick(call: PickedCall | null): void {
    this.set({ ...this.snapshot, call });
  }

  /** A recorded call handed over from elsewhere: its session chosen, the call picked, the rerun pane in front. */
  rerun(target: RerunTarget): void {
    const call: PickedCall = { index: target.index, ...(target.generation !== undefined ? { generation: target.generation } : {}) };
    this.set({ pane: "rerun", session: { instance: target.instance, sessionId: target.sessionId }, call });
  }

  private set(next: DevtoolsSnapshot): void {
    this.snapshot = next;
    for (const fn of this.listeners) fn();
  }
}
