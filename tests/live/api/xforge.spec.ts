/**
 * xforge, the bundle the Harnix app offers out of the box (crates/flow/packs/xforge, harnix-app.md §11),
 * in projects of a person's: one that has prepared nothing for it, and a copy of `examples/xforge`.
 *
 * Without a model (any mode):
 *
 * - The Harnix app has it mounted: its flows and route are on offer with nothing installed.
 * - An empty project (a git repository of one commit, trusted): a start that names the bundle with
 *   `risk: low` goes to quick and is at its first station; solid stops at its first station, `lines`,
 *   saying what the governance file must declare for two lines (a `blackbox` item of the verify menu)
 *   and where, before anything is asked of a model; written as it says, a new run passes `lines`.
 *
 * Against the real model (`--live`; the main provider, `HARNIX_LIVE_PRIMARY`, CC by default), in a
 * copy of `examples/xforge`, trusted, its governance's `lines` pointed at the models configured here
 * (the main provider's for building and testing, the second provider's for review when it is there):
 *
 * - quick, by the bundle's name with `risk: low`: proposal, work packages, verification; the
 *   verification's 验收 is confirmed by the user (`person:user`), and the change is archived under
 *   `harnix/xforge/archive/` and checked against its record.
 * - solid, with `risk: medium`: the spec side is sealed and confirmed (规格侧定了), two lines in worktrees
 *   of their own join and are confirmed (两路对上了), accepted (验收), archived, and the run's worktree
 *   is merged into the project's branch.
 *
 * Every confirmation the runs wait for is the user's, given here as the person in front of the flow
 * space would (`flow.confirm`); a station that waits on anything else fails the test, saying what.
 * The live runs are on one topology: the client's wire is not what they are about, and a run of
 * solid takes some ten minutes.
 */

import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { type Backend, type TestClient, ROOT, connect, expect, launchFor, sleep, startHarnix, test, topology } from "@harnix/testkit";

import { type LiveProvider, liveProviders, mainProvider, provideModels, secondProvider } from "./models";

const TAGS = { tag: ["@feature:flow", "@layer:api"] };

type View = { record: any; unmet: Record<string, any[]> };

let backend: Backend;
let api: TestClient;
let workspaces: string[] = [];
let dirs: string[] = [];

test.describe.configure({ mode: "serial" });

test.beforeAll(async ({ mode }) => {
  backend = await startHarnix(launchFor(mode));
});
test.afterAll(async () => {
  const last = await connect(backend).catch(() => null);
  if (last) {
    for (const d of dirs) await last.call("harnix-app.projects.trust", { project_root: d, trusted: false }).catch(() => undefined);
    for (const id of workspaces) await last.call("harnix-app.workspaces.remove", { id }).catch(() => undefined);
    last.close();
  }
  await backend?.dispose();
  for (const d of dirs) rmSync(d, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
});
test.beforeEach(async () => {
  api = await connect(backend);
});
test.afterEach(() => api?.close());

const git = (cwd: string, ...args: string[]) =>
  execFileSync("git", ["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", ...args], { cwd, stdio: "pipe" }).toString().trim();

/** A project directory: `from` copied in (or one README), made a git repository of one commit, added and trusted. */
async function project(name: string, from?: string): Promise<string> {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), `harnix-xforge-${name}-`)));
  dirs.push(dir);
  if (from) cpSync(from, dir, { recursive: true });
  else writeFileSync(join(dir, "README.md"), "# app\n");
  git(dir, "init", "-q", "-b", "main");
  git(dir, "add", "-A");
  git(dir, "commit", "-q", "-m", "base");
  workspaces.push((await api.call("harnix-app.workspaces.create", { path: dir, title: `xforge ${name}` })).workspace.id);
  expect((await api.call("harnix-app.projects.trust", { project_root: dir, trusted: true })).trust).toBe("trusted");
  return dir;
}

const view = async (run: string): Promise<View> => api.call("flow.get", { run });

