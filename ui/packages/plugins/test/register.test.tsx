/** The @harnix/plugins package is the `plugins` extension's interface: its group and installer of the settings' Extensions section. */

import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render } from "@testing-library/react";
import type { HarnixClient } from "@harnix/core";
import { HarnixUiProvider, Registry, en, type HostApi } from "@harnix/react";

import { extension, register } from "../src/index.tsx";

afterEach(cleanup);

describe("@harnix/plugins", () => {
  it("registers a group and an installer, owned by the extension", async () => {
    const calls: string[] = [];
    const host = {
      call: async (method: string) => {
        calls.push(method);
        return {};
      },
      session: { current: () => null, context: () => null },
      shell: { notice: () => undefined },
      dialogs: { confirm: async () => false },
    } as unknown as HostApi;
    const r = new Registry();
    r.activate(extension, () => register(r, host));
    expect(extension).toBe("plugins");
    expect(r.at("settings.section")).toEqual([]);
    r.activate("settings", () => {
      r.definePoint("settings.extensions.group", { kind: "render" });
      r.definePoint("settings.extensions.installer", { kind: "register" });
    });
    r.settle();
    expect(r.refusals()).toEqual([]);
    const groups = r.list<{ render(): React.ReactNode }>("settings.extensions.group");
    const installers = r.list<{ accepts: string[] }>("settings.extensions.installer");
    expect(groups.map((g) => [g.id, g.owner])).toEqual([["plugins", "plugins"]]);
    expect(installers.map((i) => [i.id, i.owner, i.accepts])).toEqual([["plugins", "plugins", [".zip"]]]);
    // The group draws, and reads what it shows through the host.
    // Not connected: what reads hello waits, the rest draws.
    const client = { status: "closed", detail: undefined, onStatus: () => () => undefined, call: async () => ({}) } as unknown as HarnixClient;
    render(<HarnixUiProvider client={client} strings={en}>{groups[0]!.render()}</HarnixUiProvider>);
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(calls.length).toBeGreaterThan(0);
  });
});
