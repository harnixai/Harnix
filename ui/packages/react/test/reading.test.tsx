/**
 * Reading a conversation: the todo list (checklist and dock), the one fact a tool row adds (exit code, hits,
 * lines, site), copying a code block, asking for an answer again, and a sub-agent's card.
 */

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BlockOf } from "@harnix/core/state";
import { ChatPanel, HarnixUiProvider, HostProvider, Registry, SUBAGENT_TAB, TabInfoProvider, TodoList, setLocale, toolArgs, type ChatPanelProps, type HostApi, type TabInfo } from "../src";
import { toolFact, toolSummary } from "../src/chat/format";
import { todoNow, todoProgress, todosOf } from "../src/chat/todos";
import { FakeClient, attached, flush } from "./fake-client";

let server: FakeClient;

function mount(props: Partial<ChatPanelProps> = {}, host?: HostApi) {
  const panel = <ChatPanel sessionId="S1" {...props} />;
  return render(<HarnixUiProvider client={server.asClient()}>{host ? <HostProvider host={host}>{panel}</HostProvider> : panel}</HarnixUiProvider>);
}

async function settle() {
  await act(async () => {
    await flush(10);
  });
}

const LIST = {
  todos: [
    { content: "Read the code", status: "completed", activeForm: "Reading the code" },
    { content: "Run the tests", status: "in_progress", activeForm: "Running the tests" },
    { content: "Write it up", status: "pending", activeForm: "Writing it up" },
  ],
};

beforeEach(() => {
  setLocale("en");
  server = new FakeClient();
  server.handlers["harnix.session.attach"] = (p) => attached(String(p.session_id));
});

afterEach(() => cleanup());

const tool = (name: string, input: unknown, result?: string, status: BlockOf<"tool">["status"] = "ok"): BlockOf<"tool"> => ({ key: 1, kind: "tool", id: "x", name, input, result, status });
const texts = { exit: (c: number) => `exit ${c}`, lines: (a: number, b: number) => `lines ${a}–${b}`, results: (n: number) => `${n} results` };

describe("TodoWrite", () => {
  it("reads the list: states, progress, what is being done", () => {
    const items = todosOf(LIST)!;
    expect(items.map((i) => i.state)).toEqual(["done", "active", "pending"]);
    expect(todoProgress(items)).toEqual({ done: 1, total: 3 });
    expect(todoNow(items)).toBe("Running the tests");
    expect(todosOf({ command: "ls" })).toBeNull();
    expect(toolArgs(LIST)).toBe("1/3 · Running the tests");
  });

  it("is a checklist with ☐ ◐ ☑ and each state said to a screen reader", () => {
    render(
      <HarnixUiProvider client={server.asClient()}>
        <TodoList items={todosOf(LIST)!} />
      </HarnixUiProvider>,
    );
    const rows = screen.getAllByRole("listitem");
    expect(rows.map((r) => r.textContent)).toEqual(["☑Read the code", "◐Running the tests", "☐Write it up"]);
    expect(within(rows[1]!).getByRole("img").getAttribute("aria-label")).toBe("In progress");
  });

  it("the dock over the composer shows the latest list, folds, and goes when everything is done and nothing runs", async () => {
    server.handlers["harnix.session.attach"] = () => attached("S1", { running_turn: "t1" });
    mount();
    await settle();
    expect(screen.queryByTestId("conv-todo-dock")).toBeNull();
    act(() => {
      server.event("S1", { kind: "user_message", text: "go" });
      server.event("S1", { kind: "tool_use", id: "w1", name: "TodoWrite", input: LIST });
      server.event("S1", { kind: "tool_result", id: "w1", content: "Todos have been modified successfully" });
    });
    const dock = screen.getByTestId("conv-todo-dock");
    expect(within(dock).getByText("1 / 3 done")).toBeTruthy();
    expect(within(dock).getAllByRole("listitem")).toHaveLength(3);
    fireEvent.click(within(dock).getByTestId("conv-todo-toggle"));
    expect(dock.dataset.state).toBe("folded");
    expect(within(dock).queryAllByRole("listitem")).toHaveLength(0);
    expect(dock.textContent).toContain("Running the tests");
    // A later call replaces the list; all done while the turn still runs keeps the dock, the turn's end removes it.
    act(() => {
      server.event("S1", { kind: "tool_use", id: "w2", name: "TodoWrite", input: { todos: LIST.todos.map((t) => ({ ...t, status: "completed" })) } });
      server.event("S1", { kind: "tool_result", id: "w2", content: "ok" });
    });
    expect(screen.getByTestId("conv-todo-dock").textContent).toContain("3 / 3 done");
    act(() => server.push("harnix.turn_settled", { session_id: "S1", turn_id: "t1" }));
    expect(screen.queryByTestId("conv-todo-dock")).toBeNull();
  });

  it("the call's own row shows the list as a checklist, not the JSON", async () => {
    mount();
    await settle();
    act(() => {
      server.event("S1", { kind: "user_message", text: "go" });
      server.event("S1", { kind: "tool_use", id: "w1", name: "TodoWrite", input: LIST });
      server.event("S1", { kind: "tool_result", id: "w1", content: "Todos have been modified successfully" });
    });
    const row = screen.getByTestId("conv-tool");
    expect(within(row).getByTestId("conv-tool-name").textContent).toBe("Todo");
    expect(row.textContent).toContain("1/3");
    expect(row.textContent).not.toContain("activeForm");
    fireEvent.click(row);
    expect(within(row).getAllByRole("listitem")).toHaveLength(3);
  });
});

