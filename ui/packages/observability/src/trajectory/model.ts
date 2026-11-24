/**
 * The trajectory's shape, apart from React: a session's recorded calls grouped by turn — the
 * person's words, each model call with the tool calls it asked for, the sub-agents' calls, the
 * calls beside the turns (compaction, memory, a title) — flattened into the rows a list draws, with
 * what is collapsed, searched for, filtered and narrowed to a stretch of time; the time overview's
 * arithmetic; which call a turn's feedback marks.
 *
 * The turns come from `harnix.session.outline` (every turn of the transcript, with a flow's station
 * marks), the calls from `observability.trace` (the current run's recording). A turn the recording
 * has no calls for is still listed, with its words alone; a call whose turn the outline does not
 * name is listed under its recorded turn number.
 */

import type { CallSummary, Feedback, OutlineMark, OutlineTurn, ToolUseSummary } from "@harnix/core";

/* ── groups ───────────────────────────────────────────────────────────── */

/** The calls of one sub-agent in a turn: one group per sub-agent session. */
export interface AgentGroup {
  key: string;
  sessionId: string;
  agentType: string | null;
  calls: CallSummary[];
}

/** One turn as the trajectory lists it. */
export interface TurnGroup {
  key: string;
  /** The outline's turn id, or the recording's when the outline has none for it. */
  turnId: string | null;
  /** The recorded number of the turn, when it has calls: what `observability.turns` sums it under. */
  number: number | null;
  /** Its place among the turns listed, from 1. */
  ordinal: number;
  seq: number | null;
  at: string | null;
  prompt: string;
  reply: string;
  marks: OutlineMark[];
  /** The session's own model calls, in order. */
  calls: CallSummary[];
  /** The calls beside the turn: compaction, memory, a title. */
  aux: CallSummary[];
  agents: AgentGroup[];
  /** The calls beside every turn that name no turn the recording has: listed last, by time. */
  between: boolean;
}

/** The recorded turn a call is of: its id when the recording says, else its number. */
function turnKeyOf(call: CallSummary): string {
  return call.turn_id ?? `turn:${call.turn}`;
}

/** From when a call was sent to its end, in ms since the epoch; null without timing. */
export function spanOf(call: CallSummary): [number, number] | null {
  const sent = call.timing?.sent_at ?? call.ts;
  if (sent == null || !Number.isFinite(sent)) return null;
  return [sent, sent + Math.max(call.duration_ms ?? 0, 0)];
}

/**
 * The turns, grouped: the outline's turns in their order, each with the recording's calls that name
 * it; then the recorded turns the outline does not know, by number; then, when any, the calls beside
 * the turns that name no listed turn. A sub-agent's calls go under the turn whose own calls were
 * running when the sub-agent first called the model, else the nearest turn before it.
 */
