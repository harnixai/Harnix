/** The panes' plain functions: the lists kept as reads come in, a frame's line, a record's figures, a typed input. */

import { describe, expect, it } from "vitest";
import type { SessionRecord } from "@harnix/core";

import { appendRead, frameSummary, messageLine, parseInput, recordRow, rerunEdits, rerunTarget, shortId, stepLine, tokens, usageRows, writes, type FrameEntry } from "../src/model.ts";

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

  it("takes a recorded call handed over, and nothing else", () => {
    expect(rerunTarget({ rerun: { instance: "main", session_id: "S", index: 2, generation: 9 } })).toEqual({ instance: "main", sessionId: "S", index: 2, generation: 9 });
    expect(rerunTarget({ rerun: { instance: "main", session_id: "S", index: 0 } })).toEqual({ instance: "main", sessionId: "S", index: 0 });
    for (const bad of [null, "x", {}, { rerun: { instance: "main", session_id: "S" } }, { rerun: { instance: "main", session_id: "", index: 0 } }, { rerun: { instance: "main", session_id: "S", index: -1 } }, { rerun: { instance: "main", session_id: "S", index: 1.5 } }]) {
      expect(rerunTarget(bad)).toBeNull();
    }
  });

  it("sends only what was changed: blocks by their recorded place, messages once and in order", () => {
    const recorded = [{ text: "scene" }, { text: "memory" }, { text: "tools" }];
    expect(rerunEdits(recorded, [], [])).toBeNull();
    // Typed back to what was recorded is no change.
    expect(rerunEdits(recorded, ["scene", undefined, "tools"], [])).toBeNull();
    expect(rerunEdits(recorded, [undefined, null, "fewer tools"], [3, 1, 3])).toEqual({
      system: [
        { index: 1, text: null },
        { index: 2, text: "fewer tools" },
      ],
      drop_messages: [1, 3],
    });
    expect(rerunEdits(recorded, [], [0])).toEqual({ drop_messages: [0] });
    expect(rerunEdits([{ text: "" }], [""], [])).toBeNull();
  });

  it("says the difference: tool steps, usage side by side, a message in a line", () => {
    expect(stepLine({ status: "same", recorded: "Read", live: "Read" })).toBe("Read");
    expect(
      stepLine({ status: "args_differ", recorded: "Write", live: "Write", args: [{ key: "content", same: false }, { key: "path", same: true }] }),
    ).toBe("Write → Write (content)");
    expect(stepLine({ status: "name_differs", recorded: "Bash", live: null })).toBe("Bash → —");
    expect(usageRows({ input_tokens: 10, output_tokens: 5, service_tier: "x" }, { input_tokens: 8, cache_read_input_tokens: 2 })).toEqual([
      { key: "input_tokens", recorded: 10, live: 8 },
      { key: "output_tokens", recorded: 5 },
      { key: "cache_read_input_tokens", live: 2 },
    ]);
    expect(usageRows(null, null)).toEqual([]);
    expect(messageLine("hi")).toBe("hi");
    expect(messageLine([{ type: "text", text: "look" }, { type: "tool_use", name: "Read" }, { type: "tool_result" }])).toBe("look [Read] [tool_result]");
    expect(messageLine(7)).toBe("");
  });
});
