/**
 * Agix plugins: the engine's plugin functions (`devtools.functions`), one called once with the input
 * typed here (`devtools.call`, through `engine.plugin.call`, kept in the timeline), and what the
 * engine says of the chosen session beside them — what its scripts did, its plugins' health, what
 * it has spent, its tasks (`devtools.session`).
 */

import { useEffect, useState } from "react";
import { errorText } from "@harnix/core";
import { Disclosure, useT, type HostApi } from "@harnix/react";

import { parseInput, writes, type PluginFunction } from "./model.ts";
import type { ChosenSession } from "./store.ts";

export type Loaded<T> = { state: "loading" } | { state: "ok"; value: T } | { state: "failed"; error: string };

/** What `read` answers, read again when `deps` change or the second item is called. */
export function useLoaded<T>(read: () => Promise<T>, deps: unknown[]): [Loaded<T>, () => void] {
  const [loaded, setLoaded] = useState<Loaded<T>>({ state: "loading" });
  const [again, setAgain] = useState(0);
  useEffect(() => {
    let alive = true;
    setLoaded({ state: "loading" });
    read()
      .then((value) => alive && setLoaded({ state: "ok", value }))
      .catch((e: unknown) => alive && setLoaded({ state: "failed", error: errorText(e) }));
    return () => {
      alive = false;
    };
    // `read` is made anew at each draw; what it reads is named by `deps`.
  }, [...deps, again]);
  return [loaded, () => setAgain((n) => n + 1)];
}

/** What the call's target is: the chosen session, or a directory. */
type Target = "session" | "cwd";

export function PluginsPane({ host, session }: { host: HostApi; session: ChosenSession | null }) {
  const tr = useT();
  const where = session ? { instance: session.instance, session_id: session.sessionId } : {};
  const [functions, readAgain] = useLoaded(() => host.call<{ functions?: PluginFunction[] }>("devtools.functions", where), [session?.instance, session?.sessionId]);
  const list = functions.state === "ok" ? (functions.value.functions ?? []) : [];
  return (
    <div className="hx-dev-pane-body" data-testid="devtools-plugins">
      <section className="hx-dev-section">
        <div className="hx-dev-bar">
          <div className="hx-dev-label">{tr(session ? "devtools.plugins.functionsOfSession" : "devtools.plugins.functions")}</div>
          <button type="button" className="btn sm ghost" onClick={readAgain}>
            {tr("devtools.refresh")}
          </button>
        </div>
        {functions.state === "failed" ? <div className="hx-dev-error">{functions.error}</div> : null}
        {functions.state === "ok" && !list.length ? <div className="hx-dev-faint">{tr("devtools.plugins.none")}</div> : null}
        <div className="hx-dev-list">
          {list.map((fn) => (
            <Disclosure
              key={fn.name}
              testId="devtools-function"
              id={fn.name}
              state="ok"
              summary={<span className="mono">{fn.name}</span>}
              tail={[fn.plugin_version ? `${fn.plugin ?? ""}@${fn.plugin_version}` : fn.plugin, writes(fn) ? tr("devtools.plugins.writes") : null].filter(Boolean).join(" · ")}
            >
              {fn.description ? <div className="hx-dev-faint">{fn.description}</div> : null}
              <pre className="hx-pre hx-dev-json">{JSON.stringify(fn.input_schema ?? null, null, 2)}</pre>
            </Disclosure>
          ))}
        </div>
      </section>
      <CallOnce host={host} session={session} functions={list} />
      {session ? <SessionReport host={host} session={session} /> : null}
    </div>
  );
}