export function groupTurns(outline: readonly OutlineTurn[], calls: readonly CallSummary[]): TurnGroup[] {
  const groups: TurnGroup[] = [];
  const byKey = new Map<string, TurnGroup>();
  const add = (group: TurnGroup) => {
    groups.push(group);
    byKey.set(group.key, group);
    return group;
  };
  for (const turn of outline) {
    const key = turn.turn_id ?? `seq:${turn.seq}`;
    if (byKey.has(key)) continue;
    add({ key, turnId: turn.turn_id, number: null, ordinal: 0, seq: turn.seq, at: turn.at, prompt: turn.prompt, reply: turn.reply, marks: turn.marks ?? [], calls: [], aux: [], agents: [], between: false });
  }
  const own = calls.filter((c) => !c.parent_session_id);
  const recorded = (call: CallSummary): TurnGroup => {
    const key = turnKeyOf(call);
    return byKey.get(key) ?? add({ key, turnId: call.turn_id, number: null, ordinal: 0, seq: null, at: null, prompt: "", reply: "", marks: [], calls: [], aux: [], agents: [], between: false });
  };
  // The turns' own calls first; a turn the outline lacks is listed after the outline's, by its number.
  const listed = new Set(byKey.keys());
  for (const call of own.filter((c) => !c.purpose)) recorded(call).calls.push(call);
  const unknown = groups.filter((g) => !listed.has(g.key)).sort((a, b) => (a.calls[0]?.turn ?? 0) - (b.calls[0]?.turn ?? 0));
  groups.splice(0, groups.length, ...groups.filter((g) => listed.has(g.key)), ...unknown);
  // Beside the turns: with their turn when it is listed — by id, or by the recorded number of a
  // turn whose own calls are here (a title or a memory call names the number alone) — else between the turns.
  const byNumber = new Map<number, TurnGroup>();
  for (const group of groups) if (group.calls.length && !byNumber.has(group.calls[0]!.turn)) byNumber.set(group.calls[0]!.turn, group);
  let between: TurnGroup | null = null;
  for (const call of own.filter((c) => c.purpose)) {
    const group = byKey.get(turnKeyOf(call)) ?? (call.turn_id == null ? byNumber.get(call.turn) : undefined);
    if (group) group.aux.push(call);
    else {
      between ??= { key: "between", turnId: null, number: null, ordinal: 0, seq: null, at: null, prompt: "", reply: "", marks: [], calls: [], aux: [], agents: [], between: true };
      between.aux.push(call);
    }
  }
  // Sub-agents: by session, under the turn running when they started.
  const agents = new Map<string, AgentGroup>();
  for (const call of calls.filter((c) => c.parent_session_id)) {
    let group = agents.get(call.session_id);
    if (!group) agents.set(call.session_id, (group = { key: `agent:${call.session_id}`, sessionId: call.session_id, agentType: call.agent_type, calls: [] }));
    group.calls.push(call);
  }
  const withCalls = groups.filter((g) => g.calls.length);
  for (const agent of agents.values()) {
    const first = spanOf(agent.calls[0]!)?.[0] ?? agent.calls[0]!.ts;
    let home: TurnGroup | undefined;
    for (const group of withCalls) {
      const from = spanOf(group.calls[0]!)?.[0] ?? group.calls[0]!.ts;
      const last = group.calls[group.calls.length - 1]!;
      const to = spanOf(last)?.[1] ?? last.ts;
      if (first >= from && first <= to) {
        home = group;
        break;
      }
      if (first >= from) home = group;
    }
    (home ?? withCalls[withCalls.length - 1] ?? recorded(agent.calls[0]!)).agents.push(agent);
  }
  for (const group of groups) group.agents.sort((a, b) => (spanOf(a.calls[0]!)?.[0] ?? 0) - (spanOf(b.calls[0]!)?.[0] ?? 0));
  if (between) {
    between.aux.sort((a, b) => a.ts - b.ts);
    groups.push(between);
  }
  groups.forEach((group, i) => {
    group.ordinal = i + 1;
    group.number = group.calls[0]?.turn ?? null;
  });
  return groups;
}

/* ── rows ─────────────────────────────────────────────────────────────── */

export type Row =
  | { kind: "turn"; key: string; group: TurnGroup; depth: 0 }
  | { kind: "user"; key: string; group: TurnGroup; depth: 1 }
  | { kind: "call"; key: string; group: TurnGroup; call: CallSummary; agent: AgentGroup | null; depth: 1 | 2; feedback: Feedback | null }
  | { kind: "tool"; key: string; group: TurnGroup; call: CallSummary; tool: ToolUseSummary; depth: 2 | 3 }
  | { kind: "agent"; key: string; group: TurnGroup; agent: AgentGroup; depth: 1 }
  | { kind: "aux"; key: string; group: TurnGroup; call: CallSummary; depth: 1 };

export type Filter = "all" | "failed" | "tools";

/** What narrows the rows: the filter, the words searched for, the stretch of time dragged. */
export interface Narrowing {
  filter: Filter;
  query: string;
  range: [number, number] | null;
}

/** Which levels are folded, and the keys folded or unfolded against their level. */
export interface Folding {
  turns: boolean;
  calls: boolean;
  agents: boolean;
  /** Keys whose state is the opposite of their level's. */
  against: ReadonlySet<string>;
}

export const UNFOLDED: Folding = { turns: false, calls: false, agents: false, against: new Set() };

export function folded(folding: Folding, level: "turns" | "calls" | "agents", key: string): boolean {
  return folding.against.has(key) ? !folding[level] : folding[level];
}

/** Fold or unfold one key against its level. */
export function toggleFold(folding: Folding, level: "turns" | "calls" | "agents", key: string): Folding {
  const against = new Set(folding.against);
  if (against.has(key)) against.delete(key);
  else against.add(key);
  return { ...folding, against };
}

/** Fold or unfold a whole level: what was set against it is forgotten. */
export function foldLevel(folding: Folding, level: "turns" | "calls" | "agents", fold: boolean): Folding {
  return { ...folding, [level]: fold, against: new Set() };
}

export function callKey(call: CallSummary): string {
  return `call:${call.index}`;
}

export function failed(call: CallSummary): boolean {
  return call.status === "error";
}

