/** The inspector inside the trajectory: one call in full — what went in, what came out, what changed since the call before. */

import { useEffect, useState } from "react";
import { Disclosure, clip, useT, Glyph, Button, Tabs, type HostSessionRef as SessionKey } from "@harnix/react";

import { Failure, locateInConversation, messageText, sessionParams, usageText, type Observed, type TraceCall } from "../shared.tsx";
import { Decisions, useHostDecisions } from "./decisions.tsx";
import { cacheBreak, failed } from "./model.ts";

interface CallDetailData {
  input: {
    system: { source?: string | null; origin?: unknown; text?: string; cache?: unknown }[];
    tools: { name: string; description?: string; input_schema?: unknown }[];
    messages: { role: string; content: unknown }[];
    model: string;
    max_tokens: number;
    thinking?: unknown;
    provider?: string;
    effort?: unknown;
  };
  output: {
    text: string;
    thinking_chars: number;
    tool_uses: { id: string; name: string; input: unknown }[];
    /** What each tool call got back, as the session's next call sent it; empty until that call is made. */
    tool_results?: { id: string; text: string; chars: number; is_error: boolean }[];
    status?: string;
    error?: unknown;
    stop_reason?: string | null;
    usage?: unknown;
    duration_ms?: number | null;
  };
}

/** Whether the developer tools are on this page: only then can a recorded call be sent again. */
function hasDevtools(observed: Observed): boolean {
  try {
    return Boolean(observed.host.extensions?.list().some((e) => e.id === "devtools" && e.enabled));
  } catch {
    return false;
  }
}

export function CallDetail({
  observed,
  session,
  call,
  ordinal,
  previous,
  generation,
  onBack,
}: {
  observed: Observed;
  session: SessionKey;
  call: TraceCall;
  ordinal: number;
  previous: TraceCall | null;
  /** The recording's generation the call was read from, handed on with it. */
  generation?: number;
  onBack: () => void;
}) {
  const tr = useT();
  const [side, setSide] = useState<"input" | "output">("input");
  const [data, setData] = useState<CallDetailData | null>(null);
  const [before, setBefore] = useState<CallDetailData | null>(null);
  const [compare, setCompare] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const decisions = useHostDecisions(observed, session);
  useEffect(() => {
    let alive = true;
    setData(null);
    setBefore(null);
    setError(null);
    const target = sessionParams(observed, session);
    void observed.host
      .call<CallDetailData>("observability.trace.call", { ...target, index: call.index })
      .then((d) => alive && setData(d))
      .catch((e) => alive && setError(e ?? "error"));
    if (previous)
      void observed.host
        .call<CallDetailData>("observability.trace.call", { ...target, index: previous.index })
        .then((d) => alive && setBefore(d))
        .catch(() => undefined);
    return () => {
      alive = false;
    };
  }, [observed, session.instance, session.sessionId, call.index, previous?.index]);
  const copy = () => void navigator.clipboard?.writeText(JSON.stringify(data, null, 2)).catch(() => undefined);
  // The developer tools' rerun pane, with this call: its system blocks edited, sent again, the answers compared.
  const rerun = () =>
    void observed.host.navigate
      .open({ space: "devtools", selection: { rerun: { instance: session.instance, session_id: session.sessionId, index: call.index, ...(generation !== undefined ? { generation } : {}) } } })
      .catch(() => undefined);
  return (
    <div className="traj-inspector call-detail" data-testid="call-detail" data-call={call.index}>
      <div className="cd-h">
        <button type="button" className="ib back" data-testid="call-back" title={tr("common.back")} onClick={onBack}>
          <Glyph name="close" className="glyph" />
        </button>
        <b>#{ordinal}</b>
        <span className="muted">{call.model}</span>
        <span className="sp" />
        {previous ? (
          <button type="button" className={`btn sm outline${compare ? " on" : ""}`} data-testid="call-compare" onClick={() => setCompare(!compare)}>
            {tr("obs.compare")}
          </button>
        ) : null}
        <Button size="sm" onClick={copy}>
          {tr("obs.copyJson")}
        </Button>
        {hasDevtools(observed) ? (
          <Button size="sm" data-testid="call-rerun" onClick={rerun}>
            {tr("obs.rerun")}
          </Button>
        ) : null}
        <Button size="sm" data-testid="call-locate" onClick={() => void locateInConversation(observed.host, session, call.tools.at(0)?.id ?? null)}>
          {tr("obs.locateInConversation")}
        </Button>
      </div>
      <div className="cd-stats">
        {usageText(call.usage)} · {call.duration_ms != null ? `${(call.duration_ms / 1000).toFixed(1)}s` : "—"} · {call.stop_reason ?? call.status}
        {/* The engine leaves `message` empty when the provider said nothing more than the kind. */}
        {failed(call) ? <span data-testid="call-failure"> · {call.error?.message || call.error?.kind}</span> : null}
      </div>
      <Tabs
        label={tr("obs.side.input")}
        value={side}
        onChange={(id) => setSide(id as typeof side)}
        tabs={(["input", "output"] as const).map((s) => ({ id: s, label: tr(`obs.side.${s}`), data: { side: s } }))}
      />
      {error ? <Failure error={error} /> : null}
      {data && compare && before ? <CallDiff before={before} after={data} /> : null}
      {data && side === "input" ? (
        <div data-testid="call-input">
          <div className="label">{tr("obs.blocks", { count: data.input.system.length })}</div>
          {data.input.system.map((block, i) => (
            <Disclosure key={i} testId="call-block" state="ok" summary={<span className="hx-tool-name">{block.source ?? `#${i + 1}`}</span>} tail={`${(block.text ?? "").length} chars`}>
              <pre className="hx-pre">{block.text}</pre>
            </Disclosure>
          ))}
          <div className="label">{tr("obs.toolsCount", { count: data.input.tools.length })}</div>
          <div className="note">{data.input.tools.map((tool) => tool.name).join(", ") || tr("request.noTools")}</div>
          <div className="label">{tr("obs.messagesCount", { count: data.input.messages.length })}</div>
          {data.input.messages.map((message, i) => (
            <Disclosure
              key={i}
              testId="call-message"
              state="ok"
              summary={
                <>
                  <span className="hx-tool-name">{i}</span>
                  <span className="hx-tool-arg">{message.role}</span>
                </>
              }
              tail={clip(messageText(message.content), 60)}
            >
              <pre className="hx-pre">{JSON.stringify(message.content, null, 2)}</pre>
            </Disclosure>
          ))}
          <div className="label">{tr("obs.config")}</div>
          <pre className="hx-pre">{JSON.stringify({ model: data.input.model, max_tokens: data.input.max_tokens, thinking: data.input.thinking, effort: data.input.effort, provider: data.input.provider }, null, 2)}</pre>
        </div>
      ) : null}
      {data && side === "output" ? (
        <div data-testid="call-output">
          {data.output.text ? <div className="otext">{data.output.text}</div> : null}
          {data.output.thinking_chars ? <div className="note">{tr("obs.thinking", { chars: data.output.thinking_chars })}</div> : null}
          {data.output.tool_uses.map((tool) => (
            <div key={tool.id}>
              <div className="label">tool_use · {tool.name}</div>
              <pre className="hx-pre">{JSON.stringify(tool.input, null, 2)}</pre>
              <Decisions list={decisions.get(tool.id) ?? []} />
            </div>
          ))}
          {data.output.tool_uses.map((tool) => {
            const result = data.output.tool_results?.find((r) => r.id === tool.id);
            return (
              <div key={tool.id} className={result?.is_error ? "bad" : ""}>
                <div className="label">
                  tool_result · {tool.name} {result?.is_error ? `· ${tr("obs.error")}` : ""}
                </div>
                <pre className="hx-pre scroll" data-testid="call-tool-result">
                  {result ? result.text : tr("obs.noResultYet")}
                </pre>
              </div>
            );
          })}
          <div className="label">{tr("obs.end")}</div>
          <pre className="hx-pre">{JSON.stringify({ status: data.output.status, error: data.output.error, stop_reason: data.output.stop_reason, usage: data.output.usage, duration_ms: data.output.duration_ms }, null, 2)}</pre>
        </div>
      ) : null}
    </div>
  );
}

