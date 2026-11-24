/**
 * Settings that change something, driven from the page: an engine setting written from the form
 * its declaration draws (Settings · Engine); a risky value confirmed first, a write over settings
 * changed elsewhere kept and reviewed, a permission rule added from its editor (Settings ·
 * Permissions); the sandbox's and the network's fields (Settings · Sandbox, Network and web); a
 * model provider added, edited, made the default and deleted (Settings · Models), an MCP server
 * added, edited with its secret kept, switched off and on and removed (Settings · MCP), and a
 * paired device revoked (Settings · Devices).
 *
 * On a backend of its own: the providers are the instance's settings, and another suite's sessions
 * should not route through one this suite made up.
 */

import type { Page } from "@playwright/test";
import { type Backend, expect, launchFor, startHarnix, test } from "@harnix/testkit";

import { open, openSettings, settingsSection } from "./page";

const TAGS = { tag: ["@feature:settings", "@layer:ui"] };
const AUTHZ = { tag: ["@feature:authz", "@layer:ui"] };

let backend: Backend;

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  backend = await startHarnix(launchFor("replay"));
});
test.afterAll(async () => { await backend?.dispose(); });

async function section(page: Page, id: string): Promise<void> {
  await openSettings(page);
  await settingsSection(page, id).click();
}

/** What the engine's settings say about providers, read the way the page reads them. */
const providers = (page: Page) =>
  page.evaluate(async () => {
    const { app } = (window as any).harnix;
    const described = await app.call("settings.describe", {});
    // As the page reads them: the rows, and the routing order, whose first is the default.
    const rows = described.providers ?? {};
    return { ...rows, default_provider: rows.order?.[0] ?? null };
  });

/** A field as `settings.describe` says it, read the way the page reads it. */
const field = (page: Page, key: string) =>
  page.evaluate(async (key) => {
    const { app } = (window as any).harnix;
    const described = await app.call("settings.describe", {});
    return described.fields.find((f: { key: string }) => f.key === key);
  }, key);

/** Written behind the page's back, as another tab or a hand edit would. */
const writeElsewhere = (page: Page, changes: Record<string, unknown>) =>
  page.evaluate(async (changes) => {
    await (window as any).harnix.app.call("settings.write", { tier: "global", changes });
  }, changes);

test("an engine setting is written from its form into the tier chosen, then cleared", TAGS, async ({ page }) => {
  await open(page, backend.url);
  await section(page, "engine");
  const memory = page.getByTestId("settings-memory.enabled");
  await expect(memory).toBeVisible();
  const was = await memory.isChecked();
  await memory.click();
  await expect.poll(async () => (await field(page, "memory.enabled")).tiers.global).toBe(!was);
  // Set in this tier now: the row says so, and can give it back.
  await expect(page.locator('[data-setting="memory.enabled"]')).toContainText(/Set in this tier|在这一层设置了/);
  await page.getByTestId("settings-memory.enabled-clear").click();
  await expect.poll(async () => (await field(page, "memory.enabled")).tiers.global).toBeNull();
});

test("full access is confirmed before it is written", TAGS, async ({ page }) => {
  await open(page, backend.url);
  await section(page, "permissions");
  const mode = page.getByTestId("settings-permissions.mode");
  await mode.selectOption("bypassPermissions");
  const risk = page.getByTestId("settings-risk");
  await expect(risk).toBeVisible();
  // It says what full access lets happen, and what still holds.
  await expect(risk).toContainText(/deny rules included|包括 deny/);
  // Called off: nothing is written.
  await risk.getByTestId("settings-risk-cancel").click();
  await expect(risk).toHaveCount(0);
  expect((await field(page, "permissions.mode")).tiers.global).toBeNull();
  // Confirmed, once the risk is acknowledged.
  await mode.selectOption("bypassPermissions");
  await expect(page.getByTestId("settings-risk-confirm")).toBeDisabled();
  await page.getByTestId("settings-risk-ack").check();
  await page.getByTestId("settings-risk-confirm").click();
  await expect.poll(async () => (await field(page, "permissions.mode")).tiers.global).toBe("bypassPermissions");
  await page.getByTestId("settings-permissions.mode-clear").click();
  await expect.poll(async () => (await field(page, "permissions.mode")).tiers.global).toBeNull();
});

