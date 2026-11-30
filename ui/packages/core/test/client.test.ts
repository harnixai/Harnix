import { afterEach, describe, expect, it, vi } from "vitest";
import { CONTRIB_API_VERSION, ENGINE_PROTOCOLS, HarnixClient, PROTOCOL_VERSION, TOKEN_STALE, engineProtocolRefusal, parseSessionEvent, tokenFromDocument, tokenFromPage, type ConnectionStatus } from "../src/index.ts";
import { FakeServer, FakeSplit, RpcFailure, settle } from "./fakes.ts";

const BASE = "http://127.0.0.1:4287";

function makeClient(server: FakeServer, split?: FakeSplit, extra: Partial<ConstructorParameters<typeof HarnixClient>[0]> = {}) {
  const statuses: ConnectionStatus[] = [];
  const client = new HarnixClient({
    token: "tok en",
    baseUrl: BASE,
    WebSocket: server.WebSocket,
    fetch: split?.fetch ?? (async () => new Response("no", { status: 404 })),
    EventSource: split?.EventSource,
    backoff: () => 10,
    ...extra,
  });
  client.onStatus((status) => statuses.push(status));
  return { client, statuses };
}

afterEach(() => {
  vi.useRealTimers();
});

describe("单双向流", () => {
  it("握手先于一切：带令牌连 /ws，谈定后状态为 open", async () => {
    const server = new FakeServer();
    const { client, statuses } = makeClient(server);
    client.connect();
    const negotiated = await client.ready();

    expect(server.last.url).toBe("ws://127.0.0.1:4287/ws?token=tok+en");
    expect(server.sent[0]).toMatchObject({
      method: "harnix.handshake",
      params: { protocol_version: PROTOCOL_VERSION, contrib_api_version: CONTRIB_API_VERSION, topology: "single_duplex" },
    });
    expect(negotiated.topology).toBe("single_duplex");
    expect(client.topology).toBe("single_duplex");
    expect(statuses).toEqual(["connecting", "open"]);
    client.close();
  });

  it("https 基址用 wss", async () => {
    const server = new FakeServer();
    const { client } = makeClient(server, undefined, { baseUrl: "https://nest.local:9000" });
    client.connect();
    await client.ready();
    expect(server.last.url.startsWith("wss://nest.local:9000/ws?token=")).toBe(true);
    client.close();
  });

  it("call 按 id 配对应答；错误以 {code, message} reject", async () => {
    const server = new FakeServer();
    server.answer = (method, params) => {
      if (method === "harnix.handshake") return { topology: "single_duplex", protocol_version: 5, contrib_api_version: CONTRIB_API_VERSION };
      if (method === "harnix.session.attach") return { session: { session_id: params.session_id }, seq: 7 };
      if (method === "harnix.session.send") return new RpcFailure({ code: -32602, message: "empty message" });
      return {};
    };
    const { client } = makeClient(server);
    client.connect();
    await client.ready();

    const attached = await client.call("harnix.session.attach", { session_id: "S1" });
    expect(attached.seq).toBe(7);
    await expect(client.call("harnix.session.send", { session_id: "S1", message: " " })).rejects.toEqual({
      code: -32602,
      message: "empty message",
    });
    const ids = server.sent.map((f) => f.id);
    expect(new Set(ids).size).toBe(ids.length);
    client.close();
  });

  it("未连接时 call 立即 reject，不排队", async () => {
    const server = new FakeServer();
    const { client } = makeClient(server);
    await expect(client.call("harnix.hello")).rejects.toMatchObject({ message: "not connected" });
  });

  it("通知分发给 onNotification 与带类型的 on；notify 不带 id", async () => {
    const server = new FakeServer();
    const { client } = makeClient(server);
    client.connect();
    await client.ready();

    const all: string[] = [];
    const seqs: number[] = [];
    client.onNotification((method) => all.push(method));
    const off = client.on("harnix.event", (params) => seqs.push(params.seq));
    server.last.push("harnix.event", { session_id: "S1", seq: 1, turn_id: "t", event: { kind: "text_delta", text: "a" } });
    server.last.push("harnix.queue", { session_id: "S1", items: [] });
    off();
    server.last.push("harnix.event", { session_id: "S1", seq: 2, turn_id: "t", event: { kind: "text_delta", text: "b" } });

    expect(all).toEqual(["harnix.event", "harnix.queue", "harnix.event"]);
    expect(seqs).toEqual([1]);

    client.notify("harnix.session.detach", { session_id: "S1" });
    const last = server.sent[server.sent.length - 1]!;
    expect(last).toMatchObject({ method: "harnix.session.detach", params: { session_id: "S1" } });
    expect(last.id).toBeUndefined();
    client.close();
  });

  it("answer 在单双向流上沿同一条连接回去", async () => {
    const server = new FakeServer();
    const { client } = makeClient(server);
    client.connect();
    await client.ready();
    await client.answer("harnix.session.respond", { session_id: "S1", prompt_id: "p1", decision: { type: "permit" } });
    expect(server.sent.at(-1)).toMatchObject({ method: "harnix.session.respond", params: { prompt_id: "p1" } });
    client.close();
  });

  it("版本不符被拒：incompatible，理由保留，不重连", async () => {
    const server = new FakeServer();
    server.answer = () => new RpcFailure({ code: -31001, message: "protocol version 4 is not 5; the server is out of date" });
    const { client, statuses } = makeClient(server);
    client.connect();
    await expect(client.ready()).rejects.toMatchObject({ message: expect.stringContaining("out of date") });
    await settle(5);

    expect(client.status).toBe("incompatible");
    expect(client.detail).toContain("out of date");
    expect(server.sockets).toHaveLength(1);
    expect(statuses).not.toContain("closed");
  });

  it("掉线：挂起的调用被 reject，按退避重连并重新握手", async () => {
    const server = new FakeServer();
    server.answer = (method) => (method === "harnix.handshake" ? { topology: "single_duplex" } : undefined);
    const { client, statuses } = makeClient(server);
    client.connect();
    await client.ready();

    const pending = client.call("harnix.hello");
    server.last.drop();
    await expect(pending).rejects.toMatchObject({ message: "connection closed" });
    expect(client.status).toBe("closed");

    await new Promise((resolve) => setTimeout(resolve, 40)); // 退避是 10ms
    await settle(3);
    expect(server.sockets).toHaveLength(2);
    expect(client.status).toBe("open");
    expect(server.sent.filter((f) => f.method === "harnix.handshake")).toHaveLength(2);
    expect(statuses).toEqual(["connecting", "open", "closed", "connecting", "open"]);
    client.close();
  });

  it("close 之后不再重连", async () => {
    vi.useFakeTimers();
    const server = new FakeServer();
    const { client } = makeClient(server);
    client.connect();
    await vi.runAllTimersAsync();
    expect(client.status).toBe("open");
    client.close();
    await vi.runAllTimersAsync();
    expect(server.sockets).toHaveLength(1);
    expect(client.status).toBe("closed");
  });
});

