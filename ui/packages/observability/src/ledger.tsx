/**
 * The usage ledger (the `metrics` extension), where the product has it: what was actually used,
 * since the ledger began, read for the usage summary (`metrics.usage`, `metrics.tools`) in place of
 * the recordings; and its settings section — recording on or off, how many days it keeps, clearing
 * it (`metrics.status`, `metrics.configure`, `metrics.clear`).
 *
 * The ledger is on this machine, in the extension's own directory, and holds names, counts and
 * times, nothing anyone said.
 */

import { useCallback, useEffect, useState } from "react";
import { emptyTotals, errorText, type UsageRow, type UsageTotals } from "@harnix/core";
import type { LedgerCost, LedgerFigures, LedgerGroup, LedgerParts, LedgerPrice, LedgerStatus, LedgerTool, LedgerUsage } from "./generated/ledger.ts";
import { FieldForm, Input, SettingsRow, SettingsValue, fileSize, useT, Button, type FieldDoc, type FieldStore, type HostApi, type HostSessionRef } from "@harnix/react";
import { TRAJECTORY_VIEW } from "./shared.tsx";

/** The backend extension the ledger is. */
export const METRICS = "metrics";

/** Whether the product has the ledger, by the extensions `harnix.hello` listed. */
export function hasLedger(host: HostApi): boolean {
  try {
    return Boolean(host.extensions?.list().some((e) => e.id === METRICS && e.enabled));
  } catch {
    return false;
  }
}

export type { LedgerCost, LedgerFigures, LedgerGroup, LedgerParts, LedgerPrice, LedgerStatus, LedgerTool, LedgerUsage };

/** The dimensions whose rows carry a cost the tables show. */
export type CostDim = "day" | "project" | "model" | "provider" | "scene";

/** One session of the "heaviest sessions" table. */
export interface SessionSpend {
  /** `<instance>/<session_id>`. */
  key: string;
  instance: string;
  sessionId: string;
  project: string | null;
  total: number;
  calls: number;
  cost?: LedgerCost;
  /** The turn with the most tokens in it, where a row leads to. */
  peakTurn: string | null;
}

/** What the summary draws from the ledger past what it draws from the recordings. */
export interface LedgerExtras {
  byProvider: UsageRow[];
  byScene: UsageRow[];
  /** The cost of each row of the tables, by dimension then by the row's key; a row with no price has none. */
  costs: Record<CostDim, Map<string, LedgerCost>>;
  /** What the totals cost; absent when no model in the window has a price. */
  cost?: LedgerCost;
  topSessions: SessionSpend[];
  tools: LedgerTool[];
  parts?: LedgerParts;
  /** When the ledger's oldest row was written. */
  recordedSince: number | null;
  /** Records the ledger lost in the window. */
  dropped: number;
  enabled: boolean;
}

/** A ledger's figures as a row of the summary's tables. */
export function figuresRow(key: string, f: LedgerFigures): UsageRow {
  const u = f.usage;
  const input = u.input_tokens;
  const output = u.output_tokens;
  const cacheRead = u.cache_read_input_tokens;
  const cacheWrite = u.cache_creation_input_tokens;
  return { key, sessions: f.sessions, calls: f.api_calls, auxiliary: 0, errors: f.errors, input, output, cacheRead, cacheWrite, total: input + output + cacheRead + cacheWrite, modelMs: f.model_ms };
}

/** The totals as the summary's. */
export function figuresTotals(f: LedgerFigures): UsageTotals {
  const { key: _key, ...totals } = figuresRow("", f);
  return totals;
}

/** A grouped answer's rows, keyed by `dim`'s value (`""` for none), most tokens first. */
export function groupRows(answer: LedgerUsage, dim: string): UsageRow[] {
  return answer.groups.map((g) => figuresRow(g.key[dim] ?? "", g)).sort((a, b) => b.total - a.total);
}

/** By day, every day of the window, oldest first; a day nothing was used on is 0. */
export function dayRows(answer: LedgerUsage, days: readonly string[]): UsageRow[] {
  const by = new Map(answer.groups.map((g) => [g.key.day ?? "", figuresRow(g.key.day ?? "", g)]));
  return days.map((day) => by.get(day) ?? { key: day, ...emptyTotals() });
}

