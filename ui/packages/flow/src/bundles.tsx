/**
 * Bundles as a person sees them: what one is (`flow.bundles`), its commands run by hand
 * (`flow.command`), and a project's checkup for them (`flow.doctor`).
 *
 *   BundleDetail    title, version, where it comes from, governed, what it requires of this
 *                   application and what it does not meet, its settings file and defaults, how a
 *                   start naming it picks a flow, its pace and processes, its commands, its doctor
 *   BundleCommands  the commands, each with what only reads; a command line typed and run, as the
 *                   bundle offers it now or as a run pinned it; what it said and the files it wrote
 *   BundleJobs      the jobs it suggests; with the schedule extension and a project, one added as a
 *                   schedule there, switched off, for the person to look at and switch on
 *   BundleDoctor    a project picked (one the runs know of, or typed), its bundles checked: each
 *                   finding's level, message, where and how to fix it, and what the script logged
 *   DoctorSection   the doctor in 设置 → 诊断
 *
 * Nothing here installs, updates or removes a bundle, nor switches a schedule on.
 */

import { useState } from "react";
import { useHost, useT } from "@harnix/react";

import { doctorCounts, projectRoots, readsOnly, splitArgs } from "./actions";
import { errorText, useMethod, useTopic } from "./hooks";
import { methodName, originLabel, pretty, runsOf, runsTopic } from "./model";
import type { BundleCommand, BundleJob, BundleRow, CommandAnswer, DoctorAnswer } from "./types";

/** A bundle's row among those on offer (for a project, as its tasks see them): undefined while read. */
export function useBundle(module: string, name: string | null, project?: string | null): { row: BundleRow | null | undefined; error: string | null } {
  const all = useMethod<BundleRow[]>(module, "bundles", name ? (project ? { project } : {}) : null);
  if (!name) return { row: null, error: null };
  return { row: all.value === undefined ? undefined : (all.value?.find((b) => b.name === name) ?? null), error: all.error };
}

/* ── a bundle ─────────────────────────────────────────────────────────── */

export function BundleDetail({ module, row, project }: { module: string; row: BundleRow; project?: string | null }) {
  const t = useT();
  const unmet = row.unmet ?? [];
  const route = row.start?.route ?? [];
  return (
    <section className="hx-flow-section hx-flow-bundle" data-testid={`flow-bundle-${row.name}`} data-bundle={row.name}>
      <div className="hx-flow-head">
        <div className="hx-flow-head-title">{row.title || row.name}</div>
        <code className="hx-flow-id">{row.name}</code>
        {row.version ? <span className="hx-flow-badge">{row.version}</span> : null}
        {row.origin ? <span className="hx-flow-badge">{originLabel(t, { origin: row.origin, source: row.source ?? undefined })}</span> : null}
        {row.governed ? (
          <span className="hx-flow-badge hx-flow-tone-info" data-testid="flow-bundle-governed" title={t("flowui.bundle.governedHint")}>
            {t("flowui.bundle.governed")}
          </span>
        ) : null}
      </div>
      {row.description ? <p className="hx-flow-desc">{row.description}</p> : null}
      <dl className="hx-flow-dl">
        {row.source ? (
          <>
            <dt>{t("flowui.bundle.source")}</dt>
            <dd>
              <code className="hx-flow-chip">{row.source}</code>
            </dd>
          </>
        ) : null}
        {row.requires || unmet.length ? (
          <>
            <dt>{t("flowui.bundle.requires")}</dt>
            <dd data-testid="flow-bundle-requires" data-unmet={unmet.length}>
              {[row.requires?.app ? t("flowui.bundle.requiresApp", { v: row.requires.app }) : "", row.requires?.flow_api != null ? t("flowui.bundle.requiresApi", { v: row.requires.flow_api }) : ""].filter(Boolean).join(" · ") || t("flowui.def.none")}
              {unmet.map((u, i) => (
                <div key={i} className="hx-flow-tone-error">
                  {u}
                </div>
              ))}
            </dd>
          </>
        ) : null}
        <dt>{t("flowui.bundle.start")}</dt>
        <dd data-testid="flow-bundle-start">
          {route.length ? t("flowui.bundle.route", { list: route.join(" → ") }) : t("flowui.bundle.routeFlows")}
          {row.start?.triage ? <div className="hx-flow-faint">{t("flowui.bundle.triage", { skill: row.start.triage })}</div> : null}
        </dd>
        {row.pace ? (
          <>
            <dt>{t("flowui.bundle.pace")}</dt>
            <dd>{t(row.pace === "step" ? "flowui.pace.step" : "flowui.bundle.paceAuto")}</dd>
          </>
        ) : null}
        {row.settings ? (
          <>
            <dt>{t("flowui.bundle.settings")}</dt>
            <dd data-testid="flow-bundle-settings">
              <code className="hx-flow-chip">{row.settings.file}</code>
              {row.settings.defaults != null ? (
                <details className="hx-flow-details">
                  <summary>{t("flowui.bundle.defaults")}</summary>
                  <pre className="hx-flow-code hx-flow-mono">{pretty(row.settings.defaults)}</pre>
                </details>
              ) : null}
            </dd>
          </>
        ) : null}
        {row.exec ? (
          <>
            <dt>{t("flowui.bundle.exec")}</dt>
            <dd>
              {t(row.exec.network ? "flowui.execs.network" : "flowui.execs.noNetwork")}
              {row.exec.env?.length ? ` · ${t("flowui.bundle.env", { list: row.exec.env.join(", ") })}` : ""}
            </dd>
          </>
        ) : null}
      </dl>
      <BundleCommands module={module} bundle={row.name} row={row} project={project ?? null} />
      {row.jobs?.length ? <BundleJobs jobs={row.jobs} project={project ?? null} /> : null}
      <details className="hx-flow-details" data-testid="flow-bundle-doctor">
        <summary>{row.doctor ? t("flowui.doctor.withScript", { script: row.doctor }) : t("flowui.doctor.title")}</summary>
        <BundleDoctor module={module} bundle={row.name} project={project ?? null} />
      </details>
    </section>
  );
}

