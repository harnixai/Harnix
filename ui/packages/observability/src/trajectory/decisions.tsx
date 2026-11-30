/**
 * What the link decided by itself about a tool call — a permission answered for a host tool, a hook's
 * block or note, a gate's refusal, a call of a tool the host does not offer — drawn beside the call: who
 * decided, how it came out, how long it took.
 *
 * The decisions are frames of the session (`host_decision`), so they are read from the frames the hub
 * keeps for the session it is attached to and from those that come while the page is open. The turn's
 * record carries them too (`TurnRecord.decisions`) for what observes records.
 */

import { useEffect, useState } from "react";
import { useT } from "@harnix/react";
import type { HostDecision } from "@harnix/core";

import { sessionParams, type Observed } from "../shared.tsx";
import type { HostSessionRef as SessionKey } from "@harnix/react";

/** The decisions of a call, by its `tool_use_id`. */
export type DecisionsByCall = ReadonlyMap<string, readonly HostDecision[]>;

/** The decision a session frame tells of, when it tells of one about a tool call. */
export function decisionOf(raw: unknown): HostDecision | null {
  const frame = raw as { kind?: unknown; decision?: Partial<HostDecision> } | null;
  const d = frame?.kind === "host_decision" ? frame.decision : undefined;
  if (!d || typeof d.tool_use_id !== "string" || typeof d.kind !== "string" || typeof d.outcome !== "string") return null;
  return { kind: d.kind, by: String(d.by ?? ""), outcome: d.outcome, tool_use_id: d.tool_use_id, ms: Number(d.ms ?? 0), ...(d.reason ? { reason: String(d.reason) } : {}) } as HostDecision;
}

/** The frames' decisions grouped by call, a frame heard twice counted once. */
export function groupDecisions(frames: readonly unknown[]): Map<string, HostDecision[]> {
  const out = new Map<string, HostDecision[]>();
  const seen = new Set<string>();
  for (const raw of frames) {
    const d = decisionOf(raw);
    if (!d) continue;
    const key = JSON.stringify(d);
    if (seen.has(key)) continue;
    seen.add(key);
    out.set(d.tool_use_id!, [...(out.get(d.tool_use_id!) ?? []), d]);
  }
  return out;
}

/** The decisions made for `session`'s tool calls: what the hub kept, then what comes. */
export function useHostDecisions(observed: Observed, session: SessionKey): DecisionsByCall {
  const [frames, setFrames] = useState<unknown[]>([]);
  useEffect(() => {
    let alive = true;
    setFrames([]);
    const off = observed.host.events?.onSessionEvent?.(session, (e) => {
      if (decisionOf(e.raw)) setFrames((f) => [...f, e.raw]);
    });
    const target = sessionParams(observed, session);
    // Attached the way the output tab is, and let go again unless the session is the open one.
    void observed.host
      .call<{ replay?: { event: unknown }[] }>("harnix.session.attach", target)
      .then((a) => {
        if (alive) setFrames((f) => [...(a.replay ?? []).map((r) => r.event), ...f]);
      })
      .catch(() => undefined)
      .then(() => {
        if (!observed.host.session?.isOpen?.(session)) void observed.host.call("harnix.session.detach", target).catch(() => undefined);
      });
    return () => {
      alive = false;
      off?.();
    };
  }, [observed, session.instance, session.sessionId]);
  return groupDecisions(frames);
}

/** The decisions beside one tool call. */
export function Decisions({ list }: { list: readonly HostDecision[] }) {
  const tr = useT();
  if (!list.length) return null;
  return (
    <div className="decisions" data-testid="call-decisions">
      {list.map((d, i) => (
        <div key={i} className={`decision ${d.outcome}`} data-outcome={d.outcome} data-kind={d.kind}>
          <span className="hx-tool-name">{tr(`obs.decision.kind.${d.kind}`)}</span>
          <span className="hx-tool-arg">{d.by}</span>
          <b>{tr(`obs.decision.outcome.${d.outcome}`)}</b>
          <span className="muted">{d.ms} ms</span>
          {d.reason ? <span className="note"> {d.reason}</span> : null}
        </div>
      ))}
    </div>
  );
}
