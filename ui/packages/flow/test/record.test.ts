/**
 * What the merged library's run records carry, read off them: a gate's verdict in full, a
 * confirm's votes and rules and who it bars, `when`, proposals and warnings, child runs nested,
 * reworks along the graph's edges, the processes a run started, usage by model, and the stations'
 * hands under a governed run, an outside approval and a device that may not vote.
 */

import { describe, expect, it } from "vitest";

import {
  PART_KINDS,
  addUsage,
  argvText,
  barredVoters,
  byModel,
  byModelLine,
  checkMark,
  checkTone,
  childRunsOf,
  confirmExits,
  confirmRules,
  execHeld,
  execsOf,
  externalLink,
  findingCounts,
  findingPlace,
  formatBytes,
  hasVerdictDetails,
  keyValues,
  nestRuns,
  newWarnings,
  partDir,
  proposalsOf,
  reworkCounts,
  runUsage,
  runWarnings,
  stationActions,
  votesFor,
  whenSource,
  whenState,
  type ConfirmExit,
} from "../src/model";
import type { CheckRec, FlowDef, History, ProposalRec, RunRecord, Station, StationRec } from "../src/types";

const check = (extra: Partial<CheckRec> = {}): CheckRec => ({ kind: "gate", label: "lint", round: 1, status: "fail", at: 0, ...extra });
const st = (status: StationRec["status"], extra: Partial<StationRec> = {}): StationRec => ({ status, round: 1, rounds_total: 1, auto_reworks: 0, ...extra });

const DEF: FlowDef = {
  name: "ship",
  stations: [
    { id: "draft", executor: { kind: "session" }, exit: [{ kind: "output" }] },
    { id: "lint", needs: ["draft"], exit: [{ kind: "gate", gate: "lint" }], on_unmet: { rework_to: "draft", max: 2 } },
    {
      id: "sign",
      needs: ["lint"],
      exit: [
        { kind: "confirm", who: "reviewer", min: 2, not: ["author"] },
        { kind: "confirm", via: "mcp", mcp: { server: "feishu", request: { tool: "a" }, status: { tool: "b" }, decision: { path: "s", approved: ["Y"], rejected: ["N"] } } },
      ],
      rework_to: ["draft"],
    },
  ],
};

function record(stations: Record<string, StationRec>, extra: Partial<RunRecord> = {}): RunRecord {
  return {
    format: 1,
    id: "r1",
    flow: "ship",
    def_digest: "abcdef0123",
    def: DEF,
    subject: "s",
    inputs: {},
    status: "active",
    rev: 1,
    seq: 1,
    created_at: 0,
    created_by: { kind: "device", id: "me" },
    stations,
    workspace: "scratch",
    trigger: { kind: "manual", by: { kind: "device", id: "me" } },
    ...extra,
  };
}

describe("a gate's verdict", () => {
  it("an error has a tone and a mark of its own: no verdict is neither a failure nor a wait", () => {
    expect(["pass", "fail", "wait", "error"].map(checkTone)).toEqual(["ok", "error", "muted", "alert"]);
    expect(["pass", "fail", "wait", "error"].map(checkMark)).toEqual(["✓", "✗", "…", "?"]);
  });

  it("counts findings by severity and says where each is", () => {
    const c = check({ findings: [{ severity: "error", message: "a", path: "x.rs", line: 3 }, { severity: "warn", message: "b", path: "y.rs" }, { severity: "error", message: "c" }] });
    expect(findingCounts(c)).toEqual({ error: 2, warn: 1 });
    expect(findingCounts(check())).toEqual({ error: 0, warn: 0 });
    expect(c.findings!.map(findingPlace)).toEqual(["x.rs:3", "y.rs", ""]);
  });

  it("has details when it carries findings, evidence, metrics, facts or a when", () => {
    expect(hasVerdictDetails(check())).toBe(false);
    expect(hasVerdictDetails(check({ metrics: { n: 1 } }))).toBe(true);
    expect(hasVerdictDetails(check({ evidence: [{ path: "a", sha256: "0", size: 1 }] }))).toBe(true);
    expect(hasVerdictDetails(check({ when: { required: true, why: "breaking = true" } }))).toBe(true);
    expect(keyValues({ b: true, a: "x", c: { d: 1 } })).toEqual([["a", "x"], ["b", "true"], ["c", '{"d":1}']]);
    expect([512, 2048, 3 * 1024 * 1024, undefined].map(formatBytes)).toEqual(["512 B", "2.0 KB", "3.0 MB", ""]);
  });

  it("the parts include scripts, in their own directory", () => {
    expect(PART_KINDS).toContain("script");
    expect(partDir("script")).toBe("scripts");
  });
});

