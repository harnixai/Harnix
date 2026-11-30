/**
 * What a person does beyond a station's own hands, against a fake host: gates run again, 推进这一站
 * and the module's words for it, the votes a vote answered; proposals accepted and dismissed on the
 * record; a switch to another flow of the bundle, a run started again, an archive verified, whether
 * a definition is still current; a bundle's commands and doctor, a gate tried; and the pure helpers
 * under them.
 */

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { HostProvider, Registry, setLocale, type HostApi } from "@harnix/react";

import {
  archivePath,
  bundleGroups,
  bundleInputs,
  canDelete,
  canRerun,
  commandGates,
  deletePlan,
  deleteTotals,
  defState,
  doctorCounts,
  joinPath,
  projectRoots,
  readsOnly,
  splitArgs,
  switchTargets,
  triagePrompt,
} from "../src/actions";
import { BundleCommands, BundleDetail, BundleDoctor, BundleJobs } from "../src/bundles";
import { stationActions, toolTarget } from "../src/model";
import { GateTry } from "../src/parts";
import { ProposalCard } from "../src/ProposalCard";
import { RunHead } from "../src/RunPanel";
import { StationPanel } from "../src/StationPanel";
import { registerFlowStrings } from "../src/strings";
import type { BundleRow, DefSummary, FlowDef, RunRecord, RunSummary, RunView, StationRec } from "../src/types";

afterEach(cleanup);
setLocale("en");
registerFlowStrings(new Registry());

const settle = () => act(async () => {});

const DEF: FlowDef = {
  name: "xforge/quick",
  title: "Quick",
  bundle: "xforge",
  stations: [
    { id: "plan", executor: { kind: "session" }, exit: [{ kind: "output" }] },
    { id: "lint", needs: ["plan"], exit: [{ kind: "gate", gate: "lint" }] },
    { id: "sign", needs: ["lint"], exit: [{ kind: "confirm", who: "reviewer", min: 2 }] },
  ],
};

const st = (status: StationRec["status"], extra: Partial<StationRec> = {}): StationRec => ({ status, round: 1, rounds_total: 1, auto_reworks: 0, ...extra });

function view(stations: Record<string, StationRec>, extra: Partial<RunRecord> = {}, more: Partial<RunView> = {}): RunView {
  return {
    record: {
      format: 1,
      id: "r1",
      flow: "xforge/quick",
      def_digest: "abcdef0123456789",
      def: DEF,
      subject: "s",
      title: "Quick one",
      inputs: {},
      status: "active",
      rev: 2,
      seq: 2,
      created_at: 0,
      created_by: { kind: "device", id: "me" },
      stations,
      workspace: "project",
      project_root: "/work/alpha",
      trigger: { kind: "manual", by: { kind: "device", id: "me" } },
      ...extra,
    },
    unmet: {},
    ...more,
  };
}

const BUNDLE: BundleRow = {
  name: "xforge",
  title: "XForge",
  version: "1.2.0",
  flows: [
    { name: "xforge/quick", title: "Quick" },
    { name: "xforge/solid", title: "Solid" },
  ],
  commands: [
    { name: "status", description: "where things are", read_only: ["list", "get"], help: "status list | get <id> | set <id>" },
    { name: "plain", description: "no read-only form" },
  ],
  start: { route: ["quick", "solid"], triage: "xforge/triage" },
  pace: "step",
  settings: { file: ".harnix/governance/xforge.yaml", defaults: { level: 1 } },
  requires: { app: ">=9.0.0" },
  unmet: ["needs Harnix >=9.0.0, this is 0.4.8"],
  origin: "plugin",
  source: "xforge-plugin",
  governed: true,
  doctor: "doctor",
};

function fakeHost(answers: Record<string, unknown> = {}, confirmed = true) {
  const calls: [string, unknown][] = [];
  const notices: string[] = [];
  const confirms: string[] = [];
  const dialogs: ((close: (r: unknown) => void) => unknown)[] = [];
  const host = {
    call: vi.fn(async (method: string, params?: unknown) => {
      calls.push([method, params]);
      const answer = answers[method];
      return typeof answer === "function" ? (answer as (p: unknown) => unknown)(params) : (answer ?? null);
    }),
    subscribe: vi.fn(() => () => {}),
    session: { open: vi.fn() },
    shell: { notice: vi.fn((text: string) => void notices.push(text)) },
    dialogs: {
      open: vi.fn(async (render: (close: (r: unknown) => void) => unknown) => void dialogs.push(render)),
      confirm: vi.fn(async (text: string) => (confirms.push(text), confirmed)),
    },
    t: (k: string) => k,
  } as unknown as HostApi;
  return { host, calls, notices, confirms, dialogs };
}

