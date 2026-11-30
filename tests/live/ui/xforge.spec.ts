/**
 * xforge, the bundle the Harnix app offers out of the box, as a person meets it in the interface
 * (harnix-app.md §11): its head in the flows list with its flows under it and its section in a flow's
 * details; a task started from a project by the bundle's name, which its route sends to quick; the
 * confirmation buttons of its stations; the warning `lines` writes when the review line is the build
 * line's model; and a bundle command typed on a run.
 *
 * Nothing here calls a model: the real runs start with `pace: step` and are cancelled before any of
 * their sessions would start, and the confirmations are a dry run's, whose tasks are mocked.
 */

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import type { Page } from "@playwright/test";
import { type Backend, expect, launchFor, startHarnix, test } from "@harnix/testkit";

import { open, openFlow, openRun, spaceEntry, toFlows, watchConsole } from "./page";

const TAGS = { tag: ["@feature:flow", "@layer:ui"] };

let backend: Backend;

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  backend = await startHarnix(launchFor("replay"));
});
test.afterAll(async () => { await backend?.dispose(); });

/** A method called from the page, as the interface calls it; a refusal thrown with its message. */
async function call(page: Page, method: string, params: unknown): Promise<any> {
  const r = await page.evaluate(async ({ method, params }) => {
    try {
      return { ok: await (window as any).harnix.app.call(method, params) };
    } catch (e: any) {
      return { error: `${method}: ${e?.message ?? JSON.stringify(e)}` };
    }
  }, { method, params });
  if ("error" in r) throw new Error(r.error);
  return r.ok;
}

/** A project of this product, trusted (its bundle's gates and commands run). */
async function project(page: Page, name: string): Promise<string> {
  const { path } = await call(page, "harnix-app.projects.create", { name: `${name}-${Date.now()}` });
  await call(page, "harnix-app.projects.trust", { project_root: path, trusted: true });
  await page.evaluate(() => (window as any).harnix.app.refreshSessions());
  return path as string;
}

const node = (page: Page, station: string) => page.getByTestId(`flow-node-${station}`);
const panel = (page: Page) => page.locator('#secondary [data-testid="flow-station-panel"]');

/** A station's panel open on its run tab. */
async function station(page: Page, id: string): Promise<void> {
  const showing = (await panel(page).count()) ? await panel(page).getAttribute("data-station") : null;
  if (showing !== id) await node(page, id).click();
  await expect(panel(page)).toHaveAttribute("data-station", id);
  const runTab = panel(page).getByTestId("flow-tab-run");
  if ((await runTab.getAttribute("aria-selected")) !== "true") await runTab.click();
}

test("the flows list has xforge's head with its flows under it; a flow of it shows the bundle: its route and its commands", TAGS, async ({ page }) => {
  const errors = watchConsole(page);
  await open(page, backend.url);
  await toFlows(page);
  const head = page.locator('#details [data-testid="flow-bundle-head-xforge"]');
  await expect(head).toBeVisible();
  await expect(head).toContainText("xforge");
  for (const flow of ["xforge/quick", "xforge/solid", "xforge/major"]) {
    await expect(page.locator(`#details [data-testid="flow-def-${flow}"]`)).toHaveAttribute("data-origin", "builtin");
  }

  await openFlow(page, "xforge/quick");
  const bundle = page.locator('#secondary [data-testid="flow-bundle-xforge"]');
  await expect(bundle).toBeVisible();
  await expect(bundle.getByTestId("flow-bundle-start")).toContainText("quick → solid → major");
  await expect(bundle.getByTestId("flow-bundle-settings")).toContainText("governance/xforge.yaml");
  await expect(bundle.getByTestId("flow-command-xspec")).toBeVisible();
  expect(errors).toEqual([]);
});

test("a project's new task started by the bundle's name with risk low is a run of quick", TAGS, async ({ page }) => {
  const errors = watchConsole(page);
  await open(page, backend.url);
  const name = `xforge-task-${Date.now()}`;
  const { path } = await call(page, "harnix-app.projects.create", { name });
  await call(page, "harnix-app.projects.trust", { project_root: path, trusted: true });
  await page.evaluate(() => (window as any).harnix.app.refreshSessions());
  await spaceEntry(page, "projects").click();
  const row = page.getByTestId("projects").locator("[data-project]", { hasText: name });
  const more = page.getByTestId("projects").locator(":scope > .more-rows");
  await expect(row.or(more).first()).toBeVisible();
  if (!(await row.count())) await more.click();
  if ((await row.getAttribute("data-open")) !== "true") await row.getByRole("treeitem", { level: 1 }).click();
  await row.getByTestId("project-new").click();
  await page.locator('[data-testid="host-menu"] [data-item="item:flow.task"]').click();

  // The bundle picked: its inputs are the route's, and the start waits until they are filled.
  await page.getByTestId("task-bundle-xforge").click();
  await expect(page.getByTestId("task-bundle-xforge")).toHaveAttribute("aria-pressed", "true");
  await page.getByTestId("task-input-title").locator("input").fill("truncate");
  await page.getByTestId("task-input-risk").locator("select").selectOption("low");
  await page.getByTestId("task-subject").fill("给 textkit 加 truncate");
  // A station at a time, so nothing is asked of a model here.
  await page.getByTestId("task-step").check();
  await page.getByTestId("task-start").click();
  await expect(page.locator("#modal")).toHaveCount(0);

  const tab = page.getByTestId("flow-task-tab");
  await expect(tab).toHaveAttribute("data-run", /^xforge\.quick-/, { timeout: 15_000 });
  const run = (await tab.getAttribute("data-run"))!;
  const record = (await call(page, "flow.get", { run })).record;
  expect(record).toMatchObject({ flow: "xforge/quick", project_root: path, pace: "step", inputs: { title: "truncate", risk: "low" } });
  await call(page, "flow.cancel", { run, reason: "seen it start" });
  expect(errors).toEqual([]);
});