describe("confirmations", () => {
  const sign = DEF.stations[2]!;
  const [person, outside] = confirmExits(sign).map((c) => c.exit);

  it("lists a station's confirm exits by their index, and tells an outside approval from a person's", () => {
    expect(confirmExits(sign).map((c) => [c.cond, c.exit.via ?? "person"])).toEqual([
      [0, "person"],
      [1, "mcp"],
    ]);
  });

  it("puts the rules in words: how many, who may not vote, what an approval binds; an outside one is decided there", () => {
    expect(confirmRules(person!).map((r) => [r.key, r.vars])).toEqual([
      ["min", { n: "2" }],
      ["not", { list: "author" }],
      ["bindsDeliverables", undefined],
    ]);
    expect(confirmRules(outside!).map((r) => r.key)).toEqual(["mcp"]);
    const settings: ConfirmExit = { kind: "confirm", min: "${settings.review.min}", reject: "majority", distinct: false, separate: "${settings.review.separate}", binds: [], timeout: "3d" };
    expect(confirmRules(settings).map((r) => r.key)).toEqual(["min", "notDistinct", "rejectMajority", "separateSetting", "bindsNone", "timeout"]);
    expect(confirmRules({ kind: "confirm", binds: ["${data_dir}/specs/*.md"], reject: "${settings.r}" }).map((r) => [r.key, r.vars])).toEqual([
      ["rejectSetting", { v: "${settings.r}" }],
      ["binds", { list: "${data_dir}/specs/*.md" }],
    ]);
  });

  it("with one approver a person's exit says one confirmation passes in place of its counting, and bars no one", () => {
    expect(confirmRules(person!, true).map((r) => r.key)).toEqual(["oneApprover", "bindsDeliverables"]);
    const settings: ConfirmExit = { kind: "confirm", min: 3, reject: "majority", distinct: false, separate: true, not: ["author"], binds: [], timeout: "3d" };
    expect(confirmRules(settings, true).map((r) => r.key)).toEqual(["oneApprover", "bindsNone", "timeout"]);
    expect(confirmRules(outside!, true).map((r) => r.key)).toEqual(["mcp"]);
    expect(barredVoters(record({}), settings, true)).toBeNull();
    expect(barredVoters(record({}), { ...outside!, not: ["author"] }, true)).not.toBeNull();
  });

  it("with the author barred: whoever started the run and every actor that handed work in, once each", () => {
    const rec = record({
      draft: st("passed", { tasks: [{ id: "draft", status: "submitted", attempt: 1, delivery: { by: { kind: "session", id: "s1" }, at: 0, executor: "session" } }] }),
      lint: st("passed", { tasks: [{ id: "x", status: "submitted", attempt: 1, delivery: { by: { kind: "device", id: "me" }, at: 0, executor: "external" } }] }),
    });
    expect(barredVoters(rec, person!)).toEqual({
      actors: [
        { actor: { kind: "device", id: "me" }, why: "started" },
        { actor: { kind: "session", id: "s1" }, why: "delivered" },
      ],
      words: [],
    });
    expect(barredVoters(rec, { kind: "confirm" })).toBeNull();
    expect(barredVoters(rec, { kind: "confirm", not: ["legal"] })).toEqual({ actors: [], words: ["legal"] });
    expect(barredVoters(rec, { kind: "confirm", separate: true })?.actors).toHaveLength(2);
  });

  it("reads one exit's votes off the view", () => {
    const view = { votes: { sign: [{ cond: 0, approvals: 1, rejections: 1, min: 2 }] } };
    expect(votesFor(view, "sign", 0)).toEqual({ cond: 0, approvals: 1, rejections: 1, min: 2 });
    expect(votesFor(view, "sign", 1)).toBeNull();
    expect(votesFor(null, "sign", 0)).toBeNull();
  });

  it("a station whose confirms are all outside takes none here; a governed run forces nothing; a device the module says may not vote cannot", () => {
    const outsideOnly: Station = { id: "ext", exit: [sign.exit![1]!] };
    expect(stationActions("active", outsideOnly, st("working")).confirm).toBe(false);
    expect(stationActions("active", sign, st("working")).confirm).toBe(true);
    expect(stationActions("active", sign, st("working"), { may: { confirm: false, why: "the author" } }).confirm).toBe(false);
    expect(stationActions("active", sign, st("working"), { may: { confirm: true } }).confirm).toBe(true);
    expect(stationActions("active", sign, st("unmet"), { governed: true }).force).toBe(false);
    expect(stationActions("active", sign, st("unmet"), { governed: false }).force).toBe(true);
  });

  it("opens only an http(s) link", () => {
    expect(externalLink(" https://x.example/a/1 ")).toBe("https://x.example/a/1");
    expect(externalLink("javascript:alert(1)")).toBeNull();
    expect(externalLink("APPROVAL-7")).toBeNull();
    expect(externalLink(null)).toBeNull();
  });
});

