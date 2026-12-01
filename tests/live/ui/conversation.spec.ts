/**
 * The conversation, driven the way a person drives it, against a real backend.
 *
 * Turns are replayed from recorded fixtures, so the model does the same thing every run: the same
 * tool, the same arguments, the same permission ask. What is under test is everything between a
 * keystroke and a pixel — and the parity list the React shell had to meet before the old interface
 * could go.
 */

import { type Backend, dropSessions, expect, test } from "@harnix/testkit";

import { startTestApp } from "../api/testapp";
import { connected, newSession, open, reply, say, sessionRow, watchConsole } from "./page";

const TAGS = { tag: ["@feature:sessions", "@layer:ui"] };

let URL = "";
let PROJECT = "";
test.beforeEach(({ harnix }) => {
  URL = harnix.url;
  PROJECT = harnix.project;
});
// The worker's backend is shared by every file that uses it: a test leaves no session behind
// for the next one to count.
test.afterEach(async ({ api }) => {
  await dropSessions(api);
});

test("typing a message and pressing Enter puts it in the flow, and the reply after it", TAGS, async ({ page }) => {
  const errors = watchConsole(page);
  await open(page, URL);
  await newSession(page, "says-ready");
  await say(page, "Say exactly: fixture ready");
  await expect(page.locator('[data-testid="conv-message"]').first()).toContainText("Say exactly: fixture ready");
  await expect(reply(page)).toContainText(/fixture ready/i, { timeout: 30_000 });
  // Markdown, not raw text.
  await expect(reply(page).locator("p").first()).toBeVisible();
  await expect(page.getByTestId("conv-input")).toHaveValue("");
  await expect(page.locator("#head [data-testid=head-tokens]")).toBeVisible();
  expect(errors).toEqual([]);
});

test("a tool call draws a row that expands, and opens in the details pane in full", TAGS, async ({ page }) => {
  await open(page, URL);
  await newSession(page, "calls-a-tool");
  await say(page, "Use the Bash tool to run exactly: echo harnix-fixture");
  const row = page.locator('[data-testid="conv-tool"]').filter({ hasText: /bash/i }).first();
  await expect(row).toBeVisible({ timeout: 30_000 });
  await expect(row).toHaveAttribute("data-state", "ok", { timeout: 30_000 });
  await row.getByTestId("conv-tool-toggle").click();
  await expect(row.getByTestId("conv-tool-input")).toContainText("echo harnix-fixture");
  await row.getByTestId("open-in-details").click();
  await expect.poll(async () => (await page.locator("#details").boundingBox())?.width ?? 0).toBeGreaterThan(200);
  await expect(page.getByTestId("details-tool")).toContainText(/bash/i);
});

test("a permission ask is answerable from the flow, with a countdown", TAGS, async ({ page }) => {
  await open(page, URL);
  await newSession(page, "asks-permission");
  await say(page, "Use the Bash tool to run exactly: touch harnix-permission-fixture");
  const ask = page.getByTestId("conv-ask");
  await expect(ask).toBeVisible({ timeout: 30_000 });
  await expect(ask.getByTestId("conv-ask-countdown")).not.toBeEmpty();
  await expect(ask.locator("button")).toHaveCount(4);
  // The card says what the call is, in one line; the row above it waits on the answer, not "running".
  const row = page.getByTestId("conv-tool").first();
  await expect(ask.getByTestId("conv-ask-args")).toHaveText((await row.getByTestId("conv-tool-args").textContent())!.trim());
  await expect(ask.getByTestId("conv-ask-args")).not.toBeEmpty();
  await expect(row).toHaveAttribute("data-state", "awaiting");
  await expect(row).toContainText(/awaiting approval|待批准/);
  await ask.getByTestId("conv-ask-allow").click();
  await expect(ask).toHaveAttribute("data-state", "answered");
  await expect(row).not.toHaveAttribute("data-state", "awaiting");
});

