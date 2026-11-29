/**
 * The flows' section of the usage summary (`observability.usage.section`): the runs of the tab's
 * window, summed per flow — how many, the tokens they spent, how long the finished ones took.
 *
 * Where the product has the usage ledger (the `metrics` extension, in `harnix.hello`'s list, as
 * the summary itself tells), the tokens are what the runs' sessions actually used in the window
 * since recording began: one `metrics.usage` call grouped by session, filtered to the sessions the
 * run records name (`RunSummary.sessions`: the main session, each task's, each sub-agent's the host
 * started). Without it, or when it does not answer, they are what the run records counted (`list`).
 */

import { useEffect, useMemo, useState } from "react";
import { FigureTable, useHost, useT, type FigureColumn, type HostApi } from "@harnix/react";

import { useDefs, useMethod } from "./hooks";
import {
  byModelLine,
  formatDuration,
  formatTokens,
  ledgerSessions,
  runsOf,
  tokensOf,
  usageByFlow,
  usageByFlowFromLedger,
  type FlowUsageRow,
  type LedgerBySession,
} from "./model";
import type { RunSummary } from "./types";

/** The newest runs read: enough for any month a person runs. */
export const USAGE_RUNS = 2000;

/** The backend extension the usage ledger is. */
const METRICS = "metrics";

/** Whether the product has the usage ledger, by the extensions `harnix.hello` listed. */
function hasLedger(host: HostApi): boolean {
  try {
    return Boolean(host.extensions?.list().some((e) => e.id === METRICS && e.enabled));
  } catch {
    return false;
  }
}

/** The ledger's figures for `runs`' sessions, once per page view; null until read, or when it cannot be. */
function useLedger(runs: RunSummary[] | undefined, since: number, days: number): { answer: LedgerBySession | null; cut: boolean; read: boolean } {
  const host = useHost();
  const [state, setState] = useState<{ answer: LedgerBySession | null; cut: boolean; read: boolean }>({ answer: null, cut: false, read: false });
  const wanted = runs !== undefined && hasLedger(host);
  useEffect(() => {
    if (!wanted || !runs) return undefined;
    let alive = true;
    const { ids, cut } = ledgerSessions(runs, since);
    if (!ids.length) {
      setState({ answer: { groups: [] }, cut, read: true });
      return undefined;
    }
    host
      .call<LedgerBySession>("metrics.usage", { days, tz_offset_min: -new Date().getTimezoneOffset(), by: ["session"], filter: { session_ids: ids } })
      .then((answer) => alive && setState({ answer: answer ?? { groups: [] }, cut, read: true }))
      .catch(() => alive && setState({ answer: null, cut: false, read: true }));
    return () => {
      alive = false;
    };
  }, [host, wanted, runs, since, days]);
  return wanted ? state : { answer: null, cut: false, read: true };
}

export function UsageByFlow({ module, since, days = 30 }: { module: string; since: number; days?: number }) {
  const tr = useT();
  const listed = useMethod<unknown>(module, "list", { limit: USAGE_RUNS });
  const defs = useDefs(module);
  const runs = useMemo(() => (listed.value === undefined ? undefined : runsOf(listed.value)), [listed.value]);
  const ledger = useLedger(runs, since, days);
  if (listed.error) return <div className="note" data-testid="usage-by-flow-failed">{listed.error}</div>;
  if (runs === undefined || !ledger.read) return null;
  const fromLedger = ledger.answer !== null;
  const rows = fromLedger ? usageByFlowFromLedger(runs, since, ledger.answer!) : usageByFlow(runs, since);
  // Every run read is in the window: older ones may be past the newest read.
  const cut = runs.length >= USAGE_RUNS && runs.every((r) => Number(r.created_at ?? 0) >= since);
  if (!rows.length) return <div className="note" data-testid="usage-by-flow-none">{tr("flowui.usage.none")}</div>;
  const title = (flow: string) => defs.list.find((d) => d.name === flow)?.title || flow;
  const tokens = (id: string, label: string, of: (r: FlowUsageRow) => number): FigureColumn<FlowUsageRow> => ({
    id,
    label,
    numeric: true,
    value: of,
    render: (r) => formatTokens(of(r)) || "0",
  });
  const columns: FigureColumn<FlowUsageRow>[] = [
    { id: "flow", label: tr("flowui.usage.flow"), value: (r) => title(r.flow), title: (r) => r.flow },
    {
      id: "runs",
      label: tr("flowui.usage.runs"),
      numeric: true,
      value: (r) => r.runs,
      render: (r) => (r.finished === r.runs ? String(r.runs) : `${r.runs} (${r.finished})`),
      title: () => tr(fromLedger ? "flowui.usage.runsTipLedger" : "flowui.usage.runsTip"),
    },
    { id: "turns", label: tr("flowui.usage.turns"), numeric: true, value: (r) => r.usage.turns ?? 0 },
    tokens("input", tr("usageAll.col.input"), (r) => r.usage.input_tokens ?? 0),
    tokens("output", tr("usageAll.col.output"), (r) => r.usage.output_tokens ?? 0),
    tokens("cacheRead", tr("usageAll.col.cacheRead"), (r) => r.usage.cache_read_input_tokens ?? 0),
    tokens("cacheWrite", tr("usageAll.col.cacheWrite"), (r) => r.usage.cache_creation_input_tokens ?? 0),
    tokens("total", tr("usageAll.col.total"), (r) => tokensOf(r.usage)),
    { id: "elapsed", label: tr("flowui.usage.elapsed"), numeric: true, value: (r) => r.elapsedMs, render: (r) => formatDuration(r.elapsedMs) || "—" },
  ];
  // What each model the calls went to spent, as the run records counted it (`Usage.by_model`): shown once a record says.
  if (rows.some((r) => byModelLine(r.recorded))) {
    columns.splice(columns.length - 1, 0, {
      id: "models",
      label: tr("flowui.usage.models"),
      value: (r) => byModelLine(r.recorded),
      render: (r) => byModelLine(r.recorded) || "—",
      title: () => tr("flowui.usage.modelsTip"),
    });
  }
  return (
    <>
      <FigureTable
        testId="usage-by-flow"
        rows={rows}
        rowKey={(r) => r.flow}
        dataKey={(r) => r.flow}
        columns={columns}
        sort={{ column: "total", descending: true }}
      />
      <div className="note" data-testid="usage-by-flow-source" data-source={fromLedger ? "ledger" : "records"}>
        {tr(fromLedger ? "flowui.usage.noteLedger" : "flowui.usage.note")}
      </div>
      {cut ? <div className="note" data-testid="usage-by-flow-cut">{tr("flowui.usage.cut", { count: USAGE_RUNS })}</div> : null}
      {ledger.cut ? <div className="note" data-testid="usage-by-flow-sessions-cut">{tr("flowui.usage.sessionsCut")}</div> : null}
    </>
  );
}