describe("when", () => {
  it("required, not required, or not known yet", () => {
    expect(whenState({ required: true, why: "" })).toBe("required");
    expect(whenState({ required: false, why: "" })).toBe("not_required");
    expect(whenState({ why: "the gate is still running" })).toBe("pending");
    expect(whenState(null)).toBeNull();
  });

  it("says what it reads", () => {
    expect(whenSource({ gate: "interface-compat", fact: "breaking" })).toBe("interface-compat: breaking");
    expect(whenSource({ step: "build", path: "out.kind", equals: "lib" })).toBe('build: out.kind = "lib"');
    expect(whenSource({ gate: "g", fact: "f", in: [1, 2] })).toBe("g: f in [1,2]");
  });
});

describe("proposals and warnings", () => {
  const p = (id: string, status: ProposalRec["status"]): ProposalRec => ({ id, station: "sign", round: 1, task: "t", kind: "rework", to: "draft", reason: "r", by: { kind: "session", id: "s" }, at: 0, status });

  it("the open ones are the view's, else the record's; the decided ones the record's", () => {
    const rec = record({}, { proposals: [p("p1", "open"), p("p2", "accepted"), p("p3", "dismissed")] });
    expect(proposalsOf({ record: rec }).open.map((x) => x.id)).toEqual(["p1"]);
    expect(proposalsOf({ record: rec, proposals: [] }).open).toEqual([]);
    expect(proposalsOf({ record: rec }).decided.map((x) => x.id)).toEqual(["p2", "p3"]);
    expect(proposalsOf(null)).toEqual({ open: [], decided: [] });
  });

  it("every warn finding of a gate is a warning, a passed gate's and a task_exit's included, in the definition's order", () => {
    const rec = record({
      sign: st("working", { checks: [check({ label: "x", status: "pass", findings: [{ severity: "warn", message: "late" }] })] }),
      lint: st("passed", {
        checks: [check({ status: "pass", findings: [{ severity: "warn", message: "style", path: "a.rs", line: 2 }, { severity: "error", message: "no" }] })],
        tasks: [{ id: "t1", status: "submitted", attempt: 1, task_exit: { seq: 1, status: "pass", by: { kind: "session", id: "s" }, at: 0, checks: [check({ label: "fmt", status: "pass", findings: [{ severity: "warn", message: "tabs" }] })] } }],
      }),
    });
    const w = runWarnings(rec);
    expect(w.map((x) => [x.station, x.task ?? null, x.check, x.place, x.message])).toEqual([
      ["lint", null, "lint", "a.rs:2", "style"],
      ["lint", "t1", "fmt", "", "tabs"],
      ["sign", null, "x", "", "late"],
    ]);
    expect(new Set(w.map((x) => x.key)).size).toBe(3);
  });

  it("news is a warning not seen before; the first sight of a run tells of none", () => {
    const rec = record({ lint: st("passed", { checks: [check({ findings: [{ severity: "warn", message: "a" }] })] }) });
    const first = runWarnings(rec);
    expect(newWarnings(undefined, first)).toEqual([]);
    expect(newWarnings(new Set(first.map((x) => x.key)), first)).toEqual([]);
    const later = runWarnings(record({ lint: st("passed", { checks: [check({ findings: [{ severity: "warn", message: "a" }, { severity: "warn", message: "b" }] })] }) }));
    expect(newWarnings(new Set(first.map((x) => x.key)), later).map((x) => x.message)).toEqual(["b"]);
  });
});

