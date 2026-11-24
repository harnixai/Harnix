/** What the space's parts share: the pane in front and the session chosen, followed by the shell. */

export type Pane = "frames" | "plugins" | "turns";
export const PANES: readonly Pane[] = ["frames", "plugins", "turns"];

export interface ChosenSession {
  instance: string;
  sessionId: string;
}

export interface DevtoolsSnapshot {
  pane: Pane;
  session: ChosenSession | null;
}

export class DevtoolsStore {
  private snapshot: DevtoolsSnapshot = { pane: "frames", session: null };
  private readonly listeners = new Set<() => void>();

  subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  };

  getSnapshot = (): DevtoolsSnapshot => this.snapshot;

  show(pane: Pane): void {
    if (pane !== this.snapshot.pane) this.set({ ...this.snapshot, pane });
  }

  /** Choose a session, or none. */
  choose(session: ChosenSession | null): void {
    const was = this.snapshot.session;
    if (was && session && was.instance === session.instance && was.sessionId === session.sessionId) return;
    this.set({ ...this.snapshot, session });
  }

  private set(next: DevtoolsSnapshot): void {
    this.snapshot = next;
    for (const fn of this.listeners) fn();
  }
}
