/**
 * The right column's context tab, standing at the end of every session's strip: what the session's
 * next model call carries — the context's parts, the system blocks each with its source and size,
 * the tools, the model (`observability.context`), the skills and hooks in force
 * (`harnix.session.skills`, `.hooks`), each MCP server's tools and instructions
 * (`settings.mcp.context`), and what the project's trust holds back
 * (`harnix-app.sessions.projectStatus`), with the way to trust the project. Beside the context,
 * what the engine says of the session itself (`observability.context`'s `engine_session`): what its
 * scripts did, its plugins' health checks, and what it has spent since it was created.
 *
 * Each part is read on its own and fails on its own: a method this product does not have (no
 * settings, no Harnix app) leaves its part out rather than the tab.
 */

import { useEffect, useState } from "react";
import { errorText, type McpContext, type SessionHooks, type SessionSkills } from "@harnix/core";
import { ContextReport, Disclosure, useT, useTabInfo, type ContextReportData, type HostSessionRef as SessionKey } from "@harnix/react";

import { Failure, sessionParams, type Observed } from "./shared.tsx";

/** `harnix-app.sessions.projectStatus`: the project's trust, and what it holds back (harnix-app.md §3.1). */
interface ProjectStatus {
  project_root?: string | null;
  trust: "trusted" | "untrusted" | "none" | string;
  categories?: string[];
  withheld?: { key: string; category: string; name: string | null }[];
}

/** `observability.context`'s `engine_session`: `engine.session.get`'s keys, each only when the engine gave it. */
interface EngineSession {
  scripts?: {
    calls: number;
    applied: number;
    no_change: number;
    failed: number;
    refused: number;
    dropped?: number;
    recent?: { point: string; script: string; entry?: string; turn?: number; outcome: string; detail?: string }[];
  };
  health?: { status?: string; checks?: { name: string; status?: string; summary?: string }[] };
  usage?: { input_tokens?: number; output_tokens?: number; cache_creation_input_tokens?: number; cache_read_input_tokens?: number };
}

type ContextAnswer = ContextReportData & { engine_session?: EngineSession };

const HEALTH = ["ok", "degraded", "failing"];
const OUTCOMES = ["applied", "no_change", "failed", "refused"];

/** The engine's own report of the session: its scripts, its plugins' health, what it has spent. Each only when the engine gave it. */
function EngineSessionParts({ session }: { session: EngineSession }) {
  const tr = useT();
  const status = (s: string | undefined) => (s && HEALTH.includes(s) ? tr(`context.healthStatus.${s}`) : (s ?? "—"));
  const { scripts, health, usage } = session;
  // Only what did not take: an applied or unchanged run says nothing a person has to look at.
  const missed = (scripts?.recent ?? []).filter((r) => r.outcome === "failed" || r.outcome === "refused");
  const spent = usage
    ? (usage.input_tokens ?? 0) + (usage.output_tokens ?? 0) + (usage.cache_creation_input_tokens ?? 0) + (usage.cache_read_input_tokens ?? 0)
    : 0;
  return (
    <>
      {scripts ? (
        <section className="obs-section" data-testid="context-scripts">
          <div className="label">{tr("context.scripts")}</div>
          <div className="note" data-testid="context-scripts-counts">
            {tr("context.scriptsCounts", { calls: scripts.calls, applied: scripts.applied, no_change: scripts.no_change, failed: scripts.failed, refused: scripts.refused })}
          </div>
          {missed.length ? (
            <ul className="obs-list">
              {missed.map((run, i) => (
                <li key={i} data-testid="context-script-run" data-outcome={run.outcome} title={[run.script, run.entry].filter(Boolean).join(" · ")}>
                  <span className="kd2">{run.point}</span>
                  <span className="txt mono">{run.script.split("/").pop() || run.script}</span>
                  <span className="kd warn">{OUTCOMES.includes(run.outcome) ? tr(`context.scriptOutcome.${run.outcome}`) : run.outcome}</span>
                  {run.detail ? <span className="kd">{run.detail}</span> : null}
                </li>
              ))}
            </ul>
          ) : null}
          {scripts.dropped ? <div className="note">{tr("context.scriptsDropped", { count: scripts.dropped })}</div> : null}
          {scripts.failed || scripts.refused || scripts.no_change ? <div className="note">{tr("context.scriptsNote")}</div> : null}
        </section>
      ) : null}
      {health ? (
        <section className="obs-section" data-testid="context-health" data-status={health.status}>
          <div className="label">{tr("context.health", { status: status(health.status) })}</div>
          <ul className="obs-list">
            {(health.checks ?? []).map((check) => (
              <li key={check.name} data-testid="context-health-check" data-status={check.status}>
                <span className="kd2">{status(check.status)}</span>
                <span className="txt mono">{check.name}</span>
                {check.summary ? <span className="kd">{check.summary}</span> : null}
              </li>
            ))}
          </ul>
        </section>
      ) : null}
      {usage ? (
        <section className="obs-section" data-testid="context-spent">
          <div className="label">{tr("context.spent")}</div>
          <div className="note" data-testid="context-spent-tokens">
            {tr("obs.tokenTip", {
              input: usage.input_tokens ?? 0,
              read: usage.cache_read_input_tokens ?? 0,
              write: usage.cache_creation_input_tokens ?? 0,
              output: usage.output_tokens ?? 0,
            })}
            {" · "}
            {tr("context.spentTotal", { total: spent })}
          </div>
          <div className="note">{tr("context.spentNote")}</div>
        </section>
      ) : null}
    </>
  );
}

