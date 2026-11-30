/**
 * The usage summary (`UsageSummaryTab`, for whoever has a page for it): what was used over the last
 * days — totals, a bar a day, and tables by project, by day and by model — and below them the
 * sections other packages add to the point this package defines, `observability.usage.section`
 * (the flows, by flow).
 *
 * Where the product has the usage ledger (the `metrics` extension, in `harnix.hello`'s list), the
 * figures are what was actually used since the ledger began (`metrics.usage`, `metrics.tools`,
 * `ledger.tsx`), with the three-way split, tables by provider and by scene, and the slowest tools.
 * Otherwise they are summed from the recordings (`observability.usage.daily`): a recording covers
 * a session's latest run only, so these are not totals over every run; a sleeping instance gives
 * what was read of it before. The sessions asked about are those the instances list
 * (`harnix.instances`, `harnix.instances.sessions`) that were active in the window.
 */

import { useCallback, useEffect, useState, type ReactNode } from "react";
import {
  breakdownUsage,
  localOffsetMinutes,
  windowDays,
  type InstanceRow,
  type SessionDays as ReadDays,
  type SessionRow,
  type UsageBreakdown,
  type UsageRow,
  type UsageSession,
} from "@harnix/core";
import { Bars, Contributed, FigureTable, compact, millis, useContributions, useT, Button, type FigureColumn, type HostApi } from "@harnix/react";

import { costText, costValue, hasLedger, openAtTurn, readLedger, slowTools, type CostDim, type LedgerExtras, type LedgerTool, type SessionSpend } from "./ledger.tsx";
import { Failure, type Observed } from "./shared.tsx";

/** The point this package defines: a section of the 用量 tab. */
export const USAGE_SECTION = "observability.usage.section";

/** How many days the summary covers. */
export const SUMMARY_DAYS = 30;
/** One `observability.usage.daily` call's most. */
const BATCH = 200;
/** How long the first value of an instance's session list is waited for. */
const LISTED_WITHIN = 10_000;

/** What a section is told: the window the tab sums, its first day's start (ms) and how many days. */
export interface UsageSectionContext {
  since: number;
  days: number;
}

/** A section of the 用量 tab (`observability.usage.section`). */
export interface UsageSection {
  id: string;
  title(): string;
  order?: number;
  render(context: UsageSectionContext): ReactNode;
}

interface Summary {
  since: number;
  days: string[];
  sessions: UsageSession[];
  breakdown: UsageBreakdown;
  /** Instances that could not be read now. */
  unread: string[];
  /** Sessions whose figures are the ones read before (their instance sleeps). */
  stale: number;
  /** Where the figures come from: the usage ledger, or the recordings. */
  source: "ledger" | "recordings";
  /** What only the ledger says. */
  extras?: LedgerExtras;
}

/** A topic's first value, or undefined when none comes in time. */
function firstValue<T>(host: HostApi, topic: string, params: Record<string, unknown> | undefined): Promise<T | undefined> {
  return new Promise((resolve) => {
    let done = false;
    let off: (() => void) | null = null;
    const finish = (value: T | undefined) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      resolve(value);
      // Unsubscribed after the call that delivered the value has returned.
      queueMicrotask(() => off?.());
    };
    const timer = setTimeout(() => finish(undefined), LISTED_WITHIN);
    off = host.subscribe(topic, params, (v) => finish(v as T));
  });
}

/** Whether a session was active since `since`: one whose last activity is unknown is asked about. */
function activeSince(row: SessionRow, since: number): boolean {
  const at = row.last_active ? Date.parse(row.last_active) : NaN;
  return Number.isNaN(at) || at >= since;
}

