/**
 * Raw frames: the chosen session's frames as the hub sends them (`devtools.frames`), read on every
 * second from the last one read, filtered by turn. The extension watches the session from the
 * first read; letting go of it here stops that.
 */

import { useEffect, useRef, useState } from "react";
import { errorText } from "@harnix/core";
import { Disclosure, useT, type HostApi } from "@harnix/react";

import { appendRead, clock, frameSummary, shortId, type FrameEntry, type FramesRead } from "./model.ts";
import type { ChosenSession } from "./store.ts";

/** The frames kept on the page. */
export const FRAMES_SHOWN = 1000;
/** How often the next frames are asked for, in ms. */
export const POLL_MS = 1000;

export function FramesPane({ host, session }: { host: HostApi; session: ChosenSession | null }) {
  const tr = useT();
  const [turn, setTurn] = useState("");
  const [paused, setPaused] = useState(false);
  const [frames, setFrames] = useState<FrameEntry[]>([]);
  const [turns, setTurns] = useState<string[]>([]);
  const [watch, setWatch] = useState<FramesRead["watch"] | null>(null);
  const [skipped, setSkipped] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const cursor = useRef<number | undefined>(undefined);

  // Another session or another turn: read afresh.
  useEffect(() => {
    cursor.current = undefined;
    setFrames([]);
    setSkipped(0);
    setError(null);
    setWatch(null);
  }, [session?.instance, session?.sessionId, turn]);

  useEffect(() => {
    if (!session || paused) return;
    let alive = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const read = () => {
      const params: Record<string, unknown> = { instance: session.instance, session_id: session.sessionId };
      if (cursor.current !== undefined) params.after = cursor.current;
      if (turn) params.turn_id = turn;
      host
        .call<FramesRead>("devtools.frames", params)
        .then((got) => {
          if (!alive) return;
          cursor.current = got.next;
          setFrames((kept) => appendRead(kept, got.frames, FRAMES_SHOWN));
          setTurns(got.turns);
          setWatch(got.watch);
          if (got.skipped) setSkipped((n) => n + got.skipped);
          setError(null);
          timer = setTimeout(read, got.more ? 0 : POLL_MS);
        })
        .catch((e: unknown) => {
          if (!alive) return;
          setError(errorText(e));
          timer = setTimeout(read, POLL_MS * 5);
        });
    };
    read();
    return () => {
      alive = false;
      if (timer) clearTimeout(timer);
    };
  }, [host, session?.instance, session?.sessionId, turn, paused]);

  if (!session) return <div className="hx-dev-faint" data-testid="devtools-frames-none">{tr("devtools.chooseSession")}</div>;
  const unwatch = () => {
    setPaused(true);
    host
      .call("devtools.unwatch", { instance: session.instance, session_id: session.sessionId })
      .then(() => {
        cursor.current = undefined;
        setFrames([]);
        setWatch(null);
      })
      .catch((e: unknown) => setError(errorText(e)));
  };
  return (
    <div className="hx-dev-pane-body" data-testid="devtools-frames">
      <div className="hx-dev-bar">
        <label className="hx-dev-field">
          <span>{tr("devtools.frames.turn")}</span>
          <select value={turn} data-testid="devtools-frames-turn" onChange={(e) => setTurn(e.target.value)}>
            <option value="">{tr("devtools.frames.allTurns")}</option>
            {turns.map((id) => (
              <option key={id} value={id}>
                {shortId(id)}
              </option>
            ))}
          </select>
        </label>
        <button type="button" className="btn sm outline" data-testid="devtools-frames-pause" onClick={() => setPaused((p) => !p)}>
          {tr(paused ? "devtools.frames.resume" : "devtools.frames.pause")}
        </button>
        <button type="button" className="btn sm outline" onClick={() => setFrames([])}>
          {tr("devtools.frames.clear")}
        </button>
        <button type="button" className="btn sm ghost" data-testid="devtools-frames-unwatch" onClick={unwatch}>
          {tr("devtools.frames.unwatch")}
        </button>
      </div>
      <div className="hx-dev-faint" data-testid="devtools-frames-status">
        {watch
          ? tr("devtools.frames.status", { count: frames.length, kept: watch.frames, since: clock(watch.since_ms), lagged: watch.lagged })
          : tr("devtools.frames.notWatching")}
        {watch?.ended ? ` · ${tr("devtools.frames.ended")}` : ""}
        {skipped ? ` · ${tr("devtools.frames.skipped", { count: skipped })}` : ""}
      </div>
      {error ? <div className="hx-dev-error">{error}</div> : null}
      {!frames.length && watch ? <div className="hx-dev-faint">{tr("devtools.frames.none")}</div> : null}
      <div className="hx-dev-list">
        {frames.map((entry) => (
          <Disclosure
            key={entry.n}
            testId="devtools-frame"
            id={String(entry.n)}
            state={entry.method === "devtools.lagged" ? "error" : "ok"}
            summary={
              <span className="hx-dev-row">
                <span className="hx-dev-time">{clock(entry.at_ms)}</span>
                <span className="mono">{frameSummary(entry)}</span>
              </span>
            }
            tail={entry.turn_id ? shortId(entry.turn_id) : undefined}
          >
            <pre className="hx-pre hx-dev-json">{JSON.stringify(entry.frame ?? entry, null, 2)}</pre>
          </Disclosure>
        ))}
      </div>
    </div>
  );
}
