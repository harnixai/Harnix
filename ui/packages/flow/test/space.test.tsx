/**
 * The flow space against a fake host: what is selected on the right is the
 * conversation in the middle (a flow's own, a run's main session, the general one), the line over
 * the composer, the right column's tabs with their first rows, a run's state, time, tokens and
 * sub-agents, the guide, a dry run's controls, and the message a dry run's session task would have
 * been sent.
 */

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { HostProvider, Registry, setLocale, type HostSessionRef, type HostApi } from "@harnix/react";

import { getAdvanced, setAdvanced } from "../src/advanced";
import { toolTarget } from "../src/model";
import { FlowSidebar } from "../src/sidebar";
import { registerFlowSpace } from "../src/space";
import { ToolTargetLine } from "../src/ToolTarget";
import { FlowSpaceState } from "../src/state";
import { StationPanel } from "../src/StationPanel";
import { registerFlowStrings } from "../src/strings";
import { DryControls, EmptyConversation, FlowSecondary, FlowsTab, FocusNotice, ReferenceTab, RunsTab, type FlowTabs } from "../src/tabs";
import type { DefInfo, DefSummary, FlowDef, RunView, TaskRec } from "../src/types";

afterEach(() => {
  cleanup();
  setAdvanced(false);
});
setLocale("en");
registerFlowStrings(new Registry());

const DEF: FlowDef = {
  name: "example-review",
  title: "Example: review and approve",
  stations: [
    { id: "review", executor: { kind: "session", scene: "flow-harnix" }, skill: "review", output: { type: "object" }, exit: [{ kind: "output" }] },
    { id: "approve", exit: [{ kind: "confirm" }], rework_to: ["review"] },
    { id: "sign", needs: ["approve"], executor: { kind: "external", who: "clerk" }, output: { type: "object" }, exit: [{ kind: "output" }] },
  ],
};

const DEFS: DefSummary[] = [
  { name: "example-review", title: "Example: review and approve", digest: "aaaa1111", origin: "builtin", valid: true, inputs: { type: "object", properties: {}, required: [] } },
  { name: "broken", title: "Broken", digest: "bbbb", origin: "user", valid: false, inputs: { type: "object", properties: {}, required: [] } },
];

const INFO: DefInfo = {
  def: DEF,
  yaml: "name: example-review\n",
  digest: "aaaa1111",
  parts: { skills: { review: "Look at the subject." }, rules: { "no-secrets": "# No secrets\n\nNever." }, gates: { gone: null } },
  hooks: [{ name: "erp", title: "ERP", on: ["run.finished"], kind: "webhook", action: "https://erp.example/h" }],
  stations: { review: { rules: ["no-secrets"], permissions: [{ effect: "deny", tools: ["Write"], from: "policy read-only" }] } },
  origin: "builtin",
  valid: true,
  problems: [],
};

const DRY: RunView = {
  record: {
    format: 1,
    id: "dry-example-review-1",
    flow: "example-review",
    def_digest: "aaaa1111",
    subject: "dry-run",
    status: "active",
    rev: 2,
    created_at: 2,
    created_by: { kind: "device", id: "d" },
    inputs: {},
    seq: 2,
    workspace: "scratch",
    trigger: { kind: "manual", by: { kind: "device", id: "d" } },
    def: DEF,
    stations: {
      review: {
        status: "passed",
        round: 1, rounds_total: 1, auto_reworks: 0,
        tasks: [
          {
            id: "review",
            status: "submitted",
            attempt: 1,
            output: { summary: "" },
            preview: { round: 1, attempt: 1, scene: "flow-harnix", delivery: "flow_submit", message: "# Flow protocol\n\n## Skill `review`\nLook at the subject." },
          } as TaskRec,
        ],
      },
      approve: { status: "working", round: 1, rounds_total: 1, auto_reworks: 0, tasks: [] },
      sign: { status: "pending", round: 0, rounds_total: 0, auto_reworks: 0 },
    },
  },
  unmet: {},
};

/** A host whose topics can be pushed to, with an open session, a front space and a right column. */
function fakeHost(answers: Record<string, unknown> = {}) {
  const calls: [string, unknown][] = [];
  const topics = new Map<string, Set<(v: unknown) => void>>();
  const values = new Map<string, unknown>();
  const changes = new Set<(s: HostSessionRef | null) => void>();
  const tabFns = new Set<(tab: string) => void>();
  let current: HostSessionRef | null = { instance: "main", sessionId: "s1" };
  let front = "flow";
  let tab = "flow.flows";
  const keyOf = (topic: string, params?: Record<string, unknown>) => `${topic} ${JSON.stringify(params ?? {})}`;
  const opened: HostSessionRef[] = [];
  const inserted: [string, unknown][] = [];
  const setCurrent = (session: HostSessionRef | null) => {
    current = session;
    for (const fn of [...changes]) fn(session);
  };
  const host = {
    call: vi.fn(async (method: string, params?: unknown) => {
      calls.push([method, params]);
      const answer = answers[method];
      return typeof answer === "function" ? (answer as (p: unknown) => unknown)(params) : (answer ?? null);
    }),
    subscribe: vi.fn((topic: string, params: Record<string, unknown> | undefined, fn: (v: unknown) => void) => {
      const key = keyOf(topic, params);
      const set = topics.get(key) ?? new Set();
      set.add(fn);
      topics.set(key, set);
      if (values.has(key)) fn(values.get(key));
      return () => set.delete(fn);
    }),
    session: {
      current: () => current,
      onChange: (fn: (s: HostSessionRef | null) => void) => {
        changes.add(fn);
        return () => changes.delete(fn);
      },
      open: vi.fn(async (ref: HostSessionRef) => {
        opened.push(ref);
        setCurrent(ref);
      }),
    },
    spaces: {
      current: () => front,
      switch: vi.fn(async (id: string) => {
        front = id;
        for (const fn of [...changes]) fn(current);
      }),
    },
    details: {
      open: vi.fn(),
      tab: () => tab,
      onTab: (fn: (tab: string) => void) => {
        tabFns.add(fn);
        return () => tabFns.delete(fn);
      },
    },
    composer: { insert: vi.fn((text: string, options?: unknown) => inserted.push([text, options])) },
    redraw: vi.fn(),
    t: (k: string) => k,
  } as unknown as HostApi;
  return {
    host,
    calls,
    opened,
    inserted,
    push(topic: string, params: Record<string, unknown> | undefined, value: unknown) {
      const key = keyOf(topic, params);
      values.set(key, value);
      for (const fn of [...(topics.get(key) ?? [])]) fn(value);
    },
    open(session: HostSessionRef | null, space = "flow") {
      front = space;
      setCurrent(session);
    },
    tab(next: string) {
      tab = next;
      for (const fn of [...tabFns]) fn(next);
    },
  };
}

/** `session {flow?}`: `f-<flow>` for a flow's conversation, `general` for the general one. */
const conversations = (p: { flow?: string }) => ({ instance: "main", session_id: p?.flow ? `f-${p.flow}` : "general", flow: p?.flow ?? null });
const ids = (refs: HostSessionRef[]) => refs.map((r) => r.sessionId);
const settle = () => act(async () => {});

