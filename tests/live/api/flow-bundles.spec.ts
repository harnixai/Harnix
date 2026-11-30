/**
 * The bundles the Harnix app offers out of the box (xforge, xreport) and what a person does with a
 * bundle's runs beyond a station's own hands: its listing, a command's help, a project's checkup,
 * a gate tried once, a run switched to another flow of its bundle, gone to, run again, and the
 * archives of a project's runs.
 *
 * Nothing here calls a model: the runs start with `pace: step`, which holds every station for a
 * person, and are cancelled before any of their sessions would start.
 */

import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { type Backend, type TestClient, connect, expect, launchFor, startHarnix, test } from "@harnix/testkit";

const TAGS = { tag: ["@feature:flow", "@layer:api"] };
const INVALID = -32602;
const REFUSED = -31000;

let backend: Backend;
let api: TestClient;
let project: string;
let workspace: string;

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  backend = await startHarnix(launchFor("replay"));
});
test.afterAll(async () => { await backend?.dispose(); });
test.beforeEach(async () => {
  api = await connect(backend);
  // A git repository with one commit, added as a project (untrusted, as every project starts).
  project = realpathSync(mkdtempSync(join(tmpdir(), "harnix-bundles-")));
  const git = (...args: string[]) => execFileSync("git", ["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", ...args], { cwd: project, stdio: "pipe" });
  git("init", "-q", "-b", "main");
  writeFileSync(join(project, "README.md"), "a project\n");
  git("add", "-A");
  git("commit", "-q", "-m", "first");
  workspace = (await api.call("harnix-app.workspaces.create", { path: project, title: "bundles" })).workspace.id;
});
test.afterEach(async () => {
  await api.call("harnix-app.projects.trust", { project_root: project, trusted: false }).catch(() => undefined);
  await api.call("harnix-app.workspaces.remove", { id: workspace }).catch(() => undefined);
  api.close();
  rmSync(project, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
});

const trust = async () => {
  expect((await api.call("harnix-app.projects.trust", { project_root: project, trusted: true })).trust).toBe("trusted");
};

test("the built-in bundles are on offer with their flows, commands and route; a command's help says what it does and runs nothing", TAGS, async () => {
  const bundles = await api.call("flow.bundles", { project });
  const by = Object.fromEntries(bundles.map((b: any) => [b.name, b]));
  expect(Object.keys(by).sort()).toEqual(["xforge", "xreport"]);
  expect(by.xforge).toMatchObject({ origin: "builtin", unmet: [], start: { route: ["quick", "solid", "major"], triage: "triage" } });
  expect(by.xforge.flows.map((f: any) => f.name)).toEqual(expect.arrayContaining(["xforge/quick", "xforge/solid", "xforge/major"]));
  expect(by.xforge.commands.map((c: any) => c.name)).toEqual(expect.arrayContaining(["xspec", "xledger"]));
  expect(by.xreport.flows.map((f: any) => f.name)).toEqual(["xreport"]);

  const help = await api.call("flow.command", { command: "xforge:xspec", args: ["help"], project_root: project });
  expect(help.text).toContain("xspec list");
  expect(help.written).toEqual([]);
  // A command is for a run or a project: with neither it is refused, saying so.
  const nowhere = await api.refused("flow.command", { command: "xforge:xspec", args: ["help"] });
  expect(nowhere?.code).toBe(REFUSED);
  expect(nowhere?.message).toContain("say which");
});

test("a project's checkup says, bundle by bundle, what it lacks: first that it is not trusted", TAGS, async () => {
  const untrusted = await api.call("flow.doctor", { project_root: project, bundle: "xforge" });
  expect(untrusted.bundles.map((b: any) => b.bundle)).toEqual(["xforge"]);
  const findings = untrusted.bundles[0].findings;
  expect(findings[0]).toMatchObject({ level: "warn", message: expect.stringContaining("not trusted") });
  // The bundle's own script read the project too: what its governance lacks, with where it goes.
  expect(untrusted.bundles[0].script).toBe("scripts/doctor.js");
  expect(findings.some((f: any) => f.path === ".harnix/governance/verify.sh")).toBe(true);

  await trust();
  const trusted = await api.call("flow.doctor", { project_root: project, bundle: "xforge" });
  expect(trusted.bundles[0].findings.some((f: any) => /not trusted/.test(f.message))).toBe(false);
  // Only read: nothing was written in the project.
  expect(existsSync(join(project, ".harnix", "governance"))).toBe(false);
});

test("a gate tried once is judged as a run would judge it, nothing recorded; a command gate runs only once the project is trusted", TAGS, async () => {
  const gate = "name: tried\nkind: command\ncommand: echo tried here\n";
  const before = await api.call("flow.gate_try", { project_root: project, text: gate });
  expect(before).toMatchObject({ tried: true, verdict: "error", summary: expect.stringContaining("is not trusted: its command gates do not run") });

  await trust();
  const after = await api.call("flow.gate_try", { project_root: project, text: gate });
  expect(after).toMatchObject({ tried: true, verdict: "pass", judged: project, log: "tried here\n" });
  expect(await api.call("flow.list", { project })).toEqual([]);

  const unread = await api.refused("flow.gate_try", { project_root: project, text: "name: tried\nkind: nonsense\n" });
  expect(unread?.code).toBe(INVALID);
  expect(unread?.message).toContain("the gate does not read");
});

test("a bundle's run held at its first station is switched to another flow of its bundle, gone to, and run again once over", TAGS, async () => {
  await trust();
  const started = await api.call("flow.start", { flow: "xforge/solid", subject: "a change", inputs: { title: "a change", risk: "medium" }, project_root: project, pace: "step" });
  expect(started).toMatchObject({ flow: "xforge/solid", pace: "step" });
  const run = started.run as string;
  const held = (await api.call("flow.get", { run })).record;
  expect(held.stations.lines.status).toBe("held");

  // Not one that starts where the run is: quick starts at `propose`.
  const wrong = await api.refused("flow.switch", { run, to: "quick", inputs: { risk: "low" }, reason: "smaller" });
  expect(wrong?.code).toBe(INVALID);
  expect(wrong?.message).toContain("does not start at station lines");
  // major does, with the input it needs changed.
  expect(await api.call("flow.switch", { run, to: "major", inputs: { risk: "high" }, reason: "it touches the interface" })).toEqual({ run, from: "xforge/solid", to: "xforge/major" });
  const switched = (await api.call("flow.get", { run })).record;
  expect(switched.flow).toBe("xforge/major");
  expect(switched.inputs).toMatchObject({ title: "a change", risk: "high" });
  expect(switched.stations.lines.status).toBe("held");

  // Going to a station not reached yet does nothing, saying what it waits for; to the held one, releases it.
  const ahead = await api.call("flow.goto", { run, station: "propose" });
  expect(ahead).toMatchObject({ did: "nothing", text: expect.stringContaining("release it first") });
  expect(await api.call("flow.goto", { run, station: "lines" })).toMatchObject({ run, station: "lines", did: "release" });
  await api.call("flow.cancel", { run, reason: "seen enough" });

  // Over, it runs again as it was: the flow it was switched to, its inputs, its project, its pace.
  const again = await api.call("flow.rerun", { run });
  expect(again.from).toBe(run);
  const rec = (await api.call("flow.get", { run: again.run })).record;
  expect(rec).toMatchObject({ flow: "xforge/major", project_root: project, pace: "step", inputs: { title: "a change", risk: "high" } });
  // Not a run still going.
  const going = await api.refused("flow.rerun", { run: again.run });
  expect(going?.code).toBe(INVALID);
  expect(going?.message).toContain("is not over");
  await api.call("flow.cancel", { run: again.run, reason: "seen enough" });
});

test("a project's archives: none before a run is archived, and a directory is checked against its record and the ledger, changing nothing", TAGS, async () => {
  expect(await api.call("flow.archive.list", { project_root: project })).toEqual([]);
  // A directory with no record is not an archive.
  const none = await api.refused("flow.archive.verify", { dir: project });
  expect(none?.code).toBe(INVALID);
  expect(none?.message).toContain("is not an archive");
  // One with a record no run's ledger lists: said so, and nothing in it is checked.
  const dir = join(project, "harnix", "xforge", "archive", "unlisted");
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "record.json"), "{}");
  expect(await api.call("flow.archive.verify", { dir })).toMatchObject({ dir, run: null, unlisted: true, record: "no_ledger", problems: [] });
  expect(await api.call("flow.archive.list", { project_root: project })).toEqual([]);
});