describe("分离流回退", () => {
  it("握手说拓扑不提供：换分离流，只连一次，调用走 /rpc 与 /respond，帧从 SSE 来", async () => {
    const server = new FakeServer();
    server.answer = () =>
      new RpcFailure({ code: -31001, message: "topology `single_duplex` is not served here; this build offers split_streams" });
    const split = new FakeSplit();
    split.rpc = (method) => (method === "harnix.sessions.list" ? { sessions: [{ session_id: "S1" }] } : { prompt_id: "p1" });
    const { client } = makeClient(server, split);
    client.connect();
    await client.ready();
    await settle(5);

    expect(client.topology).toBe("split_streams");
    // 上游 client.js 在这里会因 onclose 再走一次回退；移植版只握手一次。
    expect(split.requests.filter((r) => r.url.endsWith("/handshake"))).toHaveLength(1);
    expect(split.requests[0]!.body).toMatchObject({ token: "tok en", topology: "split_streams", protocol_version: 5 });
    expect(split.sources.map((s) => new URL(s.url).pathname)).toEqual(["/events/session", "/events/host"]);
    expect(split.sources[0]!.url).toContain("token=cred-1");

    const listed = await client.call("harnix.sessions.list");
    expect(listed.sessions[0]!.session_id).toBe("S1");
    await client.answer("harnix.session.respond", { session_id: "S1", prompt_id: "p1", decision: { type: "permit" } });
    expect(split.requests.map((r) => new URL(r.url).pathname)).toEqual(["/handshake", "/rpc", "/respond"]);

    const seen: unknown[] = [];
    client.on("harnix.queue", (params) => seen.push(params.items));
    split.sources[0]!.push("harnix.queue", { session_id: "S1", items: [{ item_id: "q1", message: "hi" }] });
    expect(seen).toEqual([[{ item_id: "q1", message: "hi" }]]);

    client.notify("harnix.session.detach", { session_id: "S1" });
    expect(split.requests.at(-1)).toMatchObject({ keepalive: true, body: { method: "harnix.session.detach" } });

    split.sources[1]!.fail();
    expect(client.status).toBe("degraded");
    client.close();
    expect(split.sources.every((s) => s.es.closed)).toBe(true);
  });

  it("连接从未打开：去问另一个端点", async () => {
    const server = new FakeServer();
    server.autoOpen = false;
    const split = new FakeSplit();
    const { client } = makeClient(server, split);
    client.connect();
    server.last.drop();
    await client.ready();
    expect(client.topology).toBe("split_streams");
    client.close();
  });

  it("分离流握手也被拒：incompatible，理由取自服务端", async () => {
    const server = new FakeServer();
    server.autoOpen = false;
    const split = new FakeSplit();
    split.handshake = { error: { code: -31001, message: "contribution API version 1 is not 2" } };
    const { client } = makeClient(server, split);
    client.connect();
    server.last.drop();
    await expect(client.ready()).rejects.toMatchObject({ message: "contribution API version 1 is not 2" });
    expect(client.status).toBe("incompatible");
  });

  it("a face that reopens after a drop is caught up on: the client says open again, as after a reconnect", async () => {
    const server = new FakeServer();
    const split = new FakeSplit();
    const { client } = makeClient(server, split, { speaks: ["split_streams"] });
    client.connect();
    await client.ready();
    const seen: string[] = [];
    client.onStatus((status) => seen.push(status));
    split.sources[0]!.fail();
    split.sources[1]!.fail();
    split.sources[0]!.reopen();
    expect(seen).toEqual(["degraded", "degraded"]);
    split.sources[1]!.reopen();
    // Frames sent in the gap reached no stream: whatever listens for "open" attaches and subscribes again.
    expect(seen).toEqual(["degraded", "degraded", "connecting", "open"]);
    expect(split.requests.filter((r) => r.url.endsWith("/handshake"))).toHaveLength(1);
    client.close();
  });

  it("a stream the server refused for good: a new handshake, with the token fetched again", async () => {
    vi.useFakeTimers();
    try {
      const server = new FakeServer();
      const split = new FakeSplit();
      let page = "tok en";
      const { client } = makeClient(server, split, { speaks: ["split_streams"], refreshToken: async () => page });
      client.connect();
      await client.ready();
      // The backend restarted with a new token: the old credential is unknown, and so is the old token.
      page = "new token";
      split.handshake = { ...split.handshake as object, credential: "cred-2" };
      split.sources[1]!.lose();
      expect(client.status).toBe("closed");
      await vi.runAllTimersAsync();
      expect(client.status).toBe("open");
      const handshakes = split.requests.filter((r) => r.url.endsWith("/handshake"));
      expect(handshakes.map((h) => h.body?.token)).toEqual(["tok en", "new token"]);
      expect(split.sources.slice(2).map((s) => s.url)).toEqual([
        expect.stringContaining("token=cred-2"),
        expect.stringContaining("token=cred-2"),
      ]);
      expect(split.sources.slice(0, 2).every((s) => s.es.closed)).toBe(true);
      client.close();
    } finally {
      vi.useRealTimers();
    }
  });

  it("a new handshake the server is not up for yet is tried again; one it refuses is final", async () => {
    vi.useFakeTimers();
    try {
      const server = new FakeServer();
      const split = new FakeSplit();
      const { client } = makeClient(server, split, { speaks: ["split_streams"] });
      client.connect();
      await client.ready();
      split.down = 2;
      split.sources[0]!.lose();
      await vi.runAllTimersAsync();
      expect(client.status).toBe("open");
      expect(split.requests.filter((r) => r.url.endsWith("/handshake"))).toHaveLength(4);

      split.handshake = { error: { code: -31001, message: "protocol version 4 is not 5" } };
      split.sources.at(-1)!.lose();
      await vi.runAllTimersAsync();
      expect(client.status).toBe("incompatible");
      expect(client.detail).toContain("protocol version");
    } finally {
      vi.useRealTimers();
    }
  });

  it("首选分离流时直接走它", async () => {
    const server = new FakeServer();
    const split = new FakeSplit();
    const { client } = makeClient(server, split, { speaks: ["split_streams"] });
    client.connect();
    await client.ready();
    expect(server.sockets).toHaveLength(0);
    expect(client.topology).toBe("split_streams");
    client.close();
  });
});

