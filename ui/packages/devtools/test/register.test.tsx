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

  it("takes a recorded call handed over, edits its blocks and messages, sends it again and shows how the answer differs", async () => {
    const r = new Registry();
    const detail = {
      index: 4,
      input: {
        system: [
          { source: "scene.main", text: "You are a helper." },
          { source: "memory.session", text: "Remember the cat." },
        ],
        tools: [],
        messages: [
          { role: "user", content: "hello" },
          { role: "assistant", content: [{ type: "text", text: "hi" }] },
          { role: "user", content: "and now?" },
        ],
        model: "m-1",
        provider: "anthropic",
      },
      output: { text: "old", tool_uses: [] },
    };
    const diff = {
      same: false,
      text: { same: false, recorded: "old", live: "new" },
      tool_uses: { same: false, steps: [{ status: "name_differs", recorded: "Bash", live: null }] },
      stop_reason: { same: false, recorded: "tool_use", live: "end_turn" },
      usage: { recorded: { input_tokens: 10 }, live: { input_tokens: 7 } },
    };
    const { host, calls } = fakeHost({
      "harnix.sessions.list": { sessions: [] },
      "observability.trace": { recording: true, calls: [{ index: 3, turn: 0, model: "m-1", purpose: null }, { index: 4, turn: 1, model: "m-1", purpose: null }], run: { created_at: "", generation: 5 } },
      "observability.trace.call": detail,
      "devtools.rerun": {
        answer: { session_id: "S1", index: 4, generation: 7, provider: "anthropic", model: "m-1", response: { status: "ok", text: "new", tool_uses: [], stop_reason: "end_turn", usage: { input_tokens: 7 } }, diff },
        ms: 12,
      },
    });
    r.activate(extension, () => register(r, host));
    const space = (r.at("space") as SpaceContribution[])[0]!;
    const page = render(
      <HarnixUiProvider client={client} strings={en}>
        {space.center!.overview!()}
      </HarnixUiProvider>,
    );
    // Not a call: nothing happens.
    act(() => space.accept!({ other: true }));
    expect(page.getByTestId("devtools").dataset.pane).toBe("frames");
    act(() => space.accept!({ rerun: { instance: "main", session_id: "S1", index: 4, generation: 7 } }));
    await settle();
    expect(page.getByTestId("devtools").dataset.pane).toBe("rerun");
    expect(calls.find(([m]) => m === "observability.trace.call")?.[1]).toEqual({ instance: "main", session_id: "S1", index: 4 });
    expect((page.getByTestId("devtools-rerun-call") as HTMLSelectElement).value).toBe("4");

    // The first block rewritten, the second taken out, the first message dropped.
    const blocks = page.getAllByTestId("devtools-rerun-block");
    fireEvent.click(page.getAllByTestId("devtools-rerun-block-toggle")[0]!);
    fireEvent.change(page.getByTestId("devtools-rerun-text"), { target: { value: "You are terse." } });
    fireEvent.click(page.getAllByTestId("devtools-rerun-block-toggle")[1]!);
    fireEvent.click(page.getAllByTestId("devtools-rerun-delete")[1]!);
    expect(blocks[1]!.dataset.state).toBe("error");
    fireEvent.click(page.getAllByTestId("devtools-rerun-drop")[0]!);
    fireEvent.change(page.getByTestId("devtools-rerun-model"), { target: { value: " m-2 " } });
    fireEvent.click(page.getByTestId("devtools-rerun-send"));
    await settle();
    expect(calls.find(([m]) => m === "devtools.rerun")?.[1]).toEqual({
      instance: "main",
      session_id: "S1",
      index: 4,
      generation: 7,
      edits: { system: [{ index: 0, text: "You are terse." }, { index: 1, text: null }], drop_messages: [0] },
      model: "m-2",
    });
    const answer = page.getByTestId("devtools-rerun-answer");
    expect([answer.dataset.same, answer.dataset.status]).toEqual(["false", "ok"]);
    expect(page.getAllByTestId("devtools-rerun-part").map((p) => [p.dataset.id, p.dataset.state])).toEqual([
      ["text", "error"],
      ["tool_uses", "error"],
      ["stop_reason", "error"],
      ["usage", "ok"],
    ]);
    expect(answer.textContent).toContain("new");

    // Another call of the list: picked, read, and its own edits start afresh.
    fireEvent.change(page.getByTestId("devtools-rerun-call"), { target: { value: "3" } });
    await settle();
    expect(calls.filter(([m]) => m === "observability.trace.call").at(-1)?.[1]).toEqual({ instance: "main", session_id: "S1", index: 3 });
    expect(page.queryByTestId("devtools-rerun-answer")).toBeNull();
  });
});