test("a change made over settings changed elsewhere is kept, reviewed and then written", TAGS, async ({ page }) => {
  await open(page, backend.url);
  await section(page, "permissions");
  const widen = page.getByTestId("settings-permissions.client_may_loosen");
  await expect(widen).toBeVisible();
  const was = await widen.isChecked();
  // The page read the settings; then they change behind it.
  await writeElsewhere(page, { "permissions.mode": "plan" });
  try {
    await widen.click();
    await expect(page.getByTestId("settings-conflict")).toBeVisible();
    expect((await field(page, "permissions.client_may_loosen")).tiers.global, "written over settings it did not read").toBeNull();
    await page.getByTestId("settings-conflict-keep").click();
    await expect(page.getByTestId("settings-review")).toBeVisible();
    // Mine over theirs: the kept change is shown as a draft, and the one made elsewhere is there.
    await expect(page.locator('[data-setting="permissions.client_may_loosen"]').first()).toHaveAttribute("data-state", "draft");
    await expect(page.getByTestId("settings-permissions.mode")).toHaveValue("plan");
    await page.getByTestId("settings-review-save").click();
    await expect.poll(async () => (await field(page, "permissions.client_may_loosen")).tiers.global).toBe(!was);
    expect((await field(page, "permissions.mode")).tiers.global).toBe("plan");
  } finally {
    await writeElsewhere(page, { "permissions.client_may_loosen": null, "permissions.mode": null });
  }
});

test("a permission rule is added to its list as a line, and one the engine cannot match is refused", TAGS, async ({ page }) => {
  await open(page, backend.url);
  await section(page, "permissions");
  const deny = page.getByTestId("settings-permissions.deny");
  await expect(deny).toBeVisible();
  try {
    // One rule a line, as the engine writes it: the pattern inside the tool's parentheses.
    await deny.fill("Bash(git push:*)");
    await deny.blur();
    await expect.poll(async () => (await field(page, "permissions.deny")).tiers.global).toEqual(["Bash(git push:*)"]);

    // A wildcard in a tool's name matches nothing in the engine: said at the line, not written.
    const again = page.getByTestId("settings-permissions.deny");
    await again.fill("Bash(git push:*)\nmcp__github__*");
    await again.blur();
    await expect(page.locator('[data-setting="permissions.deny"]').getByTestId("setting-problem")).toContainText(/wildcard|通配符/);
    expect((await field(page, "permissions.deny")).tiers.global).toEqual(["Bash(git push:*)"]);
  } finally {
    await writeElsewhere(page, { "permissions.deny": null });
  }
});

test("the sandbox's and the network's fields are drawn from their declarations and written", TAGS, async ({ page }) => {
  await open(page, backend.url);
  await section(page, "sandbox");
  const mode = page.getByTestId("settings-sandbox.network.mode");
  await expect(mode).toBeVisible();
  // Options by their names, not the engine's words.
  await expect(mode.locator("option", { hasText: /No network|禁止联网/ })).toHaveCount(1);
  await expect(page.getByTestId("settings-files.read_dirs")).toBeVisible();
  await expect(page.getByTestId("settings-sandbox.require")).toBeVisible();

  // Settings is still open (a dialog over the page): the next section from its own list.
  await settingsSection(page, "network").click();
  await expect(page.getByTestId("settings-app.system_proxy")).toBeVisible();
  const domains = page.getByTestId("settings-web.allowed_domains");
  try {
    await domains.fill("example.com\nexample.org");
    await domains.blur();
    await expect.poll(async () => (await field(page, "web.allowed_domains")).tiers.global).toEqual(["example.com", "example.org"]);
  } finally {
    await writeElsewhere(page, { "web.allowed_domains": null });
  }
  // The web's routes are with the other routes: not drawn here, the section sends a reader there.
  await expect(page.getByTestId("settings-model.tasks.web_search")).toHaveCount(0);
  await page.getByTestId("settings-web-routes").click();
  await expect(page.getByTestId("settings-model.tasks.web_search")).toBeVisible();
  await expect(page.getByTestId("settings-model.tasks.web_fetch")).toBeVisible();
});

