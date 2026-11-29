import { describe, expect, it } from "vitest";
import {
  applyEvent,
  applyHistoryMessage,
  applyReplay,
  answerAsk,
  applySettled,
  emptySession,
  toolResultText,
  usageTotals,
  type SessionState,
} from "../src/state/model.ts";

const opts = { promptTimeoutSecs: 300, now: 1_000 };
const texts = { interrupted: "已中断", failed: (e: string) => `失败：${e}` };

function run(events: Record<string, unknown>[], state: SessionState = { ...emptySession("S"), loading: false }) {
  return events.reduce((s, e) => applyEvent(s, e as never, opts), state);
}

describe("归约", () => {
  it("text_delta 拼进同一个流式块，其它块保持同一引用", () => {
    const s1 = run([{ kind: "user_message", text: "hi" }, { kind: "text_delta", text: "Hel" }]);
    const s2 = applyEvent(s1, { kind: "text_delta", text: "lo" }, opts);
    expect(s2.blocks).toHaveLength(2);
    expect(s2.blocks[1]).toMatchObject({ kind: "assistant", text: "Hello", streaming: true });
    expect(s2.blocks[0]).toBe(s1.blocks[0]);
    expect(s2.blocks[1]).not.toBe(s1.blocks[1]);
  });

  it("tool_use_start 先出工具行（运行中、还没有参数）；参数片段不画；tool_use 补上参数，不另起一行", () => {
    const s1 = run([
      { kind: "step_start", step: 0 },
      { kind: "text_delta", text: "写个文件" },
      { kind: "tool_use_start", id: "w1", name: "Write" },
      { kind: "tool_args_delta", id: "w1", partial_json: '{"file_path":"a.txt","con' },
    ]);
    expect(s1.blocks.map((b) => b.kind)).toEqual(["assistant", "tool"]);
    expect(s1.blocks[0]).toMatchObject({ streaming: false });
    expect(s1.blocks[1]).toMatchObject({ kind: "tool", id: "w1", name: "Write", status: "running", startedAt: 1_000 });
    expect((s1.blocks[1] as { input?: unknown }).input).toBeUndefined();
    const s2 = run([{ kind: "tool_use", id: "w1", name: "Write", input: { file_path: "a.txt", content: "x" } }], s1);
    expect(s2.blocks).toHaveLength(2);
    expect(s2.blocks[1]).toMatchObject({ id: "w1", status: "running", input: { file_path: "a.txt", content: "x" }, startedAt: 1_000 });
    const s3 = run([{ kind: "tool_result", id: "w1", content: "ok" }], s2);
    expect(s3.blocks[1]).toMatchObject({ status: "ok", result: "ok" });
  });

  it("step_end 结束这次调用的正文：下一次调用的正文另起一块（与 transcript 里两条 assistant 消息一致）", () => {
    const s = run([
      { kind: "turn_start" },
      { kind: "step_start", step: 0 },
      { kind: "text_delta", text: "一" },
      { kind: "step_end", step: 0, stop_reason: "max_tokens", seq: 3 },
      { kind: "step_start", step: 1 },
      { kind: "text_delta", text: "二" },
    ]);
    expect(s.blocks.map((b) => [b.kind, (b as { text?: string }).text])).toEqual([
      ["assistant", "一"],
      ["assistant", "二"],
    ]);
  });

  it("turn_complete 的 context 记下（上下文环取它，不取本轮用量的合计）；没调模型的轮不带 context，保留上一次的", () => {
    const s1 = run([
      {
        kind: "turn_complete",
        stop_reason: "end_turn",
        usage: { input_tokens: 90_000, output_tokens: 10 },
        last_call_usage: { input_tokens: 50_000 },
        context: { tokens: 50_000, compact_threshold: 150_000, window: 200_000 },
      },
    ]);
    expect(s1.context).toEqual({ tokens: 50_000, compact_threshold: 150_000, window: 200_000 });
    const s2 = run([{ kind: "turn_complete", stop_reason: "end_turn" }], s1);
    expect(s2.context).toBe(s1.context);
  });

  it("error 帧只收尾，不另报失败（失败由 harnix.turn_settled 说）；没写进日志的另说一句", () => {
    const frame = { kind: "error", code: "model_unavailable", message: "model_unavailable: boom", retryable: true, retry_after_ms: null };
    const s = run([{ kind: "text_delta", text: "半" }, { ...frame, persisted: true }]);
    expect(s.blocks).toHaveLength(1);
    expect(s.blocks[0]).toMatchObject({ streaming: false });
    const lost = applyEvent(s, { ...frame, persisted: false } as never, { ...opts, unrecordedText: "没写进日志" });
    expect(lost.blocks[1]).toMatchObject({ kind: "note", tone: "error", text: "没写进日志" });
  });

  it("permission_mode_changed：记在会话上，不成块；模型自己进出 plan 也一样，同一个模式不换引用", () => {
    const base = { ...emptySession("S"), loading: false, session: { session_id: "S", permission_mode: "default" } };
    const s1 = run([{ kind: "permission_mode_changed", mode: "plan", source: "model" }], base);
    expect(s1.session?.permission_mode).toBe("plan");
    expect(s1.blocks).toHaveLength(0);
    const s2 = run([{ kind: "permission_mode_changed", mode: "plan", source: "host" }], s1);
    expect(s2).toBe(s1);
    const s3 = run([{ kind: "permission_mode_changed", mode: "acceptEdits", source: "host" }], s2);
    expect(s3.session?.permission_mode).toBe("acceptEdits");
    expect(run([{ kind: "permission_mode_changed" }], s3)).toBe(s3);
  });

  it("notification 帧：引擎的原话成一条提示，空的不成块", () => {
    const s = run([{ kind: "notification", message: "x not saved", status: null }]);
    expect(s.blocks).toEqual([expect.objectContaining({ kind: "note", tone: "info", text: "x not saved" })]);
    expect(run([{ kind: "notification", message: "", status: "proactive" }]).blocks).toEqual([]);
  });

  it("prompt_resolved 收起卡片：别处答的、超时的、被撤回的各说各的；本地已答的不动", () => {
    const ask = (id: string) => ({ kind: "prompt", prompt_id: id, tool_name: "Bash" });
    const asked = run([ask("p1"), ask("p2"), ask("p3"), ask("p4")]);
    const s = run(
      [
        { kind: "prompt_resolved", prompt_id: "p1", resolution: "answered" },
        { kind: "prompt_resolved", prompt_id: "p2", resolution: "withdrawn", reason: "timed_out" },
        { kind: "prompt_resolved", prompt_id: "p3", resolution: "withdrawn", reason: "cancelled" },
        { kind: "prompt_resolved", prompt_id: "nope", resolution: "answered" },
      ],
      asked,
    );
    expect(s.blocks.map((b) => (b.kind === "ask" ? b.answered : null))).toEqual(["answered", "timeout", "withdrawn", undefined]);
    const key = asked.blocks[3]!.key;
    const local = applyEvent(answerAsk(asked, key, "allow"), { kind: "prompt_resolved", prompt_id: "p4", resolution: "answered" } as never, opts);
    expect(local.blocks[3]).toMatchObject({ answered: "allow" });
  });

  it("compact 帧：修剪（trim）不画，压缩画一行", () => {
    const frame = { kind: "compact", strategy: "MicroCompact", messages_before: 9, messages_after: 9, tokens_before: 900, tokens_after: 500 };
    expect(run([{ ...frame, trim: true }]).blocks).toEqual([]);
    const s = run([{ ...frame, strategy: "Summary", messages_after: 3 }]);
    expect(s.blocks[0]).toMatchObject({ kind: "context", compact: { before: 9, after: 3, saved: 400 } });
  });

  it("工具调用结束流式块；tool_result 按 id 配对，不按顺序", () => {
    const s = run([
      { kind: "text_delta", text: "先看看" },
      { kind: "tool_use", id: "a", name: "Read", input: { file_path: "x" } },
      { kind: "tool_use", id: "b", name: "Bash", input: { command: "ls" } },
      { kind: "tool_result", id: "b", name: "Bash", content: "out-b" },
      { kind: "tool_result", id: "a", name: "Read", content: [{ type: "text", text: "out-a" }], is_error: true },
    ]);
    expect(s.blocks[0]).toMatchObject({ kind: "assistant", streaming: false });
    expect(s.blocks[1]).toMatchObject({ kind: "tool", id: "a", status: "error", result: "out-a", error: true });
    expect(s.blocks[2]).toMatchObject({ kind: "tool", id: "b", status: "ok", result: "out-b" });
    expect(s.stream).toBeNull();
  });

  it("没有先行 tool_use 的结果自成一行", () => {
    const s = run([{ kind: "tool_result", id: "z", content: "orphan" }]);
    expect(s.blocks[0]).toMatchObject({ kind: "tool", id: "z", status: "ok", result: "orphan" });
  });

  it("权限提问成卡，按 prompt_id 去重，带截止时间", () => {
    const prompt = { kind: "prompt", prompt_id: "p1", tool_name: "Bash", message: "rm" };
    const s = run([prompt, prompt]);
    expect(s.blocks).toHaveLength(1);
    expect(s.blocks[0]).toMatchObject({ kind: "ask", deadline: 1_000 + 300_000 });
  });

  it("turn_complete 带用量；非 end_turn 的停止原因成一条提示", () => {
    const usage = { input_tokens: 10, output_tokens: 5, cache_read_input_tokens: 100, cache_creation_input_tokens: 1 };
    const s = run([{ kind: "text_delta", text: "x" }, { kind: "turn_complete", stop_reason: "max_tokens", usage }]);
    expect(s.usage).toEqual(usage);
    expect(s.blocks.at(-1)).toMatchObject({ kind: "note", tone: "stop" });
    expect(usageTotals(s.usage)).toEqual({ total: 116, cached: 101 });
  });

  it("宿主工具结束的一轮（ended_by_tool）是正常结束：不说停止原因，宿主给的话照说", () => {
    const quiet = run([{ kind: "text_delta", text: "x" }, { kind: "turn_complete", stop_reason: "ended_by_tool" }]);
    expect(quiet.blocks.some((b) => b.kind === "note")).toBe(false);
    const said = run([{ kind: "text_delta", text: "x" }, { kind: "turn_complete", stop_reason: "ended_by_tool", message: "已提交" }]);
    expect(said.blocks.at(-1)).toMatchObject({ kind: "note", tone: "info", text: "已提交" });
  });

  it("不认识的 kind 一律忽略", () => {
    const s0 = run([]);
    expect(run([{ kind: "something_new" }, { kind: "team_progress" }, { kind: "skills_changed" }], s0)).toBe(s0);
  });

  it("子 agent 按 agent_session_id 归组", () => {
    const s = run([
      { kind: "subagent_progress", agent_session_id: "A", agent_label: "探查", event: { kind: "text_delta", text: "a" } },
      { kind: "subagent_progress", agent_session_id: "A", event: { kind: "text_delta", text: "b" } },
      { kind: "subagent_progress", agent_session_id: "A", event: { kind: "tool_use", name: "Grep" } },
      { kind: "subagent_progress", agent_session_id: "A", event: { kind: "turn_complete" } },
    ]);
    expect(s.blocks).toHaveLength(1);
    expect(s.blocks[0]).toMatchObject({ kind: "agent", label: "探查", state: "complete", lines: [{ text: "ab" }, { text: "→ Grep" }] });
  });

  it("一轮结束：我们要求的中断说'已中断'，不报失败", () => {
    const running = { ...run([{ kind: "text_delta", text: "x" }]), turn: { turnId: "t" } };
    const s = applySettled(running, { error: { message: "cancelled" } }, true, texts);
    expect(s.turn).toBeNull();
    expect(s.blocks.filter((b) => b.kind === "note")).toEqual([expect.objectContaining({ text: "已中断", tone: "interrupted" })]);
    const failed = applySettled(running, { error: { message: "boom" } }, false, texts);
    expect(failed.blocks.at(-1)).toMatchObject({ kind: "note", tone: "error", text: "失败：boom" });
  });

  it("一轮结束时还没有结果的工具标成已中断（引擎被取消时不补 tool_result），有结果的不动", () => {
    let s: SessionState = { ...emptySession("S"), loading: false, turn: { turnId: "t" } };
    s = applyEvent(s, { kind: "tool_use", id: "a", name: "Read", input: {} }, { ...opts, now: 1_000 });
    s = applyEvent(s, { kind: "tool_result", id: "a", content: "x" }, { ...opts, now: 1_800 });
    s = applyEvent(s, { kind: "tool_use", id: "b", name: "Bash", input: { command: "sleep 9" } }, { ...opts, now: 2_000 });
    const settled = applySettled(s, { error: { message: "cancelled" } }, true, texts, 5_000);
    const tools = settled.blocks.filter((b) => b.kind === "tool");
    expect(tools).toEqual([
      expect.objectContaining({ id: "a", status: "ok", startedAt: 1_000, endedAt: 1_800 }),
      expect.objectContaining({ id: "b", status: "interrupted", startedAt: 2_000, endedAt: 5_000 }),
    ]);
  });

  it("时间只记实时的：user_message 带 item_id 与时间；思考量出秒数；重放的事件不记时间", () => {
    let s: SessionState = { ...emptySession("S"), loading: false };
    s = applyEvent(s, { kind: "user_message", text: "hi", item_id: "q-1" }, { ...opts, now: 500 });
    s = applyEvent(s, { kind: "thinking_delta", text: "想" }, { ...opts, now: 1_000 });
    s = applyEvent(s, { kind: "thinking_delta", text: "想" }, { ...opts, now: 2_000 });
    s = applyEvent(s, { kind: "text_delta", text: "答" }, { ...opts, now: 4_000 });
    expect(s.blocks).toEqual([
      expect.objectContaining({ kind: "user", itemId: "q-1", at: 500 }),
      expect.objectContaining({ kind: "think", text: "想想", streaming: false, startedAt: 1_000, endedAt: 4_000 }),
      expect.objectContaining({ kind: "assistant", text: "答", at: 4_000 }),
    ]);
    const replayed = applyEvent({ ...emptySession("S"), loading: false }, { kind: "tool_use", id: "c", name: "Bash" }, { ...opts, live: false });
    expect(replayed.blocks[0]).toMatchObject({ kind: "tool", status: "running" });
    expect((replayed.blocks[0] as { startedAt?: number }).startedAt).toBeUndefined();
  });
});

