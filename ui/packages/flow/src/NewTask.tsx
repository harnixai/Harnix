/**
 * The new-task dialog, from a project's "+" menu (or `/flow` in a conversation, on its flow and
 * subject, `slash.tsx`): a bundle (`bundles {project}`: its start picks one of its flows) or a flow
 * (every one on offer, its origin marked, one that does not validate disabled with why), a form
 * drawn from the flow's `inputs` schema (a bundle's: every input its flows take, none required),
 * the subject, a title, the output directory (the default shown, as the module will resolve it),
 * whether to run in a worktree (the flow's `workspace` to begin with; only for a project that is a
 * git repository, asked of the module by `workspace_info`, the reason shown when it is not), and
 * whether to go station by station (`pace: step`); then `start {flow, subject, inputs, title,
 * project_root, …}` and the task opened.
 *
 * A bundle whose inputs do not decide starts nothing: the module answers its triage, and the
 * dialog lists the flows it offers — one picked is started by name — and, where the caller can,
 * offers the flows' conversation working in the project, its composer started with the skill and
 * the candidates, to judge and start it there. In a project that is not trusted, a flow with
 * command gates (and any bundle) says what will not run.
 *
 * The form is deliberately small: a string, a number, a boolean, an enumeration, a list of strings;
 * anything else is a JSON field. The schema is the module's (`DefRow.inputs`,
 * `FlowDef::inputs_schema`): one object, a property per input, `default` on the optional ones.
 */

import { useEffect, useMemo, useState } from "react";
import { DialogBody, DialogFoot, Glyph, t, useHost, useT, Button, Input, Select, Textarea, type HostApi, type Registry } from "@harnix/react";

import { bundleInputs, commandGates } from "./actions";
import { errorText, useDefs, useMethod } from "./hooks";
import { defBlockedKey, methodName, originLabel, runIdOf, runningIn, sameRoot } from "./model";
import { StartActions, type StartDraft } from "./points";
import type { BundleRow, DefInfo, DefSummary, RunSummary, StartAnswer, StartedFrom, Triage, WorkspaceInfo } from "./types";

/**
 * What the dialog sends as `workspace`: nothing while the toggle was not touched (the flow's own
 * `workspace`, else the project), else what it says. A project that is not a git repository sends
 * nothing: a flow that asks for a worktree there is refused by the module, with why.
 */
export function workspaceParam(git: boolean, picked: boolean | null): "worktree" | "project" | undefined {
  if (!git || picked === null) return undefined;
  return picked ? "worktree" : "project";
}

/** Why a project cannot have a worktree, in a sentence: the reason's own, else git's words. */
export function noWorktreeText(info: WorkspaceInfo | undefined): string | null {
  if (!info || info.git) return null;
  const known = ["not_a_repository", "bare", "no_commit", "no_git"];
  return known.includes(info.reason) ? t("flowui.task.worktreeNo." + info.reason) : (info.detail ?? info.reason);
}

export type FieldKind = "string" | "number" | "integer" | "boolean" | "enum" | "strings" | "json";

/** One input of a flow, as the form draws it. */
export interface SchemaField {
  key: string;
  kind: FieldKind;
  required: boolean;
  description?: string;
  options?: string[];
  default?: unknown;
}

/** The fields of an `inputs` schema, in the schema's order. */
export function fieldsOf(schema: unknown): SchemaField[] {
  if (!schema || typeof schema !== "object") return [];
  const s = schema as { properties?: Record<string, unknown>; required?: unknown };
  const required = new Set(Array.isArray(s.required) ? s.required.filter((x): x is string => typeof x === "string") : []);
  return Object.entries(s.properties ?? {}).map(([key, raw]) => {
    const p = (raw && typeof raw === "object" ? raw : {}) as Record<string, unknown>;
    const field: SchemaField = { key, kind: "json", required: required.has(key) };
    if (typeof p.description === "string") field.description = p.description;
    if (p.default !== undefined) field.default = p.default;
    const type = Array.isArray(p.type) ? p.type.find((x) => x !== "null") : p.type;
    if (Array.isArray(p.enum) && p.enum.every((x) => typeof x === "string")) {
      field.kind = "enum";
      field.options = p.enum as string[];
    } else if (type === "string") field.kind = "string";
    else if (type === "number") field.kind = "number";
    else if (type === "integer") field.kind = "integer";
    else if (type === "boolean") field.kind = "boolean";
    else if (type === "array" && (p.items as { type?: unknown } | undefined)?.type === "string") field.kind = "strings";
    return field;
  });
}