test("a provider is added, edited, made the default and deleted from Settings · Models", TAGS, async ({ page }) => {
  await open(page, backend.url);
  await section(page, "models");
  const list = page.getByTestId("providers");

  // Add one: the key is written, and never shown back.
  await list.getByTestId("provider-add").click();
  const form = page.getByTestId("provider-form");
  await form.getByTestId("provider-provider_id").fill("first");
  await form.getByTestId("provider-type-anthropic").click();
  await form.getByTestId("provider-base_url").fill("http://127.0.0.1:9/");
  await form.getByTestId("provider-api_key").fill("sk-live-test-first");
  await form.getByTestId("provider-strong").fill("model-one");
  await form.getByTestId("provider-save").click();
  const first = list.locator('[data-provider="first"]');
  await expect(first).toBeVisible();
  await expect(first).toContainText("model-one");
  await expect(page.getByTestId("settings-page")).not.toContainText("sk-live-test-first");
  expect(((await providers(page)).providers as any[]).find((p) => p.id === "first").tiers.strong).toBe("model-one");

  // Edit it: the key is kept when the field is left empty.
  await first.getByTestId("provider-edit").click();
  await page.getByTestId("provider-form").getByTestId("provider-strong").fill("model-two");
  await page.getByTestId("provider-form").getByTestId("provider-save").click();
  await expect(first).toContainText("model-two");
  const edited = ((await providers(page)).providers as any[]).find((p) => p.id === "first");
  expect(edited.tiers.strong).toBe("model-two");
  expect(edited.key_saved, "the key survived an edit that left it empty").toBe(true);

  // A second one, then make it the default.
  await list.getByTestId("provider-add").click();
  await page.getByTestId("provider-form").getByTestId("provider-provider_id").fill("second");
  // With a key: the engine tries a provider before it is written, and one with no key does not route.
  await page.getByTestId("provider-form").getByTestId("provider-api_key").fill("sk-live-test-second");
  await page.getByTestId("provider-form").getByTestId("provider-strong").fill("model-three");
  await page.getByTestId("provider-form").getByTestId("provider-save").click();
  const second = list.locator('[data-provider="second"]');
  await expect(second).toBeVisible();
  await second.getByTestId("provider-default").click();
  await expect(second).toHaveAttribute("data-state", "default");
  await expect(first).not.toHaveAttribute("data-state", "default");
  expect((await providers(page)).default_provider).toBe("second");

  // Delete asks once more on the same button; then it is gone.
  await first.getByTestId("provider-delete").click();
  await expect(first).toBeVisible();
  await first.getByTestId("provider-delete").click();
  await expect(first).toHaveCount(0);
  expect(((await providers(page)).providers as any[]).map((p) => p.id)).toEqual(["second"]);
});

/** The MCP servers as `settings.mcp.list` says them, read the way the page reads them. */
const mcpServers = (page: Page) =>
  page.evaluate(async () => (await (window as any).harnix.app.call("settings.mcp.list", {})).servers as any[]);

test("an MCP server is added, edited with its secret kept, switched off and on, reconnected, and removed after asking", TAGS, async ({ page }) => {
  await open(page, backend.url);
  await section(page, "mcp");
  const list = page.getByTestId("mcp-servers");
  await list.getByTestId("mcp-add").click();
  const form = page.getByTestId("mcp-form");
  await form.getByTestId("mcp-tier").selectOption("global");
  await form.getByTestId("mcp-name").fill("live-ui");
  await form.getByTestId("mcp-transport-stdio").click();
  // A command that is not there: the engine tries it and says it failed, with why.
  await form.getByTestId("mcp-command").fill("/nonexistent/harnix-live-mcp-server");
  await form.getByTestId("mcp-args").fill("--first");
  await form.getByTestId("mcp-env-add").click();
  await form.getByTestId("mcp-env-name").fill("TOKEN");
  await form.getByTestId("mcp-env-value").fill("sk-live-ui-secret-0123456789");
  await form.getByTestId("mcp-save").click();
  const card = list.locator('[data-mcp="live-ui"][data-tier="global"]');
  await expect(card).toBeVisible();
  await expect(card).toHaveAttribute("data-state", "failed", { timeout: 20_000 });
  await expect(card.getByTestId("mcp-error")).not.toBeEmpty();
  await expect(page.getByTestId("settings-page")).not.toContainText("sk-live-ui-secret");

  // Edited: the value it was given is kept without the page ever having it.
  await card.getByTestId("mcp-edit").click();
  const edit = page.getByTestId("mcp-form");
  await expect(edit.getByTestId("mcp-env-mode")).toHaveValue("keep");
  await edit.getByTestId("mcp-args").fill("--second");
  await edit.getByTestId("mcp-save").click();
  await expect(card).toContainText("--second");
  const edited = (await mcpServers(page)).find((s) => s.name === "live-ui");
  expect(edited.args).toEqual(["--second"]);
  expect(edited.env.TOKEN.masked).toBe("***6789");

  // Which (project, scene) the statuses are of is said above the servers.
  await expect(list.getByTestId("mcp-pair")).not.toBeEmpty();

  // Off, then on again: off, it stays in its tier and can still be edited, not reconnected.
  await card.getByTestId("mcp-toggle").click();
  await expect(card).toHaveAttribute("data-state", "off");
  await expect(card.getByTestId("mcp-edit")).toBeVisible();
  await expect(card.getByTestId("mcp-reconnect")).toHaveCount(0);
  expect((await mcpServers(page)).find((s) => s.name === "live-ui").enabled).toBe(false);
  await card.getByTestId("mcp-toggle").click();
  await expect(card).not.toHaveAttribute("data-state", "off");
  // Connected again alone: the engine says it failed again, with why.
  await card.getByTestId("mcp-reconnect").click();
  await expect(card).toHaveAttribute("data-state", "failed", { timeout: 20_000 });

  // Removed only once it is confirmed.
  await card.getByTestId("mcp-remove").click();
  await page.getByTestId("confirm-cancel").click();
  await expect(card).toBeVisible();
  await card.getByTestId("mcp-remove").click();
  await page.getByTestId("confirm").click();
  await expect(card).toHaveCount(0);
  expect((await mcpServers(page)).some((s) => s.name === "live-ui")).toBe(false);
});