describe("child runs", () => {
  it("nests each under its parent, the top rows in the order given", () => {
    const rows = [
      { id: "c2", parent: "p" },
      { id: "q", parent: null },
      { id: "p", parent: null },
      { id: "c1", parent: "p" },
      { id: "g", parent: "c1" },
      { id: "orphan", parent: "gone" },
    ];
    expect(nestRuns(rows, (r) => r.id, (r) => r.parent).map(({ row, depth }) => `${row.id}:${depth}`)).toEqual(["q:0", "p:0", "c2:1", "c1:1", "g:2", "orphan:0"]);
    // A cycle of parents still lists every row once.
    const loop = [
      { id: "a", parent: "b" },
      { id: "b", parent: "a" },
    ];
    expect(nestRuns(loop, (r) => r.id, (r) => r.parent).map(({ row }) => row.id).sort()).toEqual(["a", "b"]);
  });

  it("a run's children are what its tasks name, in the definition's order", () => {
    const rec = record({ sign: st("working", { tasks: [{ id: "x", status: "claimed", attempt: 1, child: "r1-c2" }] }), draft: st("passed", { tasks: [{ id: "d", status: "submitted", attempt: 1, child: "r1-c1" }] }) });
    expect(childRunsOf(rec)).toEqual([
      { station: "draft", task: "d", run: "r1-c1" },
      { station: "sign", task: "x", run: "r1-c2" },
    ]);
  });
});

describe("reworks along the graph", () => {
  it("an on_unmet edge counts its station's automatic reworks; a rework_to edge the history's reworks asked for, when it alone leads there", () => {
    const rec = record({ lint: st("passed", { auto_reworks: 2 }) });
    const h = (seq: number, station: string, reason: string): History => ({ run: "r1", seq, at: 0, by: { kind: "device", id: "me" }, op: "rework", station, detail: { reason } });
    const history = [h(1, "draft", "on_unmet of lint"), h(2, "draft", "on_unmet of lint"), h(3, "draft", "the reviewer wants more"), { ...h(4, "draft", ""), op: "enter" }];
    expect(Object.fromEntries(reworkCounts(DEF, rec, history))).toEqual({ "on_unmet:lint>draft": 2, "rework:sign>draft": 1 });
    expect(Object.fromEntries(reworkCounts(DEF, rec))).toEqual({ "on_unmet:lint>draft": 2 });
    // Two edges into one station: the history cannot say which a rework came by.
    const two: FlowDef = { ...DEF, stations: [...DEF.stations, { id: "more", exit: [], rework_to: ["draft"] }] };
    expect(reworkCounts(two, rec, history).has("rework:sign>draft")).toBe(false);
  });
});