describe("令牌", () => {
  it("从页面的 meta 读出", () => {
    const doc = {
      querySelector: (selector: string) =>
        selector === 'meta[name="harnix-token"]' ? ({ getAttribute: () => "abc" } as unknown as Element) : null,
    };
    expect(tokenFromDocument(doc)).toBe("abc");
    expect(tokenFromDocument({ querySelector: () => null })).toBe("");
  });
});

describe("服务换了令牌", () => {
  /** 一台会"重启"的假服务端：只认 `token` 这个令牌，别的一律在升级时拒掉（浏览器只看到 onclose）。 */
  function restartable(server: FakeServer) {
    const state = { token: "tok en" };
    server.autoOpen = false;
    const Base = server.WebSocket;
    const WebSocket = class extends Base {
      constructor(url: string) {
        super(url);
        const socket = server.last;
        const given = new URL(url).searchParams.get("token");
        queueMicrotask(() => (given === state.token ? socket.open() : socket.drop()));
      }
    };
    return { state, WebSocket };
  }

  it("带 refreshToken：重连失败时取到新令牌，换上再连，回到 open", async () => {
    const server = new FakeServer();
    const { state, WebSocket } = restartable(server);
    const refresh = vi.fn(async () => state.token);
    const { client } = makeClient(server, undefined, { WebSocket, refreshToken: refresh });
    client.connect();
    await client.ready();
    state.token = "new token";
    server.last.drop();
    await expect.poll(() => client.status, { timeout: 2000 }).toBe("open");
    expect(refresh).toHaveBeenCalledTimes(1);
    expect(new URL(server.last.url).searchParams.get("token")).toBe("new token");
    client.close();
  });

  it("不带 refreshToken：一直用旧令牌，连不回去", async () => {
    const server = new FakeServer();
    const { state, WebSocket } = restartable(server);
    const { client } = makeClient(server, undefined, { WebSocket });
    client.connect();
    await client.ready();
    state.token = "new token";
    server.last.drop();
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(client.status).not.toBe("open");
    expect(server.sockets.length).toBeGreaterThan(2);
    expect(server.sockets.every((s) => new URL(s.url).searchParams.get("token") === "tok en")).toBe(true);
    client.close();
  });

  it("取不到新令牌、连续失败够多次：closed 带 TOKEN_STALE，重连照旧", async () => {
    const server = new FakeServer();
    const { state, WebSocket } = restartable(server);
    const details: (string | undefined)[] = [];
    const { client } = makeClient(server, undefined, { WebSocket, refreshToken: async () => null });
    client.onStatus((_s, detail) => details.push(detail));
    client.connect();
    await client.ready();
    state.token = "new token";
    server.last.drop();
    await expect.poll(() => details.includes(TOKEN_STALE), { timeout: 3000 }).toBe(true);
    client.close();
  });

  it("tokenFromPage 同源取页面、读 meta；不认（401）或连不上时是 null", async () => {
    const page = (status: number, body = "") => async () => new Response(body, { status });
    const html = '<html><head><meta name="harnix-token" content="abc 123"></head></html>';
    expect(await tokenFromPage(BASE, page(200, html))()).toBe("abc 123");
    expect(await tokenFromPage(BASE, page(401))()).toBeNull();
    expect(await tokenFromPage(BASE, async () => Promise.reject(new Error("refused")))()).toBeNull();
  });
});