/** Polled until `ok`, or the run is over; `what` says what was waited for. */
async function until(run: string, ok: (v: View) => boolean, what: string, timeout = 30_000): Promise<View> {
  const deadline = Date.now() + timeout;
  for (;;) {
    const v = await view(run);
    if (ok(v)) return v;
    expect(Date.now(), `${run}: ${what}; it is ${v.record.status}: ${JSON.stringify(v.unmet).slice(0, 600)}`).toBeLessThan(deadline);
    await sleep(500);
  }
}

const over = (v: View) => ["finished", "failed", "cancelled"].includes(v.record.status);

test("the Harnix app has xforge mounted: its flows and route, with nothing installed", TAGS, async () => {
  const bundles = await api.call("flow.bundles", {});
  const xforge = bundles.find((b: any) => b.name === "xforge");
  expect(xforge).toMatchObject({ origin: "builtin", start: { route: ["quick", "solid", "major"] } });
  const defs = (await api.call("flow.defs")).filter((d: any) => d.name.startsWith("xforge/"));
  for (const flow of ["xforge/quick", "xforge/solid", "xforge/major"]) {
    expect(defs.find((d: any) => d.name === flow), flow).toMatchObject({ origin: "builtin", valid: true });
  }
});

test("in an empty project, a low risk named to the bundle goes to quick and is at its proposal", TAGS, async () => {
  const dir = await project("empty-quick");
  // Held at each station, so nothing is asked of a model: what matters is that it starts here.
  const started = await api.call("flow.start", { flow: "xforge", subject: "a small change", inputs: { title: "truncate", risk: "low" }, project_root: dir, pace: "step" });
  expect(started.flow).toBe("xforge/quick");
  const v = await until(started.run, (v) => v.record.stations.propose?.status === "held", "the proposal is held for a person");
  expect(v.record.status).toBe("active");
  // On the bundle's defaults: no governance file in the project, and none written by the start.
  expect(v.record.parts?.settings?.governance).toEqual({ spec: true, interface: false });
  expect(existsSync(join(dir, ".harnix", "governance"))).toBe(false);
  await api.call("flow.cancel", { run: started.run, reason: "seen it start" });
});

test("in an empty project, solid stops at lines saying what to declare and where; declared, a new run passes lines", TAGS, async () => {
  const dir = await project("empty-solid");
  const { run } = await api.call("flow.start", { flow: "xforge/solid", subject: "a change", inputs: { title: "truncate", risk: "medium" }, project_root: dir });
  const stopped = await until(run, (v) => v.record.stations.lines.status === "unmet" || over(v), "lines is judged");
  const lines = stopped.record.stations.lines;
  expect(lines.status, JSON.stringify(lines)).toBe("unmet");
  const said = JSON.stringify(lines);
  expect(said).toContain("verify 菜单要声明一项 blackbox");
  expect(said).toContain(".harnix/governance/xforge.yaml");
  // Nothing was asked of a model before it is declared: the proposal has no task yet.
  expect(stopped.record.stations.propose.status).toBe("pending");
  expect(stopped.record.stations.propose.tasks ?? []).toEqual([]);
  await api.call("flow.cancel", { run, reason: "declaring the black-box tests" });

  // Written as it says; a new run reads it (the settings are pinned at the start) and passes lines.
  const gov = join(dir, ".harnix", "governance");
  execFileSync("mkdir", ["-p", gov]);
  writeFileSync(
    join(gov, "xforge.yaml"),
    "verify:\n  blackbox:\n    description: black-box tests\n    argv: [python3, -m, unittest, discover, -s, tests_blackbox, -q]\n",
  );
  const again = (await api.call("flow.start", { flow: "xforge/solid", subject: "a change", inputs: { title: "truncate", risk: "medium" }, project_root: dir, pace: "step" })).run;
  const held = await until(again, (v) => v.record.stations.lines.status === "held", "lines is held for a person");
  await api.call("flow.goto", { run: again, station: "lines" });
  const passed = await until(again, (v) => v.record.stations.lines.status === "passed" || v.record.stations.lines.status === "unmet", "lines is judged");
  expect(passed.record.stations.lines.status, JSON.stringify(passed.record.stations.lines)).toBe("passed");
  expect(held.record.flow).toBe("xforge/solid");
  await api.call("flow.cancel", { run: again, reason: "seen lines pass" });
});