/** The dimensions the summary reads: one table each, from one `metrics.usage` call. */
const DIMS = ["day", "project", "model", "provider", "scene"] as const;
/** The table of sessions, with the project each ran in. */
const SESSIONS = ["session", "project"] as const;
/** How many sessions the "heaviest" table lists. */
const TOP_SESSIONS = 10;

/** A cost as text: each currency's amount, `—` when there is none; `≥` when some tokens had no price. */
export function costText(cost: LedgerCost | undefined | null): string {
  if (!cost) return "—";
  const parts = Object.entries(cost.amounts).map(([currency, amount]) => `${amount < 1 ? amount.toFixed(4) : amount.toFixed(2)} ${currency}`);
  if (!parts.length) return "—";
  return `${cost.unpriced_tokens > 0 ? "≥ " : ""}${parts.join(" + ")}`;
}

/** The first of a cost's amounts, for sorting a column. */
export function costValue(cost: LedgerCost | undefined | null): number {
  return cost ? Object.values(cost.amounts).reduce((a, b) => a + b, 0) : -1;
}

/** What the summary is made of, read from the ledger. */
export interface LedgerRead {
  since: number;
  days: string[];
  totals: UsageTotals;
  byDay: UsageRow[];
  byProject: UsageRow[];
  byModel: UsageRow[];
  extras: LedgerExtras;
}

/** The ledger's last `days` days at `offset`, by each of the summary's dimensions (one call), and its tools. */
export async function readLedger(host: HostApi, days: number, offset: number): Promise<LedgerRead> {
  const [answer, tools] = await Promise.all([
    host.call<LedgerUsage>("metrics.usage", { days, tz_offset_min: offset, by_sets: [...DIMS.map((dim) => [dim]), [...SESSIONS]] }),
    host.call<{ tools?: LedgerTool[] }>("metrics.tools", { days, tz_offset_min: offset }),
  ]);
  return fromLedger(answer, tools.tools ?? []);
}

/** The summary from `metrics.usage`'s one answer, whose sets are by day, project, model, provider and scene. */
export function fromLedger(answer: LedgerUsage, tools: readonly LedgerTool[]): LedgerRead {
  const set = (dim: (typeof DIMS)[number]): LedgerUsage => ({ ...answer, groups: answer.sets.find((s) => s.by.length === 1 && s.by[0] === dim)?.groups ?? [] });
  const byDay = set("day");
  const costs = Object.fromEntries(
    DIMS.map((dim) => [dim, new Map(set(dim).groups.flatMap((g) => (g.cost ? [[g.key[dim] ?? "", g.cost] as const] : [])))]),
  ) as Record<CostDim, Map<string, LedgerCost>>;
  const sessions = answer.sets.find((s) => s.by.length === 2 && s.by[0] === SESSIONS[0] && s.by[1] === SESSIONS[1])?.groups ?? [];
  const topSessions: SessionSpend[] = sessions
    .flatMap((g) => {
      const key = g.key.session;
      const at = key ? key.indexOf("/") : -1;
      if (!key || at <= 0) return [];
      return [{ key, instance: key.slice(0, at), sessionId: key.slice(at + 1), project: g.key.project ?? null, total: g.total_tokens, calls: g.api_calls, cost: g.cost, peakTurn: g.peak_turn ?? null }];
    })
    .sort((a, b) => b.total - a.total)
    .slice(0, TOP_SESSIONS);
  return {
    since: answer.since_ms,
    days: answer.days,
    totals: figuresTotals(answer.totals),
    byDay: dayRows(byDay, answer.days),
    byProject: groupRows(set("project"), "project"),
    byModel: groupRows(set("model"), "model"),
    extras: {
      byProvider: groupRows(set("provider"), "provider"),
      byScene: groupRows(set("scene"), "scene"),
      costs,
      cost: answer.totals.cost,
      topSessions,
      tools: [...tools],
      parts: answer.totals.breakdown,
      recordedSince: answer.recorded_since_ms,
      dropped: answer.dropped,
      enabled: answer.enabled,
    },
  };
}

/** The slowest tools first (by p95), at most `n`. */
export function slowTools(tools: readonly LedgerTool[], n = 10): LedgerTool[] {
  return [...tools].filter((t) => t.p95_ms !== null).sort((a, b) => (b.p95_ms ?? 0) - (a.p95_ms ?? 0)).slice(0, n);
}