describe("the processes a run started", () => {
  const exec = (seq: number, detail: unknown): History => ({ run: "r1", seq, at: seq, by: { kind: "flow", id: "exec" }, op: "exec", station: "lint", detail });

  it("are its history's exec lines: command, sandbox, what held, how it ended — never output", () => {
    const rows = execsOf([
      exec(1, { for: "gate semgrep", argv: ["semgrep", "--config", "p/rust rules"], cwd: "/w", profile: { kind: "read" }, network: false, code: 1, ms: 1200, enforced: { backend: "seatbelt", filesystem: true, network: true } }),
      { run: "r1", seq: 2, at: 2, by: { kind: "device", id: "me" }, op: "enter", station: "lint" },
      exec(3, { for: "flow.exec in commands/x.js", argv: ["git", "log"], cwd: "/w", profile: { kind: "workspace", writable: ["/w/out"] }, network: false, code: 0, ms: 5, enforced: { backend: "plain", filesystem: false, network: false } }),
      exec(4, { for: "gate build", argv: ["make"], cwd: "/w", profile: "read", network: false, error: "not started: make" }),
      exec(5, { for: "gate slow", argv: ["sleep", "9"], cwd: "/w", profile: { kind: "read" }, network: true, signal: 9, timed_out: true, enforced: { backend: "landlock", filesystem: true, network: false, unmet: ["no network cut"] } }),
    ]);
    expect(rows.map((r) => [r.seq, r.what, r.profile, r.network, r.code, r.error, r.timedOut, r.signal])).toEqual([
      [1, "gate semgrep", "read", false, 1, null, false, null],
      [3, "flow.exec in commands/x.js", "workspace", false, 0, null, false, null],
      [4, "gate build", "read", false, null, "not started: make", false, null],
      [5, "gate slow", "read", true, null, null, true, "9"],
    ]);
    expect(rows[1]!.writable).toEqual(["/w/out"]);
    expect(rows.map(execHeld)).toEqual(["ok", "none", null, "partial"]);
    expect(Object.keys(rows[0]!)).not.toContain("output");
  });

  it("quotes what a shell would split", () => {
    expect(argvText(["semgrep", "--config", "p/rust rules", "it's", ""])).toBe(`semgrep --config 'p/rust rules' 'it'\\''s' ''`);
  });
});

describe("usage by model", () => {
  it("adds up model by model, and says the models the most first", () => {
    const a = { input_tokens: 10, output_tokens: 5, turns: 1, by_model: { m1: { input_tokens: 10, output_tokens: 0 } } };
    const b = { input_tokens: 100, output_tokens: 0, turns: 1, by_model: { m1: { input_tokens: 1, output_tokens: 1 }, m2: { input_tokens: 99, output_tokens: 0 } } };
    const sum = addUsage(a, b);
    expect(sum.by_model).toEqual({
      m1: { input_tokens: 11, output_tokens: 1, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 },
      m2: { input_tokens: 99, output_tokens: 0, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 },
    });
    expect(byModel(sum)).toEqual([
      { model: "m2", tokens: 99 },
      { model: "m1", tokens: 12 },
    ]);
    expect(byModelLine(sum)).toBe("m2 99 · m1 12");
    expect(addUsage({ input_tokens: 1, output_tokens: 0, turns: 0 }).by_model).toBeUndefined();
    expect(byModelLine(null)).toBe("");
    const rec = record({ draft: st("passed", { tasks: [{ id: "d", status: "submitted", attempt: 1, usage: a }] }) }, { usage_other: b });
    expect(byModel(runUsage(rec)).map((m) => m.model)).toEqual(["m2", "m1"]);
  });
});
