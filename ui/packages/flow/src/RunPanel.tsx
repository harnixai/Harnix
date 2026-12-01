/**
 * A run's details, shared by the two places that show one: the panel beside the conversation in
 * the flow space and the system console (`RunDetail` in `tabs.tsx`), and the right column's 流程
 * tab of a task's main session (`TaskTab.tsx`).
 *
 *   PhaseBadge       a run's state as a pill
 *   RunHead          title, id, state, its pace; pause / resume, cancel with a reason, a switch to
 *                    another flow of its bundle (before its first station passed), 再跑一次 and
 *                    删除运行 once it is over (what goes and what stays asked first, then what was
 *                    taken away, kept or could not be taken away listed); under it whether its definition is still current, how its flow was
 *                    chosen and switched, its definition's digest, its archive (verified on
 *                    request), its child runs, the warnings its gates found and what its sessions
 *                    proposed (accepted or dismissed on the record)
 *   DryControls      a dry run's hands: the next piece of work, or everything up to a person
 *   RunStations      every station on a row: status, time, tokens, its output in a line, and the
 *                    results of its gates; a row clicked picks the station
 *   OutputDirLine    where the deliverables go (a task's `output_dir`): copy the path, open the files tab
 *   WorktreeLine     a task run in a worktree: its branch, and once it is over 合回 / 保留分支 / 丢弃
 *   RunSessionsList  the run's main session, sub-agents and tasks, each opened in the middle
 *   RunCommands      the commands of its bundle, run as the run pinned them (`bundles.tsx`)
 *   RunExecs         the processes it started (its history's `exec` lines): command, sandbox, end
 *   RunPanel         all of them with the graph and the picked station's panel, following the
 *                    station at work until a person picks one
 *
 * Every part draws from the `run {run}` topic (`useRunView`) and acts through the module's methods.
 */

import { useEffect, useState } from "react";
import { t, useHost, useT, Button, Select, Textarea, type HostSessionRef as SessionRef } from "@harnix/react";

import { FlowGraph } from "./FlowGraph";
import { archivePath, canDelete, canRerun, defState, deletePlan, deleteTotals, runBundle, switchTargets } from "./actions";
import { BundleCommands } from "./bundles";
import { FindingCounts } from "./checks";
import { errorText, useDefs, useMethod, useRunHistory, useRunView } from "./hooks";
import {
  actorLabel,
  argvText,
  byModelLine,
  checkTone,
  childRunsOf,
  defOf,
  execHeld,
  execsOf,
  newWarnings,
  proposalsOf,
  runWarnings,
  formatDuration,
  formatTime,
  formatTokens,
  isDryRun,
  methodName,
  phaseOf,
  phaseTone,
  pretty,
  runElapsed,
  runLive,
  runUsage,
  sessionOf,
  stationElapsed,
  stationStyle,
  stationTitle,
  stationUsage,
  tokensOf,
} from "./model";
import { StationPanel } from "./StationPanel";
import type { ArchiveReport, ArchiveRow, BundleRow, CheckRec, DeleteAnswer, DeleteItem, DryProgress, History, Phase, ProposalRec, RunSessions, RunStatus, RunView, SessionWire, StationRec, WorkspaceInfo, WorktreeRec } from "./types";
import type { RunWarning } from "./model";

/** Now, again every second while `live`: elapsed times of what is still going. */
export function useNow(live: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!live) return undefined;
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, [live]);
  return now;
}

export function asRef(s: SessionWire | null | undefined): SessionRef | null {
  return s && typeof s.instance === "string" && typeof s.session_id === "string" ? { instance: s.instance, sessionId: s.session_id } : null;
}

/**
 * The station a run is at: the first of the definition's order that is being worked on, held or
 * unmet; none while nothing is (not started, or over).
 */
export function currentStation(view: RunView | null | undefined): string | null {
  const def = defOf(view);
  if (!def) return null;
  const open = (rec: StationRec | undefined) => rec?.status === "working" || rec?.status === "unmet" || rec?.status === "held";
  return def.stations.find((s) => open(view!.record.stations[s.id]))?.id ?? null;
}

/**
 * Where a run is, as "station k of n": the current station's place in the definition's order,
 * the last once it is over, and 0 before it has entered any.
 */
export function taskStep(view: RunView | null | undefined): { k: number; n: number } | null {
  const def = defOf(view);
  if (!def) return null;
  const n = def.stations.length;
  const current = currentStation(view);
  if (current) return { k: def.stations.findIndex((s) => s.id === current) + 1, n };
  if (!runLive({ phase: view!.phase, status: view!.record.status })) return { k: n, n };
  const entered = def.stations.filter((s) => view!.record.stations[s.id]?.entered_at != null).length;
  return { k: entered, n };
}

/** A run's deliverables directory, as its record holds it; null when it has none. */
export function outputDirOf(view: RunView | null | undefined): string | null {
  const dir = (view?.record as { output_dir?: unknown } | undefined)?.output_dir;
  return typeof dir === "string" && dir ? dir : null;
}

/** The reasons a run waits for that have a sentence of their own (`flowui.waiting.*`). */
const WAITING = new Set(["approval", "confirm", "held", "unmet", "failed", "external", "children", "work"]);

/** A run's state as a pill: a spinner while it is pausing; why it waits, when it does, in one sentence. */
export function PhaseBadge({ phase, testid }: { phase: Phase; testid?: string }) {
  const t = useT();
  return (
    <span className={`hx-flow-pill hx-flow-phase hx-flow-tone-${phaseTone(phase.state)}`} data-testid={testid} data-phase={phase.state} data-reason={phase.reason ?? undefined}>
      {phase.state === "pausing" || phase.state === "running" ? <span className={`hx-flow-spin${phase.state === "running" ? " hx-flow-spin-slow" : ""}`} aria-hidden="true" /> : null}
      {phase.state === "waiting" && phase.reason && WAITING.has(phase.reason) ? t("flowui.waiting." + phase.reason) : t("flowui.phase." + phase.state)}
    </span>
  );
}

/* ── the head ─────────────────────────────────────────────────────────── */

export interface RunHeadProps {
  view: RunView;
  module: string;
  /** Given: a run started from this one (运行一次) is shown with it; else a line in the banner names it. */
  onRun?: ((run: string, flow: string) => void) | null;
}