describe("what a tool row adds", () => {
  it("a command's exit code, a search's hits, the lines a read covered, the site a fetch went to", () => {
    expect(toolFact(tool("Bash", { command: "ls" }, "a\nb"), texts)).toBe("exit 0");
    expect(toolFact(tool("Bash", { command: "false" }, "x\n[exit code: 2]", "error"), texts)).toBe("exit 2");
    expect(toolFact(tool("Bash", { command: "sleep" }, undefined, "running"), texts)).toBe("");
    expect(toolFact(tool("Grep", { pattern: "x" }, "a.rs\nb.rs\nc.rs"), texts)).toBe("3 results");
    expect(toolFact(tool("Glob", { pattern: "*.zz" }, "No files found"), texts)).toBe("0 results");
    expect(toolFact(tool("Read", { file_path: "a", offset: 10, limit: 20 }, "…"), texts)).toBe("lines 10–29");
    expect(toolFact(tool("Read", { file_path: "a" }, "1\n2"), texts)).toBe("");
    expect(toolFact(tool("WebFetch", { url: "https://www.example.com/a/b?c=1" }, "page"), texts)).toBe("example.com");
    expect(toolFact(tool("Edit", { file_path: "a" }, "ok"), texts)).toBe("");
  });

  it("a search with nothing found says 0, not 1", () => {
    const summary = toolSummary(tool("Grep", { pattern: "x" }, "No matches found"), {
      running: "r", interrupted: "i", done: "d", readLines: String, editLines: () => "", wroteLines: String, results: (n) => `${n} results`,
    });
    expect(summary).toBe("0 results");
  });

  it("is on the row, beside how long the call took", async () => {
    mount();
    await settle();
    act(() => {
      server.event("S1", { kind: "user_message", text: "go" });
      server.event("S1", { kind: "tool_use", id: "b1", name: "Bash", input: { command: "make" } });
      server.event("S1", { kind: "tool_result", id: "b1", content: "boom\n[exit code: 2]", is_error: true });
    });
    expect(within(screen.getByTestId("conv-tool")).getByTestId("conv-tool-toggle").textContent).toContain("exit 2");
  });
});

describe("code blocks in a reply", () => {
  it("copy the code of the block that was clicked", async () => {
    const written: string[] = [];
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: (t: string) => (written.push(t), Promise.resolve()) } });
    mount();
    await settle();
    act(() => {
      server.event("S1", { kind: "user_message", text: "show" });
      server.event("S1", { kind: "text_delta", text: "Here:\n\n```rust\nfn main() {}\n```\n\n```sh\nls\n```" });
      server.event("S1", { kind: "turn_complete" });
    });
    const buttons = screen.getAllByRole("button", { name: "Copy code" });
    expect(buttons).toHaveLength(2);
    // The button is in the page; the message's text is only its own.
    expect(screen.getAllByTestId("conv-message").find((m) => m.dataset.role === "assistant")!.textContent).not.toContain("Copy");
    await act(async () => {
      fireEvent.click(buttons[1]!);
      await flush();
    });
    expect(written).toEqual(["ls"]);
    expect(buttons[1]!.hasAttribute("data-done")).toBe(true);
  });
});