/** What a field's box starts with: its default, as text. */
export function initialText(field: SchemaField): string {
  const d = field.default;
  if (d === undefined || d === null) return "";
  switch (field.kind) {
    case "string":
    case "enum":
      return typeof d === "string" ? d : JSON.stringify(d);
    case "number":
    case "integer":
      return typeof d === "number" ? String(d) : "";
    case "boolean":
      return d === true ? "true" : "";
    case "strings":
      return Array.isArray(d) ? d.map(String).join("\n") : "";
    case "json":
      return JSON.stringify(d, null, 2);
  }
}

/**
 * The inputs from what was typed: a field's value, or why it cannot be read. An optional field
 * left blank is not sent (the module applies its default); a required one left blank is an error.
 */
export function collectInputs(fields: SchemaField[], texts: Record<string, string>): { inputs: Record<string, unknown>; errors: Record<string, string> } {
  const inputs: Record<string, unknown> = {};
  const errors: Record<string, string> = {};
  for (const f of fields) {
    const text = (texts[f.key] ?? "").trim();
    if (f.kind === "boolean") {
      if (text === "true") inputs[f.key] = true;
      else if (f.required || text === "false") inputs[f.key] = false;
      continue;
    }
    if (!text) {
      if (f.required) errors[f.key] = t("flowui.task.required");
      continue;
    }
    switch (f.kind) {
      case "string":
      case "enum":
        inputs[f.key] = text;
        break;
      case "number":
      case "integer": {
        const n = Number(text);
        if (!Number.isFinite(n) || (f.kind === "integer" && !Number.isInteger(n))) errors[f.key] = t("flowui.task.notNumber");
        else inputs[f.key] = n;
        break;
      }
      case "strings":
        inputs[f.key] = text
          .split("\n")
          .map((x) => x.trim())
          .filter(Boolean);
        break;
      case "json":
        try {
          inputs[f.key] = JSON.parse(text);
        } catch (e) {
          errors[f.key] = t("flowui.task.notJson", { error: errorText(e) });
        }
        break;
    }
  }
  return { inputs, errors };
}

/** `YYYYMMDD` of a moment, local time. */
function dateStamp(now: number): string {
  const d = new Date(now);
  return `${d.getFullYear()}${String(d.getMonth() + 1).padStart(2, "0")}${String(d.getDate()).padStart(2, "0")}`;
}

/**
 * The output directory the module will give a task by default — `flows/<flow>-<YYYYMMDD><NN>`, NN
 * the day's next number — as this page can foresee it: one more than the runs of that flow in that
 * project started today. The module decides; this is what the dialog shows as the placeholder.
 */
export function defaultOutputDir(flow: string, runs: RunSummary[], root: string, now = Date.now()): string {
  const day = dateStamp(now);
  const today = runs.filter((r) => r.flow === flow && sameRoot(r.project_root, root) && dateStamp(Number(r.created_at ?? 0)) === day).length;
  return `flows/${flow}-${day}${String(today + 1).padStart(2, "0")}`;
}

/** A flow's top-level `guard`, `output_dir` and `workspace`, read without assuming they are there. */
export function defOptions(info: DefInfo | undefined): { guard: string | null; outputDir: string | null; workspace: string | null } {
  const def = (info?.def ?? {}) as Record<string, unknown>;
  const str = (v: unknown) => (typeof v === "string" && v ? v : null);
  return { guard: str(def.guard), outputDir: str(def.output_dir), workspace: str(def.workspace) };
}

/* ── the dialog ───────────────────────────────────────────────────────── */

export interface NewTaskOptions {
  /** The project's directory. */
  root: string;
  /** The backend space the task's main session is shown in besides the flow's (`shown_in`):
   *  the one the projects space lists, so the task opens there. Absent: shown nowhere else. */
  space?: string;
  /** The runs as last known: the warning about one still going, and the output directory's number. */
  runs(): RunSummary[];
  /** The flow to start on, when there is one. */
  flow?: string;
  /** The subject to start with (what `/flow <flow> <subject>` said). */
  subject?: string;
  /** The conversation it is started from (`/flow`): the module writes a card linking to the task there. */
  from?: StartedFrom;
  /** Where the other ways to start are (`flow.start.action`), offered beside starting now with what
   *  was filled in; none, none offered. */
  registry?: Registry;
  /** The project's trust, as the projects space reads it: what will not run in one not trusted. */
  trust?: { status(): Promise<string | null> };
  /** Given: a bundle's triage can be taken to a conversation (the dialog closes first). */
  onTriage?: (triage: Triage, draft: TriageDraft) => void | Promise<void>;
}

