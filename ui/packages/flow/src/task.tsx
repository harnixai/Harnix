/**
 * A task — a run of a flow in a project (`docs/glossary.md`, 项目任务) — as the projects space shows
 * it. The projects space defines `harnix-app.project.items` and knows no item kind by name; this
 * package registers the kind `flow.task` there: the project's runs from the `runs` topic as rows
 * (flow, state, "station k of n", the branch of one run in a worktree, a clock for one a schedule
 * started), "新任务" in the project's
 * "+" menu (`NewTask.tsx`), "为这个项目建流程" in the project's own menu (`slash.tsx`), and a row
 * opened as its main session in the middle with the 流程 tab (`TaskTab.tsx`) in the right column.
 *
 * The project's waiting tasks are also a source of the Harnix app's 待我处理 (`harnix-app.inbox`):
 * a run waiting on a confirm, a hold or an external task, a station left unmet by a gate that
 * reached no verdict, a proposal of its sessions, a worktree over and not yet decided — opened as a
 * task is (an outside approval is decided elsewhere, and is not one); and the project's
 * overview has a block of its tasks (`harnix-app.project.panels`): how many run, wait and are over,
 * the latest, and "新任务". The home page has the same block over every project
 * (`harnix-app.home.panels`): the latest tasks wherever they run, each with its project.
 *
 * Where the main session opens: it belongs to the flow's backend space, and a call claiming the
 * projects space's would be refused (concept §5.4, `SPACE_MISMATCH`) — so a task started from the
 * projects space asks the module to show the session in the space the projects space lists
 * (`flow.start`'s `shown_in`, the context's `space`; the module exposes it, harnix-ext.md
 * §7.1), and the row opens it in the middle here, like any session of the project. A run that is
 * shown nowhere else (started from the console, or by a schedule) is entered the way the console
 * enters a run — the flow's interface space brought to the front on it (`FlowSpaceState.enter`),
 * remembering where it came from for the way back; the row's menu offers that for any task.
 */

import { useEffect, useSyncExternalStore } from "react";
import { t, useT, Button, type HostApi, type HostSessionRef as SessionRef, type MenuItem, type Registry } from "@harnix/react";

import { getAdvanced } from "./advanced";
import { errorText, useDefs, useRunView } from "./hooks";
import { confirmExits, isDryRun, isPersonConfirm, mainSessionOf, methodName, nestRuns, phaseOf, proposalsOf, runLive, runsOf, runTopic, runsTopic, sameRoot } from "./model";
import { newTaskDialog, type NewTaskOptions } from "./NewTask";
import { TaskBadges } from "./points";
import { PhaseBadge, taskStep } from "./RunPanel";
import { authorMenuItem, triageInProject } from "./slash";
import type { FlowSpace } from "./space";
import type { RunSummary, RunView } from "./types";

/** The projects space's point for what a project holds besides its conversations. */
export const PROJECT_ITEMS = "harnix-app.project.items";
/** The projects space's point for a block of a project's overview. */
export const PROJECT_PANELS = "harnix-app.project.panels";
/** The Harnix app's point for a block of the home page. */
export const HOME_PANELS = "harnix-app.home.panels";
/** The Harnix app's point for a source of what waits on a person. */
export const INBOX = "harnix-app.inbox";
/** Why a run waits that is a person's to act on: a confirm, a hold, an external task to claim. */
export const WAITING_ON_A_PERSON = ["confirm", "held", "external"] as const;
/**
 * What else of a run is a person's to act on, read off its record: a station left unmet by a gate
 * that reached no verdict (nothing sends it back by itself), a proposal of its sessions, its
 * worktree over and not yet decided.
 */
export const ALSO_ON_A_PERSON = ["no_verdict", "proposal", "worktree"] as const;
/** This package's kind there. */
export const TASK_KIND = "flow.task";
/** The right column's page type for a task: `openTab("flow", { params: { run } })`. */
export const TASK_TAB_KIND = "flow";

/** A row of the projects space's item kinds, as `harnix-app.project.items` takes it. */
export interface ItemRow {
  id: string;
  title: string;
  at?: number | string | null;
  running?: boolean;
  session?: SessionRef | null;
  data?: unknown;
}