/** Every listed session active in the window, its days read in batches; an instance that cannot be read is named. */
export async function readSummary(host: HostApi, offset: number, now = Date.now()): Promise<Summary> {
  const days = windowDays(now - (SUMMARY_DAYS - 1) * 86_400_000, SUMMARY_DAYS, offset);
  let since = Date.parse(`${days[0]}T00:00:00Z`) - offset * 60_000;
  const listed = await firstValue<{ instances?: InstanceRow[] }>(host, "harnix.instances", {});
  const instances = (listed?.instances ?? []).map((i) => i.id);
  const sessions: UsageSession[] = [];
  const unread: string[] = [];
  let stale = 0;
  await Promise.all(
    instances.map(async (instance) => {
      const rows = (await firstValue<{ sessions?: SessionRow[] }>(host, "harnix.instances.sessions", { instance }))?.sessions ?? [];
      const asked = rows.filter((row) => activeSince(row, since));
      const project = new Map(asked.map((row) => [row.session_id, row.project_root ?? null]));
      for (let at = 0; at < asked.length; at += BATCH) {
        const ids = asked.slice(at, at + BATCH).map((row) => row.session_id);
        try {
          const answer = await host.call<{ since_ms?: number; sessions?: Record<string, ReadDays> }>("observability.usage.daily", {
            instance,
            session_ids: ids,
            days: SUMMARY_DAYS,
            tz_offset_min: offset,
          });
          if (typeof answer.since_ms === "number") since = answer.since_ms;
          for (const [sessionId, read] of Object.entries(answer.sessions ?? {})) {
            if (read.stale) stale += 1;
            sessions.push({ instance, sessionId, project: project.get(sessionId) ?? null, days: read.days ?? [] });
          }
        } catch {
          if (!unread.includes(instance)) unread.push(instance);
          return;
        }
      }
    }),
  );
  // The backend's window when it answered (the same unless a midnight came between).
  const window = windowDays(since, SUMMARY_DAYS, offset);
  return { since, days: window, sessions, breakdown: breakdownUsage(sessions, window), unread: unread.sort(), stale, source: "recordings" };
}

/** The summary from the usage ledger where the product has it, else from the recordings; a ledger
 *  that does not answer falls back to the recordings too. */
export async function readUsage(host: HostApi, offset: number, now = Date.now()): Promise<Summary> {
  if (hasLedger(host)) {
    try {
      const read = await readLedger(host, SUMMARY_DAYS, offset);
      const breakdown: UsageBreakdown = { totals: read.totals, byProject: read.byProject, byDay: read.byDay, byModel: read.byModel };
      return { since: read.since, days: read.days, sessions: [], breakdown, unread: [], stale: 0, source: "ledger", extras: read.extras };
    } catch {
      /* the recordings, then */
    }
  }
  return readSummary(host, offset, now);
}

/** The last part of a path, for a project's name. */
function basename(path: string): string {
  const parts = path.replace(/\/+$/, "").split("/");
  return parts[parts.length - 1] || path;
}

export function UsageSummaryTab({ observed }: { observed: Observed }) {
  const tr = useT();
  const host = observed.host;
  const [summary, setSummary] = useState<Summary | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [loading, setLoading] = useState(true);
  const [round, setRound] = useState(0);
  useEffect(() => {
    let alive = true;
    setLoading(true);
    readUsage(host, localOffsetMinutes())
      .then((s) => alive && (setSummary(s), setError(null)))
      .catch((e: unknown) => alive && setError(e ?? "error"))
      .finally(() => alive && setLoading(false));
    return () => {
      alive = false;
    };
  }, [host, round]);
  const reload = useCallback(() => setRound((n) => n + 1), []);
  const sections = [...useContributions<UsageSection>(USAGE_SECTION, observed.registry)].sort((a, b) => (a.order ?? 100) - (b.order ?? 100));
  const context: UsageSectionContext | null = summary ? { since: summary.since, days: SUMMARY_DAYS } : null;
  return (
    <div className="obs-summary" data-testid="usage-summary" data-loading={loading || undefined}>
      <div className="obs-summary-head">
        <span className="label">{tr("usageAll.window", { days: SUMMARY_DAYS })}</span>
        <span className="sp" />
        <Button size="sm" data-testid="usage-summary-refresh" disabled={loading} onClick={reload}>
          {loading ? tr("usageAll.reading") : tr("usageAll.refresh")}
        </Button>
      </div>
      {summary?.source === "ledger" ? (
        <div className="note" data-testid="usage-summary-ledger">
          {summary.extras?.recordedSince
            ? tr("usageAll.ledger", { since: new Date(summary.extras.recordedSince).toLocaleDateString() })
            : tr("usageAll.ledgerEmpty")}
        </div>
      ) : null}
      {error ? <Failure error={error} testId="usage-summary-failed" /> : null}
      {summary ? <Figures summary={summary} host={host} /> : null}
      {context
        ? sections.map((section) => (
            <Contributed key={`${section.owner}/${section.id}`} registry={observed.registry} point={USAGE_SECTION} contribution={section}>
              <Section section={section} context={context} />
            </Contributed>
          ))
        : null}
      <div className="note" data-testid="usage-summary-note">
        {tr(summary?.source === "ledger" ? "usageAll.ledgerCovers" : "usageAll.covers")}
      </div>
    </div>
  );
}

