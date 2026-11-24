/**
 * The right column's context and usage tabs. Context: the report of the next call, the skills and
 * hooks, the MCP servers, what trust holds back and the way to trust the project — each part on its
 * own, a method the product lacks leaving its part out. Usage: this run's figures and the way into
 * the trajectory.
 */

import { afterEach, describe, expect, it } from "vitest";
import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { Registry, RegistryProvider, TabInfoProvider, type TabInfo } from "@harnix/react";

import { TRAJECTORY_VIEW, register, summarizeUsage } from "../src/index";
import { NOT_DECLARED, scripted } from "./host";

afterEach(cleanup);
const tick = () => new Promise((r) => setTimeout(r, 0));

const session = { instance: "main", sessionId: "s1" };

function info(kind: string, visible = true): TabInfo {
  return {
    tab: {
      id: `tab-${kind}`,
      kind,
      address: null,
      session,
      visible,
      navigation: { params: {}, revision: 1 },
      signal: new AbortController().signal,
      actions: { close: () => undefined, openResource: () => "", openTab: () => "", onClose: () => () => undefined },
    },
  };
}

function drawn(host: ReturnType<typeof scripted>["host"], kind: string) {
  const r = new Registry();
  r.register("space", { id: "sessions", icon: "chat", title: () => "Sessions" }, "test");
  r.activate("observability", () => register(r, host));
  r.settle();
  const type = r.at("sidebar.tab").find((t) => t.kind === kind)!;
  return render(
    <RegistryProvider registry={r}>
      <TabInfoProvider value={info(kind)}>{type.render()}</TabInfoProvider>
    </RegistryProvider>,
  );
}

const CONTEXT = {
  model: "m",
  system: [{ name: "scene.main", origin: "scene", tokens: 100, text: "You are…" }],
  tools: [{ name: "Bash", tokens: 50 }],
  messages: { count: 3, tokens: 200 },
  total_tokens: 350,
  measured: { tokens: 400, window: 1000 },
};

function full(method: string): unknown {
  switch (method) {
    case "observability.context":
      return CONTEXT;
    case "harnix.session.skills":
      return { instance: "main", session_id: "s1", listed: true, skills: [{ name: "deploy", description: "ship it", tier: "project", withheld: true }, { name: "notes", description: "", tier: "user", user_tier: "scene", dir: "/e/scenes/code/skills", withheld: false }], dirs: [] };
    case "harnix.session.hooks":
      return { instance: "main", session_id: "s1", hooks: [{ event: "PreToolUse", source: "project", kind: "command", label: "command · Bash", in_force: false, withheld: true, providers: [] }, { event: "Stop", source: "global", kind: "prompt", label: "prompt", in_force: true, withheld: false, providers: [] }], unread: ["scene"] };
    case "settings.mcp.context":
      return { servers: [{ name: "github", tools: [{ name: "mcp__github__issues", tokens: 120, schema_bytes: 900 }], instructions: "Use issues.", status: { state: "connected", tool_count: 1, auth: { state: "none" } } }] };
    case "harnix-app.sessions.projectStatus":
      return { project_root: "/p", trust: "untrusted", categories: ["hooks", "mcp"], withheld: [{ key: "hooks_config", category: "hooks", name: null }, { key: "mcp_servers.github", category: "mcp", name: "github" }] };
    case "harnix-app.projects.trust":
      return { project_root: "/p", trust: "trusted", withheld: [] };
    default:
      return NOT_DECLARED;
  }
}