describe("asking for the answer again", () => {
  function history() {
    const log = [
      { seq: 0, role: "user", origin: "user", turn_id: "t0", content: [{ type: "text", text: "first" }] },
      { seq: 1, role: "assistant", origin: "assistant", turn_id: "t0", content: [{ type: "text", text: "one" }] },
      { seq: 2, role: "user", origin: "user", turn_id: "t1", content: [{ type: "text", text: "second" }] },
      { seq: 3, role: "assistant", origin: "assistant", turn_id: "t1", content: [{ type: "text", text: "two" }] },
    ];
    server.handlers["harnix.session.attach"] = (p) => attached(String(p.session_id), { history_total: log.length });
    server.handlers["engine.session.history"] = () => ({ total: log.length, messages: log });
  }

  it("is only on the last answer; it rewinds the conversation to before the last turn and sends its message again", async () => {
    history();
    mount({ space: "sessions" });
    await settle();
    const buttons = screen.getAllByTestId("conv-retry");
    expect(buttons).toHaveLength(1);
    expect((buttons[0] as HTMLButtonElement).disabled).toBe(false);
    await act(async () => {
      fireEvent.click(buttons[0]!);
      await flush();
    });
    const rewind = server.called("harnix.session.rewind")[0]!;
    expect(rewind.params).toMatchObject({ session_id: "S1", space: "sessions", to: { before_turn: "t1" }, scope: "conversation" });
    expect(server.called("harnix.session.send")[0]!.params).toMatchObject({ session_id: "S1", message: "second" });
  });

  it("a refused rewind is said and nothing is sent", async () => {
    history();
    server.handlers["harnix.session.rewind"] = () => {
      throw new Error("busy");
    };
    mount();
    await settle();
    await act(async () => {
      fireEvent.click(screen.getByTestId("conv-retry"));
      await flush();
    });
    expect(screen.getByTestId("conv-regenerate-error")).toBeTruthy();
    expect(server.called("harnix.session.send")).toHaveLength(0);
  });

  it("is not there while a turn runs, or where the application sends for itself", async () => {
    history();
    mount({ send: async () => true });
    await settle();
    expect(screen.queryByTestId("conv-retry")).toBeNull();
    cleanup();
    server.handlers["harnix.session.attach"] = (p) => attached(String(p.session_id), { history_total: 4, running_turn: "t2" });
    mount();
    await settle();
    expect(screen.queryByTestId("conv-retry")).toBeNull();
  });
});

describe("a sub-agent's card", () => {
  function host(open: ReturnType<typeof vi.fn>, tasks: unknown[]): HostApi {
    return {
      sidebar: { openResource: open },
      spaces: { current: () => "sessions" },
      subscribe: (_topic: string, _params: unknown, fn: (v: unknown) => void) => {
        fn({ tasks });
        return () => undefined;
      },
      call: vi.fn(async () => ({ stopped: true })),
      shell: { notice: vi.fn() },
    } as unknown as HostApi;
  }
  const progress = (event: Record<string, unknown>) => server.event("S1", { kind: "subagent_progress", agent_session_id: "A1", agent_label: "Explore", event });

  it("opens its own session in the right column, and shows what it used", async () => {
    const open = vi.fn();
    mount({ instance: "main" }, host(open, [{ task_id: "K1", kind: "agent", status: "running", detail: { agent_session_id: "A1", tool_use_id: "K1" }, usage: { input_tokens: 1500, output_tokens: 500 } }]));
    await settle();
    act(() => {
      server.event("S1", { kind: "user_message", text: "go" });
      progress({ kind: "text_delta", text: "looking" });
    });
    const card = screen.getByTestId("conv-agent");
    expect(within(card).getByTestId("conv-agent-usage").textContent).toBe("2k tokens");
    fireEvent.click(within(card).getByTestId("conv-agent-open"));
    expect(open).toHaveBeenCalledTimes(1);
    expect(open.mock.calls[0]![0]).toBe("harnix-resource://subagent/main/S1/A1");
    expect(open.mock.calls[0]![1]).toEqual({ kind: "subagent" });
  });

  it("stops a running sub-agent with a second press", async () => {
    const h = host(vi.fn(), [{ task_id: "K1", kind: "agent", status: "running", detail: { agent_session_id: "A1", tool_use_id: "K1" } }]);
    mount({ instance: "main", space: "sessions" }, h);
    await settle();
    act(() => {
      server.event("S1", { kind: "user_message", text: "go" });
      progress({ kind: "text_delta", text: "looking" });
    });
    const stop = screen.getByTestId("conv-agent-stop");
    fireEvent.click(stop);
    expect(h.call).not.toHaveBeenCalled();
    await act(async () => {
      fireEvent.click(stop);
      await flush();
    });
    expect(h.call).toHaveBeenCalledWith("observability.tasks.stop", { instance: "main", session_id: "S1", space: "sessions", task_id: "K1" });
  });

  it("with no column to open it in, the card unfolds its lines", async () => {
    mount();
    await settle();
    act(() => {
      server.event("S1", { kind: "user_message", text: "go" });
      progress({ kind: "text_delta", text: "looking" });
    });
    const open = screen.getByTestId("conv-agent-open");
    fireEvent.click(open);
    expect(open.getAttribute("aria-expanded")).toBe("true");
  });
});