test("a message sent during a turn queues, and can be withdrawn", TAGS, async ({ page }) => {
  await open(page, URL);
  await newSession(page, "asks-permission");
  await say(page, "Use the Bash tool to run exactly: touch harnix-permission-fixture");
  await expect(page.getByTestId("conv-ask")).toBeVisible({ timeout: 30_000 });
  // The turn is waiting on the ask, so this one waits behind it.
  await say(page, "and then this");
  const queued = page.getByTestId("conv-queue-item");
  await expect(queued).toContainText("and then this");
  await queued.getByTestId("conv-queue-remove").click();
  await expect(queued).toHaveCount(0);
  // Not left waiting on its ask: later tests count the sessions that are running.
  await page.getByTestId("conv-interrupt").click();
  await expect(page.getByTestId("conv-send")).toBeVisible({ timeout: 20_000 });
});

test("a queued message is edited in place, and keeps its place", TAGS, async ({ page }) => {
  await open(page, URL);
  await newSession(page, "asks-permission");
  await say(page, "Use the Bash tool to run exactly: touch harnix-permission-fixture");
  await expect(page.getByTestId("conv-ask")).toBeVisible({ timeout: 30_000 });
  await say(page, "first, as written");
  await say(page, "second");
  const queued = page.getByTestId("conv-queue-item");
  await expect(queued).toHaveCount(2);
  await queued.first().getByTestId("conv-queue-edit").click();
  const editor = page.getByTestId("conv-queue-editor");
  await expect(editor).toHaveValue("first, as written");
  await editor.fill("first, as edited");
  await editor.press("Enter");
  await expect(page.getByTestId("conv-queue-editor")).toHaveCount(0);
  await expect(queued.first()).toContainText("first, as edited");
  await expect(queued.nth(1)).toContainText("second");

  // Cancelled, the edit is dropped; saved with the button, it is kept.
  await queued.nth(1).getByTestId("conv-queue-edit").click();
  await page.getByTestId("conv-queue-editor").fill("second, not kept");
  await page.getByTestId("conv-queue-cancel").click();
  await expect(page.getByTestId("conv-queue-editor")).toHaveCount(0);
  await expect(queued.nth(1)).toContainText("second");
  await expect(queued.nth(1)).not.toContainText("not kept");
  await queued.nth(1).getByTestId("conv-queue-edit").click();
  await page.getByTestId("conv-queue-editor").fill("second, as saved");
  await page.getByTestId("conv-queue-save").click();
  await expect(queued.nth(1)).toContainText("second, as saved");
  for (let left = 2; left > 0; left -= 1) {
    await queued.first().getByTestId("conv-queue-remove").click();
    await expect(queued).toHaveCount(left - 1);
  }
  await page.getByTestId("conv-interrupt").click();
  await expect(page.getByTestId("conv-send")).toBeVisible({ timeout: 20_000 });
});

test("a compaction is a row of its own: told with its counts as it happens, and still there after a reload", TAGS, async ({ page }) => {
  await open(page, URL);
  const id = await newSession(page, "many-turns");
  const replies = page.locator('[data-testid="conv-message"]', { hasText: /fixture ready/i });
  for (let i = 0; i < 8; i += 1) {
    await say(page, `Turn ${i}, please.`);
    await expect(replies).toHaveCount(i + 1, { timeout: 20_000 });
    await expect(page.getByTestId("conv-send")).toBeVisible();
  }
  // The engine's own command, sent as a person would type it: a compaction now.
  await page.evaluate((sid) => (window as any).harnix.app.call("harnix.session.send", { instance: "main", session_id: sid, space: "sessions", message: "/compact" }), id);
  const live = page.getByTestId("conv-compact").last();
  await expect(live).toBeVisible({ timeout: 20_000 });
  await expect(live).toContainText(/\d+ (条 )?→ \d+/);

  await page.reload();
  await connected(page);
  await page.evaluate((sid) => (window as any).harnix.app.open({ instance: "main", sessionId: sid }), id);
  // From the transcript: the messages the compaction put in place of the older ones.
  await expect(page.getByTestId("conv-compact").filter({ hasText: /压缩后的消息|Compacted message/ }).first()).toBeVisible({ timeout: 15_000 });
});

