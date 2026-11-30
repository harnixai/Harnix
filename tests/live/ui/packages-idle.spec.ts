/**
 * An on-demand application's backend hibernating, in the browser: the settings' diagnostics say so
 * (harnix-app.md §12.1) — not a fault, its backend asleep — and a call wakes it, which the block shows too. The
 * showcase made on-demand in the test, on the apps-enabled test application, which idles such a
 * backend for four seconds here (`HARNIX_TESTAPP_APP_IDLE_MS`): long enough for the block, which
 * is pushed each change of state, to see it awake in between.
 */

import { rmSync } from "node:fs";
import { join } from "node:path";

import { type Backend, connect, expect, scratchDir, test, topology } from "@harnix/testkit";

import { installFile, SHOWCASE_ID, showcasePackage, startApps, variant } from "../api/packages-host";
import { appsTestApp } from "../api/packages-store";
import { diagnosticsBlock, open, watchConsole } from "./page";

const TAGS = { tag: ["@feature:packages-idle", "@layer:ui"] };

let backend: Backend;
let scratch: string;

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  test.setTimeout(600_000);
  showcasePackage();
  scratch = scratchDir("hx-idle-ui-");
  const path = variant(join(scratch, "idle.hxext"), (e) => {
    const manifest = e.get("harnix-ext.toml")!.toString().replace("watch_sessions = true", "watch_sessions = false");
    e.set("harnix-ext.toml", Buffer.from(`${manifest}\n[backend]\nresident = "on-demand"\n`));
  });
  backend = await startApps({
    bin: appsTestApp(),
    env: { HARNIX_TESTAPP_APP_IDLE_MS: "4000" },
    topologies: process.env.HARNIX_TOPOLOGY ? [topology()] : undefined,
  });
  const api = await connect(backend, { topology: topology() });
  try {
    await installFile(api, { path });
  } finally {
    api.close();
  }
});
test.afterAll(async () => {
  await backend?.dispose();
  if (scratch) rmSync(scratch, { recursive: true, force: true });
});

test("the diagnostics' packages block shows a hibernating backend, and a call waking it", TAGS, async ({ page }) => {
  const errors = watchConsole(page);
  await open(page, backend.url);
  const block = await diagnosticsBlock(page, "packages.runtime");
  const row = block.locator(`[data-testid="packages-runtime-row"][data-package="${SHOWCASE_ID}"]`);
  await expect(row).toHaveAttribute("data-state", "hibernating", { timeout: 20_000 });
  await expect(row.locator('[data-field="state"]')).toHaveText(/Hibernating|休眠中/);
  await expect(row.locator('[data-field="backend"]')).toHaveText(/Asleep|休眠/);

  const api = await connect(backend, { topology: topology() });
  try {
    await api.call(`${SHOWCASE_ID}.state`);
  } finally {
    api.close();
  }
  await expect(row).toHaveAttribute("data-state", "running", { timeout: 10_000 });
  await expect(row.locator('[data-field="backend"]')).toHaveText(/Up|运行中/);
  expect(errors).toEqual([]);
});
