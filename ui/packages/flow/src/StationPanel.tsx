/**
 * One station's details, in two tabs.
 *
 * Definition: what the station is — its work, skill (with the body), scene, the output contract,
 * exit conditions (a gate with its title), rework targets, its rules and its permissions in the
 * order they are judged (xops-04), a `confirm` exit's voting rules and an exit's `when`, and the
 * protocol layer when the module gives it. Run: what happened to it in this run — status and
 * rounds, why its round started over (a rework), where its children forked, what it still lacks
 * (a gate's verdict in full: `checks.tsx`), the exits its `when` left out, how each `confirm`
 * exit's votes stand and who may not cast them, an outside approval asked for, its tasks
 * (claimant, who handed in and how, `task_exit` checks, output, error, a link to the session),
 * condition results, confirmations, the forced record, its history — and the hands to act:
 * confirm, reject, force, rework, release, retry, run the gates that did not pass again,
 * 推进这一站 (`goto`: the module decides what that is, says first what it would do — a `dry` call
 * when the form opens — and then what it did), and after a vote the
 * votes and voters the module answered,
 * and for an external task, claim and hand in its output. A button that does not apply to the
 * station's status is disabled. A dry run's session task also shows the message its session would
 * have been sent (`preview`).
 */

import { useEffect, useState, type ReactNode } from "react";
import { useHost, useT } from "@harnix/react";

import { CheckList } from "./checks";
import { errorText } from "./hooks";
import {
  actorLabel,
  barredVoters,
  byModelLine,
  checkTone,
  confirmExits,
  confirmRules,
  digestLines,
  externalLink,
  isPersonConfirm,
  votesFor,
  whenSource,
  formatDuration,
  formatTime,
  formatTokens,
  gateTitle,
  leaseUntil,
  methodName,
  permissionsOf,
  pretty,
  projectDir,
  rulesOf,
  stationActions,
  stationElapsed,
  stationStyle,
  stationUsage,
  stationTitle,
  sessionOf,
  taskTone,
  tokensOf,
  workLabel,
} from "./model";
import { PermissionList, RuleChips } from "./parts";
import type { ConfirmAnswer, ConfirmRec, DefInfo, GotoAnswer, Executor, ExitCond, FlowDef, FlowMethod, Granted, History, RunView, Station, StationRec, TaskRec, TaskSpec } from "./types";

export interface StationPanelProps {
  station: string;
  /** The definition: the run's pinned one when a run is shown. */
  def: FlowDef;
  view?: RunView | null;
  /** From `def {name}`: the parts' texts, each station's permissions and, when given, the protocol layer. */
  info?: DefInfo | null;
  /** The extension id the application registered the flow extension under. */
  module?: string;
  initialTab?: "definition" | "run";
}

type Form = { kind: "reject" | "force" | "rework" | "goto" } | null;

export function StationPanel({ station, def, view, info, module = "flow", initialTab }: StationPanelProps) {
  const t = useT();
  const [tab, setTab] = useState<"definition" | "run">(initialTab ?? (view ? "run" : "definition"));
  const s = def.stations.find((x) => x.id === station);
  if (!s) {
    return (
      <div className="hx-flow-panel" data-testid="flow-station-panel">
        <p className="hx-flow-hint">{t("flowui.panel.noStation", { station })}</p>
      </div>
    );
  }
  const rec = view?.record.stations[station];
  const style = stationStyle(view ? (rec?.status ?? "pending") : undefined);
  return (
    <div className="hx-flow-panel" data-testid="flow-station-panel" data-station={station}>
      <div className="hx-flow-panel-head">
        <div className="hx-flow-panel-title">{stationTitle(s)}</div>
        <code className="hx-flow-id">{s.id}</code>
        {view ? (
          <span className={`hx-flow-pill ${style.className}`} data-testid="flow-station-status" data-status={rec?.status ?? "pending"}>
            {t("flowui.status." + (rec?.status ?? "pending"))}
          </span>
        ) : null}
      </div>
      <div className="seg hx-flow-seg" role="tablist">
        <button type="button" role="tab" aria-selected={tab === "definition"} className={tab === "definition" ? "on" : ""} data-testid="flow-tab-definition" onClick={() => setTab("definition")}>
          {t("flowui.panel.definition")}
        </button>
        <button type="button" role="tab" aria-selected={tab === "run"} className={tab === "run" ? "on" : ""} data-testid="flow-tab-run" disabled={!view} onClick={() => setTab("run")}>
          {t("flowui.panel.run")}
        </button>
      </div>
      {tab === "run" && view ? <RunTab station={s} view={view} module={module} /> : <DefinitionTab station={s} def={def} info={info ?? null} view={view ?? null} />}
    </div>
  );
}

/* ── definition ──────────────────────────────────────────────────────── */

function Field({ label, children, testid }: { label: string; children: ReactNode; testid?: string }) {
  return (
    <div className="hx-flow-field" data-testid={testid}>
      <div className="hx-flow-label">{label}</div>
      <div className="hx-flow-value">{children}</div>
    </div>
  );
}

function Code({ value, testid }: { value: unknown; testid?: string }) {
  return (
    <pre className="hx-flow-code" data-testid={testid}>
      {pretty(value)}
    </pre>
  );
}

export function executorText(e: Executor): string {
  switch (e.kind) {
    case "session": {
      if (!e.scene && (e.session ?? "main") === "main") {
        return "session · main session";
      }
      const alloc = e.session ?? "new";
      const where = [
        e.instance ? `instance ${e.instance}` : "",
        e.template ? `template ${e.template}` : "",
        e.space ? `space ${e.space}` : "",
        e.model ? `model ${e.provider ? `${e.provider}/` : ""}${e.model}` : e.provider ? `provider ${e.provider}` : "",
      ].filter(Boolean);
      return [`session · scene ${e.scene}`, ...where, typeof alloc === "string" ? alloc : `key ${alloc.key}`].join(" · ");
    }
    case "agent":
      return ["agent · sub-agent of the main session", e.agent_type ? `type ${e.agent_type}` : "", e.model ? `model ${e.model}` : ""].filter(Boolean).join(" · ");
    case "program":
      return `program · step ${e.step}`;
    case "external":
      return `external${e.who ? ` · ${e.who}` : ""}`;
    case "subflow":
      return `subflow · ${e.flow}`;
    default:
      return pretty(e);
  }
}