/* ── the jobs it suggests ─────────────────────────────────────────────── */

/** The schedule extension's id: its methods are `schedule.*`. */
const SCHEDULE = "schedule";

/** The jobs a bundle suggests; each added as a schedule, off, where that can be done. */
export function BundleJobs({ jobs, project }: { jobs: BundleJob[]; project: string | null }) {
  const t = useT();
  const host = useHost();
  const scheduler = host.extensions.list().some((e) => e.id === SCHEDULE);
  const [added, setAdded] = useState<Record<string, true>>({});
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const add = async (job: BundleJob) => {
    if (!job.schedule) return;
    setBusy(job.id);
    setError(null);
    try {
      await host.call(`${SCHEDULE}.create`, job.schedule);
      setAdded((a) => ({ ...a, [job.id]: true }));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(null);
    }
  };
  return (
    <section className="hx-flow-section" data-testid="flow-bundle-jobs">
      <div className="hx-flow-label">{t("flowui.jobs.title")}</div>
      {jobs.map((job) => (
        <div key={job.id} className="hx-flow-job" data-testid={`flow-bundle-job-${job.id}`}>
          <span>{job.name}</span> <code className="hx-flow-chip">{job.cron}</code>
          {job.flow ? <code className="hx-flow-chip">{job.flow}</code> : null}
          {job.schedule ? (
            <code className="hx-flow-chip" data-testid="flow-bundle-job-zone">
              {typeof job.schedule.time_zone === "string" ? job.schedule.time_zone : t("flowui.jobs.localZone")}
            </code>
          ) : null}{" "}
          {added[job.id] ? (
            <span className="hx-flow-faint hx-flow-tone-ok" data-testid="flow-bundle-job-added">
              {t("flowui.jobs.added")}
            </span>
          ) : scheduler && job.schedule ? (
            <button type="button" className="btn sm outline" data-testid="flow-bundle-job-add" disabled={busy !== null} title={t("flowui.jobs.addHint")} onClick={() => void add(job)}>
              {t("flowui.jobs.add")}
            </button>
          ) : (
            <span className="hx-flow-faint" data-testid="flow-bundle-job-why">
              {t(!scheduler ? "flowui.jobs.noScheduler" : project ? "flowui.jobs.notAFlow" : "flowui.jobs.pickProject")}
            </span>
          )}
        </div>
      ))}
      {error ? (
        <div className="hx-flow-error" role="alert">
          {error}
        </div>
      ) : null}
    </section>
  );
}

/* ── its commands ─────────────────────────────────────────────────────── */

export interface BundleCommandsProps {
  module: string;
  bundle: string;
  /** The bundle's row, when it is at hand; read with `bundles` otherwise. */
  row?: BundleRow | null;
  /** A run of the bundle: its pinned command, writing the run's directory and the bundle's data. */
  run?: string | null;
  project?: string | null;
}