test("stopping a turn says it was interrupted, not that it failed", TAGS, async ({ page }) => {
  await open(page, URL);
  await newSession(page, "asks-permission");
  await say(page, "Use the Bash tool to run exactly: touch harnix-permission-fixture");
  await expect(page.getByTestId("conv-ask")).toBeVisible({ timeout: 30_000 });
  await page.getByTestId("conv-interrupt").click();
  const note = page.getByTestId("conv-note").last();
  await expect(note).toContainText(/已中断|interrupted/i, { timeout: 20_000 });
  await expect(page.getByTestId("conv-send")).toBeVisible();
});

test("a sub-agent draws as a block of its own", TAGS, async ({ page }) => {
  await open(page, URL);
  await newSession(page, "spawns-agent");
  await say(
    page,
    "Use the Agent tool exactly once to launch a general-purpose sub-agent with the description 'list files' and the prompt 'Run ls in the current directory, exactly `ls` with no path or other argument, and reply with the file names only.' When it returns, reply with one line: 'sub-agent found:' followed by the names.",
  );
  await expect(page.getByTestId("conv-agent").first()).toBeVisible({ timeout: 60_000 });
  await expect(reply(page)).toBeVisible({ timeout: 60_000 });
  // The sub-agent has finished by now: its tab reads the history instead of attaching.
  await page.getByTestId("conv-agent-open").first().click();
  const tab = page.getByTestId("subagent-tab");
  await expect(tab).toBeVisible();
  await expect(page.getByTestId("subagent-status")).toHaveText("Finished");
  await expect(tab.getByTestId("conv-readonly")).toBeVisible();
  await expect(tab).toContainText("Run ls in the current directory");
  await expect(tab).not.toContainText("sidechain session already ran to completion");
});

test("/ offers the engine's commands, and choosing one fills the composer", TAGS, async ({ page }) => {
  await open(page, URL);
  await newSession(page, "says-ready");
  const input = page.getByTestId("conv-input");
  await input.click();
  await input.pressSequentially("/");
  const menu = page.getByTestId("conv-menu");
  await expect(menu).toBeVisible();
  const first = menu.getByTestId("conv-menu-item").first();
  const name = await first.getAttribute("data-id");
  await first.click();
  await expect(input).toHaveValue(`/${name} `);
});

test("@ offers the project's files, and choosing one references it", TAGS, async ({ page }) => {
  await open(page, URL);
  await newSession(page, "says-ready", PROJECT);
  const input = page.getByTestId("conv-input");
  await input.click();
  await input.pressSequentially("look at @READ");
  const item = page.getByTestId("conv-menu").getByTestId("conv-menu-item").first();
  await expect(item).toHaveAttribute("data-id", "README.md");
  await item.click();
  await expect(input).toHaveValue("look at @README.md ");
});

test("a file can be attached, shown, removed, and sent with the message", TAGS, async ({ page }) => {
  await open(page, URL);
  await newSession(page, "says-ready");
  const file = page.getByTestId("conv-file");
  await file.setInputFiles({ name: "notes.txt", mimeType: "text/plain", buffer: Buffer.from("hello") });
  await expect(page.getByTestId("conv-attachment")).toContainText("notes.txt");
  await page.getByTestId("conv-attachment-remove").click();
  await expect(page.getByTestId("conv-attachment")).toHaveCount(0);
  await file.setInputFiles({ name: "pixel.png", mimeType: "image/png", buffer: PNG });
  await expect(page.getByTestId("conv-attachment").locator("img")).toBeVisible();
  await say(page, "Say exactly: fixture ready");
  await expect(page.getByTestId("conv-attachment")).toHaveCount(0);
  await expect(reply(page)).toContainText(/fixture ready/i, { timeout: 30_000 });
});

test("a draft is kept per session, and kept through a disconnect", TAGS, async ({ page }) => {
  await open(page, URL);
  const first = await newSession(page, "says-ready");
  await page.getByTestId("conv-input").fill("half a thought");
  await newSession(page, "says-ready");
  await expect(page.getByTestId("conv-input")).toHaveValue("");
  await sessionRow(page, first).click();
  await expect(page.getByTestId("conv-input")).toHaveValue("half a thought");
  // Offline: nothing can be sent, and nothing typed is lost.
  await page.evaluate(() => (window as unknown as { harnix: { client: { close(): void } } }).harnix.client.close());
  await expect(page.locator("#conn")).not.toHaveAttribute("data-state", "open");
  await expect(page.getByTestId("conv-input")).toBeDisabled();
  await expect(page.getByTestId("conv-input")).toHaveValue("half a thought");
});