/** What a station works under: as the module listed it (`def {name}`), else read off the run's pinned policies. */
export function stationPermissions(def: FlowDef, s: Station, info: DefInfo | null, view: RunView | null): Granted[] {
  const listed = info?.stations?.[s.id]?.permissions;
  if (listed) return listed;
  return permissionsOf(def, s, view?.record.parts?.policies ?? null);
}

function DefinitionTab({ station: s, def, info, view }: { station: Station; def: FlowDef; info: DefInfo | null; view: RunView | null }) {
  const t = useT();
  const index = def.stations.findIndex((x) => x.id === s.id);
  const needs = Array.isArray(s.needs) ? s.needs : index > 0 ? [def.stations[index - 1]!.id] : [];
  const specs: TaskSpec[] = s.tasks?.length ? s.tasks : s.executor ? [{ id: s.id, executor: s.executor, skill: s.skill ?? null }] : [];
  const skills = [...new Set(specs.map((x) => x.skill).filter((x): x is string => !!x))];
  const protocol = info?.protocol?.[s.id];
  // One confirmation by the user passes: the run's view says so, else the definition's answer.
  const oneApprover = !!(view?.one_approver ?? info?.one_approver);
  return (
    <div className="hx-flow-tab" data-testid="flow-definition">
      {s.description ? <p className="hx-flow-desc">{s.description}</p> : null}
      <Field label={t("flowui.def.needs")}>{needs.length ? needs.join(", ") : t("flowui.def.root")}</Field>
      {s.when?.length ? (
        <Field label={t("flowui.def.when")}>
          <Code value={s.when} />
        </Field>
      ) : null}
      <Field label={t("flowui.def.work")}>
        {specs.length === 0 ? (
          t("flowui.graph.gate")
        ) : (
          <ul className="hx-flow-list">
            {s.foreach ? (
              <li>
                {t("flowui.def.foreach")} <code>{typeof s.foreach === "string" ? s.foreach : `script: ${s.foreach.script}`}</code>
                {s.max_parallel ? ` · ${t("flowui.def.maxParallel", { n: s.max_parallel })}` : ""}
              </li>
            ) : null}
            {specs.map((x) => (
              <li key={x.id}>
                {s.tasks?.length ? <code>{x.id}</code> : null} {executorText(x.executor)}
                {x.skill ? ` · skill ${x.skill}` : ""}
              </li>
            ))}
            <li className="hx-flow-faint">{workLabel(s)}</li>
          </ul>
        )}
      </Field>
      {s.retry ? <Field label={t("flowui.def.retry")}>{t("flowui.def.retryMax", { n: s.retry.max })}</Field> : null}
      {skills.map((name) => (
        <Field key={name} label={t("flowui.def.skill", { name })} testid={`flow-skill-${name}`}>
          {typeof info?.parts?.skills?.[name] === "string" ? <pre className="hx-flow-code hx-flow-prose">{info.parts.skills[name]}</pre> : <span className="hx-flow-faint">{t("flowui.def.noBody")}</span>}
        </Field>
      ))}
      {protocol ? (
        <Field label={t("flowui.def.protocol")} testid="flow-protocol">
          <pre className="hx-flow-code hx-flow-prose">{protocol}</pre>
        </Field>
      ) : null}
      <Field label={t("flowui.def.output")}>{s.output ? <Code value={s.output} testid="flow-output-contract" /> : <span className="hx-flow-faint">{t("flowui.def.none")}</span>}</Field>
      <Field label={t("flowui.def.exit")}>
        <ul className="hx-flow-list" data-testid="flow-exit">
          {(s.exit ?? []).map((c, i) => (
            <li key={i} data-kind={c.kind}>
              <strong>{t("flowui.exit." + c.kind)}</strong>
              {c.label ? ` · ${c.label}` : ""}
              {c.kind === "gate" ? (
                <>
                  {" "}
                  <code>{c.gate}</code> <span className="hx-flow-faint">{gateTitle(c.gate, info, view)}</span>
                </>
              ) : c.kind === "confirm" && c.who ? (
                ` · ${c.who}`
              ) : null}
              {c.kind === "confirm" ? (
                <div className="hx-flow-faint hx-flow-rules" data-testid={`flow-confirm-rules-${i}`}>
                  {/* Lines, not a list: the exits are the list's items. */}
                  {confirmRules(c, oneApprover).map((r) => (
                    <div key={r.key} data-rule={r.key}>
                      {t("flowui.confirm.rule." + r.key, r.vars)}
                    </div>
                  ))}
                </div>
              ) : null}
              {c.when ? (
                <div className="hx-flow-faint" data-testid={`flow-exit-when-${i}`}>
                  {t("flowui.def.exitWhen", { source: whenSource(c.when) })}
                </div>
              ) : null}
            </li>
          ))}
        </ul>
      </Field>
      {s.rework_to?.length || s.on_unmet ? (
        <Field label={t("flowui.def.rework")}>
          {s.rework_to?.length ? <div>{t("flowui.def.reworkTo", { list: s.rework_to.join(", ") })}</div> : null}
          {s.on_unmet ? <div>{t("flowui.def.onUnmet", { to: s.on_unmet.rework_to, max: s.on_unmet.max ?? "—" })}</div> : null}
        </Field>
      ) : null}
      {s.hold ? <Field label={t("flowui.def.hold")}>{t("flowui.def.holdYes")}</Field> : null}
      <Field label={t("flowui.def.rules")} testid="flow-station-rules">
        <RuleChips rules={info?.stations?.[s.id]?.rules ?? rulesOf(def, s)} info={info} />
      </Field>
      <Field label={t("flowui.def.permissions")}>
        <PermissionList permissions={stationPermissions(def, s, info, view)} testid="flow-station-permissions" />
      </Field>
    </div>
  );
}