/** What one part of the tab read: its value, its failure, or that the method is not there to call. */
type Part<T> = { state: "loading" } | { state: "ok"; value: T } | { state: "failed"; error: unknown } | { state: "absent" };

function absent(e: unknown): boolean {
  // The host refuses a method `harnix.reachable` does not list before it is sent (`contrib.methodNotDeclared`).
  const text = errorText(e);
  return /not declared|not reachable/i.test(text) || (e as { code?: number } | null)?.code === -32601;
}

function usePart<T>(read: (() => Promise<T>) | null, deps: unknown[], again: number): Part<T> {
  const [part, setPart] = useState<Part<T>>({ state: "loading" });
  useEffect(() => {
    if (!read) {
      setPart({ state: "absent" });
      return;
    }
    let alive = true;
    read()
      .then((value) => alive && setPart({ state: "ok", value }))
      .catch((e: unknown) => alive && setPart(absent(e) ? { state: "absent" } : { state: "failed", error: e ?? "error" }));
    return () => {
      alive = false;
    };
    // The reader is made anew at each draw; what it reads is named by `deps`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, again]);
  return part;
}

/** The tab's body: for the session whose surface it is in. */
export function ContextTab({ observed }: { observed: Observed }) {
  const { tab } = useTabInfo();
  if (!tab.session) return null;
  return <SessionContext observed={observed} session={tab.session} visible={tab.visible} />;
}

export function SessionContext({ observed, session, visible = true }: { observed: Observed; session: SessionKey; visible?: boolean }) {
  const tr = useT();
  const host = observed.host;
  const [again, setAgain] = useState(0);
  const params = sessionParams(observed, session);
  const key = [session.instance, session.sessionId];
  useEffect(() => {
    const offs = [
      host.events.onTurnSettled((e) => {
        if (e.session_id === session.sessionId) setAgain((n) => n + 1);
      }),
      host.subscribe("harnix-app.trust", undefined, () => setAgain((n) => n + 1)),
    ];
    return () => offs.forEach((off) => off());
  }, [host, session.sessionId]);
  const context = usePart<ContextAnswer>(() => host.call("observability.context", params), key, again);
  const skills = usePart<SessionSkills>(() => host.call("harnix.session.skills", params), key, again);
  const hooks = usePart<SessionHooks>(() => host.call("harnix.session.hooks", params), key, again);
  const mcp = usePart<McpContext>(() => host.call("settings.mcp.context", params), key, again);
  const trust = usePart<ProjectStatus>(() => host.call("harnix-app.sessions.projectStatus", params), key, again);
  const [trusting, setTrusting] = useState(false);
  const trustProject = async (status: ProjectStatus) => {
    const names = (status.categories ?? []).map((c) => tr(`context.category.${c}`, { category: c })).join("、");
    const yes = await host.dialogs.confirm(tr("context.trustConfirm", { root: status.project_root ?? "", categories: names }), { title: tr("context.trust"), confirm: tr("context.trust") });
    if (!yes) return;
    setTrusting(true);
    try {
      await host.call("harnix-app.projects.trust", { project_root: status.project_root, trusted: true, instance: session.instance });
      setAgain((n) => n + 1);
    } catch (e) {
      host.shell.notice(errorText(e), "error");
    } finally {
      setTrusting(false);
    }
  };
  if (!visible && context.state === "loading") return null;
  return (
    <div className="obs-context" data-testid="context-tab">
      {context.state === "ok" ? (
        <>
          <div className="note">{tr("obs.contextNote")}</div>
          <ContextReport context={context.value} />
          {context.value.engine_session ? <EngineSessionParts session={context.value.engine_session} /> : null}
        </>
      ) : context.state === "failed" ? (
        <Failure error={context.error} testId="context-report-failed" className="note" />
      ) : context.state === "absent" ? (
        <div className="note" data-testid="context-report-absent">
          {tr("context.noReport")}
        </div>
      ) : null}

      {trust.state === "ok" && trust.value.withheld?.length ? (
        <section className="obs-section" data-testid="context-withheld">
          <div className="label">{tr("context.withheld", { count: trust.value.withheld.length })}</div>
          <div className="note">{tr("context.withheldNote")}</div>
          <ul className="obs-list">
            {trust.value.withheld.map((item) => (
              <li key={item.key} data-category={item.category}>
                <span className="kd2">{tr(`context.category.${item.category}`, { category: item.category })}</span>
                <span className="txt">{item.name ?? item.key}</span>
              </li>
            ))}
          </ul>
          <button type="button" className="btn sm outline wide" data-testid="context-trust" disabled={trusting} onClick={() => void trustProject(trust.value as ProjectStatus)}>
            {tr("context.trust")}
          </button>
        </section>
      ) : trust.state === "failed" ? (
        <Failure error={trust.error} className="note" />
      ) : null}

      <section className="obs-section" data-testid="context-skills">
        <div className="label">{tr("context.skills", { count: skills.state === "ok" ? skills.value.skills.length : "—" })}</div>
        {skills.state === "ok" ? (
          skills.value.skills.length ? (
            <ul className="obs-list">
              {skills.value.skills.map((skill) => (
                <li
                  key={`${skill.tier}/${skill.user_tier ?? ""}/${skill.name}`}
                  data-testid="context-skill"
                  data-tier={skill.user_tier ?? skill.tier}
                  data-withheld={skill.withheld ? "true" : undefined}
                  title={[skill.description, skill.dir].filter(Boolean).join("\n")}
                >
                  {/* A user tier's skill says which: the instance's global skills or the scene's. */}
                  <span className="kd2">{tr(`context.tier.${skill.user_tier ?? skill.tier}`)}</span>
                  <span className="txt">{skill.name}</span>
                  {skill.withheld ? <span className="kd warn">{tr("context.withheldTag")}</span> : null}
                </li>
              ))}
            </ul>
          ) : (
            <div className="note">{skills.value.listed ? tr("context.noSkills") : tr("context.skillsUnlisted")}</div>
          )
        ) : skills.state === "failed" ? (
          <Failure error={skills.error} className="note" />
        ) : skills.state === "absent" ? (
          <div className="note">{tr("context.unavailable")}</div>
        ) : null}
      </section>

      <section className="obs-section" data-testid="context-hooks">
        <div className="label">{tr("context.hooks", { count: hooks.state === "ok" ? hooks.value.hooks.length : "—" })}</div>
        {hooks.state === "ok" ? (
          hooks.value.hooks.length ? (
            <ul className="obs-list">
              {hooks.value.hooks.map((hook, i) => (
                <li key={i} data-testid="context-hook" data-in-force={hook.in_force ? "true" : "false"} className={hook.in_force ? "" : "muted"}>
                  <span className="kd2">{hook.event}</span>
                  <span className="txt">{hook.label}</span>
                  <span className="kd">{tr(`context.source.${hook.source}`)}</span>
                  {hook.withheld ? <span className="kd warn">{tr("context.withheldTag")}</span> : null}
                  {!hook.in_force && !hook.withheld ? <span className="kd">{hook.replaced_by ? tr("context.replacedBy", { source: tr(`context.source.${hook.replaced_by}`) }) : tr("context.notInForce")}</span> : null}
                </li>
              ))}
            </ul>
          ) : (
            <div className="note">{tr("context.noHooks")}</div>
          )
        ) : hooks.state === "failed" ? (
          <Failure error={hooks.error} className="note" />
        ) : hooks.state === "absent" ? (
          <div className="note">{tr("context.unavailable")}</div>
        ) : null}
        {hooks.state === "ok" && hooks.value.unread.length ? <div className="note">{tr("context.hooksUnread", { tiers: hooks.value.unread.map((s) => tr(`context.source.${s}`)).join("、") })}</div> : null}
      </section>

      <section className="obs-section" data-testid="context-mcp">
        <div className="label">{tr("context.mcp", { count: mcp.state === "ok" ? mcp.value.servers.length : "—" })}</div>
        {mcp.state === "ok" ? (
          mcp.value.servers.length ? (
            mcp.value.servers.map((server) => (
              <Disclosure
                key={server.name}
                testId="context-mcp-server"
                state={server.status?.state ?? "ok"}
                summary={
                  <>
                    <span className="hx-tool-name">{server.name}</span>
                    <span className="hx-tool-arg">{server.status?.state ?? ""}</span>
                  </>
                }
                tail={tr("context.mcpTools", { count: server.tools.length, tokens: server.tools.reduce((n, t) => n + t.tokens, 0) })}
              >
                <ul className="obs-list">
                  {server.tools.map((tool) => (
                    <li key={tool.name}>
                      <span className="txt mono">{tool.name}</span>
                      <span className="kd">{tr("obs.tokens", { count: `~${tool.tokens}` })}</span>
                    </li>
                  ))}
                </ul>
                {server.instructions ? (
                  <>
                    <div className="label">{tr("context.mcpInstructions")}</div>
                    <pre className="hx-pre">{server.instructions}</pre>
                  </>
                ) : null}
              </Disclosure>
            ))
          ) : (
            <div className="note">{tr("context.noMcp")}</div>
          )
        ) : mcp.state === "failed" ? (
          <Failure error={mcp.error} className="note" />
        ) : mcp.state === "absent" ? (
          <div className="note">{tr("context.unavailable")}</div>
        ) : null}
      </section>
    </div>
  );
}