describe("what is selected on the right is what the middle talks to", () => {
  it("a flow: its own conversation; nothing: the general one; no focus is sent", async () => {
    const fake = fakeHost({ "flow.session": conversations });
    const state = new FlowSpaceState();
    state.attach(fake.host);
    await settle();
    state.selectFlow("example-review");
    await settle();
    expect(ids(fake.opened)).toEqual(["f-example-review"]);
    expect(fake.calls).toContainEqual(["flow.session", { flow: "example-review" }]);
    state.selectFlow(null);
    await settle();
    expect(ids(fake.opened)).toEqual(["f-example-review", "general"]);
    expect(fake.calls.some(([m]) => m === "flow.focus")).toBe(false);
  });

  it("a run: its main session; the tab in front decides; the reference tab leaves the middle as it is", async () => {
    const fake = fakeHost({
      "flow.session": conversations,
      "flow.get": { record: { id: "example-review-1", flow: "example-review", session_keys: { "@main": { id: "main/main-1" } } } },
    });
    const state = new FlowSpaceState();
    state.attach(fake.host);
    state.selectFlow("example-review");
    await settle();
    act(() => fake.tab("flow.runs"));
    await settle();
    // Nothing selected in the runs tab: the general conversation.
    expect(ids(fake.opened).at(-1)).toBe("general");
    state.showRun("example-review-1");
    await settle();
    expect(fake.opened.at(-1)).toEqual({ instance: "main", sessionId: "main-1" });
    act(() => fake.tab("flow.flows"));
    await settle();
    expect(ids(fake.opened).at(-1)).toBe("f-example-review");
    const opened = fake.opened.length;
    act(() => fake.tab("flow.reference"));
    await settle();
    expect(fake.opened.length).toBe(opened);
    expect(ids(fake.opened).at(-1)).toBe("f-example-review");
  });

  it("puts the middle on the selection when the space comes to the front", async () => {
    const fake = fakeHost({ "flow.session": conversations });
    act(() => fake.open({ instance: "main", sessionId: "x" }, "sessions"));
    const state = new FlowSpaceState();
    state.attach(fake.host);
    state.selectFlow("example-review");
    await settle();
    expect(fake.opened).toEqual([]);
    act(() => fake.open({ instance: "main", sessionId: "last" }, "flow"));
    await settle();
    expect(ids(fake.opened)).toEqual(["f-example-review"]);
  });

  it("does nothing while another space is in front, and drops an answer a later switch overtook", async () => {
    let slow: (v: unknown) => void = () => {};
    const fake = fakeHost({
      "flow.session": (p: { flow?: string }) => (p.flow === "slow" ? new Promise((r) => (slow = r)) : conversations(p)),
    });
    const state = new FlowSpaceState();
    state.attach(fake.host);
    act(() => fake.open({ instance: "main", sessionId: "x" }, "sessions"));
    state.selectFlow("example-review");
    await settle();
    expect(fake.opened).toEqual([]);
    act(() => fake.open({ instance: "main", sessionId: "s1" }, "flow"));
    state.selectFlow("slow");
    state.selectFlow("broken");
    await settle();
    await act(async () => slow(conversations({ flow: "slow" })));
    expect(ids(fake.opened)).toEqual(["f-broken"]);
  });

  it("follows the topic: a flow the general conversation created is selected, a deleted one clears it", async () => {
    const fake = fakeHost();
    const state = new FlowSpaceState();
    state.attach(fake.host);
    const topic = { instance: "main", session_id: "s1" };
    act(() => fake.push("flow.focus", topic, { flow: null }));
    expect(state.get().flow).toBe(null);
    act(() => fake.push("flow.focus", topic, { flow: "authored" }));
    expect(state.get()).toMatchObject({ flow: "authored", run: null });
    expect(state.focusOf()).toBe("authored");
    act(() => fake.push("flow.focus", topic, { flow: null }));
    expect(state.get().flow).toBe(null);
    // A run selected: the topic does not take the selection over.
    state.showRun("r-1");
    act(() => fake.push("flow.focus", topic, { flow: "other" }));
    expect(state.get()).toMatchObject({ flow: null, run: "r-1" });
  });
});

describe("the general conversation's name", () => {
  it("is named in the page's language, once, when it is opened", async () => {
    setLocale("zh-CN");
    try {
      const fake = fakeHost({ "flow.session": conversations });
      const state = new FlowSpaceState();
      state.attach(fake.host);
      await state.openGeneral();
      await state.openGeneral();
      await settle();
      expect(fake.calls.filter(([m]) => m === "engine.session.rename")).toEqual([["engine.session.rename", { instance: "main", session_id: "general", name: "流程 · 通用会话" }]]);
    } finally {
      setLocale("en");
    }
  });
});

describe("the line over the composer", () => {
  it("names the conversation's flow, or says it is the general one", async () => {
    const fake = fakeHost();
    fake.push("flow.defs", {}, DEFS);
    const state = new FlowSpaceState();
    render(
      <HostProvider host={fake.host}>
        <FocusNotice state={state} session={{ instance: "main", sessionId: "s1" }} />
      </HostProvider>,
    );
    const notice = screen.getByTestId("flow-focus-notice");
    expect(notice.dataset.flow).toBe("");
    expect(notice.textContent).toContain("The general conversation");
    act(() => fake.push("flow.focus", { instance: "main", session_id: "s1" }, { flow: "example-review" }));
    expect(screen.getByTestId("flow-focus-notice").dataset.flow).toBe("example-review");
    expect(screen.getByTestId("flow-focus-notice").textContent).toContain("This conversation is for Example: review and approve");
  });

  it("is what the space gives the shell", () => {
    const r = new Registry();
    const flow = registerFlowSpace(r);
    const space = r.at("space")[0]!;
    expect(space.conversation?.notice?.()).toContain("general conversation");
    flow.state.selectFlow("example-review");
    expect(space.conversation?.notice?.()).toContain("example-review");
    expect(flow.state.tabs).toEqual(flow.tabs);
  });

  it("the selection's details are the second side panel, kept while the reference is read; closing it hides the panel until the next pick, not the selection or the middle", async () => {
    const fake = fakeHost({ "flow.session": conversations });
    const r = new Registry();
    const flow = registerFlowSpace(r, { host: fake.host });
    const space = r.at("space")[0]!;
    expect(space.center?.secondary?.()).toBeNull();
    flow.state.selectFlow("example-review");
    await settle();
    const panel = space.center?.secondary?.();
    expect(panel?.key).toBe("flow:example-review");
    expect(panel?.title()).toBe("Flow · example-review");
    expect(panel?.width).toBe(560);
    const before = ids(fake.opened);
    panel?.onClose?.();
    expect(flow.state.get().flow).toBe("example-review");
    expect(space.center?.secondary?.()).toBeNull();
    expect(ids(fake.opened)).toEqual(before);
    // Picked again: the panel is back.
    flow.state.selectFlow("example-review");
    expect(space.center?.secondary?.()?.key).toBe("flow:example-review");
    // The runs tab: its run's.
    flow.state.showRun("example-review-1");
    act(() => fake.tab("flow.runs"));
    expect(space.center?.secondary?.()?.key).toBe("run:example-review-1");
    // The reference tab: read beside what was shown, which stays — while it is the selection.
    act(() => fake.tab("flow.reference"));
    expect(space.center?.secondary?.()?.key).toBe("run:example-review-1");
    flow.state.showRun(null);
    expect(space.center?.secondary?.()).toBeNull();
  });

  it("an empty conversation says what it is for", async () => {
    const fake = fakeHost({ "flow.session": conversations });
    fake.push("flow.defs", {}, DEFS);
    const state = new FlowSpaceState();
    const r = render(
      <HostProvider host={fake.host}>
        <EmptyConversation state={state} session={{ instance: "main", sessionId: "s1" }} />
      </HostProvider>,
    );
    expect(screen.getByTestId("flow-empty-conversation").dataset.kind).toBe("general");
    act(() => fake.push("flow.focus", { instance: "main", session_id: "s1" }, { flow: "example-review" }));
    expect(screen.getByTestId("flow-empty-conversation").dataset.kind).toBe("flow");
    expect(screen.getByTestId("flow-empty-conversation").textContent).toContain("Example: review and approve");
    // Another session than this space's open one: nothing.
    r.rerender(
      <HostProvider host={fake.host}>
        <EmptyConversation state={state} session={{ instance: "main", sessionId: "other" }} />
      </HostProvider>,
    );
    expect(screen.queryByTestId("flow-empty-conversation")).toBeNull();
  });
});

