/**
 * ChatPanel 的组件测试：真组件、假服务端。只用 data-testid / data-id / data-state 定位。
 * 覆盖配置面：抬头、快捷回复（与打字同一条发送路径）、停止键、工具行（转录：摘要、⏸、diff、收起所有 diff）、
 * 编号 chip、"/" 与 "@" 菜单、只读、头像分组。
 */

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ChatPanel, HarnixUiProvider, type ChatPanelProps } from "../src";
import { FakeClient, attached, flush } from "./fake-client";

let server: FakeClient;

function mount(props: Partial<ChatPanelProps> = {}) {
  return render(
    <HarnixUiProvider client={server.asClient()}>
      <ChatPanel sessionId="S1" {...props} />
    </HarnixUiProvider>,
  );
}

async function settle() {
  await act(async () => {
    await flush();
  });
}

const input = () => screen.getByTestId("conv-input") as HTMLTextAreaElement;

function type(value: string) {
  const node = input();
  fireEvent.change(node, { target: { value, selectionStart: value.length } });
}

beforeEach(() => {
  server = new FakeClient();
  server.handlers["harnix.session.attach"] = (p) => attached(String(p.session_id));
});

afterEach(() => cleanup());

describe("抬头与框架", () => {
  it("一个抬头：← 面包屑、角色、范围、状态、模型、已选与清除、固定区；没有会话时只画框架", async () => {
    const back = vi.fn();
    const clear = vi.fn();
    const view = render(
      <HarnixUiProvider client={server.asClient()}>
        <ChatPanel
          sessionId={null}
          assistant={{ name: "architect", avatar: "构" }}
          header={{ crumb: "特性 › SR-002", onBack: back, scope: "条目上下文", status: { text: "运行中", tone: "run" }, model: "ds-flash", data: { anchor: "SR-002" } }}
          selection={{ items: ["SR-009", "SR-010"], onClear: clear }}
          pinned={<div data-testid="decision" />}
          unavailable={<div data-testid="opening">正在打开</div>}
        />
      </HarnixUiProvider>,
    );
    await settle();
    expect(screen.getAllByTestId("conv-header")).toHaveLength(1);
    const header = screen.getByTestId("conv-header");
    expect(header.dataset.anchor).toBe("SR-002");
    expect(within(header).getByTestId("conv-crumb").textContent).toBe("特性 › SR-002");
    expect(within(header).getByTestId("conv-role").textContent).toContain("architect");
    expect(within(header).getByTestId("conv-status-tag").dataset.state).toBe("run");
    expect(within(header).getByTestId("conv-model-name").textContent).toBe("ds-flash");
    fireEvent.click(within(header).getByTestId("conv-back"));
    expect(back).toHaveBeenCalled();
    expect(screen.getAllByTestId("conv-selection-item").map((n) => n.dataset.id)).toEqual(["SR-009", "SR-010"]);
    fireEvent.click(screen.getByTestId("conv-selection-clear"));
    expect(clear).toHaveBeenCalled();
    expect(screen.getByTestId("decision")).toBeTruthy();
    expect(screen.getByTestId("opening")).toBeTruthy();
    expect(screen.getByTestId("conv").dataset.state).toBe("unavailable");
    expect(input().disabled).toBe(true);
    view.unmount();
  });

  it("语音键：后端没有，缺省不画；features.voice 打开才画（不可用的键）", async () => {
    mount();
    await settle();
    expect(screen.queryByTestId("conv-voice")).toBeNull();
    cleanup();
    mount({ features: { voice: true } });
    await settle();
    expect((screen.getByTestId("conv-voice") as HTMLButtonElement).disabled).toBe(true);
  });

  it("空状态按上下文给；只读时输入框换成说明", async () => {
    mount({ emptyState: <p data-testid="custom-empty">这一条的对话会长期保留</p>, readOnly: "这个工位已归档" });
    await settle();
    expect(screen.getByTestId("conv-empty").textContent).toContain("长期保留");
    expect(screen.getByTestId("conv-readonly").textContent).toContain("已归档");
    expect(screen.queryByTestId("conv-input")).toBeNull();
  });
});

