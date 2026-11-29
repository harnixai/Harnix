/**
 * The `/` menu lists the engine commands of the instance the open session is on: hello's for
 * `main`, the instance's own (`engine.commands.list` with that instance) for a space's, asked once
 * until a skill changes.
 */

import { renderHook, waitFor } from "@testing-library/react";
import type { Hello } from "@harnix/core";
import { describe, expect, it } from "vitest";

import { registerBuiltins } from "../src/builtins";
import { useCommands } from "../src/commands";
import { scriptedApp } from "./scripted";

const hello = { protocol_version: 1, contrib_api_version: 5, engine: {}, scenes: [], commands: [{ name: "compact", description: "main's" }] } as unknown as Hello;

describe("the / menu's engine commands", () => {
  it("are the open session's instance's", async () => {
    const { app, client } = scriptedApp();
    client.answer = (method, params) =>
      method === "engine.commands.list" && params.instance === "greeter-1" ? { commands: [{ name: "greet", description: "says hello" }, { name: "compact" }] } : {};
    app.set({ hello });
    registerBuiltins(app);

    app.open({ instance: "main", sessionId: "s1" });
    const { result } = renderHook(() => useCommands(app));
    await waitFor(() => expect(result.current.map((c) => c.name)).toEqual(["compact"]));
    expect(client.calls.some((c) => c.method === "engine.commands.list")).toBe(false);

    app.open({ instance: "greeter-1", sessionId: "s2" });
    await waitFor(() => expect(result.current.map((c) => c.name)).toEqual(["greet", "compact"]));
    const asked = client.calls.filter((c) => c.method === "engine.commands.list");
    expect(asked[0]!.params).toEqual({ instance: "greeter-1", space: "sessions" });

    // Asked once; a skill installed asks again.
    await app.commandsOf("greeter-1");
    expect(client.calls.filter((c) => c.method === "engine.commands.list" && c.params.instance === "greeter-1")).toHaveLength(1);
    // What `start` hands every notification to.
    (app as unknown as { handle(method: string, params: Record<string, unknown>): void }).handle("harnix.event", { event: { kind: "skills_changed" } });
    await app.commandsOf("greeter-1");
    expect(client.calls.filter((c) => c.method === "engine.commands.list" && c.params.instance === "greeter-1")).toHaveLength(2);
  });

  it("are none for an instance that cannot be asked, and it is asked again", async () => {
    const { app, client } = scriptedApp();
    client.answer = (method) => {
      if (method === "engine.commands.list") throw new Error("not ready");
      return {};
    };
    app.set({ hello });
    expect(await app.commandsOf("gone")).toEqual([]);
    expect(await app.commandsOf("gone")).toEqual([]);
    expect(client.calls.filter((c) => c.method === "engine.commands.list")).toHaveLength(2);
  });
});