describe("the context tab", () => {
  it("shows the report, the skills and hooks with what is held back, the MCP servers, and trusts the project on asking", async () => {
    const s = scripted(full);
    const { container } = drawn(s.host, "context");
    await act(tick);
    expect(container.querySelector('[data-testid="context-report"]')).not.toBeNull();
    expect(container.querySelector('[data-testid="context-stack"]')?.getAttribute("data-measured")).toBe("400");
    expect(container.querySelectorAll('[data-testid="system-block"]')).toHaveLength(1);
    // Every read claims the front space's.
    for (const method of ["observability.context", "harnix.session.skills", "harnix.session.hooks", "settings.mcp.context", "harnix-app.sessions.projectStatus"]) {
      expect(s.calls.find((c) => c.method === method)?.params, method).toEqual({ instance: "main", session_id: "s1", space: "sessions" });
    }
    const skills = container.querySelectorAll('[data-testid="context-skill"]');
    expect(skills).toHaveLength(2);
    expect(skills[0]?.getAttribute("data-withheld")).toBe("true");
    // A user tier's skill says which tier: the scene's here.
    expect(skills[1]?.getAttribute("data-tier")).toBe("scene");
    expect(skills[1]?.textContent).toContain("scene");
    expect(skills[1]?.getAttribute("title")).toBe("/e/scenes/code/skills");
    const hooks = container.querySelectorAll('[data-testid="context-hook"]');
    expect([...hooks].map((h) => h.getAttribute("data-in-force"))).toEqual(["false", "true"]);
    expect(container.querySelector('[data-testid="context-mcp-server"]')?.textContent).toContain("github");
    expect(container.querySelector('[data-testid="context-withheld"]')?.querySelectorAll("li")).toHaveLength(2);

    fireEvent.click(container.querySelector('[data-testid="context-trust"]')!);
    await act(tick);
    expect(s.calls.find((c) => c.method === "harnix-app.projects.trust")?.params).toEqual({ project_root: "/p", trusted: true, instance: "main" });
  });

  it("leaves out what this product has not: no report, no Harnix app", async () => {
    const s = scripted((method) => (method === "observability.context" || method.startsWith("harnix-app.") ? NOT_DECLARED : full(method)));
    const { container } = drawn(s.host, "context");
    await act(tick);
    expect(container.querySelector('[data-testid="context-report"]')).toBeNull();
    expect(container.querySelector('[data-testid="context-report-absent"]')).not.toBeNull();
    expect(container.querySelector('[data-testid="context-withheld"]')).toBeNull();
    expect(container.querySelectorAll('[data-testid="context-skill"]')).toHaveLength(2);
  });

  it("draws what the engine says of the session: its scripts' runs that did not take, its plugins' health, what it has spent", async () => {
    const engine_session = {
      scripts: {
        calls: 3, applied: 1, no_change: 1, failed: 1, refused: 0, dropped: 0,
        recent: [
          { point: "prompt.assemble", script: "/p/.agix/scripts/x.js", entry: "onAssemble", turn: 2, outcome: "failed", detail: "script exceeded its 100ms budget" },
          { point: "prompt.assemble", script: "/p/.agix/scripts/x.js", turn: 1, outcome: "applied" },
        ],
      },
      health: { status: "degraded", checks: [{ name: "db", status: "degraded", summary: "did not answer within 5s" }] },
      usage: { input_tokens: 10, output_tokens: 2, cache_creation_input_tokens: 3, cache_read_input_tokens: 5 },
    };
    const s = scripted((method) => (method === "observability.context" ? { ...CONTEXT, engine_session } : full(method)));
    const { container } = drawn(s.host, "context");
    await act(tick);
    const runs = container.querySelectorAll('[data-testid="context-script-run"]');
    expect([...runs].map((r) => r.getAttribute("data-outcome"))).toEqual(["failed"]);
    expect(runs[0]?.textContent).toContain("x.js");
    expect(container.querySelector('[data-testid="context-health"]')?.getAttribute("data-status")).toBe("degraded");
    expect(container.querySelectorAll('[data-testid="context-health-check"]')).toHaveLength(1);
    expect(container.querySelector('[data-testid="context-spent-tokens"]')?.textContent).toContain("20");
  });

  it("without the engine's report of the session, has none of its three parts", async () => {
    const s = scripted(full);
    const { container } = drawn(s.host, "context");
    await act(tick);
    for (const id of ["context-scripts", "context-health", "context-spent"]) expect(container.querySelector(`[data-testid="${id}"]`), id).toBeNull();
  });

  it("declined, the project is not trusted; a part that fails says so without taking the tab", async () => {
    const s = scripted((method) => (method === "harnix.session.hooks" ? Object.assign(new Error("busy"), { code: -32015 }) : full(method)));
    s.confirmed = false;
    const { container } = drawn(s.host, "context");
    await act(tick);
    fireEvent.click(container.querySelector('[data-testid="context-trust"]')!);
    await act(tick);
    expect(s.calls.some((c) => c.method === "harnix-app.projects.trust")).toBe(false);
    expect(container.querySelector('[data-testid="context-hooks"] [data-code="-32015"]')).not.toBeNull();
    expect(container.querySelectorAll('[data-testid="context-skill"]')).toHaveLength(2);
  });
});

