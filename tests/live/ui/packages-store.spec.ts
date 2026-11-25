/**
 * Settings → Applications in the browser, against the mock store (`../api/packages-store.ts`): the
 * catalog offers the showcase; "Install" shows what it asks for — a modal over the settings, every
 * capability a sentence — and installs nothing until the disclosure's own button is pressed; installed, it is listed as countersigned by the store with
 * its switches; switched off and on; updated, with only what the new version adds shown and asked
 * for; taken back to an older version only by name, disclosed as a downgrade; uninstalled, gone
 * from the list and back on offer.
 */

import type { Page } from "@playwright/test";
import { rmSync } from "node:fs";

import { type Backend, connect, expect, test, topology } from "@harnix/testkit";

import { SHOWCASE_ID } from "../api/packages-host";
import { type MockStore, appsTestApp, mockStore, startStore } from "../api/packages-store";
import { open, openSettings, settingsSection, watchConsole } from "./page";

const TAGS = { tag: ["@feature:packages-store", "@layer:ui"] };

let store: MockStore;
let backend: Backend;

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  test.setTimeout(600_000);
  appsTestApp();
  store = mockStore();
  backend = await startStore(store, { topologies: process.env.HARNIX_TOPOLOGY ? [topology()] : undefined });
});
test.afterAll(async () => {
  await backend?.dispose();
  if (store) rmSync(store.dir, { recursive: true, force: true });
});

async function applications(page: Page): Promise<void> {
  await openSettings(page);
  await settingsSection(page, "extensions").click();
  await expect(page.getByTestId("settings-page")).toBeVisible();
}

/** The shell's dialog the disclosure is drawn in: its title, what it asks for, its buttons. */
const disclosureDialog = (page: Page) => page.getByRole("dialog").filter({ has: page.getByTestId("package-disclosure") });

const listed = async () => {
  const api = await connect(backend, { topology: topology() });
  try {
    return (await api.call("packages.list")).packages as any[];
  } finally {
    api.close();
  }
};

test("the store's application is installed through its disclosure, and only through it", TAGS, async ({ page }) => {
  const errors = watchConsole(page);
  await open(page, backend.url);
  await applications(page);
  const offered = page.locator(`[data-testid="package-offered"][data-package="${SHOWCASE_ID}"]`);
  await expect(offered).toContainText("Showcase");
  await expect(offered).toContainText("0.2.0");
  await expect(page.getByTestId("package-installed")).toHaveCount(0);

  await offered.getByTestId("package-install").click();
  const disclosure = disclosureDialog(page);
  await expect(disclosure).toBeVisible();
  // The shell's dialog over the settings, every capability a sentence; the focus in it, not on "Install".
  await expect(disclosure).toHaveAttribute("aria-modal", "true");
  await expect(disclosure.locator(":focus")).toHaveCount(1);
  await expect(disclosure.getByTestId("package-consent")).not.toBeFocused();
  await expect(disclosure).toContainText(/Showcase 0\.2\.0/);
  await expect(disclosure.locator('[data-capability="net"]').first()).toContainText(/Reach the host|访问主机/);
  await expect(disclosure.locator('[data-capability="calls"]', { hasText: "sessions.status" })).toContainText(/Watch the topic|订阅主题/);
  await expect(disclosure.locator('[data-capability="fs"]')).toContainText(/project, without changing it|项目（只读）/);
  // Where its secret comes from, and what its pages can do, said plainly.
  await expect(disclosure.locator('[data-capability="env"]').first()).toContainText(/secret your profile gives it|profile 给它的秘密/);
  await expect(disclosure.locator('[data-capability="frames"]')).toContainText(/navigates away is taken down|自己导航走的会被撤下/);
  // What it is told through the shell's own views is a line of its own too.
  await expect(disclosure.locator('[data-capability="inline"]', { hasText: "/showcase" })).toContainText(/Be told what is typed|得知为这个命令输入的内容/);
  await expect(disclosure.locator('[data-inline="tool_row"]')).toHaveCount(2);
  await expect(disclosure).toContainText(/Countersigned by the store|商店已副署/);
  for (const capability of ["net", "env", "storage_mb", "fs", "ui", "agent"]) {
    await expect(disclosure.locator(`[data-capability="${capability}"]`).first(), capability).toBeVisible();
  }
  await expect(disclosure).toContainText("SHOWCASE_EXTRA");
  await expect(disclosure).toContainText("api.example.com");
  // Shown, and nothing installed.
  expect(await listed()).toEqual([]);
  // Escape closes it, and only it: the settings stay.
  await page.keyboard.press("Escape");
  await expect(disclosure).toHaveCount(0);
  await expect(page.getByTestId("settings-page")).toBeVisible();
  // Cancelled: still nothing.
  await offered.getByTestId("package-install").click();
  await disclosure.getByRole("button", { name: /Cancel|取消/ }).click();
  await expect(disclosure).toHaveCount(0);
  expect(await listed()).toEqual([]);

  await offered.getByTestId("package-install").click();
  await page.getByTestId("package-consent").click();
  const installed = page.locator(`[data-testid="package-installed"][data-package="${SHOWCASE_ID}"]`);
  await expect(installed).toBeVisible({ timeout: 30_000 });
  await expect(installed).toHaveAttribute("data-trust", "store");
  await expect(installed).toHaveAttribute("data-version", "0.2.0");
  await expect(installed).toContainText(/Countersigned by the store|商店已副署/);
  await expect(installed.locator('[data-capability="env"]', { hasText: "SHOWCASE_EXTRA" })).toBeVisible();
  await expect(offered).toContainText(/Installed \(0\.2\.0\)|已安装（0\.2\.0）/);
  expect((await listed())[0]).toMatchObject({ id: SHOWCASE_ID, version: "0.2.0", trust: "store" });
  expect(errors).toEqual([]);
});