// ── against the real model ───────────────────────────────────────────────────────────────────

/** A copy of examples/xforge with its lines on the models configured on this backend. */
async function example(name: string, build: LiveProvider, review: LiveProvider): Promise<string> {
  const dir = await project(name, join(ROOT, "examples", "xforge"));
  const file = join(dir, ".harnix", "governance", "xforge.yaml");
  const text = readFileSync(file, "utf8").replace(
    /^lines:\n(?: {2}.*\n)+/m,
    `lines:\n  build: {provider: ${build.id}, model: ${build.model}}\n  tests: {provider: ${build.id}, model: ${build.model}}\n  review: {provider: ${review.id}, model: ${review.model}}\n`,
  );
  expect(text, "the example's lines were rewritten").toContain(`build: {provider: ${build.id}`);
  writeFileSync(file, text);
  git(dir, "commit", "-q", "-am", "lines on this machine's models");
  return dir;
}

/** The providers: the main one, and the second for review when it is configured. */
async function models(): Promise<{ build: LiveProvider; review: LiveProvider }> {
  const [m, o] = [mainProvider(), secondProvider()];
  const withSecond = liveProviders()[o] !== null;
  const set = await provideModels(api, withSecond ? [m, o] : [m]);
  return { build: set[m], review: withSecond ? set[o] : set[m] };
}

/**
 * The run driven to its end: every station that waits only on confirmations is confirmed by the
 * user, as the person in front of it would; anything else a station waits on long is a failure,
 * said with what it is. Returns the stations confirmed, in order.
 */
async function drive(run: string, timeout: number): Promise<{ done: View; confirmed: string[] }> {
  const confirmed: string[] = [];
  const deadline = Date.now() + timeout;
  let last = "";
  for (;;) {
    const v = await view(run);
    if (over(v)) return { done: v, confirmed };
    const waiting = Object.entries(v.unmet ?? {}).find(([, exits]) => exits.length > 0 && exits.every((e: any) => e.kind === "confirm"));
    if (waiting) {
      const [station] = waiting;
      const at = v.record.stations[station];
      // Only once its work is in: a confirmation shown while a task still works is not asked yet.
      const working = (at?.tasks ?? []).some((t: any) => t.status === "ready" || t.status === "claimed");
      if (!working) {
        await api.call("flow.confirm", { run, station, pass: true, reason: "looked at it" });
        confirmed.push(station);
        await sleep(1000);
        continue;
      }
    }
    const now = Object.entries(v.record.stations).map(([id, s]: [string, any]) => `${id}:${s.status}`).join(" ");
    if (now !== last) {
      console.log(`${run} ${now}`);
      last = now;
    }
    expect(Date.now(), `${run} did not end: ${now}; ${JSON.stringify(v.unmet).slice(0, 800)}`).toBeLessThan(deadline);
    await sleep(3000);
  }
}

const failure = (v: View) =>
  JSON.stringify(Object.entries(v.record.stations).map(([id, s]: [string, any]) => [id, s.status, s.error ?? s.reason, (s.tasks ?? []).map((t: any) => [t.id, t.status, t.error])])).slice(0, 1500);