/** What differs from the call before: system blocks, tools, and how many messages. */
export function CallDiff({ before, after }: { before: CallDetailData; after: CallDetailData }) {
  const tr = useT();
  const lines: { sign: "+" | "-" | "~"; text: string }[] = [];
  const broke = cacheBreak(before.input.system, after.input.system);
  if (broke) {
    const usage = (after.output.usage ?? {}) as { cache_read_input_tokens?: number; cache_creation_input_tokens?: number };
    lines.push({ sign: "~", text: tr("obs.diff.cache", { block: broke.block, source: broke.source, read: usage.cache_read_input_tokens ?? 0, write: usage.cache_creation_input_tokens ?? 0 }) });
  }
  const blocks = (d: CallDetailData) => new Map(d.input.system.map((b, i) => [b.source ?? `#${i + 1}`, b.text ?? ""]));
  const was = blocks(before);
  const is = blocks(after);
  for (const [name, text] of is) {
    if (!was.has(name)) lines.push({ sign: "+", text: tr("obs.diff.block", { label: name, chars: text.length }) });
    else if (was.get(name) !== text) lines.push({ sign: "~", text: tr("obs.diff.changed", { label: name, from: was.get(name)!.length, to: text.length }) });
  }
  for (const [name, text] of was) if (!is.has(name)) lines.push({ sign: "-", text: tr("obs.diff.block", { label: name, chars: text.length }) });
  const had = new Set(before.input.tools.map((tool) => tool.name));
  const has = new Set(after.input.tools.map((tool) => tool.name));
  for (const name of has) if (!had.has(name)) lines.push({ sign: "+", text: tr("obs.diff.tool", { name }) });
  for (const name of had) if (!has.has(name)) lines.push({ sign: "-", text: tr("obs.diff.tool", { name }) });
  const added = after.input.messages.length - before.input.messages.length;
  if (added) lines.push({ sign: added > 0 ? "+" : "-", text: tr("obs.diff.messages", { count: Math.abs(added) }) });
  if (!lines.length) return <div className="diff none">{tr("obs.diff.same")}</div>;
  return (
    <div className="diff" data-testid="system-diff">
      {lines.map((line, i) => (
        <div key={i} className={`line ${line.sign === "+" ? "add" : line.sign === "-" ? "del" : "mod"}`}>
          <span className="sign">{line.sign}</span>
          {line.text}
        </div>
      ))}
    </div>
  );
}
