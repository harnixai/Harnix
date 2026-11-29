/**
 * What the run records carry, drawn: a gate's verdict in the station panel, votes and outside
 * approvals, `when`, deliveries and `task_exit`, reworks and forks; the run head's pace, digest,
 * route, switch, archive, warnings (and the banner line for a new one) and proposals; the
 * processes a run started; rework counts on the graph; usage by model in the flows' usage.
 */

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { HostProvider, Registry, setLocale, type HostApi } from "@harnix/react";

import { FlowGraph } from "../src/FlowGraph";
import { RunHead, RunPanel } from "../src/RunPanel";
import { StationPanel } from "../src/StationPanel";
import { UsageByFlow } from "../src/UsageByFlow";
import { registerFlowStrings } from "../src/strings";
import type { CheckRec, FlowDef, History, RunRecord, RunView, StationRec } from "../src/types";

afterEach(cleanup);
setLocale("en");
registerFlowStrings(new Registry());

const DEF: FlowDef = {
  name: "ship",
  title: "Ship",
  stations: [
    { id: "draft", executor: { kind: "session" }, exit: [{ kind: "output" }] },
    { id: "lint", needs: ["draft"], exit: [{ kind: "gate", gate: "lint" }, { kind: "confirm", who: "owner", label: "Breaking change", when: { gate: "lint", fact: "breaking" } }], on_unmet: { rework_to: "draft", max: 2 } },
    { id: "sign", needs: ["lint"], exit: [{ kind: "confirm", who: "reviewer", min: 2, not: ["author"] }], rework_to: ["draft"] },
    {
      id: "legal",
      needs: ["sign"],
      exit: [{ kind: "confirm", via: "mcp", mcp: { server: "feishu", request: { tool: "a" }, status: { tool: "b" }, decision: { path: "s", approved: ["Y"], rejected: ["N"] } } }],
    },
  ],
};

const st = (status: StationRec["status"], extra: Partial<StationRec> = {}): StationRec => ({ status, round: 1, rounds_total: 1, auto_reworks: 0, ...extra });
const findings = (n: number, severity: "error" | "warn" = "error") => Array.from({ length: n }, (_, i) => ({ rule: "r", severity, path: `src/f${i}.rs`, line: i + 1, message: `m${i}` }));

