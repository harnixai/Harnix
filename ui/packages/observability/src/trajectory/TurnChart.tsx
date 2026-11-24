/**
 * "This turn": one turn's calls side by side — the call's place in the turn across, its input tokens
 * up (fresh, written to the cache and read from it, stacked), coloured by whose call it was: the
 * session's own, a sub-agent's, or one beside the turn. Above the bars, the events: a compaction, the
 * provider changing, the cache breaking. A call clicked opens in the inspector.
 */

import { compact, useT } from "@harnix/react";

import { callKey, type CallKind, type TurnMarker, type TurnPoint, type TurnTimeline } from "./model.ts";

const BAR = 16;
const GAP = 6;
const PLOT = 72;
const LANE = 14;

const GLYPH: Record<TurnMarker["kind"], string> = {
  compact: "M0,-5 L5,0 L0,5 L-5,0 Z",
  switch: "M0,-5 L5,4 L-5,4 Z",
  cache: "M0,0 m-4.5,0 a4.5,4.5 0 1,0 9,0 a4.5,4.5 0 1,0 -9,0",
};

export function TurnChart({ ordinal, timeline, selected, onPick }: { ordinal: number; timeline: TurnTimeline; selected: number | null; onPick: (index: number) => void }) {
  const tr = useT();
  const { points, markers, max } = timeline;
  const width = points.length * (BAR + GAP) + GAP;
  const height = LANE + PLOT + 2;
  const markersAt = (x: number) => markers.filter((m) => m.x === x);
  const label = (m: TurnMarker) => (m.kind === "switch" ? tr("trajectory.turn.switch", { from: m.from ?? "", to: m.call.provider }) : m.kind === "cache" ? tr("trajectory.turn.cache", { block: m.block ?? "" }) : tr("trajectory.turn.compact"));
  return (
    <div className="traj-turnchart" data-testid="turn-chart" data-turn={ordinal}>
      <div className="traj-turnchart-head">
        <b>{tr("trajectory.turn.title", { turn: ordinal })}</b>
        <span className="muted">{tr("trajectory.turn.axis", { max: compact(max) })}</span>
      </div>
      <div className="traj-turnchart-plot">
        <svg width={width} height={height} viewBox={`0 0 ${width} ${height}`} role="group" aria-label={tr("trajectory.turn.title", { turn: ordinal })}>
          <line className="base" x1={0} x2={width} y1={LANE + PLOT} y2={LANE + PLOT} />
          {points.map((p) => (
            <PointBar key={callKey(p.call)} p={p} max={max} selected={selected === p.call.index} onPick={onPick} />
          ))}
          {points.map((p) =>
            markersAt(p.x).map((m, i) => (
              <path key={`${p.x}:${m.kind}`} className={`mk ${m.kind}`} data-testid="turn-marker" data-kind={m.kind} data-call={m.call.index} transform={`translate(${GAP + p.x * (BAR + GAP) + BAR / 2 + (i - (markersAt(p.x).length - 1) / 2) * 11},${LANE / 2})`} d={GLYPH[m.kind]}>
                <title>{label(m)}</title>
              </path>
            )),
          )}
        </svg>
      </div>
      <div className="traj-legend">
        <span className="own">{tr("trajectory.turn.own")}</span>
        <span className="agent">{tr("trajectory.turn.agent")}</span>
        <span className="side">{tr("trajectory.turn.side")}</span>
        <span className="read">{tr("trajectory.turn.read")}</span>
        <span className="write">{tr("trajectory.turn.write")}</span>
        {(["compact", "switch", "cache"] as const).map((k) => (markers.some((m) => m.kind === k) ? <span key={k} className={`mk ${k}`}>{tr(`trajectory.turn.mk.${k}`)}</span> : null))}
      </div>
    </div>
  );
}

function PointBar({ p, max, selected, onPick }: { p: TurnPoint; max: number; selected: boolean; onPick: (index: number) => void }) {
  const tr = useT();
  const x = GAP + p.x * (BAR + GAP);
  const base = LANE + PLOT;
  const h = (n: number) => (n / max) * PLOT;
  // Bottom up: fresh input, what was written to the cache, what was read from it.
  const parts: { key: "fresh" | "write" | "read"; n: number }[] = [
    { key: "fresh", n: p.fresh },
    { key: "write", n: p.write },
    { key: "read", n: p.read },
  ];
  let y = base;
  const kind: CallKind = p.kind;
  const open = () => onPick(p.call.index);
  return (
    <g
      className={`pt ${kind}${selected ? " on" : ""}`}
      data-testid="turn-point"
      data-call={p.call.index}
      data-kind={kind}
      role="button"
      tabIndex={0}
      aria-label={`#${p.call.index + 1} ${tr(`trajectory.turn.${kind}`)} ${compact(p.total)}`}
      onClick={open}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          open();
        }
      }}
    >
      <rect className="hit" x={x - GAP / 2} y={LANE} width={BAR + GAP} height={PLOT} />
      {parts.map(({ key, n }) => {
        const hh = h(n);
        y -= hh;
        return n > 0 ? <rect key={key} className={`seg ${key}`} x={x} y={y} width={BAR} height={Math.max(hh, 1)} /> : null;
      })}
      <title>{`#${p.call.index + 1} · ${p.call.model} · ${tr("trajectory.turn.tip", { fresh: compact(p.fresh), read: compact(p.read), write: compact(p.write) })}${p.call.purpose ? ` · ${p.call.purpose}` : ""}`}</title>
    </g>
  );
}