function CallOnce({ host, session, functions }: { host: HostApi; session: ChosenSession | null; functions: PluginFunction[] }) {
  const tr = useT();
  const [name, setName] = useState("");
  const [input, setInput] = useState("{}");
  const [target, setTarget] = useState<Target>(session ? "session" : "cwd");
  const [cwd, setCwd] = useState("");
  const [write, setWrite] = useState(false);
  const [busy, setBusy] = useState(false);
  const [answer, setAnswer] = useState<{ ok: boolean; text: string } | null>(null);
  useEffect(() => setTarget(session ? "session" : "cwd"), [session?.instance, session?.sessionId]);
  const chosen = name || functions[0]?.name || "";
  const parsed = parseInput(input);
  const call = async () => {
    if (!chosen || !parsed.ok) return;
    if (write && !(await host.dialogs.confirm(tr("devtools.call.confirmWrites", { name: chosen }), { danger: true }))) return;
    const params: Record<string, unknown> = { function: chosen, input: parsed.value, writes: write };
    if (target === "session" && session) {
      params.instance = session.instance;
      params.session_id = session.sessionId;
    } else if (cwd.trim()) {
      params.cwd = cwd.trim();
    }
    setBusy(true);
    try {
      const got = await host.call<{ answer?: unknown; refused?: unknown; ms: number }>("devtools.call", params);
      const ok = got.answer !== undefined && (got.answer as { ok?: boolean } | null)?.ok !== false;
      setAnswer({ ok, text: JSON.stringify(got, null, 2) });
    } catch (e) {
      setAnswer({ ok: false, text: errorText(e) });
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="hx-dev-section" data-testid="devtools-call">
      <div className="hx-dev-label">{tr("devtools.call.title")}</div>
      <div className="hx-dev-faint">{tr("devtools.call.about")}</div>
      <div className="hx-dev-form">
        <label className="hx-dev-field">
          <span>{tr("devtools.call.function")}</span>
          <select value={chosen} data-testid="devtools-call-function" onChange={(e) => setName(e.target.value)} disabled={!functions.length}>
            {functions.map((fn) => (
              <option key={fn.name} value={fn.name}>
                {fn.name}
              </option>
            ))}
          </select>
        </label>
        <label className="hx-dev-field">
          <span>{tr("devtools.call.target")}</span>
          <select value={target} data-testid="devtools-call-target" onChange={(e) => setTarget(e.target.value as Target)}>
            {session ? <option value="session">{tr("devtools.call.inSession")}</option> : null}
            <option value="cwd">{tr("devtools.call.inDirectory")}</option>
          </select>
        </label>
        {target === "cwd" ? (
          <label className="hx-dev-field">
            <span>{tr("devtools.call.cwd")}</span>
            <input type="text" className="mono" value={cwd} placeholder={tr("devtools.call.cwdPlaceholder")} onChange={(e) => setCwd(e.target.value)} />
          </label>
        ) : null}
        <label className="hx-dev-check">
          <input type="checkbox" checked={write} data-testid="devtools-call-writes" onChange={(e) => setWrite(e.target.checked)} />
          <span>{tr("devtools.call.writes")}</span>
        </label>
        <label className="hx-dev-field hx-dev-wide">
          <span>{tr("devtools.call.input")}</span>
          <textarea className="mono" rows={6} value={input} data-testid="devtools-call-input" onChange={(e) => setInput(e.target.value)} />
        </label>
        {!parsed.ok ? <div className="hx-dev-error">{tr("devtools.call.badInput", { error: parsed.error })}</div> : null}
        <button type="button" className="btn sm" data-testid="devtools-call-run" disabled={busy || !chosen || !parsed.ok} onClick={() => void call()}>
          {tr(busy ? "devtools.call.running" : "devtools.call.run")}
        </button>
      </div>
      {answer ? (
        <pre className={`hx-pre hx-dev-json${answer.ok ? "" : " hx-dev-bad"}`} data-testid="devtools-call-answer" data-ok={answer.ok}>
          {answer.text}
        </pre>
      ) : null}
    </section>
  );
}

interface SessionParts {
  scripts?: { calls?: number; applied?: number; no_change?: number; failed?: number; refused?: number; recent?: unknown[] };
  health?: { status?: string; checks?: { name: string; status?: string; summary?: string }[] };
  usage?: Record<string, number>;
  tasks?: unknown;
  tasks_error?: string;
}

function SessionReport({ host, session }: { host: HostApi; session: ChosenSession }) {
  const tr = useT();
  const [report, readAgain] = useLoaded(() => host.call<SessionParts>("devtools.session", { instance: session.instance, session_id: session.sessionId }), [session.instance, session.sessionId]);
  return (
    <section className="hx-dev-section" data-testid="devtools-session-report">
      <div className="hx-dev-bar">
        <div className="hx-dev-label">{tr("devtools.session.title")}</div>
        <button type="button" className="btn sm ghost" onClick={readAgain}>
          {tr("devtools.refresh")}
        </button>
      </div>
      {report.state === "failed" ? <div className="hx-dev-error">{report.error}</div> : null}
      {report.state === "ok" ? (
        <div className="hx-dev-list">
          {(["scripts", "health", "usage", "tasks"] as const).map((part) => {
            const value = report.value[part];
            if (value === undefined) {
              return part === "tasks" && report.value.tasks_error ? (
                <div key={part} className="hx-dev-error">
                  {report.value.tasks_error}
                </div>
              ) : (
                <div key={part} className="hx-dev-faint" data-testid="devtools-session-part" data-part={part} data-given="false">
                  {tr("devtools.session.notGiven", { part: tr(`devtools.session.${part}`) })}
                </div>
              );
            }
            return (
              <Disclosure key={part} testId="devtools-session-part" id={part} state="ok" summary={tr(`devtools.session.${part}`)} tail={partTail(part, report.value)}>
                <pre className="hx-pre hx-dev-json">{JSON.stringify(value, null, 2)}</pre>
              </Disclosure>
            );
          })}
        </div>
      ) : null}
    </section>
  );
}

/** A part's figure in its row: the scripts' calls, the health's status, the tasks' count. */
function partTail(part: "scripts" | "health" | "usage" | "tasks", parts: SessionParts): string | undefined {
  if (part === "scripts") return parts.scripts?.calls !== undefined ? String(parts.scripts.calls) : undefined;
  if (part === "health") return parts.health?.status;
  if (part === "tasks") return Array.isArray(parts.tasks) ? String(parts.tasks.length) : undefined;
  return undefined;
}
