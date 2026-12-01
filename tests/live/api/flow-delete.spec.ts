/**
 * Deleting a run that is over (`flow.run.delete`), in `harnix-testapp`: what it takes away, what it
 * keeps and says why, and what it refuses.
 *
 * - `demo-task` in a project: deleted, the record, history, sessions and process directory go; the
 *   output directory (the deliverables) stays, listed in `kept`.
 * - `demo-task` with `workspace: worktree`, discarded and then deleted: the worktree, its branch
 *   and the process directory are gone, nothing left in `kept` for them.
 * - The same, deleted with its worktree undecided and holding uncommitted changes: the worktree and
 *   its branch are kept with the reason, the run itself is gone.
 * - A run still going is refused, the message naming its phase.
 *
 * Nothing here calls a model besides the replayed `flow-write` of `demo-task`. Its command gate runs
 * only in a trusted project: the runs that are to finish are in a project added and trusted.
 */

import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { type Backend, type TestClient, connect, expect, scratchDir, test } from "@harnix/testkit";

import { startTestApp } from "./testapp";

const TAGS = { tag: ["@feature:flow", "@layer:api"] };
const INVALID = -32602;

type View = { record: any; unmet: Record<string, any[]> };
type Item = { what: string; path?: string; branch?: string; why?: string };
type Deleted = { runs: { run: string; deleted: boolean; removed: Item[]; kept: Item[]; failed: Item[] }[] };

