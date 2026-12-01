/** The link's decisions beside a tool call: read off the frames the hub kept and those that come, grouped by call, each drawn with who, how it came out and how long. */

import { afterEach, describe, expect, it } from "vitest";
import { act, cleanup, render, screen } from "@testing-library/react";
import { Registry } from "@harnix/react";

import { Decisions, decisionOf, groupDecisions, useHostDecisions } from "../src/trajectory/decisions";
import type { Observed } from "../src/shared";
import { scripted } from "./host";

afterEach(cleanup);
const tick = () => new Promise((r) => setTimeout(r, 0));
const session = { instance: "main", sessionId: "s1" };

const frame = (over: object) => ({ kind: "host_decision", decision: { kind: "hook", by: "guard", outcome: "block", tool_use_id: "u1", ms: 12, reason: "not here", ...over } });

describe("a decision frame", () => {
  it("is read when it is about a tool call, and not otherwise", () => {
    expect(decisionOf(frame({}))).toEqual({ kind: "hook", by: "guard", outcome: "block", tool_use_id: "u1", ms: 12, reason: "not here" });
    expect(decisionOf(frame({ tool_use_id: undefined }))).toBeNull();
    expect(decisionOf({ kind: "text_delta" })).toBeNull();
    expect(decisionOf(null)).toBeNull();
  });
  it("is grouped by call, a frame heard twice once", () => {
    const grouped = groupDecisions([frame({}), frame({}), frame({ kind: "permit", by: "flow", outcome: "allow", reason: undefined }), frame({ tool_use_id: "u2" })]);
    expect([...grouped.keys()]).toEqual(["u1", "u2"]);
    expect(grouped.get("u1")!.map((d) => d.kind)).toEqual(["hook", "permit"]);
  });
});

function Probe({ observed }: { observed: Observed }) {
  const decisions = useHostDecisions(observed, session);
  return <Decisions list={decisions.get("u1") ?? []} />;
}

describe("the decisions of a session", () => {
  it("are those the hub kept and those that come while the page is open, drawn beside the call", async () => {
    const s = scripted((method) => (method === "harnix.session.attach" ? { replay: [{ seq: 1, turn_id: "t", event: frame({ kind: "permit", by: "flow", outcome: "allow", reason: undefined }) }] } : {}));
    render(<Probe observed={{ host: s.host, registry: new Registry() }} />);
    await act(tick);
    expect(screen.getAllByTestId("call-decisions")).toHaveLength(1);
    act(() => s.event("s1", frame({})));
    const rows = document.querySelectorAll(".decision");
    expect([...rows].map((r) => [r.getAttribute("data-kind"), r.getAttribute("data-outcome")])).toEqual([
      ["permit", "allow"],
      ["hook", "block"],
    ]);
    expect(rows[1]!.textContent).toContain("12 ms");
    expect(rows[1]!.textContent).toContain("not here");
    // Not the open session: let go of it again.
    expect(s.calls.map((c) => c.method)).toContain("harnix.session.detach");
  });

  it("are read back from the session's log once the hub's buffer has let them go, or after a restart", async () => {
    const filed = { ns: "harnix.decisions", event: "turn", payload: { turn_id: "t1", decisions: [frame({}).decision, { ...frame({}).decision, tool_use_id: "u2" }] } };
    const s = scripted((method, params) => {
      if (method === "engine.session.entries") return (params as { namespaces?: string[] }).namespaces?.includes("harnix.decisions") ? { entries: [filed, { ns: "other", event: "turn", payload: {} }] } : { entries: [] };
      return method === "harnix.session.attach" ? { replay: [] } : {};
    });
    render(<Probe observed={{ host: s.host, registry: new Registry() }} />);
    await act(tick);
    const kinds = () => [...document.querySelectorAll(".decision")].map((r) => r.getAttribute("data-kind"));
    expect(kinds()).toEqual(["hook"]);
    expect(document.querySelector(".decision")!.textContent).toContain("not here");
    // The same decision heard again as a frame is one decision.
    act(() => s.event("s1", frame({})));
    expect(kinds()).toEqual(["hook"]);
  });
});
