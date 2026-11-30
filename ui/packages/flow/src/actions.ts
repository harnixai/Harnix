/**
 * Pure helpers for what a person does to runs and bundles beyond a station's own hands: switching
 * a run to another flow of its bundle, whether its definition is still the one it ran, where its
 * archive is, what deleting a run takes away and keeps, the flows grouped by bundle, a bundle's command line, the words a triage conversation
 * is started with. No React, no DOM.
 */

import { t } from "@harnix/react";

import { childRunsOf } from "./model";
import type { BundleCommand, BundleRow, DefInfo, DefSummary, DeleteAnswer, DoctorAnswer, RunSummary, RunView, Triage } from "./types";

/* ── a run's bundle ──────────────────────────────────────────────────── */

/** The bundle a run's flow is of, as its pinned definition says; null for a flow of none. */
export function runBundle(view: RunView | null | undefined): string | null {
  const def = view?.record.def as { bundle?: string | null } | undefined;
  return def?.bundle || null;
}

/**
 * The flows a run may switch to (`switch`): the other flows of its bundle, while the run is going
 * and its first station has not passed. Empty otherwise.
 */
export function switchTargets(view: RunView | null | undefined, bundles: BundleRow[] | null | undefined): { name: string; title: string }[] {
  if (!view || view.record.status !== "active") return [];
  const name = runBundle(view);
  const bundle = name ? bundles?.find((b) => b.name === name) : undefined;
  if (!bundle) return [];
  const first = view.record.def?.stations?.[0]?.id;
  if (first && view.record.stations[first]?.status === "passed") return [];
  return bundle.flows.filter((f) => f.name !== view.record.flow).map((f) => ({ name: f.name, title: f.title || f.name }));
}

/**
 * Whether a run's definition is the one on offer now: `current` (the same digest), `changed`
 * (saved since), `deleted` (no flow of that name). Null while the flows are not known.
 */
export function defState(run: { flow: string; def_digest?: string | null }, defs: DefSummary[] | null | undefined): "current" | "changed" | "deleted" | null {
  if (!defs || !run.def_digest) return null;
  const row = defs.find((d) => d.name === run.flow);
  if (!row) return "deleted";
  if (!row.digest) return null;
  return row.digest === run.def_digest ? "current" : "changed";
}

/** `root` and a relative path joined; an absolute path as it is. */
export function joinPath(root: string | null | undefined, path: string): string {
  if (path.startsWith("/") || /^[A-Za-z]:[\\/]/.test(path)) return path;
  if (!root) return path;
  return `${root.replace(/[\\/]+$/, "")}/${path.replace(/^\.\//, "")}`;
}

/** Where a run's archive is, absolute when it can be told: its `dir` is relative to the project. */
export function archivePath(view: RunView | null | undefined): string | null {
  const dir = view?.record.archive?.dir;
  if (!dir) return null;
  return joinPath(view!.record.project_root ?? null, dir);
}

/** Whether `flow.rerun` takes a run: one that is over, not a child run (its parent's to run again), not a dry run. */
export function canRerun(view: RunView | null | undefined, dry: boolean): boolean {
  if (!view || dry) return false;
  return view.record.status !== "active" && !view.record.parent;
}

/* ── deleting a run ──────────────────────────────────────────────────── */

/** Whether `flow.run.delete` takes a run: one that is over (a child run too: it goes with what is under it), not a dry run. */
export function canDelete(view: RunView | null | undefined, dry: boolean): boolean {
  if (!view || dry) return false;
  return view.record.status !== "active";
}

/**
 * What the question before a deletion names, as the record tells it: how many child runs go with
 * it, the worktree's branch (kept when it holds work not merged), where the deliverables and the
 * archive are (both kept).
 */
export function deletePlan(view: RunView): { children: number; branch: string | null; outputDir: string | null; archive: string | null } {
  const run = view.record;
  const worktree = (run as { worktree?: { branch?: unknown } | null }).worktree;
  const output = (run as { output_dir?: unknown }).output_dir;
  return {
    children: childRunsOf(run).length,
    // A child run holds its parent's: not its to take away.
    branch: !run.parent && worktree && typeof worktree.branch === "string" ? worktree.branch : null,
    outputDir: typeof output === "string" && output ? output : null,
    archive: archivePath(view),
  };
}

/** Over a deletion's answer: how many runs are gone, how many stay marked (something in `failed`), and whether `run` itself is gone. */
export function deleteTotals(answer: DeleteAnswer | null | undefined, run: string): { deleted: number; left: number; gone: boolean } {
  const runs = answer?.runs ?? [];
  return {
    deleted: runs.filter((r) => r.deleted).length,
    left: runs.filter((r) => !r.deleted).length,
    gone: runs.some((r) => r.run === run && r.deleted),
  };
}

/* ── flows and their bundles ─────────────────────────────────────────── */