describe("在途上限", () => {
  /** 一台不自动回答 `slow` 的假服务端：测试按先后一个个回。 */
  function slowServer() {
    const server = new FakeServer();
    server.answer = (method) =>
      method === "harnix.handshake" ? { topology: "single_duplex" } : method === "harnix.hello" ? { limits: { max_in_flight: 3 } } : undefined;
    return server;
  }
  const slow = (server: FakeServer) => server.sent.filter((f) => f.method === "slow");
  const inFlight = (server: FakeServer, answered: Set<number>) => slow(server).filter((f) => !answered.has(f.id!)).length;

  it("满了在本地排队：最多同时送出 maxInFlight 个，全部落定", async () => {
    const server = slowServer();
    const { client } = makeClient(server, undefined, { maxInFlight: 2 });
    client.connect();
    await client.ready();
    const calls = Array.from({ length: 10 }, (_, i) => client.call("slow", { i }));
    const answered = new Set<number>();
    let most = 0;
    while (answered.size < 10) {
      await settle(2);
      most = Math.max(most, inFlight(server, answered));
      const next = slow(server).find((f) => !answered.has(f.id!))!;
      answered.add(next.id!);
      server.last.reply(next.id!, { i: next.params.i });
    }
    expect(most).toBe(2);
    expect((await Promise.all(calls)).map((r) => (r as { i: number }).i)).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
    client.close();
  });

  it("没给 maxInFlight 时照 hello 的 limits.max_in_flight；掉线时排着的也被 reject", async () => {
    const server = slowServer();
    const { client } = makeClient(server);
    client.connect();
    await client.ready();
    await client.call("harnix.hello");
    const calls = Array.from({ length: 5 }, (_, i) => client.call("slow", { i }).catch((e) => e));
    await settle(2);
    expect(slow(server)).toHaveLength(3);
    server.last.drop();
    const outcomes = await Promise.all(calls);
    expect(outcomes.every((e) => (e as { message?: string }).message === "connection closed")).toBe(true);
    client.close();
  });
});