/* ── run ─────────────────────────────────────────────────────────────── */

function RunTab({ station: s, view, module }: { station: Station; view: RunView; module: string }) {
  const t = useT();
  const nest = useHost();
  const run = view.record;
  const rec = run.stations[s.id];
  const unmet = view.unmet?.[s.id] ?? [];
  const actions = stationActions(run.status, s, rec, { governed: run.governed, unmet });
  const confirms = confirmExits(s);
  // Every `confirm` exit decided outside (`via: mcp`): nobody here confirms, so no such hands.
  const outsideOnly = confirms.length > 0 && !confirms.some((c) => isPersonConfirm(c.exit));
  const entered = rec?.status === "working" || rec?.status === "unmet" || rec?.status === "held";
  const [form, setForm] = useState<Form>(null);
  const [reason, setReason] = useState("");
  const [target, setTarget] = useState<string>("");
  const [tasks, setTasks] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // What the module answered the last vote (its votes and this round's voters) or 推进这一站 (what it did, in its words).
  const [voted, setVoted] = useState<ConfirmAnswer | null>(null);
  const [went, setWent] = useState<GotoAnswer | null>(null);
  // What `goto` would do at this station, asked when its form opens.
  const [preview, setPreview] = useState<GotoAnswer | null>(null);
  const [history, setHistory] = useState<History[] | null>(null);
  // External tasks this panel claimed and has not handed in: their tokens, by task id.
  const [held, setHeld] = useState<Record<string, Claim>>({});
  const hold = (task: string, claim: Claim | null) =>
    setHeld((h) => {
      const next = { ...h };
      if (claim) next[task] = claim;
      else delete next[task];
      return next;
    });
  // External tasks whose hand-in is under way here: claimed, or being claimed. The push that marks
  // a task claimed can come before the claim's answer (always over split streams), and a form
  // dropped for that moment would be drawn again empty, the refusal it was about to show lost.
  const [handing, setHanding] = useState<Record<string, true>>({});
  const handingIn = (task: string, on: boolean) =>
    setHanding((h) => {
      const next = { ...h };
      if (on) next[task] = true;
      else delete next[task];
      return next;
    });

  // The station's history, read again whenever the run changes.
  useEffect(() => {
    let live = true;
    nest
      .call<History[] | { history?: History[] }>(methodName(module, "history"), { run: run.id })
      .then((h) => live && setHistory(Array.isArray(h) ? h : (h?.history ?? [])))
      .catch(() => live && setHistory(null));
    return () => {
      live = false;
    };
  }, [nest, module, run.id, run.rev]);

  const act = async (name: FlowMethod, params: Record<string, unknown>) => {
    setBusy(true);
    setError(null);
    try {
      const answer = await nest.call<unknown>(methodName(module, name), { run: run.id, ...params });
      if (name === "confirm") setVoted((answer as ConfirmAnswer | null) ?? null);
      if (name === "goto") setWent((answer as GotoAnswer | null) ?? null);
      setForm(null);
      setReason("");
      setTasks([]);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const open = (kind: "reject" | "force" | "rework" | "goto") => {
    setError(null);
    setReason("");
    setTasks([]);
    setPreview(null);
    if (kind === "rework") setTarget(actions.rework[0] ?? "");
    const opening = form?.kind !== kind;
    setForm(opening ? { kind } : null);
    // What moving it on would do, asked before anything is done: the form says it.
    if (opening && kind === "goto") {
      nest
        .call<GotoAnswer>(methodName(module, "goto"), { run: run.id, station: s.id, dry: true })
        .then((a) => setPreview(a ?? null))
        .catch((e) => setError(errorText(e)));
    }
  };

  const submit = () => {
    if (!form) return;
    if (form.kind === "reject") void act("confirm", { station: s.id, pass: false, reason: reason.trim() || undefined });
    if (form.kind === "force") void act("force", { station: s.id, reason: reason.trim() });
    if (form.kind === "rework") void act("rework", { to: target, tasks: tasks.length ? tasks : undefined, reason: reason.trim() });
    if (form.kind === "goto") void act("goto", { station: s.id, reason: reason.trim() || undefined });
  };
  const needsReason = form?.kind === "force" || form?.kind === "rework";
  const targetTasks = form?.kind === "rework" && target ? (run.stations[target]?.tasks ?? []) : [];

  return (
    <div className="hx-flow-tab" data-testid="flow-run">
      <div className="hx-flow-actions" data-testid="flow-actions">
        {outsideOnly ? null : (
          <>
            <button type="button" className="btn sm primary" data-testid="flow-confirm" disabled={busy || !actions.confirm} onClick={() => void act("confirm", { station: s.id, pass: true })}>
              {t("flowui.act.confirm")}
            </button>
            <button type="button" className="btn sm outline" data-testid="flow-reject" disabled={busy || !actions.confirm} onClick={() => open("reject")}>
              {t("flowui.act.reject")}
            </button>
          </>
        )}
        <button type="button" className="btn sm outline" data-testid="flow-force" disabled={busy || !actions.force} title={run.governed ? t("flowui.act.governed") : undefined} onClick={() => open("force")}>
          {t("flowui.act.force")}
        </button>
        <button type="button" className="btn sm outline" data-testid="flow-rework" disabled={busy || !actions.rework.length} onClick={() => open("rework")}>
          {t("flowui.act.rework")}
        </button>
        <button type="button" className="btn sm outline" data-testid="flow-release" disabled={busy || !actions.release} onClick={() => void act("release", { station: s.id })}>
          {t("flowui.act.release")}
        </button>
        {actions.rerunGates ? (
          <button type="button" className="btn sm outline" data-testid="flow-rerun-gates" disabled={busy} title={t("flowui.act.rerunGatesHint")} onClick={() => void act("retry", { station: s.id })}>
            {t("flowui.act.rerunGates")}
          </button>
        ) : null}
        {actions.goto ? (
          <button type="button" className="btn sm ghost" data-testid="flow-goto" disabled={busy} title={t("flowui.act.gotoHint")} onClick={() => open("goto")}>
            {t("flowui.act.goto")}
          </button>
        ) : null}
      </div>
      {went ? (
        <div className={`hx-flow-faint${went.did === "nothing" ? "" : " hx-flow-tone-ok"}`} data-testid="flow-goto-said" data-did={went.did}>
          {went.text}
        </div>
      ) : null}
      {voted ? <VoteAnswer answer={voted} station={s} oneApprover={!!view.one_approver} /> : null}
      {outsideOnly && entered ? (
        <div className="hx-flow-faint" data-testid="flow-outside-only">
          {t("flowui.approval.outsideOnly")}
        </div>
      ) : null}
      {run.governed && entered ? (
        <div className="hx-flow-faint" data-testid="flow-governed">
          {t("flowui.act.governed")}
        </div>
      ) : null}
      {form ? (
        <div className="hx-flow-form" data-testid="flow-action-form" data-kind={form.kind}>
          {form.kind === "goto" ? (
            <div className="hx-flow-faint" data-testid="flow-goto-preview" data-did={preview?.did ?? ""}>
              {preview ? preview.text : t("flowui.act.gotoAsking")}
            </div>
          ) : null}
          {form.kind === "rework" ? (
            <>
              <label className="hx-flow-label" htmlFor="hx-flow-rework-target">
                {t("flowui.act.reworkTo")}
              </label>
              <select id="hx-flow-rework-target" data-testid="flow-rework-target" value={target} onChange={(e) => {
                  setTarget(e.target.value);
                  setTasks([]);
                }}>
                {actions.rework.map((id) => (
                  <option key={id} value={id}>
                    {id}
                  </option>
                ))}
              </select>
              {targetTasks.length > 1 ? (
                <fieldset className="hx-flow-tasks-pick" data-testid="flow-rework-tasks">
                  <legend className="hx-flow-label">{t("flowui.act.reworkTasks")}</legend>
                  {targetTasks.map((task) => (
                    <label key={task.id} className="hx-flow-check">
                      <input
                        type="checkbox"
                        data-testid={`flow-rework-task-${task.id}`}
                        checked={tasks.includes(task.id)}
                        onChange={(e) => setTasks(e.target.checked ? [...tasks, task.id] : tasks.filter((x) => x !== task.id))}
                      />
                      {task.id}
                    </label>
                  ))}
                </fieldset>
              ) : null}
            </>
          ) : null}
          <textarea
            className="hx-flow-input"
            data-testid="flow-reason"
            rows={2}
            value={reason}
            placeholder={t(needsReason ? "flowui.act.reasonRequired" : "flowui.act.reasonOptional")}
            onChange={(e) => setReason(e.target.value)}
          />
          <div className="hx-flow-actions">
            <button type="button" className="btn sm primary" data-testid="flow-action-submit" disabled={busy || (needsReason && !reason.trim()) || (form.kind === "rework" && !target) || (form.kind === "goto" && preview?.did === "nothing")} onClick={submit}>
              {t("flowui.act.submit." + form.kind)}
            </button>
            <button type="button" className="btn sm ghost" onClick={() => setForm(null)}>
              {t("flowui.act.cancel")}
            </button>
          </div>
        </div>
      ) : null}
      {error ? (
        <div className="hx-flow-error" data-testid="flow-error" role="alert">
          {error}
        </div>
      ) : null}

      {!rec ? (
        <p className="hx-flow-hint">{t("flowui.run.notEntered")}</p>
      ) : (
        <>
          <Field label={t("flowui.run.round")}>
            {t("flowui.run.roundOf", { round: rec.round, total: rec.rounds_total ?? rec.round })}
            {rec.auto_reworks ? ` · ${t("flowui.run.autoReworks", { n: rec.auto_reworks })}` : ""}
          </Field>
          {rec.entered_at || rec.left_at ? (
            <Field label={t("flowui.run.times")}>
              {formatTime(rec.entered_at)}
              {rec.left_at ? ` → ${formatTime(rec.left_at)}` : ""}
              <span className="hx-flow-faint" data-testid="flow-station-spent" data-tokens={tokensOf(stationUsage(rec))} title={byModelLine(stationUsage(rec)) || undefined}>
                {[` · ${formatDuration(stationElapsed(rec, Date.now()))}`, tokensOf(stationUsage(rec)) ? t("flowui.tokens", { n: formatTokens(tokensOf(stationUsage(rec))) }) : ""].filter(Boolean).join(" · ")}
              </span>
            </Field>
          ) : null}
          {digestLines(rec.skill_digest).length ? (
            <Field label={t("flowui.run.skillDigest")}>
              {digestLines(rec.skill_digest).map((line) => (
                <div key={line}>
                  <code className="hx-flow-id">{line}</code>
                </div>
              ))}
            </Field>
          ) : null}
          {rec.reworked ? <Reworked rec={rec} /> : null}
          {rec.fork ? <Forked rec={rec} /> : null}
          {unmet.length && rec.status !== "passed" && rec.status !== "skipped" ? (
            <Field label={t("flowui.run.unmet")} testid="flow-unmet">
              <div className="hx-flow-faint" data-testid="flow-unmet-hint">
                {t(unmet.some((u) => u.status === "error") ? "flowui.run.unmetNoVerdict" : "flowui.run.unmetHint")}
                {unmet.some((u) => u.kind === "gate") ? ` ${t("flowui.run.gateLog", { run: run.id, station: s.id, dir: projectDir(nest) })}` : ""}
              </div>
              <CheckList checks={unmet} />
            </Field>
          ) : null}
          <NotRequired rec={rec} />
          {confirms.length ? <Votes station={s} rec={rec} view={view} /> : null}
          {rec.forced ? (
            <Field label={t("flowui.run.forced")} testid="flow-forced">
              {t("flowui.run.forcedBy", { by: actorLabel(rec.forced.by), at: formatTime(rec.forced.at) })}
              <div>{rec.forced.reason}</div>
              {rec.forced.unmet?.length ? <div className="hx-flow-faint">{rec.forced.unmet.map((u) => u.kind).join(", ")}</div> : null}
            </Field>
          ) : null}
          <Field label={t("flowui.run.tasks", { n: (rec.tasks ?? []).length })}>
            {!rec.tasks?.length ? (
              <span className="hx-flow-faint">{t("flowui.run.noTasks")}</span>
            ) : (
              <ul className="hx-flow-tasks">
                {rec.tasks.map((t0) => {
                  // A dry run's view carries what each session task would have been sent.
                  const task: TaskRec = t0;
                  const session = sessionOf(task);
                  return (
                    <li key={task.id} className="hx-flow-task" data-testid={`flow-task-${task.id}`} data-status={task.status}>
                      <div className="hx-flow-task-head">
                        <code>{task.id}</code>
                        <span className={`hx-flow-pill hx-flow-tone-${taskTone(task.status)}`}>{t("flowui.task." + task.status)}</span>
                        {task.attempt > 1 ? <span className="hx-flow-faint">{t("flowui.run.attempt", { n: task.attempt })}</span> : null}
                        <TaskSpent task={task} />
                        <span className="hx-flow-grow" />
                        {session ? (
                          <button type="button" className="btn sm ghost" data-testid={`flow-open-session-${task.id}`} onClick={() => void nest.session.open(session, { switchSpace: true })}>
                            {t("flowui.run.openSession")}
                          </button>
                        ) : null}
                        {actions.retry.includes(task.id) ? (
                          <button type="button" className="btn sm outline" data-testid={`flow-retry-${task.id}`} disabled={busy} onClick={() => void act("retry", { station: s.id, task: task.id })}>
                            {t("flowui.act.retry")}
                          </button>
                        ) : null}
                      </div>
                      {task.asking ? (
                        <div className="hx-flow-asking hx-flow-tone-warn" data-testid={`flow-asking-${task.id}`} data-tool={task.asking.tool}>
                          {t("flowui.run.asking", { tool: task.asking.tool, since: formatTime(task.asking.since) })}
                          {task.asking.reason ? <div className="hx-flow-faint">{task.asking.reason}</div> : null}
                        </div>
                      ) : null}
                      {task.item !== undefined && task.item !== null ? <div className="hx-flow-faint">{t("flowui.run.item")}: {clipped(task.item)}</div> : null}
                      {task.lease ? (
                        <div className="hx-flow-faint" data-testid={`flow-lease-${task.id}`}>
                          {leaseUntil(task.lease.until) === null
                            ? t("flowui.run.leaseChild", { by: actorLabel(task.lease.by) })
                            : t("flowui.run.lease", { by: actorLabel(task.lease.by), until: formatTime(task.lease.until) })}
                        </div>
                      ) : null}
                      {task.child ? <div className="hx-flow-faint">{t("flowui.run.child", { run: task.child })}</div> : null}
                      {task.delivery ? <DeliveryLine task={task} /> : null}
                      {task.task_exit ? (
                        <div className="hx-flow-task-exit" data-testid={`flow-task-exit-${task.id}`} data-status={task.task_exit.status} data-seq={task.task_exit.seq}>
                          <span className="hx-flow-label">{t("flowui.run.taskExit", { seq: task.task_exit.seq })}</span>{" "}
                          <span className={`hx-flow-pill hx-flow-tone-${checkTone(task.task_exit.status)}`}>{t("flowui.task.check." + task.task_exit.status)}</span>{" "}
                          <span className="hx-flow-faint">{t("flowui.run.handedIn", { by: actorLabel(task.task_exit.by), at: formatTime(task.task_exit.at) })}</span>
                          {task.task_exit.checks?.length ? <CheckList checks={task.task_exit.checks} /> : null}
                        </div>
                      ) : null}
                      {task.error ? <div className="hx-flow-error">{task.error}</div> : null}
                      {task.preview ? (
                        <details className="hx-flow-details" data-testid={`flow-preview-${task.id}`}>
                          <summary>
                            {t("flowui.run.preview")}
                            <span className="hx-flow-faint">
                              {" "}
                              {[task.preview.scene, task.preview.delivery].filter(Boolean).join(" · ")}
                            </span>
                          </summary>
                          <pre className="hx-flow-code hx-flow-prose" data-testid={`flow-preview-message-${task.id}`}>
                            {task.preview.message}
                          </pre>
                        </details>
                      ) : null}
                      {/* A held station's tasks are ready but cannot be claimed until it is let in. */}
                      {executorOf(s, task.id)?.kind === "external" && rec.status !== "held" && (task.status === "ready" || (task.status === "claimed" && (held[task.id] || handing[task.id]))) ? (
                        <HandIn
                          module={module}
                          run={run.id}
                          station={s.id}
                          task={task.id}
                          held={held[task.id] ?? null}
                          onHeld={(c) => hold(task.id, c)}
                          onHanding={(on) => handingIn(task.id, on)}
                        />
                      ) : null}
                      {task.output !== undefined && task.output !== null ? (
                        <details className="hx-flow-details">
                          <summary>{t("flowui.run.output")}</summary>
                          <Code value={task.output} />
                        </details>
                      ) : null}
                    </li>
                  );
                })}
              </ul>
            )}
          </Field>
          {rec.checks?.length ? (
            <Field label={t("flowui.run.checks")} testid="flow-checks">
              <CheckList checks={rec.checks} />
            </Field>
          ) : null}
          {rec.confirms?.length ? (
            <Field label={t("flowui.run.confirms")} testid="flow-confirms">
              <ul className="hx-flow-list">
                {rec.confirms.map((c, i) => (
                  <ConfirmLine key={i} c={c} station={s} rec={rec} />
                ))}
              </ul>
            </Field>
          ) : null}
        </>
      )}
      {history ? (
        <Field label={t("flowui.run.history")} testid="flow-station-history">
          <ul className="hx-flow-list hx-flow-history">
            {history
              .filter((h) => h.station === s.id)
              .map((h) => (
                <li key={h.seq}>
                  <span className="hx-flow-faint">{formatTime(h.at)}</span> <strong>{h.op}</strong>
                  {h.task ? ` · ${h.task}` : ""} · {actorLabel(h.by)}
                  {h.detail !== undefined && h.detail !== null ? <span className="hx-flow-faint"> {clipped(h.detail)}</span> : null}
                </li>
              ))}
          </ul>
        </Field>
      ) : null}
    </div>
  );
}

/** How long a task's attempt took (still takes) and its tokens. */
function TaskSpent({ task }: { task: TaskRec }) {
  const t = useT();
  const from = typeof task.started_at === "number" ? task.started_at : null;
  const took = from === null ? null : (typeof task.ended_at === "number" ? task.ended_at : Date.now()) - from;
  const tokens = tokensOf(task.usage);
  if (took === null && !tokens) return null;
  return (
    <span className="hx-flow-faint" data-testid={`flow-task-spent-${task.id}`} data-tokens={tokens} title={byModelLine(task.usage) || undefined}>
      {[formatDuration(took), tokens ? t("flowui.tokens", { n: formatTokens(tokens) }) : ""].filter(Boolean).join(" · ")}
    </span>
  );
}

/** The executor a station's task runs under: its own in `tasks`, else the station's. */
function executorOf(s: Station, task: string): Executor | null {
  return s.tasks?.find((x) => x.id === task)?.executor ?? s.executor ?? null;
}

/** A claim this panel holds: the token `submit` needs, and when it lapses. */
interface Claim {
  token: string;
  until: number;
}

/**
 * An external task done by the person here: claim it, hand in its output. The claim is kept while
 * the hand-in is refused — the error is shown, and it can be handed in again with the same token
 * until the claim lapses (it then goes back to ready by itself), or given up now (recorded as a
 * failed attempt, which can be retried).
 */
function HandIn({
  module,
  run,
  station,
  task,
  held,
  onHeld,
  onHanding,
}: {
  module: string;
  run: string;
  station: string;
  task: string;
  held: Claim | null;
  onHeld(claim: Claim | null): void;
  /** The hand-in is under way (true) or over (false): the panel keeps this form while it is. */
  onHanding(on: boolean): void;
}) {
  const t = useT();
  const nest = useHost();
  const [open, setOpen] = useState(held !== null);
  const [output, setOutput] = useState("{}");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const live = held && (leaseUntil(held.until) ?? Infinity) > Date.now() ? held : null;
  const submit = async () => {
    let parsed: unknown;
    try {
      parsed = JSON.parse(output);
    } catch (e) {
      setError(t("flowui.start.badJson", { error: errorText(e) }));
      return;
    }
    setBusy(true);
    setError(null);
    onHanding(true);
    let claim = live;
    try {
      if (!claim) {
        claim = await nest.call<Claim>(methodName(module, "claim"), { run, station, task });
        onHeld(claim);
      }
      await nest.call(methodName(module, "submit"), { run, station, task, token: claim.token, output: parsed });
      onHeld(null);
      setOpen(false);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
      onHanding(false);
    }
  };
  const giveUp = async () => {
    if (!live) return onHeld(null);
    setBusy(true);
    setError(null);
    try {
      await nest.call(methodName(module, "fail"), { run, station, task, token: live.token, error: t("flowui.act.handInGivenUp") });
      onHeld(null);
      setOpen(false);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  if (!open) {
    return (
      <div className="hx-flow-actions">
        <button type="button" className="btn sm outline" data-testid={`flow-hand-in-${task}`} onClick={() => setOpen(true)}>
          {t("flowui.act.handIn")}
        </button>
      </div>
    );
  }
  return (
    <div className="hx-flow-form" data-testid={`flow-hand-in-form-${task}`} data-held={live ? "true" : undefined}>
      <label className="hx-flow-label" htmlFor={`hx-flow-hand-in-${task}`}>
        {t("flowui.act.handInOutput")}
      </label>
      <textarea id={`hx-flow-hand-in-${task}`} className="hx-flow-input hx-flow-mono" data-testid={`flow-hand-in-output-${task}`} rows={3} value={output} onChange={(e) => setOutput(e.target.value)} />
      {live ? (
        <div className="hx-flow-faint" data-testid={`flow-hand-in-held-${task}`}>
          {t("flowui.act.handInHeld", { until: formatTime(live.until) })}
        </div>
      ) : null}
      {error ? (
        <div className="hx-flow-error" role="alert" data-testid={`flow-hand-in-error-${task}`}>
          {error}
        </div>
      ) : null}
      <div className="hx-flow-actions">
        <button type="button" className="btn sm primary" data-testid={`flow-hand-in-submit-${task}`} disabled={busy} onClick={() => void submit()}>
          {t(live ? "flowui.act.submit.handInAgain" : "flowui.act.submit.handIn")}
        </button>
        {live ? (
          <button type="button" className="btn sm outline" data-testid={`flow-hand-in-give-up-${task}`} disabled={busy} onClick={() => void giveUp()}>
            {t("flowui.act.handInGiveUp")}
          </button>
        ) : (
          <button type="button" className="btn sm ghost" onClick={() => setOpen(false)}>
            {t("flowui.act.cancel")}
          </button>
        )}
      </div>
    </div>
  );
}

function clipped(v: unknown): string {
  const text = typeof v === "string" ? v : JSON.stringify(v);
  return text && text.length > 160 ? `${text.slice(0, 159)}…` : (text ?? "");
}

/* ── what the record keeps beyond the round ──────────────────────────── */

/** An exit's name for a person: its label, a confirm's `who`, else its kind. */
function exitName(t: (k: string, v?: Record<string, unknown>) => string, c: ExitCond | undefined, cond: number): string {
  if (!c) return `#${cond}`;
  if (c.label) return c.label;
  if (c.kind === "confirm" && c.who) return t("flowui.confirm.by", { who: c.who });
  if (c.kind === "gate") return c.gate;
  return t("flowui.exit." + c.kind);
}

/** Why this round started over: who sent the work back, why, and — sent back by an unmet station — what was not met there. */
function Reworked({ rec }: { rec: StationRec }) {
  const t = useT();
  const r = rec.reworked!;
  return (
    <Field label={t("flowui.run.reworked")} testid="flow-reworked">
      <div data-from={r.from ?? undefined}>
        {r.from ? t("flowui.run.reworkedFrom", { from: r.from, at: formatTime(r.at) }) : t("flowui.run.reworkedBy", { by: actorLabel(r.by), at: formatTime(r.at) })}
      </div>
      {r.reason ? <div className="hx-flow-faint">{r.reason}</div> : null}
      {r.unmet?.length ? <CheckList checks={r.unmet} testid="flow-reworked-unmet" /> : null}
    </Field>
  );
}

/** Where the station's children in worktrees of their own branched from: the fork commit of the round, and the run each task took. */
function Forked({ rec }: { rec: StationRec }) {
  const t = useT();
  const f = rec.fork!;
  const children = Object.entries(f.children ?? {});
  return (
    <Field label={t("flowui.run.fork")} testid="flow-fork">
      <div>
        {t("flowui.run.forkAt", { round: f.round, at: formatTime(f.at) })}{" "}
        <code className="hx-flow-id" title={f.commit}>
          {f.commit.slice(0, 7)}
        </code>
      </div>
      {children.length ? (
        <ul className="hx-flow-list">
          {children.map(([task, run]) => (
            <li key={task}>
              <code>{task}</code> → <code className="hx-flow-id">{run}</code>
            </li>
          ))}
        </ul>
      ) : null}
    </Field>
  );
}

/** The exits this round's judgement found not required (`when`), faint, with what said so. */
function NotRequired({ rec }: { rec: StationRec }) {
  const t = useT();
  const list = (rec.not_required ?? []).filter((n) => n.round === rec.round);
  if (!list.length) return null;
  return (
    <Field label={t("flowui.run.notRequired")} testid="flow-not-required">
      <ul className="hx-flow-list hx-flow-faint">
        {list.map((n) => (
          <li key={n.cond} data-cond={n.cond}>
            <strong>{n.label}</strong> {t("flowui.when.notRequiredBy", { source: whenSource(n.when), value: JSON.stringify(n.value) ?? "null" })}
          </li>
        ))}
      </ul>
    </Field>
  );
}

/**
 * How each `confirm` exit stands this round: a person-decided one's votes ("1 of 2 approvals,
 * 1 rejection") and who it keeps from voting, as far as the record says — or, with one approver,
 * no count: who decided this round, else that one confirmation by the user passes; an outside
 * approval's request — when it was sent, when last asked, its link — which nobody here decides.
 */
function Votes({ station: s, rec, view }: { station: Station; rec: StationRec; view: RunView }) {
  const t = useT();
  const run = view.record;
  const one = !!view.one_approver;
  return (
    <Field label={t("flowui.run.votes")} testid="flow-votes">
      <ul className="hx-flow-list">
        {confirmExits(s).map(({ cond, exit }) => {
          const name = exitName(t, exit, cond);
          if (!isPersonConfirm(exit)) {
            const asked = (rec.approvals ?? []).filter((a) => a.cond === cond).sort((a, b) => a.round - b.round || a.requested_at - b.requested_at).at(-1) ?? null;
            const link = externalLink(asked?.link);
            return (
              <li key={cond} data-testid={`flow-approval-${cond}`} data-requested={asked ? "true" : undefined}>
                <strong>{name}</strong> <span className="hx-flow-pill hx-flow-tone-info">{t("flowui.approval.outside", { server: exit.mcp?.server ?? "" })}</span>{" "}
                <span className="hx-flow-faint">
                  {asked
                    ? [t("flowui.approval.sent", { at: formatTime(asked.requested_at) }), asked.polled_at ? t("flowui.approval.polled", { at: formatTime(asked.polled_at) }) : ""].filter(Boolean).join(" · ")
                    : t("flowui.approval.notYet")}
                </span>
                {link ? (
                  <>
                    {" "}
                    <a href={link} target="_blank" rel="noopener noreferrer" data-testid={`flow-approval-link-${cond}`}>
                      {t("flowui.approval.open")}
                    </a>
                  </>
                ) : asked?.link ? (
                  <code className="hx-flow-id"> {asked.link}</code>
                ) : null}
              </li>
            );
          }
          if (one) {
            const voters = (rec.confirms ?? []).filter((c) => c.round === rec.round && c.via !== "mcp" && (c.cond === undefined || c.cond === null || c.cond === cond));
            return (
              <li key={cond} data-testid={`flow-votes-${cond}`} data-one-approver="true" data-voters={voters.length}>
                <strong>{name}</strong>{" "}
                <span className="hx-flow-faint">
                  {voters.length
                    ? t("flowui.votes.voters", { list: voters.map((c) => voterText(t, c.by, c.pass, c.reason)).join(", ") })
                    : t("flowui.confirm.rule.oneApprover")}
                </span>
              </li>
            );
          }
          const v = votesFor(view, s.id, cond);
          const barred = barredVoters(run, exit);
          const who = barred
            ? [...barred.actors.map((a) => t(a.why === "started" ? "flowui.votes.started" : "flowui.votes.delivered", { who: actorLabel(a.actor) })), ...barred.words].join(", ")
            : "";
          return (
            <li key={cond} data-testid={`flow-votes-${cond}`} data-approvals={v?.approvals} data-rejections={v?.rejections} data-min={v?.min}>
              <strong>{name}</strong>{" "}
              {v ? (
                <span className={v.rejections ? "hx-flow-tone-error" : v.approvals >= v.min ? "hx-flow-tone-ok" : undefined}>
                  {t("flowui.votes.count", { n: v.approvals, min: v.min })}
                  {v.rejections ? `, ${t("flowui.votes.rejections", { n: v.rejections })}` : ""}
                </span>
              ) : null}
              {who ? (
                <div className="hx-flow-faint" data-testid={`flow-barred-${cond}`}>
                  {t("flowui.votes.barred", { list: who })}
                </div>
              ) : null}
            </li>
          );
        })}
      </ul>
    </Field>
  );
}

/**
 * What the module answered a vote, right after it: each confirm exit's approvals against what it
 * needs, and who has voted this round — the run's record follows a moment later.
 */
function VoteAnswer({ answer, station: s, oneApprover }: { answer: ConfirmAnswer; station: Station; oneApprover: boolean }) {
  const t = useT();
  // With one approver nothing is counted: who decided says it all.
  const votes = oneApprover ? [] : (answer.votes ?? []);
  const voters = answer.voters ?? [];
  return (
    <div className="hx-flow-faint" data-testid="flow-vote-answer" data-voters={voters.length}>
      {votes.map((v) => (
        <div key={v.cond} data-testid={`flow-vote-answer-${v.cond}`}>
          <strong>{exitName(t, s.exit?.[v.cond], v.cond)}</strong> {t("flowui.votes.count", { n: v.approvals, min: v.min })}
          {v.rejections ? `, ${t("flowui.votes.rejections", { n: v.rejections })}` : ""}
        </div>
      ))}
      {voters.length ? (
        <div>
          {t("flowui.votes.voters", {
            list: voters.map((v) => voterText(t, v.by, v.pass, v.reason)).join(", "),
          })}
        </div>
      ) : null}
    </div>
  );
}

/** One voter of this round: who, approved or rejected, and why. */
function voterText(t: ReturnType<typeof useT>, by: { kind?: string; id?: string }, pass: boolean, reason?: string | null): string {
  return `${actorLabel(by)} ${t(pass ? "flowui.votes.approved" : "flowui.votes.rejected")}${reason ? ` (${reason})` : ""}`;
}

/** Who handed a task's output in, when, as which executor — and for a sub-agent task, the sub-agent's own task and session. */
function DeliveryLine({ task }: { task: TaskRec }) {
  const t = useT();
  const nest = useHost();
  const d = task.delivery!;
  const agent = d.agent ?? null;
  const session = agent?.session ? sessionOf({ session: agent.session } as TaskRec) : null;
  return (
    <div className="hx-flow-faint" data-testid={`flow-delivery-${task.id}`} data-executor={d.executor}>
      {t("flowui.run.delivered", { by: actorLabel(d.by), executor: d.executor, at: formatTime(d.at) })}
      {agent ? ` · ${t("flowui.run.deliveredAgent", { task: agent.task })}` : ""}
      {session ? (
        <button type="button" className="btn sm ghost" data-testid={`flow-open-agent-${task.id}`} onClick={() => void nest.session.open(session, { switchSpace: true })}>
          {t("flowui.run.openAgent")}
        </button>
      ) : null}
    </div>
  );
}

/** One decision: who, when, passed or not — how (a person, an outside approval), its request, the exit it counts for, what it bound. */
function ConfirmLine({ c, station: s, rec }: { c: ConfirmRec; station: Station; rec: StationRec }) {
  const t = useT();
  const binds = Object.entries(c.binds ?? {});
  const link = externalLink(c.ref);
  return (
    <li data-via={c.via ?? "person"} data-pass={c.pass ? "true" : "false"} data-cond={c.cond ?? undefined}>
      {t(c.pass ? "flowui.run.confirmed" : "flowui.run.rejected", { by: actorLabel(c.by), at: formatTime(c.at) })}
      {c.via === "mcp" ? ` · ${t("flowui.confirm.viaMcp")}` : ""}
      {typeof c.cond === "number" ? ` · ${t("flowui.confirm.forExit", { exit: exitName(t, s.exit?.[c.cond], c.cond) })}` : ""}
      {c.round !== rec.round ? ` · ${t("flowui.graph.round", { n: c.round })}` : ""}
      {c.ref ? (
        <>
          {" · "}
          {link ? (
            <a href={link} target="_blank" rel="noopener noreferrer">
              {t("flowui.approval.open")}
            </a>
          ) : (
            <code className="hx-flow-id">{c.ref}</code>
          )}
        </>
      ) : null}
      {c.reason ? ` — ${c.reason}` : ""}
      {c.binds ? (
        <details className="hx-flow-details" data-testid="flow-confirm-binds">
          <summary>{binds.length ? t("flowui.confirm.binds", { n: binds.length }) : t("flowui.confirm.bindsNothing")}</summary>
          <ul className="hx-flow-list">
            {binds.map(([path, sha]) => (
              <li key={path}>
                <code>{path}</code>{" "}
                <span className="hx-flow-faint" title={sha}>
                  {sha.slice(0, 12)}
                </span>
              </li>
            ))}
          </ul>
        </details>
      ) : null}
    </li>
  );
}
