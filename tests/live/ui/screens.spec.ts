/**
 * A visual patrol of the main screens in four conditions — light, dark, a 390px phone, English — against a
 * real backend with turns replayed. Each screen is photographed (attached to the report) and checked for
 * what a screenshot shows to a person and a test usually misses: the page scrolling sideways, a button
 * whose words break over two lines, a control cut off at the edge of its box, a console error.
 *
 * It is a patrol, not a pixel comparison: the images are for looking at; the checks are what fails.
 * Replayed: `says-ready`.
 */

import type { Page, TestInfo } from "@playwright/test";
import { type Backend, expect, launchFor, startHarnix, test } from "@harnix/testkit";

import { newSession, open, reply, say, started, spaceEntry, toSpace, watchConsole } from "./page";

const TAGS = { tag: ["@feature:shell", "@layer:ui"] };

interface Condition {
  name: string;
  viewport: { width: number; height: number };
  scheme: "light" | "dark";
  locale: "zh-CN" | "en";
}

const CONDITIONS: Condition[] = [
  { name: "light", viewport: { width: 1440, height: 900 }, scheme: "light", locale: "zh-CN" },
  { name: "dark", viewport: { width: 1440, height: 900 }, scheme: "dark", locale: "zh-CN" },
  { name: "narrow-390", viewport: { width: 390, height: 844 }, scheme: "light", locale: "zh-CN" },
  { name: "english", viewport: { width: 1440, height: 900 }, scheme: "light", locale: "en" },
];

let backend: Backend;

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  backend = await startHarnix(launchFor("replay"));
});
test.afterAll(async () => {
  await backend?.dispose();
});

/** Take the screen: attach the image under `name`, then check it for what looks wrong. */
async function patrol(page: Page, info: TestInfo, name: string): Promise<void> {
  await page.waitForTimeout(300);
  await info.attach(name, { body: await page.screenshot({ fullPage: false }), contentType: "image/png" });
  const problems = await page.evaluate(() => {
    const out: string[] = [];
    const doc = document.documentElement;
    if (doc.scrollWidth > window.innerWidth + 1) out.push(`the page scrolls sideways (${doc.scrollWidth} > ${window.innerWidth})`);
    // A button or pill whose words run over more than one line. Its words' own lines, not its box's
    // height (a control may be taller than its one line); and one whose pieces of text are laid out
    // on rows of their own — a card's or a menu row's name over its description — is drawn so.
    for (const el of document.querySelectorAll<HTMLElement>("button, .pill, .btn, .tpill")) {
      if (!el.checkVisibility() || !el.textContent?.trim() || getComputedStyle(el).whiteSpace === "pre-wrap") continue;
      const box = el.getBoundingClientRect();
      if (!box.width || !box.height) continue;
      const size = parseFloat(getComputedStyle(el).fontSize) || 13;
      const pieces: number[][] = [];
      const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      const range = document.createRange();
      for (let node = walker.nextNode(); node; node = walker.nextNode()) {
        if (!node.textContent?.trim()) continue;
        range.selectNodeContents(node);
        const middles = [...range.getClientRects()].filter((r) => r.width > 0 && r.height > 0).map((r) => (r.top + r.bottom) / 2);
        if (middles.length) pieces.push(middles);
      }
      const firsts = pieces.map((m) => m[0]!);
      if (Math.max(...firsts) - Math.min(...firsts) > size) continue;
      if (pieces.some((m) => Math.max(...m) - Math.min(...m) > size))
        out.push(`"${el.textContent.trim().slice(0, 40)}" runs over several lines (${el.className || el.tagName})`);
    }
    // A visible element that sticks out of the window on the left or the right.
    for (const el of document.querySelectorAll<HTMLElement>("#main *")) {
      if (!el.checkVisibility()) continue;
      const box = el.getBoundingClientRect();
      if (box.width > 0 && (box.left < -1 || box.right > window.innerWidth + 1) && !el.closest("[data-scroll-x], pre, code, table"))
        out.push(`${el.tagName.toLowerCase()}.${[...el.classList].join(".")} is outside the window (${Math.round(box.left)}..${Math.round(box.right)})`);
    }
    return out.slice(0, 8);
  });
  expect(problems, `${name}: ${problems.join("; ")}`).toEqual([]);
}

for (const condition of CONDITIONS) {
  test.describe(condition.name, () => {
    test.use({ viewport: condition.viewport, colorScheme: condition.scheme, locale: condition.locale === "en" ? "en-US" : "zh-CN" });

    test(`the screens, ${condition.name}`, TAGS, async ({ page }, info) => {
      test.setTimeout(120_000);
      const errors = watchConsole(page);
      await page.addInitScript((locale) => localStorage.setItem("harnix.locale", locale), condition.locale);
      await open(page, backend.url);
      await started(page);

      // The home page: first-run steps, what waits, recent sessions, the folded system block.
      await toSpace(page, "home");
      await patrol(page, info, "home");
      await page.getByTestId("home-system").locator("summary").click();
      await patrol(page, info, "home-system-open");

      // The new conversation's empty page, and its `/` offer.
      await toSpace(page, "sessions");
      await page.evaluate(() => (window as any).harnix.app.open(null));
      await expect.poll(() => page.evaluate(() => (window as any).harnix.app.snapshot.current ?? null)).toBeNull();
      await patrol(page, info, "sessions-empty");
      const input = page.getByTestId("conv-input");
      if (await input.count()) {
        await input.first().fill("/");
        await expect(page.getByTestId("conv-menu")).toBeVisible();
        await patrol(page, info, "slash-menu");
        await input.first().fill("");
      }

      // A conversation with a turn in it, and its right column.
      await newSession(page, "says-ready");
      await say(page, "Say exactly: fixture ready");
      await expect(reply(page)).toContainText(/fixture ready/i, { timeout: 30_000 });
      await patrol(page, info, "session");
      await page.getByTestId("head-title").click();
      await expect(page.getByTestId("session-menu")).toBeVisible();
      await patrol(page, info, "session-menu");
      await page.keyboard.press("Escape");
      await page.getByTestId("details-toggle").click();
      await patrol(page, info, "session-right-column");
      // Narrow, the column lies over the page under a veil: put away before going on.
      if (await page.getByTestId("drawer-veil").count()) {
        await page.keyboard.press("Escape");
        await expect(page.getByTestId("drawer-veil")).toHaveCount(0);
      }

      // Projects, the flows, and the settings.
      await toSpace(page, "projects");
      await patrol(page, info, "projects");
      if (await spaceEntry(page, "flow").count()) {
        await toSpace(page, "flow");
        await patrol(page, info, "flow");
      }
      // ⌘, or Ctrl+, as the page reads its platform (the browser's, not this machine's).
      const mac = await page.evaluate(() => /mac/i.test((navigator as any).userAgentData?.platform || navigator.platform));
      await page.keyboard.press(mac ? "Meta+," : "Control+,");
      await expect(page.getByTestId("settings-nav")).toBeVisible();
      await patrol(page, info, "settings");
      await page.getByTestId("settings-search").fill("mod");
      await patrol(page, info, "settings-search");
      await page.keyboard.press("Escape");

      expect(errors).toEqual([]);
    });
  });
}
