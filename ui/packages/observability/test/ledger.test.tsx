/**
 * The usage ledger in the summary: where `harnix.hello` lists the `metrics` extension the summary
 * reads `metrics.usage` by day, project, model, provider and scene and `metrics.tools`, says it is
 * what was actually used since recording began, and adds the provider, scene and slow-tools
 * tables; where it does not, or it does not answer, the recordings as before. Its settings are a
 * field store over `metrics.status` and `metrics.configure`.
 */

import { afterEach, describe, expect, it } from "vitest";
import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { localOffsetMinutes, windowDays } from "@harnix/core";
import { Registry, RegistryProvider } from "@harnix/react";

import { register } from "../src/index";
import type { UsageTokens } from "../src/generated/ledger";
import { costText, dayRows, figuresRow, fromLedger, hasLedger, LedgerSettings, ledgerStore, pricesOf, slowTools, takeTurnFocus, type LedgerFigures, type LedgerTool, type LedgerUsage } from "../src/ledger";
import { TRAJECTORY_VIEW } from "../src/shared";
import { SUMMARY_DAYS, UsageSummaryTab, readUsage } from "../src/summary";
import { scripted } from "./host";

afterEach(cleanup);

const tick = () => new Promise((r) => setTimeout(r, 0));
const offset = localOffsetMinutes();
const days = windowDays(Date.now() - (SUMMARY_DAYS - 1) * 86_400_000, SUMMARY_DAYS, offset);
const today = days[days.length - 1]!;

function figures(total: number, over: Partial<LedgerFigures> = {}): LedgerFigures {
  return {
    turns: 1,
    sessions: 1,
    tasks: 0,
    api_calls: 2,
    tool_calls: 1,
    errors: 0,
    partial: 0,
    usage: { input_tokens: total - 10, output_tokens: 10, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 },
    total_tokens: total,
    model_ms: 900,
    ...over,
  };
}

const tokens = (over: Partial<UsageTokens> = {}): UsageTokens => ({ input_tokens: 0, output_tokens: 0, cache_read_input_tokens: 0, cache_creation_input_tokens: 0, ...over });
const PARTS = {
  own: tokens({ input_tokens: 100 }),
  side: tokens({ input_tokens: 20 }),
  delegates: tokens({ input_tokens: 30 }),
  unsplit: tokens(),
  tasks: tokens({ output_tokens: 5 }),
};

const BY = ["day", "project", "model", "provider", "scene"] as const;

const COST = { amounts: { USD: 1.5 }, unpriced_tokens: 0 };
const PARTIAL = { amounts: { USD: 0.25, CNY: 3 }, unpriced_tokens: 4000 };

/** `metrics.usage`'s answer to `by_sets` of the five dimensions and the sessions: one table each, the totals once. */
function answer(priced = false): LedgerUsage {
  const groups: Record<(typeof BY)[number], LedgerUsage["groups"]> = {
    day: [{ key: { day: today }, ...figures(155) }],
    project: [
      { key: { project: "/work/alpha" }, ...figures(120) },
      { key: { project: null }, ...figures(35) },
    ],
    model: priced
      ? [
          { key: { model: "m1" }, ...figures(100, { cost: COST }) },
          { key: { model: "m2" }, ...figures(55) },
        ]
      : [{ key: { model: "m1" }, ...figures(155) }],
    provider: [
      { key: { provider: "anthropic" }, ...figures(100) },
      { key: { provider: "deepseek" }, ...figures(55) },
    ],
    scene: [{ key: { scene: "code" }, ...figures(155) }],
  };
  return {
    since_ms: Date.parse(`${days[0]}T00:00:00Z`) - offset * 60_000,
    days,
    by: [],
    totals: figures(155, { sessions: 2, turns: 3, breakdown: PARTS, ...(priced ? { cost: PARTIAL } : {}) }),
    groups: [],
    sets: [
      ...BY.map((dim) => ({ by: [dim], groups: groups[dim] })),
      {
        by: ["session", "project"],
        groups: [
          { key: { session: "main/s-small", project: null }, ...figures(20) },
          { key: { session: "main/s-big-0001", project: "/work/alpha" }, ...figures(135, priced ? { cost: COST } : {}), peak_turn: "t-7" },
        ],
      },
    ],
    dropped: 2,
    enabled: true,
    recorded_since_ms: Date.parse("2026-11-01T00:00:00Z"),
  };
}