describe("立即送达：交给正在跑的一轮，赶不上的退回队首", () => {
  const steer = { kind: "user_message", text: "插一句", item_id: "q-2", delivery: "steer" };

  it("待送达不成块、不开新的一轮；user_message_delivered 时在此刻的位置成一条已送达的人的话", () => {
    let s = run([
      { kind: "user_message", text: "开始", item_id: "q-1" },
      { kind: "step_start", step: 0 },
      { kind: "tool_use", id: "a", name: "Bash", input: {} },
      steer,
    ]);
    expect(s.steering).toEqual([{ itemId: "q-2", text: "插一句" }]);
    expect(s.blocks.map((b) => b.kind)).toEqual(["user", "tool"]);
    // 重放里同一帧再来一次：不重复
    s = run([steer], s);
    expect(s.steering).toHaveLength(1);
    s = run(
      [
        { kind: "tool_result", id: "a", content: "ok" },
        { kind: "step_end", step: 0, tool_calls: 1 },
        { kind: "user_message_delivered", message_id: "q-2", item_id: "q-2", content: "插一句" },
        { kind: "step_start", step: 1 },
        { kind: "text_delta", text: "好的" },
      ],
      s,
    );
    expect(s.steering).toEqual([]);
    expect(s.blocks.map((b) => b.kind)).toEqual(["user", "tool", "user", "assistant"]);
    expect(s.blocks[2]).toMatchObject({ kind: "user", text: "插一句", itemId: "q-2", steered: true });
    expect(s.blocks[0]).not.toHaveProperty("steered");
  });

  it("本轮在送达前结束：user_messages_returned 去掉待送达并说出原话（中枢不重发），再发时以普通 user_message 送来", () => {
    let s = run([{ kind: "user_message", text: "开始", item_id: "q-1" }, steer]);
    const returned = { kind: "user_messages_returned", messages: [{ message_id: "q-2", content: "插一句" }] };
    s = applyEvent(s, returned as never, { ...opts, returnedText: (t) => `没送到：${t}` });
    expect(s.steering).toEqual([]);
    expect(s.blocks).toHaveLength(2);
    expect(s.blocks[1]).toMatchObject({ kind: "note", tone: "stop", text: "没送到：插一句" });
    s = run([steer], s);
    s = run([{ kind: "user_message", text: "插一句", item_id: "q-2" }], s);
    expect(s.steering).toEqual([]);
    expect(s.blocks.map((b) => [b.kind, (b as { itemId?: string }).itemId])).toEqual([
      ["user", "q-1"],
      ["note", undefined],
      ["user", "q-2"],
    ]);
    expect(s.blocks[2]).not.toHaveProperty("steered");
  });

  it("一轮结束时还待送达的不会再进这一轮：清掉", () => {
    const s = run([{ kind: "user_message", text: "开始", item_id: "q-1" }, steer]);
    expect(applySettled(s, { result: {} }, false, texts).steering).toEqual([]);
  });

  it("历史里 origin steer 的人的话标已送达", () => {
    const labels = { result: "结果", image: "[图片]" };
    const s = applyHistoryMessage(emptySession("S"), { role: "user", content: "插一句", origin: "steer", turn_id: "t1", seq: 2, id: "c" }, labels);
    expect(s.blocks[0]).toMatchObject({ kind: "user", text: "插一句", steered: true });
  });

  it("人的话记下它开启的那一轮：历史的 turn_id、实时与重放帧的 turn_id（回退按它找那一轮）", () => {
    const labels = { result: "结果", image: "[图片]" };
    const fromHistory = applyHistoryMessage(emptySession("S"), { role: "user", content: "改 a", origin: "user", turn_id: "t1", seq: 0, id: "a" }, labels);
    expect(fromHistory.blocks[0]).toMatchObject({ kind: "user", turnId: "t1" });
    const old = applyHistoryMessage(emptySession("S"), { role: "user", content: "旧日志" }, labels);
    expect(old.blocks[0]).not.toHaveProperty("turnId");
    const live = applyEvent({ ...emptySession("S"), loading: false }, { kind: "user_message", text: "改 b" }, { ...opts, turnId: "t2" });
    expect(live.blocks[0]).toMatchObject({ kind: "user", text: "改 b", turnId: "t2" });
    const attached = { replay: [{ seq: 1, turn_id: "t3", event: { kind: "user_message", text: "改 c" } }], pending_prompts: [] };
    const replayed = applyReplay(emptySession("S"), attached as never, 300, 1_000);
    expect(replayed.blocks[0]).toMatchObject({ kind: "user", text: "改 c", turnId: "t3" });
  });
});