/** What was filled in when a start answered with its bundle's triage. */
export interface TriageDraft {
  subject: string;
  inputs?: Record<string, unknown>;
  title?: string;
}

/** Open the dialog; `onStarted` is called with the run once it is. */
export async function newTaskDialog(host: HostApi, module: string, options: NewTaskOptions, onStarted: (run: string, flow: string) => void | Promise<void>): Promise<void> {
  await host.dialogs.open<true>((close) => <NewTaskForm host={host} module={module} options={options} onStarted={onStarted} close={close} />, { title: t("flowui.task.new"), wide: true });
}

function NewTaskForm({ host, module, options, onStarted, close }: { host: HostApi; module: string; options: NewTaskOptions; onStarted: (run: string, flow: string) => void | Promise<void>; close: (result: true | null) => void }) {
  const t = useT();
  const nest = useHost();
  const defs = useDefs(module, options.root);
  const bundles = useMethod<BundleRow[]>(module, "bundles", { project: options.root });
  const [picked, setPicked] = useState<string | null>(options.flow ?? null);
  // A bundle picked instead of a flow: its start picks the flow.
  const [bundleName, setBundleName] = useState<string | null>(null);
  const bundle = bundleName ? (bundles.value?.find((b) => b.name === bundleName) ?? null) : null;
  const flow = bundle ? null : (picked ?? defs.list.find((d) => d.valid !== false)?.name ?? null);
  const def = flow ? defs.list.find((d) => d.name === flow) : undefined;
  const pickFlow = (name: string) => {
    setBundleName(null);
    setPicked(name);
  };
  const pickBundle = (name: string) => setBundleName(name);
  const [step, setStep] = useState(false);
  const [triage, setTriage] = useState<Triage | null>(null);
  const [trust, setTrust] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    options.trust
      ?.status()
      .then((s) => live && setTrust(s))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [options.trust]);
  const info = useMethod<DefInfo>(module, "def", flow && def?.valid !== false ? { name: flow, project: options.root } : null, def?.digest);
  const { guard, outputDir: definedDir, workspace: definedWorkspace } = defOptions(info.value);
  const repo = useMethod<WorkspaceInfo>(module, "workspace_info", { project_root: options.root });
  const git = repo.value?.git === true;
  const noWorktree = noWorktreeText(repo.value) ?? (repo.error ? repo.error : null);
  // By the schema's text, not its object: the list pushed again with the same schema keeps what was typed.
  const inputsSchema = bundle ? bundleInputs(bundle, defs.list) : def?.inputs;
  const schema = JSON.stringify(inputsSchema ?? null);
  const fields = useMemo(() => fieldsOf(inputsSchema), [schema]);
  const [texts, setTexts] = useState<Record<string, string>>({});
  // A flow or bundle picked: its fields start at their defaults.
  useEffect(() => setTexts(Object.fromEntries(fields.map((f) => [f.key, initialText(f)]))), [flow, bundleName, schema]);
  useEffect(() => setTriage(null), [flow, bundleName]);
  const [subject, setSubject] = useState(options.subject ?? "");
  const [title, setTitle] = useState("");
  const [outputDir, setOutputDir] = useState("");
  // Untouched (null): as the flow says.
  const [worktree, setWorktree] = useState<boolean | null>(null);
  useEffect(() => setWorktree(null), [flow]);
  const inWorktree = git && (worktree ?? definedWorkspace === "worktree");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [touched, setTouched] = useState(false);

  const runs = options.runs();
  const running = runningIn(runs, options.root);
  const placeholder = flow ? (definedDir ?? defaultOutputDir(flow, runs, options.root)) : "";
  const collected = collectInputs(fields, texts);
  const problems = Object.keys(collected.errors).length;
  const target = bundle?.name ?? flow;
  // A bundle this application does not meet the requirements of is listed, but starts nothing here.
  const unrunnable = bundle ? bundle.readable === false || Boolean(bundle.unmet?.length) : false;
  const canStart = Boolean(target && (bundle || def?.valid !== false) && !unrunnable && subject.trim() && !problems && !busy);
  // In a project not trusted, what will not run: a flow's command gates, a bundle's processes.
  const gates = commandGates(info.value);
  const untrusted = trust === "untrusted" && (bundle ? true : gates.length > 0);

  const start = async (named?: string, reason?: string) => {
    setTouched(true);
    const what = named ?? target;
    if (!canStart || !what) return;
    setBusy(true);
    setError(null);
    try {
      const params: Record<string, unknown> = {
        flow: what,
        subject: subject.trim(),
        project_root: options.root,
        inputs: Object.keys(collected.inputs).length ? collected.inputs : undefined,
        title: title.trim() || undefined,
        output_dir: outputDir.trim() || undefined,
        // Sent only when the toggle was touched in a git repository; the flow's own otherwise.
        workspace: workspaceParam(git, worktree),
        shown_in: options.space || undefined,
        from_session: options.from,
        pace: step ? "step" : undefined,
        reason: reason || undefined,
      };
      const answer = await nest.call<StartAnswer | null>(methodName(module, "start"), params);
      // The bundle's inputs did not decide: nothing started, its triage to take.
      if (answer && answer.run === null && "triage" in answer) {
        setTriage(answer.triage);
        setBusy(false);
        return;
      }
      const run = runIdOf(answer);
      if (!run) throw new Error(t("flowui.task.noRun"));
      close(true);
      await onStarted(run, (answer && "flow" in answer && answer.flow) || what);
    } catch (e) {
      setError(errorText(e));
      setBusy(false);
    }
  };

  // What another way to start takes: what is filled in so far, a blank left out; the subject may be blank yet.
  const draft = (): StartDraft | null =>
    target
      ? {
          flow: target,
          subject: subject.trim() || undefined,
          inputs: Object.keys(collected.inputs).length ? collected.inputs : undefined,
          title: title.trim() || undefined,
          output_dir: outputDir.trim() || undefined,
          workspace: workspaceParam(git, worktree),
          project_root: options.root,
          shown_in: options.space || undefined,
        }
      : null;

  // The triage taken to a conversation, with what was filled in.
  const askTriage = (triage: Triage) => {
    close(null);
    const inputs = Object.keys(collected.inputs).length ? collected.inputs : undefined;
    void options.onTriage?.(triage, { subject: subject.trim(), inputs, title: title.trim() || undefined });
  };

  const set = (key: string, value: string) => setTexts((s) => ({ ...s, [key]: value }));
  return (
    <>
      <DialogBody>
        <div className="field" data-testid="task-flows">
          <label>{t("flowui.start.flow")}</label>
          {defs.error ? <div className="hx-flow-error">{defs.error}</div> : null}
          {defs.loaded && !defs.list.length ? <div className="hint">{t("flowui.list.noFlows")}</div> : null}
          {bundles.value?.length ? (
            <>
              <div className="hint">{t("flowui.task.bundles")}</div>
              <div className="menu-list hx-flow-task-flows" data-testid="task-bundles">
                {bundles.value.map((b) => (
                  <BundleChoice key={b.name} bundle={b} on={b.name === bundleName} pick={() => pickBundle(b.name)} />
                ))}
              </div>
              {bundle && unrunnable ? (
                <div className="hx-flow-task-note hx-flow-tone-error" data-testid="task-bundle-unmet" role="status">
                  <div>{t("flowui.bundle.unrunnable")}</div>
                  <ul className="hx-flow-list">
                    {(bundle.unmet ?? []).map((u, i) => (
                      <li key={i}>{u}</li>
                    ))}
                  </ul>
                </div>
              ) : null}
              <div className="hint">{t("flowui.task.orFlow")}</div>
            </>
          ) : null}
          <div className="menu-list hx-flow-task-flows">
            {defs.list.map((d) => (
              <FlowChoice key={d.name} def={d} on={d.name === flow} pick={() => pickFlow(d.name)} />
            ))}
          </div>
          {bundle ? <div className="hint">{bundle.description || t("flowui.task.bundleHint")}</div> : def?.description ? <div className="hint">{def.description}</div> : null}
        </div>
        {fields.map((f) => (
          <div key={f.key} className="field" data-testid={`task-input-${f.key}`} data-kind={f.kind}>
            <label htmlFor={`hx-task-input-${f.key}`}>
              {f.key}
              {f.required ? <span className="hx-flow-task-required"> *</span> : null}
            </label>
            {f.description ? <div className="hint">{f.description}</div> : null}
            <Field field={f} id={`hx-task-input-${f.key}`} value={texts[f.key] ?? ""} onChange={(v) => set(f.key, v)} />
            {touched && collected.errors[f.key] ? <div className="hx-flow-error">{collected.errors[f.key]}</div> : null}
          </div>
        ))}
        <div className="field">
          <label htmlFor="hx-task-subject">
            {t("flowui.start.subject")}
            <span className="hx-flow-task-required"> *</span>
          </label>
          <Textarea id="hx-task-subject" data-testid="task-subject" rows={3} value={subject} placeholder={t("flowui.task.subjectHint")} onChange={(e) => setSubject(e.target.value)} />
        </div>
        <div className="field">
          <label htmlFor="hx-task-title">{t("flowui.start.title")}</label>
          <Input id="hx-task-title" data-testid="task-title" value={title} onChange={(e) => setTitle(e.target.value)} />
        </div>
        <div className="field">
          <label htmlFor="hx-task-output-dir">{t("flowui.task.outputDir")}</label>
          <Input id="hx-task-output-dir" className="hx-flow-mono" data-testid="task-output-dir" value={outputDir} placeholder={placeholder} onChange={(e) => setOutputDir(e.target.value)} />
          <div className="hint">{t("flowui.task.outputDirHint", { dir: placeholder })}</div>
        </div>
        <div className="field">
          <label className="hx-flow-task-check">
            <input type="checkbox" data-testid="task-worktree" checked={inWorktree} disabled={!git} onChange={(e) => setWorktree(e.target.checked)} />
            {t("flowui.task.worktree")}
          </label>
          {git ? <div className="hint">{t("flowui.task.worktreeHint")}</div> : null}
          {!git && noWorktree ? (
            <div className="hint" data-testid="task-worktree-reason">
              {noWorktree}
            </div>
          ) : null}
          {!git && repo.value && definedWorkspace === "worktree" ? (
            <div className="hx-flow-task-note hx-flow-tone-warn" data-testid="task-worktree-needed" role="status">
              <Glyph name="alert" className="glyph" />
              {t("flowui.task.worktreeNeeded")}
            </div>
          ) : null}
        </div>
        <div className="field">
          <label className="hx-flow-task-check">
            <input type="checkbox" data-testid="task-step" checked={step} onChange={(e) => setStep(e.target.checked)} />
            {t("flowui.task.pace")}
          </label>
          <div className="hint">{t("flowui.task.paceHint")}</div>
        </div>
        {untrusted ? (
          <div className="hx-flow-task-note hx-flow-tone-warn" data-testid="task-untrusted" role="status">
            <Glyph name="alert" className="glyph" />
            {bundle ? t("flowui.trust.untrustedBundle") : t("flowui.trust.untrusted", { list: gates.join(", ") })}
          </div>
        ) : null}
        {triage ? <TriageChoice triage={triage} busy={busy} onPick={(c) => void start(c, t("flowui.triage.pickedHere"))} onAsk={options.onTriage ? () => askTriage(triage) : null} /> : null}
        {running.length ? (
          <div className="hx-flow-task-note hx-flow-tone-warn" data-testid="task-running-warning" role="status">
            <Glyph name="alert" className="glyph" />
            {t("flowui.task.alreadyRunning", { title: running[0]!.title || running[0]!.subject || running[0]!.id, count: running.length })}
          </div>
        ) : null}
        {guard !== "strict" ? (
          <div className="hx-flow-task-note" data-testid="task-modifies" data-worktree={inWorktree ? "true" : undefined}>
            <Glyph name="info" className="glyph" />
            {t(inWorktree ? "flowui.task.modifiesWorktree" : "flowui.task.modifies")}
          </div>
        ) : null}
        {error ? (
          <div className="hx-flow-error" data-testid="task-error" role="alert">
            {error}
          </div>
        ) : null}
      </DialogBody>
      <DialogFoot>
        {options.registry ? <StartActions registry={options.registry} draft={draft} disabled={!target || (!bundle && def?.valid === false) || problems > 0 || busy} before={() => close(null)} testid="task-action" /> : null}
        <Button onClick={() => close(null)}>
          {t("common.cancel")}
        </Button>
        <Button variant="primary" data-testid="task-start" disabled={!canStart} onClick={() => void start()}>
          {t("flowui.start.submit")}
        </Button>
      </DialogFoot>
    </>
  );
}