const TOOLS: LedgerTool[] = [
  { name: "Read", calls: 10, errors: 0, unanswered: 0, error_rate: 0, p50_ms: 5, p95_ms: 20, max_ms: 30, total_ms: 80 },
  { name: "Bash", calls: 4, errors: 1, unanswered: 0, error_rate: 0.25, p50_ms: 800, p95_ms: 4000, max_ms: 4000, total_ms: 6000 },
  { name: "Never", calls: 1, errors: 0, unanswered: 1, error_rate: 0, p50_ms: null, p95_ms: null, max_ms: null, total_ms: 0 },
];

/** A host that lists the extensions given, and answers the ledger's methods. */
function ledgerHost(extensions: { id: string; enabled: boolean }[], failing = false, priced = false) {
  const s = scripted((method, params) => {
    if (failing && method.startsWith("metrics.")) return new Error("method `metrics.usage` is not declared for this page");
    if (method === "metrics.usage") return answer(priced);
    if (method === "metrics.tools") return { tools: TOOLS };
    if (method === "metrics.status") return { enabled: true, retention_days: 90, set: { enabled: false, retention_days: true, prices: priced }, defaults: { enabled: true, retention_days: 90 }, recorded_since_ms: null, files: 0, bytes: 0, dir: "/state/ext/metrics/data", dropped: 0, prices: priced ? { "deepseek/m2": { input: 2, output: 8, cache_read: 0.2, cache_write: 0, currency: "CNY" } } : {} };
    if (method === "metrics.configure") return {};
    if (method === "observability.usage.daily") return { sessions: {} };
    return new Error(`no ${method}`);
  });
  (s.host as { extensions?: unknown }).extensions = { list: () => extensions.map((e) => ({ ...e, trust: "origin", carrier: "native", version: null })), onChange: () => () => undefined };
  s.host.subscribe = (topic: string, _p: unknown, fn: (v: unknown) => void) => {
    if (topic === "harnix.instances") fn({ instances: [] });
    return () => undefined;
  };
  return s;
}

describe("the ledger's figures as the summary's", () => {
  it("a group is a row of the tables; by day, every day of the window", () => {
    expect(figuresRow("m1", figures(155))).toMatchObject({ key: "m1", sessions: 1, calls: 2, auxiliary: 0, input: 145, output: 10, total: 155, modelMs: 900 });
    const full = answer();
    const rows = dayRows({ ...full, groups: full.sets[0]!.groups }, days);
    expect(rows).toHaveLength(SUMMARY_DAYS);
    expect(rows[rows.length - 1]).toMatchObject({ key: today, total: 155 });
    expect(rows[0]).toMatchObject({ key: days[0], total: 0, calls: 0 });
  });

  it("is read by each dimension, with the split, what was lost and since when", () => {
    const read = fromLedger(answer(), TOOLS);
    expect(read.totals).toMatchObject({ sessions: 2, total: 155 });
    expect(read.byProject.map((r) => [r.key, r.total])).toEqual([
      ["/work/alpha", 120],
      ["", 35],
    ]);
    expect(read.extras.byProvider.map((r) => r.key)).toEqual(["anthropic", "deepseek"]);
    expect(read.extras.byScene.map((r) => r.key)).toEqual(["code"]);
    expect(read.extras).toMatchObject({ dropped: 2, enabled: true, parts: PARTS });
    expect(read.extras.recordedSince).toBe(Date.parse("2026-11-01T00:00:00Z"));
  });

  it("the slowest tools are those slowest at their 95th percentile, timed ones only", () => {
    expect(slowTools(TOOLS).map((t) => t.name)).toEqual(["Bash", "Read"]);
    expect(slowTools(TOOLS, 1).map((t) => t.name)).toEqual(["Bash"]);
  });
});

describe("where the figures come from", () => {
  it("the ledger where hello lists it, one call for every dimension and one for the tools", async () => {
    const s = ledgerHost([{ id: "metrics", enabled: true }]);
    expect(hasLedger(s.host)).toBe(true);
    const summary = await readUsage(s.host, offset);
    expect(summary.source).toBe("ledger");
    const usage = s.calls.filter((c) => c.method === "metrics.usage").map((c) => c.params as { by_sets: string[][]; days: number; tz_offset_min: number });
    expect(usage).toHaveLength(1);
    expect(usage[0]!.by_sets).toEqual([["day"], ["project"], ["model"], ["provider"], ["scene"], ["session", "project"]]);
    expect(usage[0]).toMatchObject({ days: SUMMARY_DAYS, tz_offset_min: offset });
    expect(s.calls.some((c) => c.method === "metrics.tools")).toBe(true);
    expect(s.calls.some((c) => c.method === "observability.usage.daily")).toBe(false);
  });

  it("the recordings where it is not listed, is switched off, or does not answer", async () => {
    for (const s of [ledgerHost([]), ledgerHost([{ id: "metrics", enabled: false }]), ledgerHost([{ id: "metrics", enabled: true }], true)]) {
      const summary = await readUsage(s.host, offset);
      expect(summary.source).toBe("recordings");
      expect(summary.extras).toBeUndefined();
    }
    expect(hasLedger(scripted(() => ({})).host), "a host with no extension list").toBe(false);
  });
});