/* ── from a row to the turn ─────────────────────────────────────────── */

const wanted = new Map<string, string>();

const sessionKey = (s: HostSessionRef) => `${s.instance}/${s.sessionId}`;

/** The turn a session's trajectory should be scrolled to once it is drawn; asked for by [`openAtTurn`], taken once by the trajectory. */
export function takeTurnFocus(session: HostSessionRef): string | null {
  const turn = wanted.get(sessionKey(session)) ?? null;
  wanted.delete(sessionKey(session));
  return turn;
}

/** Open a session's trajectory, wanting the turn `turnId` in view. */
export async function openAtTurn(host: HostApi, session: HostSessionRef, turnId: string | null): Promise<void> {
  if (turnId) wanted.set(sessionKey(session), turnId);
  const current = host.session.current();
  if (current && current.instance === session.instance && current.sessionId === session.sessionId) host.conversation.show(TRAJECTORY_VIEW);
  else await host.session.open(session, { switchSpace: true, view: TRAJECTORY_VIEW });
}

/* ── the settings section ───────────────────────────────────────────── */

/** The section's id among the settings'. */
export const LEDGER_SECTION = "metrics";

/** The ledger's choices as a field store: what `metrics.status` says, written by `metrics.configure`. */
export function ledgerStore(host: HostApi): FieldStore {
  return {
    load: async (): Promise<FieldDoc> => {
      const s = await host.call<LedgerStatus>("metrics.status", {});
      return {
        fields: [
          { key: "enabled", type: "toggle", label: "ledger.field.enabled", hint: "ledger.field.enabledHint", default: s.defaults.enabled, effective: s.enabled, source: s.set.enabled ? "settings" : null },
          { key: "retention_days", type: "number", min: 1, max: 3650, label: "ledger.field.retention", hint: "ledger.field.retentionHint", default: s.defaults.retention_days, effective: s.retention_days, source: s.set.retention_days ? "settings" : null },
        ],
      };
    },
    save: (changes) => host.call("metrics.configure", changes),
  };
}

interface PriceRow {
  model: string;
  input: string;
  output: string;
  cacheRead: string;
  cacheWrite: string;
  currency: string;
}

const NUMBERS = ["input", "output", "cacheRead", "cacheWrite"] as const;

function priceRows(prices: Record<string, LedgerPrice>): PriceRow[] {
  return Object.entries(prices).map(([model, p]) => ({ model, input: String(p.input), output: String(p.output), cacheRead: String(p.cache_read), cacheWrite: String(p.cache_write), currency: p.currency ?? "" }));
}

/** The rows as `metrics.configure`'s `prices`: a row with no model is left out, a blank number is 0. */
export function pricesOf(rows: readonly PriceRow[]): Record<string, LedgerPrice> {
  const num = (text: string) => (text.trim() === "" ? 0 : Number(text));
  return Object.fromEntries(
    rows
      .filter((r) => r.model.trim() !== "")
      .map((r) => [r.model.trim(), { input: num(r.input), output: num(r.output), cache_read: num(r.cacheRead), cache_write: num(r.cacheWrite), ...(r.currency.trim() ? { currency: r.currency.trim().toUpperCase() } : {}) }]),
  );
}