const of = (calls: [string, unknown][], method: string) => calls.filter(([m]) => m === method).map(([, p]) => p);

describe("the helpers", () => {
  it("switch targets: the bundle's other flows while its first station has not passed", () => {
    expect(switchTargets(view({ plan: st("working") }), [BUNDLE])).toEqual([{ name: "xforge/solid", title: "Solid" }]);
    expect(switchTargets(view({ plan: st("passed") }), [BUNDLE])).toEqual([]);
    expect(switchTargets(view({}, { status: "finished" }), [BUNDLE])).toEqual([]);
    expect(switchTargets(view({}), [])).toEqual([]);
  });

  it("a definition is current, changed or deleted against the flows on offer", () => {
    const row = (digest: string): DefSummary => ({ name: "xforge/quick", title: "", digest, origin: "builtin", valid: true, inputs: {} });
    expect(defState({ flow: "xforge/quick", def_digest: "d1" }, [row("d1")])).toBe("current");
    expect(defState({ flow: "xforge/quick", def_digest: "d1" }, [row("d2")])).toBe("changed");
    expect(defState({ flow: "xforge/quick", def_digest: "d1" }, [])).toBe("deleted");
    expect(defState({ flow: "xforge/quick", def_digest: "d1" }, null)).toBe(null);
  });

  it("an archive's place, and which runs may be started again", () => {
    expect(joinPath("/work/alpha/", "flows/x/archive")).toBe("/work/alpha/flows/x/archive");
    expect(joinPath("/work/alpha", "/abs/a")).toBe("/abs/a");
    expect(archivePath(view({}, { archive: { dir: "flows/q/archive", record_sha256: "x" } }))).toBe("/work/alpha/flows/q/archive");
    expect(canRerun(view({}, { status: "finished" }), false)).toBe(true);
    expect(canRerun(view({}, { status: "active" }), false)).toBe(false);
    expect(canRerun(view({}, { status: "cancelled", parent: { run: "p", station: "s", task: "t" } }), false)).toBe(false);
    expect(canRerun(view({}, { status: "finished" }), true)).toBe(false);
  });

  it("a flow's command gates, read off its gates' texts", () => {
    const info = { def: DEF, yaml: "", digest: "d", parts: { gates: { lint: "name: lint\nkind: command\ncommand: make lint\n", schema: "name: schema\nkind: check\n", gone: null } } };
    expect(commandGates(info)).toEqual(["lint"]);
    expect(commandGates(null)).toEqual([]);
  });

  it("the flows grouped by bundle, its flows in its order, then the loose ones; a bundle's inputs merged, none required", () => {
    const d = (name: string, inputs: Record<string, unknown> = {}): DefSummary => ({ name, title: "", digest: "", origin: "builtin", valid: true, inputs });
    const defs = [d("loose"), d("xforge/solid", { type: "object", properties: { risk: { type: "string" } }, required: ["risk"] }), d("xforge/quick", { type: "object", properties: { size: { type: "integer" } } })];
    const groups = bundleGroups(defs, [BUNDLE]);
    expect(groups.map((g) => [g.bundle?.name ?? null, g.flows.map((f) => f.name)])).toEqual([
      ["xforge", ["xforge/quick", "xforge/solid"]],
      [null, ["loose"]],
    ]);
    expect(bundleGroups([d("loose")], [BUNDLE]).map((g) => g.bundle)).toEqual([null]);
    expect(bundleInputs(BUNDLE, defs)).toEqual({ type: "object", properties: { size: { type: "integer" }, risk: { type: "string" } } });
  });

  it("a bundle's inputs are its route's: a flow only another starts adds none; a choice offers every flow's", () => {
    const d = (name: string, properties: Record<string, unknown>): DefSummary => ({ name, title: "", digest: "", origin: "builtin", valid: true, inputs: { type: "object", properties } });
    const bundle: BundleRow = { ...BUNDLE, flows: [...BUNDLE.flows, { name: "xforge/line-build" }] };
    const defs = [
      d("xforge/quick", { title: { type: "string" }, risk: { enum: ["low"], description: "only low" } }),
      d("xforge/solid", { title: { type: "string" }, risk: { enum: ["low", "medium"], description: "low or medium" } }),
      d("xforge/line-build", { review: { type: "object" }, spec_side: { type: "object" } }),
    ];
    expect(bundleInputs(bundle, defs)).toEqual({
      type: "object",
      properties: { title: { type: "string" }, risk: { enum: ["low", "medium"], description: "low or medium" } },
    });
    // No route: every flow of the bundle.
    expect(Object.keys((bundleInputs({ ...bundle, start: null }, defs) as any).properties)).toEqual(["title", "risk", "review", "spec_side"]);
  });

  it("a command line split, quotes kept whole; what only reads", () => {
    expect(splitArgs(`set 3 "two words" ''`)).toEqual(["set", "3", "two words", ""]);
    expect(splitArgs("  ")).toEqual([]);
    const cmd = BUNDLE.commands![0]!;
    expect(readsOnly(cmd, [])).toBe(true);
    expect(readsOnly(cmd, ["help"])).toBe(true);
    expect(readsOnly(cmd, ["list"])).toBe(true);
    expect(readsOnly(cmd, ["set", "1"])).toBe(false);
  });

  it("a triage conversation's first message names the bundle, what was given, the candidates and the skill", () => {
    const text = triagePrompt({ bundle: "xforge", skill: "xforge/triage", text: "Judge by size.", candidates: [{ flow: "xforge/quick", title: "Quick", inputs: { size: 1 } }] }, "fix the bug", { size: 3 });
    expect(text).toContain("xforge");
    expect(text).toContain("fix the bug");
    expect(text).toContain('{"size":3}');
    expect(text).toContain("- xforge/quick (Quick)");
    expect(text).toContain("Judge by size.");
  });

  it("the projects the runs know of, and the doctor's counts", () => {
    const r = (project_root?: string) => ({ id: "x", flow: "f", project_root }) as unknown as RunSummary;
    expect(projectRoots([r("/b"), r("/a"), r("/b"), r()])).toEqual(["/a", "/b"]);
    expect(doctorCounts({ project_root: "/a", bundles: [{ bundle: "x", findings: [{ level: "error", message: "" }, { level: "warn", message: "" }, { level: "warn", message: "" }] }] })).toEqual({ error: 1, warn: 2, info: 0 });
  });

  it("gates run again only where a gate errored or failed; 推进这一站 on an active run", () => {
    const lint = DEF.stations[1]!;
    const gate = (status: "error" | "fail" | "pass") => [{ kind: "gate", label: "lint", status, round: 1, at: 0 }];
    expect(stationActions("active", lint, st("unmet"), { unmet: gate("error") }).rerunGates).toBe(true);
    expect(stationActions("active", lint, st("unmet"), { unmet: gate("fail") }).rerunGates).toBe(true);
    expect(stationActions("active", lint, st("unmet"), { unmet: gate("pass") }).rerunGates).toBe(false);
    expect(stationActions("active", lint, st("passed"), { unmet: gate("error") }).rerunGates).toBe(false);
    expect(stationActions("active", lint, st("passed")).goto).toBe(true);
    expect(stationActions("finished", lint, st("passed")).goto).toBe(false);
  });

  it("names what flow_switch, flow_gate_try and flow_command act on", () => {
    expect(toolTarget("flow_switch", { run: "r1", to: "xforge/solid", reason: "bigger" })).toEqual({ tool: "switch", run: "r1", station: "xforge/solid" });
    expect(toolTarget("x__flow_gate_try", { gate: "lint" })).toEqual({ tool: "gate_try", part: "lint" });
    expect(toolTarget("flow_gate_try", { text: "kind: check" })).toEqual({ tool: "gate_try", part: undefined });
    expect(toolTarget("flow_command", { command: "xforge:status", args: ["list"], run: "r1" })).toEqual({ tool: "command", part: "xforge:status list", run: "r1" });
  });
});