/** What the projects space hands a kind about the project. */
export interface ItemContext {
  root: string;
  /** The backend space the projects space lists sessions of: where a task's main session is shown
   *  so that it opens there. Absent in a product whose projects space does not say. */
  space?: string;
  /** The project's trust, as the projects space reads and asks for it; absent where it cannot. */
  trust?: { status(): Promise<string | null>; ask(): Promise<boolean> };
}

/** A run's last activity, for ordering: when it finished, else when it started. */
export function activityOf(r: RunSummary): number | null {
  const at = Number(r.finished_at ?? r.created_at ?? NaN);
  return Number.isFinite(at) ? at : null;
}

/** A row of the Harnix app's 待我处理, as `harnix-app.inbox` takes it. */
export interface WaitingItem {
  id: string;
  kind: string;
  label: string;
  title: string;
  detail?: string | null;
  project_root?: string | null;
  data?: unknown;
}

/**
 * What of a run waits on a person, the first first: why its phase waits (a confirm, a hold, an
 * external task) — a confirm only when one of the confirms it waits on is a person's, as far as
 * its view says — then, from its view, a station unmet by a gate with no verdict and an open
 * proposal, and from its summary a worktree to decide. A dry run, none; a child run's worktree is
 * its parent's.
 */
export function personWaits(r: RunSummary, view?: RunView | null): string[] {
  if (r.dry || isDryRun(r.id)) return [];
  const out: string[] = [];
  const phase = phaseOf(view ? { phase: view.phase, status: view.record.status } : r);
  const reason = phase.reason ?? "";
  if (phase.state === "waiting" && (WAITING_ON_A_PERSON as readonly string[]).includes(reason)) {
    if (reason !== "confirm" || !view || personConfirmWaits(view, phase.stations ?? [])) out.push(reason);
  }
  if (view && runLive({ phase: view.phase, status: view.record.status })) {
    const noVerdict = Object.values(view.record.stations ?? {}).some((s) => s.status === "unmet" && (s.checks ?? []).some((c) => c.status === "error" && c.round === s.round));
    if (noVerdict) out.push("no_verdict");
    if (proposalsOf(view).open.length) out.push("proposal");
  }
  if (!r.parent && !runLive(r) && r.worktree && !r.worktree.outcome) out.push("worktree");
  return out;
}

/** Whether one of the confirms the stations wait on is decided by a person here, not an outside approval system. */
function personConfirmWaits(view: RunView, stations: string[]): boolean {
  const def = view.record.def;
  // A phase that names no station: whose confirm it is cannot be told, so a person's.
  if (!stations.length) return true;
  return stations.some((id) => {
    const s = def?.stations.find((x) => x.id === id);
    const rec = view.record.stations[id];
    if (!s || !rec) return true;
    const waiting = (rec.checks ?? []).filter((c) => c.kind === "confirm" && c.status === "wait" && c.round === rec.round);
    // A wait the record does not tie to an exit: the person's, to be safe.
    if (!waiting.length) return confirmExits(s).some((c) => isPersonConfirm(c.exit));
    return waiting.some((c) => {
      const exit = typeof c.cond === "number" ? s.exit?.[c.cond] : undefined;
      return !exit || exit.kind !== "confirm" || isPersonConfirm(exit);
    });
  });
}

/**
 * The runs waiting on a person, as items of 待我处理: why, the task, its flow and the stations —
 * one item for each thing of a run waiting (`personWaits`); the first is the run's own id. Dry runs left out.
 */
export function waitingItems(runs: RunSummary[], views: ReadonlyMap<string, RunView> = new Map()): WaitingItem[] {
  return runs.flatMap((r) => {
    const view = views.get(r.id) ?? null;
    const phase = phaseOf(view ? { phase: view.phase, status: view.record.status } : r);
    const stations = phase.stations?.length ? phase.stations.join(", ") : null;
    return personWaits(r, view).map((kind, i) => ({
      id: i === 0 ? r.id : `${r.id}#${kind}`,
      kind,
      label: t(`flowui.inbox.${kind}`),
      title: r.title || r.subject || r.id,
      detail: stations && (WAITING_ON_A_PERSON as readonly string[]).includes(kind) ? `${r.flow} · ${stations}` : r.flow,
      project_root: r.project_root ?? null,
      data: r,
    }));
  });
}

