/**
 * A proposal in a flow, in the flow space: a station's session proposed to send the work back (`flow_propose`).
 * The run records it (`RunRecord.proposals`), open until a person decides; the person sees it as a
 * card in that session and as a line on the run's panel — accepts it, which reworks the run once,
 * the card and the panel saying so after a reload too, or dismisses the one the next round makes,
 * which does nothing to the run.
 *
 * The test application's `demo-propose` (crates/testapp/src/flow_demo.rs): its `propose` station
 * replays `flow-propose` — a guarded write refused, `flow_propose {kind: rework, to: propose}`,
 * `flow_submit` — and then waits for a confirmation, so the proposal stays open while it does.
 */

import type { Page } from "@playwright/test";
import { type Backend, expect, test } from "@harnix/testkit";

import { startTestApp } from "../api/testapp";
import { connected, flowReference, open, openFlow, openRun, watchConsole } from "./page";

const TAGS = { tag: ["@feature:flow", "@layer:ui"] };

let backend: Backend;
test.beforeAll(async () => {
  backend = await startTestApp();
});
test.afterAll(async () => {
  await backend?.dispose();
});

/** The run's record once `pass` holds of it. */
async function until(page: Page, run: string, pass: (record: any) => boolean): Promise<any> {
  let record: any = null;
  await expect
    .poll(
      async () => {
        record = (await page.evaluate(async (r) => (window as any).harnix.app.call("flow.get", { run: r }), run)).record;
        return pass(record);
      },
      { timeout: 60_000 },
    )
    .toBe(true);
  return record;
}

const panel = (page: Page) => page.locator('#secondary [data-testid="flow-station-panel"]');

/** Open the `propose` station's session of the round showing, from the station's panel. */
async function openProposeSession(page: Page, run: string): Promise<void> {
  await openRun(page, run);
  const showing = (await panel(page).count()) ? await panel(page).getAttribute("data-station") : null;
  if (showing !== "propose") await page.getByTestId("flow-node-propose").click();
  await expect(panel(page)).toHaveAttribute("data-station", "propose");
  const runTab = panel(page).getByTestId("flow-tab-run");
  if ((await runTab.getAttribute("aria-selected")) !== "true") await runTab.click();
  await panel(page).getByTestId("flow-open-session-propose").click();
}

