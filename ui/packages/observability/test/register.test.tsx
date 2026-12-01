/**
 * What @harnix/observability registers: the trajectory as a view of the centre, and the context
 * (standing), usage and output tabs of the right column. The trajectory lists a session's calls by
 * turn, opens a call's inspector, and says which run it covers.
 */

import { afterEach, describe, expect, it } from "vitest";
import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { Registry, RegistryProvider } from "@harnix/react";

import { TRAJECTORY_VIEW, register } from "../src/index";
import { openAtTurn } from "../src/ledger";
import { NOT_DECLARED, call, scripted } from "./host";

afterEach(cleanup);

const tick = () => new Promise((r) => setTimeout(r, 0));

const TRACE = {
  calls: [
    call(0, { tools: [{ id: "tu-a", name: "Bash", input_preview: '{"command":"ls"}' }], output: { chars: 0, thinking_chars: 0, tool_uses: 1 } }),
    call(1, { step: 1, output: { chars: 12, thinking_chars: 0, tool_uses: 0, text_preview: "listed them" } }),
    call(2, { turn_id: null, purpose: "title" }),
  ],
  run: { created_at: "2025-11-15T09:46:40Z", generation: 1, earlier_run: true },
};
const OUTLINE = { turns: [{ turn_id: "t1", seq: 0, at: "2025-11-15T09:46:41Z", prompt: "list the files", reply: "listed them" }] };

function answering(method: string, params: unknown): unknown {
  switch (method) {
    case "observability.trace":
      return TRACE;
    case "observability.turns":
      return { turns: [{ turn: 0, calls: [0, 1], auxiliary: 1, started_at: 1000, duration_ms: 1500, ttft_ms: 100, model_ms: 1000, tool_ms: 500, input_tokens: 20, output_tokens: 10, cache_hit: 0.5, tokens_per_s: 12, context_tokens: 300, context_delta: 300 }] };
    case "harnix.session.outline":
      return OUTLINE;
    case "engine.session.entries":
      return { entries: [{ ns: "harnix.feedback", event: "rating", payload: { turn_id: "t1", rating: "up", at: 1, by: "d" } }] };
    case "observability.trace.call":
      return {
        input: { system: [{ source: "scene.main", text: "You are…" }], tools: [{ name: "Bash" }], messages: [{ role: "user", content: "list the files" }], model: "m", max_tokens: 100 },
        output: { text: "", thinking_chars: 0, tool_uses: [{ id: "tu-a", name: "Bash", input: { command: "ls" } }], tool_results: [{ id: "tu-a", text: "a.txt", chars: 5, is_error: false }], status: "ok" },
      };
    default:
      return NOT_DECLARED;
  }
}

describe("what is registered", () => {
  it("the trajectory view; the context tab standing, the usage tab with a guide entry, the output tab one a task; a person's message's two changes; and nothing else", () => {
    const alone = new Registry();
    alone.activate("observability", () => register(alone, scripted(() => ({})).host));
    alone.settle();
    expect(alone.at("conversation.view").map((v) => v.id)).toEqual([TRAJECTORY_VIEW]);
    expect(alone.at("sidebar.tab").map((t) => [t.kind, t.priority, t.pinned ?? false, t.guide?.length ?? 0, t.multiple ?? false])).toEqual([
      ["context", "builtin", true, 0, false],
      ["usage", "builtin", false, 1, false],
      ["output", "builtin", false, 0, true],
    ]);
    expect(alone.at("session.action").map((a) => [a.id, a.at])).toEqual([
      ["observability.output", ["tool"]],
      ["observability.message.edit", ["message"]],
      ["observability.message.drop", ["message"]],
    ]);
    expect(alone.definitions().map((d) => d.name)).toEqual(["observability.usage.section"]);
    expect(alone.refusals()).toEqual([]);
  });
});

