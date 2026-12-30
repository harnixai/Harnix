import { rmSync } from "node:fs";
import { connect, expect, scratchDir, test, topology } from "@harnix/testkit";
import { installFile, SHOWCASE_ID, startApps } from "../api/packages-host";
import { reviewApp, reviewSpace, review } from "../api/inbox-host";
import { open, toSpace } from "./page";

test("two windows navigate independently and a background review disappears in both", {
  tag: ["@feature:packages", "@layer:ui"],
}, async ({ page, context }) => {
  test.setTimeout(45_000);
  const root = scratchDir("hx-inbox-");
  const backend = await startApps({ topologies: [topology()] });
  const api = await connect(backend, { topology: topology() });
  const other = await context.newPage();
  try {
    await installFile(api, { path: reviewApp(root) });
    // No browser has visited either SPACE yet.
    await api.call(SHOWCASE_ID + ".review.queue", review);
    await expect.poll(async () => (await api.call("packages.inbox.list")).items.length).toBe(1);
    await api.call(SHOWCASE_ID + ".review.update", { action: "upsert", item: review });
    for (const p of [page, other]) {
      await open(p, backend.url);
      await expect(p.getByTestId("inbox-open")).toHaveAttribute("data-count", "1");
    }
    await page.reload();
    await page.getByTestId("inbox-open").click();
    const row = page.getByTestId("modal").getByTestId("inbox-item");
    await expect(row).toHaveCount(1);
    await expect(row).toContainText(review.title);
    await row.click();
    // The keeper can still show the outgoing frame after #main changes.
    // Both documents have identical controls, so bind to a specific surface.
    const surface = (id: "space" | "review") =>
      `[data-testid="surface-frame"][data-package="${SHOWCASE_ID}"][data-point="space"][data-surface="${id}"]:visible`;
    const a = page.frameLocator(surface("review"));
    const b = other.frameLocator(surface("review"));
    await expect(page.locator("#main")).toHaveAttribute("data-space", reviewSpace);
    await expect(a.locator("output")).toHaveText("SR-7/3");
    await toSpace(other, SHOWCASE_ID);
    await expect(other.locator(surface("space"))).toBeVisible();
    await other.frameLocator(surface("space")).getByText("First review").click({ timeout: 10_000 });
    await expect(b.locator("output")).toHaveText("A/1");
    await a.getByText("Next review").click();
    await expect(a.locator("output")).toHaveText("B/2");
    await expect(b.locator("output")).toHaveText("A/1");
    await toSpace(page, SHOWCASE_ID);
    await expect(page.locator(surface("space"))).toBeVisible();
    await page.frameLocator(surface("space")).getByText("Race").click({ timeout: 10_000 });
    await expect(a.locator("body")).toHaveAttribute("data-slow", "aborted");
    await expect(a.locator("output")).toHaveText("new/3");
    await a.getByText("Plain").click();
    await b.getByText("Resolve").click();
    for (const p of [page, other]) {
      await toSpace(p, "home");
      await expect(p.getByTestId("inbox-open")).toHaveCount(0);
    }
    await toSpace(page, reviewSpace);
    await expect(a.locator("output")).toHaveText("new/3");
  } finally {
    await other.close();
    api.close();
    await backend.dispose();
    rmSync(root, { recursive: true, force: true });
  }
});