describe("发送", () => {
  it("快捷回复（最多 4 个）与打字走同一条发送路径", async () => {
    const sent: string[] = [];
    mount({
      quickReplies: [
        { label: "条款可测吗？", text: "检查一下条款是否都可测" },
        { label: "b" },
        { label: "c" },
        { label: "d" },
        { label: "e" },
      ],
      send: async (text) => {
        sent.push(text);
        return true;
      },
    });
    await settle();
    expect(screen.getAllByTestId("conv-quick-reply")).toHaveLength(4);
    fireEvent.click(screen.getAllByTestId("conv-quick-reply")[0]!);
    await settle();
    type("打字的话");
    fireEvent.keyDown(input(), { key: "Enter" });
    await settle();
    expect(sent).toEqual(["检查一下条款是否都可测", "打字的话"]);
    expect(server.called("harnix.session.send")).toHaveLength(0);
  });

  it("没有给 send：快捷回复经 harnix.session.send 发出（on_busy: queue）", async () => {
    server.handlers["harnix.session.send"] = () => ({ turn_id: "t1" });
    mount({ quickReplies: [{ label: "还缺哪些边界条款？" }] });
    await settle();
    fireEvent.click(screen.getByTestId("conv-quick-reply"));
    await settle();
    expect(server.called("harnix.session.send")[0]!.params).toMatchObject({ message: "还缺哪些边界条款？", on_busy: "queue" });
  });

  it("运行中、没有输入：发送键是停止；有输入时是发送（插话进队列）；Esc 先提示，再按一次才中断", async () => {
    server.handlers["harnix.session.attach"] = () => attached("S1", { running_turn: "t1" });
    const interrupt = vi.fn();
    mount({ interrupt });
    await settle();
    expect(screen.queryByTestId("conv-send")).toBeNull();
    fireEvent.click(screen.getByTestId("conv-interrupt"));
    expect(interrupt).toHaveBeenCalledTimes(1);
    type("插一句");
    expect(screen.queryByTestId("conv-interrupt")).toBeNull();
    expect((screen.getByTestId("conv-send") as HTMLButtonElement).disabled).toBe(false);
    // The first Escape only says what the next one does: one Escape too many does not stop the turn.
    fireEvent.keyDown(input(), { key: "Escape" });
    expect(interrupt).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId("conv-esc-hint").getAttribute("role")).toBe("status");
    fireEvent.keyDown(input(), { key: "Escape" });
    expect(interrupt).toHaveBeenCalledTimes(2);
    expect(screen.queryByTestId("conv-esc-hint")).toBeNull();
  });

  it("草稿按 draftKey 各自保留：卸载、换键再回来仍在；发出去即清掉", async () => {
    const send = async () => true;
    const view = mount({ draftKey: "A", send });
    await settle();
    type("A 的草稿");
    view.unmount();
    const b = mount({ draftKey: "B", send });
    await settle();
    expect(input().value).toBe("");
    type("B 的草稿");
    b.rerender(
      <HarnixUiProvider client={server.asClient()}>
        <ChatPanel sessionId="S1" draftKey="A" send={send} />
      </HarnixUiProvider>,
    );
    await settle();
    expect(input().value).toBe("A 的草稿");
    fireEvent.keyDown(input(), { key: "Enter" });
    await settle();
    expect(input().value).toBe("");
    b.unmount();
    mount({ draftKey: "B", send });
    await settle();
    expect(input().value).toBe("B 的草稿");
    cleanup();
    mount({ draftKey: "A", send });
    await settle();
    expect(input().value).toBe("");
  });

  it("发出去后焦点回到输入框；发送期间人去了别处（如搜索框），焦点不被抢回", async () => {
    let done: (sent: boolean) => void = () => undefined;
    const send = () => new Promise<boolean>((resolve) => (done = resolve));
    mount({ send });
    await settle();
    type("第一条");
    input().focus();
    fireEvent.keyDown(input(), { key: "Enter" });
    await act(async () => done(true));
    await settle();
    expect(document.activeElement).toBe(input());

    const elsewhere = document.createElement("input");
    document.body.appendChild(elsewhere);
    type("第二条");
    fireEvent.keyDown(input(), { key: "Enter" });
    elsewhere.focus();
    await act(async () => done(true));
    await settle();
    expect(document.activeElement).toBe(elsewhere);
    elsewhere.remove();
  });

  it("排队中的一条能就地改：保存发 harnix.session.queue.edit，原位留下新的话；Esc 放弃不发", async () => {
    server.handlers["harnix.session.attach"] = () => attached("S1", { queue: [{ item_id: "q1", message: "旧的话", attachments: [] }] });
    server.handlers["harnix.session.queue.edit"] = (p) => ({ items: [{ item_id: "q1", message: String(p.message), attachments: [] }] });
    mount();
    await settle();
    fireEvent.click(screen.getByTestId("conv-queue-edit"));
    const editor = screen.getByTestId("conv-queue-editor") as HTMLTextAreaElement;
    expect(editor.value).toBe("旧的话");
    fireEvent.keyDown(editor, { key: "Escape" });
    expect(screen.queryByTestId("conv-queue-editor")).toBeNull();
    expect(server.called("harnix.session.queue.edit")).toHaveLength(0);

    fireEvent.click(screen.getByTestId("conv-queue-edit"));
    fireEvent.change(screen.getByTestId("conv-queue-editor"), { target: { value: "新的话" } });
    await act(async () => fireEvent.click(screen.getByTestId("conv-queue-save")));
    await settle();
    expect(server.called("harnix.session.queue.edit")[0]!.params).toMatchObject({ session_id: "S1", item_id: "q1", message: "新的话" });
    expect(screen.getByTestId("conv-queue-item").textContent).toContain("新的话");
  });

  it("disabled（如断线）：发送不可用，已输入的内容保留", async () => {
    const view = mount({ draftKey: "D" });
    await settle();
    type("断线前写的");
    view.rerender(
      <HarnixUiProvider client={server.asClient()}>
        <ChatPanel sessionId="S1" draftKey="D" disabled />
      </HarnixUiProvider>,
    );
    expect(input().value).toBe("断线前写的");
    expect((screen.getByTestId("conv-send") as HTMLButtonElement).disabled).toBe(true);
    fireEvent.keyDown(input(), { key: "Enter" });
    await settle();
    expect(server.called("harnix.session.send")).toHaveLength(0);
    expect(input().value).toBe("断线前写的");
  });

  it("sendMode separate：中断与发送是两个按钮", async () => {
    mount({ sendMode: "separate" });
    await settle();
    expect((screen.getByTestId("conv-interrupt") as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByTestId("conv-send")).toBeTruthy();
  });
});

