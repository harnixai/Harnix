/**
 * Rerun a call: one of the chosen session's recorded calls, its system blocks replaced or taken out
 * and messages dropped here, sent again to a real provider (`devtools.rerun`, through
 * `engine.session.rerunCall`, kept in the timeline), and the new answer beside the recorded one.
 * The recording is read through the observability extension (`observability.trace`, `.trace.call`);
 * nothing is written to it, and the session is not changed.
 */

import { useState } from "react";
import { errorText, type CallDetail, type Trace } from "@harnix/core";
import { Disclosure, clip, useT, type HostApi } from "@harnix/react";

import { messageLine, rerunEdits, stepLine, usageRows, type RerunRead } from "./model.ts";
import { useLoaded } from "./plugins.tsx";
import type { ChosenSession, DevtoolsStore, PickedCall } from "./store.ts";

export function RerunPane({ host, store, session, call }: { host: HostApi; store: DevtoolsStore; session: ChosenSession | null; call: PickedCall | null }) {
  const tr = useT();
  if (!session) return <div className="hx-dev-faint">{tr("devtools.rerun.chooseSession")}</div>;
  return <Recorded host={host} store={store} session={session} call={call} />;
}

function Recorded({ host, store, session, call }: { host: HostApi; store: DevtoolsStore; session: ChosenSession; call: PickedCall | null }) {
  const tr = useT();
  const target = { instance: session.instance, session_id: session.sessionId };
  const [trace, readAgain] = useLoaded(() => host.call<Trace>("observability.trace", target), [session.instance, session.sessionId]);
  const calls = trace.state === "ok" ? trace.value.calls : [];
  const index = call && calls.some((c) => c.index === call.index) ? call.index : calls.at(-1)?.index;
  // The generation handed over with the call, else the one the list was read from.
  const generation = call?.index === index && call?.generation !== undefined ? call.generation : trace.state === "ok" ? trace.value.run?.generation : undefined;
  return (
    <div className="hx-dev-pane-body" data-testid="devtools-rerun">
      <div className="hx-dev-bar">
        <label className="hx-dev-field">
          <span>{tr("devtools.rerun.call")}</span>
          <select value={index ?? ""} data-testid="devtools-rerun-call" disabled={!calls.length} onChange={(e) => store.pick({ index: Number(e.target.value) })}>
            {calls.map((c, i) => (
              <option key={c.index} value={c.index}>
                {tr("devtools.rerun.callOption", { n: i + 1, turn: c.turn, model: c.model })}
                {c.purpose ? ` · ${c.purpose}` : ""}
              </option>
            ))}
          </select>
        </label>
        <button type="button" className="btn sm ghost" onClick={readAgain}>
          {tr("devtools.refresh")}
        </button>
      </div>
      {trace.state === "failed" ? <div className="hx-dev-error">{trace.error}</div> : null}
      {trace.state === "ok" && !calls.length ? <div className="hx-dev-faint">{tr("devtools.rerun.noCalls")}</div> : null}
      {index !== undefined ? <Editor key={`${index}/${generation ?? ""}`} host={host} session={session} index={index} generation={generation} /> : null}
    </div>
  );
}