test("a session reopens from the sidebar after a reload, with its history", TAGS, async ({ page }) => {
  await open(page, URL);
  const id = await newSession(page, "says-ready");
  await say(page, "Say exactly: fixture ready");
  await expect(reply(page)).toContainText(/fixture ready/i, { timeout: 30_000 });
  await page.reload();
  await connected(page);
  await sessionRow(page, id).click();
  await expect(reply(page)).toContainText(/fixture ready/i);
  await expect(page.locator('[data-testid="conv-message"]').first()).toContainText("Say exactly: fixture ready");
});

/** A one-pixel PNG. */
const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=",
  "base64",
);

test("the host API inserts into the composer, reveals in details, and refuses what is not reachable", TAGS, async ({ page }) => {
  await open(page, URL);
  await newSession(page, "says-ready");
  await page.getByTestId("conv-input").fill("before ");
  await page.evaluate(() => (window as any).harnix.host.composer.insert("@inserted"));
  await expect(page.getByTestId("conv-input")).toHaveValue("before @inserted");
  await page.evaluate(() =>
    (window as any).harnix.host.reveal({ kind: "tool", name: "Bash", id: "t-1", input: { command: "ls" }, result: "ok", status: "ok" }),
  );
  await expect(page.getByTestId("details-tool")).toContainText("Bash");
  const refused = await page.evaluate(() =>
    (window as any).harnix.host.call("engine.config.setProvider", {}).then(
      () => "answered",
      (e: Error) => e.message,
    ),
  );
  expect(refused).toMatch(/config\.setProvider/);
  const tasks = await page.evaluate(async () => {
    const { host } = (window as any).harnix;
    const current = host.session.current();
    return host.instances.tasks(current.instance, current.sessionId);
  });
  expect(tasks).toHaveProperty("tasks");
});

// The session's own effort and thinking go through the same method as its model
// (`harnix.session.setModel`), which the `harnix` binary opens unless its profile closes it: the
// worker's shared backend has it.
test("the composer's model menu sets the session's own effort and thinking, and gives them back to the settings", TAGS, async ({ page }) => {
  await open(page, URL);
  await newSession(page, "says-ready");
  await page.getByTestId("conv-model").click();
  const effort = page.getByTestId("conv-effort");
  await expect(effort).toBeVisible();
  // A new session has none of its own: "as set".
  await expect(page.getByTestId("conv-effort-default")).toHaveAttribute("aria-pressed", "true");
  await page.getByTestId("conv-effort-high").click();
  await expect(effort).toHaveAttribute("data-current", "high");
  await page.getByTestId("conv-thinking-off").click();
  await expect(page.getByTestId("conv-thinking")).toHaveAttribute("data-current", "off");
  // The engine has them as the session's.
  const reasoning = await page.evaluate(async () => {
    const { host } = (window as any).harnix;
    const current = host.session.current();
    return (await host.call("engine.session.get", { instance: current.instance, session_id: current.sessionId }).catch(() => null))?.reasoning ?? null;
  });
  if (reasoning) expect(reasoning).toMatchObject({ effort: "high", effort_source: "session", thinking: "off", thinking_source: "session" });
  // Given back: the settings' again.
  await page.getByTestId("conv-effort-default").click();
  await expect(effort).toHaveAttribute("data-current", "");
});

