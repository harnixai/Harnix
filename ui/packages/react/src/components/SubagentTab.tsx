/**
 * A sub-agent's tab in the right column (`sidebar.tab`, kind `subagent`): the transcript of its own
 * session, read-only, with what it has used and a way to stop it while it runs. One tab per
 * sub-agent, named in the tab's address so that a refresh finds it again. The card in the
 * conversation opens it (`Agent`); whoever composes the product registers `SUBAGENT_TAB`.
 */

import { usageTotals } from "@harnix/core/state";
import { ChatPanel } from "../chat/ChatPanel";
import { compactTokens } from "../chat/format";
import { useHost } from "../host";
import { t, useT } from "../i18n/index";
import { SUBAGENT_KIND, labelOf, parseSubagentAddress } from "./subagentAddress";
import { StopAgent, agentTask, useTasks } from "./subagent";
import { useTabInfo, type SidebarTabType } from "../sidebar";

const LIVE = new Set(["running", "waiting", "pending"]);

function SubagentBody() {
  const t = useT();
  const host = useHost();
  const { tab } = useTabInfo();
  const named = parseSubagentAddress(tab.address);
  const tasks = useTasks(host, named?.session.instance, named?.session.sessionId);
  if (!named) return <div className="note">{t("chat.subagentNone")}</div>;
  const task = agentTask(tasks, named.agentId);
  const tokens = usageTotals(task?.usage ?? null)?.total;
  const space = host.spaces.current();
  return (
    <div className="hx-subagent" data-testid="subagent-tab" data-agent={named.agentId} data-status={task?.status}>
      <div className="hx-subagent-head">
        <span className="hx-truncate" title={labelOf(named.agentId) ?? named.agentId}>
          {labelOf(named.agentId) ?? named.agentId}
        </span>
        {task ? <span className="hx-faint" data-testid="subagent-status">{t(`chat.subagentStatus.${LIVE.has(task.status) ? "running" : "ended"}`)}</span> : null}
        {tokens ? <span className="hx-faint hx-num">{t("chat.subagentTokens", { n: compactTokens(tokens) })}</span> : null}
        <span className="hx-spacer" />
        {task && LIVE.has(task.status) ? (
          <StopAgent host={host} instance={named.session.instance} sessionId={named.session.sessionId} space={space} task={task} />
        ) : null}
      </div>
      <ChatPanel
        sessionId={named.agentId}
        instance={named.session.instance}
        space={space}
        variant="transcript"
        header={false}
        readOnly={t("chat.subagentReadOnly")}
        features={{ contextRing: false, options: false, attachments: false, turnRail: false, feedback: false, copy: false }}
      />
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