describe("a sub-agent's tab", () => {
  it("is a tab type the registry takes, claiming its address", () => {
    const registry = new Registry();
    expect(registry.register("sidebar.tab", SUBAGENT_TAB, "test")).toBe(true);
    expect(SUBAGENT_TAB.title("harnix-resource://subagent/main/S1/A9")).toBe("Sub-agent");
  });

  it("draws the sub-agent's own session read-only, with what it used", async () => {
    server.handlers["harnix.session.attach"] = (p) => attached(String(p.session_id));
    const h = {
      spaces: { current: () => "sessions" },
      subscribe: (_t: string, _p: unknown, fn: (v: unknown) => void) => {
        fn({ tasks: [{ task_id: "K1", kind: "agent", status: "done", detail: { agent_session_id: "A1", tool_use_id: "K1" }, usage: { input_tokens: 900, output_tokens: 100 } }] });
        return () => undefined;
      },
    } as unknown as HostApi;
    const info = { tab: { id: "t", kind: "subagent", address: "harnix-resource://subagent/main/S1/A1", session: { instance: "main", sessionId: "S1" }, visible: true, navigation: { params: {}, revision: 1 }, signal: new AbortController().signal, actions: {} } } as unknown as TabInfo;
    render(
      <HarnixUiProvider client={server.asClient()}>
        <HostProvider host={h}>
          <TabInfoProvider value={info}>{SUBAGENT_TAB.render()}</TabInfoProvider>
        </HostProvider>
      </HarnixUiProvider>,
    );
    await settle();
    expect(server.called("harnix.session.attach")[0]!.params).toMatchObject({ session_id: "A1" });
    const tab = screen.getByTestId("subagent-tab");
    expect(tab.textContent).toContain("1k tokens");
    expect(screen.getByTestId("subagent-status").textContent).toBe("Finished");
    expect(screen.getByTestId("conv-readonly")).toBeTruthy();
    expect(screen.queryByTestId("conv-agent-stop")).toBeNull();
  });

  it("reads a sub-agent that has ended from its history, when attach is refused", async () => {
    server.handlers["harnix.session.attach"] = () => {
      throw { code: -32014, message: "sidechain session already ran to completion" };
    };
    server.handlers["engine.session.history"] = (p) => ({
      total: 2,
      messages: [
        { seq: 0, role: "user", content: [{ type: "text", text: "find the bug" }], origin: "user" },
        { seq: 1, role: "assistant", content: [{ type: "text", text: "it is in parse()" }] },
      ].slice(Number(p.offset ?? 0), Number(p.offset ?? 0) + Number(p.limit ?? 2)),
    });
    const h = { spaces: { current: () => "sessions" }, subscribe: () => () => undefined } as unknown as HostApi;
    const info = { tab: { id: "t", kind: "subagent", address: "harnix-resource://subagent/main/S1/A1", session: { instance: "main", sessionId: "S1" }, visible: true, navigation: { params: {}, revision: 1 }, signal: new AbortController().signal, actions: {} } } as unknown as TabInfo;
    render(
      <HarnixUiProvider client={server.asClient()}>
        <HostProvider host={h}>
          <TabInfoProvider value={info}>{SUBAGENT_TAB.render()}</TabInfoProvider>
        </HostProvider>
      </HarnixUiProvider>,
    );
    await settle();
    expect(server.called("engine.session.history").some((c) => c.params.session_id === "A1")).toBe(true);
    const tab = screen.getByTestId("subagent-tab");
    expect(tab.textContent).toContain("it is in parse()");
    expect(tab.textContent).not.toContain("Could not open");
    expect(screen.getByTestId("subagent-status").textContent).toBe("Finished");
    expect(screen.getByTestId("conv-readonly")).toBeTruthy();
  });
});