export function RunHead({ view, module, onRun }: RunHeadProps) {
  const t = useT();
  const nest = useHost();
  const run = view.record;
  const active = run.status === "active";
  const now = useNow(active);
  const [form, setForm] = useState<"cancel" | "switch" | null>(null);
  const [reason, setReason] = useState("");
  const [to, setTo] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Kept with the run it is of: the head may be given another run.
  const [deletion, setDeletion] = useState<{ run: string; answer: DeleteAnswer } | null>(null);
  const deleted = deletion?.run === run.id ? deletion.answer : null;
  // Gone: nothing more is done with it; what the deletion did stays shown.
  const gone = deleteTotals(deleted, run.id).gone;
  // The run's bundle, for the flows it may switch to: asked only while a switch may still be made.
  const bundle = runBundle(view);
  const first = defOf(view)?.stations[0]?.id;
  const switchable = active && !!bundle && !isDryRun(run.id) && (!first || run.stations[first]?.status !== "passed");
  const bundles = useMethod<BundleRow[]>(module, "bundles", switchable ? (run.project_root ? { project: run.project_root } : {}) : null);
  const targets = switchTargets(view, bundles.value);
  const call = async (name: "cancel" | "pause" | "resume" | "switch" | "rerun", params: Record<string, unknown> = {}) => {
    setBusy(true);
    setError(null);
    try {
      const answer = await nest.call<{ run?: string; to?: string } | null>(methodName(module, name), { run: run.id, ...params });
      if (name === "cancel" || name === "switch") {
        setForm(null);
        setReason("");
      }
      if (name === "rerun" && answer?.run) {
        if (onRun) onRun(answer.run, run.flow);
        else notice(nest, t("flowui.rerun.started", { run: answer.run }));
      }
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const remove = async () => {
    const plan = deletePlan(view);
    const text = [
      t("flowui.delete.ask", { run: run.id }),
      plan.children ? t("flowui.delete.children", { n: plan.children }) : "",
      t("flowui.delete.goes"),
      plan.branch ? t("flowui.delete.branch", { branch: plan.branch }) : "",
      plan.outputDir ? t("flowui.delete.staysOutput", { dir: plan.outputDir }) : "",
      plan.archive ? t("flowui.delete.staysArchive", { dir: plan.archive }) : "",
      t("flowui.delete.stays"),
    ]
      .filter(Boolean)
      .join(" ");
    if (!(await nest.dialogs.confirm(text, { title: t("flowui.delete.title"), confirm: t("flowui.delete.title"), danger: true }))) return;
    setBusy(true);
    setError(null);
    try {
      setDeletion({ run: run.id, answer: await nest.call<DeleteAnswer>(methodName(module, "run.delete"), { run: run.id }) });
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const open = (kind: "cancel" | "switch") => {
    setError(null);
    setReason("");
    if (kind === "switch") setTo(targets[0]?.name ?? "");
    setForm(form === kind ? null : kind);
  };
  const shown: Phase = phaseOf({ phase: view.phase, status: run.status });
  const usage = runUsage(run);
  const tokens = tokensOf(usage);
  const warnings = runWarnings(run);
  useWarningNotice(run.id, run.title || run.subject || run.id, warnings);
  return (
    <>
      <div className="hx-flow-head">
        <div className="hx-flow-head-title">{run.title || run.subject || run.id}</div>
        <code className="hx-flow-id">{run.id}</code>
        <PhaseBadge phase={shown} testid="flow-run-phase" />
        {run.pace === "step" ? (
          <span className="hx-flow-pill hx-flow-tone-info" data-testid="flow-run-pace" data-pace="step" title={t("flowui.pace.stepHint")}>
            {t("flowui.pace.step")}
          </span>
        ) : null}
        <span className="hx-flow-grow" />
        {active && !isDryRun(run.id) ? (
          run.paused ? (
            <Button size="sm" data-testid="flow-resume-run" disabled={busy} onClick={() => void call("resume")}>
              {t("flowui.act.resume")}
            </Button>
          ) : (
            <Button size="sm" data-testid="flow-pause-run" disabled={busy} onClick={() => void call("pause")}>
              {t("flowui.act.pause")}
            </Button>
          )
        ) : null}
        {targets.length ? (
          <Button size="sm" data-testid="flow-switch-open" disabled={busy} title={t("flowui.switch.hint")} onClick={() => open("switch")}>
            {t("flowui.switch.open")}
          </Button>
        ) : null}
        {!gone && canRerun(view, isDryRun(run.id)) ? (
          <Button size="sm" data-testid="flow-rerun" disabled={busy} title={t("flowui.rerun.hint")} onClick={() => void call("rerun")}>
            {t("flowui.rerun")}
          </Button>
        ) : null}
        {!gone && canDelete(view, isDryRun(run.id)) ? (
          <Button size="sm" data-testid="flow-delete-run" disabled={busy} title={t("flowui.delete.hint")} onClick={() => void remove()}>
            {run.deleting || (deleted && !gone) ? t("flowui.delete.again") : t("flowui.delete")}
          </Button>
        ) : null}
        <Button size="sm" data-testid="flow-cancel-run" disabled={!active} onClick={() => open("cancel")}>
          {t("flowui.act.cancelRun")}
        </Button>
      </div>
      <div className="hx-flow-meta hx-flow-faint" data-testid="flow-run-meta" data-tokens={tokens}>
        {t("flowui.overview.meta", { flow: run.flow, subject: run.subject, at: formatTime(run.created_at), by: `${run.created_by?.kind ?? ""}:${run.created_by?.id ?? ""}` })}
        {` · ${t("flowui.overview.elapsed", { d: formatDuration(runElapsed(run, now)) })}`}
        {tokens ? (
          <span data-testid="flow-run-tokens" title={byModelLine(usage) || undefined}>
            {` · ${t("flowui.tokens", { n: formatTokens(tokens) })}`}
          </span>
        ) : null}
        {run.parent ? ` · ${t("flowui.overview.parent", { run: run.parent.run, station: run.parent.station })}` : ""}
        {run.def_digest ? (
          <span data-testid="flow-run-def-digest" data-digest={run.def_digest} title={run.def_digest}>
            {` · ${t("flowui.overview.def", { digest: run.def_digest.slice(0, 7) })}`}
          </span>
        ) : null}
      </div>
      {run.status !== "active" && run.def_digest && !isDryRun(run.id) ? <DefStateLine view={view} module={module} /> : null}
      <RunWarnings warnings={warnings} />
      <RunProposals view={view} module={module} />
      {form === "cancel" ? (
        <div className="hx-flow-form" data-testid="flow-cancel-form">
          <Textarea data-testid="flow-cancel-reason" rows={2} value={reason} placeholder={t("flowui.act.reasonRequired")} onChange={(e) => setReason(e.target.value)} />
          <div className="hx-flow-actions">
            <Button variant="primary" size="sm" data-testid="flow-cancel-submit" disabled={!reason.trim() || busy} onClick={() => void call("cancel", { reason: reason.trim() })}>
              {t("flowui.act.submit.cancel")}
            </Button>
            <Button variant="ghost" size="sm" onClick={() => setForm(null)}>
              {t("flowui.act.cancel")}
            </Button>
          </div>
        </div>
      ) : null}
      {form === "switch" && targets.length ? (
        <div className="hx-flow-form" data-testid="flow-switch-form">
          <label className="hx-flow-label" htmlFor="hx-flow-switch-to">
            {t("flowui.switch.to")}
          </label>
          <Select id="hx-flow-switch-to" data-testid="flow-switch-to" value={to} onChange={(e) => setTo(e.target.value)}>
            {targets.map((f) => (
              <option key={f.name} value={f.name}>
                {f.title === f.name ? f.name : `${f.title} (${f.name})`}
              </option>
            ))}
          </Select>
          <div className="hx-flow-faint">{t("flowui.switch.note")}</div>
          <Textarea data-testid="flow-switch-reason" rows={2} value={reason} placeholder={t("flowui.act.reasonRequired")} onChange={(e) => setReason(e.target.value)} />
          <div className="hx-flow-actions">
            <Button variant="primary" size="sm" data-testid="flow-switch-submit" disabled={!reason.trim() || !to || busy} onClick={() => void call("switch", { to, reason: reason.trim() })}>
              {t("flowui.switch.submit")}
            </Button>
            <Button variant="ghost" size="sm" onClick={() => setForm(null)}>
              {t("flowui.act.cancel")}
            </Button>
          </div>
        </div>
      ) : null}
      {deleted ? <RunDeleteReport answer={deleted} /> : null}
      {error ? (
        <div className="hx-flow-error" role="alert">
          {error}
        </div>
      ) : null}
    </>
  );
}

/** One thing a run left, as the deletion's answer names it: what it is, where, and why it stayed. */
function DeleteItemLine({ item }: { item: DeleteItem }) {
  const t = useT();
  const where = item.path ?? item.branch ?? null;
  return (
    <li data-what={item.what}>
      {t("flowui.delete.what." + item.what)}
      {where ? (
        <>
          {" "}
          <code className="hx-flow-id">{where}</code>
        </>
      ) : null}
      {item.why ? ` — ${item.why}` : ""}
    </li>
  );
}

/**
 * What `run.delete` did, a block per run (children first): deleted or left marked, then what was
 * taken away, what was kept and why, what could not be taken away and why.
 */
export function RunDeleteReport({ answer }: { answer: DeleteAnswer }) {
  const t = useT();
  return (
    <div className="hx-flow-run-notes" data-testid="flow-delete-report">
      {answer.runs.map((r) => (
        <div key={r.run} data-testid="flow-delete-run-report" data-run={r.run} data-deleted={r.deleted ? "true" : "false"}>
          <div className={r.deleted ? "" : "hx-flow-tone-warn"}>{t(r.deleted ? "flowui.delete.done" : "flowui.delete.left", { run: r.run })}</div>
          {(["removed", "kept", "failed"] as const).map((k) =>
            r[k]?.length ? (
              <div key={k} className="hx-flow-faint" data-testid={`flow-delete-${k}`}>
                {t("flowui.delete." + k)}
                <ul>
                  {r[k].map((item, i) => (
                    <DeleteItemLine key={i} item={item} />
                  ))}
                </ul>
              </div>
            ) : null,
          )}
        </div>
      ))}
    </div>
  );
}

/**
 * What a run's record says of it beyond its stations, a line each, under its head: how its flow
 * was chosen (by the bundle's route, by triage), each switch to another flow of the bundle, the
 * worktree of its own a child forked, where it was archived, the child runs its tasks started, and
 * what each model its calls went to spent.
 */
export function RunNotes({ view, module, onOpenRun }: { view: RunView; module: string; onOpenRun?: ((run: string, flow: string) => void) | null }) {
  const t = useT();
  const run = view.record;
  const routed = run.routed && run.routed.by !== "named" ? run.routed : null;
  const fork = run.worktree?.fork ?? null;
  const children = childRunsOf(run);
  const models = byModelLine(runUsage(run));
  if (!routed && !run.switched?.length && !fork && !run.archive && !children.length && !models) return null;
  return (
    <div className="hx-flow-run-notes hx-flow-faint" data-testid="flow-run-notes">
      {models ? (
        <div data-testid="flow-run-models">
          {t("flowui.usage.models")}: {models}
        </div>
      ) : null}
      {routed ? (
        <div data-testid="flow-run-routed" data-by={routed.by}>
          {t("flowui.routed." + routed.by)}
          {routed.reason ? ` — ${routed.reason}` : ""}
        </div>
      ) : null}
      {(run.switched ?? []).map((w, i) => (
        <div key={i} data-testid="flow-run-switched" data-from={w.from} data-to={w.to}>
          {t("flowui.switched", { from: w.from, to: w.to, by: actorLabel(w.by), at: formatTime(w.at) })}
          {w.reason ? ` — ${w.reason}` : ""}
        </div>
      ))}
      {fork ? (
        <div data-testid="flow-run-forked" title={fork.parent_path}>
          {t("flowui.worktree.forked", { branch: fork.parent_branch })}
        </div>
      ) : null}
      {run.archive ? <ArchiveLine view={view} module={module} /> : null}
      {children.length ? (
        <div data-testid="flow-run-children" data-count={children.length}>
          {t("flowui.overview.children", { n: children.length })}
          <ul className="hx-flow-list">
            {children.map((c) => (
              <ChildRunLine key={c.run} child={c} module={module} onOpen={onOpenRun ?? null} />
            ))}
          </ul>
        </div>
      ) : null}
    </div>
  );
}

/** A child run on a line: its state, and a button to open it where the page can. */
function ChildRunLine({ child, module, onOpen }: { child: { station: string; task: string; run: string }; module: string; onOpen: ((run: string, flow: string) => void) | null }) {
  const t = useT();
  const view = useRunView(module, child.run);
  const phase = view ? phaseOf({ phase: view.phase, status: view.record.status }) : null;
  return (
    <li data-testid={`flow-run-child-${child.run}`} data-phase={phase?.state ?? undefined}>
      <code className="hx-flow-id" title={`${child.station}/${child.task}`}>
        {child.run}
      </code>{" "}
      {phase ? <PhaseBadge phase={phase} testid={`flow-run-child-phase-${child.run}`} /> : null}
      {onOpen && view ? (
        <Button variant="ghost" size="sm" data-testid={`flow-run-child-open-${child.run}`} onClick={() => onOpen(child.run, view.record.flow)}>
          {t("flowui.overview.childOpen")}
        </Button>
      ) : null}
    </li>
  );
}

/**
 * Whether the definition a run that is over ran is still the one on offer: the same, saved since,
 * or gone — the flows as a task of its project sees them.
 */
export function DefStateLine({ view, module }: { view: RunView; module: string }) {
  const t = useT();
  const run = view.record;
  const defs = useDefs(module, run.project_root ?? null);
  const state = defs.loaded ? defState(run, defs.list) : null;
  if (!state) return null;
  return (
    <div data-testid="flow-run-def-state" data-state={state} className={`hx-flow-faint${state === "current" ? "" : " hx-flow-tone-warn"}`}>
      {t("flowui.defState." + state, { digest: run.def_digest.slice(0, 7), flow: run.flow })}
    </div>
  );
}

/** A line in the shell's banner; a host without one says nothing. */
function notice(nest: ReturnType<typeof useHost>, text: string): void {
  try {
    nest.shell.notice(text, "info");
  } catch {
    // No banner here.
  }
}

/**
 * Where the run was archived, and 核对归档: the archive checked against its record and the run's
 * ledger (`archive.verify`, nothing changed), what it found listed under it.
 */
export function ArchiveLine({ view, module }: { view: RunView; module: string }) {
  const t = useT();
  const nest = useHost();
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<ArchiveReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const run = view.record;
  const archive = run.archive;
  if (!archive) return null;
  const verify = async () => {
    setBusy(true);
    setError(null);
    try {
      // The archive's absolute place: the ledger's when it lists the run, else its dir under the project.
      let dir = archivePath(view);
      try {
        const rows = await nest.call<ArchiveRow[] | null>(methodName(module, "archive.list"), { project_root: run.project_root ?? undefined, flow: run.flow });
        dir = rows?.find((r) => r.run === run.id)?.path ?? dir;
      } catch {
        // No listing: the path from the record.
      }
      if (!dir) throw new Error(t("flowui.archive.noPath"));
      setReport(await nest.call<ArchiveReport>(methodName(module, "archive.verify"), { dir }));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const problems = report ? archiveProblems(report) : [];
  return (
    <div data-testid="flow-run-archive" data-dir={archive.dir}>
      {t("flowui.archive.dir")}{" "}
      <code className="hx-flow-id" title={archive.record_sha256}>
        {archive.dir}
      </code>{" "}
      <Button variant="ghost" size="sm" data-testid="flow-archive-verify" disabled={busy} onClick={() => void verify()}>
        {t("flowui.archive.verify")}
      </Button>
      {report ? (
        <div className={report.ok ? "hx-flow-tone-ok" : "hx-flow-tone-error"} data-testid="flow-archive-report" data-ok={report.ok ? "true" : "false"} data-record={report.record ?? undefined}>
          {report.ok ? t("flowui.archive.ok", { n: report.checked ?? 0 }) : t("flowui.archive.bad", { n: problems.length })}
          {report.record && report.record !== "matches" ? ` · ${t("flowui.archive.record." + (report.record === "differs" ? "differs" : "noLedger"))}` : ""}
          {problems.length ? (
            <ul className="hx-flow-list">
              {problems.map((p, i) => (
                <li key={i}>{p}</li>
              ))}
            </ul>
          ) : null}
        </div>
      ) : null}
      {report?.unchecked?.length ? (
        <div className="hx-flow-hint" data-testid="flow-archive-unchecked" data-n={report.unchecked.length}>
          {t("flowui.archive.unchecked", { n: report.unchecked.length })}
          <ul className="hx-flow-list">
            {report.unchecked.map((u, i) => (
              <li key={i}>
                <code>{u.path}</code> · {t("flowui.archive.uncheckedWhy." + (u.problem === "outside" ? "outside" : "notArchived"))}
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {error ? (
        <div className="hx-flow-error" role="alert">
          {error}
        </div>
      ) : null}
    </div>
  );
}

/** What an archive check found, a line each: files missing, extra, changed, not listed, evidence, the rest. */
function archiveProblems(r: ArchiveReport): string[] {
  const out: string[] = [];
  for (const [key, list] of [
    ["missing", r.missing],
    ["extra", r.extra],
    ["changed", r.changed],
    ["unlisted", r.unlisted],
  ] as const) {
    for (const path of list ?? []) out.push(t("flowui.archive." + key, { path }));
  }
  for (const e of r.evidence ?? []) out.push(`${e.path}: ${e.problem}`);
  for (const p of r.problems ?? []) out.push(p);
  return out;
}

/** What a page has told of: per run, the warnings seen. Shared by every head drawing the run, so each is told once. */
const toldWarnings = new Map<string, Set<string>>();

/**
 * A line in the shell's banner when a run shows a warning it had not shown before on this page
 * (`newWarnings`): those it had when first drawn are listed under its head, not announced.
 */
function useWarningNotice(run: string, title: string, warnings: RunWarning[]): void {
  const t = useT();
  const nest = useHost();
  const keys = warnings.map((w) => w.key).join("\n");
  useEffect(() => {
    const before = toldWarnings.get(run);
    const fresh = newWarnings(before, warnings);
    toldWarnings.set(run, new Set([...(before ?? []), ...warnings.map((w) => w.key)]));
    const first = fresh[0];
    if (!first) return;
    try {
      nest.shell.notice(t("flowui.warnings.notice", { run: title, station: first.station, message: first.message, n: fresh.length }), "info");
    } catch {
      // A host without a banner: the warning is listed under the head all the same.
    }
  }, [run, keys]);
}

/** The `warn` findings of the run's gates, passed ones' included: station, check, where, what. */
export function RunWarnings({ warnings }: { warnings: RunWarning[] }) {
  const t = useT();
  if (!warnings.length) return null;
  return (
    <div className="hx-flow-run-warnings" data-testid="flow-run-warnings" data-count={warnings.length}>
      <div className="hx-flow-label hx-flow-tone-warn">{t("flowui.warnings.title", { n: warnings.length })}</div>
      <ul className="hx-flow-list">
        {warnings.map((w) => (
          <li key={w.key} className="hx-flow-tone-warn" data-station={w.station}>
            <strong>{w.task ? `${w.station}/${w.task}` : w.station}</strong> · {w.check}
            {w.place ? (
              <>
                {" "}
                <code className="hx-flow-finding-place">{w.place}</code>
              </>
            ) : null}{" "}
            <span className="hx-flow-faint">{w.message}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

/**
 * What the run's sessions proposed, from its record: those waiting for a person on a line each —
 * a rework to a station, or a cancel; who, from where, why — with 接受 (a rework or a cancel,
 * which the module marks accepted); those decided folded, with how.
 */
export function RunProposals({ view, module }: { view: RunView; module: string }) {
  const t = useT();
  const { open, decided } = proposalsOf(view);
  if (!open.length && !decided.length) return null;
  const active = view.record.status === "active";
  return (
    <div className="hx-flow-run-proposals" data-testid="flow-run-proposals" data-open={open.length}>
      {open.map((p) => (
        <ProposalLine key={p.id} p={p} run={view.record.id} module={module} active={active} />
      ))}
      {decided.length ? (
        <details className="hx-flow-details" data-testid="flow-run-proposals-decided">
          <summary className="hx-flow-faint">{t("flowui.proposals.decided", { n: decided.length })}</summary>
          <ul className="hx-flow-list">
            {decided.map((p) => (
              <li key={p.id} data-status={p.status} data-proposal={p.id}>
                {proposalText(t, p)}{" "}
                <span className={`hx-flow-pill hx-flow-tone-${p.status === "accepted" ? "ok" : "muted"}`}>{t("flowui.proposals.status." + p.status)}</span>
                {p.decided_by ? <span className="hx-flow-faint"> {t("flowui.proposals.decidedBy", { by: actorLabel(p.decided_by), at: formatTime(p.decided_at) })}</span> : null}
              </li>
            ))}
          </ul>
        </details>
      ) : null}
    </div>
  );
}

function proposalText(t: (k: string, v?: Record<string, unknown>) => string, p: ProposalRec): string {
  return p.kind === "rework" ? t("flowui.proposals.rework", { station: p.station, to: p.to ?? "?" }) : t("flowui.proposals.cancel", { station: p.station });
}

function ProposalLine({ p, run, module, active }: { p: ProposalRec; run: string; module: string; active: boolean }) {
  const t = useT();
  const nest = useHost();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // 接受: the module does what it proposes (a rework to its station, or the cancel) and marks it
  // accepted; 不采纳: marked dismissed in the record, for every page.
  const decide = async (how: "proposal.accept" | "proposal.dismiss") => {
    setBusy(true);
    setError(null);
    try {
      await nest.call(methodName(module, how), { run, id: p.id });
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="hx-flow-run-proposal" data-testid={`flow-run-proposal-${p.id}`} data-kind={p.kind} data-status={p.status}>
      <div className="hx-flow-actions">
        <span aria-hidden="true">⚑</span>
        <span>
          {proposalText(t, p)} <span className="hx-flow-faint">{t("flowui.proposals.by", { by: actorLabel(p.by), task: p.task, at: formatTime(p.at) })}</span>
        </span>
        <span className="hx-flow-grow" />
        <Button size="sm" data-testid={`flow-run-proposal-accept-${p.id}`} disabled={busy || !active || (p.kind === "rework" && !p.to)} onClick={() => void decide("proposal.accept")}>
          {t("flowui.proposal.accept")}
        </Button>
        <Button variant="ghost" size="sm" data-testid={`flow-run-proposal-dismiss-${p.id}`} disabled={busy} onClick={() => void decide("proposal.dismiss")}>
          {t("flowui.proposal.dismiss")}
        </Button>
      </div>
      {p.reason ? <div className="hx-flow-faint">{p.reason}</div> : null}
      {error ? (
        <div className="hx-flow-error" role="alert">
          {error}
        </div>
      ) : null}
    </div>
  );
}

/** A dry run's hands: take the next piece of work, or everything up to a person. */
export function DryControls({ module, run, status }: { module: string; run: string; status: RunStatus }) {
  const t = useT();
  const nest = useHost();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [last, setLast] = useState<DryProgress | null>(null);
  const go = async (how: "dry_run.step" | "dry_run.run") => {
    setBusy(true);
    setError(null);
    try {
      setLast(await nest.call<DryProgress>(methodName(module, how), { run }));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="hx-flow-form" data-testid="flow-dry-controls">
      <div className="hx-flow-actions">
        <span className="hx-flow-faint">{t("flowui.dry.note")}</span>
        <span className="hx-flow-grow" />
        <Button size="sm" data-testid="flow-dry-step" disabled={busy || status !== "active"} onClick={() => void go("dry_run.step")}>
          {t("flowui.dry.step")}
        </Button>
        <Button variant="primary" size="sm" data-testid="flow-dry-run" disabled={busy || status !== "active"} onClick={() => void go("dry_run.run")}>
          {t("flowui.dry.run")}
        </Button>
      </div>
      {error ? (
        <div className="hx-flow-error" role="alert">
          {error}
        </div>
      ) : null}
      {last ? (
        <div data-testid="flow-dry-last" data-pending={last.pending} data-steps={last.steps.length}>
          <div className="hx-flow-faint">{t("flowui.dry.took", { n: last.steps.length, pending: last.pending })}</div>
          {last.steps.length ? (
            <ul className="hx-flow-list hx-flow-history">
              {last.steps.map((s, i) => (
                <li key={i}>
                  <strong>{s.kind}</strong> {[s.station, s.task, s.gate].filter(Boolean).join(" · ")}
                  {s.result !== undefined && s.result !== null ? <span className="hx-flow-faint"> {typeof s.result === "string" ? s.result : JSON.stringify(s.result)}</span> : null}
                </li>
              ))}
            </ul>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

/* ── every station on a row ───────────────────────────────────────────── */

/** A task's output in one line, for the table; "" when it has none. */
function outputLine(rec: StationRec | undefined): string {
  const task = (rec?.tasks ?? []).find((x) => x.output !== undefined && x.output !== null);
  if (!task) return "";
  const text = typeof task.output === "string" ? task.output : pretty(task.output);
  const line = text.replace(/\s+/g, " ").trim();
  return line.length > 80 ? `${line.slice(0, 79)}…` : line;
}

/** A station's condition results as chips: each with what its gate found. */
function GateResults({ checks }: { checks: CheckRec[] }) {
  const t = useT();
  if (!checks.length) return null;
  return (
    <span className="hx-flow-task-gates">
      {checks.map((c, i) => {
        const tone = c.status === "wait" ? "warn" : checkTone(c.status);
        return (
          <span key={i} className={`hx-flow-chip hx-flow-tone-${tone}`} data-testid="flow-gate-result" data-status={c.status} title={c.detail ?? undefined}>
            {c.label || t("flowui.exit." + c.kind)}
            {` · ${t("flowui.task.check." + c.status)}`}
            <FindingCounts check={c} />
          </span>
        );
      })}
    </span>
  );
}

/** Every station of the run on a row: status, time, tokens, output, gate results. */
export function RunStations({ view, selected, onPick }: { view: RunView; selected: string | null; onPick(station: string): void }) {
  const t = useT();
  const def = defOf(view);
  const now = useNow(runLive({ phase: view.phase, status: view.record.status }));
  if (!def) return null;
  return (
    <table className="hx-flow-table hx-flow-task-stations" data-testid="flow-run-stations">
      <thead>
        <tr>
          <th>{t("flowui.task.station")}</th>
          <th>{t("flowui.task.status")}</th>
          <th>{t("flowui.task.spent")}</th>
          <th>{t("flowui.task.tokens")}</th>
          <th>{t("flowui.task.output")}</th>
        </tr>
      </thead>
      <tbody>
        {def.stations.map((s) => {
          const rec = view.record.stations[s.id];
          const style = stationStyle(rec?.status ?? "pending");
          const tokens = tokensOf(stationUsage(rec));
          return (
            <tr key={s.id} className={selected === s.id ? "on" : ""} data-testid={`flow-run-station-${s.id}`} data-status={rec?.status ?? "pending"} onClick={() => onPick(s.id)}>
              <td>
                <button type="button" className="hx-flow-link" aria-pressed={selected === s.id}>
                  {stationTitle(s)}
                </button>
              </td>
              <td>
                <span className={`hx-flow-pill ${style.className}`}>{t("flowui.status." + (rec?.status ?? "pending"))}</span>
              </td>
              <td>{formatDuration(stationElapsed(rec, now))}</td>
              <td title={byModelLine(stationUsage(rec)) || undefined}>{tokens ? formatTokens(tokens) : ""}</td>
              <td className="hx-flow-task-output">
                {outputLine(rec)}
                <GateResults checks={rec?.checks ?? []} />
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

/* ── where the deliverables go ────────────────────────────────────────── */

/** The run's output directory, to copy, and to open in the files tab where there is one. */
export function OutputDirLine({ view, onOpenFiles }: { view: RunView; onOpenFiles?: (() => boolean) | null }) {
  const t = useT();
  const [copied, setCopied] = useState(false);
  const dir = outputDirOf(view);
  if (!dir) return null;
  const copy = () => {
    const clip = typeof navigator !== "undefined" ? navigator.clipboard : undefined;
    if (!clip) return;
    void clip.writeText(dir).then(() => {
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    });
  };
  return (
    <div className="hx-flow-task-output-dir" data-testid="flow-output-dir" data-path={dir}>
      <span className="hx-flow-faint">{t("flowui.task.outputDir")}</span>
      <code className="hx-flow-id" title={dir}>
        {dir}
      </code>
      <Button variant="ghost" size="sm" data-testid="flow-output-dir-copy" onClick={copy}>
        {copied ? t("flowui.task.copied") : t("flowui.task.copyPath")}
      </Button>
      {onOpenFiles ? (
        <Button variant="ghost" size="sm" data-testid="flow-output-dir-files" onClick={() => onOpenFiles()}>
          {t("flowui.task.openFiles")}
        </Button>
      ) : null}
    </div>
  );
}

/* ── the worktree ─────────────────────────────────────────────────────── */

/** A run's worktree, as its record holds it; null for a run in none. */
export function worktreeOf(view: RunView | null | undefined): WorktreeRec | null {
  const w = (view?.record as { worktree?: WorktreeRec | null } | undefined)?.worktree;
  return w && typeof w.branch === "string" ? w : null;
}

/** What may still be done with a run's worktree: over, its own (not a parent's), not merged or discarded. */
export function worktreeOpen(view: RunView | null | undefined): boolean {
  const w = worktreeOf(view);
  if (!w || !view || view.record.parent) return false;
  if (runLive({ phase: view.phase, status: view.record.status })) return false;
  return !w.outcome || w.outcome.kind === "kept";
}

/**
 * A task run in a worktree: its branch and directory; once it is over, what to do with them —
 * 合回 (merge the branch into the project's current branch), 保留分支 (the default: the directory
 * removed, the branch kept), 丢弃 (both removed, after asking) — and, decided, what was.
 */
export function WorktreeLine({ view, module }: { view: RunView; module: string }) {
  const t = useT();
  const nest = useHost();
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const w = worktreeOf(view);
  const open = worktreeOpen(view);
  const root = view.record.project_root ?? null;
  const repo = useMethod<WorkspaceInfo>(module, "workspace_info", open && root ? { project_root: root } : null);
  if (!w) return null;
  const into = repo.value?.git ? (repo.value.branch ?? null) : null;
  const act = async (how: "merge" | "keep" | "discard") => {
    if (how === "merge") {
      const ok = await nest.dialogs.confirm(t("flowui.worktree.confirmMerge", { branch: w.branch, into: into ?? t("flowui.worktree.current") }), { title: t("flowui.worktree.merge"), confirm: t("flowui.worktree.merge") });
      if (!ok) return;
    } else if (how === "discard") {
      const ok = await nest.dialogs.confirm(t("flowui.worktree.confirmDiscard", { branch: w.branch }), { title: t("flowui.worktree.discard"), confirm: t("flowui.worktree.discard"), danger: true });
      if (!ok) return;
    }
    setBusy(how);
    setError(null);
    try {
      await nest.call(methodName(module, `worktree.${how}`), { run: view.record.id });
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(null);
    }
  };
  const outcome = w.outcome;
  return (
    <div className="hx-flow-task-worktree" data-testid="flow-worktree" data-branch={w.branch} data-outcome={outcome?.kind ?? undefined}>
      <div className="hx-flow-task-output-dir">
        <span className="hx-flow-faint">{t("flowui.worktree.title")}</span>
        <code className="hx-flow-id" data-testid="flow-worktree-branch" title={w.path}>
          {w.branch}
        </code>
        {outcome ? (
          <span className={`hx-flow-pill hx-flow-tone-${outcome.kind === "discarded" ? "warn" : "ok"}`} data-testid="flow-worktree-outcome">
            {t("flowui.worktree.outcome." + outcome.kind, { into: outcome.into ?? "", branch: w.branch })}
          </span>
        ) : null}
      </div>
      {open ? (
        <div className="hx-flow-actions" data-testid="flow-worktree-actions">
          <span className="hx-flow-faint">{t("flowui.worktree.decide")}</span>
          <span className="hx-flow-grow" />
          <Button size="sm" data-testid="flow-worktree-merge" disabled={busy !== null} onClick={() => void act("merge")}>
            {into ? t("flowui.worktree.mergeInto", { into }) : t("flowui.worktree.merge")}
          </Button>
          {outcome?.kind !== "kept" ? (
            <Button variant="primary" size="sm" data-testid="flow-worktree-keep" disabled={busy !== null} onClick={() => void act("keep")}>
              {t("flowui.worktree.keep")}
            </Button>
          ) : null}
          <Button variant="ghost" size="sm" data-testid="flow-worktree-discard" disabled={busy !== null} onClick={() => void act("discard")}>
            {t("flowui.worktree.discard")}
          </Button>
        </div>
      ) : null}
      {error ? (
        <div className="hx-flow-error" role="alert" data-testid="flow-worktree-error">
          {error}
        </div>
      ) : null}
    </div>
  );
}

/* ── sub-agents and tasks ─────────────────────────────────────────────── */

/** The run's sub-agents and tasks (`sessions {run}`): each opens in the middle. */
export function RunSessionsList({ module, run, rev }: { module: string; run: string; rev: number }) {
  const t = useT();
  const nest = useHost();
  const sessions = useMethod<RunSessions>(module, "sessions", { run }, rev);
  const v = sessions.value;
  const main = asRef(v?.main);
  const open = (ref: SessionRef | null) => {
    if (ref) void nest.session.open(ref);
  };
  const agents = v?.agents ?? [];
  const sidechains = (v?.sidechains ?? []).filter((c) => !agents.some((a) => a.agent_session_id === c.session_id));
  const tasks = (v?.tasks ?? []).filter((task) => !(task.kind === "agent" && task.flow && agents.some((a) => a.flow?.station === task.flow?.station && a.flow?.task === task.flow?.task)));
  const own = v?.own ?? [];
  return (
    <section className="hx-flow-section" data-testid="flow-run-sessions">
      <div className="hx-flow-section-head">{t("flowui.sessions.title")}</div>
      {sessions.error ? <div className="hx-flow-error">{sessions.error}</div> : null}
      <ul className="hx-flow-rows">
        {main ? (
          <li>
            <button type="button" className="hx-flow-row" data-testid="flow-open-main" onClick={() => open(main)}>
              <span className="hx-flow-row-title">{t("flowui.sessions.main")}</span>
              <span className="hx-flow-faint">{main.sessionId}</span>
            </button>
          </li>
        ) : v ? (
          <li className="hx-flow-hint">{t("flowui.sessions.noMain")}</li>
        ) : null}
        {agents.map((a) => (
          <li key={a.agent_session_id}>
            <button
              type="button"
              className="hx-flow-row"
              data-testid={`flow-agent-${a.agent_session_id}`}
              data-status={a.status ?? undefined}
              data-station={a.flow?.station}
              onClick={() => open({ instance: a.instance, sessionId: a.agent_session_id })}
            >
              <span className="hx-flow-row-title">
                <span className="hx-flow-badge">{t("flowui.sessions.kind.agent")}</span>
                {a.flow ? `${a.flow.station}/${a.flow.task}` : a.description || a.agent_session_id}
              </span>
              <span className="hx-flow-faint">{[a.agent_type ?? "", a.status ? t("flowui.sessions.status." + (a.status === "failed" ? "failed" : "done")) : t("flowui.sessions.status.running")].filter(Boolean).join(" · ")}</span>
            </button>
          </li>
        ))}
        {tasks.map((task) => {
          // What Agix lists of the main session's own tasks (a shell command, a monitor, a
          // sub-agent still running): they are the main session's, opened there.
          return (
            <li key={task.task_id}>
              <button
                type="button"
                className="hx-flow-row"
                data-testid={`flow-task-of-main-${task.task_id}`}
                data-kind={task.kind}
                data-status={task.status}
                disabled={!main}
                onClick={() => open(main)}
              >
                <span className="hx-flow-row-title">
                  <span className="hx-flow-badge">{t("flowui.sessions.kind." + (["agent", "teammate", "shell", "monitor", "cron", "code"].includes(task.kind) ? task.kind : "other"))}</span>
                  {task.flow ? `${task.flow.station}/${task.flow.task}` : task.detail?.description || task.detail?.command || task.task_id}
                </span>
                <span className="hx-flow-faint">
                  {[task.detail?.agent_type ?? "", task.status, formatDuration(task.started_ms ? (task.ended_ms ?? Date.now()) - task.started_ms : null)].filter(Boolean).join(" · ")}
                </span>
              </button>
            </li>
          );
        })}
        {sidechains.map((c) => (
          <li key={c.session_id}>
            <button type="button" className="hx-flow-row" data-testid={`flow-sidechain-${c.session_id}`} onClick={() => open({ instance: c.instance, sessionId: c.session_id })}>
              <span className="hx-flow-row-title">
                <span className="hx-flow-badge">{t("flowui.sessions.kind.agent")}</span>
                {c.name || c.title || c.session_id}
              </span>
              <span className="hx-flow-faint">{formatTime(c.created_at)}</span>
            </button>
          </li>
        ))}
        {own.map((o) => {
          const ref = asRef(o.session) ?? sessionOf({ session: o.session } as never);
          return (
            <li key={`${o.station}/${o.task}`}>
              <button type="button" className="hx-flow-row" data-testid={`flow-own-session-${o.station}-${o.task}`} onClick={() => open(ref)}>
                <span className="hx-flow-row-title">
                  <span className="hx-flow-badge">{t("flowui.sessions.own")}</span>
                  {`${o.station}/${o.task}`}
                </span>
                <span className="hx-flow-faint">{ref?.sessionId ?? ""}</span>
              </button>
            </li>
          );
        })}
      </ul>
      {v && !main && !agents.length && !tasks.length && !sidechains.length && !own.length ? <p className="hx-flow-hint">{t("flowui.sessions.none")}</p> : null}
    </section>
  );
}

/* ── the processes it started ─────────────────────────────────────────── */

/**
 * Every process the run started — its gates' commands, a plan's runs, `flow.exec` — from its
 * history's `exec` lines: what for, the command, the sandbox asked (profile, network) and what the
 * backend made hold of it, how it ended and how long it took. Never what it printed: the history
 * does not keep it.
 */
export function RunExecs({ history }: { history: History[] | null }) {
  const t = useT();
  const execs = execsOf(history);
  if (!execs.length) return null;
  return (
    <section className="hx-flow-section" data-testid="flow-run-execs" data-count={execs.length}>
      <div className="hx-flow-section-head">{t("flowui.execs.title")}</div>
      <p className="hx-flow-faint">{t("flowui.execs.note")}</p>
      <table className="hx-flow-table hx-flow-execs">
        <thead>
          <tr>
            <th>{t("flowui.execs.what")}</th>
            <th>{t("flowui.execs.command")}</th>
            <th>{t("flowui.execs.sandbox")}</th>
            <th>{t("flowui.execs.ended")}</th>
            <th>{t("flowui.execs.took")}</th>
          </tr>
        </thead>
        <tbody>
          {execs.map((e) => {
            const held = execHeld(e);
            const ended = e.error
              ? { tone: "error", text: e.error }
              : e.timedOut
                ? { tone: "error", text: t("flowui.execs.timedOut") }
                : e.signal !== null
                  ? { tone: "error", text: t("flowui.execs.signal", { signal: e.signal }) }
                  : e.code !== null
                    ? { tone: e.code === 0 ? "ok" : "error", text: t("flowui.execs.exit", { code: e.code }) }
                    : { tone: "muted", text: "" };
            return (
              <tr key={e.seq} data-testid={`flow-exec-${e.seq}`} data-profile={e.profile} data-held={held ?? undefined} data-code={e.code ?? undefined}>
                <td>
                  {e.what}
                  {e.station ? <div className="hx-flow-faint">{e.task ? `${e.station}/${e.task}` : e.station}</div> : null}
                  <div className="hx-flow-faint">{formatTime(e.at)}</div>
                </td>
                <td>
                  <code className="hx-flow-exec-argv" title={e.cwd}>
                    {argvText(e.argv)}
                  </code>
                </td>
                <td>
                  <div>
                    {t("flowui.execs.profile." + (["read", "workspace", "host"].includes(e.profile) ? e.profile : "other"), { profile: e.profile })}
                    {" · "}
                    {t(e.network ? "flowui.execs.network" : "flowui.execs.noNetwork")}
                  </div>
                  {e.writable.length ? <div className="hx-flow-faint">{t("flowui.execs.writable", { list: e.writable.join(", ") })}</div> : null}
                  {e.enforced ? (
                    <div className={`hx-flow-tone-${held === "ok" ? "ok" : "warn"}`} data-testid={`flow-exec-held-${e.seq}`}>
                      {t("flowui.execs.held." + held, { backend: e.enforced.backend })}
                    </div>
                  ) : null}
                  {e.enforced?.unmet.map((u, i) => (
                    <div key={i} className="hx-flow-faint">
                      {u}
                    </div>
                  ))}
                </td>
                <td className={`hx-flow-tone-${ended.tone}`}>{ended.text}</td>
                <td>{formatDuration(e.ms)}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </section>
  );
}

/* ── all of it ────────────────────────────────────────────────────────── */

export interface RunPanelProps {
  module: string;
  run: string;
  /** Given: the output directory line offers to open the files tab; answers whether it could. */
  onOpenFiles?: (() => boolean) | null;
  /** Given: a child run has a button that opens it. */
  onOpenRun?: ((run: string, flow: string) => void) | null;
}

/**
 * What a person looks at only when digging in, folded under the run's status, graph and warnings:
 * routing, sub-runs and the model split, the output directory, the worktree, the sessions, the
 * bundle's commands and the processes the run started.
 */
export function RunDetails({
  view,
  module,
  history,
  workspace = false,
  onOpenFiles,
  onOpenRun,
}: {
  view: RunView;
  module: string;
  history: History[] | null;
  /** Also the output directory and the worktree (a task's page; the flow space has them elsewhere). */
  workspace?: boolean;
  onOpenFiles?: (() => boolean) | null;
  onOpenRun?: ((run: string, flow: string) => void) | null;
}) {
  const t = useT();
  const run = view.record.id;
  return (
    <details className="hx-flow-run-details" data-testid="flow-run-details">
      <summary>{t("flowui.run.details")}</summary>
      <RunNotes view={view} module={module} onOpenRun={onOpenRun} />
      {workspace ? (
        <>
          <OutputDirLine view={view} onOpenFiles={onOpenFiles} />
          <WorktreeLine view={view} module={module} />
        </>
      ) : null}
      {isDryRun(run) ? null : <RunSessionsList module={module} run={run} rev={view.record.rev} />}
      <RunCommands view={view} module={module} />
      <RunExecs history={history} />
    </details>
  );
}

/**
 * The run in full: head, graph with the current station highlighted, the picked station's panel
 * (confirm, release, rework… where the station allows), every station on a row, the output
 * directory, the sub-agents and tasks. The station at work is picked until a person picks one.
 */
export function RunPanel({ module, run, onOpenFiles, onOpenRun }: RunPanelProps) {
  const t = useT();
  const view = useRunView(module, run);
  const history = useRunHistory(module, run, view?.record.rev);
  const [picked, setPicked] = useState<{ station: string | null; byHand: boolean }>({ station: null, byHand: false });
  const current = currentStation(view);
  useEffect(() => {
    if (!picked.byHand && current && current !== picked.station) setPicked({ station: current, byHand: false });
  }, [current]);
  if (!view) return <p className="hx-flow-hint">{t("flowui.loading")}</p>;
  const def = defOf(view);
  const station = picked.station && def?.stations.some((s) => s.id === picked.station) ? picked.station : null;
  const pick = (s: string) => setPicked({ station: station === s ? null : s, byHand: true });
  return (
    <section className="hx-flow-section hx-flow-run-panel" data-testid="flow-run-panel" data-run={view.record.id} data-station={station ?? undefined}>
      <RunHead view={view} module={module} />
      {isDryRun(run) ? <DryControls module={module} run={run} status={view.record.status} /> : null}
      {def ? <FlowGraph def={def} view={view} selected={station} onSelect={pick} history={history} /> : null}
      {def && station ? <StationPanel key={`${run}/${station}`} station={station} def={def} view={view} module={module} initialTab="run" /> : null}
      <RunStations view={view} selected={station} onPick={pick} />
      <RunDetails view={view} module={module} history={history} workspace onOpenFiles={onOpenFiles} onOpenRun={onOpenRun} />
    </section>
  );
}

/** The commands of the run's bundle, run with the run's pinned ones (`command {run}`). */
export function RunCommands({ view, module }: { view: RunView; module: string }) {
  const bundle = runBundle(view);
  if (!bundle || isDryRun(view.record.id)) return null;
  return <BundleCommands module={module} bundle={bundle} run={view.record.id} project={view.record.project_root ?? null} />;
}
