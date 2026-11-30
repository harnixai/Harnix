/**
 * An installed package's interface module in the browser (concept §5.8): the v2 module
 * is imported through the page's import map, registers on the shell's own React, draws its row in
 * the conversation with words from its own language pack — and the page's CSP, which admits the
 * import map by its hash alone, reports nothing. The v1 package beside it changes nothing on the
 * page: its entry is listed as not taking.
 */

import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { type Backend, ROOT, connect, expect, launchFor, startHarnix, test } from "@harnix/testkit";

import { newSession, open, say, watchConsole } from "./page";

const TAGS = { tag: ["@feature:plugins", "@layer:ui"] };

let backend: Backend;

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  backend = await startHarnix(launchFor("replay"));
  const api = await connect(backend);
  try {
    for (const name of ["demo-rows", "demo-rows-v2"]) {
      const zip = readFileSync(join(ROOT, "tests", "fixtures", "packages", `${name}.zip`));
      const grant = await api.call("plugins.upload", { name: `${name}.zip` });
      await fetch(`${backend.url.replace(/\/$/, "")}${grant.url}`, { method: "POST", body: zip });
      await api.call("plugins.install", { path: grant.path, name, version: "1.0.0", checksum: createHash("sha256").update(zip).digest("hex") });
      // Installed disabled, as the engine keeps a new package until the host enables it.
      await api.call("plugins.enable", { name });
    }
  } finally {
    api.close();
  }
});
test.afterAll(async () => { await backend?.dispose(); });

test("package-ui: a v2 module draws its row on the shell's React, and the CSP has nothing to say", TAGS, async ({ page }) => {
  const errors = watchConsole(page);
  const violations: string[] = [];
  page.on("console", (m) => {
    if (/Content Security Policy|Refused to/i.test(m.text())) violations.push(m.text());
  });
  await open(page, backend.url);
  // A plugin's modules register as `plugin:<name>`, so one named like a native extension withdraws nothing of it.
  await expect
    .poll(() => page.evaluate(() => (window as any).harnix.app.registry.at("tool.row").map((c: any) => c.owner)), { timeout: 15_000 })
    .toContain("plugin:demo-rows-v2");
  await newSession(page, "calls-a-tool");
  await say(page, "Use the Bash tool to run exactly: echo harnix-fixture");
  const row = page.getByTestId("demo-row");
  await expect(row).toBeVisible({ timeout: 30_000 });
  await expect(row).toContainText(/demo-rows (v2|第二版)/);
  // Nothing of the v1 package registered.
  const owners = await page.evaluate(() => (window as any).harnix.app.registry.at("tool.row").map((c: any) => c.owner));
  expect(owners).not.toContain("plugin:demo-rows");
  expect(violations).toEqual([]);
  expect(errors).toEqual([]);
});

test("package-ui: the diagnostics show the import map and the CSP that admits it, the extensions section each entry", TAGS, async ({ page }) => {
  await open(page, backend.url);
  await page.getByTestId("avatar").click();
  await page.getByTestId("open-settings").click();
  await page.getByTestId("settings-nav").getByRole("button", { name: /Diagnostics|诊断/ }).click();
  await expect(page.getByTestId("import-map")).toContainText("@harnix/react");
  await expect(page.getByTestId("csp")).toContainText("'sha256-");
  // What each package's entry became is the extensions section's.
  await page.getByTestId("settings-nav").locator('[data-section="extensions"]').click();
  const page_ = page.getByTestId("settings-page");
  await expect(page_).toContainText("demo-rows-v2");
  await expect(page_).toContainText("这一条不生效");
});