/** What a search over a call looks in: the model, its purpose, its words, each tool's name and input. */
export function searchable(call: CallSummary): string {
  return [call.model, call.purpose ?? "", call.output.text_preview ?? "", ...call.tools.flatMap((tool) => [tool.name, tool.input_preview ?? ""])].join("\n").toLowerCase();
}

export function overlaps(call: CallSummary, [from, to]: [number, number]): boolean {
  const span = spanOf(call);
  return span != null && span[0] <= to && span[1] >= from;
}

/** Whether a call passes the narrowing. */
export function passes(call: CallSummary, narrowing: Narrowing): boolean {
  const needle = narrowing.query.trim().toLowerCase();
  return (
    (narrowing.filter === "failed" ? failed(call) : narrowing.filter === "tools" ? call.tools.length > 0 : true) &&
    (!needle || searchable(call).includes(needle)) &&
    (!narrowing.range || overlaps(call, narrowing.range))
  );
}

export function narrowed(narrowing: Narrowing): boolean {
  return narrowing.filter !== "all" || narrowing.query.trim() !== "" || narrowing.range !== null;
}

/** The feedback that stands on each turn: the last given, taken back ones gone; a rating of one call keeps its id. */
export function feedbackByTurn(entries: Iterable<Feedback | null>): Map<string, Feedback> {
  const standing = new Map<string, Feedback>();
  for (const feedback of entries) {
    if (!feedback) continue;
    if (feedback.rating) standing.set(feedback.turn_id, feedback);
    else standing.delete(feedback.turn_id);
  }
  return standing;
}

/**
 * The rows to draw: the turns from `from` on (the earlier ones wait for "earlier"), each unfolded
 * into its words, calls, tools, sub-agents and calls beside it, as the folding says — except that
 * with a narrowing in force a call that passes is shown with its turn whatever is folded, so a search
 * finds what is folded away, and a turn none of whose calls pass is left out.
 */
export function rowsOf(groups: readonly TurnGroup[], from: number, folding: Folding, narrowing: Narrowing, feedback: ReadonlyMap<string, Feedback>): Row[] {
  const rows: Row[] = [];
  const searching = narrowed(narrowing);
  for (const group of groups.slice(Math.max(0, from))) {
    const calls = group.calls.filter((c) => passes(c, narrowing));
    const aux = group.aux.filter((c) => passes(c, narrowing));
    const agents = group.agents.map((agent) => ({ agent, calls: agent.calls.filter((c) => passes(c, narrowing)) })).filter((a) => a.calls.length);
    if (searching && !calls.length && !aux.length && !agents.length) continue;
    rows.push({ kind: "turn", key: group.key, group, depth: 0 });
    if (!searching && folded(folding, "turns", group.key)) continue;
    if (group.prompt && !searching) rows.push({ kind: "user", key: `${group.key}:user`, group, depth: 1 });
    const last = group.calls[group.calls.length - 1] ?? null;
    const rated = group.turnId ? (feedback.get(group.turnId) ?? null) : null;
    const pushCall = (call: CallSummary, agent: AgentGroup | null, depth: 1 | 2) => {
      rows.push({ kind: "call", key: callKey(call), group, call, agent, depth, feedback: !agent && call === last ? rated : null });
      if (!searching && folded(folding, "calls", callKey(call))) return;
      for (const tool of call.tools) rows.push({ kind: "tool", key: `${callKey(call)}:${tool.id}`, group, call, tool, depth: depth === 1 ? 2 : 3 });
    };
    for (const call of calls) pushCall(call, null, 1);
    for (const { agent, calls: own } of agents) {
      rows.push({ kind: "agent", key: agent.key, group, agent, depth: 1 });
      if (!searching && folded(folding, "agents", agent.key)) continue;
      for (const call of own) pushCall(call, agent, 2);
    }
    for (const call of aux) rows.push({ kind: "aux", key: callKey(call), group, call, depth: 1 });
  }
  return rows;
}

/** How tall each row is drawn, for the list to draw only what is in view. */
export const ROW_HEIGHT: Record<Row["kind"], number> = { turn: 36, user: 30, call: 46, tool: 28, agent: 30, aux: 30 };

/** The rows in view, and the room above and below them, for a scroll position and a viewport. */
export function window(rows: readonly Row[], scrollTop: number, height: number, overscan = 6): { start: number; end: number; above: number; below: number; total: number } {
  let total = 0;
  const tops: number[] = [];
  for (const row of rows) {
    tops.push(total);
    total += ROW_HEIGHT[row.kind];
  }
  let start = 0;
  while (start < rows.length - 1 && tops[start + 1]! <= scrollTop) start += 1;
  let end = start;
  while (end < rows.length && tops[end]! < scrollTop + height) end += 1;
  start = Math.max(0, start - overscan);
  end = Math.min(rows.length, end + overscan);
  const above = tops[start] ?? 0;
  const below = total - (end < rows.length ? tops[end]! : total);
  return { start, end, above, below, total };
}