describe("the usage tab", () => {
  const usage = {
    sessions: {
      s1: {
        recording: true,
        run: { created_at: "2025-11-15T09:46:40Z", generation: 1 },
        agents: [
          { session_id: "s1", parent_session_id: null, calls: 4, auxiliary: 1, turns: 2, models: ["m"], input_tokens: 1000, cache_read_tokens: 3000, cache_write_tokens: 0, output_tokens: 500, model_ms: 8000, errors: 1, first_at: 1000, last_at: 61_000 },
          { session_id: "sub", parent_session_id: "s1", calls: 2, auxiliary: 0, turns: 1, models: ["m"], input_tokens: 100, cache_read_tokens: 0, cache_write_tokens: 0, output_tokens: 50, model_ms: 2000, errors: 0, first_at: 2000, last_at: 3000 },
        ],
      },
    },
  };
  const turns = { turns: [{ turn: 0, calls: [0, 1], auxiliary: 1, ttft_ms: 300, model_ms: 4000, tool_ms: 1500, input_tokens: 2000, output_tokens: 250, tokens_per_s: 25, cache_hit: 0.75 }, { turn: 1, calls: [2, 3], auxiliary: 0, ttft_ms: 500, model_ms: 4000, tool_ms: 500, input_tokens: 2000, output_tokens: 250, tokens_per_s: 50, cache_hit: 0.75 }] };

  it("sums the run: turns, calls, tokens, the cache's share, times, the span, the sub-agents", () => {
    const s = summarizeUsage(usage.sessions.s1.agents[0]!, [usage.sessions.s1.agents[1]!], turns.turns as never);
    expect(s).toMatchObject({ turns: 2, calls: 4, auxiliary: 1, total: 4500, cacheHit: 0.75, modelMs: 8000, toolMs: 2000, ttftMs: 400, spanMs: 60_000, errors: 1, agents: { count: 1, total: 150, modelMs: 2000 } });
    // Weighted by what each turn wrote: 250 tokens at 25/s and 250 at 50/s.
    expect(s.rate).toBeCloseTo(500 / (10 + 5));
    // Without the usage figures, the turns say what they can.
    const bare = summarizeUsage(undefined, [], turns.turns as never);
    expect(bare).toMatchObject({ turns: 2, calls: 4, total: 4500, cacheHit: null, spanMs: null });
  });

  it("draws the figures and opens the trajectory of the open session in place", async () => {
    const s = scripted((method) => (method === "observability.usage" ? usage : method === "observability.turns" ? turns : NOT_DECLARED), { current: session });
    const { container } = drawn(s.host, "usage");
    await act(tick);
    const cell = (id: string) => container.querySelector(`[data-cell="${id}"] .v`)?.textContent;
    expect(cell("turns")).toBe("2");
    expect(cell("calls")).toBe("4 +1");
    expect(cell("hit")).toBe("75%");
    expect(container.querySelector('[data-testid="usage-agents"]')).not.toBeNull();
    expect(s.calls.find((c) => c.method === "observability.turns")?.params).toEqual({ instance: "main", session_id: "s1", space: "sessions" });
    fireEvent.click(container.querySelector('[data-testid="usage-open-trajectory"]')!);
    expect(s.shown).toEqual([TRAJECTORY_VIEW]);
    expect(s.opened).toEqual([]);
  });

  it("splits the last turn that ended three ways, as the engine split it", async () => {
    const s = scripted((method) => (method === "observability.usage" ? usage : method === "observability.turns" ? turns : NOT_DECLARED), { current: session });
    const { container } = drawn(s.host, "usage");
    await act(tick);
    expect(container.querySelector('[data-testid="usage-last-turn"]')).toBeNull();
    await act(async () => {
      s.event("other", { kind: "turn_complete", usage_breakdown: { own: { input_tokens: 9 } } });
      s.event("s1", { kind: "turn_complete", stop_reason: "end_turn", usage_breakdown: { own: { input_tokens: 100, output_tokens: 20 }, side: { input_tokens: 5 }, delegates: { input_tokens: 30, cache_read_input_tokens: 70 } } });
    });
    const part = (p: string) => container.querySelector(`[data-testid="usage-last-turn"] [data-part="${p}"]`)?.textContent;
    expect(part("own")).toContain("120");
    expect(part("side")).toContain("5");
    expect(part("delegates")).toContain("100");
  });

  it("with no recording says so, and opens another session's trajectory where it belongs", async () => {
    const s = scripted((method) => (method === "observability.usage" ? { sessions: {} } : method === "observability.turns" ? { turns: [] } : NOT_DECLARED), { current: { instance: "main", sessionId: "other" } });
    const { container } = drawn(s.host, "usage");
    await act(tick);
    expect(container.querySelector('[data-testid="usage-none"]')).not.toBeNull();
    fireEvent.click(container.querySelector('[data-testid="usage-open-trajectory"]')!);
    expect(s.opened).toEqual([{ instance: "main", sessionId: "s1", options: { switchSpace: true, view: TRAJECTORY_VIEW } }]);
  });
});
