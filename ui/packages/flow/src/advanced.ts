/**
 * Whether the flow space shows its authoring and advanced parts: writing flows and packs in the
 * general conversation, the hooks over a flow (outbound webhooks), an external task's lease and
 * claim. A preference of this browser (设置 → 流程), off by default; the engine's side does not
 * change with it, only what the space offers.
 */

import { useSyncExternalStore } from "react";

const KEY = "harnix.pref.flow.advanced";
const listeners = new Set<() => void>();
let memory = false;

function read(): boolean {
  try {
    const raw = globalThis.localStorage?.getItem(KEY);
    return raw === null || raw === undefined ? memory : JSON.parse(raw) === true;
  } catch {
    return memory;
  }
}

/** Show the advanced parts, or not; every open page follows. */
export function setAdvanced(on: boolean): void {
  memory = on;
  try {
    globalThis.localStorage?.setItem(KEY, JSON.stringify(on));
  } catch {
    // Kept for this page load only.
  }
  for (const fn of [...listeners]) fn();
}

export function getAdvanced(): boolean {
  return read();
}

function subscribe(fn: () => void): () => void {
  listeners.add(fn);
  const onStorage = (e: StorageEvent) => {
    if (e.key === KEY || e.key === null) fn();
  };
  globalThis.addEventListener?.("storage", onStorage);
  return () => {
    listeners.delete(fn);
    globalThis.removeEventListener?.("storage", onStorage);
  };
}

export function useAdvanced(): boolean {
  return useSyncExternalStore(subscribe, read, () => false);
}
