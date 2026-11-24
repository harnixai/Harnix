/** The @harnix/devtools package is the `devtools` extension's interface: one space, its three panes, each read through the host. */

import { afterEach, describe, expect, it } from "vitest";
import { act, cleanup, fireEvent, render } from "@testing-library/react";
import type { HarnixClient } from "@harnix/core";
import { HarnixUiProvider, Registry, en, type HostApi, type SpaceContribution } from "@harnix/react";

import { extension, register } from "../src/index.tsx";

afterEach(cleanup);

const client = { status: "closed", detail: undefined, onStatus: () => () => undefined, call: async () => ({}) } as unknown as HarnixClient;

function fakeHost(answers: Record<string, unknown>) {
  const calls: [string, unknown][] = [];
  const topics: string[] = [];
  const host = {
    call: async (method: string, params: unknown) => {
      calls.push([method, params]);
      if (!(method in answers)) throw new Error(`no ${method}`);
      return answers[method];
    },
    subscribe: (topic: string) => {
      topics.push(topic);
      return () => undefined;
    },
    defaults: { instance: "main", space: null },
    session: { current: () => null, context: () => null },
    shell: { notice: () => undefined },
    dialogs: { confirm: async () => true },
  } as unknown as HostApi;
  return { host, calls, topics };
}

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

describe("@harnix/devtools", () => {
  it("registers one space at the bottom, owned by the extension, with no conversation", () => {
    const r = new Registry();
    const { host } = fakeHost({});
    r.activate(extension, () => register(r, host));
    expect(extension).toBe("devtools");
    const spaces = r.at("space") as (SpaceContribution & { owner: string })[];
    expect(spaces.map((s) => s.id)).toEqual(["devtools"]);
    const space = spaces[0]!;
    expect(space.conversation?.newSession).toBe(false);
    expect([space.owner, space.place, space.center?.mode]).toEqual(["devtools", "bottom", "hidden"]);
  });

  it("lists every space's sessions, and the chosen one's frames, functions and records come through the host", async () => {
    const r = new Registry();
    const frames = {
      frames: [{ n: 1, at_ms: 0, method: "harnix.event", seq: 3, turn_id: "T1", kind: "text_delta", frame: { method: "harnix.event" } }],
      next: 1,
      skipped: 0,
      more: false,
      turns: ["T1"],
      watch: { instance: "main", session_id: "S1", since_ms: 0, frames: 1, last: 1, lagged: 0, ended: false },
    };
    const { host, calls, topics } = fakeHost({
      "harnix.sessions.list": { sessions: [{ instance: "main", session_id: "S1", space: "sessions", name: "first", running: false, queued: 0 }] },
      "devtools.frames": frames,
      "devtools.functions": { functions: [{ name: "xflow.check", plugin: "xflow", plugin_version: "1.0.0", writes: [] }] },
      "devtools.session": { scripts: { calls: 2 }, tasks: [] },
      "devtools.call": { answer: { ok: true, value: 1 }, ms: 3, sent: {} },
      "devtools.turns": { records: [{ n: 1, at_ms: 0, record: { record: "task", instance: "main", session_id: "S1", task_id: "K", space: "sessions", kind: "agent", status: "completed", usage: null, ended_ms: 0 } }], next: 1, dropped: 0 },
    });
    r.activate(extension, () => register(r, host));
    const space = (r.at("space") as SpaceContribution[])[0]!;
    const page = render(
      <HarnixUiProvider client={client} strings={en}>
        {space.sidebar!.render!()}
        {space.center!.overview!()}
      </HarnixUiProvider>,
    );
    await settle();
    expect(calls[0]).toEqual(["harnix.sessions.list", { space: "devtools" }]);
    expect(page.getByTestId("devtools-frames-none")).toBeTruthy();

    // Choosing a session watches it.
    fireEvent.click(page.getByTestId("devtools-session"));
    await settle();
    expect(calls.find(([m]) => m === "devtools.frames")?.[1]).toEqual({ instance: "main", session_id: "S1" });
    expect(page.getAllByTestId("devtools-frame")).toHaveLength(1);

    // The plugins' pane: the functions the session can use, one called once, what the engine says of the session.
    fireEvent.click(page.getAllByTestId("devtools-pane").find((b) => b.dataset.pane === "plugins")!);
    await settle();
    expect(calls.find(([m]) => m === "devtools.functions")?.[1]).toEqual({ instance: "main", session_id: "S1" });
    expect(page.getAllByTestId("devtools-function")).toHaveLength(1);
    fireEvent.change(page.getByTestId("devtools-call-input"), { target: { value: '{"change": "c1"}' } });
    fireEvent.click(page.getByTestId("devtools-call-run"));
    await settle();
    expect(calls.find(([m]) => m === "devtools.call")?.[1]).toEqual({ function: "xflow.check", input: { change: "c1" }, writes: false, instance: "main", session_id: "S1" });
    expect(page.getByTestId("devtools-call-answer").dataset.ok).toBe("true");
    expect(page.getAllByTestId("devtools-session-part").map((p) => p.dataset.part ?? p.dataset.id)).toEqual(["scripts", "health", "usage", "tasks"]);

    // The records' pane: what was kept, then the topic.
    fireEvent.click(page.getAllByTestId("devtools-pane").find((b) => b.dataset.pane === "turns")!);
    await settle();
    expect(topics).toContain("devtools.turns");
    expect(page.getAllByTestId("devtools-record")).toHaveLength(1);
  });
});
