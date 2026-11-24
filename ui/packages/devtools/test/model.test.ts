/** The panes' plain functions: the lists kept as reads come in, a frame's line, a record's figures, a typed input. */

import { describe, expect, it } from "vitest";
import type { SessionRecord } from "@harnix/core";

import { appendRead, frameSummary, parseInput, recordRow, shortId, tokens, writes, type FrameEntry } from "../src/model.ts";

describe("the devtools model", () => {
  it("keeps each item once, in order, the oldest dropped past the bound", () => {
    const items = (...ns: number[]) => ns.map((n) => ({ n }));
    expect(appendRead(items(1, 2), items(2, 3, 4), 10)).toEqual(items(1, 2, 3, 4));
    expect(appendRead(items(1, 2, 3), items(4, 5), 3)).toEqual(items(3, 4, 5));
    expect(appendRead([], items(7), 3)).toEqual(items(7));
    // Nothing older than what is kept comes in again.
    expect(appendRead(items(5), items(1, 2), 3)).toEqual(items(5));
  });

  it("says a frame in a line", () => {
    const frame: FrameEntry = { n: 1, at_ms: 0, method: "harnix.event", seq: 7, kind: "text_delta", turn_id: "t" };
    expect(frameSummary(frame)).toBe("event · text_delta · #7");
    expect(frameSummary({ n: 2, at_ms: 0, method: "harnix.turn_settled" })).toBe("turn_settled");
    expect(frameSummary({ n: 3, at_ms: 0, method: "devtools.lagged", last_seq: 9 })).toBe("devtools.lagged · after #9");
    expect(shortId("0123456789abcdef")).toBe("01234567…");
    expect(shortId(undefined)).toBe("—");
  });

  it("reads a turn's and a task's figures", () => {
    const usage = { input_tokens: 10, cache_read_input_tokens: 5, cache_creation_input_tokens: 1, output_tokens: 4 };
    expect(tokens(usage)).toBe(20);
    expect(tokens(null)).toBe(0);
    const turn = { record: "turn", instance: "main", session_id: "S", turn_id: "T", space: "sessions", started_ms: 100, ended_ms: 350, stop_reason: "end_turn", api_calls: 2, tool_calls: 1, usage, steps: [], tools: [], compactions: [], provider_switches: [] } as unknown as SessionRecord;
    expect(recordRow(turn)).toEqual({ kind: "turn", session: "S", id: "T", ended: "end_turn", calls: 2, tools: 1, tokens: 20, ms: 250, partial: false });
    const failed = { ...turn, error: { kind: "rate_limited" }, partial: true } as unknown as SessionRecord;
    expect(recordRow(failed)).toMatchObject({ ended: "error", error: "rate_limited", partial: true });
    const task = { record: "task", instance: "main", session_id: "S", task_id: "K", space: "sessions", kind: "agent", status: "completed", usage: null, ms: 9, ended_ms: 1 } as unknown as SessionRecord;
    expect(recordRow(task)).toEqual({ kind: "task", session: "S", id: "K", ended: "completed", tokens: 0, ms: 9, partial: false });
  });

  it("reads what was typed as an input", () => {
    expect(parseInput("")).toEqual({ ok: true, value: null });
    expect(parseInput(' {"change": "c1"} ')).toEqual({ ok: true, value: { change: "c1" } });
    expect(parseInput("{nope").ok).toBe(false);
    expect(writes({ name: "a.b", writes: ["reports/**"] })).toBe(true);
    expect(writes({ name: "a.b", writes: [] })).toBe(false);
    expect(writes({ name: "a.b" })).toBe(false);
  });
});