describe("the tab on the ledger", () => {
  it("says what it counts, splits the totals, warns of what was lost, and adds provider, scene and slow-tool tables", async () => {
    const s = ledgerHost([{ id: "metrics", enabled: true }]);
    const registry = new Registry();
    registry.activate("observability", () => register(registry, s.host));
    registry.settle();
    const view = render(
      <RegistryProvider registry={registry}>
        <UsageSummaryTab observed={{ host: s.host, registry }} />
      </RegistryProvider>,
    );
    await act(tick);
    await act(tick);
    expect(view.getByTestId("usage-summary-ledger").textContent).toContain("2026");
    expect(view.getByTestId("usage-summary-totals").querySelector('[data-cell="sessions"] .v')?.textContent).toBe("2");
    expect(view.getByTestId("usage-summary-parts").textContent).toMatch(/100.*20.*30.*5/);
    expect(view.getByTestId("usage-summary-dropped").textContent).toContain("2");
    expect(view.queryByTestId("usage-summary-off")).toBeNull();
    expect([...view.getByTestId("usage-by-provider").querySelectorAll("tbody tr")].map((tr) => tr.getAttribute("data-key"))).toEqual(["anthropic", "deepseek"]);
    expect(view.getByTestId("usage-by-scene").querySelectorAll("tbody tr")).toHaveLength(1);
    expect([...view.getByTestId("usage-slow-tools").querySelectorAll("tbody tr")].map((tr) => tr.getAttribute("data-key"))).toEqual(["Bash", "Read"]);
    expect(view.getByTestId("usage-summary-bars").querySelectorAll(".col")).toHaveLength(SUMMARY_DAYS);
    expect(view.getByTestId("usage-summary-note").textContent).not.toBe("");
    // Its settings section is registered where the product has the ledger, and only there.
    expect(registry.list("settings.section").map((c) => c.id)).toContain("metrics");
    const without = new Registry();
    without.activate("observability", () => register(without, ledgerHost([]).host));
    without.settle();
    expect(without.list("settings.section").map((c) => c.id)).not.toContain("metrics");
  });
});

describe("the ledger's settings", () => {
  it("are what metrics.status says, written by metrics.configure", async () => {
    const s = ledgerHost([{ id: "metrics", enabled: true }]);
    const store = ledgerStore(s.host);
    const doc = await store.load();
    expect(doc.fields.map((f) => [f.key, f.type, f.effective, f.default])).toEqual([
      ["enabled", "toggle", true, true],
      ["retention_days", "number", 90, 90],
    ]);
    await store.save({ retention_days: 30, enabled: null });
    expect(s.calls.at(-1)).toEqual({ method: "metrics.configure", params: { retention_days: 30, enabled: null } });
  });
});