test("switched off and on from its row", TAGS, async ({ page }) => {
  await open(page, backend.url);
  await applications(page);
  const installed = page.locator(`[data-testid="package-installed"][data-package="${SHOWCASE_ID}"]`);
  await installed.getByTestId("package-toggle").click();
  await expect(installed.getByTestId("package-toggle")).toHaveText(/Enable|启用/);
  expect((await listed())[0].enabled).toBe(false);
  await installed.getByTestId("package-toggle").click();
  await expect(installed.getByTestId("package-toggle")).toHaveText(/Disable|停用/);
  expect((await listed())[0]).toMatchObject({ enabled: true, runtime: { state: "running" } });
});

test("an update shows only what it adds, and waits for its own consent", TAGS, async ({ page }) => {
  // From 0.1.0, installed (and consented to) by a client: the page only updates it.
  const api = await connect(backend, { topology: topology() });
  try {
    await api.call("packages.uninstall", { id: SHOWCASE_ID });
    const asked = await api.call("packages.install", { id: SHOWCASE_ID, version: "0.1.0" });
    await api.call("packages.install", { id: SHOWCASE_ID, version: "0.1.0", consent: asked.digest });
  } finally {
    api.close();
  }
  await open(page, backend.url);
  await applications(page);
  const installed = page.locator(`[data-testid="package-installed"][data-package="${SHOWCASE_ID}"]`);
  await expect(installed).toHaveAttribute("data-version", "0.1.0");
  await expect(installed.getByTestId("package-update")).toContainText("0.2.0");
  await installed.getByTestId("package-update").click();
  const disclosure = disclosureDialog(page);
  await expect(disclosure).toContainText(/0\.1\.0.*0\.2\.0/);
  // What 0.1.0 already had is not asked for again.
  await expect(disclosure.locator("[data-capability]")).toHaveCount(3);
  await expect(disclosure.locator('[data-capability="env"]')).toContainText("SHOWCASE_EXTRA");
  await expect(disclosure.locator('[data-capability="net"]')).toContainText("api.example.com");
  await expect(disclosure.locator('[data-capability="storage_mb"]')).toContainText("2 MB");
  await expect(disclosure.locator('[data-capability="fs"]')).toHaveCount(0);
  // Only what it adds: not the interface, not what the shell draws for it.
  await expect(disclosure.locator("[data-inline]")).toHaveCount(0);
  await expect(disclosure).toContainText(/Everything else it was already granted|已经给过它的其余能力照旧/);
  expect((await listed())[0].version).toBe("0.1.0");
  await page.getByTestId("package-consent").click();
  await expect(installed).toHaveAttribute("data-version", "0.2.0", { timeout: 30_000 });
  expect((await listed())[0]).toMatchObject({ version: "0.2.0", trust: "store" });
});

test("the store's newest older than the installed: going back is named as such, and disclosed as a downgrade", TAGS, async ({ page }) => {
  // 0.2.0 is installed (the test above); the store takes it back, so its newest is 0.1.0.
  expect((await listed())[0].version).toBe("0.2.0");
  const pulled = structuredClone(store.index);
  pulled.packages[0].versions = pulled.packages[0].versions.filter((v: { version: string }) => v.version !== "0.2.0");
  store.write(pulled);
  try {
    await open(page, backend.url);
    await applications(page);
    const installed = page.locator(`[data-testid="package-installed"][data-package="${SHOWCASE_ID}"]`);
    const back = installed.getByTestId("package-update");
    await expect(back).toHaveAttribute("data-direction", "back");
    await expect(back).toContainText(/Go back to 0\.1\.0|回到 0\.1\.0/);
    await back.click();
    const disclosure = disclosureDialog(page);
    // The row that says what going back means, and nothing done until it is consented to.
    await expect(disclosure.getByTestId("package-downgrade")).toContainText(/0\.2\.0 → 0\.1\.0/);
    await expect(disclosure.getByTestId("package-downgrade")).toContainText(/older version|旧版本/);
    expect((await listed())[0].version).toBe("0.2.0");
    await page.getByTestId("package-consent").click();
    await expect(installed).toHaveAttribute("data-version", "0.1.0", { timeout: 30_000 });
    expect((await listed())[0]).toMatchObject({ version: "0.1.0", trust: "store" });
  } finally {
    store.write(store.index);
  }
});

test("uninstalled from its row: gone, and on offer again", TAGS, async ({ page }) => {
  await open(page, backend.url);
  await applications(page);
  await page.locator(`[data-testid="package-installed"][data-package="${SHOWCASE_ID}"]`).getByTestId("package-uninstall").click();
  // Asked in the shell's confirmation over the settings.
  await expect(page.getByTestId("modal").filter({ has: page.getByTestId("confirm") })).toContainText(/Its data goes with it|数据会一起删除/);
  await page.getByTestId("confirm").click();
  await expect(page.getByTestId("package-installed")).toHaveCount(0, { timeout: 30_000 });
  await expect(page.locator(`[data-testid="package-offered"][data-package="${SHOWCASE_ID}"]`).getByTestId("package-install")).toBeVisible();
  expect(await listed()).toEqual([]);
});
