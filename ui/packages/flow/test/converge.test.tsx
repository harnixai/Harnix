/**
 * The flow space kept to what a person running flows needs: the run page in two layers (status,
 * what waits on a person, the graph and warnings up front; the rest under 详情), the station's
 * actions (goto, confirm, reject up front; the others under 更多), child runs with their state,
 * the executor in the page's language, the model split in the station, the authoring and advanced
 * parts behind a preference, and the general conversation named in the page's language.
 */

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { HostProvider, Registry, setLocale, type HostApi } from "@harnix/react";

import { getAdvanced, setAdvanced } from "../src/advanced";
import { FlowParts } from "../src/parts";
import { RunNotes, RunPanel } from "../src/RunPanel";
import { executorText, StationPanel } from "../src/StationPanel";
import { registerFlowStrings, STRINGS } from "../src/strings";
import type { DefInfo, FlowDef, RunRecord, RunView, StationRec } from "../src/types";

afterEach(() => {
  cleanup();
  setAdvanced(false);
  setLocale("en");
});
setLocale("en");
registerFlowStrings(new Registry());

const DEF: FlowDef = {
  name: "ship",
  title: "Ship",
  stations: [
    { id: "draft", executor: { kind: "session" }, exit: [{ kind: "output" }] },
    { id: "sign", needs: ["draft"], exit: [{ kind: "confirm", who: "reviewer", min: 2 }], rework_to: ["draft"] },
    { id: "fan", needs: ["sign"], tasks: [{ id: "child", executor: { kind: "subflow", flow: "sub" } }], exit: [{ kind: "output" }] },
  ],
};
const st = (status: StationRec["status"], extra: Partial<StationRec> = {}): StationRec => ({ status, round: 1, rounds_total: 1, auto_reworks: 0, ...extra });

function view(stations: Record<string, StationRec>, extra: Partial<RunRecord> = {}, id = "r1"): RunView {
  return {
    record: {
      format: 1,
      id,
      flow: "ship",
      def_digest: "abcdef0",
      def: DEF,
      subject: "s",
      title: "Ship it",
      inputs: {},
      status: "active",
      rev: 2,
      seq: 2,
      created_at: 0,
      created_by: { kind: "device", id: "me" },
      stations,
      workspace: "scratch",
      trigger: { kind: "manual", by: { kind: "device", id: "me" } },
      ...extra,
    },
    unmet: {},
  };
}

function fakeHost(answers: Record<string, unknown> = {}) {
  const calls: [string, unknown][] = [];
  const host = {
    call: vi.fn(async (method: string, params?: unknown) => {
      calls.push([method, params]);
      const a = answers[method];
      return typeof a === "function" ? (a as (p: unknown) => unknown)(params) : (a ?? null);
    }),
    subscribe: vi.fn(() => () => {}),
    session: { open: vi.fn() },
    shell: { notice: vi.fn() },
    t: (k: string) => k,
  } as unknown as HostApi;
  return { host, calls };
}

const settle = () => act(async () => {});

describe("the run page in two layers", () => {
  it("keeps the sessions, processes, commands and routing under a folded 详情; the graph, stations and head stay up front", async () => {
    const v = view({ draft: st("passed"), sign: st("working") }, { output_dir: "/w/out" });
    const fake = fakeHost({ "flow.get": v, "flow.history": [], "flow.sessions": {} });
    render(
      <HostProvider host={fake.host}>
        <RunPanel module="flow" run="r1" />
      </HostProvider>,
    );
    await settle();
    const details = screen.getByTestId("flow-run-details") as HTMLDetailsElement;
    expect(details.open).toBe(false);
    expect(details.querySelector("summary")?.textContent).toBe("Details");
    // Up front, outside the fold: the head, the run's stations.
    expect(details.contains(screen.getByTestId("flow-run-phase"))).toBe(false);
    expect(details.contains(screen.getByTestId("flow-run-station-sign"))).toBe(false);
    // Inside: the output directory and the sessions.
    expect(details.contains(screen.getByTestId("flow-output-dir"))).toBe(true);
    expect(details.querySelector('[data-testid="flow-run-sessions"]')).not.toBeNull();
  });
});