describe("消息流", () => {
  it("压缩替换进来的消息画成「压缩后的消息」一行（可展开），别的注入仍是「注入的上下文」", async () => {
    server.handlers["engine.session.history"] = () => ({
      messages: [
        { role: "user", content: "之前聊过的摘要", origin: "compact" },
        { role: "user", content: "召回的记忆", origin: "injected" },
        { role: "user", content: "接着说", origin: "user" },
      ],
    });
    server.handlers["harnix.session.attach"] = () => attached("S1", { history_total: 3 });
    mount();
    await settle();
    const compact = screen.getByTestId("conv-compact");
    expect(compact.textContent).toContain("压缩后的消息");
    expect(compact.textContent).toContain("之前聊过的摘要");
    expect(screen.getByTestId("conv-context").textContent).toContain("注入的上下文");
  });

  it("助手：头像 + 名字一组只出一次；人的话打断分组；编号变 chip，点了交给应用", async () => {
    const open = vi.fn();
    server.handlers["engine.session.history"] = () => ({
      messages: [
        { role: "user", content: "看下 SR-002" },
        { role: "assistant", content: [{ type: "text", text: "SL-002-1 缺一条" }, { type: "text", text: "`SR-003` 不变" }] },
        { role: "user", content: "好" },
        { role: "assistant", content: [{ type: "text", text: "收到" }] },
      ],
    });
    server.handlers["harnix.session.attach"] = () => attached("S1", { history_total: 4 });
    mount({ assistant: { name: "architect", avatar: "构" }, ids: { pattern: /\b(?:SR|SL)-\d+(?:-\d+)?\b/g, onOpen: open } });
    await settle();
    expect(screen.getAllByTestId("conv-speaker")).toHaveLength(2);
    const messages = screen.getAllByTestId("conv-message");
    // chip 不改变正文：textContent 原样
    expect(messages.map((m) => m.textContent)).toEqual(["看下 SR-002", "SL-002-1 缺一条", "SR-003 不变", "好", "收到"]);
    const chips = screen.getAllByTestId("conv-chip").map((c) => c.dataset.id);
    // 代码里的编号不变 chip
    expect(chips).toEqual(["SR-002", "SL-002-1"]);
    fireEvent.click(screen.getAllByTestId("conv-chip")[1]!);
    expect(open).toHaveBeenCalledWith("SL-002-1");
  });

  it("排队中的插话在流里（带撤回）；正在回复在流里", async () => {
    server.handlers["harnix.session.attach"] = () => attached("S1", { running_turn: "t1", queue: [{ item_id: "q1", message: "关键分支加上日志" }] });
    mount();
    await settle();
    const queued = screen.getByTestId("conv-queue-item");
    expect(queued.dataset.state).toBe("queued");
    expect(queued.textContent).toContain("排队中");
    expect(screen.getByTestId("conv-typing").textContent).toContain("正在回复");
  });
});