/** How many of a project's tasks run, wait and are over; of every project's when `root` is null. */
export function taskCounts(runs: RunSummary[], root: string | null): { running: number; waiting: number; finished: number } {
  const counts = { running: 0, waiting: 0, finished: 0 };
  for (const r of runs) {
    // A child run is part of the task that started it: only what a person started is counted.
    if ((root !== null && !sameRoot(r.project_root, root)) || r.dry || isDryRun(r.id) || r.parent) continue;
    const state = phaseOf(r).state;
    if (state === "waiting") counts.waiting += 1;
    else if (state === "finished" || state === "cancelled") counts.finished += 1;
    else counts.running += 1;
  }
  return counts;
}

/**
 * The tasks of a project among the runs: those of its root, dry runs left out; newest activity
 * first, a child run right under the run it serves.
 */
export function taskRows(runs: RunSummary[], root: string, sessions: ReadonlyMap<string, SessionRef> = new Map()): ItemRow[] {
  const rows = runs
    .filter((r) => sameRoot(r.project_root, root) && !r.dry && !isDryRun(r.id))
    .map((r) => ({ id: r.id, title: r.title || r.subject || r.id, at: activityOf(r), running: runLive(r), session: sessions.get(r.id) ?? null, data: r }))
    .sort((a, b) => (b.at ?? -1) - (a.at ?? -1) || b.id.localeCompare(a.id));
  return nestRuns(rows, (row) => row.id, (row) => row.data.parent).map(({ row }) => row);
}

/** The latest tasks of every project, newest activity first; dry runs and child runs (parts of a task) left out. */
export function recentTaskRows(runs: RunSummary[], limit = 8): ItemRow[] {
  return runs
    .filter((r) => !r.dry && !isDryRun(r.id) && !r.parent)
    .map((r) => ({ id: r.id, title: r.title || r.subject || r.id, at: activityOf(r), running: runLive(r), data: r }))
    .sort((a, b) => (b.at ?? -1) - (a.at ?? -1) || b.id.localeCompare(a.id))
    .slice(0, limit);
}

/**
 * The runs as the `runs` topic last said them, followed while someone listens — the projects
 * tree reads a project's rows on each draw, and this is what it reads from. The main sessions
 * the rows' bodies come to know are kept too, so a row is marked current while its session is open.
 */
export class ProjectTasks {
  private runs: RunSummary[] = [];
  private readonly sessions = new Map<string, SessionRef>();
  private readonly listeners = new Set<() => void>();
  private off: (() => void) | null = null;
  /** The views of the runs still going, followed while someone listens: what waits on a person in them. */
  private readonly views = new Map<string, RunView>();
  private readonly following = new Map<string, () => void>();

  /**
   * @param registry where the rows' badges from other packages are (`flow.task.badge`); none, none drawn.
   */
  constructor(
    private readonly host: HostApi,
    readonly module: string,
    readonly registry: Registry | null = null,
  ) {}

  readonly subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    if (!this.off) {
      this.off = this.host.subscribe(runsTopic(this.module), {}, (value) => {
        this.runs = runsOf(value);
        this.follow();
        this.changed();
      });
    }
    return () => {
      this.listeners.delete(fn);
      if (!this.listeners.size) {
        this.off?.();
        this.off = null;
        for (const off of this.following.values()) off();
        this.following.clear();
        this.views.clear();
      }
    };
  };

  /** Follow the `run {run}` topic of each run still going (topics are counted by the host: a drawn row shares it); let the others go. */
  private follow(): void {
    const live = new Set(this.runs.filter((r) => runLive(r) && !r.dry && !isDryRun(r.id)).map((r) => r.id));
    for (const [run, off] of this.following) {
      if (live.has(run)) continue;
      off();
      this.following.delete(run);
      this.views.delete(run);
    }
    for (const run of live) {
      if (this.following.has(run)) continue;
      this.following.set(
        run,
        this.host.subscribe(runTopic(this.module), { run }, (value) => {
          if (!value || typeof value !== "object" || !(value as RunView).record) return;
          this.views.set(run, value as RunView);
          this.changed();
        }),
      );
    }
  }

  all(): RunSummary[] {
    return this.runs;
  }

  /** What waits on a person among the runs, as 待我处理's items. */
  waiting(): WaitingItem[] {
    return waitingItems(this.runs, this.views);
  }

  rows(root: string): ItemRow[] {
    return taskRows(this.runs, root, this.sessions);
  }

  /** A row's body learnt the run's main session: rows say it from now on. */
  learned(run: string, session: SessionRef | null): void {
    if (!session) return;
    const known = this.sessions.get(run);
    if (known && known.instance === session.instance && known.sessionId === session.sessionId) return;
    this.sessions.set(run, session);
    this.changed();
  }

  private changed(): void {
    for (const fn of [...this.listeners]) fn();
  }
}