test("a paired device is listed in Settings · Devices and revoked from there", AUTHZ, async ({ page }) => {
  await open(page, backend.url);
  const device = await page.evaluate(async () => {
    const { app } = (window as any).harnix;
    const grant = await app.call("devices.pair.begin", { label: "the test laptop" });
    const paired = await app.call("devices.pair.complete", { code: grant.code, public_key: "dGVzdC1rZXk=" });
    return paired.device.id as string;
  });
  await section(page, "devices");
  await expect(page.getByTestId("settings-page")).toContainText("the test laptop");
  const revoke = page.locator(`[data-testid="device-revoke"][data-device="${device}"]`);
  // It asks first: dismissed, nothing happens.
  await revoke.click();
  await page.getByTestId("confirm-cancel").click();
  await expect(revoke).toBeVisible();
  await revoke.click();
  await page.getByTestId("confirm").click();
  await expect(revoke).toHaveCount(0);
  const listed = await page.evaluate(async () => (await (window as any).harnix.app.call("devices.list", {})).devices);
  expect(listed.some((d: any) => d.id === device)).toBe(false);
});

// general & display
test("the display preferences apply at once, survive a reload, and go back to their defaults", TAGS, async ({ page }) => {
  await open(page, backend.url);
  await section(page, "general");
  const size = () => page.evaluate(() => getComputedStyle(document.body).fontSize);
  expect(await size()).toBe("14px");
  const input = page.getByTestId("settings-fontSize");
  await input.fill("17");
  await input.blur();
  await expect.poll(size).toBe("17px");
  await page.getByTestId("settings-fontBody").fill("Georgia, serif");
  await page.getByTestId("settings-fontBody").blur();
  await expect.poll(() => page.evaluate(() => getComputedStyle(document.body).fontFamily)).toContain("Georgia");
  await page.reload();
  await expect.poll(size).toBe("17px");
  await section(page, "general");
  await page.getByTestId("settings-fontSize-default").click();
  await page.getByTestId("settings-fontBody-default").click();
  await expect.poll(size).toBe("14px");
  await expect.poll(() => page.evaluate(() => getComputedStyle(document.body).fontFamily)).not.toContain("Georgia");
});

test("the settings file of each tier is named, with a way to copy its path", TAGS, async ({ page }) => {
  await open(page, backend.url);
  await section(page, "engine");
  await expect(page.getByTestId("settings-file-global")).toContainText("settings.json");
  await expect(page.getByTestId("settings-file-copy-global")).toBeVisible();
});

test("the language chosen is the engine's too, and given back with the choice of the system's", TAGS, async ({ page }) => {
  await open(page, backend.url);
  await section(page, "general");
  await page.getByTestId("settings-language").selectOption("zh-CN");
  await expect.poll(async () => (await field(page, "prompt.language")).tiers.global).toBe("zh-CN");
  await page.getByTestId("settings-language").selectOption("auto");
  await expect.poll(async () => (await field(page, "prompt.language")).tiers.global).toBeNull();
});

// privacy & advanced
test("telemetry is explained and off, and its switch writes the global tier", TAGS, async ({ page }) => {
  await open(page, backend.url);
  await section(page, "privacy");
  await expect(page.getByTestId("privacy-explain")).toBeVisible();
  const flag = page.getByTestId("settings-telemetry.enabled");
  await expect(flag).not.toBeChecked();
  await flag.click();
  await expect.poll(async () => (await field(page, "telemetry.enabled")).tiers.global).toBe(true);
  await flag.click();
  await expect.poll(async () => (await field(page, "telemetry.enabled")).tiers.global).toBe(false);
});

test("the advanced section shows what the engine runs with, its source and the file to edit, and nothing to change", TAGS, async ({ page }) => {
  await open(page, backend.url);
  await section(page, "advanced");
  const shown = page.getByTestId("advanced");
  await expect(shown).toBeVisible();
  for (const key of ["compaction", "execution", "hooks_config", "team", "checkpoints"]) {
    await expect(page.getByTestId(`settings-${key}`)).toBeVisible();
  }
  await expect(shown.locator("input, select")).toHaveCount(0);
  await expect(page.getByTestId("settings-file-global")).toContainText("settings.json");
});