/** A contributed section: its title, then what it renders (inside its guard: one that throws loses only itself). */
function Section({ section, context }: { section: UsageSection; context: UsageSectionContext }) {
  return (
    <section className="obs-summary-section" data-section={section.id}>
      <div className="label">{section.title()}</div>
      {section.render(context)}
    </section>
  );
}

/** The columns every table of the summary shares, after its first. */
function figureColumns<R extends UsageRow>(tr: ReturnType<typeof useT>, sessions = true): FigureColumn<R>[] {
  const n = (id: keyof UsageRow, label: string, show: (v: number) => string = compact): FigureColumn<R> => ({
    id,
    label,
    numeric: true,
    value: (r) => r[id] as number,
    render: (r) => show(r[id] as number),
  });
  return [
    ...(sessions ? [n("sessions", tr("usageAll.col.sessions"), String)] : []),
    {
      id: "calls",
      label: tr("usageAll.col.calls"),
      numeric: true,
      value: (r) => r.calls,
      render: (r) => (r.auxiliary ? `${r.calls} +${r.auxiliary}` : String(r.calls)),
      title: (r) => (r.errors ? tr("obs.stat.errors", { count: r.errors }) : undefined),
    },
    n("input", tr("usageAll.col.input")),
    n("output", tr("usageAll.col.output")),
    n("cacheRead", tr("usageAll.col.cacheRead")),
    n("cacheWrite", tr("usageAll.col.cacheWrite")),
    n("total", tr("usageAll.col.total")),
    n("modelMs", tr("usageAll.col.modelMs"), millis),
  ];
}

/** A column of what each row cost, where the ledger has prices: looked up by the row's key. */
function costColumn(tr: ReturnType<typeof useT>, extras: LedgerExtras | undefined, dim: CostDim): FigureColumn<UsageRow>[] {
  if (!extras?.cost) return [];
  const of = (r: UsageRow) => extras.costs[dim].get(r.key);
  return [
    {
      id: "cost",
      label: tr("usageAll.col.cost"),
      numeric: true,
      value: (r) => costValue(of(r)),
      render: (r) => costText(of(r)),
      title: (r) => (of(r)?.unpriced_tokens ? tr("usageAll.cost.partial", { tokens: compact(of(r)!.unpriced_tokens) }) : undefined),
    },
  ];
}