describe("what the models cost", () => {
  function tab(priced: boolean, current: { instance: string; sessionId: string } | null = null) {
    const s = ledgerHost([{ id: "metrics", enabled: true }], false, priced);
    if (current) s.host.session.current = () => current;
    const registry = new Registry();
    registry.activate("observability", () => register(registry, s.host));
    registry.settle();
    const view = render(
      <RegistryProvider registry={registry}>
        <UsageSummaryTab observed={{ host: s.host, registry }} />
      </RegistryProvider>,
    );
    return { s, view };
  }

  it("is text per currency, a dash where nothing is priced, and a floor where some tokens were not", () => {
    expect(costText(undefined)).toBe("—");
    expect(costText({ amounts: {}, unpriced_tokens: 5 })).toBe("—");
    expect(costText(COST)).toBe("1.50 USD");
    expect(costText({ amounts: { USD: 0.0123 }, unpriced_tokens: 0 })).toBe("0.0123 USD");
    expect(costText(PARTIAL)).toBe("≥ 0.2500 USD + 3.00 CNY");
  });

  it("is taken from each group, the totals and the heaviest sessions", () => {
    const read = fromLedger(answer(true), TOOLS);
    expect(read.extras.cost).toEqual(PARTIAL);
    expect(read.extras.costs.model.get("m1")).toEqual(COST);
    expect(read.extras.costs.model.has("m2")).toBe(false);
    expect(read.extras.topSessions.map((r) => [r.sessionId, r.instance, r.peakTurn, r.project])).toEqual([
      ["s-big-0001", "main", "t-7", "/work/alpha"],
      ["s-small", "main", null, null],
    ]);
  });

  it("shows the cost column and cell with prices, a dash for a model with none, and says so without any", async () => {
    const { view } = tab(true);
    await act(tick);
    await act(tick);
    expect(view.getByTestId("usage-summary-totals").querySelector('[data-cell="cost"] .v')?.textContent).toBe("≥ 0.2500 USD + 3.00 CNY");
    expect(view.getByTestId("usage-summary-unpriced")).not.toBeNull();
    const cost = (model: string) => view.getByTestId("usage-by-model").querySelector(`tr[data-key="${model}"] td[data-column="cost"]`)?.textContent;
    expect(cost("m1")).toBe("1.50 USD");
    expect(cost("m2")).toBe("—");
    expect(view.queryByTestId("usage-summary-noprices")).toBeNull();
    cleanup();
    const bare = tab(false);
    await act(tick);
    await act(tick);
    expect(bare.view.getByTestId("usage-summary-noprices")).not.toBeNull();
    expect(bare.view.getByTestId("usage-summary-totals").querySelector('[data-cell="cost"]')).toBeNull();
    expect(bare.view.getByTestId("usage-by-model").querySelector('td[data-column="cost"]')).toBeNull();
  });

  it("a session row opens that session's trajectory and asks for its heaviest turn", async () => {
    const { s, view } = tab(true, { instance: "main", sessionId: "other" });
    await act(tick);
    await act(tick);
    const rows = [...view.getByTestId("usage-by-session").querySelectorAll("tbody tr")];
    expect(rows.map((r) => r.getAttribute("data-key"))).toEqual(["main/s-big-0001", "main/s-small"]);
    fireEvent.click(rows[0]!.querySelector("button")!);
    await act(tick);
    expect(s.opened).toEqual([{ instance: "main", sessionId: "s-big-0001", options: { switchSpace: true, view: TRAJECTORY_VIEW } }]);
    expect(takeTurnFocus({ instance: "main", sessionId: "s-big-0001" })).toBe("t-7");
    expect(takeTurnFocus({ instance: "main", sessionId: "s-big-0001" }), "taken once").toBeNull();
    // The session already open is shown in the trajectory without opening it again.
    cleanup();
    const here = tab(true, { instance: "main", sessionId: "s-big-0001" });
    await act(tick);
    await act(tick);
    fireEvent.click(here.view.getByTestId("usage-by-session").querySelector("tbody tr button")!);
    expect(here.s.shown).toEqual([TRAJECTORY_VIEW]);
    expect(here.s.opened).toEqual([]);
  });

  it("the settings edit the prices and write them whole", async () => {
    const s = ledgerHost([{ id: "metrics", enabled: true }], false, true);
    const view = render(<LedgerSettings host={s.host} />);
    await act(tick);
    await act(tick);
    const rows = () => view.getAllByTestId("ledger-price-row");
    expect(rows()).toHaveLength(1);
    expect((rows()[0]!.querySelector('[data-field="model"]') as HTMLInputElement).value).toBe("deepseek/m2");
    fireEvent.click(view.getByTestId("ledger-price-add"));
    const fresh = rows()[1]!;
    fireEvent.change(fresh.querySelector('[data-field="model"]')!, { target: { value: "m1" } });
    fireEvent.change(fresh.querySelector('[data-field="input"]')!, { target: { value: "3" } });
    fireEvent.change(fresh.querySelector('[data-field="currency"]')!, { target: { value: "usd" } });
    fireEvent.click(view.getByTestId("ledger-price-save"));
    await act(tick);
    expect(s.calls.filter((c) => c.method === "metrics.configure").at(-1)).toEqual({
      method: "metrics.configure",
      params: {
        prices: {
          "deepseek/m2": { input: 2, output: 8, cache_read: 0.2, cache_write: 0, currency: "CNY" },
          m1: { input: 3, output: 0, cache_read: 0, cache_write: 0, currency: "USD" },
        },
      },
    });
    expect(pricesOf([{ model: " ", input: "1", output: "", cacheRead: "", cacheWrite: "", currency: "" }])).toEqual({});
  });
});