describe("the trajectory", () => {
  function drawn(host: ReturnType<typeof scripted>["host"]) {
    const r = new Registry();
    r.register("space", { id: "sessions", icon: "chat", title: () => "Sessions" }, "test");
    r.activate("observability", () => register(r, host));
    r.settle();
    const view = r.at("conversation.view")[0]!;
    return render(<RegistryProvider registry={r}>{view.render({ instance: "main", sessionId: "s1" })}</RegistryProvider>);
  }

  it("lists the turn's words, its calls with their tools and the call beside it, the feedback on the last call, and the run", async () => {
    const s = scripted(answering);
    const { container } = drawn(s.host);
    await act(tick);
    expect(container.querySelector('[data-testid="trajectory"]')).not.toBeNull();
    // Every read of the session claims the front space's.
    expect(s.calls.find((c) => c.method === "observability.trace")?.params).toEqual({ instance: "main", session_id: "s1", space: "sessions" });
    expect(container.querySelectorAll('[data-testid="turn-row"]')).toHaveLength(1);
    expect(container.querySelector('[data-testid="traj-user"]')?.textContent).toContain("list the files");
    const calls = container.querySelectorAll('[data-testid="system-call"]');
    expect(calls).toHaveLength(2);
    expect(container.querySelector('[data-testid="system-call-tool"]')?.textContent).toContain("Bash");
    expect(container.querySelector('[data-testid="traj-aux"]')?.getAttribute("data-purpose")).toBe("title");
    expect(container.querySelector('[data-testid="traj-feedback"]')?.getAttribute("data-rating")).toBe("up");
    expect(calls[1]?.getAttribute("data-feedback")).toBe("up");
    expect(container.querySelector('[data-testid="run-note"]')?.getAttribute("data-earlier")).toBe("true");
    // The turn's sums, on its row: the cache's share, the context as a change or a total.
    expect(container.querySelector('[data-testid="turn-cache"]')?.textContent).toBe("50%");
    expect(container.querySelector('[data-testid="turn-context"]')?.textContent).toBe("+300");
    fireEvent.click(container.querySelector('[data-testid="turns-total"]')!);
    expect(container.querySelector('[data-testid="turn-context"]')?.textContent).toBe("300");
    expect(container.querySelector('[data-testid="calls-timeline"] [data-testid="timeline-call"]')).not.toBeNull();
    expect(container.querySelector('[data-testid="traj-earlier"]')).toBeNull();
  });

  it("lists the earlier runs that are kept and reads the one chosen, in place of the note that earlier runs are gone", async () => {
    const OLD = { calls: [call(0, { turn: 3 })], run: { created_at: "2025-11-14T09:00:00Z", generation: 77, earlier_run: false } };
    const s = scripted((method, params) => {
      if (method === "observability.runs") return { runs: [{ name: "1763110800000", started_ms: 1763110800000, calls: 1, bytes: 4096 }] };
      if (method === "observability.trace" && (params as { run?: string }).run) return OLD;
      if (method === "observability.turns" && (params as { run?: string }).run) return { turns: [] };
      return answering(method, params);
    });
    const { container } = drawn(s.host);
    await act(tick);
    const select = container.querySelector('[data-testid="run-select"]') as HTMLSelectElement;
    expect([...select.options].map((o) => o.value)).toEqual(["", "1763110800000"]);
    expect(select.value).toBe("");
    // The current run has calls: it stays; and the earlier-run-is-gone note gives way to the choice.
    expect(container.querySelector('[data-testid="run-note"]')?.getAttribute("data-earlier")).toBeNull();
    expect(container.querySelectorAll('[data-testid="system-call"]')).toHaveLength(2);
    fireEvent.change(select, { target: { value: "1763110800000" } });
    await act(tick);
    expect(s.calls.some((c) => c.method === "observability.trace" && (c.params as { run?: string }).run === "1763110800000")).toBe(true);
    expect(container.querySelectorAll('[data-testid="system-call"]')).toHaveLength(1);
    // An earlier run is rows only: opening a call says so rather than asking for it in full.
    fireEvent.click(container.querySelector('[data-testid="system-call"]')!);
    expect(container.querySelector('[data-testid="earlier-run-rows"]')).not.toBeNull();
    expect(s.calls.some((c) => c.method === "observability.trace.call")).toBe(false);
    fireEvent.change(select, { target: { value: "" } });
    await act(tick);
    expect(container.querySelectorAll('[data-testid="system-call"]')).toHaveLength(2);
  });

  it("marks the turn the usage summary asked for, once", async () => {
    const s = scripted(answering, { current: { instance: "main", sessionId: "s1" } });
    await openAtTurn(s.host, { instance: "main", sessionId: "s1" }, "t1");
    const first = drawn(s.host);
    await act(tick);
    expect(first.container.querySelector('[data-testid="turn-row"]')?.getAttribute("data-located")).toBe("true");
    first.unmount();
    const again = drawn(s.host);
    await act(tick);
    expect(again.container.querySelector('[data-testid="turn-row"]')?.getAttribute("data-located")).toBeNull();
  });

  it("opens on the newest earlier run when the current one has no recording yet", async () => {
    const s = scripted((method, params) => {
      if (method === "observability.runs") return { runs: [{ name: "5", started_ms: 5, calls: 1, bytes: 1 }] };
      if (method === "observability.trace") return (params as { run?: string }).run ? { calls: [call(0)], run: { created_at: "2025-11-14T09:00:00Z", generation: 5 } } : { recording: false, calls: [], run: null };
      return answering(method, params);
    });
    const { container } = drawn(s.host);
    await act(tick);
    expect((container.querySelector('[data-testid="run-select"]') as HTMLSelectElement).value).toBe("5");
    expect(container.querySelectorAll('[data-testid="system-call"]')).toHaveLength(1);
  });

  it("narrows to the failed calls or the ones that called a tool, searches, and opens a call's inspector beside the rows", async () => {
    const s = scripted((method, params) => (method === "observability.trace" ? { ...TRACE, calls: [TRACE.calls[0], { ...TRACE.calls[1], status: "error", error: { message: "overloaded" } }] } : answering(method, params)));
    const { container } = drawn(s.host);
    await act(tick);
    const calls = () => container.querySelectorAll('[data-testid="system-call"]');
    // The filter is a radio group of the primitive: the chosen one is checked.
    const filters = container.querySelector('[role="radiogroup"][aria-label="Show calls"]')!;
    expect(filters.querySelector('[data-filter="all"]')?.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(container.querySelector('[data-filter="failed"]')!);
    expect(filters.querySelector('[data-filter="failed"]')?.getAttribute("aria-checked")).toBe("true");
    expect([...calls()].map((c) => c.getAttribute("data-call"))).toEqual(["1"]);
    fireEvent.click(container.querySelector('[data-filter="tools"]')!);
    expect([...calls()].map((c) => c.getAttribute("data-call"))).toEqual(["0"]);
    fireEvent.click(container.querySelector('[data-filter="all"]')!);
    expect(calls()).toHaveLength(2);
    // Folded away, a search still finds the tool call.
    fireEvent.click(container.querySelector('[data-testid="traj-fold-turns"]')!);
    expect(calls()).toHaveLength(0);
    fireEvent.change(container.querySelector('[data-testid="calls-search"]')!, { target: { value: "ls" } });
    expect([...calls()].map((c) => c.getAttribute("data-call"))).toEqual(["0"]);
    fireEvent.change(container.querySelector('[data-testid="calls-search"]')!, { target: { value: "nothing says this" } });
    expect(container.querySelector('[data-testid="calls-none"]')).not.toBeNull();
    fireEvent.change(container.querySelector('[data-testid="calls-search"]')!, { target: { value: "" } });
    fireEvent.click(container.querySelector('[data-testid="traj-fold-turns"]')!);

    fireEvent.click(container.querySelector('[data-testid="jump-to-failure"]')!);
    await act(tick);
    const detail = container.querySelector('[data-testid="call-detail"]')!;
    expect(detail.getAttribute("data-call")).toBe("1");
    // Beside the rows, not in their place.
    expect(calls()).toHaveLength(2);
    expect(container.querySelector('[data-testid="call-compare"]')?.getAttribute("role")).toBe("switch");
    expect(container.querySelector('[data-testid="traj-turn-chart"]')?.getAttribute("role")).toBe("switch");
    fireEvent.click(container.querySelector('[data-testid="call-back"]')!);
    expect(container.querySelector('[data-testid="call-detail"]')).toBeNull();
  });

  it("offers to send a call again only where the developer tools are, handing them the call and its recording's generation", async () => {
    const s = scripted(answering);
    const { container, unmount } = drawn(s.host);
    await act(tick);
    fireEvent.click(container.querySelector('[data-testid="system-call"]')!);
    await act(tick);
    expect(container.querySelector('[data-testid="call-detail"]')).not.toBeNull();
    expect(container.querySelector('[data-testid="call-rerun"]')).toBeNull();
    unmount();

    const navigated: unknown[] = [];
    const dev = scripted(answering);
    Object.assign(dev.host, {
      extensions: { list: () => [{ id: "devtools", enabled: true }], onChange: () => () => undefined },
      navigate: { open: async (target: unknown) => void navigated.push(target) },
    });
    const page = drawn(dev.host);
    await act(tick);
    fireEvent.click(page.container.querySelector('[data-testid="system-call"]')!);
    await act(tick);
    fireEvent.click(page.container.querySelector('[data-testid="call-rerun"]')!);
    expect(navigated).toEqual([{ space: "devtools", selection: { rerun: { instance: "main", session_id: "s1", index: 0, generation: 1 } } }]);
  });

  it("reads again when a turn of the session settles, and says a failure in its own words", async () => {
    const s = scripted(answering);
    const { container } = drawn(s.host);
    await act(tick);
    const reads = () => s.calls.filter((c) => c.method === "observability.trace").length;
    expect(reads()).toBe(1);
    act(() => s.settle("other"));
    await act(tick);
    expect(reads()).toBe(1);
    act(() => s.settle("s1"));
    await act(tick);
    expect(reads()).toBe(2);
    // The second read asks only for what came after the calls already settled.
    const traces = s.calls.filter((c) => c.method === "observability.trace").map((c) => c.params);
    expect(traces[0]).not.toHaveProperty("after_index");
    expect(traces[1]).toMatchObject({ after_index: 2 });

    const failing = scripted((method, params) => (method === "observability.trace" ? Object.assign(new Error("busy"), { code: -32015 }) : answering(method, params)));
    const failed = drawn(failing.host);
    await act(tick);
    expect(failed.container.querySelector('[data-testid="system-calls-failed"]')?.getAttribute("data-code")).toBe("-32015");
  });
});
