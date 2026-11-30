/**
 * A sub-agent's card in the conversation: its last lines, what it has used, a way to stop it while it
 * runs, and "open": its own session in the right column, read-only (`SubagentTab`).
 *
 * The task behind the card comes from the session's task list (`harnix.session.tasks`), matched by the
 * sub-agent's session id; a card with no task shows its lines and nothing more.
 */

import { memo, useEffect, useState } from "react";
import type { TaskRow } from "@harnix/core";
import { usageTotals, type BlockOf } from "@harnix/core/state";
import { explainError } from "../strings";
import { compactTokens } from "../chat/format";
import { useChat } from "../chat/types";
import { useStrings } from "../context";
import { useOptionalHost, type HostApi } from "../host";
import { useT } from "../i18n/index";
import { rememberLabel, subagentAddress, SUBAGENT_KIND } from "./subagentAddress";

const LIVE = new Set(["running", "waiting", "pending"]);
const STOP_ARMED_MS = 3000;

/** One topic read per session however many cards ask: the first card to draw subscribes, the last to go lets it go. */
const lists = new Map<string, { value: { tasks: TaskRow[] } | undefined; listeners: Set<() => void>; stop: () => void }>();

export function useTasks(host: HostApi | null, instance: string | undefined, sessionId: string | undefined): TaskRow[] | undefined {
  const [, redraw] = useState(0);
  const key = `${instance}\u0000${sessionId}`;
  useEffect(() => {
    if (!host || !instance || !sessionId) return;
    let entry = lists.get(key);
    if (!entry) {
      const made: { value: { tasks: TaskRow[] } | undefined; listeners: Set<() => void>; stop: () => void } = {
        value: undefined,
        listeners: new Set(),
        stop: () => undefined,
      };
      made.stop = host.subscribe("harnix.session.tasks", { instance, session_id: sessionId }, (v) => {
        made.value = v as { tasks: TaskRow[] };
        for (const fn of [...made.listeners]) fn();
      });
      lists.set(key, made);
      entry = made;
    }
    const held = entry;
    const fn = () => redraw((n) => n + 1);
    held.listeners.add(fn);
    if (held.value) fn();
    return () => {
      held.listeners.delete(fn);
      if (!held.listeners.size) {
        held.stop();
        lists.delete(key);
      }
    };
  }, [host, instance, sessionId, key]);
  return lists.get(key)?.value?.tasks;
}

/** The task of a sub-agent: the one that names its session (the engine's row says it in `detail.agent_session_id`; its id is the tool call's). */
export function agentTask(tasks: readonly TaskRow[] | undefined, agentId: string): TaskRow | undefined {
  return tasks?.find((x) => x.task_id === agentId || x.agent_session === agentId || x.detail?.agent_session_id === agentId);
}

/** Stop a task: a first press arms it for a few seconds, a second stops it, as a running turn is interrupted. */
export function StopAgent({ host, instance, sessionId, space, task }: { host: HostApi; instance: string; sessionId: string; space: string; task: TaskRow }) {
  const t = useT();
  const [armed, setArmed] = useState(false);
  const [stopping, setStopping] = useState(false);
  useEffect(() => {
    if (!armed) return;
    const timer = setTimeout(() => setArmed(false), STOP_ARMED_MS);
    return () => clearTimeout(timer);
  }, [armed]);
  const press = async () => {
    if (!armed) return setArmed(true);
    setArmed(false);
    setStopping(true);
    try {
      const done = await host.call<{ stopped?: boolean }>("observability.tasks.stop", { instance, session_id: sessionId, space, task_id: task.task_id });
      if (done?.stopped === false) host.shell.notice(t("chat.subagentNotStopped"));
    } catch (e) {
      host.shell.notice(explainError(e), "error");
    } finally {
      setStopping(false);
    }
  };
  return (
    <button
      type="button"
      className={`hx-btn hx-btn-xs${armed ? " hx-btn-danger" : ""}`}
      data-testid="conv-agent-stop"
      data-armed={armed ? "true" : undefined}
      disabled={stopping}
      title={t("chat.subagentStopTitle")}
      onClick={() => void press()}
    >
      {t(armed ? "chat.subagentStopAgain" : "chat.subagentStop")}
    </button>
  );
}

export const Agent = memo(function Agent({ block }: { block: BlockOf<"agent"> }) {
  const strings = useStrings();
  const t = useT();
  const host = useOptionalHost();
  const { session, space } = useChat();
  const tasks = useTasks(host, session?.instance, session?.sessionId);
  const task = agentTask(tasks, block.id);
  const running = block.state !== "complete" && (!task || LIVE.has(task.status));
  const tokens = usageTotals(task?.usage ?? null)?.total;
  // With no right column to open it in (the card drawn outside the shell, or no type claims it) the card unfolds its lines instead.
  const [unfolded, setUnfolded] = useState(false);
  const open = () => {
    if (!host || !session) return setUnfolded((v) => !v);
    rememberLabel(block.id, block.label);
    try {
      host.sidebar.openResource(subagentAddress(session, block.id), { kind: SUBAGENT_KIND });
    } catch {
      setUnfolded((v) => !v);
    }
  };
  const lines = block.lines.slice(unfolded ? -400 : -40);
  return (
    <div className="hx-blk hx-agent" data-testid="conv-agent" data-id={block.id} data-state={block.state}>
      <div className="hx-agent-head">
        <span className="hx-tag">{strings.subagent}</span>
        <span className="hx-truncate">{block.label}</span>
        {tokens ? (
          <span className="hx-faint hx-num" data-testid="conv-agent-usage">
            {t("chat.subagentTokens", { n: compactTokens(tokens) })}
          </span>
        ) : null}
        {block.state === "complete" ? <span className="hx-pill">{strings.subagentDone}</span> : <span className="hx-spinner" aria-hidden />}
        <span className="hx-spacer" />
        {running && host && session && task ? <StopAgent host={host} instance={session.instance} sessionId={session.sessionId} space={space ?? host.spaces.current()} task={task} /> : null}
        <button type="button" className="hx-btn hx-btn-xs" data-testid="conv-agent-open" aria-expanded={host && session ? undefined : unfolded} onClick={open}>
          {t("chat.subagentOpen")}
        </button>
      </div>
      <div className={`hx-agent-lines${unfolded ? " unfolded" : ""}`}>
        {lines.map((line, index) => (
          <div key={index} className="hx-truncate">
            {line.text.length > 200 ? `${line.text.slice(0, 200)} … (+${line.text.length - 200})` : line.text}
          </div>
        ))}
      </div>
    </div>
  );
});