/** A bundle on offer: title, name, its flows; one whose requirements this application does not meet says so. */
function BundleChoice({ bundle, on, pick }: { bundle: BundleRow; on: boolean; pick(): void }) {
  const t = useT();
  const unmet = bundle.unmet ?? [];
  return (
    <button type="button" className={on ? "on" : ""} data-testid={`task-bundle-${bundle.name}`} aria-pressed={on} title={unmet.length ? unmet.join("\n") : bundle.name} onClick={pick}>
      <Glyph name="fork" className="glyph" />
      <span className="truncate">{bundle.title || bundle.name}</span>
      <span className="hx-flow-badge">{t("flowui.task.bundleFlows", { n: bundle.flows.length })}</span>
      {unmet.length ? <span className="sub hx-flow-tone-error">{t("flowui.bundle.unmetBadge")}</span> : <span className="sub">{bundle.name}</span>}
    </button>
  );
}

/**
 * The bundle's triage, when its inputs did not decide: its flows to pick from, each with what it
 * takes — and, where the caller can, the flows' conversation to judge it in.
 */
function TriageChoice({ triage, busy, onPick, onAsk }: { triage: Triage; busy: boolean; onPick(flow: string): void; onAsk: (() => void) | null }) {
  const t = useT();
  return (
    <div className="hx-flow-task-note" data-testid="task-triage" data-bundle={triage.bundle} role="status">
      <div>
        <Glyph name="info" className="glyph" />
        {t("flowui.triage.undecided", { bundle: triage.bundle })}
      </div>
      <div className="menu-list hx-flow-task-flows">
        {triage.candidates.map((c) => (
          <button key={c.flow} type="button" data-testid={`task-triage-${c.flow}`} disabled={busy} title={c.inputs ? JSON.stringify(c.inputs) : c.flow} onClick={() => onPick(c.flow)}>
            <Glyph name="fork" className="glyph" />
            <span className="truncate">{c.title || c.flow}</span>
            <span className="sub">{c.description || c.flow}</span>
          </button>
        ))}
      </div>
      {onAsk ? (
        <Button size="sm" data-testid="task-triage-ask" disabled={busy} onClick={onAsk}>
          {t("flowui.triage.ask")}
        </Button>
      ) : null}
    </div>
  );
}