describe("历史", () => {
  it("transcript 变成块：注入的上下文折成一行，工具结果配对", () => {
    let s = emptySession("S");
    const labels = { result: "结果", image: "[图片]" };
    s = applyHistoryMessage(s, { role: "user", content: "\n<system-reminder>记忆</system-reminder>" }, labels);
    s = applyHistoryMessage(s, { role: "user", content: [{ type: "text", text: "你好" }] }, labels);
    s = applyHistoryMessage(
      s,
      {
        role: "assistant",
        content: [
          { type: "thinking", thinking: "想想" },
          { type: "text", text: "我看看" },
          { type: "tool_use", id: "t1", name: "Bash", input: { command: "ls" } },
        ],
      },
      labels,
    );
    s = applyHistoryMessage(s, { role: "user", content: [{ type: "tool_result", tool_use_id: "t1", content: "a.txt" }] }, labels);
    expect(s.blocks.map((b) => b.kind)).toEqual(["context", "user", "think", "assistant", "tool"]);
    expect(s.blocks[4]).toMatchObject({ result: "a.txt", status: "ok" });
  });

  it("按 origin 分：user / steer / command 是人说的话，injected / compact / extension 折成一行", () => {
    let s = emptySession("S");
    const labels = { result: "结果", image: "[图片]" };
    s = applyHistoryMessage(s, { role: "user", content: "你好", origin: "user", turn_id: "t1", seq: 0, id: "a" }, labels);
    s = applyHistoryMessage(s, { role: "user", content: "召回的记忆", origin: "injected", turn_id: "t1", seq: 1, id: "b" }, labels);
    s = applyHistoryMessage(s, { role: "user", content: "插一句", origin: "steer", turn_id: "t1", seq: 2, id: "c" }, labels);
    s = applyHistoryMessage(s, { role: "user", content: "之前的摘要", origin: "compact", seq: 3, id: "d#0" }, labels);
    s = applyHistoryMessage(s, { role: "user", content: "/review 展开", origin: "command", seq: 4, id: "e" }, labels);
    expect(s.blocks.map((b) => b.kind)).toEqual(["user", "context", "user", "context", "user"]);
    // 压缩的那一行认得出是压缩，别的注入不是
    expect(s.blocks[3]).toMatchObject({ kind: "context", text: "之前的摘要", compact: {} });
    expect(s.blocks[1]).not.toHaveProperty("compact");
  });

  it("一次压缩（compact 帧）成一行，带前后条数与省下的 token", () => {
    let s = emptySession("S");
    s = applyEvent(s, { kind: "text_delta", text: "写到一半" } as never, opts);
    s = applyEvent(s, { kind: "compact", strategy: "Summarize", messages_before: 40, messages_after: 6, tokens_before: 20000, tokens_after: 8000, estimated_tokens_saved: 12000 } as never, opts);
    const last = s.blocks.at(-1)!;
    expect(last).toMatchObject({ kind: "context", text: "", compact: { before: 40, after: 6, saved: 12000 } });
    // 正在流的那段先收尾，压缩行不插进它中间
    expect(s.blocks.at(-2)).toMatchObject({ kind: "assistant", streaming: false });
    // 没给估计时，省下的是前后之差
    const t = applyEvent(emptySession("S"), { kind: "compact", strategy: "Snip", messages_before: 17, messages_after: 12, tokens_before: 900, tokens_after: 600 } as never, opts);
    expect(t.blocks.at(-1)).toMatchObject({ compact: { before: 17, after: 12, saved: 300 } });
  });

  it("从历史读回被取消的工具（BUG-UI-211）：已中断，不是失败", () => {
    let s = emptySession("S");
    const labels = { result: "结果", image: "[图片]" };
    s = applyHistoryMessage(s, { role: "assistant", content: [{ type: "tool_use", id: "t1", name: "Bash", input: { command: "sleep 6" } }] }, labels);
    s = applyHistoryMessage(s, { role: "user", content: [{ type: "tool_result", tool_use_id: "t1", content: "cancelled", is_error: true }] }, labels);
    expect(s.blocks[0]).toMatchObject({ status: "interrupted", error: true });
  });

  it("工具结果文本", () => {
    expect(toolResultText(null)).toBe("");
    expect(toolResultText([{ type: "text", text: "a" }, { type: "image" }])).toBe("a\n[图片]");
    expect(toolResultText({ ok: 1 })).toBe('{\n  "ok": 1\n}');
  });
});