/** The bundle's commands, each runnable with a command line; nothing when it has none. */
export function BundleCommands({ module, bundle, row, run, project }: BundleCommandsProps) {
  const t = useT();
  const read = useBundle(module, row ? null : bundle, project);
  const shown = row ?? read.row;
  const commands = shown?.commands ?? [];
  if (!commands.length) return null;
  return (
    <section className="hx-flow-section" data-testid="flow-bundle-commands" data-bundle={bundle} data-run={run ?? undefined}>
      <div className="hx-flow-section-head">{t("flowui.commands.title")}</div>
      <p className="hx-flow-faint">{t(run ? "flowui.commands.noteRun" : "flowui.commands.note")}</p>
      <ul className="hx-flow-list">
        {commands.map((c) => (
          <CommandRow key={c.name} module={module} bundle={bundle} command={c} run={run ?? null} project={project ?? null} />
        ))}
      </ul>
    </section>
  );
}

function CommandRow({ module, bundle, command, run, project }: { module: string; bundle: string; command: BundleCommand; run: string | null; project: string | null }) {
  const t = useT();
  const nest = useHost();
  const [open, setOpen] = useState(false);
  const [line, setLine] = useState("");
  const [busy, setBusy] = useState(false);
  const [answer, setAnswer] = useState<CommandAnswer | null>(null);
  const [error, setError] = useState<string | null>(null);
  const args = splitArgs(line);
  const only = readsOnly(command, args);
  const go = async () => {
    // A call that may write is asked about first: it changes the bundle's data (and the run's directory).
    if (!only) {
      const ok = await nest.dialogs.confirm(t("flowui.commands.confirmWrite", { command: `${bundle}:${command.name} ${line.trim()}`.trim() }), { title: t("flowui.commands.run"), confirm: t("flowui.commands.run") });
      if (!ok) return;
    }
    setBusy(true);
    setError(null);
    setAnswer(null);
    try {
      const params: Record<string, unknown> = { command: command.name, bundle, args };
      if (run) params.run = run;
      if (project) params.project_root = project;
      setAnswer(await nest.call<CommandAnswer>(methodName(module, "command"), params));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <li data-testid={`flow-command-${command.name}`}>
      <div className="hx-flow-actions">
        <code className="hx-flow-chip">
          {bundle}:{command.name}
        </code>
        {command.read_only?.length ? (
          <span className="hx-flow-badge" data-testid={`flow-command-readonly-${command.name}`} title={t("flowui.commands.readOnlyHint")}>
            {t("flowui.commands.readOnly", { list: command.read_only.join(", ") })}
          </span>
        ) : null}
        <span className="hx-flow-faint">{command.description ?? ""}</span>
        <span className="hx-flow-grow" />
        <button type="button" className="btn sm outline" data-testid={`flow-command-open-${command.name}`} aria-expanded={open} onClick={() => setOpen(!open)}>
          {t("flowui.commands.run")}
        </button>
      </div>
      {open ? (
        <div className="hx-flow-form" data-testid={`flow-command-form-${command.name}`}>
          {command.help ? (
            <details className="hx-flow-details">
              <summary>{t("flowui.commands.help")}</summary>
              <pre className="hx-flow-code hx-flow-mono">{command.help}</pre>
            </details>
          ) : null}
          <input
            className="hx-flow-input hx-flow-mono"
            data-testid={`flow-command-args-${command.name}`}
            aria-label={t("flowui.commands.args")}
            placeholder={t("flowui.commands.args")}
            value={line}
            onChange={(e) => setLine(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !busy) void go();
            }}
          />
          <div className="hx-flow-actions">
            <span className={`hx-flow-pill hx-flow-tone-${only ? "ok" : "warn"}`} data-testid={`flow-command-reads-${command.name}`} data-only={only ? "true" : "false"}>
              {t(only ? "flowui.commands.onlyReads" : "flowui.commands.mayWrite")}
            </span>
            <span className="hx-flow-grow" />
            <button type="button" className="btn sm primary" data-testid={`flow-command-run-${command.name}`} disabled={busy} onClick={() => void go()}>
              {t("flowui.commands.submit")}
            </button>
          </div>
          {error ? (
            <div className="hx-flow-error" role="alert" data-testid={`flow-command-error-${command.name}`}>
              {error}
            </div>
          ) : null}
          {answer ? (
            <div data-testid={`flow-command-answer-${command.name}`} data-written={answer.written?.length ?? 0}>
              <pre className="hx-flow-code hx-flow-prose">{answer.text}</pre>
              {answer.written?.length ? (
                <div className="hx-flow-faint">
                  {t("flowui.commands.written")}{" "}
                  {answer.written.map((w) => (
                    <code key={w} className="hx-flow-chip">
                      {w}
                    </code>
                  ))}
                </div>
              ) : null}
            </div>
          ) : null}
        </div>
      ) : null}
    </li>
  );
}