/* ── the row ──────────────────────────────────────────────────────────── */

/** A task on its row: the flow's title, its state, where it is, and a clock when a schedule started it. */
export function TaskRow({ run, module, tasks }: { run: RunSummary; module: string; tasks: ProjectTasks }) {
  const t = useT();
  const defs = useDefs(module);
  const view = useRunView(module, run.id);
  const main = mainSessionOf(view?.record);
  useEffect(() => tasks.learned(run.id, main), [tasks, run.id, main?.instance, main?.sessionId]);
  const phase = phaseOf(view ? { phase: view.phase, status: view.record.status } : run);
  const step = taskStep(view);
  const flow = defs.list.find((d) => d.name === run.flow)?.title || run.flow;
  const scheduled = run.trigger?.kind === "schedule";
  const branch = run.worktree?.branch ?? null;
  return (
    <>
      {runLive(run) ? <span className="live" /> : null}
      <span className="tt name hx-flow-task-title" title={`${run.title || run.subject || run.id} · ${flow}`} data-parent={run.parent ?? undefined}>
        {run.parent ? (
          <span className="hx-flow-child-mark" aria-label={t("flowui.runs.childOf", { run: run.parent })}>
            ↳
          </span>
        ) : null}
        {run.title || run.subject || run.id}
      </span>
      <span className="meta hx-flow-task-meta" data-testid="task-meta" data-phase={phase.state} data-step={step ? `${step.k}/${step.n}` : undefined}>
        <span className="hx-flow-task-flow">{flow}</span>
        <PhaseBadge phase={phase} />
        {step ? <span className="hx-flow-task-step">{t("flowui.task.step", { k: step.k, n: step.n })}</span> : null}
        {view?.record.pace === "step" ? (
          <span className="hx-flow-task-step" data-testid="task-pace" title={t("flowui.pace.stepHint")}>
            {t("flowui.pace.step")}
          </span>
        ) : null}
        {branch ? (
          <span className="hx-flow-task-branch" data-testid="task-branch" data-outcome={run.worktree?.outcome?.kind ?? undefined} title={t("flowui.task.inWorktree", { branch })}>
            {branch}
          </span>
        ) : null}
        {/* Badges about time: the clock of one a schedule started; the other packages' (`flow.task.badge`) after it. */}
        <span className="hx-flow-task-badges" data-testid="task-badges">
          {scheduled ? (
            <svg className="glyph hx-flow-task-clock" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" aria-label={t("flowui.task.scheduled")} role="img">
              <circle cx="12" cy="12" r="8.5" />
              <path d="M12 7.5V12l3 2" />
            </svg>
          ) : null}
          {tasks.registry ? <TaskBadges registry={tasks.registry} run={run} /> : null}
        </span>
      </span>
    </>
  );
}

/* ── opening a task ───────────────────────────────────────────────────── */

/** `flow.get {run}` until the run has its main session, or `tries` reads have passed. */
export async function awaitMain(host: HostApi, module: string, run: string, tries = 30, every = 500): Promise<SessionRef | null> {
  for (let i = 0; i < tries; i++) {
    try {
      const main = mainSessionOf((await host.call<RunView>(methodName(module, "get"), { run }))?.record);
      if (main) return main;
    } catch {
      return null;
    }
    await new Promise((resolve) => setTimeout(resolve, every));
  }
  return null;
}

/**
 * Enter a task from the flow's side: the flow's interface space brought to the front with the
 * run's main session in the middle, the panel beside the conversation closed (the right column's
 * 流程 tab shows the run), and that tab opened on it. A run just started has its main session a
 * moment later: waited for.
 */
export async function enterTask(host: HostApi, r: Registry, space: FlowSpace, run: string, flow: string): Promise<void> {
  const here = host.spaces.current();
  const from = r.at("space").find((c) => c.id === here);
  let title = here;
  try {
    title = from?.title() ?? here;
  } catch {
    // A space whose title fails is named by its id.
  }
  await space.state.enter(flow, run, { from: from ? { space: from.id, title } : undefined });
  space.state.closeDetail();
  const main = await awaitMain(host, space.module, run);
  if (!main) return;
  await openMain(host, main, run);
}