let backend: Backend;
let api: TestClient;
let project: string;
let workspaces: string[] = [];

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  backend = await startTestApp();
});
test.afterAll(async () => { await backend?.dispose(); });
test.beforeEach(async () => {
  api = await connect(backend);
  // Under the tests' scratch root, not the system's temporary directory: on Linux that is `/tmp`, which
  // the engine's sandbox (bwrap) gives each command a fresh one of, and a worktree run's gate, working
  // in the worktree, would not see the run's context in the project's `.harnix/`.
  project = scratchDir("harnix-delete-");
});
test.afterEach(async () => {
  await api?.call("harnix-app.projects.trust", { project_root: project, trusted: false }).catch(() => undefined);
  for (const id of workspaces) await api?.call("harnix-app.workspaces.remove", { id }).catch(() => undefined);
  workspaces = [];
  api?.close();
  rmSync(project, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
});

/** The project added and trusted, as a person does in the projects space: its command gates run. */
async function trust(): Promise<void> {
  const made = await api.call("harnix-app.workspaces.create", { path: project, title: "delete" });
  workspaces.push(made.workspace.id);
  expect((await api.call("harnix-app.projects.trust", { project_root: project, trusted: true })).trust).toBe("trusted");
}

async function start(flow: string, extra: Record<string, unknown> = {}): Promise<string> {
  const { run } = await api.call("flow.start", { flow, subject: "repo", project_root: project, ...extra });
  return run;
}

async function until(run: string, ok: (v: View) => boolean, describe: string): Promise<View> {
  const sub = await api.call("harnix.topics.subscribe", { topic: "flow.run", params: { run } });
  if (sub.value && ok(sub.value)) return sub.value;
  const frame = await api.waitFor(
    (f) => f.method === "harnix.topic" && f.params.topic === "flow.run" && f.params.params?.run === run && ok(f.params.value),
    { timeout: 60_000, describe: `${run}: ${describe}` },
  );
  return frame.params.value;
}

/** The project made a git repository with one commit (`README.md`), its own identity. */
function gitProject(): void {
  const git = (...args: string[]) => execFileSync("git", args, { cwd: project, stdio: "pipe" }).toString().trim();
  git("init", "-q", "-b", "main");
  git("config", "user.name", "T");
  git("config", "user.email", "t@example.com");
  git("config", "commit.gpgsign", "false");
  writeFileSync(join(project, "README.md"), "a project\n");
  git("add", "-A");
  git("commit", "-q", "-m", "first");
}

const gitIn = (dir: string, ...args: string[]) => execFileSync("git", args, { cwd: dir, stdio: "pipe" }).toString().trim();
const whats = (items: Item[]) => items.map((i) => i.what);
const mine = (d: Deleted, run: string) => d.runs.find((r) => r.run === run)!;

test("a finished run is deleted with its record, history and process directory; the deliverables stay, said to be kept", TAGS, async () => {
  await trust();
  const run = await start("demo-task");
  const done = await until(run, (v) => v.record.status === "finished", "the run finishes");
  const out: string = done.record.output_dir;
  const process = join(project, ".harnix", "runs", run);
  expect(existsSync(join(process, "task.json"))).toBe(true);
  expect(existsSync(out)).toBe(true);
  // demo-task writes into the project, not its output directory, and an empty one goes with the
  // run: something delivered there is what is kept.
  writeFileSync(join(out, "report.md"), "delivered\n");

  const deleted: Deleted = await api.call("flow.run.delete", { run });
  const it = mine(deleted, run);
  expect(it, JSON.stringify(deleted)).toMatchObject({ deleted: true, failed: [] });
  expect(whats(it.removed)).toEqual(expect.arrayContaining(["record", "history", "process_dir"]));
  expect(it.removed.find((i) => i.what === "process_dir")?.path).toBe(process);
  expect(it.kept.find((i) => i.what === "output_dir")).toMatchObject({ path: out, why: expect.stringContaining("deliverables") });
  // On disk: the process directory is gone, what the run wrote is not.
  expect(existsSync(process)).toBe(false);
  expect(existsSync(out)).toBe(true);
  expect(readFileSync(join(project, "notes.txt"), "utf8")).toContain("harnix-task-notes");
  // And in the store: the run is not found, not listed.
  expect(await api.refused("flow.get", { run })).toBeTruthy();
  expect((await api.call("flow.list", { project })).some((s: any) => s.id === run)).toBe(false);
});

test("a worktree run discarded and then deleted leaves no worktree, no branch and no process directory", TAGS, async () => {
  gitProject();
  await trust();
  const run = await start("demo-task", { workspace: "worktree" });
  const done = await until(run, (v) => v.record.status === "finished", "the run finishes");
  const wt = done.record.worktree;
  const process = join(project, ".harnix", "runs", run);
  expect((await api.call("flow.worktree.discard", { run })).worktree.outcome.kind).toBe("discarded");
  expect(existsSync(wt.path)).toBe(false);

  const deleted: Deleted = await api.call("flow.run.delete", { run });
  const it = mine(deleted, run);
  expect(it, JSON.stringify(deleted)).toMatchObject({ deleted: true, failed: [] });
  expect(whats(it.removed)).toEqual(expect.arrayContaining(["record", "history", "process_dir"]));
  // Nothing of the worktree is left to keep.
  expect(whats(it.kept).filter((w) => w === "worktree" || w === "branch")).toEqual([]);
  expect(existsSync(wt.path)).toBe(false);
  expect(gitIn(project, "branch", "--list", `harnix/flow/${run}`)).toBe("");
  expect(existsSync(process)).toBe(false);
  expect(existsSync(join(project, "notes.txt"))).toBe(false);
  expect(await api.refused("flow.get", { run })).toBeTruthy();
});

test("a worktree run with uncommitted changes, deleted undecided, keeps its worktree and branch and says why", TAGS, async () => {
  gitProject();
  await trust();
  const run = await start("demo-task", { workspace: "worktree" });
  const done = await until(run, (v) => v.record.status === "finished", "the run finishes");
  const wt = done.record.worktree;
  // notes.txt was written in the worktree and never committed.
  expect(readFileSync(join(wt.path, "notes.txt"), "utf8")).toContain("harnix-task-notes");

  const deleted: Deleted = await api.call("flow.run.delete", { run });
  const it = mine(deleted, run);
  expect(it, JSON.stringify(deleted)).toMatchObject({ deleted: true, failed: [] });
  const kept = it.kept.find((i) => i.what === "worktree");
  expect(kept, JSON.stringify(it.kept)).toMatchObject({ path: wt.path, branch: `harnix/flow/${run}`, why: expect.stringContaining("uncommitted changes") });
  expect(whats(it.removed)).not.toContain("worktree");
  // The work is still there, on its branch; the run is not.
  expect(readFileSync(join(wt.path, "notes.txt"), "utf8")).toContain("harnix-task-notes");
  expect(gitIn(project, "branch", "--list", `harnix/flow/${run}`)).toContain(`harnix/flow/${run}`);
  expect(whats(it.removed)).toEqual(expect.arrayContaining(["record", "history", "process_dir"]));
  expect(await api.refused("flow.get", { run })).toBeTruthy();
});

test("a run that is still going is refused, the message naming its phase; cancelled, it can go", TAGS, async () => {
  await api.call("flow.save", { yaml: "name: waits-for-a-person\nstations: [{id: sign, exit: [{kind: confirm}]}]" });
  try {
    const run = await start("waits-for-a-person");
    await until(run, (v) => v.record.stations.sign?.status === "working", "sign waits");
    const refused = await api.refused("flow.run.delete", { run });
    expect(refused?.code).toBe(INVALID);
    expect(refused?.message).toMatch(new RegExp(`run ${run} is active \\(phase: waiting`));
    // Nothing was taken away.
    expect((await api.call("flow.get", { run })).record.status).toBe("active");
    expect(existsSync(join(project, ".harnix", "runs", run))).toBe(true);

    await api.call("flow.cancel", { run, reason: "done with it" });
    const deleted: Deleted = await api.call("flow.run.delete", { run });
    expect(mine(deleted, run)).toMatchObject({ deleted: true, failed: [] });
  } finally {
    await api.call("flow.delete", { name: "waits-for-a-person" }).catch(() => {});
  }
});