const TABS: FlowTabs = { flows: "flow.flows", runs: "flow.runs", reference: "flow.reference" };

describe("流程", () => {
  it("lists the flows with their origin and validity, filtered and sorted; adds in the general conversation", async () => {
    setAdvanced(true);
    const fake = fakeHost({ "flow.session": conversations });
    fake.push("flow.defs", {}, [...DEFS, { name: "alpha", title: "Zed", digest: "z", origin: "override", valid: true }]);
    const state = new FlowSpaceState();
    render(
      <HostProvider host={fake.host}>
        <FlowsTab state={state} tabs={TABS} />
      </HostProvider>,
    );
    const names = () => [...screen.getByTestId("flow-def-list").querySelectorAll("button")].map((b) => b.dataset.testid);
    expect(names()).toEqual(["flow-def-alpha", "flow-def-broken", "flow-def-example-review"]);
    expect(screen.getByTestId("flow-def-example-review").dataset.origin).toBe("builtin");
    expect(screen.getByTestId("flow-def-broken").dataset.valid).toBe("false");
    fireEvent.change(screen.getByTestId("flow-sort-flows"), { target: { value: "title" } });
    expect(names()).toEqual(["flow-def-broken", "flow-def-example-review", "flow-def-alpha"]);
    fireEvent.change(screen.getByTestId("flow-filter-valid"), { target: { value: "valid" } });
    expect(names()).toEqual(["flow-def-example-review", "flow-def-alpha"]);
    fireEvent.change(screen.getByTestId("flow-filter-origin"), { target: { value: "override" } });
    expect(names()).toEqual(["flow-def-alpha"]);
    fireEvent.change(screen.getByTestId("flow-filter-origin"), { target: { value: "" } });
    fireEvent.change(screen.getByTestId("flow-filter-name"), { target: { value: "review" } });
    expect(names()).toEqual(["flow-def-example-review"]);

    state.attach(fake.host);
    await act(async () => fireEvent.click(screen.getByTestId("flow-add")));
    expect(ids(fake.opened).at(-1)).toBe("general");
    expect(fake.inserted).toEqual([["Create a new flow: ", { session: { instance: "main", sessionId: "general" } }]]);
  });

  it("names the plugin a plugin's flow comes from, and filters by it", () => {
    const fake = fakeHost({ "flow.session": conversations });
    fake.push("flow.defs", {}, [...DEFS, { name: "plugged", title: "Plugged", digest: "p", origin: "plugin", source: "acme-review", valid: true, inputs: { type: "object" } }]);
    render(
      <HostProvider host={fake.host}>
        <FlowsTab state={new FlowSpaceState()} tabs={TABS} />
      </HostProvider>,
    );
    expect(screen.getByTestId("flow-def-plugged").dataset.origin).toBe("plugin");
    expect(screen.getByTestId("flow-def-origin-plugged").textContent).toBe("Plugin: acme-review");
    fireEvent.change(screen.getByTestId("flow-filter-origin"), { target: { value: "plugin" } });
    expect([...screen.getByTestId("flow-def-list").querySelectorAll("button")].map((b) => b.dataset.testid)).toEqual(["flow-def-plugged"]);
  });

  it("draws the selected one beside: diagram, definition, parts and hooks, read-only YAML; a dry run started here is shown in the runs tab", async () => {
    setAdvanced(true);
    const fake = fakeHost({
      "flow.def": INFO,
      "flow.session": conversations,
      "flow.dry_run.start": { run: "dry-example-review-2" },
      "flow.hooks": [{ name: "erp", title: "ERP", on: ["run.finished"], kind: "webhook", action: "https://erp.example/h", last: { at: 5, event: "run.finished", status: "failed", error: "HTTP 502" } }],
    });
    fake.push("flow.defs", {}, DEFS);
    const state = new FlowSpaceState();
    render(
      <HostProvider host={fake.host}>
        <FlowsTab state={state} tabs={TABS} />
        <FlowSecondary state={state} tabs={TABS} />
      </HostProvider>,
    );
    expect(screen.getByTestId("flow-pick-hint")).toBeTruthy();
    expect(screen.queryByTestId("flow-detail")).toBeNull();
    await act(async () => fireEvent.click(screen.getByTestId("flow-def-example-review")));
    expect(ids(fake.opened)).toEqual(["f-example-review"]);
    expect(screen.queryByTestId("flow-pick-hint")).toBeNull();
    // The list is not the detail: the detail is its own panel.
    expect(screen.getByTestId("flow-flows").contains(screen.getByTestId("flow-detail"))).toBe(false);
    expect(screen.getByTestId("flow-detail").dataset.digest).toBe("aaaa1111");
    expect(screen.getByTestId("flow-diagram").querySelector("[data-testid=flow-graph]")?.getAttribute("data-mode")).toBe("definition");
    // The definition, station by station: who does it, its rules and permissions, its exits.
    expect(screen.getByTestId("flow-def-station-review").textContent).toContain("no-secrets");
    expect(screen.getByTestId("flow-def-permissions-review-0").dataset.effect).toBe("deny");
    expect(screen.getByTestId("flow-def-station-sign").textContent).toContain("external");
    // 配套: each part openable; one the packs lack says so; the hooks with their last delivery.
    expect(screen.getByTestId("flow-part-skill-review").textContent).toContain("Look at the subject.");
    expect(screen.getByTestId("flow-part-rule-no-secrets").textContent).toContain("No secrets");
    expect(screen.getByTestId("flow-part-gate-gone").dataset.missing).toBe("true");
    expect(screen.getByTestId("flow-hook-erp").dataset.last).toBe("failed");
    expect(screen.getByTestId("flow-hook-last-erp").textContent).toContain("HTTP 502");
    expect(screen.getByTestId("flow-yaml-text").textContent).toBe("name: example-review\n");
    // Nothing here edits a definition.
    expect(document.querySelector("textarea")).toBeNull();
    expect(fake.calls.some(([m]) => /app\.flow\.(save|delete|skill|validate)/.test(m))).toBe(false);
    fireEvent.click(screen.getByTestId("flow-node-review"));
    expect(screen.getByTestId("flow-station-panel").dataset.station).toBe("review");

    await act(async () => fireEvent.click(screen.getByTestId("flow-dry-start")));
    expect(fake.calls).toContainEqual(["flow.dry_run.start", { flow: "example-review" }]);
    expect(state.get().run).toBe("dry-example-review-2");
    expect(fake.host.details.open).toHaveBeenCalledWith("flow.runs");
  });

  it("a saved flow is read again: the list's digest changed", async () => {
    const fake = fakeHost({ "flow.def": INFO });
    fake.push("flow.defs", {}, DEFS);
    const state = new FlowSpaceState();
    state.selectFlow("example-review");
    render(
      <HostProvider host={fake.host}>
        <FlowsTab state={state} tabs={TABS} />
        <FlowSecondary state={state} tabs={TABS} />
      </HostProvider>,
    );
    await settle();
    const reads = () => fake.calls.filter(([m]) => m === "flow.def").length;
    const before = reads();
    act(() => fake.push("flow.defs", {}, [{ ...DEFS[0]!, digest: "cccc", title: "Changed" }, DEFS[1]!]));
    await settle();
    expect(reads()).toBe(before + 1);
    expect(screen.getByTestId("flow-def-example-review").textContent).toContain("Changed");
  });
});

