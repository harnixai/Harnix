/** The address of a sub-agent's tab in the right column: the session it ran under and its own session id. */

import { parseResource, resourceAddress } from "../sidebar";

export const SUBAGENT_KIND = "subagent";

/** What a title can say of a sub-agent before its tab has read anything: the label its card had. */
const labels = new Map<string, string>();

export function rememberLabel(agentId: string, label: string): void {
  labels.set(agentId, label);
}

export function labelOf(agentId: string): string | undefined {
  return labels.get(agentId);
}

export function subagentAddress(session: { instance: string; sessionId: string }, agentId: string): string {
  return resourceAddress(SUBAGENT_KIND, [session.instance, session.sessionId, agentId].map(encodeURIComponent).join("/"));
}

/** The session and sub-agent a tab's address names; null for one that names none. */
export function parseSubagentAddress(address: string | null | undefined): { session: { instance: string; sessionId: string }; agentId: string } | null {
  const parsed = address ? parseResource(address) : null;
  if (!parsed || parsed.type !== SUBAGENT_KIND) return null;
  const parts = parsed.path.split("/");
  if (parts.length !== 3 || parts.some((p) => !p)) return null;
  try {
    const [instance, sessionId, agentId] = parts.map(decodeURIComponent) as [string, string, string];
    return { session: { instance, sessionId }, agentId };
  } catch {
    return null;
  }
}