describe("the station's other hands", () => {
  it("runs the gates again without a task, moves a station on with the module's words — saying first what it would do — and shows the votes a vote answered", async () => {
    const v = view({ plan: st("passed"), lint: st("unmet", { checks: [{ kind: "gate", label: "lint", status: "error", round: 1, at: 0 }] }), sign: st("working") }, {}, { unmet: { lint: [{ kind: "gate", label: "lint", status: "error", round: 1, at: 0 }] } });
    const fake = fakeHost({
      "flow.goto": (p: unknown) =>
        (p as { dry?: boolean }).dry
          ? { run: "r1", station: "lint", did: "rerun_gates", text: "would run the gates of station lint that did not pass again", dry: true }
          : { run: "r1", station: "lint", did: "rerun_gates", text: "ran the gates of station lint that did not pass again" },
      "flow.confirm": { run: "r1", station: "working", votes: [{ cond: 0, approvals: 1, rejections: 0, min: 2 }], voters: [{ by: { kind: "person", id: "ann" }, pass: true, at: 0 }] },
    });
    render(
      <HostProvider host={fake.host}>
        <StationPanel station="lint" def={DEF} view={v} module="flow" />
      </HostProvider>,
    );
    await act(async () => fireEvent.click(screen.getByTestId("flow-rerun-gates")));
    expect(of(fake.calls, "flow.retry")).toEqual([{ run: "r1", station: "lint" }]);
    await act(async () => fireEvent.click(screen.getByTestId("flow-goto")));
    // The preview first, and nothing done by it.
    expect(of(fake.calls, "flow.goto")).toEqual([{ run: "r1", station: "lint", dry: true }]);
    expect(screen.getByTestId("flow-goto-preview").textContent).toBe("would run the gates of station lint that did not pass again");
    expect(screen.queryByTestId("flow-goto-said")).toBeNull();
    fireEvent.change(screen.getByTestId("flow-reason"), { target: { value: "fixed by hand" } });
    await act(async () => fireEvent.click(screen.getByTestId("flow-action-submit")));
    expect(of(fake.calls, "flow.goto")).toEqual([{ run: "r1", station: "lint", dry: true }, { run: "r1", station: "lint", reason: "fixed by hand" }]);
    expect(screen.getByTestId("flow-goto-said").dataset.did).toBe("rerun_gates");
    expect(screen.getByTestId("flow-goto-said").textContent).toContain("did not pass again");
    cleanup();

    render(
      <HostProvider host={fake.host}>
        <StationPanel station="sign" def={DEF} view={v} module="flow" />
      </HostProvider>,
    );
    expect(screen.queryByTestId("flow-rerun-gates")).toBeNull();
    await act(async () => fireEvent.click(screen.getByTestId("flow-confirm")));
    expect(screen.getByTestId("flow-vote-answer").dataset.voters).toBe("1");
    expect(screen.getByTestId("flow-vote-answer-0").textContent).toContain("1");
    expect(screen.getByTestId("flow-vote-answer").textContent).toContain("ann");
    cleanup();

    // With one approver the answer counts nothing: who decided.
    render(
      <HostProvider host={fake.host}>
        <StationPanel station="sign" def={DEF} view={{ ...v, one_approver: true }} module="flow" />
      </HostProvider>,
    );
    await act(async () => fireEvent.click(screen.getByTestId("flow-confirm")));
    expect(screen.queryByTestId("flow-vote-answer-0")).toBeNull();
    expect(screen.getByTestId("flow-vote-answer").textContent).toContain("ann");
  });
});

