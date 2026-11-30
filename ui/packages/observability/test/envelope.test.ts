/**
 * What the envelope rows say changed between two requests — the one judgement in the request
 * envelope that is the interface's rather than the recording's.
 */

import { describe, expect, it } from "vitest";
import { Registry, type FollowHandle } from "@harnix/react";

import { register } from "../src/index";
import { change, type Header } from "../src/envelope.tsx";
import { scripted } from "./host";


const base: Header = {
  model: "m",
  max_tokens: 100,
  system: [{ role: "system", text: "you are" }],
  tools: [{ name: "Bash", source: "builtin" }],
};

describe("envelope changes", () => {
  it("calls the first one initial", () => {
    expect(change(null, base)).toBe("initial");
  });
  it("tells system, tools, both, and the call configuration apart", () => {
    expect(change(base, { ...base, system: [{ role: "system", text: "you were" }] })).toBe("prompt");
    expect(change(base, { ...base, tools: [] })).toBe("tools");
    expect(change(base, { ...base, system: [], tools: [] })).toBe("promptAndTools");
    expect(change(base, { ...base, model: "fallback" })).toBe("config");
  });
});

const tick = () => new Promise((r) => setTimeout(r, 0));

describe("the envelope follower", () => {
  it("is registered with the flow row and the details page, and reads each new envelope into the flow once", async () => {
    const r = new Registry();
    const headers: Header[] = [base];
    const s = scripted((method) => (method === "observability.calls" ? { headers } : new Error("no")));
    register(r, s.host);
    expect(r.at("conversation.follower").map((f) => f.id)).toEqual(["observability.request"]);
    expect(r.at("flow.block").map((f) => f.id)).toContain("observability.request");
    expect(r.at("details.panel").map((f) => f.id)).toContain("observability.request");

    const inserted: { type: string; data: { change: string } }[] = [];
    const handle: FollowHandle = {
      instance: "main",
      sessionId: "s1",
      insert: (type, data) => (inserted.push({ type, data: data as { change: string } }), true),
      subscribe: () => () => undefined,
      isLoading: () => false,
    };
    const stop = r.at("conversation.follower")[0]!.follow(handle);
    await tick();
    expect(inserted.map((i) => [i.type, i.data.change])).toEqual([["request", "initial"]]);
    expect(s.calls[0]).toMatchObject({ method: "observability.calls", params: { instance: "main", session_id: "s1" } });

    // A turn ends with a changed envelope: only the new one goes in.
    headers.push({ ...base, model: "fallback" });
    s.event("s1", { kind: "turn_complete" });
    await tick();
    expect(inserted.map((i) => i.data.change)).toEqual(["initial", "config"]);
    stop();
    s.event("s1", { kind: "turn_complete" });
    await tick();
    expect(inserted).toHaveLength(2);
  });
});

describe("the envelope row in the flow", () => {
  const block = { key: 1, kind: "custom", type: "request", data: {} } as never;
  const claims = (extensions: { id: string; enabled: boolean }[]) => {
    const r = new Registry();
    const s = scripted(() => ({}));
    (s.host as { extensions?: unknown }).extensions = { list: () => extensions, onChange: () => () => undefined };
    register(r, s.host);
    return r.at("flow.block").find((f) => f.id === "observability.request")!.match(block);
  };
  it("is claimed only in developer mode", () => {
    expect(claims([])).toBe(false);
    expect(claims([{ id: "devtools", enabled: false }])).toBe(false);
    expect(claims([{ id: "devtools", enabled: true }])).toBe(true);
  });
});