/**
 * Open a task where it is: a run whose main session is shown in a space (`shown_in`, the
 * module exposed it there) opens that session in the middle of the space in front — the projects
 * space, like any session of the project — with the 流程 tab in the right column; the shell takes
 * the session to a space that lists it when the front one does not. One shown nowhere else is
 * entered from the flow's side (`enterTask`).
 */
export async function openTask(host: HostApi, r: Registry, space: FlowSpace, run: string, flow: string): Promise<void> {
  let shown: string | null = null;
  try {
    shown = (await host.call<RunView>(methodName(space.module, "get"), { run }))?.record?.shown_in ?? null;
  } catch {
    shown = null;
  }
  if (!shown) return enterTask(host, r, space, run, flow);
  const main = await awaitMain(host, space.module, run);
  if (!main) return;
  await openMain(host, main, run);
}

/** The main session in the middle, unless it is already, and the 流程 tab on the run. */
async function openMain(host: HostApi, main: SessionRef, run: string): Promise<void> {
  const open = host.session.current();
  if (!open || open.sessionId !== main.sessionId || open.instance !== main.instance) {
    try {
      await host.session.open(main);
    } catch {
      return;
    }
  }
  try {
    host.sidebar.openTab(TASK_TAB_KIND, { params: { run } });
  } catch {
    // No session open after all (gone between the answer and now): the middle says so.
  }
}

/* ── the registration ─────────────────────────────────────────────────── */

/**
 * The kind `flow.task` of `harnix-app.project.items`: registered when the projects space defines
 * the point, dropped quietly when nothing does (a product without the Harnix app). `space` answers
 * the flow space once it is registered — after this, when the flows are a space of their own.
 */
export function registerTaskItems(r: Registry, host: HostApi, module: string, space: () => FlowSpace | null, owner: string): ProjectTasks {
  const tasks = new ProjectTasks(host, module, r);
  const flowOf = (row: ItemRow) => (row.data as RunSummary | undefined)?.flow ?? "";
  // The new-task dialog for a project: its trust (what will not run), and a bundle's triage taken to the flows' conversation there.
  const taskOptions = (context: ItemContext): NewTaskOptions => ({
    root: context.root,
    space: context.space,
    runs: () => tasks.all(),
    registry: r,
    trust: context.trust,
    onTriage: async (triage, draft) => {
      const view = space();
      if (!view) return;
      try {
        await triageInProject(host, r, view, context.root, triage, draft);
      } catch (e) {
        host.shell.notice(errorText(e), "error");
      }
    },
  });
  r.register(
    PROJECT_ITEMS,
    {
      id: TASK_KIND,
      title: () => t("flowui.task.kind"),
      rows: (root: string) => tasks.rows(root),
      subscribe: tasks.subscribe,
      render: (row: ItemRow) => <TaskRow run={row.data as RunSummary} module={module} tasks={tasks} />,
      open: async (row: ItemRow) => {
        const view = space();
        if (view) await openTask(host, r, view, row.id, flowOf(row));
      },
      // The task from the flow's side: its space on the run, the flow's context in the left column.
      menu: (row: ItemRow): MenuItem[] => [
        {
          id: "flow.task.enter",
          icon: "fork",
          label: t("flowui.task.openInFlow"),
          run: async () => {
            const view = space();
            if (view) await enterTask(host, r, view, row.id, flowOf(row));
          },
        },
      ],
      // The flows' conversation, working in the project: what it creates is saved there.
      projectMenu: (context: ItemContext): MenuItem[] => (getAdvanced() ? [authorMenuItem(host, r, space, context)] : []),
      create: {
        label: () => t("flowui.task.new"),
        icon: "fork",
        run: (context: ItemContext) =>
          newTaskDialog(host, module, taskOptions(context), async (run, flow) => {
            const view = space();
            if (view) await openTask(host, r, view, run, flow);
          }),
      },
    },
    owner,
    { orElse: () => undefined },
  );
  // What waits on a person among the runs, beside the hub's asks in the Harnix app's list.
  r.register(
    INBOX,
    {
      id: "flow.waiting",
      items: () => tasks.waiting(),
      subscribe: tasks.subscribe,
      open: async (item: WaitingItem) => {
        const view = space();
        const run = item.data as RunSummary | undefined;
        if (view) await openTask(host, r, view, run?.id ?? item.id, run?.flow ?? "");
      },
    },
    owner,
    { orElse: () => undefined },
  );
  // The project's tasks on its overview, between its conversations and its recent changes.
  r.register(
    PROJECT_PANELS,
    {
      id: "flow.tasks",
      order: 30,
      title: () => t("flowui.task.kind"),
      render: (context: ItemContext) => (
        <TasksPanel
          tasks={tasks}
          module={module}
          root={context.root}
          open={async (run) => {
            const view = space();
            if (view) await openTask(host, r, view, run.id, run.flow);
          }}
          create={() =>
            newTaskDialog(host, module, taskOptions(context), async (run, flow) => {
              const view = space();
              if (view) await openTask(host, r, view, run, flow);
            })
          }
        />
      ),
    },
    owner,
    { orElse: () => undefined },
  );
  // The latest tasks of every project on the home page, beside the recent sessions.
  r.register(
    HOME_PANELS,
    {
      id: "flow.tasks",
      order: 40,
      title: () => t("flowui.home.tasks"),
      render: () => (
        <RecentTasks
          tasks={tasks}
          module={module}
          open={async (run) => {
            const view = space();
            if (view) await openTask(host, r, view, run.id, run.flow);
          }}
        />
      ),
    },
    owner,
    { orElse: () => undefined },
  );
  return tasks;
}