describe("人的话被拒收（ipdrun-13）", () => {
  const steer = { kind: "user_message", text: "插一句 blocked-word", item_id: "t-9", delivery: "steer" };
  const withText = { ...opts, refusedText: (reason: string, text?: string) => `${text ? `「${text}」` : ""}被拒收：${reason}` };
  const runWith = (events: Record<string, unknown>[], state: SessionState) =>
    events.reduce((s, e) => applyEvent(s, e as never, withText), state);

  it("steer 时被拒：按 message_id 从待送达拿掉，流里一行说理由和那句话，不成人的话", () => {
    let s = run([{ kind: "user_message", text: "开始", item_id: "q-1" }, { kind: "text_delta", text: "好" }, steer]);
    expect(s.steering).toHaveLength(1);
    s = runWith([{ kind: "user_message_refused", message_id: "t-9", content: "插一句 blocked-word", message: "含 blocked-word" }], s);
    expect(s.steering).toEqual([]);
    expect(s.blocks.map((b) => b.kind)).toEqual(["user", "assistant", "note"]);
    expect(s.blocks[1]).toMatchObject({ streaming: false });
    expect(s.blocks[2]).toMatchObject({ kind: "note", tone: "stop", text: "「插一句 blocked-word」被拒收：含 blocked-word" });
  });

  it("message_id 对不上时按内容拿掉；待送达里没有它也照样说理由；没给文案只说理由", () => {
    const base = run([{ kind: "user_message", text: "开始", item_id: "q-1" }, steer]);
    const s = run([{ kind: "user_message_refused", message_id: "other", content: "插一句 blocked-word", message: "含 blocked-word" }], base);
    expect(s.steering).toEqual([]);
    expect(s.blocks.at(-1)).toMatchObject({ kind: "note", tone: "stop", text: "含 blocked-word" });
    const untouched = run([{ kind: "user_message_refused", message_id: "x", content: "别的话", message: null }], base);
    expect(untouched.steering).toEqual(base.steering);
    expect(untouched.blocks.at(-1)).toMatchObject({ kind: "note", text: "别的话" });
  });

  it("开一轮被拒（stopped_by_hook 带 message）：流里说理由；不带 message 时照旧只说停止原因", () => {
    const stopReasonText = (r: string) => `停止原因：${r}`;
    const refused = [{ kind: "user_message", text: "blocked-word" }, { kind: "turn_complete", stop_reason: "stopped_by_hook", api_calls: 0, message: "含 blocked-word" }];
    const s = refused.reduce((st, e) => applyEvent(st, e as never, { ...withText, stopReasonText }), { ...emptySession("S"), loading: false });
    expect(s.blocks.at(-1)).toMatchObject({ kind: "note", tone: "stop", text: "被拒收：含 blocked-word" });
    expect(s.blocks.filter((b) => b.kind === "note")).toHaveLength(1);
    const bare = [{ kind: "user_message", text: "x" }, { kind: "turn_complete", stop_reason: "stopped_by_hook" }].reduce(
      (st, e) => applyEvent(st, e as never, { ...opts, stopReasonText }),
      { ...emptySession("S"), loading: false },
    );
    expect(bare.blocks.at(-1)).toMatchObject({ kind: "note", tone: "stop", text: "停止原因：stopped_by_hook" });
  });
});