describe("立即送达：待送达、已送达与退回队列", () => {
  it("交给正在跑的一轮：流的末尾待送达 → 送达后成为已送达的人的话；退回则去掉，转为队列里的排队", async () => {
    server.handlers["harnix.session.attach"] = () => attached("S1", { running_turn: "t1" });
    mount({ variant: "transcript" });
    await settle();
    act(() => {
      server.event("S1", { kind: "tool_use", id: "b1", name: "Bash", input: { command: "sleep 6" } });
      server.event("S1", { kind: "user_message", text: "顺手看下日志", item_id: "q-1", delivery: "steer" });
    });
    const pending = screen.getByTestId("conv-steer-item");
    expect(pending.dataset.state).toBe("steering");
    expect(pending.dataset.id).toBe("q-1");
    expect(pending.textContent).toContain("待送达");
    expect(screen.queryAllByTestId("conv-message").filter((m) => m.dataset.role === "user")).toHaveLength(0);
    act(() => {
      server.event("S1", { kind: "tool_result", id: "b1", content: "ok" });
      server.event("S1", { kind: "user_message_delivered", message_id: "q-1", item_id: "q-1", content: "顺手看下日志" });
    });
    expect(screen.queryByTestId("conv-steer-item")).toBeNull();
    const said = screen.getAllByTestId("conv-message").find((m) => m.dataset.role === "user")!;
    expect(said.dataset.state).toBe("steered");
    expect(said.dataset.item).toBe("q-1");
    expect(within(said).getByTestId("conv-steered").textContent).toContain("已送达");
    expect(screen.getByTestId("conv-tool").dataset.state).toBe("ok");

    // 第二句没赶上：本轮结束前退回，中枢把它排回队首
    act(() => {
      server.event("S1", { kind: "user_message", text: "再补一句", item_id: "q-2", delivery: "steer" });
      server.event("S1", { kind: "user_messages_returned", messages: [{ message_id: "q-2", content: "再补一句" }] });
      server.push("harnix.queue", { session_id: "S1", items: [{ item_id: "q-2", message: "再补一句" }] });
    });
    expect(screen.queryByTestId("conv-steer-item")).toBeNull();
    expect(screen.getByTestId("conv-queue-item").dataset.id).toBe("q-2");
  });
});

