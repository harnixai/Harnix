/**
 * A plugin's flow pack in the flow space (harnix-app.md §11, harnix-ext.md §23): an Agix plugin
 * whose `plugin.toml` names a pack in `[x-harnix-flows]` (`api/plugin-flows.ts`) has its flow
 * listed among the others, badged with the plugin's name — "Plugin: acme-flows", "插件：acme-flows"
 * in Chinese — and opened like any flow, read-only.
 */

import { rmSync } from "node:fs";

import { type Backend, connect, expect, launchFor, scratchDir, sleep, startHarnix, test } from "@harnix/testkit";

import { PLUGIN, PLUGIN_FLOW, installPlugin, pluginZip } from "../api/plugin-flows";
import { open, openFlow, toFlows, watchConsole } from "./page";

const TAGS = { tag: ["@feature:flow", "@layer:ui"] };

let backend: Backend;
let scratch = "";

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  scratch = scratchDir("hx-plugin-flows-");
  backend = await startHarnix(launchFor("replay"));
  const api = await connect(backend);
  try {
    await installPlugin(api, backend, pluginZip(scratch));
    // The flow extension reads the plugins again when the flows are read: once the list has the
    // pack's flow, the topic the page subscribes to has it too.
    const deadline = Date.now() + 20_000;
    while (!(await api.call("flow.defs")).some((d: any) => d.name === PLUGIN_FLOW)) {
      if (Date.now() > deadline) throw new Error("the plugin's flow was never offered");
      await sleep(250);
    }
  } finally {
    api.close();
  }
});
test.afterAll(async () => {
  await backend?.dispose();
  if (scratch) rmSync(scratch, { recursive: true, force: true });
});

const row = (page: import("@playwright/test").Page) => page.locator(`#details [data-testid="flow-def-${PLUGIN_FLOW}"]`);
const badge = (page: import("@playwright/test").Page) => page.locator(`#details [data-testid="flow-def-origin-${PLUGIN_FLOW}"]`);

test("the plugin's flow is listed among the flows, badged with the plugin's name", TAGS, async ({ page }) => {
  const errors = watchConsole(page);
  await open(page, backend.url);
  await toFlows(page);
  await expect(row(page)).toBeVisible({ timeout: 15_000 });
  await expect(row(page)).toHaveAttribute("data-origin", "plugin");
  await expect(badge(page)).toHaveText(`Plugin: ${PLUGIN}`);
  // Beside the built-in example, which says it is built in.
  await expect(page.locator('#details [data-testid="flow-def-example-review"]')).toBeVisible();
  expect(errors).toEqual([]);
});

test("in Chinese the badge reads 插件：<名>", TAGS, async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("harnix.locale", "zh-CN"));
  await open(page, backend.url);
  await toFlows(page);
  await expect(badge(page)).toHaveText(`插件：${PLUGIN}`, { timeout: 15_000 });
});

test("opened, the plugin's flow is shown like any other: its conversation in the middle, its details beside", TAGS, async ({ page }) => {
  const errors = watchConsole(page);
  await open(page, backend.url);
  await openFlow(page, PLUGIN_FLOW);
  await expect(page.locator('#secondary [data-testid="flow-detail"]')).toContainText("A greeting from a plugin");
  expect(errors).toEqual([]);
});