describe("the station's actions", () => {
  it("goto, confirm and reject are up front; force, rework and release are under 更多", () => {
    const v = view({ draft: st("passed"), sign: st("working") });
    render(
      <HostProvider host={fakeHost().host}>
        <StationPanel station="sign" def={DEF} view={v} module="flow" initialTab="run" />
      </HostProvider>,
    );
    const more = screen.getByTestId("flow-more") as HTMLDetailsElement;
    expect(more.open).toBe(false);
    expect(more.querySelector("summary")?.textContent).toBe("More");
    for (const id of ["flow-force", "flow-rework", "flow-release"]) expect(more.contains(screen.getByTestId(id))).toBe(true);
    for (const id of ["flow-goto", "flow-confirm", "flow-reject"]) expect(more.contains(screen.getByTestId(id))).toBe(false);
  });

  it("a confirm exit shows no vote count and no one barred, though it declares min 2", () => {
    const v = view({ draft: st("passed"), sign: st("working") });
    render(
      <HostProvider host={fakeHost().host}>
        <StationPanel station="sign" def={DEF} view={v} module="flow" initialTab="run" />
      </HostProvider>,
    );
    expect(screen.getByTestId("flow-votes-0").textContent).toContain("One confirmation by the user passes");
    expect(screen.getByTestId("flow-votes-0").textContent).not.toMatch(/\d of \d/);
  });

  it("shows what each model spent in the station's expansion", () => {
    const usage = { input_tokens: 10, output_tokens: 5, turns: 1, by_model: { "claude-x": { input_tokens: 10, output_tokens: 5 } } };
    const rec = st("working", { entered_at: 1000, tasks: [{ id: "sign", status: "claimed", attempt: 1, usage }] });
    render(
      <HostProvider host={fakeHost().host}>
        <StationPanel station="sign" def={DEF} view={view({ sign: rec })} module="flow" initialTab="run" />
      </HostProvider>,
    );
    expect(screen.getByTestId("flow-station-models").textContent).toContain("claude-x 15");
  });
});

describe("child runs", () => {
  it("each with its state, and a button that opens it where the page can", async () => {
    const parent = view({ fan: st("working", { tasks: [{ id: "child", status: "claimed", attempt: 1, child: "r1-c1" }] }) });
    const child = view({}, { id: "r1-c1", flow: "sub", status: "finished" } as Partial<RunRecord>, "r1-c1");
    const fake = fakeHost({ "flow.get": (p: unknown) => ((p as { run: string }).run === "r1-c1" ? child : parent) });
    const opened: [string, string][] = [];
    render(
      <HostProvider host={fake.host}>
        <RunNotes view={parent} module="flow" onOpenRun={(run, flow) => void opened.push([run, flow])} />
      </HostProvider>,
    );
    await settle();
    const line = screen.getByTestId("flow-run-child-r1-c1");
    expect(line.dataset.phase).toBe("finished");
    expect(screen.getByTestId("flow-run-child-phase-r1-c1").textContent).toBe("Finished");
    await act(async () => fireEvent.click(screen.getByTestId("flow-run-child-open-r1-c1")));
    expect(opened).toEqual([["r1-c1", "sub"]]);
  });
});

describe("the executor in the page's language", () => {
  it("says it in English and in Chinese, from the strings", () => {
    const registry = new Registry();
    registerFlowStrings(registry);
    const e = { kind: "agent", agent_type: "reviewer", model: "m1" } as const;
    expect(executorText(e)).toBe("agent · sub-agent of the main session · type reviewer · model m1");
    expect(executorText({ kind: "session" })).toBe("session · main session");
    setLocale("zh-CN");
    expect(executorText({ kind: "session" })).toBe("会话 · 主会话");
    expect(executorText(e)).toContain("主会话的子 Agent");
  });

  it("every executor word is a key in both dictionaries", () => {
    const keys = Object.keys(STRINGS.en).filter((k) => k.startsWith("flowui.executor."));
    expect(keys.length).toBeGreaterThan(8);
    for (const k of keys) expect(STRINGS["zh-CN"][k]).toBeTruthy();
  });
});

describe("the authoring and advanced parts, behind a preference (off by default)", () => {
  const info: DefInfo = {
    def: DEF,
    yaml: "",
    digest: "d1",
    parts: {},
    hooks: [{ name: "erp", title: "ERP", on: ["run.finished"], kind: "webhook", action: "https://erp.example/h" }],
    stations: {},
    origin: "builtin",
    valid: true,
    problems: [],
  };

  it("is off at first and keeps what is set", () => {
    expect(getAdvanced()).toBe(false);
    setAdvanced(true);
    expect(getAdvanced()).toBe(true);
    setAdvanced(false);
    expect(getAdvanced()).toBe(false);
  });

  it("hides the hooks over a flow until it is on, and shows them live when it is turned on", async () => {
    const fake = fakeHost({ "flow.hooks": [] });
    render(
      <HostProvider host={fake.host}>
        <FlowParts module="flow" info={info} flow="ship" />
      </HostProvider>,
    );
    await settle();
    expect(screen.queryByTestId("flow-parts-hook")).toBeNull();
    expect(fake.calls.some(([m]) => m === "flow.hooks")).toBe(false);
    await act(async () => setAdvanced(true));
    expect(screen.getByTestId("flow-parts-hook")).toBeTruthy();
  });
});

