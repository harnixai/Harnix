/**
 * A sub-agent's tab in the right column (`sidebar.tab`, kind `subagent`): the transcript of its own
 * session, read-only, with what it has used and a way to stop it while it runs. One tab per
 * sub-agent, named in the tab's address so that a refresh finds it again. The card in the
 * conversation opens it (`Agent`); whoever composes the product registers `SUBAGENT_TAB`.
 */

import { useMemo, useState } from "react";
import type { HarnixClient } from "@harnix/core";
import { usageTotals } from "@harnix/core/state";
import { ChatPanel } from "../chat/ChatPanel";
import { compactTokens } from "../chat/format";
import { HarnixUiProvider, useHarnixClient, useStrings } from "../context";
import { useHost } from "../host";
import { t, useT } from "../i18n/index";
import { SUBAGENT_KIND, labelOf, parseSubagentAddress } from "./subagentAddress";
import { StopAgent, agentTask, useTasks } from "./subagent";
import { useTabInfo, type SidebarTabType } from "../sidebar";

const LIVE = new Set(["running", "waiting", "pending"]);

/** The engine refuses to attach a sidechain that has already run to completion. */
const SIDECHAIN_ENDED = -32014;

/**
 * The client as the sub-agent's transcript sees it: when attach is refused because the sidechain has ended,
 * the answer is built from its history (`engine.session.history`), which a finished session can still be read
 * through, and `onEnded` says so. Everything else goes to the client untouched.
 */
function endedReadable(client: HarnixClient, onEnded: () => void): HarnixClient {
  return new Proxy(client, {
    get(target, prop) {
      const value = Reflect.get(target, prop, target);
      if (prop !== "call") return typeof value === "function" ? value.bind(target) : value;
      return async (method: string, params?: Record<string, unknown>) => {
        try {
          return await (value as Function).call(target, method, params);
        } catch (e) {
          if (method !== "harnix.session.attach" || (e as { code?: unknown } | null)?.code !== SIDECHAIN_ENDED) throw e;
          const page = (await target.call("engine.session.history", { ...params, offset: 0, limit: 1 } as never)) as { messages?: unknown[]; total?: number };
          onEnded();
          const total = page.total ?? page.messages?.length ?? 0;
          return {
            session: { session_id: String(params?.session_id), scene: "harnix", turn_state: "idle" },
            history_total: total,
            replay: [],
            truncated: false,
            pending_prompts: [],
            running_turn: null,
            queue: [],
            seq: 0,
          };
        }
      };
    },
  });
}

function SubagentBody() {
  const t = useT();
  const host = useHost();
  const { tab } = useTabInfo();
  const named = parseSubagentAddress(tab.address);
  const client = useHarnixClient();
  const strings = useStrings();
  const [readFromHistory, setReadFromHistory] = useState(false);
  const readable = useMemo(() => endedReadable(client, () => setReadFromHistory(true)), [client]);
  const tasks = useTasks(host, named?.session.instance, named?.session.sessionId);
  if (!named) return <div className="note">{t("chat.subagentNone")}</div>;
  const task = agentTask(tasks, named.agentId);
  const tokens = usageTotals(task?.usage ?? null)?.total;
  const space = host.spaces.current();
  const finished = readFromHistory || (task ? !LIVE.has(task.status) : false);
  return (
    <div className="hx-subagent" data-testid="subagent-tab" data-agent={named.agentId} data-status={task?.status}>
      <div className="hx-subagent-head">
        <span className="hx-truncate" title={labelOf(named.agentId) ?? named.agentId}>
          {labelOf(named.agentId) ?? named.agentId}
        </span>
        {task || finished ? <span className="hx-faint" data-testid="subagent-status">{t(`chat.subagentStatus.${finished ? "ended" : "running"}`)}</span> : null}
        {tokens ? <span className="hx-faint hx-num">{t("chat.subagentTokens", { n: compactTokens(tokens) })}</span> : null}
        <span className="hx-spacer" />
        {task && LIVE.has(task.status) ? (
          <StopAgent host={host} instance={named.session.instance} sessionId={named.session.sessionId} space={space} task={task} />
        ) : null}
      </div>
      <HarnixUiProvider client={readable} strings={strings}>
        <ChatPanel
          sessionId={named.agentId}
          instance={named.session.instance}
          space={space}
          variant="transcript"
          header={false}
          readOnly={t("chat.subagentReadOnly")}
          features={{ contextRing: false, options: false, attachments: false, turnRail: false, feedback: false, copy: false }}
        />
      </HarnixUiProvider>
    </div>
  );
}

/** The contribution that makes the right column able to open a sub-agent's session. */
export const SUBAGENT_TAB: SidebarTabType = {
  id: "harnix.subagent",
  kind: SUBAGENT_KIND,
  priority: "builtin",
  patterns: [`harnix-resource://${SUBAGENT_KIND}/**`],
  multiple: false,
  keepMounted: true,
  title: (address) => {
    const named = parseSubagentAddress(address);
    return (named && labelOf(named.agentId)) || t("chat.subagent");
  },
  render: () => <SubagentBody />,
};
