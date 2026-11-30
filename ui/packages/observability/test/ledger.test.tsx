/**
 * The usage ledger in the summary: where `harnix.hello` lists the `metrics` extension the summary
 * reads `metrics.usage` by day, project, model, provider and scene and `metrics.tools`, says it is
 * what was actually used since recording began, and adds the provider, scene and slow-tools
 * tables; where it does not, or it does not answer, the recordings as before. Its settings are a
 * field store over `metrics.status` and `metrics.configure`.
 */

import { afterEach, describe, expect, it } from "vitest";
import { act, cleanup, render } from "@testing-library/react";
import { localOffsetMinutes, windowDays } from "@harnix/core";
import { Registry, RegistryProvider } from "@harnix/react";

import { register } from "../src/index";
import type { UsageTokens } from "../src/generated/ledger";
import { dayRows, figuresRow, fromLedger, hasLedger, ledgerStore, slowTools, type LedgerFigures, type LedgerTool, type LedgerUsage } from "../src/ledger";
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

/** `metrics.usage`'s answer to `by_sets` of the five dimensions: one table each, the totals once. */
function answer(): LedgerUsage {
  const groups: Record<(typeof BY)[number], LedgerUsage["groups"]> = {
    day: [{ key: { day: today }, ...figures(155) }],
    project: [
      { key: { project: "/work/alpha" }, ...figures(120) },
      { key: { project: null }, ...figures(35) },
    ],
    model: [{ key: { model: "m1" }, ...figures(155) }],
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
    totals: figures(155, { sessions: 2, turns: 3, breakdown: PARTS }),
    groups: [],
    sets: BY.map((dim) => ({ by: [dim], groups: groups[dim] })),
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
function ledgerHost(extensions: { id: string; enabled: boolean }[], failing = false) {
  const s = scripted((method, params) => {
    if (failing && method.startsWith("metrics.")) return new Error("method `metrics.usage` is not declared for this page");
    if (method === "metrics.usage") return answer();
    if (method === "metrics.tools") return { tools: TOOLS };
    if (method === "metrics.status") return { enabled: true, retention_days: 90, set: { enabled: false, retention_days: true }, defaults: { enabled: true, retention_days: 90 }, recorded_since_ms: null, files: 0, bytes: 0, dir: "/state/ext/metrics/data", dropped: 0 };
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
    expect(usage[0]!.by_sets).toEqual([["day"], ["project"], ["model"], ["provider"], ["scene"]]);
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