test("a dry run of quick waits at its confirmations, each with its button: confirmed, it goes on to the acceptance and finishes", TAGS, async ({ page }) => {
  const errors = watchConsole(page);
  await open(page, backend.url);
  await openFlow(page, "xforge/quick");
  await page.getByTestId("flow-dry-start").click();
  const detail = page.locator('#secondary [data-testid="flow-run-detail"]');
  await expect(detail).toHaveAttribute("data-run", /^dry-/);
  await page.getByTestId("flow-dry-run").click();
  await expect(page.getByTestId("flow-dry-last")).toHaveAttribute("data-pending", "0");

  // The proposal's confirmations are asked for when their gate gives no facts (none in a dry run).
  await expect(node(page, "propose")).toHaveAttribute("data-status", "working");
  await station(page, "propose");
  await expect(panel(page).getByTestId("flow-confirm")).toBeEnabled();
  await expect(panel(page).getByTestId("flow-reject")).toBeEnabled();
  await panel(page).getByTestId("flow-confirm").click();
  await expect(node(page, "propose")).toHaveAttribute("data-status", "passed");

  await page.getByTestId("flow-dry-run").click();
  await expect(node(page, "verify")).toHaveAttribute("data-status", "working");
  await station(page, "verify");
  await panel(page).getByTestId("flow-confirm").click();
  await expect(node(page, "verify")).toHaveAttribute("data-status", "passed");
  // A run being driven carries on after a person's part: the archive's commands are mocked too.
  await expect(node(page, "archive")).toHaveAttribute("data-status", "passed");
  await expect(page.getByTestId("flow-run-phase")).toHaveAttribute("data-phase", "finished", { timeout: 15_000 });
  expect(errors).toEqual([]);
});

test("solid's lines with the review line on the build line's model passes with a warning, shown on the station", TAGS, async ({ page }) => {
  const errors = watchConsole(page);
  await open(page, backend.url);
  const path = await project(page, "xforge-lines");
  const gov = join(path, ".harnix", "governance");
  mkdirSync(gov, { recursive: true });
  writeFileSync(
    join(gov, "xforge.yaml"),
    [
      "lines:",
      "  build: {model: one-model}",
      "  review: {model: one-model}",
      "verify:",
      "  blackbox: {argv: [python3, -m, unittest, discover, -s, tests_blackbox, -q]}",
      "",
    ].join("\n"),
  );
  // solid runs in a worktree of its own: the project is a git repository with a commit.
  const git = (...args: string[]) => execFileSync("git", ["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", ...args], { cwd: path, stdio: "pipe" });
  git("init", "-q", "-b", "main");
  git("add", "-A");
  git("commit", "-q", "--allow-empty", "-m", "base");
  const { run } = await call(page, "flow.start", { flow: "xforge/solid", subject: "a change", inputs: { title: "truncate", risk: "medium" }, project_root: path, pace: "step" });
  await openRun(page, run);
  await expect(node(page, "lines")).toHaveAttribute("data-status", "held");
  await station(page, "lines");
  // Release is under the panel's 更多.
  await panel(page).getByTestId("flow-more").locator("summary").click();
  await panel(page).getByTestId("flow-release").click();
  await expect(node(page, "lines")).toHaveAttribute("data-status", "passed", { timeout: 15_000 });
  await station(page, "lines");
  const counts = panel(page).getByTestId("flow-finding-counts");
  await expect(counts).toHaveAttribute("data-warnings", "1");
  await expect(panel(page)).toContainText("检视线与开发线是同一个模型 one-model");
  await call(page, "flow.cancel", { run, reason: "seen the warning" });
  expect(errors).toEqual([]);
});

test("a bundle command typed on a run: what it only reads is marked, and its answer is shown", TAGS, async ({ page }) => {
  const errors = watchConsole(page);
  await open(page, backend.url);
  const path = await project(page, "xforge-command");
  const { run } = await call(page, "flow.start", { flow: "xforge", subject: "a change", inputs: { title: "truncate", risk: "low" }, project_root: path, pace: "step" });
  await openRun(page, run);
  // The bundle's commands are folded under the run's details.
  await page.locator('#secondary [data-testid="flow-run-details"] > summary').click();
  const commands = page.locator('#secondary [data-testid="flow-bundle-commands"]');
  await expect(commands).toHaveAttribute("data-run", run);
  await commands.getByTestId("flow-command-open-xspec").click();
  const form = commands.getByTestId("flow-command-form-xspec");
  await form.getByTestId("flow-command-args-xspec").fill("help");
  await expect(form.getByTestId("flow-command-reads-xspec")).toHaveAttribute("data-only", "true");
  await form.getByTestId("flow-command-run-xspec").click();
  const answer = commands.getByTestId("flow-command-answer-xspec");
  await expect(answer).toContainText("xspec list");
  await expect(answer).toHaveAttribute("data-written", "0");
  await call(page, "flow.cancel", { run, reason: "seen the command" });
  expect(errors).toEqual([]);
});