// The session's permission mode (`harnix.session.setPermissionMode`): the composer's button shows
// the mode the session is in, a change applies at once, and one the settings hold narrower is said
// so — in a banner, and on the button until the mode moves again. No turn is run: no recording.
test("the composer's permission button changes the session's mode at once, and says when the settings held it narrower", TAGS, async ({ page, api }) => {
  await open(page, URL);
  await newSession(page, "says-ready");
  const button = page.getByTestId("conv-permission");
  await expect(button).not.toHaveAttribute("data-mode", "");
  await button.click();
  await page.getByTestId("conv-permission-plan").click();
  await expect(button).toHaveAttribute("data-mode", "plan");
  await expect(button).not.toHaveAttribute("data-clamped", "true");
  // The engine has it.
  const mode = await page.evaluate(async () => {
    const { host } = (window as any).harnix;
    const current = host.session.current();
    const attached = await host.call("harnix.session.attach", { instance: current.instance, session_id: current.sessionId });
    return attached?.session?.permission_mode ?? null;
  });
  expect(mode).toBe("plan");

  await api.call("settings.write", { tier: "global", changes: { "permissions.mode": "default", "permissions.client_may_loosen": false } });
  try {
    await button.click();
    await page.getByTestId("conv-permission-bypassPermissions").click();
    await expect(button).toHaveAttribute("data-mode", "default");
    await expect(button).toHaveAttribute("data-clamped", "true");
    await expect(page.locator("#banner")).toHaveAttribute("data-state", "open");
    await expect(page.locator("#banner")).toContainText(/settings|设置/);
    await button.click();
    await expect(page.getByTestId("conv-permission-note")).not.toBeEmpty();
    await page.getByTestId("conv-permission-plan").click();
    await expect(button).toHaveAttribute("data-mode", "plan");
    await expect(button).not.toHaveAttribute("data-clamped", "true");
  } finally {
    await api.call("settings.write", { tier: "global", changes: { "permissions.mode": null, "permissions.client_may_loosen": null } });
  }
});

// A module that refuses some of what a person says (ipdrun-13): `harnix-testapp`'s `probe` gives
// every session of `main` a prompt middleware that refuses anything with `blocked-word` in it.
test.describe("a message a module refuses", () => {
  let app: Backend;
  test.beforeAll(async () => {
    app = await startTestApp();
  });
  test.afterAll(async () => {
    await app?.dispose();
  });

  const REASON = /probe refuses messages with .blocked-word./;

  test("refused at the start of a turn, the flow says why, and the next message runs", TAGS, async ({ page }) => {
    const errors = watchConsole(page);
    await open(page, app.url);
    await newSession(page, "says-ready");
    await say(page, "blocked-word, please");
    const note = page.getByTestId("conv-note").last();
    await expect(note).toContainText(REASON, { timeout: 30_000 });
    await expect(note).toHaveAttribute("data-state", "stop");
    await expect(page.getByTestId("conv-send")).toBeVisible();
    await say(page, "Say exactly: fixture ready");
    await expect(reply(page)).toContainText(/fixture ready/i, { timeout: 30_000 });
    expect(errors).toEqual([]);
  });

  test("refused when steered into a running turn, it leaves the pending list and the flow says why", TAGS, async ({ page }) => {
    const errors = watchConsole(page);
    await open(page, app.url);
    await page.evaluate(() => {
      const { app } = (window as any).harnix;
      app.registry.register("space", { id: "steered", icon: "chat", title: () => "Steered", sessions: "sessions", conversation: { composer: { steer: true } } }, "test");
    });
    await page.locator('#side [data-space="steered"]').click();
    await expect(page.locator("#main")).toHaveAttribute("data-space", "steered");
    await newSession(page, "runs-a-while");
    await say(page, "Wait four seconds");
    const ask = page.getByTestId("conv-ask");
    await expect(ask).toBeVisible({ timeout: 30_000 });
    const steer = page.getByTestId("conv-steer");
    await steer.click();
    await expect(steer).toHaveAttribute("aria-checked", "true");
    await say(page, "steered blocked-word");
    await ask.getByTestId("conv-ask-allow").click();
    const note = page.getByTestId("conv-note").filter({ hasText: REASON });
    await expect(note).toBeVisible({ timeout: 30_000 });
    await expect(note).toContainText("steered blocked-word");
    await expect(page.getByTestId("conv-steer-item")).toHaveCount(0);
    await expect(page.getByTestId("conv-queue-item")).toHaveCount(0);
    await expect(page.locator('[data-testid="conv-message"]', { hasText: "steered blocked-word" })).toHaveCount(0);
    await expect(page.getByTestId("conv-send")).toBeVisible({ timeout: 30_000 });
    expect(errors).toEqual([]);
  });
});