/** A flow on offer: title, name, origin; one that does not validate cannot be picked. */
function FlowChoice({ def, on, pick }: { def: DefSummary; on: boolean; pick(): void }) {
  const t = useT();
  const invalid = def.valid === false;
  // Why it cannot be started: an untrusted project's own flow waits on trust ("trust the project first").
  const why = def.reason ? t(defBlockedKey(def)!) : t("flowui.task.invalid");
  return (
    <button type="button" className={on ? "on" : ""} data-testid={`task-flow-${def.name}`} data-origin={def.origin} data-valid={invalid ? "false" : "true"} aria-pressed={on} disabled={invalid} data-reason={def.reason ?? undefined} title={invalid ? why : def.name} onClick={pick}>
      <Glyph name="fork" className="glyph" />
      <span className="truncate">{def.title || def.name}</span>
      <span className="hx-flow-badge">{originLabel(t, def)}</span>
      {invalid ? <span className="sub">{why}</span> : <span className="sub">{def.name}</span>}
    </button>
  );
}

/** One input's box, by its kind. */
function Field({ field, id, value, onChange }: { field: SchemaField; id: string; value: string; onChange(v: string): void }) {
  const t = useT();
  switch (field.kind) {
    case "boolean":
      return (
        <label className="hx-flow-task-check">
          <input id={id} type="checkbox" checked={value === "true"} onChange={(e) => onChange(e.target.checked ? "true" : "false")} />
          {t("flowui.task.yes")}
        </label>
      );
    case "enum":
      return (
        <Select id={id} value={value} onChange={(e) => onChange(e.target.value)}>
          {field.required && !field.options?.includes(value) ? <option value="">—</option> : null}
          {(field.options ?? []).map((o) => (
            <option key={o} value={o}>
              {o}
            </option>
          ))}
        </Select>
      );
    case "number":
    case "integer":
      return <Input id={id} type="number" step={field.kind === "integer" ? 1 : "any"} value={value} onChange={(e) => onChange(e.target.value)} />;
    case "strings":
      return <Textarea id={id} rows={3} value={value} placeholder={t("flowui.task.onePerLine")} onChange={(e) => onChange(e.target.value)} />;
    case "json":
      return <Textarea id={id} className="hx-flow-mono" rows={3} value={value} placeholder="{}" onChange={(e) => onChange(e.target.value)} />;
    default:
      return <Input id={id} value={value} onChange={(e) => onChange(e.target.value)} />;
  }
}