const usage = (n: number) => ({ input_tokens: n, output_tokens: 0, turns: 1 });

const LIVE: RunView = {
  record: {
    ...DRY.record,
    id: "example-review-1",
    subject: "repo",
    created_at: 1_000,
    session_keys: { "@main": { id: "main/main-1" } },
    stations: {
      review: { status: "passed", round: 1, rounds_total: 1, auto_reworks: 0, entered_at: 1_000, left_at: 4_000, tasks: [{ id: "review", status: "submitted", attempt: 1, started_at: 1_000, ended_at: 4_000, usage: usage(1500) }] },
      approve: { status: "working", round: 1, rounds_total: 1, auto_reworks: 0, entered_at: 4_000, tasks: [] },
      sign: { status: "pending", round: 0, rounds_total: 0, auto_reworks: 0 },
    },
  },
  unmet: { approve: [{ kind: "confirm", label: "confirm", status: "wait", round: 1, at: 4_000 }] },
  phase: { state: "waiting", reason: "confirm", stations: ["approve"] },
};

describe("运行", () => {
  const RUNS = [
    { id: "example-review-1", flow: "example-review", subject: "repo", status: "active", created_at: 3, phase: { state: "waiting", reason: "confirm", stations: ["approve"] }, usage: usage(1500) },
    { id: "example-review-2", flow: "example-review", subject: "x", status: "active", created_at: 5, phase: { state: "pausing", stations: ["review"] }, usage: usage(200) },
    { id: "other-1", flow: "other", subject: "x", status: "finished", created_at: 4, finished_at: 9, phase: { state: "finished" } },
  ];

  it("every flow's runs and dry runs, filtered by state, flow and kind, sorted by start or tokens", () => {
    const fake = fakeHost();
    fake.push("flow.defs", {}, DEFS);
    fake.push("flow.runs", {}, RUNS);
    fake.push("flow.dry_runs", {}, [{ id: "dry-example-review-1", flow: "example-review", status: "active", created_at: 2 }]);
    const state = new FlowSpaceState();
    state.selectFlow("example-review");
    render(
      <HostProvider host={fake.host}>
        <RunsTab state={state} tabs={TABS} />
      </HostProvider>,
    );
    const rows = () => [...screen.getByTestId("flow-run-list").querySelectorAll("button")].map((b) => b.dataset.testid!.replace("flow-run-", ""));
    // The selected flow does not filter the runs: every flow's are here.
    expect(rows()).toEqual(["example-review-2", "other-1", "example-review-1", "dry-example-review-1"]);
    expect(screen.getByTestId("flow-run-dry-example-review-1").dataset.dry).toBe("true");
    expect(screen.getByTestId("flow-run-example-review-2").dataset.phase).toBe("pausing");
    expect(screen.getByTestId("flow-run-example-review-2").querySelector(".hx-flow-spin")).toBeTruthy();
    expect(screen.getByTestId("flow-run-example-review-1").textContent).toContain("Waiting to be confirmed");
    expect(screen.getByTestId("flow-run-example-review-1").textContent).toContain("1.5k tokens");
    // No "start" or "add" here.
    expect(screen.queryByTestId("flow-start-open")).toBeNull();
    expect(screen.queryByTestId("flow-add")).toBeNull();

    fireEvent.change(screen.getByTestId("flow-sort-runs"), { target: { value: "tokens" } });
    expect(rows()[0]).toBe("example-review-1");
    fireEvent.change(screen.getByTestId("flow-filter-kind"), { target: { value: "dry" } });
    expect(rows()).toEqual(["dry-example-review-1"]);
    fireEvent.change(screen.getByTestId("flow-filter-kind"), { target: { value: "" } });
    fireEvent.change(screen.getByTestId("flow-filter-flow"), { target: { value: "other" } });
    expect(rows()).toEqual(["other-1"]);
    fireEvent.change(screen.getByTestId("flow-filter-flow"), { target: { value: "" } });
    fireEvent.change(screen.getByTestId("flow-filter-state"), { target: { value: "waiting" } });
    expect(rows()).toEqual(["example-review-1"]);
  });

  it("a child run under the run it serves, marked; one whose parent is filtered out stands alone", () => {
    const fake = fakeHost();
    fake.push("flow.defs", {}, DEFS);
    fake.push("flow.runs", {}, [...RUNS, { id: "other-1-c1", flow: "example-review", subject: "x", status: "active", created_at: 8, parent: "other-1", phase: { state: "running" } }]);
    fake.push("flow.dry_runs", {}, []);
    const state = new FlowSpaceState();
    render(
      <HostProvider host={fake.host}>
        <RunsTab state={state} tabs={TABS} />
      </HostProvider>,
    );
    const rows = () => [...screen.getByTestId("flow-run-list").querySelectorAll("button")].map((b) => `${b.dataset.testid!.replace("flow-run-", "")}:${b.dataset.depth ?? 0}`);
    expect(rows()).toEqual(["example-review-2:0", "other-1:0", "other-1-c1:1", "example-review-1:0"]);
    expect(screen.getByTestId("flow-run-other-1-c1").querySelector(".hx-flow-child-mark")?.getAttribute("aria-label")).toBe("child run of other-1");
    fireEvent.change(screen.getByTestId("flow-filter-flow"), { target: { value: "example-review" } });
    expect(rows()).toEqual(["other-1-c1:0", "example-review-2:0", "example-review-1:0"]);
  });

  it("a run picked in the list selects its flow with it, so the left column opens on that flow with the run in it", async () => {
    const fake = fakeHost({
      "flow.session": conversations,
      "flow.get": { record: { id: "other-1", flow: "other", session_keys: { "@main": { id: "main/main-o" } } } },
    });
    fake.push("flow.defs", {}, [...DEFS, { name: "other", title: "Other", digest: "c", origin: "user", valid: true, inputs: { type: "object", properties: {}, required: [] } }]);
    fake.push("flow.runs", {}, RUNS);
    fake.push("flow.dry_runs", {}, []);
    const state = new FlowSpaceState();
    state.attach(fake.host);
    state.selectFlow("example-review");
    act(() => fake.tab("flow.runs"));
    await settle();
    render(
      <HostProvider host={fake.host}>
        <RunsTab state={state} tabs={TABS} />
        <FlowSidebar state={state} />
      </HostProvider>,
    );
    // Another flow's run: that flow is selected, the run under it on the left, current.
    fireEvent.click(screen.getByTestId("flow-run-list").querySelector('[data-testid="flow-run-other-1"]')!);
    await settle();
    expect(state.get()).toMatchObject({ flow: "other", run: "other-1" });
    expect(screen.getByTestId("flow-context").getAttribute("data-flow")).toBe("other");
    expect(screen.getByTestId("flow-context-flow-other").getAttribute("aria-current")).toBe("true");
    const left = screen.getByTestId("flow-context-runs").querySelector('[data-testid="flow-run-other-1"]')!;
    expect(left.getAttribute("aria-current")).toBe("true");
    expect(fake.opened.at(-1)).toEqual({ instance: "main", sessionId: "main-o" });
    // Picked again: the run is let go, the flow stays.
    fireEvent.click(screen.getByTestId("flow-run-list").querySelector('[data-testid="flow-run-other-1"]')!);
    await settle();
    expect(state.get()).toMatchObject({ flow: "other", run: null });
  });

  it("a run: its state, time and tokens per station, pause, and its sub-agents and tasks to open", async () => {
    const fake = fakeHost({
      "flow.get": LIVE,
      "flow.sessions": {
        main: { instance: "main", session_id: "main-1" },
        agents: [{ agent_session_id: "agent-1", instance: "main", agent_type: "flow-agent", description: "flow:example-review-1/review/review", flow: { station: "review", task: "review" }, status: "done" }],
        own: [{ station: "sign", task: "sign", session: { instance: "box", session_id: "own-1" } }],
        tasks: [{ task_id: "t1", kind: "agent", status: "done", started_ms: 1, ended_ms: 2001, detail: { agent_type: "reviewer", description: "flow:example-review-1/review/review" }, flow: { station: "review", task: "review" } }],
        sidechains: [{ session_id: "side-1", instance: "main", name: "a side chain" }],
      },
    });
    fake.push("flow.runs", {}, RUNS);
    fake.push("flow.run", { run: "example-review-1" }, LIVE);
    fake.tab("flow.runs");
    const state = new FlowSpaceState();
    render(
      <HostProvider host={fake.host}>
        <RunsTab state={state} tabs={TABS} />
        <FlowSecondary state={state} tabs={TABS} />
      </HostProvider>,
    );
    expect(screen.getByTestId("flow-run-pick-hint")).toBeTruthy();
    fireEvent.click(screen.getByTestId("flow-run-example-review-1"));
    await settle();
    expect(screen.getByTestId("flow-runs").contains(screen.getByTestId("flow-run-detail"))).toBe(false);
    expect(screen.getByTestId("flow-run-detail").dataset.run).toBe("example-review-1");
    expect(screen.getByTestId("flow-run-phase").dataset.phase).toBe("waiting");
    expect(screen.getByTestId("flow-run-phase").dataset.reason).toBe("confirm");
    expect(screen.getByTestId("flow-run-meta").dataset.tokens).toBe("1500");
    expect(screen.getByTestId("flow-node-review").dataset.tokens).toBe("1500");
    expect(screen.getByTestId("flow-node-review").dataset.elapsed).toBe("3000");
    expect(screen.getByTestId("flow-node-review").textContent).toContain("3s");

    await act(async () => fireEvent.click(screen.getByTestId("flow-pause-run")));
    expect(fake.calls).toContainEqual(["flow.pause", { run: "example-review-1" }]);

    expect(fake.calls).toContainEqual(["flow.sessions", { run: "example-review-1" }]);
    // The sub-agent the events showed is listed once (not again as Agix's task), and opens its own session.
    expect(screen.getByTestId("flow-agent-agent-1").textContent).toContain("review/review");
    expect(screen.queryByTestId("flow-task-of-main-t1")).toBeNull();
    await act(async () => fireEvent.click(screen.getByTestId("flow-agent-agent-1")));
    expect(fake.opened.at(-1)).toEqual({ instance: "main", sessionId: "agent-1" });
    await act(async () => fireEvent.click(screen.getByTestId("flow-open-main")));
    expect(fake.opened.at(-1)).toEqual({ instance: "main", sessionId: "main-1" });
    await act(async () => fireEvent.click(screen.getByTestId("flow-sidechain-side-1")));
    expect(fake.opened.at(-1)).toEqual({ instance: "main", sessionId: "side-1" });
    await act(async () => fireEvent.click(screen.getByTestId("flow-own-session-sign-sign")));
    expect(fake.opened.at(-1)).toEqual({ instance: "box", sessionId: "own-1" });
  });

  it("a paused run resumes; a dry run has its controls and no pause", async () => {
    const paused: RunView = { ...LIVE, record: { ...LIVE.record, paused: { by: { kind: "device", id: "d" }, at: 5 } }, phase: { state: "paused" } };
    const fake = fakeHost();
    fake.push("flow.runs", {}, [{ ...RUNS[0]!, phase: { state: "paused" } }]);
    fake.push("flow.dry_runs", {}, [{ id: "dry-example-review-1", flow: "example-review", status: "active", created_at: 2 }]);
    fake.push("flow.run", { run: "example-review-1" }, paused);
    fake.push("flow.run", { run: "dry-example-review-1" }, DRY);
    fake.tab("flow.runs");
    const state = new FlowSpaceState();
    render(
      <HostProvider host={fake.host}>
        <RunsTab state={state} tabs={TABS} />
        <FlowSecondary state={state} tabs={TABS} />
      </HostProvider>,
    );
    fireEvent.click(screen.getByTestId("flow-run-example-review-1"));
    expect(screen.getByTestId("flow-run-phase").dataset.phase).toBe("paused");
    await act(async () => fireEvent.click(screen.getByTestId("flow-resume-run")));
    expect(fake.calls).toContainEqual(["flow.resume", { run: "example-review-1" }]);

    fireEvent.click(screen.getByTestId("flow-run-dry-example-review-1"));
    expect(screen.getByTestId("flow-dry-controls")).toBeTruthy();
    expect(screen.queryByTestId("flow-pause-run")).toBeNull();
    expect(screen.queryByTestId("flow-run-sessions")).toBeNull();
    fireEvent.click(screen.getByTestId("flow-node-approve"));
    expect((screen.getByTestId("flow-confirm") as HTMLButtonElement).disabled).toBe(false);
  });
});