test("a proposal is a card in its session and a line on the run: accepted once, it reworks the run and says so; the next is dismissed", TAGS, async ({ page }) => {
  test.setTimeout(150_000);
  const errors = watchConsole(page);
  await open(page, backend.url);
  const run = await page.evaluate(async () => (await (window as any).harnix.app.call("flow.start", { flow: "demo-propose", subject: "the page" })).run as string);
  // Handed in, the station waits for its confirmation with the proposal open.
  const first = await until(page, run, (r) => r.stations.propose.tasks?.[0]?.status === "submitted" && r.proposals?.length === 1);
  expect(first.proposals[0]).toMatchObject({ id: "p1", kind: "rework", to: "propose", status: "open" });
  const firstSession = first.stations.propose.tasks[0].session as string;

  // The run's panel lists it, open.
  await openRun(page, run);
  await expect(page.getByTestId("flow-run-proposals")).toHaveAttribute("data-open", "1");
  await expect(page.getByTestId("flow-run-proposal-p1")).toHaveAttribute("data-status", "open");

  // In the session that proposed it, the card; accepted there.
  await openProposeSession(page, run);
  await expect.poll(() => page.evaluate(() => (window as any).harnix.app.snapshot.current?.sessionId)).toBe(firstSession.split("/")[1]);
  const card = page.locator('[data-testid="flow-proposal"][data-proposal="p1"]');
  await expect(card).toHaveAttribute("data-kind", "rework", { timeout: 15_000 });
  await expect(card).toHaveAttribute("data-state", "open");
  await card.getByTestId("flow-proposal-accept").click();
  await expect(card.getByTestId("flow-proposal-accepted")).toBeVisible();
  // Once: the run went back to `propose` a single time, and the second round proposed again.
  const second = await until(page, run, (r) => r.stations.propose.round === 2 && r.proposals?.length === 2);
  expect(second.proposals.map((p: any) => p.status)).toEqual(["accepted", "open"]);
  const history = await page.evaluate(async (r) => (window as any).harnix.app.call("flow.history", { run: r }), run);
  expect(history.filter((h: any) => h.op === "rework")).toHaveLength(1);

  // Opened again, the session's card says the proposal was taken up: its state is the run's.
  await page.reload();
  await connected(page);
  const [instance, sessionId] = firstSession.split("/");
  await page.evaluate(({ instance, sessionId }) => (window as any).harnix.app.open({ instance, sessionId }, { switchSpace: true }), { instance, sessionId });
  await expect(page.locator('[data-testid="flow-proposal"][data-proposal="p1"]')).toHaveAttribute("data-state", "accepted", { timeout: 15_000 });

  // The second round's, dismissed in its session: marked so, and nothing happens to the run.
  await openProposeSession(page, run);
  await expect.poll(() => page.evaluate(() => (window as any).harnix.app.snapshot.current?.sessionId)).toBe(second.stations.propose.tasks[0].session.split("/")[1]);
  const again = page.locator('[data-testid="flow-proposal"][data-proposal="p2"]');
  await expect(again).toBeVisible({ timeout: 15_000 });
  await again.getByTestId("flow-proposal-dismiss").click();
  await expect(again.getByTestId("flow-proposal-dismissed")).toBeVisible();
  const after = await until(page, run, (r) => r.proposals?.[1]?.status === "dismissed");
  expect(after.stations.propose.round).toBe(2);
  const reworks = await page.evaluate(async (r) => (window as any).harnix.app.call("flow.history", { run: r }), run);
  expect(reworks.filter((h: any) => h.op === "rework")).toHaveLength(1);
  // The panel has none open, both decided.
  await openRun(page, run);
  await expect(page.getByTestId("flow-run-proposals")).toHaveAttribute("data-open", "0");
  await expect(page.getByTestId("flow-run-proposals-decided").locator("li")).toHaveCount(2);
  await page.evaluate((r) => (window as any).harnix.app.call("flow.cancel", { run: r, reason: "done" }), run);
  expect(errors).toEqual([]);
});

test("a task held on a person's answer says what it asked and why, until it is answered", TAGS, async ({ page }) => {
  const errors = watchConsole(page);
  await open(page, backend.url);
  const run = await page.evaluate(async () => (await (window as any).harnix.app.call("flow.start", { flow: "demo-asked", subject: "repo" })).run as string);
  const held = await until(page, run, (r) => !!r.stations.edit?.tasks?.[0]?.asking);
  const task = held.stations.edit.tasks[0];

  await openRun(page, run);
  await page.getByTestId("flow-node-edit").click();
  await expect(panel(page)).toHaveAttribute("data-station", "edit");
  const asking = panel(page).getByTestId(`flow-asking-${task.id}`);
  await expect(asking).toHaveAttribute("data-tool", "TodoWrite");
  await expect(asking).toContainText("the todo list is a person's call here");

  // Answered in the run's main session: the panel lets go of it.
  const [, session_id] = String(held.session_keys["@main"].id).split("/");
  await page.evaluate(async (sid) => {
    const { app } = (window as any).harnix;
    const attached = await app.call("harnix.session.attach", { session_id: sid });
    const ask = attached.pending_prompts.find((p: any) => p.tool_name === "TodoWrite");
    await app.call("harnix.session.respond", { session_id: sid, prompt_id: ask.prompt_id, decision: { type: "permit" } });
  }, session_id);
  await expect(asking).toHaveCount(0, { timeout: 30_000 });
  await page.evaluate((r) => (window as any).harnix.app.call("flow.cancel", { run: r, reason: "done" }), run).catch(() => undefined);
  expect(errors).toEqual([]);
});

test("the reference tab says whether command gates run here", TAGS, async ({ page }) => {
  await open(page, backend.url);
  await openFlow(page, "demo-propose");
  await flowReference(page);
  // The test application turns them on.
  await expect(page.getByTestId("flow-catalog-command-gates")).toBeVisible();
  const on = await page.evaluate(async () => (await (window as any).harnix.app.call("flow.catalog", {})).command_gates);
  expect(on).toBe(true);
});