/** What each model costs per million tokens: rows to edit, written whole by `metrics.configure`. */
export function PriceEditor({ host, prices, onSaved }: { host: HostApi; prices: Record<string, LedgerPrice>; onSaved: () => void }) {
  const tr = useT();
  const [rows, setRows] = useState<PriceRow[]>(() => priceRows(prices));
  const [note, setNote] = useState<string | null>(null);
  useEffect(() => setRows(priceRows(prices)), [prices]);
  const edit = (i: number, patch: Partial<PriceRow>) => setRows((all) => all.map((r, k) => (k === i ? { ...r, ...patch } : r)));
  const save = async () => {
    try {
      await host.call("metrics.configure", { prices: pricesOf(rows) });
      setNote(tr("ledger.price.saved"));
      onSaved();
    } catch (e) {
      setNote(errorText(e));
    }
  };
  return (
    <section className="obs-prices" data-testid="ledger-prices" aria-label={tr("ledger.prices")}>
      <div className="label">{tr("ledger.prices")}</div>
      <p className="note">{tr("ledger.pricesHint")}</p>
      {rows.map((r, i) => (
        <div key={i} className="row obs-price-row" data-testid="ledger-price-row">
          <Input mono aria-label={tr("ledger.price.model")} placeholder={tr("ledger.price.modelHint")} value={r.model} data-field="model" onChange={(e) => edit(i, { model: e.target.value })} />
          {NUMBERS.map((n) => (
            <Input
              key={n}
              type="number"
              min={0}
              step="any"
              aria-label={tr(`ledger.price.${n}`)}
              placeholder={tr(`ledger.price.${n}`)}
              value={r[n]}
              data-field={n}
              onChange={(e) => edit(i, { [n]: e.target.value })}
            />
          ))}
          <Input aria-label={tr("ledger.price.currency")} placeholder="USD" maxLength={8} value={r.currency} data-field="currency" onChange={(e) => edit(i, { currency: e.target.value })} />
          <Button variant="ghost" size="sm" aria-label={tr("ledger.price.remove")} title={tr("ledger.price.remove")} onClick={() => setRows((all) => all.filter((_, k) => k !== i))}>
            ×
          </Button>
        </div>
      ))}
      <div className="row">
        <Button size="sm" data-testid="ledger-price-add" onClick={() => setRows((all) => [...all, { model: "", input: "", output: "", cacheRead: "", cacheWrite: "", currency: "" }])}>
          {tr("ledger.price.add")}
        </Button>
        <Button variant="primary" size="sm" data-testid="ledger-price-save" onClick={() => void save()}>
          {tr("ledger.price.save")}
        </Button>
      </div>
      {note ? <div className="note" data-testid="ledger-price-note">{note}</div> : null}
    </section>
  );
}

/** Recording on or off, how long it keeps, what it has and where, and clearing it. */
export function LedgerSettings({ host }: { host: HostApi }) {
  const tr = useT();
  const [store] = useState(() => ledgerStore(host));
  const [status, setStatus] = useState<LedgerStatus | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [round, setRound] = useState(0);
  useEffect(() => {
    let alive = true;
    host.call<LedgerStatus>("metrics.status", {}).then(
      (s) => alive && setStatus(s),
      (e: unknown) => alive && setNote(errorText(e)),
    );
    return () => {
      alive = false;
    };
  }, [host, round]);
  const clear = useCallback(async () => {
    if (!(await host.dialogs.confirm(tr("ledger.clearConfirm"), { title: tr("ledger.clear"), confirm: tr("ledger.clear"), danger: true }))) return;
    try {
      const done = await host.call<{ files: number; rows: number }>("metrics.clear", {});
      setNote(tr("ledger.cleared", { rows: done.rows }));
    } catch (e) {
      setNote(errorText(e));
    }
    setRound((n) => n + 1);
  }, [host, tr]);
  return (
    <div className="obs-ledger" data-testid="ledger-settings">
      <p className="note">{tr("ledger.about")}</p>
      <FieldForm store={store} onSaved={() => setRound((n) => n + 1)} />
      {status ? <PriceEditor host={host} prices={status.prices} onSaved={() => setRound((n) => n + 1)} /> : null}
      {status ? (
        <>
          <SettingsRow label={tr("ledger.since")}>
            <SettingsValue>{status.recorded_since_ms ? new Date(status.recorded_since_ms).toLocaleString() : tr("ledger.empty")}</SettingsValue>
          </SettingsRow>
          <SettingsRow label={tr("ledger.size")}>
            <SettingsValue>{tr("ledger.files", { files: status.files, size: fileSize(status.bytes) })}</SettingsValue>
          </SettingsRow>
          <SettingsRow label={tr("ledger.dir")}>
            <SettingsValue>
              <code data-testid="ledger-dir">{status.dir}</code>
            </SettingsValue>
          </SettingsRow>
        </>
      ) : null}
      <div className="row">
        <Button variant="danger" size="sm" data-testid="ledger-clear" onClick={() => void clear()}>
          {tr("ledger.clear")}
        </Button>
      </div>
      {note ? (
        <div className="note" data-testid="ledger-note">
          {note}
        </div>
      ) : null}
    </div>
  );
}