test("quick in the example, by the bundle's name: the user accepts the verification, and the change is archived under harnix/xforge/archive/", TAGS, async ({ mode }) => {
  test.skip(mode !== "live", "needs --live: the stations call the real model");
  test.skip(topology() !== "single_duplex", "a real run is behind the wire: once, on single_duplex");
  test.setTimeout(45 * 60_000);
  const { build, review } = await models();
  const dir = await example("quick", build, review);

  const started = await api.call("flow.start", {
    flow: "xforge",
    subject: "给 textkit 加 truncate(text, n)：把文本截到 n 个字符（n 小于 0 时报 ValueError）",
    inputs: { title: "truncate", risk: "low" },
    project_root: dir,
  });
  expect(started.flow).toBe("xforge/quick");
  const { done, confirmed } = await drive(started.run, 40 * 60_000);
  expect(done.record.status, failure(done)).toBe("finished");
  // The verification's acceptance was the user's: one confirmation by the person, at verify.
  expect(confirmed).toContain("verify");
  expect(done.record.stations.verify.confirms, JSON.stringify(done.record.stations.verify)).toContainEqual(expect.objectContaining({ pass: true, by: expect.objectContaining({ id: "user" }) }));

  // The change is in the code and in the baseline, and archived where the bundle says.
  expect(readFileSync(join(dir, "src", "textkit", "__init__.py"), "utf8")).toContain("def truncate");
  const archive = join(dir, "harnix", "xforge", "archive");
  const entries = readdirSync(archive).filter((n) => n.endsWith("-truncate"));
  expect(entries, readdirSync(archive).join(", ")).toHaveLength(1);
  expect(existsSync(join(archive, entries[0]!, "proposal.md"))).toBe(true);
  expect(existsSync(join(archive, entries[0]!, "verification.md"))).toBe(true);
  // Listed among the project's archives and checked against its record and the ledger.
  const listed = await api.call("flow.archive.list", { project_root: dir });
  expect(listed.map((a: any) => a.run)).toContain(started.run);
  const checked = await api.call("flow.archive.verify", { dir: join(archive, entries[0]!) });
  expect(checked, JSON.stringify(checked)).toMatchObject({ run: started.run, problems: [] });
});

test("solid in the example: the spec side sealed and confirmed, two lines joined and confirmed, accepted, archived, and its worktree merged", TAGS, async ({ mode }) => {
  test.skip(mode !== "live", "needs --live: the stations call the real model");
  test.skip(topology() !== "single_duplex", "a real run is behind the wire: once, on single_duplex");
  test.setTimeout(120 * 60_000);
  const { build, review } = await models();
  const dir = await example("solid", build, review);
  const branch = git(dir, "rev-parse", "--abbrev-ref", "HEAD");

  const started = await api.call("flow.start", {
    flow: "xforge",
    subject: "给 textkit 加 truncate(text, n)：把文本截到 n 个字符（n 小于 0 时报 ValueError）",
    inputs: { title: "truncate", risk: "medium" },
    project_root: dir,
  });
  expect(started.flow).toBe("xforge/solid");
  const lines = await until(started.run, (v) => v.record.stations.lines.status !== "pending" && v.record.stations.lines.status !== "working", "lines is judged");
  expect(lines.record.stations.lines.status, JSON.stringify(lines.record.stations.lines)).toBe("passed");

  const { done, confirmed } = await drive(started.run, 110 * 60_000);
  expect(done.record.status, failure(done)).toBe("finished");
  for (const station of ["seal", "join", "accept"]) expect(confirmed, station).toContain(station);
  const archive = join(done.record.worktree?.path ?? dir, "harnix", "xforge", "archive");
  expect(readdirSync(archive).filter((n) => n.endsWith("-truncate")), "archived in the run's worktree").toHaveLength(1);

  // The user's branch was not committed to; merged, it has the change and the archive.
  expect(git(dir, "log", "--format=%s", "-1")).toBe("lines on this machine's models");
  const merged = await api.call("flow.worktree.merge", { run: started.run });
  expect(JSON.stringify(merged)).toContain("merged");
  expect(git(dir, "rev-parse", "--abbrev-ref", "HEAD")).toBe(branch);
  expect(readFileSync(join(dir, "src", "textkit", "__init__.py"), "utf8")).toContain("def truncate");
  expect(readdirSync(join(dir, "harnix", "xforge", "archive")).filter((n) => n.endsWith("-truncate"))).toHaveLength(1);
});