/** The runs, as the `runs` topic last said them, while a component is drawn. */
function useRuns(tasks: ProjectTasks): RunSummary[] {
  return useSyncExternalStore(tasks.subscribe, () => tasks.all());
}

/** A project's tasks on its overview: how many run, wait and are over; the latest few, each opening; "新任务". */
export function TasksPanel({ tasks, module, root, open, create }: { tasks: ProjectTasks; module: string; root: string; open(run: RunSummary): void | Promise<void>; create(): void | Promise<void> }) {
  const t = useT();
  const runs = useRuns(tasks);
  const rows = taskRows(runs, root).slice(0, 5);
  const counts = taskCounts(runs, root);
  return (
    <div className="hx-flow-tasks-panel" data-testid="overview-tasks">
      {rows.length ? (
        <>
          <div className="hx-flow-tasks-counts" data-testid="overview-tasks-counts" data-running={counts.running} data-waiting={counts.waiting} data-finished={counts.finished}>
            {t("flowui.panel.counts", counts)}
          </div>
          {rows.map((row) => (
            <button type="button" key={row.id} className="hx-flow-tasks-row" data-testid="overview-task" data-run={row.id} onClick={() => void open(row.data as RunSummary)}>
              <TaskRow run={row.data as RunSummary} module={module} tasks={tasks} />
            </button>
          ))}
        </>
      ) : (
        <div className="hx-flow-tasks-none">{t("flowui.panel.none")}</div>
      )}
      <Button variant="ghost" size="sm" data-testid="overview-task-new" onClick={() => void create()}>
        {t("flowui.task.new")}
      </Button>
    </div>
  );
}

function basename(path: string): string {
  return path.replace(/\/+$/, "").split("/").pop() || path;
}

/** Every project's tasks on the home page: how many run, wait and are over; the latest few, each opening, with its project. */
export function RecentTasks({ tasks, module, open }: { tasks: ProjectTasks; module: string; open(run: RunSummary): void | Promise<void> }) {
  const t = useT();
  const runs = useRuns(tasks);
  const rows = recentTaskRows(runs);
  const counts = taskCounts(runs, null);
  if (!rows.length) return <div className="hx-flow-tasks-none" data-testid="home-tasks">{t("flowui.home.none")}</div>;
  return (
    <div className="hx-flow-tasks-panel" data-testid="home-tasks">
      <div className="hx-flow-tasks-counts" data-testid="home-tasks-counts" data-running={counts.running} data-waiting={counts.waiting} data-finished={counts.finished}>
        {t("flowui.panel.counts", counts)}
      </div>
      {rows.map((row) => {
        const run = row.data as RunSummary;
        return (
          <button type="button" key={row.id} className="hx-flow-tasks-row" data-testid="home-task" data-run={row.id} onClick={() => void open(run)}>
            <TaskRow run={run} module={module} tasks={tasks} />
            {run.project_root ? (
              <span className="hx-flow-task-project" title={run.project_root}>
                {basename(run.project_root)}
              </span>
            ) : null}
          </button>
        );
      })}
    </div>
  );
}
