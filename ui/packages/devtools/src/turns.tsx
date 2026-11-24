/**
 * Live turn records: the hub's record of every turn as it settles and every task as it finishes —
 * names, counts, usage and times, nothing anyone said. What the extension kept is read once
 * (`devtools.turns`), then the topic `devtools.turns` pushes the newest as each comes. Only the
 * chosen session's, when one is chosen and the filter says so.
 */

import { useEffect, useState } from "react";
import { errorText } from "@harnix/core";
import { Disclosure, useT, type HostApi } from "@harnix/react";

import { appendRead, clock, recordRow, shortId, type RecordEntry, type RecordsRead } from "./model.ts";
import type { ChosenSession } from "./store.ts";

/** The records kept on the page. */
export const RECORDS_SHOWN = 500;

export function TurnsPane({ host, session }: { host: HostApi; session: ChosenSession | null }) {
  const tr = useT();
  const [records, setRecords] = useState<RecordEntry[]>([]);
  const [dropped, setDropped] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [only, setOnly] = useState(false);

  useEffect(() => {
    let alive = true;
    const take = (got: RecordsRead) => {
      if (!alive) return;
      setRecords((kept) => appendRead(kept, got.records ?? [], RECORDS_SHOWN));
      setDropped(got.dropped ?? 0);
    };
    host
      .call<RecordsRead>("devtools.turns", { limit: RECORDS_SHOWN })
      .then(take)
      .catch((e: unknown) => alive && setError(errorText(e)));
    const unsubscribe = host.subscribe("devtools.turns", undefined, (value) => take(value as RecordsRead));
    return () => {
      alive = false;
      unsubscribe();
    };
  }, [host]);

  const shown = only && session ? records.filter((r) => r.record.session_id === session.sessionId) : records;
  return (
    <div className="hx-dev-pane-body" data-testid="devtools-turns">
      <div className="hx-dev-bar">
        <label className="hx-dev-check">
          <input type="checkbox" checked={only} disabled={!session} data-testid="devtools-turns-only" onChange={(e) => setOnly(e.target.checked)} />
          <span>{tr("devtools.turns.onlySession")}</span>
        </label>
        <button type="button" className="btn sm outline" onClick={() => setRecords([])}>
          {tr("devtools.frames.clear")}
        </button>
      </div>
      <div className="hx-dev-faint" data-testid="devtools-turns-status">
        {tr("devtools.turns.status", { count: shown.length })}
        {dropped ? ` · ${tr("devtools.turns.dropped", { count: dropped })}` : ""}
      </div>
      {error ? <div className="hx-dev-error">{error}</div> : null}
      {!shown.length ? <div className="hx-dev-faint">{tr("devtools.turns.none")}</div> : null}
      <div className="hx-dev-list">
        {[...shown].reverse().map((entry) => {
          const row = recordRow(entry.record);
          const figures = [
            row.calls !== undefined ? tr("devtools.turns.calls", { count: row.calls }) : null,
            row.tools !== undefined ? tr("devtools.turns.tools", { count: row.tools }) : null,
            tr("devtools.turns.tokens", { count: row.tokens }),
            row.ms !== undefined ? `${row.ms} ms` : null,
            row.partial ? tr("devtools.turns.partial") : null,
          ].filter(Boolean);
          return (
            <Disclosure
              key={entry.n}
              testId="devtools-record"
              id={String(entry.n)}
              state={row.error ? "error" : "ok"}
              summary={
                <span className="hx-dev-row" data-kind={row.kind}>
                  <span className="hx-dev-time">{clock(entry.at_ms)}</span>
                  <span className="hx-dev-kind">{tr(`devtools.turns.kind.${row.kind}`)}</span>
                  <span className="mono">{shortId(row.session)}</span>
                  <span>{row.error ?? row.ended}</span>
                </span>
              }
              tail={figures.join(" · ")}
            >
              <pre className="hx-pre hx-dev-json">{JSON.stringify(entry.record, null, 2)}</pre>
            </Disclosure>
          );
        })}
      </div>
    </div>
  );
}