function Editor({ host, session, index, generation }: { host: HostApi; session: ChosenSession; index: number; generation: number | undefined }) {
  const tr = useT();
  const [detail] = useLoaded(() => host.call<CallDetail>("observability.trace.call", { instance: session.instance, session_id: session.sessionId, index }), [session.instance, session.sessionId, index]);
  // Each block's text as edited (null: taken out; absent: as recorded), and the messages dropped.
  const [edited, setEdited] = useState<(string | null | undefined)[]>([]);
  const [dropped, setDropped] = useState<Set<number>>(new Set());
  const [provider, setProvider] = useState("");
  const [model, setModel] = useState("");
  const [busy, setBusy] = useState(false);
  const [answer, setAnswer] = useState<{ ok: true; read: RerunRead } | { ok: false; error: string } | null>(null);
  if (detail.state === "loading") return null;
  if (detail.state === "failed") return <div className="hx-dev-error">{detail.error}</div>;
  const { system, messages } = detail.value.input;
  const edits = rerunEdits(system, edited, dropped);
  const edit = (i: number, text: string | null | undefined) => setEdited((was) => Object.assign([...was], { [i]: text }));
  const toggle = (i: number) =>
    setDropped((was) => {
      const next = new Set(was);
      if (!next.delete(i)) next.add(i);
      return next;
    });
  const send = async () => {
    const params: Record<string, unknown> = { instance: session.instance, session_id: session.sessionId, index };
    if (generation !== undefined) params.generation = generation;
    if (edits) params.edits = edits;
    if (provider.trim()) params.provider = provider.trim();
    if (model.trim()) params.model = model.trim();
    setBusy(true);
    try {
      setAnswer({ ok: true, read: await host.call<RerunRead>("devtools.rerun", params) });
    } catch (e) {
      setAnswer({ ok: false, error: errorText(e) });
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      <section className="hx-dev-section" data-testid="devtools-rerun-blocks">
        <div className="hx-dev-label">{tr("devtools.rerun.blocks", { count: system.length })}</div>
        <div className="hx-dev-list">
          {system.map((block, i) => {
            const now = edited[i];
            const state = now === null ? "deleted" : now !== undefined && now !== block.text ? "edited" : null;
            return (
              <Disclosure
                key={i}
                testId="devtools-rerun-block"
                id={String(i)}
                state={state === "deleted" ? "error" : "ok"}
                summary={<span className="mono">{block.source ?? `#${i + 1}`}</span>}
                tail={[`${(now ?? block.text).length} chars`, state ? tr(`devtools.rerun.${state}`) : null].filter(Boolean).join(" · ")}
              >
                <div className="hx-dev-form">
                  <label className="hx-dev-check">
                    <input type="checkbox" checked={now === null} data-testid="devtools-rerun-delete" onChange={(e) => edit(i, e.target.checked ? null : undefined)} />
                    <span>{tr("devtools.rerun.delete")}</span>
                  </label>
                  {state ? (
                    <button type="button" className="btn sm ghost" onClick={() => edit(i, undefined)}>
                      {tr("devtools.rerun.reset")}
                    </button>
                  ) : null}
                  {now !== null ? (
                    <label className="hx-dev-field hx-dev-wide">
                      <textarea className="mono" rows={8} value={now ?? block.text} data-testid="devtools-rerun-text" onChange={(e) => edit(i, e.target.value)} />
                    </label>
                  ) : null}
                </div>
              </Disclosure>
            );
          })}
        </div>
      </section>
      <section className="hx-dev-section" data-testid="devtools-rerun-messages">
        <div className="hx-dev-label">{tr("devtools.rerun.messages", { count: messages.length })}</div>
        <div className="hx-dev-list">
          {messages.map((message, i) => {
            const m = message as { role?: string; content?: unknown };
            return (
              <label key={i} className="hx-dev-check" data-testid="devtools-rerun-message">
                <input type="checkbox" checked={dropped.has(i)} data-testid="devtools-rerun-drop" onChange={() => toggle(i)} />
                <span className="hx-dev-row">
                  <span className="hx-dev-time">{i}</span>
                  <span className="hx-dev-kind">{m.role ?? "?"}</span>
                  <span>{clip(messageLine(m.content), 80)}</span>
                </span>
              </label>
            );
          })}
        </div>
      </section>
      <section className="hx-dev-section">
        <div className="hx-dev-form">
          <label className="hx-dev-field">
            <span>{tr("devtools.rerun.provider")}</span>
            <input type="text" className="mono" value={provider} placeholder={detail.value.input.provider} data-testid="devtools-rerun-provider" onChange={(e) => setProvider(e.target.value)} />
          </label>
          <label className="hx-dev-field">
            <span>{tr("devtools.rerun.model")}</span>
            <input type="text" className="mono" value={model} placeholder={detail.value.input.model} data-testid="devtools-rerun-model" onChange={(e) => setModel(e.target.value)} />
          </label>
          <span className="hx-dev-faint" data-testid="devtools-rerun-changes">
            {tr("devtools.rerun.changes", { blocks: edits?.system?.length ?? 0, messages: edits?.drop_messages?.length ?? 0 })}
          </span>
          <button type="button" className="btn sm" data-testid="devtools-rerun-send" disabled={busy || dropped.size >= messages.length} onClick={() => void send()}>
            {tr(busy ? "devtools.rerun.sending" : "devtools.rerun.send")}
          </button>
        </div>
      </section>
      {answer && !answer.ok ? (
        <div className="hx-dev-error" data-testid="devtools-rerun-error">
          {answer.error}
        </div>
      ) : null}
      {answer?.ok ? <Answer read={answer.read} /> : null}
    </>
  );
}

/** The new answer and how it differs from the recorded one. */
function Answer({ read }: { read: RerunRead }) {
  const tr = useT();
  const { response, diff } = read.answer;
  const same = (part: { same: boolean }) => tr(part.same ? "devtools.rerun.same" : "devtools.rerun.differs");
  const usage = usageRows(diff.usage.recorded, diff.usage.live);
  return (
    <section className="hx-dev-section" data-testid="devtools-rerun-answer" data-same={diff.same} data-status={response.status}>
      <div className="hx-dev-label">
        {tr("devtools.rerun.answer", { status: response.status, provider: read.answer.provider ?? "—", model: read.answer.model ?? "—", ms: read.ms })}
      </div>
      {response.error ? <pre className="hx-pre hx-dev-json hx-dev-bad">{JSON.stringify(response.error, null, 2)}</pre> : null}
      <div className="hx-dev-list">
        <Disclosure testId="devtools-rerun-part" id="text" state={diff.text.same ? "ok" : "error"} initiallyOpen={!diff.text.same} summary={tr("devtools.rerun.part.text")} tail={same(diff.text)}>
          <div className="hx-dev-label">{tr("devtools.rerun.recorded")}</div>
          <pre className="hx-pre hx-dev-json">{diff.text.recorded}</pre>
          <div className="hx-dev-label">{tr("devtools.rerun.live")}</div>
          <pre className="hx-pre hx-dev-json">{diff.text.live}</pre>
        </Disclosure>
        <Disclosure testId="devtools-rerun-part" id="tool_uses" state={diff.tool_uses.same ? "ok" : "error"} summary={tr("devtools.rerun.part.tool_uses")} tail={same(diff.tool_uses)}>
          {diff.tool_uses.steps.length ? null : <div className="hx-dev-faint">{tr("devtools.rerun.noTools")}</div>}
          {diff.tool_uses.steps.map((step, i) => (
            <div key={i} className="hx-dev-row" data-testid="devtools-rerun-step" data-status={step.status}>
              <span className="hx-dev-time">{i}</span>
              <span className="hx-dev-kind">{tr(`devtools.rerun.step.${step.status}`)}</span>
              <span className="mono">{stepLine(step)}</span>
            </div>
          ))}
          {response.tool_uses.length ? <pre className="hx-pre hx-dev-json">{JSON.stringify(response.tool_uses, null, 2)}</pre> : null}
        </Disclosure>
        <Disclosure
          testId="devtools-rerun-part"
          id="stop_reason"
          state={diff.stop_reason.same ? "ok" : "error"}
          summary={tr("devtools.rerun.part.stop_reason")}
          tail={`${diff.stop_reason.recorded ?? "—"} → ${diff.stop_reason.live ?? "—"}`}
        >
          <div className="hx-dev-faint">{same(diff.stop_reason)}</div>
        </Disclosure>
        <Disclosure testId="devtools-rerun-part" id="usage" state="ok" summary={tr("devtools.rerun.part.usage")}>
          {usage.map((row) => (
            <div key={row.key} className="hx-dev-row" data-testid="devtools-rerun-usage">
              <span className="mono">{row.key}</span>
              <span>
                {row.recorded ?? "—"} → {row.live ?? "—"}
              </span>
            </div>
          ))}
        </Disclosure>
      </div>
    </section>
  );
}