describe("转录", () => {
  it("工具行：友好名字 + 参数 + 实时耗时 + ⎿ 摘要；编辑类带行号的 diff 缺省展开，收起所有 diff 后收起", async () => {
    mount({ variant: "transcript" });
    await settle();
    act(() => {
      server.event("S1", { kind: "user_message", text: "开始" });
      server.event("S1", { kind: "tool_use", id: "e1", name: "Edit", input: { file_path: "src/a.rs", old_string: "a\nb\nc", new_string: "a\nB\nc" } });
      server.event("S1", { kind: "tool_result", id: "e1", content: "ok" });
      server.event("S1", { kind: "tool_use", id: "b1", name: "Bash", input: { command: "cargo test" } });
      server.event("S1", { kind: "tool_result", id: "b1", content: "running 3 tests\ntest result: ok. 3 passed" });
      server.event("S1", { kind: "tool_use", id: "m1", name: "mcp__ipdrun__xflow_state", input: { orient: true } });
    });
    const rows = screen.getAllByTestId("conv-tool");
    expect(rows.map((r) => within(r).getByTestId("conv-tool-name").textContent)).toEqual(["Update", "Bash", "xflow_state"]);
    expect(within(rows[0]!).getByTestId("conv-tool-summary").textContent).toContain("增加 1 行，删除 1 行");
    expect(within(rows[1]!).getByTestId("conv-tool-summary").textContent).toContain("test result: ok. 3 passed");
    expect(within(rows[2]!).getByTestId("conv-tool-summary").textContent).toContain("运行中");
    expect(rows[0]!.textContent).toMatch(/\d\.\ds/);
    const diff = within(rows[0]!).getByTestId("conv-tool-diff");
    expect(within(diff).getAllByTestId("conv-diff-line").map((l) => l.dataset.op)).toEqual(["same", "del", "add", "same"]);

    // 收起所有 diff（⚙ 选项里，纯前端）
    fireEvent.click(screen.getByTestId("conv-options"));
    fireEvent.click(screen.getByTestId("conv-diff-collapse"));
    expect(within(screen.getAllByTestId("conv-tool")[0]!).queryByTestId("conv-tool-diff")).toBeNull();
    // 单行仍然可以点开
    fireEvent.click(within(screen.getAllByTestId("conv-tool")[0]!).getByTestId("conv-tool-toggle"));
    expect(within(screen.getAllByTestId("conv-tool")[0]!).getByTestId("conv-tool-diff")).toBeTruthy();
  });

  it("中断：还在跑的工具变成 ⏸ 已中断", async () => {
    server.handlers["harnix.session.attach"] = () => attached("S1", { running_turn: "t1" });
    mount({ variant: "transcript" });
    await settle();
    act(() => server.event("S1", { kind: "tool_use", id: "s1", name: "Bash", input: { command: "sleep 30" } }));
    expect(screen.getByTestId("conv-tool").dataset.state).toBe("running");
    expect(screen.getByTestId("conv-typing").textContent).toContain("Esc");
    act(() => server.event("S1", { kind: "tool_use", id: "s2", name: "Bash", input: { command: "sleep 40" } }));
    fireEvent.click(screen.getByTestId("conv-interrupt"));
    await settle();
    // 引擎取消工具时回一条失败的结果 "cancelled"：这是中断造成的，不是失败
    act(() => server.event("S1", { kind: "tool_result", id: "s2", content: "cancelled", is_error: true }));
    act(() => server.push("harnix.turn_settled", { session_id: "S1", turn_id: "t1", error: { message: "cancelled" } }));
    expect(screen.getAllByTestId("conv-tool").map((r) => r.dataset.state)).toEqual(["interrupted", "interrupted"]);
    const row = screen.getAllByTestId("conv-tool")[0]!;
    expect(row.dataset.state).toBe("interrupted");
    expect(row.textContent).toContain("⏸");
    expect(within(row).getByTestId("conv-tool-summary").textContent).toContain("已中断");
  });

  it("别处中断（BUG-UI-211：工位的中断走服务端）：取消的工具标已中断，不是失败；停止原因不另起一行", async () => {
    server.handlers["harnix.session.attach"] = () => attached("S1", { running_turn: "t1" });
    mount({ variant: "transcript" });
    await settle();
    act(() => server.event("S1", { kind: "tool_use", id: "s1", name: "Bash", input: { command: "sleep 6" } }));
    act(() => server.event("S1", { kind: "tool_result", id: "s1", content: "cancelled", is_error: true }));
    act(() => server.event("S1", { kind: "turn_complete", stop_reason: "cancelled" }));
    const row = screen.getByTestId("conv-tool");
    expect(row.dataset.state).toBe("interrupted");
    expect(within(row).getByTestId("conv-tool-summary").textContent).toContain("⏸ 已中断");
    expect(screen.getAllByTestId("conv-note").map((n) => [n.dataset.state, n.textContent])).toEqual([["interrupted", "已中断"]]);
    // 真的失败照旧是失败
    act(() => server.event("S1", { kind: "tool_use", id: "s2", name: "Bash", input: { command: "false" } }));
    act(() => server.event("S1", { kind: "tool_result", id: "s2", content: "exit status 1", is_error: true }));
    expect(screen.getAllByTestId("conv-tool")[1]!.dataset.state).toBe("error");
  });
});