describe("帧上限", () => {
  it("超过 hello 给的 max_frame_bytes 的请求在本地拒绝，不发出；没超的照发", async () => {
    const server = new FakeServer();
    server.answer = (method) =>
      method === "harnix.handshake" ? { topology: "single_duplex" } : method === "harnix.hello" ? { limits: { max_frame_bytes: 200 } } : {};
    const { client } = makeClient(server);
    client.connect();
    await client.ready();
    await client.call("harnix.hello");
    const before = server.sent.length;
    await expect(client.call("big", { text: "x".repeat(500) })).rejects.toMatchObject({
      code: -32600,
      message: expect.stringContaining("the ceiling is 200"),
    });
    await settle(2);
    expect(server.sent).toHaveLength(before);
    await client.call("small", { text: "x" });
    expect(server.sent.filter((f) => f.method === "small")).toHaveLength(1);
    client.close();
  });
});

describe("引擎协议", () => {
  it("hello 里的 engine_protocol 认不出：拒绝并说明，停在 incompatible，不再重连", async () => {
    const server = new FakeServer();
    server.answer = (method) =>
      method === "harnix.handshake" ? { topology: "single_duplex" } : method === "harnix.hello" ? { engine_protocol: 99 } : undefined;
    const { client } = makeClient(server);
    client.connect();
    await client.ready();
    await expect(client.call("harnix.hello")).rejects.toMatchObject({ message: expect.stringContaining("protocol 99") });
    expect(client.status).toBe("incompatible");
    expect(client.detail).toContain("protocol 99");
  });

  it("认得的、没说的照常", () => {
    expect(engineProtocolRefusal({ engine_protocol: ENGINE_PROTOCOLS[0] })).toBeNull();
    expect(engineProtocolRefusal({})).toBeNull();
    expect(engineProtocolRefusal({ engine_protocol: 2 })).toContain("protocol 2");
  });

  it("解析视图：认得的照意思读，认不出的是 other", () => {
    expect(parseSessionEvent({ kind: "text_delta", text: "hi" })).toEqual({ kind: "text", text: "hi" });
    expect(parseSessionEvent({ kind: "tool_result", id: "t1", is_error: true })).toEqual({ kind: "tool_result", toolUseId: "t1", isError: true });
    expect(parseSessionEvent({ kind: "turn_complete", stop_reason: "end_turn" })).toEqual({ kind: "turn_complete", stopReason: "end_turn" });
    const own = { input_tokens: 3, output_tokens: 1 };
    expect(parseSessionEvent({ kind: "turn_complete", usage: own, usage_breakdown: { own, side: {}, delegates: {} } })).toEqual({ kind: "turn_complete", stopReason: null, usage: own, usageBreakdown: { own, side: {}, delegates: {} } });
    expect(parseSessionEvent({ kind: "brand_new" })).toEqual({ kind: "other", raw: "brand_new" });
    expect(parseSessionEvent(null)).toEqual({ kind: "other", raw: "" });
  });
});

describe("带凭据的地址", () => {
  it("一个同源路径带上令牌；没有令牌（启动链接的 cookie）原样", () => {
    const { client } = makeClient(new FakeServer());
    expect(client.withToken("/ext/plugins/ui/pkg/rows.js")).toBe("/ext/plugins/ui/pkg/rows.js?token=tok+en");
    const { client: cookie } = makeClient(new FakeServer(), undefined, { token: "" });
    expect(cookie.withToken("/ext/plugins/ui/pkg/rows.js")).toBe("/ext/plugins/ui/pkg/rows.js");
  });
});
