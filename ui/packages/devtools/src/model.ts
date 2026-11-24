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