/** The gates a flow uses that run a command (`kind: command`), as its parts' texts say. */
export function commandGates(info: DefInfo | null | undefined): string[] {
  const gates = info?.parts?.gates ?? {};
  return Object.entries(gates)
    .filter(([, text]) => typeof text === "string" && /^kind:[ \t]*["']?command["']?[ \t]*$/m.test(text))
    .map(([name]) => name);
}

export interface BundleGroup {
  /** Null: the flows of no bundle. */
  bundle: BundleRow | null;
  flows: DefSummary[];
}

/**
 * The flows by bundle: each bundle (by name) with its flows in the order it offers them, then the
 * flows of none in the order given. A bundle none of whose flows is among `defs` is left out.
 */
export function bundleGroups(defs: DefSummary[], bundles: BundleRow[] | null | undefined): BundleGroup[] {
  const placed = new Set<string>();
  const groups: BundleGroup[] = [];
  for (const b of [...(bundles ?? [])].sort((x, y) => x.name.localeCompare(y.name))) {
    const flows = b.flows.map((f) => defs.find((d) => d.name === f.name)).filter((d): d is DefSummary => !!d && !placed.has(d.name));
    if (!flows.length) continue;
    for (const f of flows) placed.add(f.name);
    groups.push({ bundle: b, flows });
  }
  const loose = defs.filter((d) => !placed.has(d.name));
  if (loose.length) groups.push({ bundle: null, flows: loose });
  return groups;
}

/** The bundle a flow is of, among those listed. */
export function bundleOf(bundles: BundleRow[] | null | undefined, flow: string): BundleRow | null {
  return bundles?.find((b) => b.flows.some((f) => f.name === flow)) ?? null;
}

/**
 * What a start naming a bundle may be given: every input a flow its start can pick takes (its
 * route's, else all of its flows), none required — the route takes the first flow whose inputs
 * accept what was given. A flow only another flow starts (xforge's `line-build`) is not one, and
 * an input of it, offered here, would make every flow of the route refuse the start. An input
 * several flows take as a choice offers every flow's choices: quick takes `risk: low`, solid also
 * `medium`, and the bundle all three; its description is the one of the flow that offers most.
 */
export function bundleInputs(bundle: BundleRow, defs: DefSummary[]): Record<string, unknown> {
  const route = bundle.start?.route ?? [];
  const flows = route.length ? route.map((stem) => `${bundle.name}/${stem}`) : bundle.flows.map((f) => f.name);
  const properties: Record<string, Record<string, unknown>> = {};
  for (const name of flows) {
    const schema = defs.find((d) => d.name === name)?.inputs as { properties?: Record<string, Record<string, unknown>> } | undefined;
    for (const [k, v] of Object.entries(schema?.properties ?? {})) {
      const had = properties[k];
      if (!had) {
        properties[k] = v;
      } else if (Array.isArray(had.enum) && Array.isArray(v.enum)) {
        const choices = [...had.enum, ...v.enum.filter((c) => !(had.enum as unknown[]).includes(c))];
        properties[k] = { ...(v.enum.length > had.enum.length ? v : had), enum: choices };
      }
    }
  }
  return { type: "object", properties };
}

/* ── a bundle's commands ─────────────────────────────────────────────── */

/** A command line's arguments: split on blanks, a quoted stretch ('…' or "…") kept whole. */
export function splitArgs(line: string): string[] {
  const out: string[] = [];
  let cur = "";
  let quote: string | null = null;
  let has = false;
  for (const ch of line) {
    if (quote) {
      if (ch === quote) quote = null;
      else cur += ch;
    } else if (ch === '"' || ch === "'") {
      quote = ch;
      has = true;
    } else if (/\s/.test(ch)) {
      if (has || cur) out.push(cur);
      cur = "";
      has = false;
    } else {
      cur += ch;
    }
  }
  if (has || cur) out.push(cur);
  return out;
}

/** Whether a call of a command only reads: no arguments, `help`, or a first one the bundle says only reads. */
export function readsOnly(command: BundleCommand, args: string[]): boolean {
  const first = args[0];
  return first === undefined || first === "help" || (command.read_only ?? []).includes(first);
}

/* ── a bundle's triage ───────────────────────────────────────────────── */

/**
 * The first message of a triage conversation: the subject and the inputs given, what to do (judge
 * by the skill, then start the bundle with the inputs judged and a reason, or one of the flows),
 * the candidates with what each takes, and the skill's text.
 */
export function triagePrompt(triage: Triage, subject: string, inputs: Record<string, unknown> | undefined): string {
  const lines = [
    t("flowui.triage.prompt", { bundle: triage.bundle, subject: subject || "—", inputs: inputs && Object.keys(inputs).length ? JSON.stringify(inputs) : "{}" }),
    "",
    t("flowui.triage.candidates"),
    ...triage.candidates.map((c) => `- ${c.flow}${c.title ? ` (${c.title})` : ""}${c.description ? `: ${c.description}` : ""}${c.inputs ? ` — ${JSON.stringify(c.inputs)}` : ""}`),
  ];
  if (triage.text.trim()) lines.push("", t("flowui.triage.skill", { skill: triage.skill }), "", triage.text.trim());
  return lines.join("\n");
}

/* ── the doctor ──────────────────────────────────────────────────────── */

/** The projects the runs know of, in name order. */
export function projectRoots(runs: RunSummary[]): string[] {
  return [...new Set(runs.map((r) => r.project_root).filter((r): r is string => typeof r === "string" && !!r))].sort();
}

/** How many findings of each level the doctor gave, over every bundle. */
export function doctorCounts(answer: DoctorAnswer | null | undefined): { error: number; warn: number; info: number } {
  const n = { error: 0, warn: 0, info: 0 };
  for (const b of answer?.bundles ?? []) for (const f of b.findings) if (f.level in n) n[f.level] += 1;
  return n;
}
