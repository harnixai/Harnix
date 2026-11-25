/**
 * The "this turn" chart: a bar per call coloured by whose it is, the events drawn above, a call
 * clicked reported to be opened.
 */

import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render } from "@testing-library/react";
import type { CallSummary } from "@harnix/core";
import { Registry, RegistryProvider } from "@harnix/react";

import { TurnChart } from "../src/trajectory/TurnChart";
import { groupTurns, turnTimeline } from "../src/trajectory/model";
import { call } from "./host";

afterEach(cleanup);

const c = (index: number, over: Parameters<typeof call>[1] = {}) => call(index, over) as unknown as CallSummary;

describe("TurnChart", () => {
  it("draws a bar and a marker per event, and a click names the call", () => {
    const group = groupTurns([], [c(0), c(1, { turn_id: null, purpose: "compact" }), c(2, { session_id: "sub", parent_session_id: "s1" })])[0]!;
    const onPick = vi.fn();
    const { container } = render(
      <RegistryProvider registry={new Registry()}>
        <TurnChart ordinal={1} timeline={turnTimeline(group)!} selected={null} onPick={onPick} />
      </RegistryProvider>,
    );
    const kinds = [...container.querySelectorAll("[data-testid=turn-point]")].map((n) => n.getAttribute("data-kind"));
    expect(kinds).toEqual(["own", "side", "agent"]);
    expect(container.querySelectorAll("[data-testid=turn-marker][data-kind=compact]")).toHaveLength(1);
    fireEvent.click(container.querySelector("[data-testid=turn-point][data-call='2']")!);
    expect(onPick).toHaveBeenCalledWith(2);
  });
});