function Figures({ summary, host }: { summary: Summary; host: HostApi }) {
  const tr = useT();
  const { totals, byProject, byDay, byModel } = summary.breakdown;
  const extras = summary.extras;
  const cells: [string, string, string][] = [
    ["sessions", tr("usageAll.col.sessions"), String(totals.sessions)],
    ["calls", tr("usageAll.col.calls"), totals.auxiliary ? `${totals.calls} +${totals.auxiliary}` : String(totals.calls)],
    ["total", tr("usageAll.col.total"), compact(totals.total)],
    ["input", tr("usageAll.col.input"), compact(totals.input)],
    ["output", tr("usageAll.col.output"), compact(totals.output)],
    ["cacheRead", tr("usageAll.col.cacheRead"), compact(totals.cacheRead)],
    ["cacheWrite", tr("usageAll.col.cacheWrite"), compact(totals.cacheWrite)],
    ["model", tr("usageAll.col.modelMs"), millis(totals.modelMs)],
    ...(extras?.cost ? [["cost", tr("usageAll.col.cost"), costText(extras.cost)] as [string, string, string]] : []),
  ];
  const rest = figureColumns<UsageRow>(tr);
  const named = (label: string, name: (r: UsageRow) => string, title?: (r: UsageRow) => string | undefined): FigureColumn<UsageRow> => ({
    id: "key",
    label,
    value: (r) => r.key,
    render: name,
    title,
  });
  return (
    <>
      <div className="stat-grid" data-testid="usage-summary-totals">
        {cells.map(([id, label, value]) => (
          <div key={id} className="cell" data-cell={id}>
            <div className="v">{value}</div>
            <div className="l">{label}</div>
          </div>
        ))}
      </div>
      {summary.unread.length ? (
        <div className="note" data-testid="usage-summary-unread">
          {tr("usageAll.unread", { instances: summary.unread.join(", ") })}
        </div>
      ) : null}
      {summary.stale ? <div className="note">{tr("usageAll.stale", { count: summary.stale })}</div> : null}
      {extras?.cost?.unpriced_tokens ? (
        <div className="note" data-testid="usage-summary-unpriced">
          {tr("usageAll.cost.partial", { tokens: compact(extras.cost.unpriced_tokens) })}
        </div>
      ) : null}
      {extras && extras.enabled && !extras.cost ? (
        <div className="note" data-testid="usage-summary-noprices">
          {tr("usageAll.noPrices")}
        </div>
      ) : null}
      {extras ? <LedgerNotes extras={extras} /> : null}
      <div className="label">{tr("usageAll.perDay")}</div>
      <Bars
        testId="usage-summary-bars"
        label={tr("usageAll.perDay")}
        bars={byDay.map((r) => ({ key: r.key, label: r.key.slice(5), value: r.total, title: tr("usageAll.barTip", { day: r.key, tokens: compact(r.total), calls: r.calls }) }))}
      />
      {totals.calls + totals.auxiliary === 0 ? (
        <div className="note" data-testid="usage-summary-none">
          {tr("usageAll.none")}
        </div>
      ) : (
        <>
          <div className="label">{tr("usageAll.byProject")}</div>
          <FigureTable
            testId="usage-by-project"
            rows={byProject}
            rowKey={(r) => r.key}
            dataKey={(r) => r.key}
            columns={[named(tr("usageAll.col.project"), (r) => (r.key ? basename(r.key) : tr("usageAll.noProject")), (r) => r.key || undefined), ...rest, ...costColumn(tr, extras, "project")]}
            sort={{ column: "total", descending: true }}
          />
          <div className="label">{tr("usageAll.byModel")}</div>
          <FigureTable
            testId="usage-by-model"
            rows={byModel}
            rowKey={(r) => r.key}
            dataKey={(r) => r.key}
            columns={[named(tr("usageAll.col.model"), (r) => r.key || tr("usageAll.noModel")), ...rest, ...costColumn(tr, extras, "model")]}
            sort={{ column: "total", descending: true }}
          />
          {extras ? (
            <>
              <div className="label">{tr("usageAll.byProvider")}</div>
              <FigureTable
                testId="usage-by-provider"
                rows={extras.byProvider}
                rowKey={(r) => r.key}
                dataKey={(r) => r.key}
                columns={[named(tr("usageAll.col.provider"), (r) => r.key || tr("usageAll.noModel")), ...rest, ...costColumn(tr, extras, "provider")]}
                sort={{ column: "total", descending: true }}
              />
              <div className="label">{tr("usageAll.byScene")}</div>
              <FigureTable
                testId="usage-by-scene"
                rows={extras.byScene}
                rowKey={(r) => r.key}
                dataKey={(r) => r.key}
                columns={[named(tr("usageAll.col.scene"), (r) => r.key || tr("usageAll.noScene")), ...rest, ...costColumn(tr, extras, "scene")]}
                sort={{ column: "total", descending: true }}
              />
            </>
          ) : null}
          <div className="label">{tr("usageAll.byDay")}</div>
          <FigureTable
            testId="usage-by-day"
            rows={byDay.filter((r) => r.calls + r.auxiliary > 0)}
            rowKey={(r) => r.key}
            dataKey={(r) => r.key}
            columns={[named(tr("usageAll.col.day"), (r) => r.key), ...rest, ...costColumn(tr, extras, "day")]}
            sort={{ column: "key", descending: true }}
          />
          {extras && extras.topSessions.length ? <TopSessions sessions={extras.topSessions} host={host} /> : null}
          {extras && extras.tools.length ? <SlowTools tools={extras.tools} /> : null}
        </>
      )}
    </>
  );
}