/* ── the time overview ────────────────────────────────────────────────── */

export interface Bar {
  call: CallSummary;
  /** 0: the session's own calls; 1: its sub-agents'. */
  lane: 0 | 1;
  from: number;
  to: number;
  /** When the first chunk came, if it did: the bar is split there. */
  first: number | null;
}

/** When the tools ran: between two of a turn's own calls. */
export interface Gap {
  key: string;
  from: number;
  to: number;
}

export interface Overview {
  start: number;
  end: number;
  bars: Bar[];
  gaps: Gap[];
}

/** Every timed call as a bar, the tools' time between a turn's calls as gaps, and the whole stretch. */
export function overviewOf(groups: readonly TurnGroup[]): Overview | null {
  const bars: Bar[] = [];
  const gaps: Gap[] = [];
  for (const group of groups) {
    const own = group.calls.map((call) => ({ call, span: spanOf(call) })).filter((x): x is { call: CallSummary; span: [number, number] } => x.span != null);
    own.forEach(({ call, span }, i) => {
      bars.push({ call, lane: 0, from: span[0], to: span[1], first: call.timing?.ttft_ms != null ? span[0] + call.timing.ttft_ms : null });
      const next = own[i + 1];
      if (next && next.span[0] > span[1]) gaps.push({ key: `${call.index}-${next.call.index}`, from: span[1], to: next.span[0] });
    });
    for (const call of group.aux) {
      const span = spanOf(call);
      if (span) bars.push({ call, lane: 0, from: span[0], to: span[1], first: call.timing?.ttft_ms != null ? span[0] + call.timing.ttft_ms : null });
    }
    for (const agent of group.agents) {
      for (const call of agent.calls) {
        const span = spanOf(call);
        if (span) bars.push({ call, lane: 1, from: span[0], to: span[1], first: call.timing?.ttft_ms != null ? span[0] + call.timing.ttft_ms : null });
      }
    }
  }
  if (!bars.length) return null;
  const start = Math.min(...bars.map((b) => b.from));
  const end = Math.max(start + 1, ...bars.map((b) => b.to));
  return { start, end, bars, gaps };
}

/** The stretch shown after a wheel at `at` (a 0..1 place in it), zoomed by `factor` (above 1: out), within the whole. */
export function zoomed(shown: [number, number], whole: [number, number], at: number, factor: number): [number, number] {
  const length = shown[1] - shown[0];
  const least = Math.max((whole[1] - whole[0]) / 1000, 1);
  const next = Math.min(Math.max(length * factor, least), whole[1] - whole[0]);
  const pivot = shown[0] + Math.min(Math.max(at, 0), 1) * length;
  let from = pivot - Math.min(Math.max(at, 0), 1) * next;
  from = Math.max(whole[0], Math.min(from, whole[1] - next));
  return [from, from + next];
}

/** Where a time falls in a stretch, 0..1. */
export function placeOf(t: number, [from, to]: [number, number]): number {
  return Math.min(Math.max((t - from) / Math.max(to - from, 1), 0), 1);
}

/* ── the cache ────────────────────────────────────────────────────────── */

/** A system block as far as the cache is concerned: where it came from, its words, and whether it carries a cache marker. */
export interface CacheBlock {
  source?: string | null;
  text?: string;
  cache?: unknown;
}

/** Where a call's cached prefix stops matching the call before. */
export interface CacheBreak {
  /** The first system block that differs, from 1. */
  block: number;
  /** Its source, or `#N` when the recording names none. */
  source: string;
}

/**
 * Where the cache is invalidated between two calls' system blocks: compared by position, the first
 * block that differs (or is added or taken away), when a block from there on carries a cache marker
 * (a marker before it still holds). Null when the blocks match, or no marker sits at or after the change.
 */
export function cacheBreak(before: readonly CacheBlock[], after: readonly CacheBlock[]): CacheBreak | null {
  const length = Math.max(before.length, after.length);
  let at = -1;
  for (let i = 0; i < length; i += 1) {
    const a = before[i];
    const b = after[i];
    if (!a || !b || (a.text ?? "") !== (b.text ?? "") || (a.source ?? null) !== (b.source ?? null)) {
      at = i;
      break;
    }
  }
  if (at < 0) return null;
  const marked = [...before.slice(at), ...after.slice(at)].some((block) => block.cache != null);
  if (!marked) return null;
  const named = after[at] ?? before[at]!;
  return { block: at + 1, source: named.source ?? `#${at + 1}` };
}