function view(stations: Record<string, StationRec>, extra: Partial<RunRecord> = {}, more: Partial<RunView> = {}): RunView {
  return {
    record: {
      format: 1,
      id: "r1",
      flow: "ship",
      def_digest: "abcdef0123456789",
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
    ...more,
  };
}

function fakeHost(answers: Record<string, unknown> = {}) {
  const calls: [string, unknown][] = [];
  const notices: [string, string | undefined][] = [];
  const host = {
    call: vi.fn(async (method: string, params?: unknown) => {
      calls.push([method, params]);
      return answers[method] ?? null;
    }),
    subscribe: vi.fn(() => () => {}),
    session: { open: vi.fn() },
    shell: { notice: vi.fn((text: string, tone?: string) => void notices.push([text, tone])) },
    t: (k: string) => k,
  } as unknown as HostApi;
  return { host, calls, notices };
}

function panel(v: RunView, station: string, tab: "run" | "definition" = "run") {
  const fake = fakeHost();
  render(
    <HostProvider host={fake.host}>
      <StationPanel station={station} def={DEF} view={v} module="flow" initialTab={tab} />
    </HostProvider>,
  );
  return fake;
}

describe("a gate's verdict in the station panel", () => {
  it("an error: its own tone and the words for it; nothing is sent back by itself", () => {
    const error: CheckRec = { cond: 0, kind: "gate", label: "lint", round: 1, status: "error", detail: "semgrep not found", at: 0 };
    panel(view({ lint: st("unmet", { checks: [error] }) }, {}, { unmet: { lint: [error] } }), "lint");
    expect(screen.getByTestId("flow-unmet-hint").textContent).toContain("reached no verdict");
    const unmet = screen.getByTestId("flow-unmet");
    expect(unmet.querySelector(".hx-flow-pill.hx-flow-tone-alert")?.textContent).toBe("no verdict");
    expect(unmet.querySelector('[data-testid="flow-no-verdict"]')?.textContent).toContain("the gate reached no verdict; nothing is sent back automatically".replace(/^t/, "T"));
  });

  it("the findings in a table, ten and the rest folded; the evidence with its digest; the metrics and facts", () => {
    const c: CheckRec = {
      cond: 0,
      kind: "gate",
      label: "lint",
      round: 1,
      status: "fail",
      at: 0,
      findings: [...findings(11), ...findings(1, "warn")],
      evidence: [{ path: "report.json", sha256: "0123456789abcdef0123", size: 2048 }],
      metrics: { files: 3 },
      facts: { breaking: false },
    };
    panel(view({ lint: st("unmet", { checks: [c] }) }), "lint");
    const checks = screen.getByTestId("flow-checks");
    expect(checks.querySelector('[data-testid="flow-finding-counts"]')?.getAttribute("data-errors")).toBe("11");
    expect(checks.querySelector('[data-testid="flow-finding-counts"]')?.getAttribute("data-warnings")).toBe("1");
    const table = checks.querySelector('[data-testid="flow-findings"]')!;
    expect(table.getAttribute("data-count")).toBe("12");
    expect(table.querySelectorAll(":scope > table tbody tr")).toHaveLength(10);
    expect(table.querySelector('[data-testid="flow-findings-more"] summary')?.textContent).toBe("2 more");
    expect(table.querySelector("tbody tr")?.textContent).toContain("src/f0.rs:1");
    expect(checks.querySelector('[data-testid="flow-evidence"]')?.textContent).toContain("report.json 0123456789ab · 2.0 KB");
    expect(checks.querySelector('[data-testid="flow-metrics"]')?.textContent).toContain("files3");
    expect(checks.querySelector('[data-testid="flow-facts"]')?.textContent).toContain("breakingfalse");
  });

  it("a when: required with why; an exit it left out listed faint, with what said so", () => {
    const gate: CheckRec = { cond: 0, kind: "gate", label: "lint", round: 1, status: "pass", at: 0, facts: { breaking: false } };
    const asked: CheckRec = { cond: 1, kind: "confirm", label: "Breaking change", round: 1, status: "wait", at: 0, when: { required: true, why: "lint gave no answer", value: null } };
    panel(view({ lint: st("working", { checks: [gate, asked], not_required: [{ cond: 1, label: "Breaking change", round: 1, when: { gate: "lint", fact: "breaking" }, value: false }, { cond: 1, label: "old", round: 0, when: { gate: "lint", fact: "x" }, value: false }] }) }), "lint");
    const when = screen.getByTestId("flow-checks").querySelector('[data-testid="flow-when"]')!;
    expect(when.getAttribute("data-when")).toBe("required");
    expect(when.textContent).toContain("lint gave no answer");
    const left = screen.getByTestId("flow-not-required");
    expect(left.querySelectorAll("li")).toHaveLength(1);
    expect(left.textContent).toContain("not required this round: lint: breaking gave false");
  });
});

describe("votes and approvals", () => {
  it("each confirm exit's votes, and who may not cast them as far as the record says", () => {
    const v = view(
      { draft: st("passed", { tasks: [{ id: "draft", status: "submitted", attempt: 1, delivery: { by: { kind: "session", id: "s1" }, at: 0, executor: "session" } }] }), sign: st("working") },
      {},
      { votes: { sign: [{ cond: 0, approvals: 1, rejections: 1, min: 2 }] } },
    );
    panel(v, "sign");
    const votes = screen.getByTestId("flow-votes-0");
    expect(votes.textContent).toContain("1 of 2 approvals, 1 rejected");
    expect(screen.getByTestId("flow-barred-0").textContent).toBe("May not vote: device:me (started the run), session:s1 (handed work in)");
    expect((screen.getByTestId("flow-confirm") as HTMLButtonElement).disabled).toBe(false);
  });

  it("with one approver no count and no one barred: who decided this round, else that one confirmation passes", () => {
    const v = view({ sign: st("working") }, {}, { one_approver: true, votes: { sign: [{ cond: 0, approvals: 0, rejections: 0, min: 1 }] } });
    panel(v, "sign");
    const votes = screen.getByTestId("flow-votes-0");
    expect(votes.dataset.oneApprover).toBe("true");
    expect(votes.textContent).toContain("One confirmation by the user passes");
    expect(votes.textContent).not.toContain("approvals");
    expect(screen.queryByTestId("flow-barred-0")).toBeNull();
    cleanup();
    const decided = view(
      { sign: st("unmet", { confirms: [{ by: { kind: "person", id: "user" }, at: 0, round: 1, pass: false, reason: "not yet" }] }) },
      {},
      { one_approver: true },
    );
    panel(decided, "sign");
    expect(screen.getByTestId("flow-votes-0").textContent).toContain("Voted this round: person:user rejected (not yet)");
    cleanup();
    panel(view({}, {}, { one_approver: true }), "sign", "definition");
    expect([...screen.getByTestId("flow-confirm-rules-0").querySelectorAll("[data-rule]")].map((x) => (x as HTMLElement).dataset.rule)).toEqual(["oneApprover", "bindsDeliverables"]);
  });

  it("a device the module says may not vote: the vote disabled, and why", () => {
    panel(view({ sign: st("working") }, {}, { may: { sign: { confirm: false, why: "you handed work in" } } }), "sign");
    expect((screen.getByTestId("flow-confirm") as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByTestId("flow-reject") as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByTestId("flow-may-not-confirm").textContent).toBe("This device may not vote here: you handed work in");
  });

  it("an outside approval: when it was asked and checked, its link — and no confirm here", () => {
    const v = view({ legal: st("working", { approvals: [{ cond: 0, round: 1, requested_at: 0, polled_at: 1000, request: { id: 7 }, link: "https://approvals.example/7" }] }) });
    panel(v, "legal");
    expect(screen.queryByTestId("flow-confirm")).toBeNull();
    expect(screen.getByTestId("flow-outside-only")).toBeTruthy();
    const line = screen.getByTestId("flow-approval-0");
    expect(line.dataset.requested).toBe("true");
    expect(line.textContent).toContain("outside approval · feishu");
    expect(line.textContent).toContain("last checked");
    const link = screen.getByTestId("flow-approval-link-0") as HTMLAnchorElement;
    expect([link.getAttribute("href"), link.getAttribute("rel")]).toEqual(["https://approvals.example/7", "noopener noreferrer"]);
  });

  it("a decision says how it was made, for which exit, and what it bound", () => {
    const v = view({
      legal: st("passed", { confirms: [{ by: { kind: "mcp", id: "Ann" }, at: 0, round: 1, pass: true, via: "mcp", ref: "https://approvals.example/7", cond: 0, binds: { "out/spec.md": "feedfacecafe0000" } }] }),
    });
    panel(v, "legal");
    const li = screen.getByTestId("flow-confirms").querySelector("li")!;
    expect(li.dataset.via).toBe("mcp");
    expect(li.textContent).toContain("outside approval · for Confirm");
    expect(li.querySelector("a")?.getAttribute("href")).toBe("https://approvals.example/7");
    expect(li.querySelector('[data-testid="flow-confirm-binds"]')?.textContent).toContain("out/spec.md feedfacecafe");
  });

  it("a governed run cannot be forced", () => {
    panel(view({ sign: st("unmet") }, { governed: true }), "sign");
    expect((screen.getByTestId("flow-force") as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByTestId("flow-governed")).toBeTruthy();
  });

  it("the definition page writes a confirm's rules and an exit's when", () => {
    panel(view({}), "sign", "definition");
    expect([...screen.getByTestId("flow-confirm-rules-0").querySelectorAll("[data-rule]")].map((x) => (x as HTMLElement).dataset.rule)).toEqual(["min", "not", "bindsDeliverables"]);
    expect(screen.getByTestId("flow-confirm-rules-0").textContent).toContain("At least 2 approvals");
    // The exits stay the list's only items.
    expect(screen.getByTestId("flow-exit").querySelectorAll("li")).toHaveLength(1);
    cleanup();
    panel(view({}), "lint", "definition");
    expect(screen.getByTestId("flow-exit-when-1").textContent).toBe("Only when lint: breaking");
  });
});

describe("the work a station did", () => {
  it("who handed in and how, a task_exit's checks, a round started over and the fork of its children", () => {
    const sendBack: CheckRec = { cond: 0, kind: "gate", label: "lint", round: 1, status: "fail", at: 0, findings: findings(1) };
    const v = view({
      draft: st("working", {
        round: 2,
        reworked: { by: { kind: "flow", id: "on_unmet" }, at: 0, reason: "on_unmet of lint", from: "lint", unmet: [sendBack] },
        fork: { round: 2, commit: "0123456789abcdef", at: 0, children: { t1: "r1-c1" } },
        tasks: [
          {
            id: "t1",
            status: "claimed",
            attempt: 1,
            delivery: { by: { kind: "session", id: "main" }, at: 0, executor: "agent", agent: { task: "a-7", session: "main/side-7" } },
            task_exit: { seq: 2, status: "fail", by: { kind: "session", id: "main" }, at: 0, checks: [sendBack] },
          },
        ],
      }),
    });
    panel(v, "draft");
    expect(screen.getByTestId("flow-reworked").textContent).toContain("Sent back by lint, unmet");
    expect(screen.getByTestId("flow-reworked-unmet").querySelectorAll("li")).toHaveLength(1);
    expect(screen.getByTestId("flow-fork").textContent).toContain("0123456");
    expect(screen.getByTestId("flow-fork").textContent).toContain("t1 → r1-c1");
    expect(screen.getByTestId("flow-delivery-t1").dataset.executor).toBe("agent");
    expect(screen.getByTestId("flow-delivery-t1").textContent).toContain("from sub-agent task a-7");
    expect(screen.getByTestId("flow-open-agent-t1")).toBeTruthy();
    const exit = screen.getByTestId("flow-task-exit-t1");
    expect([exit.dataset.status, exit.dataset.seq]).toEqual(["fail", "2"]);
    expect(exit.textContent).toContain("Hand-in #2");
  });
});

describe("the run head", () => {
  it("its pace, its definition's digest, how its flow was chosen and switched, its archive, its child runs, its models", () => {
    const v = view(
      { draft: st("passed", { tasks: [{ id: "d", status: "submitted", attempt: 1, child: "r1-c1", usage: { input_tokens: 10, output_tokens: 0, turns: 1, by_model: { "claude-x": { input_tokens: 10, output_tokens: 0 } } } }] }) },
      {
        pace: "step",
        routed: { by: "triage", reason: "a bug report" },
        switched: [{ from: "ship", to: "hotfix", by: { kind: "device", id: "me" }, at: 0, reason: "urgent" }],
        archive: { dir: "archive/2026-11-29-ship", record_sha256: "aa" },
      },
    );
    const fake = fakeHost();
    render(
      <HostProvider host={fake.host}>
        <RunHead view={v} module="flow" />
      </HostProvider>,
    );
    expect(screen.getByTestId("flow-run-pace").textContent).toBe("step by step");
    expect(screen.getByTestId("flow-run-def-digest").textContent).toBe(" · definition abcdef0");
    expect(screen.getByTestId("flow-run-routed").textContent).toBe("Flow chosen by triage — a bug report");
    expect(screen.getByTestId("flow-run-switched").textContent).toContain("Switched from ship to hotfix");
    expect(screen.getByTestId("flow-run-archive").dataset.dir).toBe("archive/2026-11-29-ship");
    expect(screen.getByTestId("flow-run-children").textContent).toContain("r1-c1");
    expect(screen.getByTestId("flow-run-models").textContent).toBe("By model: claude-x 10");
    expect(screen.getByTestId("flow-run-tokens").getAttribute("title")).toBe("claude-x 10");
  });

  it("the warnings under it, and a line in the banner when one comes that was not there before", async () => {
    const warned = (n: number) => view({ lint: st("passed", { checks: [{ cond: 0, kind: "gate", label: "lint", round: 1, status: "pass", at: 0, findings: findings(n, "warn") }] }) }, { id: "r-warn" });
    const fake = fakeHost();
    const page = render(
      <HostProvider host={fake.host}>
        <RunHead view={warned(1)} module="flow" />
      </HostProvider>,
    );
    expect(screen.getByTestId("flow-run-warnings").dataset.count).toBe("1");
    // What it had when first drawn is listed, not announced.
    expect(fake.notices).toEqual([]);
    page.rerender(
      <HostProvider host={fake.host}>
        <RunHead view={warned(2)} module="flow" />
      </HostProvider>,
    );
    expect(fake.notices).toEqual([["Ship it: lint warns — m1", "info"]]);
  });

  it("what the sessions proposed, from the record: the open ones with 接受, the decided folded", async () => {
    const p = (id: string, status: "open" | "accepted", kind: "rework" | "cancel" = "rework") => ({ id, station: "sign", round: 1, task: "sign", kind, to: kind === "rework" ? "draft" : null, reason: "needs work", by: { kind: "session", id: "s" }, at: 0, status });
    const v = view({}, { proposals: [p("p1", "open"), p("p2", "accepted", "cancel")] });
    const fake = fakeHost();
    render(
      <HostProvider host={fake.host}>
        <RunHead view={v} module="flow" />
      </HostProvider>,
    );
    expect(screen.getByTestId("flow-run-proposals").dataset.open).toBe("1");
    expect(screen.getByTestId("flow-run-proposal-p1").textContent).toContain("sign proposes sending the work back to draft");
    expect(screen.getByTestId("flow-run-proposals-decided").textContent).toContain("accepted");
    await act(async () => fireEvent.click(screen.getByTestId("flow-run-proposal-accept-p1")));
    expect(fake.calls.at(-1)).toEqual(["flow.proposal.accept", { run: "r1", id: "p1" }]);
    // 不采纳 is recorded on the run, for every page.
    await act(async () => fireEvent.click(screen.getByTestId("flow-run-proposal-dismiss-p1")));
    expect(fake.calls.at(-1)).toEqual(["flow.proposal.dismiss", { run: "r1", id: "p1" }]);
  });
});

describe("the run panel", () => {
  it("lists the processes from the history — command, sandbox, end — and counts reworks on the graph", async () => {
    const v = view({ lint: st("passed", { auto_reworks: 2 }) });
    const history: History[] = [
      { run: "r1", seq: 1, at: 0, by: { kind: "flow", id: "exec" }, op: "exec", station: "lint", detail: { for: "gate lint", argv: ["semgrep", "--config", "a b"], cwd: "/w", profile: { kind: "read" }, network: false, code: 1, ms: 1500, enforced: { backend: "seatbelt", filesystem: true, network: true } } },
      { run: "r1", seq: 2, at: 0, by: { kind: "device", id: "me" }, op: "rework", station: "draft", detail: { reason: "again" } },
    ];
    const fake = fakeHost({ "flow.get": v, "flow.history": history, "flow.sessions": {} });
    render(
      <HostProvider host={fake.host}>
        <RunPanel module="flow" run="r1" />
      </HostProvider>,
    );
    await act(async () => undefined);
    const row = screen.getByTestId("flow-exec-1");
    expect([row.dataset.profile, row.dataset.held, row.dataset.code]).toEqual(["read", "ok", "1"]);
    expect(row.textContent).toContain("semgrep --config 'a b'");
    expect(row.textContent).toContain("read only · no network");
    expect(row.textContent).toContain("exit 1");
    expect(row.textContent).toContain("1s");
    expect(screen.getByTestId("flow-rework-count-lint-draft").textContent).toBe("×2");
    expect(screen.getByTestId("flow-rework-count-sign-draft").textContent).toBe("×1");
  });

  it("a gate result's chip counts its findings; the graph marks a station whose gate reached no verdict", () => {
    const v = view({ lint: st("unmet", { checks: [{ cond: 0, kind: "gate", label: "lint", round: 1, status: "error", at: 0, findings: findings(2) }] }) });
    const fake = fakeHost();
    render(
      <HostProvider host={fake.host}>
        <FlowGraph def={DEF} view={v} />
      </HostProvider>,
    );
    expect(screen.getByTestId("flow-node-lint").dataset.noVerdict).toBe("true");
    expect(screen.getByTestId("flow-node-lint").textContent).toContain("2 found");
  });
});

describe("usage by model", () => {
  it("the flows' usage has a column of models once a record says", async () => {
    const run = { id: "r1", flow: "ship", subject: "", status: "finished", rev: 1, created_at: 2000, finished_at: 3000, usage: { input_tokens: 30, output_tokens: 0, turns: 1, by_model: { a: { input_tokens: 20, output_tokens: 0 }, b: { input_tokens: 10, output_tokens: 0 } } } };
    const fake = fakeHost({ "flow.list": [run], "flow.defs": [] });
    render(
      <HostProvider host={fake.host}>
        <UsageByFlow module="flow" since={1000} />
      </HostProvider>,
    );
    await act(async () => undefined);
    expect(screen.getByTestId("usage-by-flow").querySelector('tbody [data-column="models"]')?.textContent).toBe("a 20 · b 10");
  });
});