/** The sessions that used the most; a row opens the session's trajectory at its heaviest turn. */
function TopSessions({ sessions, host }: { sessions: readonly SessionSpend[]; host: HostApi }) {
  const tr = useT();
  const columns: FigureColumn<SessionSpend>[] = [
    {
      id: "session",
      label: tr("usageAll.col.session"),
      value: (r) => r.key,
      render: (r) => (
        <button type="button" className="obs-open-session" data-testid="usage-open-session" title={tr("usageAll.openSession")} onClick={() => void openAtTurn(host, { instance: r.instance, sessionId: r.sessionId }, r.peakTurn).catch(() => undefined)}>
          {r.project ? `${basename(r.project)} · ` : ""}
          {r.sessionId.slice(0, 8)}
        </button>
      ),
      title: (r) => r.key,
    },
    { id: "calls", label: tr("usageAll.col.calls"), numeric: true, value: (r) => r.calls, render: (r) => String(r.calls) },
    { id: "total", label: tr("usageAll.col.total"), numeric: true, value: (r) => r.total, render: (r) => compact(r.total) },
    ...(sessions.some((r) => r.cost)
      ? [{ id: "cost", label: tr("usageAll.col.cost"), numeric: true, value: (r: SessionSpend) => costValue(r.cost), render: (r: SessionSpend) => costText(r.cost) }]
      : []),
  ];
  return (
    <>
      <div className="label">{tr("usageAll.bySession")}</div>
      <FigureTable testId="usage-by-session" rows={sessions} rowKey={(r) => r.key} dataKey={(r) => r.key} columns={columns} sort={{ column: "total", descending: true }} />
    </>
  );
}

/** What only the ledger says: the three-way split of the totals, records it lost, that it is off. */
function LedgerNotes({ extras }: { extras: LedgerExtras }) {
  const tr = useT();
  const parts = extras.parts;
  const sum = (u: { input_tokens?: number; output_tokens?: number; cache_read_input_tokens?: number; cache_creation_input_tokens?: number } | undefined) =>
    (u?.input_tokens ?? 0) + (u?.output_tokens ?? 0) + (u?.cache_read_input_tokens ?? 0) + (u?.cache_creation_input_tokens ?? 0);
  return (
    <>
      {parts ? (
        <div className="note" data-testid="usage-summary-parts">
          {tr("usageAll.parts", {
            own: compact(sum(parts.own)),
            side: compact(sum(parts.side)),
            delegates: compact(sum(parts.delegates)),
            tasks: compact(sum(parts.tasks)),
            unsplit: compact(sum(parts.unsplit)),
          })}
        </div>
      ) : null}
      {extras.dropped ? (
        <div className="note warn" data-testid="usage-summary-dropped">
          {tr("usageAll.dropped", { count: extras.dropped })}
        </div>
      ) : null}
      {extras.enabled ? null : (
        <div className="note warn" data-testid="usage-summary-off">
          {tr("usageAll.ledgerOff")}
        </div>
      )}
    </>
  );
}

/** The tools slowest at their 95th percentile, with how often each failed. */
function SlowTools({ tools }: { tools: readonly LedgerTool[] }) {
  const tr = useT();
  const ms = (v: number | null) => (v === null ? "—" : millis(v));
  const columns: FigureColumn<LedgerTool>[] = [
    { id: "name", label: tr("usageAll.col.tool"), value: (r) => r.name },
    { id: "calls", label: tr("usageAll.col.calls"), numeric: true, value: (r) => r.calls, render: (r) => String(r.calls) },
    { id: "errors", label: tr("usageAll.col.errorRate"), numeric: true, value: (r) => r.error_rate, render: (r) => `${Math.round(r.error_rate * 100)}%`, title: (r) => tr("obs.stat.errors", { count: r.errors }) },
    { id: "p50", label: "p50", numeric: true, value: (r) => r.p50_ms ?? 0, render: (r) => ms(r.p50_ms) },
    { id: "p95", label: "p95", numeric: true, value: (r) => r.p95_ms ?? 0, render: (r) => ms(r.p95_ms) },
  ];
  return (
    <>
      <div className="label">{tr("usageAll.slowTools")}</div>
      <FigureTable testId="usage-slow-tools" rows={slowTools(tools)} rowKey={(r) => r.name} dataKey={(r) => r.name} columns={columns} sort={{ column: "p95", descending: true }} />
    </>
  );
}