describe("上下文环", () => {
  it("取 turn_complete.context 的 tokens / window，不取本轮用量的合计；阈值来自 compact_threshold", async () => {
    mount({ variant: "transcript" });
    await settle();
    // 还没有调过模型：没有环
    expect(screen.queryByTestId("conv-context-ring")).toBeNull();
    act(() => {
      server.event("S1", { kind: "user_message", text: "开始" });
      server.event("S1", {
        kind: "turn_complete",
        stop_reason: "end_turn",
        api_calls: 3,
        // 三次调用的合计：拿它画环会远超窗口
        usage: { input_tokens: 150_000, cache_read_input_tokens: 120_000, output_tokens: 900 },
        last_call_usage: { input_tokens: 20_000, cache_read_input_tokens: 30_000, output_tokens: 300 },
        context: { tokens: 50_000, compact_threshold: 140_000, window: 200_000 },
      });
    });
    const ring = screen.getByTestId("conv-context-ring");
    expect(ring.dataset.tokens).toBe("50000");
    expect(ring.dataset.max).toBe("200000");
    expect(ring.dataset.value).toBe("0.25");
    expect(ring.dataset.threshold).toBe("0.7");
    expect(ring.textContent).toBe("25%");
    expect(ring.getAttribute("title")).not.toContain("约");
    fireEvent.click(ring);
    expect(screen.getByTestId("conv-context-note").textContent).toBe("超过 70% 自动压缩");
  });

  it("attach 时取 engine.session.get 的 context；会话还没有 context 时才用应用给的比例", async () => {
    server.handlers["harnix.session.attach"] = () =>
      attached("S1", { session: { session_id: "S1", turn_state: "idle", context: { tokens: 30_000, compact_threshold: 150_000, window: 200_000 } } });
    mount({ variant: "transcript", features: { contextRing: { ratio: 0.9, note: "压缩与清空都以摘要重建上下文" } } });
    await settle();
    const ring = screen.getByTestId("conv-context-ring");
    expect(ring.dataset.value).toBe("0.15");
    fireEvent.click(ring);
    expect(screen.getByTestId("conv-context-note").textContent).toBe("超过 75% 自动压缩 · 压缩与清空都以摘要重建上下文");
    cleanup();

    server.handlers["harnix.session.attach"] = (p) => attached(String(p.session_id));
    mount({ variant: "transcript", features: { contextRing: { ratio: 0.4 } } });
    await settle();
    expect(screen.getByTestId("conv-context-ring").dataset.value).toBe("0.4");
  });
});

describe("菜单", () => {
  it("/ 列出 harnix.hello 里引擎支持的命令；回车选中", async () => {
    server.handlers["harnix.hello"] = () => ({
      protocol_version: 1,
      contrib_api_version: 1,
      engine: {},
      scenes: [],
      commands: [
        { name: "compact", description: "压缩上下文" },
        { name: "clear", description: "清空" },
      ],
      contributions: [],
    });
    mount();
    await settle();
    type("/co");
    const menu = screen.getByTestId("conv-menu");
    expect(menu.dataset.kind).toBe("/");
    expect(within(menu).getAllByTestId("conv-menu-item").map((n) => n.dataset.id)).toEqual(["compact"]);
    fireEvent.keyDown(input(), { key: "Enter" });
    expect(input().value).toBe("/compact ");
    expect(screen.queryByTestId("conv-menu")).toBeNull();
  });

  it("/ 的候选随 ↑/↓ 换，输入框用 aria-activedescendant 指着选中的那一项（焦点留在输入框里）", async () => {
    mount({ commands: [{ name: "compact" }, { name: "clear" }] });
    await settle();
    type("/c");
    const menu = screen.getByTestId("conv-menu");
    const items = within(menu).getAllByTestId("conv-menu-item");
    expect(input().getAttribute("aria-controls")).toBe(menu.id);
    expect(input().getAttribute("aria-activedescendant")).toBe(items[0]!.id);
    fireEvent.keyDown(input(), { key: "ArrowDown" });
    expect(input().getAttribute("aria-activedescendant")).toBe(items[1]!.id);
    expect(items[1]!.getAttribute("aria-selected")).toBe("true");
    fireEvent.keyDown(input(), { key: "Escape" });
    expect(input().getAttribute("aria-activedescendant")).toBeNull();
  });

  it("带 run 的命令选中即执行：输入框清空、不发送；不带 run 的照旧插入", async () => {
    const run = vi.fn();
    mount({ commands: [{ name: "probe", description: "跑一下", run }, { name: "plain" }] });
    await settle();
    type("/pro");
    fireEvent.keyDown(input(), { key: "Enter" });
    await settle();
    expect(run).toHaveBeenCalledTimes(1);
    expect(input().value).toBe("");
    expect(server.calls.filter((f) => f.method === "harnix.session.send")).toHaveLength(0);
    type("/pl");
    fireEvent.keyDown(input(), { key: "Enter" });
    expect(input().value).toBe("/plain ");
    expect(run).toHaveBeenCalledTimes(1);
  });

  it("带 submit 的命令收参数：发出的 `/<名> <参数>` 交给它、不发送，答 false 时字留着；取名字最长的那条", async () => {
    const submit = vi.fn(async (args: string) => args !== "keep");
    const other = vi.fn();
    mount({ commands: [{ name: "flow", submit }, { name: "flowx", submit: other }, { name: "flow review" }] });
    await settle();
    type("/flow review fix the bug");
    fireEvent.keyDown(input(), { key: "Enter" });
    await settle();
    expect(submit).toHaveBeenCalledWith("review fix the bug");
    expect(other).not.toHaveBeenCalled();
    expect(input().value).toBe("");
    type("/flow keep");
    fireEvent.keyDown(input(), { key: "Enter" });
    await settle();
    expect(input().value).toBe("/flow keep");
    expect(server.calls.filter((f) => f.method === "harnix.session.send")).toHaveLength(0);
    // 不是它的名字：照常发送
    type("/flowy x");
    fireEvent.keyDown(input(), { key: "Enter" });
    await settle();
    expect(submit).toHaveBeenCalledTimes(2);
    expect(server.calls.filter((f) => f.method === "harnix.session.send")).toHaveLength(1);
  });

  it("名字里带空格的命令：打了空格之后菜单仍列接得上的那些；接不上就收起，@ 照旧", async () => {
    const search = vi.fn(async () => [{ id: "SR-1", label: "x" }]);
    mount({ commands: [{ name: "flow" }, { name: "flow review" }, { name: "flow ship" }, { name: "compact" }], mention: search });
    await settle();
    type("/flow ");
    expect(within(screen.getByTestId("conv-menu")).getAllByTestId("conv-menu-item").map((n) => n.dataset.id)).toEqual(["flow review", "flow ship"]);
    type("/flow re");
    expect(within(screen.getByTestId("conv-menu")).getAllByTestId("conv-menu-item").map((n) => n.dataset.id)).toEqual(["flow review"]);
    fireEvent.keyDown(input(), { key: "Enter" });
    expect(input().value).toBe("/flow review ");
    type("/flow review fix");
    expect(screen.queryByTestId("conv-menu")).toBeNull();
    type("/compact now");
    expect(screen.queryByTestId("conv-menu")).toBeNull();
    type("/flow review @s");
    await settle();
    expect(screen.getByTestId("conv-menu").dataset.kind).toBe("@");
  });

  it("@ 经应用给的搜索列出条目；点一项插入编号", async () => {
    const search = vi.fn(async (q: string) => [{ id: "SR-002", label: "部署记录" }].filter((x) => x.id.includes(q.toUpperCase())));
    mount({ mention: search });
    await settle();
    type("参考 @sr");
    await settle();
    expect(search).toHaveBeenCalledWith("sr");
    const item = screen.getByTestId("conv-menu-item");
    expect(item.dataset.id).toBe("SR-002");
    fireEvent.click(item);
    expect(input().value).toBe("参考 SR-002 ");
  });
});