describe("参考", () => {
  const GROUPED =
    "# Flow guide\n\nIntro.\n\n1. **The skeleton**\n2. **Running**\n3. **Constraints and checks**\n4. **Interfaces to the outside**\n5. **Writing and trying**\n\n" +
    "## 1. The skeleton\n\n| Object | What it is |\n|---|---|\n| **Flow** | a definition |\n| **Exit condition** | all must hold |\n\n" +
    "## 2. Running\n\n| Object | What it is |\n|---|---|\n| **Sub-agent** (`kind: agent`) | a sub-agent |\n\n" +
    "## 3. Constraints and checks\n\n| | What | When | Stops |\n|---|---|---|---|\n| **Gate** | a check | exit | yes |\n\n| Object | What it is |\n|---|---|\n| **Gate** | `gates/<name>.yaml` |\n\n" +
    "## 4. Interfaces to the outside\n\nText.\n\n## 5. Writing and trying\n\nText.\n\n## A run's states\n\nMore.\n";

  it("the framework above the guide: its elements in the guide's group colours; a click goes to the row, or the group", async () => {
    const fake = fakeHost({ "flow.guide": () => ({ text: GROUPED, lang: "en" }), "flow.catalog": {}, "flow.schema": {} });
    const state = new FlowSpaceState();
    render(
      <HostProvider host={fake.host}>
        <ReferenceTab state={state} />
      </HostProvider>,
    );
    await settle();
    const fw = screen.getByTestId("flow-framework");
    // Above the guide, the catalog after it.
    const order = [fw, screen.getByTestId("flow-guide"), screen.getByTestId("flow-catalog")];
    expect(order.every((el, i) => i === 0 || (order[i - 1]!.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0)).toBe(true);
    expect(screen.getByTestId("flow-fw-gate").dataset.group).toBe("3");
    expect(screen.getByTestId("flow-fw-hook").dataset.group).toBe("4");
    expect(screen.getByTestId("flow-fw-pack").dataset.group).toBe("5");
    for (const g of [1, 2, 3, 4, 5]) {
      expect(screen.getByTestId(`flow-fw-legend-${g}`)).toBeTruthy();
      expect(screen.getByTestId(`flow-guide-group-${g}`).dataset.guideHeading).toBe(String(g));
    }
    expect(screen.getByTestId("flow-guide-group-3").textContent).toContain("Constraints and checks");
    // The gate: its object row in group 3, not the summary table's.
    fireEvent.click(screen.getByTestId("flow-fw-gate"));
    const marked = [...document.querySelectorAll("[data-revealed]")];
    expect(marked).toHaveLength(1);
    expect(marked[0]!.getAttribute("data-guide-term")).toBe("Gate");
    expect(marked[0]!.textContent).toContain("gates/<name>.yaml");
    // A sub-agent by its bold term; a hook has no row: its group's heading.
    fireEvent.click(screen.getByTestId("flow-fw-sub"));
    expect(document.querySelector("[data-revealed]")!.getAttribute("data-guide-term")).toBe("Sub-agent");
    fireEvent.keyDown(screen.getByTestId("flow-fw-hook"), { key: "Enter" });
    expect(document.querySelector("[data-revealed]")!.getAttribute("data-guide-heading")).toBe("4");
    fireEvent.click(screen.getByTestId("flow-fw-legend-5"));
    expect(document.querySelector("[data-revealed]")!.getAttribute("data-guide-heading")).toBe("5");
    // The overview list is coloured by group too.
    expect(screen.getByTestId("flow-guide").querySelectorAll(".hx-flow-guide-overview li").length).toBe(5);
  });

  const GUIDE = "# Flow guide\n\nA flow is a **graph**.\n\n| Object | Meaning |\n|---|---|\n| **Flow** | A `name` |\n\n- one\n- two\n\n```yaml\nname: like-this\nstations: []\n```\n\n```yaml\n  - id: part\n```\n";

  it("the guide in the page's language, then the catalog and the fields; an example starts a flow like it", async () => {
    setAdvanced(true);
    const fake = fakeHost({ "flow.guide": (p: { lang: string }) => ({ text: GUIDE, lang: p.lang }), "flow.session": conversations, "flow.catalog": {}, "flow.schema": {} });
    const state = new FlowSpaceState();
    state.attach(fake.host);
    render(
      <HostProvider host={fake.host}>
        <ReferenceTab state={state} />
      </HostProvider>,
    );
    await settle();
    expect(fake.calls).toContainEqual(["flow.guide", { lang: "en" }]);
    const guide = screen.getByTestId("flow-guide");
    expect(guide.dataset.lang).toBe("en");
    expect(guide.querySelector("table")?.textContent).toContain("Flow");
    expect(guide.querySelector("strong")?.textContent).toBe("graph");
    // Only a whole flow is an example to start from.
    expect(screen.getByTestId("flow-guide-example-0")).toBeTruthy();
    expect(screen.queryByTestId("flow-guide-example-1")).toBeNull();
    expect(screen.getByTestId("flow-catalog")).toBeTruthy();
    expect(screen.queryByTestId("flow-validate-box")).toBeNull();

    await act(async () => fireEvent.click(screen.getByTestId("flow-guide-like-0")));
    expect(ids(fake.opened).at(-1)).toBe("general");
    expect(fake.inserted[0]![0]).toContain("name: like-this");
  });
});

describe("a dry run's controls", () => {
  it("step and run to the end through the module, and say what was taken", async () => {
    const fake = fakeHost({
      "flow.dry_run.step": { run: "dry-x-1", steps: [{ kind: "task", run: "dry-x-1", station: "review", task: "review", result: "submitted" }], pending: 1, status: "active" },
      "flow.dry_run.run": { run: "dry-x-1", steps: [], pending: 0, status: "active" },
    });
    render(
      <HostProvider host={fake.host}>
        <DryControls module="flow" run="dry-x-1" status="active" />
      </HostProvider>,
    );
    await act(async () => fireEvent.click(screen.getByTestId("flow-dry-step")));
    expect(fake.calls).toContainEqual(["flow.dry_run.step", { run: "dry-x-1" }]);
    expect(screen.getByTestId("flow-dry-last").dataset.steps).toBe("1");
    expect(screen.getByTestId("flow-dry-last").textContent).toContain("review");
    await act(async () => fireEvent.click(screen.getByTestId("flow-dry-run")));
    expect(fake.calls).toContainEqual(["flow.dry_run.run", { run: "dry-x-1" }]);
    expect(screen.getByTestId("flow-dry-last").dataset.pending).toBe("0");
  });

  it("are off once the dry run is over", () => {
    const fake = fakeHost();
    render(
      <HostProvider host={fake.host}>
        <DryControls module="flow" run="dry-x-1" status="finished" />
      </HostProvider>,
    );
    expect((screen.getByTestId("flow-dry-step") as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByTestId("flow-dry-run") as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("a station in a dry run", () => {
  it("shows the message a session task's session would have been sent", () => {
    const fake = fakeHost();
    render(
      <HostProvider host={fake.host}>
        <StationPanel station="review" def={DEF} view={DRY} />
      </HostProvider>,
    );
    expect(screen.getByTestId("flow-preview-review").textContent).toContain("flow-harnix · flow_submit");
    expect(screen.getByTestId("flow-preview-message-review").textContent).toContain("## Skill `review`");
  });

  it("hands in an external task: claimed, then submitted with the token", async () => {
    setAdvanced(true);
    const ready: RunView = {
      record: { ...DRY.record, stations: { ...DRY.record.stations, sign: { status: "working", round: 1, rounds_total: 1, auto_reworks: 0, tasks: [{ id: "sign", status: "ready", attempt: 1 }] } } },
      unmet: {},
    };
    const fake = fakeHost({ "flow.claim": { token: "tok", until: 1 } });
    render(
      <HostProvider host={fake.host}>
        <StationPanel station="sign" def={DEF} view={ready} />
      </HostProvider>,
    );
    fireEvent.click(screen.getByTestId("flow-hand-in-sign"));
    fireEvent.change(screen.getByTestId("flow-hand-in-output-sign"), { target: { value: '{"signed": true}' } });
    await act(async () => fireEvent.click(screen.getByTestId("flow-hand-in-submit-sign")));
    expect(fake.calls).toEqual(
      expect.arrayContaining([
        ["flow.claim", { run: "dry-example-review-1", station: "sign", task: "sign" }],
        ["flow.submit", { run: "dry-example-review-1", station: "sign", task: "sign", token: "tok", output: { signed: true } }],
      ]),
    );
    // A session task offers no hand-in.
    cleanup();
    render(
      <HostProvider host={fake.host}>
        <StationPanel station="review" def={DEF} view={DRY} />
      </HostProvider>,
    );
    expect(screen.queryByTestId("flow-hand-in-review")).toBeNull();
  });

  it("offers no hand-in while the station is held: its task is ready, but cannot be claimed until it is let in", () => {
    const held: RunView = {
      record: { ...DRY.record, stations: { ...DRY.record.stations, sign: { status: "held", round: 1, rounds_total: 1, auto_reworks: 0, tasks: [{ id: "sign", status: "ready", attempt: 0 }] } } },
      unmet: {},
    };
    const fake = fakeHost();
    render(
      <HostProvider host={fake.host}>
        <StationPanel station="sign" def={DEF} view={held} />
      </HostProvider>,
    );
    expect(screen.queryByTestId("flow-hand-in-sign")).toBeNull();
  });
});

describe("a hand-in the module refuses", () => {
  const ready = (status: "ready" | "claimed"): RunView => ({
    record: { ...DRY.record, stations: { ...DRY.record.stations, sign: { status: "working", round: 1, rounds_total: 1, auto_reworks: 0, tasks: [{ id: "sign", status, attempt: 1 }] } } },
    unmet: {},
  });

  it("keeps the claim: the error is shown, the same token hands in again, and it can be given up", async () => {
    setAdvanced(true);
    let refuse = true;
    const fake = fakeHost({
      "flow.claim": { token: "tok", until: Date.now() + 60_000 },
      "flow.submit": () => (refuse ? Promise.reject(new Error("the output does not match the contract")) : null),
    });
    const { rerender } = render(
      <HostProvider host={fake.host}>
        <StationPanel station="sign" def={DEF} view={ready("ready")} />
      </HostProvider>,
    );
    fireEvent.click(screen.getByTestId("flow-hand-in-sign"));
    await act(async () => fireEvent.click(screen.getByTestId("flow-hand-in-submit-sign")));
    expect(screen.getByTestId("flow-hand-in-error-sign").textContent).toContain("does not match");
    // The task is now claimed (by this panel): the form stays, with the claim shown.
    rerender(
      <HostProvider host={fake.host}>
        <StationPanel station="sign" def={DEF} view={ready("claimed")} />
      </HostProvider>,
    );
    expect(screen.getByTestId("flow-hand-in-held-sign")).toBeTruthy();
    expect(screen.getByTestId("flow-hand-in-submit-sign").textContent).toBe("Hand in again");
    refuse = false;
    await act(async () => fireEvent.click(screen.getByTestId("flow-hand-in-submit-sign")));
    const claims = fake.calls.filter(([m]) => m === "flow.claim");
    const submits = fake.calls.filter(([m]) => m === "flow.submit").map(([, p]) => (p as { token: string }).token);
    expect(claims).toHaveLength(1);
    expect(submits).toEqual(["tok", "tok"]);
  });

  it("gives a held claim up as a failed attempt", async () => {
    setAdvanced(true);
    const fake = fakeHost({
      "flow.claim": { token: "tok", until: Date.now() + 60_000 },
      "flow.submit": () => Promise.reject(new Error("no")),
    });
    const { rerender } = render(
      <HostProvider host={fake.host}>
        <StationPanel station="sign" def={DEF} view={ready("ready")} />
      </HostProvider>,
    );
    fireEvent.click(screen.getByTestId("flow-hand-in-sign"));
    await act(async () => fireEvent.click(screen.getByTestId("flow-hand-in-submit-sign")));
    rerender(
      <HostProvider host={fake.host}>
        <StationPanel station="sign" def={DEF} view={ready("claimed")} />
      </HostProvider>,
    );
    await act(async () => fireEvent.click(screen.getByTestId("flow-hand-in-give-up-sign")));
    expect(fake.calls.find(([m]) => m === "flow.fail")?.[1]).toMatchObject({ run: "dry-example-review-1", station: "sign", task: "sign", token: "tok" });
    // Claimed by someone else (no claim held here): nothing to hand in from this panel.
    expect(screen.queryByTestId("flow-hand-in-form-sign")).toBeNull();
    expect(screen.queryByTestId("flow-hand-in-sign")).toBeNull();
  });
});

describe("a changing tool call names what it acts on", () => {
  it("reads the target from the call's input", () => {
    expect(toolTarget("flow_update", { flow: "example-review", yaml: 'name: example-review\ntitle: "Retitled"\nstations: []' })).toEqual({
      tool: "update",
      flow: "example-review",
      title: "Retitled",
    });
    expect(toolTarget("flow_delete", '{"flow": "old"}')).toEqual({ tool: "delete", flow: "old" });
    expect(toolTarget("flow_start", { flow: "f", subject: "repo" })).toMatchObject({ tool: "start", flow: "f", subject: "repo" });
    expect(toolTarget("flow_dry_run", { flow: "f" })).toMatchObject({ tool: "dry_run", flow: "f" });
    expect(toolTarget("flow_create", { yaml: "name: authored\ntitle: Authored here\nstations: []" })).toMatchObject({ tool: "create", flow: "authored", title: "Authored here" });
    expect(toolTarget("flow_part_set", { kind: "skill", name: "review", text: "x" })).toMatchObject({ tool: "part_set", part: "review", kind: "skill" });
    expect(toolTarget("ns__flow_part_delete", { kind: "rule", name: "house" })).toMatchObject({ tool: "part_delete", part: "house", kind: "rule" });
    // Reading tools and anything else: no row of ours.
    expect(toolTarget("flow_show", {})).toBe(null);
    expect(toolTarget("Bash", { command: "ls" })).toBe(null);
  });

  it("is a tool.row of the space, drawing the line over the ordinary row", () => {
    const r = new Registry();
    registerFlowSpace(r);
    const block = (name: string, input: unknown) => ({ kind: "tool", id: "t", name, input, status: "running" }) as never;
    expect(r.claim("tool.row", block("flow_update", { flow: "x" }))?.id).toBe("flow.author-tool");
    expect(r.claim("tool.row", block("flow_show", {}))).toBe(null);
    const fake = fakeHost();
    render(
      <HostProvider host={fake.host}>
        <ToolTargetLine target={toolTarget("flow_update", { flow: "example-review" })!} />
        <ToolTargetLine target={toolTarget("flow_create", { yaml: "name: authored\ntitle: Authored here" })!} />
      </HostProvider>,
    );
    const [update, create] = screen.getAllByTestId("flow-tool-target");
    expect(update!.dataset.flow).toBe("example-review");
    expect(update!.textContent).toBe("Changes the flow example-review");
    expect(create!.textContent).toBe("Creates the flow authored (Authored here)");
    cleanup();
    render(
      <HostProvider host={fake.host}>
        <ToolTargetLine target={toolTarget("flow_part_set", { kind: "policy", name: "read-only", text: "x" })!} />
      </HostProvider>,
    );
    expect(screen.getByTestId("flow-tool-target").textContent).toBe("Writes the policy read-only");
    expect(screen.getByTestId("flow-tool-target").dataset.kind).toBe("policy");
    // A run tool names the run.
    expect(r.claim("tool.row", block("flow_pause", { run: "r-1" }))?.id).toBe("flow.author-tool");
    cleanup();
    render(
      <HostProvider host={fake.host}>
        <ToolTargetLine target={toolTarget("flow_confirm", { run: "r-1", station: "sign", pass: false })!} />
      </HostProvider>,
    );
    expect(screen.getByTestId("flow-tool-target").dataset.run).toBe("r-1");
    expect(screen.getByTestId("flow-tool-target").textContent).toBe("Rejects sign of the run r-1");
  });

  it("leaves a task session's settings entry undrawn", () => {
    const r = new Registry();
    registerFlowSpace(r);
    const entry = { kind: "custom", type: "entry", data: { id: "e", ns: "flow", event: "session_settings", payload: { scene: "flow-harnix" }, at: 0 } } as never;
    expect(r.claim("flow.block", entry)).toBe(null);
  });
});

describe("the space of its own, and its left column (FlowSidebar)", () => {
  /** The flow space registered, another space in front. */
  function elsewhere(answers: Record<string, unknown> = {}) {
    const fake = fakeHost({ "flow.session": conversations, ...answers });
    act(() => fake.open(null, "projects"));
    const r = new Registry();
    const flows = registerFlowSpace(r, { host: fake.host });
    return { fake, r, flows, space: r.at("space")[0]! };
  }

  it("is listed at the bottom of the left column, with its own left column and its three right tabs", () => {
    const { space } = elsewhere();
    expect(space).toMatchObject({ id: "flow", place: "bottom", center: { mode: "chat" }, details: { initial: "open" } });
    expect(typeof space.sidebar?.render).toBe("function");
    expect((space.details?.tabs as { id: string }[]).map((x) => x.id)).toEqual(["flow.flows", "flow.runs", "flow.reference"]);
  });

  it("entered on a flow from another space: brought to the front, the flows tab opened, its own conversation in the middle, its details beside; left, back where it came from, once", async () => {
    const { fake, flows, space } = elsewhere();
    await act(() => flows.state.enter("example-review", null, { from: { space: "projects", title: "Projects" } }));
    await settle();
    expect(fake.host.spaces.switch).toHaveBeenCalledWith("flow");
    expect(fake.host.details.open).toHaveBeenCalledWith("flow.flows");
    expect(ids(fake.opened)).toEqual(["f-example-review"]);
    expect(space.center?.secondary?.()?.key).toBe("flow:example-review");
    expect(flows.state.from()).toEqual({ space: "projects", title: "Projects" });
    await act(() => flows.state.leave());
    expect(fake.host.spaces.switch).toHaveBeenLastCalledWith("projects");
    expect(flows.state.from()).toBeNull();
    const switches = (fake.host.spaces.switch as ReturnType<typeof vi.fn>).mock.calls.length;
    await act(() => flows.state.leave());
    expect((fake.host.spaces.switch as ReturnType<typeof vi.fn>).mock.calls.length).toBe(switches);
  });

  it("entered on a run: the runs tab opened, its main session in the middle; closing the panel keeps the run, the flow picked again shows the flow", async () => {
    const { fake, flows, space } = elsewhere({ "flow.get": { record: { id: "r-1", flow: "example-review", session_keys: { "@main": { id: "main/main-1" } } } } });
    await act(() => flows.state.enter("example-review", "r-1"));
    await settle();
    expect(fake.host.details.open).toHaveBeenCalledWith("flow.runs");
    expect(fake.opened.at(-1)).toEqual({ instance: "main", sessionId: "main-1" });
    act(() => fake.tab("flow.runs"));
    expect(space.center?.secondary?.()?.key).toBe("run:r-1");
    space.center?.secondary?.()?.onClose?.();
    expect(space.center?.secondary?.()).toBeNull();
    expect(flows.state.get()).toMatchObject({ flow: "example-review", run: "r-1" });
    flows.state.selectFlow("example-review");
    act(() => fake.tab("flow.flows"));
    await settle();
    expect(ids(fake.opened).at(-1)).toBe("f-example-review");
    expect(space.center?.secondary?.()?.key).toBe("flow:example-review");
  });

  it("brought to the front another way, the open session stays and its flow is the context", async () => {
    const fake = fakeHost({ "flow.session": conversations });
    act(() => fake.open({ instance: "main", sessionId: "f-example-review" }, "flow"));
    const flows = registerFlowSpace(new Registry(), { host: fake.host });
    flows.state.lookFront();
    await settle();
    expect(fake.opened).toEqual([]);
    act(() => fake.push("flow.focus", { instance: "main", session_id: "f-example-review" }, { flow: "example-review" }));
    expect(flows.state.get().flow).toBe("example-review");
  });

  it("the general conversation opened from a flow is the context, whatever the conversation it replaces says", async () => {
    const { fake, flows } = elsewhere();
    await act(() => flows.state.enter("example-review"));
    await settle();
    const opening = flows.state.openGeneral();
    // The flow's own conversation, still followed until the general one is open, says its flow.
    act(() => fake.push("flow.focus", { instance: "main", session_id: "f-example-review" }, { flow: "example-review" }));
    await act(async () => void (await opening));
    expect(ids(fake.opened).at(-1)).toBe("general");
    expect(flows.state.get().flow).toBe(null);
  });

  it("the left column: the general conversation, every flow, the selected one's own runs under it; a pick brings the right column's list along; the way back only from elsewhere", async () => {
    const { fake, flows, r } = elsewhere({ "flow.get": { record: { id: "example-review-1", flow: "example-review", session_keys: { "@main": { id: "main/main-1" } } } } });
    fake.push("flow.defs", {}, DEFS);
    fake.push("flow.runs", {}, [
      { id: "example-review-1", flow: "example-review", subject: "repo", status: "active", created_at: 2 },
      { id: "broken-1", flow: "broken", subject: "x", status: "active", created_at: 1 },
    ]);
    await act(() => flows.state.enter("example-review"));
    const space = r.at("space")[0]!;
    render(<HostProvider host={fake.host}>{space.sidebar!.render!()}</HostProvider>);
    await settle();
    expect(screen.getByTestId("flow-context").getAttribute("data-flow")).toBe("example-review");
    expect(screen.queryByTestId("flow-back")).toBeNull();
    expect(screen.getByTestId("flow-context-flow-example-review").getAttribute("aria-current")).toBe("true");
    expect(screen.getByTestId("flow-context-flow-broken").getAttribute("data-valid")).toBe("false");
    expect(screen.getByTestId("flow-run-example-review-1")).toBeTruthy();
    expect(screen.queryByTestId("flow-run-broken-1")).toBeNull();
    // A run picked: shown, the runs tab in front, its main session in the middle.
    fireEvent.click(screen.getByTestId("flow-run-example-review-1"));
    await settle();
    expect(flows.state.get()).toMatchObject({ flow: "example-review", run: "example-review-1" });
    expect(fake.host.details.open).toHaveBeenLastCalledWith("flow.runs");
    expect(fake.opened.at(-1)).toEqual({ instance: "main", sessionId: "main-1" });
    // The general conversation: nothing selected, the flows tab in front.
    fireEvent.click(screen.getByTestId("flow-context-conversation"));
    await settle();
    expect(flows.state.get()).toMatchObject({ flow: null, run: null });
    expect(ids(fake.opened).at(-1)).toBe("general");
    // Entered from the projects space: the way back, once.
    await act(() => flows.state.enter("example-review", null, { from: { space: "projects", title: "Projects" } }));
    await settle();
    expect(screen.getByTestId("flow-back").getAttribute("data-to")).toBe("projects");
    fireEvent.click(screen.getByTestId("flow-back"));
    await settle();
    expect(fake.host.spaces.switch).toHaveBeenLastCalledWith("projects");
  });
});