describe("the run head's other hands", () => {
  it("switches to another flow of the bundle with a reason while the first station has not passed", async () => {
    const fake = fakeHost({ "flow.bundles": [BUNDLE], "flow.switch": { run: "r1", from: "xforge/quick", to: "xforge/solid" } });
    render(
      <HostProvider host={fake.host}>
        <RunHead view={view({ plan: st("working") })} module="flow" />
      </HostProvider>,
    );
    await settle();
    expect(of(fake.calls, "flow.bundles")).toEqual([{ project: "/work/alpha" }]);
    fireEvent.click(screen.getByTestId("flow-switch-open"));
    expect((screen.getByTestId("flow-switch-to") as HTMLSelectElement).value).toBe("xforge/solid");
    expect((screen.getByTestId("flow-switch-submit") as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(screen.getByTestId("flow-switch-reason"), { target: { value: "bigger than it looked" } });
    await act(async () => fireEvent.click(screen.getByTestId("flow-switch-submit")));
    expect(of(fake.calls, "flow.switch")).toEqual([{ run: "r1", to: "xforge/solid", reason: "bigger than it looked" }]);
    expect(screen.queryByTestId("flow-switch-form")).toBeNull();
    cleanup();

    // Past the first station: no switch, and the bundles are not asked.
    const later = fakeHost({ "flow.bundles": [BUNDLE] });
    render(
      <HostProvider host={later.host}>
        <RunHead view={view({ plan: st("passed") })} module="flow" />
      </HostProvider>,
    );
    await settle();
    expect(screen.queryByTestId("flow-switch-open")).toBeNull();
    expect(of(later.calls, "flow.bundles")).toEqual([]);
  });

  it("starts a run that is over again, says whether its definition is current, and verifies its archive", async () => {
    const over = view({}, { status: "finished", archive: { dir: "flows/q/archive", record_sha256: "x" } });
    const fake = fakeHost({
      "flow.rerun": { run: "r2", from: "r1" },
      "flow.defs": [{ name: "xforge/quick", title: "", digest: "other", origin: "builtin", valid: true, inputs: {} }],
      "flow.archive.list": [{ run: "r1", flow: "xforge/quick", status: "finished", dir: "flows/q/archive", path: "/work/alpha/flows/q/archive", record_sha256: "x" }],
      "flow.archive.verify": { dir: "/work/alpha/flows/q/archive", run: "r1", ok: false, missing: ["report.md"], changed: [], record: "matches", checked: 3 },
    });
    const started: [string, string][] = [];
    render(
      <HostProvider host={fake.host}>
        <RunHead view={over} module="flow" onRun={(run, flow) => void started.push([run, flow])} />
      </HostProvider>,
    );
    await settle();
    expect(screen.getByTestId("flow-run-def-state").dataset.state).toBe("changed");
    await act(async () => fireEvent.click(screen.getByTestId("flow-rerun")));
    expect(of(fake.calls, "flow.rerun")).toEqual([{ run: "r1" }]);
    expect(started).toEqual([["r2", "xforge/quick"]]);
    await act(async () => fireEvent.click(screen.getByTestId("flow-archive-verify")));
    expect(of(fake.calls, "flow.archive.list")).toEqual([{ project_root: "/work/alpha", flow: "xforge/quick" }]);
    expect(of(fake.calls, "flow.archive.verify")).toEqual([{ dir: "/work/alpha/flows/q/archive" }]);
    expect(screen.getByTestId("flow-archive-report").dataset.ok).toBe("false");
    expect(screen.getByTestId("flow-archive-report").textContent).toContain("report.md");
    cleanup();

    // Without a way to show it, the new run is named in the banner.
    const alone = fakeHost({ "flow.rerun": { run: "r3", from: "r1" } });
    render(
      <HostProvider host={alone.host}>
        <RunHead view={view({}, { status: "cancelled" })} module="flow" />
      </HostProvider>,
    );
    await act(async () => fireEvent.click(screen.getByTestId("flow-rerun")));
    expect(alone.notices.at(-1)).toContain("r3");
  });
});

describe("deleting a run that is over", () => {
  it("the helpers: which runs, what the question names, what the answer comes to", () => {
    expect(canDelete(view({}, { status: "finished" }), false)).toBe(true);
    expect(canDelete(view({}, { status: "cancelled", parent: { run: "p", station: "s", task: "t" } }), false)).toBe(true);
    expect(canDelete(view({}, { status: "active" }), false)).toBe(false);
    expect(canDelete(view({}, { status: "cancelled" }), true)).toBe(false);
    const over = view(
      { lint: st("passed", { tasks: [{ id: "t1", status: "done", child: "c1" } as never] }) },
      { status: "finished", output_dir: "/work/alpha/out", archive: { dir: "flows/q/archive", record_sha256: "x" }, worktree: { branch: "harnix/r1", path: "/w/r1" } as never },
    );
    expect(deletePlan(over)).toEqual({ children: 1, branch: "harnix/r1", outputDir: "/work/alpha/out", archive: "/work/alpha/flows/q/archive" });
    // A child run holds its parent's worktree: not named as its to take away.
    expect(deletePlan(view({}, { status: "finished", parent: { run: "p", station: "s", task: "t" }, worktree: { branch: "harnix/p", path: "/w/p" } as never })).branch).toBe(null);
    const answer = { runs: [{ run: "c1", deleted: true, removed: [], kept: [], failed: [] }, { run: "r1", deleted: false, removed: [], kept: [], failed: [{ what: "sessions", why: "x" }] }] };
    expect(deleteTotals(answer, "r1")).toEqual({ deleted: 1, left: 1, gone: false });
    expect(deleteTotals(answer, "c1").gone).toBe(true);
    expect(deleteTotals(null, "r1")).toEqual({ deleted: 0, left: 0, gone: false });
  });

  it("asks first, saying what goes and what stays, then lists what was taken away and kept", async () => {
    const fake = fakeHost({
      "flow.run.delete": {
        runs: [
          {
            run: "r1",
            deleted: true,
            removed: [{ what: "sessions" }, { what: "process_dir", path: "/work/alpha/.harnix/runs/r1" }, { what: "record" }, { what: "history" }],
            kept: [
              { what: "branch", branch: "harnix/r1", why: "it holds commits not merged into the project's HEAD" },
              { what: "output_dir", path: "/work/alpha/out", why: "deliverables are kept" },
            ],
            failed: [],
          },
        ],
      },
    });
    render(
      <HostProvider host={fake.host}>
        <RunHead view={view({}, { status: "finished", output_dir: "/work/alpha/out", worktree: { branch: "harnix/r1", path: "/w/r1" } as never })} module="flow" />
      </HostProvider>,
    );
    await settle();
    await act(async () => fireEvent.click(screen.getByTestId("flow-delete-run")));
    expect(fake.confirms).toHaveLength(1);
    expect(fake.confirms[0]).toContain("r1");
    expect(fake.confirms[0]).toContain("harnix/r1");
    expect(fake.confirms[0]).toContain("/work/alpha/out");
    expect(of(fake.calls, "flow.run.delete")).toEqual([{ run: "r1" }]);
    const report = screen.getByTestId("flow-delete-run-report");
    expect(report.dataset.deleted).toBe("true");
    expect(screen.getByTestId("flow-delete-removed").textContent).toContain("/work/alpha/.harnix/runs/r1");
    expect(screen.getByTestId("flow-delete-kept").textContent).toContain("not merged");
    expect(screen.getByTestId("flow-delete-kept").textContent).toContain("/work/alpha/out");
    // Gone: nothing more to do with it.
    expect(screen.queryByTestId("flow-delete-run")).toBeNull();
    expect(screen.queryByTestId("flow-rerun")).toBeNull();
  });

  it("does nothing when the question is declined; says a refusal; offers to go on with one left marked", async () => {
    const declined = fakeHost({}, false);
    render(
      <HostProvider host={declined.host}>
        <RunHead view={view({}, { status: "finished" })} module="flow" />
      </HostProvider>,
    );
    await act(async () => fireEvent.click(screen.getByTestId("flow-delete-run")));
    expect(of(declined.calls, "flow.run.delete")).toEqual([]);
    cleanup();

    const refused = fakeHost({
      "flow.run.delete": () => {
        throw new Error("run c1 (under run r1) is active (phase: running): a run is deleted once it is over");
      },
    });
    render(
      <HostProvider host={refused.host}>
        <RunHead view={view({}, { status: "finished" })} module="flow" />
      </HostProvider>,
    );
    await act(async () => fireEvent.click(screen.getByTestId("flow-delete-run")));
    expect(screen.getByRole("alert").textContent).toContain("is active");
    cleanup();

    const left = fakeHost({
      "flow.run.delete": { runs: [{ run: "r1", deleted: false, removed: [{ what: "process_dir", path: "/p" }], kept: [], failed: [{ what: "sessions", why: "engine gone" }] }] },
    });
    render(
      <HostProvider host={left.host}>
        <RunHead view={view({}, { status: "cancelled" })} module="flow" />
      </HostProvider>,
    );
    await act(async () => fireEvent.click(screen.getByTestId("flow-delete-run")));
    expect(screen.getByTestId("flow-delete-run-report").dataset.deleted).toBe("false");
    expect(screen.getByTestId("flow-delete-failed").textContent).toContain("engine gone");
    expect(screen.getByTestId("flow-delete-run").textContent).toBe("Delete again…");
  });

  it("is not offered while the run goes, nor for a dry run", () => {
    const fake = fakeHost();
    render(
      <HostProvider host={fake.host}>
        <RunHead view={view({ plan: st("working") })} module="flow" />
      </HostProvider>,
    );
    expect(screen.queryByTestId("flow-delete-run")).toBeNull();
    cleanup();
    render(
      <HostProvider host={fake.host}>
        <RunHead view={view({}, { id: "dry-1", status: "finished" })} module="flow" />
      </HostProvider>,
    );
    expect(screen.queryByTestId("flow-delete-run")).toBeNull();
  });
});

describe("a proposal card the run records", () => {
  it("reads its state from the run and accepts or dismisses by id", async () => {
    const open = view({}, { proposals: [{ id: "p1", station: "sign", round: 1, task: "sign", kind: "rework", to: "plan", reason: "thin", by: { kind: "session", id: "s" }, at: 0, status: "open" }] });
    const fake = fakeHost({ "flow.get": open });
    render(
      <HostProvider host={fake.host}>
        <ProposalCard id="e1" proposal={{ run: "r1", station: "sign", id: "p1", kind: "rework", to: "plan", reason: "thin" }} />
      </HostProvider>,
    );
    await settle();
    expect(screen.getByTestId("flow-proposal").dataset.state).toBe("open");
    await act(async () => fireEvent.click(screen.getByTestId("flow-proposal-accept")));
    expect(of(fake.calls, "flow.proposal.accept")).toEqual([{ run: "r1", id: "p1" }]);
    await act(async () => fireEvent.click(screen.getByTestId("flow-proposal-dismiss")));
    expect(of(fake.calls, "flow.proposal.dismiss")).toEqual([{ run: "r1", id: "p1" }]);
    cleanup();

    const dismissed = view({}, { proposals: [{ ...open.record.proposals![0]!, status: "dismissed" }] });
    const after = fakeHost({ "flow.get": dismissed });
    render(
      <HostProvider host={after.host}>
        <ProposalCard id="e1" proposal={{ run: "r1", station: "sign", id: "p1", kind: "rework", to: "plan", reason: "thin" }} />
      </HostProvider>,
    );
    await settle();
    expect(screen.getByTestId("flow-proposal-dismissed")).toBeTruthy();
    expect(screen.queryByTestId("flow-proposal-accept")).toBeNull();
  });
});

describe("bundles", () => {
  it("shows a bundle: origin, governed, what it requires and does not meet, settings, start route", () => {
    const fake = fakeHost();
    render(
      <HostProvider host={fake.host}>
        <BundleDetail module="flow" row={BUNDLE} />
      </HostProvider>,
    );
    const box = screen.getByTestId("flow-bundle-xforge");
    expect(box.textContent).toContain("1.2.0");
    expect(box.textContent).toContain("xforge-plugin");
    expect(screen.getByTestId("flow-bundle-governed")).toBeTruthy();
    expect(screen.getByTestId("flow-bundle-requires").dataset.unmet).toBe("1");
    expect(screen.getByTestId("flow-bundle-requires").textContent).toContain(">=9.0.0");
    expect(screen.getByTestId("flow-bundle-start").textContent).toContain("quick → solid");
    expect(screen.getByTestId("flow-bundle-start").textContent).toContain("xforge/triage");
    expect(screen.getByTestId("flow-bundle-settings").textContent).toContain(".harnix/governance/xforge.yaml");
    expect(screen.getByTestId("flow-command-readonly-status").textContent).toContain("list, get");
  });

  it("lists the jobs a bundle suggests and adds one as a schedule switched off, where there are schedules", async () => {
    const schedule = { title: "Weekly", timing: { kind: "cron", expr: "0 9 * * 1" }, target: { kind: "task", flow: "xforge/quick", subject: "Weekly", project_root: "/work/alpha" }, missed: "skip", enabled: false, origin: { bundle: "xforge", job: "weekly" }, time_zone: "Asia/Shanghai" };
    const jobs = [
      { id: "weekly", name: "Weekly", cron: "0 9 * * 1", flow: "xforge/quick", schedule },
      { id: "look", name: "Look", cron: "0 8 * * *" },
    ];
    const fake = fakeHost({ "schedule.create": { id: "s1" } });
    (fake.host as { extensions: unknown }).extensions = { list: () => [{ id: "schedule", enabled: true }], onChange: () => () => {} };
    render(
      <HostProvider host={fake.host}>
        <BundleJobs jobs={jobs} project="/work/alpha" />
      </HostProvider>,
    );
    expect(screen.getByTestId("flow-bundle-job-look").textContent).toContain("Not a run of one of the bundle's flows");
    expect(screen.getByTestId("flow-bundle-job-zone").textContent).toBe("Asia/Shanghai");
    await act(async () => fireEvent.click(screen.getByTestId("flow-bundle-job-add")));
    expect(of(fake.calls, "schedule.create")).toEqual([schedule]);
    expect(screen.getByTestId("flow-bundle-job-added")).toBeTruthy();
    cleanup();

    const none = fakeHost();
    (none.host as { extensions: unknown }).extensions = { list: () => [], onChange: () => () => {} };
    render(
      <HostProvider host={none.host}>
        <BundleJobs jobs={jobs} project="/work/alpha" />
      </HostProvider>,
    );
    expect(screen.queryByTestId("flow-bundle-job-add")).toBeNull();
    expect(screen.getByTestId("flow-bundle-job-weekly").textContent).toContain("no schedules");
  });

  it("runs a command with its arguments: one that only reads at once, one that may write after asking", async () => {
    const fake = fakeHost({ "flow.command": { text: "3 items", written: ["data/state.json"] } });
    render(
      <HostProvider host={fake.host}>
        <BundleCommands module="flow" bundle="xforge" row={BUNDLE} run="r1" project="/work/alpha" />
      </HostProvider>,
    );
    fireEvent.click(screen.getByTestId("flow-command-open-status"));
    fireEvent.change(screen.getByTestId("flow-command-args-status"), { target: { value: "list" } });
    expect(screen.getByTestId("flow-command-reads-status").dataset.only).toBe("true");
    await act(async () => fireEvent.click(screen.getByTestId("flow-command-run-status")));
    expect(fake.confirms).toEqual([]);
    expect(of(fake.calls, "flow.command")).toEqual([{ command: "status", bundle: "xforge", args: ["list"], run: "r1", project_root: "/work/alpha" }]);
    expect(screen.getByTestId("flow-command-answer-status").textContent).toContain("3 items");
    expect(screen.getByTestId("flow-command-answer-status").textContent).toContain("data/state.json");

    fireEvent.change(screen.getByTestId("flow-command-args-status"), { target: { value: 'set 1 "a b"' } });
    expect(screen.getByTestId("flow-command-reads-status").dataset.only).toBe("false");
    await act(async () => fireEvent.click(screen.getByTestId("flow-command-run-status")));
    expect(fake.confirms.length).toBe(1);
    expect(of(fake.calls, "flow.command").at(-1)).toEqual({ command: "status", bundle: "xforge", args: ["set", "1", "a b"], run: "r1", project_root: "/work/alpha" });
  });

  it("shows a refusal, and nothing for a bundle with no commands", async () => {
    const fake = fakeHost({ "flow.command": () => Promise.reject(new Error("not this one")) }, false);
    render(
      <HostProvider host={fake.host}>
        <BundleCommands module="flow" bundle="xforge" row={BUNDLE} />
      </HostProvider>,
    );
    fireEvent.click(screen.getByTestId("flow-command-open-plain"));
    await act(async () => fireEvent.click(screen.getByTestId("flow-command-run-plain")));
    expect(screen.getByTestId("flow-command-error-plain").textContent).toContain("not this one");
    cleanup();
    render(
      <HostProvider host={fake.host}>
        <BundleCommands module="flow" bundle="none" row={{ ...BUNDLE, commands: [] }} />
      </HostProvider>,
    );
    expect(screen.queryByTestId("flow-bundle-commands")).toBeNull();
  });

  it("checks a project for its bundles: each finding's level, where, and how to fix it", async () => {
    const fake = fakeHost({
      "flow.doctor": { project_root: "/work/alpha", bundles: [{ bundle: "xforge", script: "doctor", findings: [{ level: "warn", message: "the project is not trusted", fix: "trust the project in Harnix" }, { level: "error", message: "no config", path: ".harnix/x.yaml" }], log: "ran" }] },
    });
    render(
      <HostProvider host={fake.host}>
        <BundleDoctor module="flow" bundle="xforge" project="/work/alpha" />
      </HostProvider>,
    );
    await act(async () => fireEvent.click(screen.getByTestId("flow-doctor-run")));
    expect(of(fake.calls, "flow.doctor")).toEqual([{ project_root: "/work/alpha", bundle: "xforge" }]);
    const answer = screen.getByTestId("flow-doctor-answer");
    expect(answer.dataset.errors).toBe("1");
    expect(answer.dataset.warnings).toBe("1");
    expect(screen.getByTestId("flow-doctor-bundle-xforge").textContent).toContain("Fix: trust the project in Harnix");
    expect(screen.getByTestId("flow-doctor-bundle-xforge").textContent).toContain(".harnix/x.yaml");
  });

  it("tries a gate once and shows its verdict, or why it could not", async () => {
    const fake = fakeHost({ "flow.gate_try": { tried: true, verdict: "fail", summary: "2 problems", findings: [{ severity: "error", message: "bad", path: "a.rs", line: 3 }], judged: "/work/alpha", log: "out" } });
    render(
      <HostProvider host={fake.host}>
        <GateTry module="flow" gate="lint" />
      </HostProvider>,
    );
    await act(async () => fireEvent.click(screen.getByTestId("flow-gate-try-run-lint")));
    expect(of(fake.calls, "flow.gate_try")).toEqual([{ gate: "lint" }]);
    expect(screen.getByTestId("flow-gate-try-answer-lint").dataset.verdict).toBe("fail");
    cleanup();
    const bad = fakeHost({ "flow.gate_try": { tried: false, problems: ["no gate lint"] } });
    render(
      <HostProvider host={bad.host}>
        <GateTry module="flow" gate="lint" />
      </HostProvider>,
    );
    await act(async () => fireEvent.click(screen.getByTestId("flow-gate-try-run-lint")));
    expect(screen.getByTestId("flow-gate-try-problems-lint").textContent).toContain("no gate lint");
  });
});