/* ── a turn's calls over time ─────────────────────────────────────────── */

/** Whose a call is: the session's own loop, a sub-agent's, or a call beside the turn (compaction, memory, a title). */
export type CallKind = "own" | "agent" | "side";

/** One call on a turn's timeline: its place in the turn and the input it sent, split by how the cache served it. */
export interface TurnPoint {
  call: CallSummary;
  /** The call's place in the turn, from 0, in recording order. */
  x: number;
  kind: CallKind;
  /** Input tokens not from the cache. */
  fresh: number;
  /** Input tokens read from the cache. */
  read: number;
  /** Input tokens written to the cache. */
  write: number;
  /** The three, summed. */
  total: number;
}

/** What happened at a call: compaction, the provider changing, the cache's prefix breaking. */
export interface TurnMarker {
  kind: "compact" | "switch" | "cache";
  /** The point's place, the same as `TurnPoint.x`. */
  x: number;
  call: CallSummary;
  /** `switch`: the provider before; `cache`: the first system block that differs. */
  from?: string;
  block?: string;
}

export interface TurnTimeline {
  points: TurnPoint[];
  markers: TurnMarker[];
  /** The tallest stack, for the axis; at least 1. */
  max: number;
}

export function kindOf(call: CallSummary): CallKind {
  return call.parent_session_id ? "agent" : call.purpose ? "side" : "own";
}

/** A call's input in three parts, the way the usage tab splits it. */
export function inputOf(usage: CallSummary["usage"]): { fresh: number; read: number; write: number } {
  return { fresh: usage?.input_tokens ?? 0, read: usage?.cache_read_input_tokens ?? 0, write: usage?.cache_creation_input_tokens ?? 0 };
}

/**
 * Where the cache broke between two own calls, from what a row knows of them: the system blocks'
 * fingerprints stand for their text, every block counts as marked, and the later call must have
 * written to the cache (a prefix that broke is rewritten). Null when the blocks match or nothing was written.
 */
export function callCacheBreak(before: CallSummary, after: CallSummary): CacheBreak | null {
  if ((after.usage?.cache_creation_input_tokens ?? 0) <= 0) return null;
  const blocks = (call: CallSummary): CacheBlock[] => call.input.system.map((b) => ({ source: b.source, text: b.digest ?? `${b.chars}`, cache: true }));
  return cacheBreak(blocks(before), blocks(after));
}

/**
 * A turn's calls — its own, the sub-agents' and the ones beside it — in recording order, each with
 * its input split by cache, and the events among them: a compaction (`purpose: "compact"`), a
 * provider that differs from the session's call before, and the cache breaking between two own
 * loop calls. Null when the turn has no calls.
 */
export function turnTimeline(group: TurnGroup): TurnTimeline | null {
  const all = [...group.calls, ...group.aux, ...group.agents.flatMap((a) => a.calls)].sort((a, b) => a.index - b.index);
  if (!all.length) return null;
  const points: TurnPoint[] = all.map((call, x) => {
    const parts = inputOf(call.usage);
    return { call, x, kind: kindOf(call), ...parts, total: parts.fresh + parts.read + parts.write };
  });
  const markers: TurnMarker[] = [];
  let prevOwn: CallSummary | null = null;
  let prevLoop: CallSummary | null = null;
  for (const point of points) {
    const { call } = point;
    if (call.purpose === "compact" || call.purpose === "compaction") markers.push({ kind: "compact", x: point.x, call });
    if (point.kind === "agent") continue;
    if (prevOwn && prevOwn.provider !== call.provider) markers.push({ kind: "switch", x: point.x, call, from: prevOwn.provider });
    prevOwn = call;
    if (point.kind !== "own") continue;
    const broke = prevLoop ? callCacheBreak(prevLoop, call) : null;
    if (broke) markers.push({ kind: "cache", x: point.x, call, block: broke.source });
    prevLoop = call;
  }
  return { points, markers, max: Math.max(1, ...points.map((p) => p.total)) };
}

/** The turn a call belongs to: among its own calls, the side calls or a sub-agent's. */
export function turnOfCall(groups: readonly TurnGroup[], index: number | null): TurnGroup | null {
  if (index == null) return null;
  return groups.find((g) => g.calls.some((c) => c.index === index) || g.aux.some((c) => c.index === index) || g.agents.some((a) => a.calls.some((c) => c.index === index))) ?? null;
}
