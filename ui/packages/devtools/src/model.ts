/**
 * What the panes read, as plain functions: a frame's one-line summary, the lists kept on the page
 * as reads come in by cursor, a record's figures, a function's input parsed from what was typed.
 */

import type { SessionRecord } from "@harnix/core";

/** One frame as `devtools.frames` gives it. */
export interface FrameEntry {
  n: number;
  at_ms: number;
  method: string;
  seq?: number;
  turn_id?: string;
  kind?: string;
  last_seq?: number;
  frame?: unknown;
}

/** `devtools.frames`' answer. */
export interface FramesRead {
  frames: FrameEntry[];
  next: number;
  skipped: number;
  more: boolean;
  turns: string[];
  watch: { instance: string; session_id: string; since_ms: number; frames: number; last: number; lagged: number; ended: boolean };
}

/** One record as `devtools.turns` and its topic give it. */
export interface RecordEntry {
  n: number;
  at_ms: number;
  record: SessionRecord;
}

/** `devtools.turns`' answer, and the topic's value (which has no `skipped` or `more`). */
export interface RecordsRead {
  records: RecordEntry[];
  next: number;
  dropped: number;
  skipped?: number;
  more?: boolean;
}

/** One of the engine's plugin functions (`engine.plugin.functions`). */
export interface PluginFunction {
  name: string;
  plugin?: string;
  plugin_version?: string;
  description?: string;
  writes?: string[] | boolean | null;
  input_schema?: unknown;
}

/** The list kept on the page: `read`'s items after `kept`, the oldest dropped past `max`, each `n` once. */
export function appendRead<T extends { n: number }>(kept: readonly T[], read: readonly T[], max: number): T[] {
  const last = kept.length ? kept[kept.length - 1]!.n : 0;
  const fresh = read.filter((item) => item.n > last);
  const all = fresh.length ? [...kept, ...fresh] : [...kept];
  return all.length > max ? all.slice(all.length - max) : all;
}

/** A frame in a line: what it is, its seq, its turn. */
export function frameSummary(entry: FrameEntry): string {
  const parts = [entry.method.replace(/^harnix\./, "")];
  if (entry.kind) parts.push(entry.kind);
  if (entry.seq !== undefined) parts.push(`#${entry.seq}`);
  if (entry.last_seq !== undefined) parts.push(`after #${entry.last_seq}`);
  return parts.join(" · ");
}

/** The short form of an id, as a row shows it. */
export function shortId(id: string | undefined | null): string {
  if (!id) return "—";
  return id.length > 10 ? `${id.slice(0, 8)}…` : id;
}