describe("对回答的反馈", () => {
  const FB = { ns: "harnix.feedback", event: "rating" };
  const rated = (id: string, rating: string | null, extra: Record<string, unknown> = {}) => ({
    id,
    ...FB,
    payload: { turn_id: "t1", rating, at: 1, by: "device:d", ...extra },
    at: 2,
  });
  const oneTurn = (entries: unknown[] = []) => {
    server.handlers["engine.session.history"] = () => ({
      messages: [
        { role: "user", content: "说一句", turn_id: "t1" },
        { role: "assistant", content: [{ type: "text", text: "好的" }], turn_id: "t1" },
      ],
    });
    server.handlers["engine.session.entries"] = () => ({ entries });
    server.handlers["harnix.session.attach"] = () => attached("S1", { history_total: 2 });
  };
  const actions = () => screen.getByTestId("conv-actions");

  it("结束了的一轮下面有赞与踩；踩先问哪里不好、可补一句，提交后按下；别的设备改了这边跟着变；能撤回", async () => {
    oneTurn();
    let n = 0;
    server.handlers["harnix.session.feedback"] = (p) => {
      n += 1;
      const payload = { turn_id: p.turn_id, rating: p.rating, at: n, by: "device:d", ...(p.category ? { category: p.category } : {}), ...(p.note ? { note: p.note } : {}) };
      return { feedback: payload, entry: { id: `f${n}`, ...FB, payload, at: 2 } };
    };
    mount();
    await settle();
    expect(screen.getByTestId("conv-group").dataset.turn).toBe("t1");
    expect(actions().dataset.feedback).toBe("none");
    expect(screen.getByTestId("conv-feedback-down").dataset.state).toBe("off");

    fireEvent.click(screen.getByTestId("conv-feedback-down"));
    const dialog = screen.getByTestId("conv-feedback-dialog");
    expect(dialog.dataset.rating).toBe("down");
    expect(within(dialog).getAllByTestId("conv-feedback-category").map((c) => c.dataset.id)).toEqual(["inaccurate", "unhelpful", "unsafe", "slow", "other"]);
    expect(within(dialog).queryByTestId("conv-feedback-retract")).toBeNull();
    fireEvent.click(within(dialog).getAllByTestId("conv-feedback-category")[0]!);
    fireEvent.change(within(dialog).getByTestId("conv-feedback-note"), { target: { value: "文件名错了" } });
    fireEvent.click(within(dialog).getByTestId("conv-feedback-submit"));
    await settle();
    expect(server.called("harnix.session.feedback")[0]!.params).toEqual({
      instance: "main",
      session_id: "S1",
      turn_id: "t1",
      rating: "down",
      category: "inaccurate",
      note: "文件名错了",
    });
    expect(screen.queryByTestId("conv-feedback-dialog")).toBeNull();
    expect(screen.getByTestId("conv-feedback-down").dataset.state).toBe("on");
    expect(actions().dataset.feedback).toBe("down");
    // The entry is the answer's state, not a block of the flow: still one group, nothing more drawn.
    expect(screen.getAllByTestId("conv-group")).toHaveLength(1);

    // Another device changed it: pushed as the session's entry.
    act(() => server.event("S1", { kind: "extension_entry", entry: rated("other", "up", { note: "其实挺好" }) }));
    expect(screen.getByTestId("conv-feedback-up").dataset.state).toBe("on");
    expect(screen.getByTestId("conv-feedback-down").dataset.state).toBe("off");

    // Opened again on the same rating: what stands is filled in, and it can be taken back.
    fireEvent.click(screen.getByTestId("conv-feedback-up"));
    const again = screen.getByTestId("conv-feedback-dialog");
    expect(again.dataset.state).toBe("rated");
    expect(within(again).queryByTestId("conv-feedback-category")).toBeNull();
    expect((within(again).getByTestId("conv-feedback-note") as HTMLTextAreaElement).value).toBe("其实挺好");
    fireEvent.click(within(again).getByTestId("conv-feedback-retract"));
    await settle();
    expect(server.called("harnix.session.feedback")[1]!.params).toEqual({ instance: "main", session_id: "S1", turn_id: "t1", rating: null });
    expect(actions().dataset.feedback).toBe("none");
    expect(screen.getByTestId("conv-feedback-up").dataset.state).toBe("off");
  });

  it("读回来的反馈照样显示；Esc 关掉对话框，什么也不发", async () => {
    oneTurn([rated("e1", "up"), rated("e2", "down", { category: "slow" })]);
    mount();
    await settle();
    expect(screen.getByTestId("conv-feedback-down").dataset.state).toBe("on");
    fireEvent.click(screen.getByTestId("conv-feedback-down"));
    const dialog = screen.getByTestId("conv-feedback-dialog");
    const slow = within(dialog).getAllByTestId("conv-feedback-category").find((c) => c.dataset.id === "slow")!;
    expect(slow.getAttribute("aria-checked")).toBe("true");
    fireEvent.keyDown(within(dialog).getByTestId("conv-feedback-note"), { key: "Escape" });
    expect(screen.queryByTestId("conv-feedback-dialog")).toBeNull();
    expect(server.called("harnix.session.feedback")).toHaveLength(0);
  });

  it("正在跑的一轮没有赞与踩；features.feedback 关掉就没有", async () => {
    server.handlers["harnix.session.attach"] = () => attached("S1", { running_turn: "t1" });
    mount();
    await settle();
    act(() => server.event("S1", { kind: "text_delta", text: "还在写" }));
    act(() => server.event("S1", { kind: "tool_use", id: "u1", name: "Bash", input: { command: "ls" } }));
    expect(screen.getByTestId("conv-group").dataset.turn).toBe("t1");
    expect(screen.queryByTestId("conv-feedback-up")).toBeNull();
    cleanup();

    oneTurn();
    mount({ features: { feedback: false } });
    await settle();
    expect(screen.queryByTestId("conv-feedback-up")).toBeNull();
    expect(screen.getByTestId("conv-copy")).toBeTruthy();
  });
});

describe("别处在跑", () => {
  it("会话说在跑、本页没有这一轮时，「正在别处运行」只画一处", async () => {
    server.handlers["harnix.session.attach"] = (p) => attached(String(p.session_id), { session: { session_id: String(p.session_id), name: "s", scene: "harnix", turn_state: "running" } });
    mount();
    await settle();
    expect(screen.getAllByText(/elsewhere|别处/)).toHaveLength(1);
  });
});
