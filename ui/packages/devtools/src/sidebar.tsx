/**
 * The left column under the space list: the three panes, and every session of every space to
 * choose one from (`harnix.sessions.list` claiming `devtools`, which reaches across spaces).
 */

import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { errorText, type SessionRow } from "@harnix/core";
import { useT, type HostApi } from "@harnix/react";

import { shortId } from "./model.ts";
import { PANES, type DevtoolsStore } from "./store.ts";

export const SPACE = "devtools";

export function useSnapshot(store: DevtoolsStore) {
  return useSyncExternalStore(store.subscribe, store.getSnapshot);
}

export function DevtoolsSidebar({ host, store }: { host: HostApi; store: DevtoolsStore }) {
  const tr = useT();
  const { pane, session } = useSnapshot(store);
  const [sessions, setSessions] = useState<SessionRow[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const read = useCallback(() => {
    host
      .call<{ sessions?: SessionRow[] }>("harnix.sessions.list", { space: SPACE })
      .then((listed) => {
        setSessions(listed.sessions ?? []);
        setError(null);
      })
      .catch((e: unknown) => setError(errorText(e)));
  }, [host]);
  useEffect(read, [read]);
  return (
    <div className="hx-dev-side" data-testid="devtools-sidebar">
      <nav className="hx-dev-panes" aria-label={tr("devtools.panes")}>
        {PANES.map((p) => (
          <button key={p} type="button" className={`hx-dev-pane${p === pane ? " on" : ""}`} aria-current={p === pane} data-testid="devtools-pane" data-pane={p} onClick={() => store.show(p)}>
            {tr(`devtools.pane.${p}`)}
          </button>
        ))}
      </nav>
      <div className="hx-dev-side-head">
        <span>{tr("devtools.sessions")}</span>
        <button type="button" className="btn sm ghost" data-testid="devtools-sessions-refresh" onClick={read}>
          {tr("devtools.refresh")}
        </button>
      </div>
      {error ? <div className="hx-dev-error">{error}</div> : null}
      {sessions && !sessions.length ? <div className="hx-dev-faint">{tr("devtools.noSessions")}</div> : null}
      <ul className="hx-dev-sessions">
        {(sessions ?? []).map((row) => {
          const instance = row.instance ?? host.defaults.instance;
          const on = session?.instance === instance && session.sessionId === row.session_id;
          return (
            <li key={`${instance}/${row.session_id}`}>
              <button
                type="button"
                className={`hx-dev-session${on ? " on" : ""}`}
                data-testid="devtools-session"
                data-session={row.session_id}
                title={`${instance}/${row.session_id}`}
                onClick={() => store.choose({ instance, sessionId: row.session_id })}
              >
                <span className="hx-dev-session-name">{row.name || row.preview || shortId(row.session_id)}</span>
                <span className="hx-dev-faint">
                  {row.space}
                  {row.running ? ` · ${tr("devtools.running")}` : ""}
                </span>
              </button>
            </li>
          );
        })}
      </ul>
    </div>
  );
}