/** A clock time to the millisecond, by this browser's clock. */
export function clock(ms: number): string {
  const d = new Date(ms);
  const pad = (n: number, w = 2) => String(n).padStart(w, "0");
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}.${pad(d.getMilliseconds(), 3)}`;
}

/** All of a usage's tokens: input, cache read and written, output. */
export function tokens(usage: unknown): number {
  if (!usage || typeof usage !== "object") return 0;
  const u = usage as Record<string, unknown>;
  const n = (k: string) => (typeof u[k] === "number" ? (u[k] as number) : 0);
  return n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens") + n("output_tokens");
}

/** A record's figures in a row: which session, how it ended, its calls, tokens and time. */
export interface RecordRow {
  kind: "turn" | "task";
  session: string;
  id: string;
  ended: string;
  calls?: number;
  tools?: number;
  tokens: number;
  ms?: number;
  partial: boolean;
  error?: string;
}

export function recordRow(record: SessionRecord): RecordRow {
  if (record.record === "task") {
    return {
      kind: "task",
      session: record.session_id,
      id: record.task_id,
      ended: record.status,
      tokens: tokens(record.usage),
      ...(record.ms != null ? { ms: record.ms } : {}),
      partial: false,
    };
  }
  return {
    kind: "turn",
    session: record.session_id,
    id: record.turn_id,
    ended: record.error ? "error" : (record.stop_reason ?? "—"),
    ...(record.api_calls != null ? { calls: record.api_calls } : {}),
    ...(record.tool_calls != null ? { tools: record.tool_calls } : {}),
    tokens: tokens(record.usage),
    ...(record.started_ms != null ? { ms: record.ended_ms - record.started_ms } : {}),
    partial: !!record.partial,
    ...(record.error ? { error: record.error.kind ?? (record.error.code != null ? String(record.error.code) : "error") } : {}),
  };
}

/** What was typed as a function's input: JSON, or nothing for `null`. */
export function parseInput(text: string): { ok: true; value: unknown } | { ok: false; error: string } {
  const trimmed = text.trim();
  if (!trimmed) return { ok: true, value: null };
  try {
    return { ok: true, value: JSON.parse(trimmed) as unknown };
  } catch (e) {
    return { ok: false, error: e instanceof Error ? e.message : String(e) };
  }
}

/** Whether a function says it writes. */
export function writes(fn: PluginFunction): boolean {
  return Array.isArray(fn.writes) ? fn.writes.length > 0 : !!fn.writes;
}

/** A recorded call, as the inspector hands it over (`host.navigate.open`'s selection) and the pane keeps it. */
export interface RerunTarget {
  instance: string;
  sessionId: string;
  index: number;
  generation?: number;
}

/** The selection `{ rerun: { instance, session_id, index, generation? } }`, or null when it is not one. */
export function rerunTarget(selection: unknown): RerunTarget | null {
  const rerun = (selection as { rerun?: unknown } | null)?.rerun as Record<string, unknown> | undefined;
  if (!rerun || typeof rerun !== "object") return null;
  const { instance, session_id: sessionId, index, generation } = rerun;
  if (typeof instance !== "string" || typeof sessionId !== "string" || !sessionId || !Number.isInteger(index) || (index as number) < 0) return null;
  return { instance, sessionId, index: index as number, ...(typeof generation === "number" ? { generation } : {}) };
}

/** `devtools.rerun`'s `edits`: blocks by their place in the recorded call, messages by theirs. */
export interface RerunEdits {
  system?: { index: number; text: string | null }[];
  drop_messages?: number[];
}

/**
 * What the person changed, as the engine takes it: each block whose text is not the recorded one
 * (`null` is taken out), each message dropped once and in order; null when nothing was changed.
 */
export function rerunEdits(recorded: readonly { text?: string | null }[], edited: readonly (string | null | undefined)[], dropped: Iterable<number>): RerunEdits | null {
  const system: { index: number; text: string | null }[] = [];
  recorded.forEach((block, index) => {
    const now = edited[index];
    if (now === undefined) return;
    if (now === null || now !== (block.text ?? "")) system.push({ index, text: now });
  });
  const messages = [...new Set(dropped)].filter((n) => Number.isInteger(n) && n >= 0).sort((a, b) => a - b);
  if (!system.length && !messages.length) return null;
  return { ...(system.length ? { system } : {}), ...(messages.length ? { drop_messages: messages } : {}) };
}

/** One step of `diff.tool_uses`: the two calls at a place, and their arguments when the names agree. */
export interface RerunStep {
  status: "same" | "args_differ" | "name_differs";
  recorded: string | null;
  live: string | null;
  args?: { key: string; same: boolean; recorded?: unknown; live?: unknown }[];
}

/** How the new answer differs from the recorded one (`session.rerunCall`'s `diff`). */
export interface RerunDiff {
  same: boolean;
  text: { same: boolean; recorded: string; live: string };
  tool_uses: { same: boolean; steps: RerunStep[] };
  stop_reason: { same: boolean; recorded: string | null; live: string | null };
  usage: { recorded: Record<string, unknown> | null; live: Record<string, unknown> | null };
}

/** What `devtools.rerun` answers: the engine's answer, and how long it took. */
export interface RerunRead {
  answer: {
    session_id: string;
    index: number;
    generation: number;
    provider: string | null;
    model: string | null;
    response: {
      status: string;
      text: string;
      thinking_chars?: number;
      tool_uses: { id?: string; name: string; input?: unknown }[];
      stop_reason: string | null;
      usage: Record<string, unknown> | null;
      ttft_ms?: number | null;
      duration_ms?: number | null;
      error?: unknown;
    };
    diff: RerunDiff;
  };
  ms: number;
}

/** The two usages side by side, a row per figure either has, in the order they came. */
export function usageRows(recorded: Record<string, unknown> | null | undefined, live: Record<string, unknown> | null | undefined): { key: string; recorded?: number; live?: number }[] {
  const keys: string[] = [];
  for (const u of [recorded, live]) for (const [k, v] of Object.entries(u ?? {})) if (typeof v === "number" && !keys.includes(k)) keys.push(k);
  return keys.map((key) => {
    const at = (u: Record<string, unknown> | null | undefined) => (typeof u?.[key] === "number" ? (u[key] as number) : undefined);
    const a = at(recorded);
    const b = at(live);
    return { key, ...(a !== undefined ? { recorded: a } : {}), ...(b !== undefined ? { live: b } : {}) };
  });
}

/** A step in a line: the tool on each side, and the arguments that differ. */
export function stepLine(step: RerunStep): string {
  const side = (name: string | null) => name ?? "—";
  if (step.status === "same") return side(step.recorded);
  const differing = (step.args ?? []).filter((a) => !a.same).map((a) => a.key);
  return `${side(step.recorded)} → ${side(step.live)}${differing.length ? ` (${differing.join(", ")})` : ""}`;
}

/** A recorded message's text in a line: its text parts, else what its other parts are. */
export function messageLine(content: unknown): string {
  if (typeof content === "string") return content;
  if (!Array.isArray(content)) return "";
  return content
    .map((part: { type?: string; text?: unknown; name?: unknown }) => (typeof part?.text === "string" ? part.text : part?.type === "tool_use" && typeof part.name === "string" ? `[${part.name}]` : `[${part?.type ?? "?"}]`))
    .join(" ");
}
