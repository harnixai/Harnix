/**
 * One extension of all three parts, end to end, against `examples/hello-app` (harnix-ext.md,
 * "一个扩展的三个部分"): the greeter's backend (`app/src/main.rs`), its frontend (`ui/`, compiled
 * into the shell) and its Agent part, an Agix plugin carried in the binary and given to the
 * instance its space runs on (`agent/`).
 *
 *   C → B → A  the greeter's tab asks its backend (`greeter.phrase`), which calls the plugin's
 *              `phrase` function in the open session (`engine.plugin.call`); nothing of it is a turn
 *   person → A `/greet zh Ada` typed in the composer runs the plugin's command (RunExt) without a
 *              model call, its output in the conversation
 *   scope      the plugin is the space's instance's (`source: "host"`), not `main`'s
 *
 * Nothing goes the other way: the plugin calls neither the backend nor Harnix.
 */

import { existsSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { type Backend, ROOT, expect, launchFor, startHarnix, test } from "@harnix/testkit";

import { open, reply, say, spaceEntry, watchConsole } from "./page";

const TAGS = { tag: ["@feature:modules", "@layer:ui"] };

const APP = join(ROOT, "examples", "hello-app");
const BIN = join(APP, "target", "release", "hello-app");
const UI = join(APP, "target", "ui");

let backend: Backend;

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  test.skip(!existsSync(BIN) || !existsSync(join(UI, "index.html")), "examples/hello-app is not built: examples/hello-app/scripts/build.sh");
  backend = await startHarnix(launchFor("replay", { bin: BIN, uiDir: UI }));
});
test.afterAll(async () => { await backend?.dispose(); });

/** In the greeter space, a session of its own open, the greeter's tab in front. */
async function inGreeter(page: Page): Promise<{ instance: string; sessionId: string }> {
  await open(page, backend.url);
  await spaceEntry(page, "greeter").click();
  await expect(page.locator("#main")).toHaveAttribute("data-space", "greeter");
  const key = await page.evaluate(async () => (window as any).harnix.app.create({ options: { recorder: { name: "says-ready" } } }));
  await page.getByTestId("details-toggle").click();
  await page.locator('#details [role="tab"][data-tab="greet"]').click();
  return key;
}

const call = (page: Page, method: string, params: Record<string, unknown>) =>
  page.evaluate(([m, p]) => (window as any).harnix.app.call(m, p), [method, params] as const);

test("the tab asks the backend, which calls its own plugin's function in the open session: no turn, nothing in the conversation", TAGS, async ({ page }) => {
  const errors = watchConsole(page);
  const key = await inGreeter(page);
  expect(key.instance).toBe("space-greeter");
  await page.getByTestId("greet-tab").locator("input").fill("Ada");
  await page.getByTestId("phrase").click();
  await expect(page.getByTestId("phrase-said")).toHaveText("Hello, Ada!");

  // In Chinese, through the same call.
  const zh = await call(page, "greeter.phrase", { instance: key.instance, session_id: key.sessionId, name: "Ada", lang: "zh" });
  expect(zh).toMatchObject({ phrase: "你好，Ada！", lang: "zh", session: key.sessionId, via: "host" });
  // A host's call is no turn and leaves nothing for the model.
  await expect(page.locator('[data-testid="conv-message"]')).toHaveCount(0);
  const history = await call(page, "engine.session.history", { instance: key.instance, session_id: key.sessionId, space: "greeter" });
  expect(JSON.stringify(history.messages ?? [])).not.toContain("Ada");
  expect(errors).toEqual([]);
});

test("a person's /greet runs the plugin's command without a model call, its output in the conversation", TAGS, async ({ page }) => {
  const errors = watchConsole(page);
  await inGreeter(page);
  await say(page, "/greet zh Ada");
  await expect(reply(page)).toContainText("你好，Ada！ (the greeter's plugin)", { timeout: 30_000 });
  expect(errors).toEqual([]);
});

test("the plugin is the space's instance's own, the host's: main has neither its command nor its function", TAGS, async ({ page }) => {
  const key = await inGreeter(page);
  const plugins = (await call(page, "engine.plugin.list", { instance: key.instance, space: "greeter" })).plugins;
  expect(plugins.find((p: any) => p.name === "greeter")).toMatchObject({ source: "host", enabled: true });
  const functions = (await call(page, "engine.plugin.functions", { instance: key.instance, session_id: key.sessionId, space: "greeter" })).functions;
  expect(functions.map((f: any) => f.name)).toEqual(["greeter.phrase"]);
  const commands = (await call(page, "engine.commands.list", { instance: key.instance, session_id: key.sessionId, space: "greeter" })).commands;
  expect(commands.find((c: any) => c.name === "greet")).toMatchObject({ kind: "ext", source: "plugin" });

  const onMain = (await call(page, "engine.plugin.functions", { instance: "main" })).functions;
  expect(onMain.map((f: any) => f.name)).not.toContain("greeter.phrase");
});
