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
import type { LedgerFigures, LedgerGroup, LedgerParts, LedgerStatus, LedgerTool, LedgerUsage } from "./generated/ledger.ts";
import { FieldForm, SettingsRow, SettingsValue, fileSize, useT, type FieldDoc, type FieldStore, type HostApi } from "@harnix/react";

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

export type { LedgerFigures, LedgerGroup, LedgerParts, LedgerStatus, LedgerTool, LedgerUsage };

/** What the summary draws from the ledger past what it draws from the recordings. */
export interface LedgerExtras {
  byProvider: UsageRow[];
  byScene: UsageRow[];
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
    host.call<LedgerUsage>("metrics.usage", { days, tz_offset_min: offset, by_sets: DIMS.map((dim) => [dim]) }),
    host.call<{ tools?: LedgerTool[] }>("metrics.tools", { days, tz_offset_min: offset }),
  ]);
  return fromLedger(answer, tools.tools ?? []);
}

/** The summary from `metrics.usage`'s one answer, whose sets are by day, project, model, provider and scene. */
export function fromLedger(answer: LedgerUsage, tools: readonly LedgerTool[]): LedgerRead {
  const set = (dim: (typeof DIMS)[number]): LedgerUsage => ({ ...answer, groups: answer.sets.find((s) => s.by.length === 1 && s.by[0] === dim)?.groups ?? [] });
  const byDay = set("day");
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
        <button type="button" className="btn sm outline danger" data-testid="ledger-clear" onClick={() => void clear()}>
          {tr("ledger.clear")}
        </button>
      </div>
      {note ? (
        <div className="note" data-testid="ledger-note">
          {note}
        </div>
      ) : null}
    </div>
  );
}