/* ── a project's checkup ──────────────────────────────────────────────── */

const LEVEL_TONE: Record<string, string> = { error: "error", warn: "warn", info: "muted" };

/**
 * A project's checkup for its bundles (every one, or `bundle`): the project picked among those the
 * runs know of (or typed, an absolute directory), then each bundle's findings.
 */
export function BundleDoctor({ module, bundle, project }: { module: string; bundle?: string | null; project?: string | null }) {
  const t = useT();
  const nest = useHost();
  const runs = runsOf(useTopic<unknown>(runsTopic(module), {}));
  const roots = projectRoots(runs);
  const [root, setRoot] = useState(project ?? "");
  const [busy, setBusy] = useState(false);
  const [answer, setAnswer] = useState<DoctorAnswer | null>(null);
  const [error, setError] = useState<string | null>(null);
  const picked = root || roots[0] || "";
  const check = async () => {
    setBusy(true);
    setError(null);
    try {
      setAnswer(await nest.call<DoctorAnswer>(methodName(module, "doctor"), bundle ? { project_root: picked, bundle } : { project_root: picked }));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const n = doctorCounts(answer);
  return (
    <div className="hx-flow-form" data-testid="flow-doctor" data-bundle={bundle ?? undefined}>
      <div className="hx-flow-faint">{t("flowui.doctor.note")}</div>
      <div className="hx-flow-actions">
        <input
          className="hx-flow-input hx-flow-mono"
          list="hx-flow-doctor-roots"
          data-testid="flow-doctor-root"
          aria-label={t("flowui.doctor.project")}
          placeholder={t("flowui.doctor.projectHint")}
          value={picked}
          onChange={(e) => setRoot(e.target.value)}
        />
        <datalist id="hx-flow-doctor-roots">
          {roots.map((r) => (
            <option key={r} value={r} />
          ))}
        </datalist>
        <button type="button" className="btn sm outline" data-testid="flow-doctor-run" disabled={busy || !picked.trim()} onClick={() => void check()}>
          {t("flowui.doctor.run")}
        </button>
      </div>
      {error ? (
        <div className="hx-flow-error" role="alert">
          {error}
        </div>
      ) : null}
      {answer ? (
        <div data-testid="flow-doctor-answer" data-errors={n.error} data-warnings={n.warn}>
          <div className="hx-flow-faint">{answer.bundles.length ? t("flowui.doctor.counts", { e: n.error, w: n.warn, i: n.info }) : t("flowui.doctor.noBundles")}</div>
          {answer.bundles.map((b) => (
            <div key={b.bundle} className="hx-flow-part-group" data-testid={`flow-doctor-bundle-${b.bundle}`}>
              <div className="hx-flow-label">
                {b.bundle}
                {b.script ? <span className="hx-flow-faint"> · {b.script}</span> : null}
              </div>
              {!b.findings.length ? <div className="hx-flow-tone-ok">{t("flowui.doctor.clean")}</div> : null}
              <ul className="hx-flow-list">
                {b.findings.map((f, i) => (
                  <li key={i} data-level={f.level}>
                    <span className={`hx-flow-pill hx-flow-tone-${LEVEL_TONE[f.level] ?? "muted"}`}>{t("flowui.doctor.level." + (f.level in LEVEL_TONE ? f.level : "info"))}</span> {f.message}
                    {f.path ? (
                      <>
                        {" "}
                        <code className="hx-flow-finding-place">{f.path}</code>
                      </>
                    ) : null}
                    {f.fix ? <div className="hx-flow-faint">{t("flowui.doctor.fix", { fix: f.fix })}</div> : null}
                  </li>
                ))}
              </ul>
              {b.log ? (
                <details className="hx-flow-details">
                  <summary>{t("flowui.doctor.log")}</summary>
                  <pre className="hx-flow-code hx-flow-mono">{b.log}</pre>
                </details>
              ) : null}
            </div>
          ))}
        </div>
      ) : null}
    </div>
  );
}

/** 设置 → 诊断's block: the doctor over every bundle of a project. */
export function DoctorSection({ module }: { module: string }) {
  return <BundleDoctor module={module} />;
}
