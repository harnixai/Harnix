/** The Extensions section: built-in extensions from hello, groups and installers from other packages. */

import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { HarnixClient } from "@harnix/core";
import { HarnixUiProvider, Registry, en, type HostApi } from "@harnix/react";

import { GROUP, INSTALLER, ExtensionsSection, definePoints } from "../src/extensions.tsx";

afterEach(cleanup);

const hello = {
  extensions: [
    { id: "flow", trust: "origin", carrier: "native", version: "0.4.7", enabled: true },
    { id: "acme.notes", trust: "consent", carrier: "wasm", version: "0.1.0", enabled: true },
  ],
};
const client = { status: "open", detail: undefined, onStatus: () => () => undefined, call: async () => hello } as unknown as HarnixClient;
const notices: string[] = [];
const host = { call: async () => ({}), shell: { notice: (m: string) => notices.push(m) } } as unknown as HostApi;

function setup() {
  const r = new Registry();
  r.activate("settings", () => definePoints(r));
  return r;
}

describe("the Extensions section", () => {
  it("lists the built-in extensions, and puts each package's group in order", async () => {
    const r = setup();
    r.register(GROUP, { id: "b", order: 20, render: () => <div>second</div> }, "packages");
    r.register(GROUP, { id: "a", order: 10, render: () => <div>first</div> }, "plugins");
    render(<HarnixUiProvider client={client} strings={en}><ExtensionsSection host={host} registry={r} /></HarnixUiProvider>);
    await waitFor(() => expect(screen.getAllByTestId("extension-builtin").map((e) => e.dataset.extension)).toEqual(["flow"]));
    expect(screen.getAllByTestId("extensions-group").map((g) => g.dataset.group)).toEqual(["built-in", "a", "b"]);
    // No installer registered: no install button.
    expect(screen.queryByTestId("extension-install")).toBeNull();
  });

  it("names a built-in extension and says what it is for, and says the install hints in one line", async () => {
    const r = setup();
    r.register(INSTALLER, { id: "a", accepts: [".hxext"], hint: () => "First hint.", render: () => null }, "packages");
    r.register(INSTALLER, { id: "b", accepts: [".zip"], hint: () => "Second hint.", render: () => null }, "plugins");
    render(<HarnixUiProvider client={client} strings={en}><ExtensionsSection host={host} registry={r} /></HarnixUiProvider>);
    const row = await screen.findByTestId("extension-builtin");
    expect(row.textContent).toContain("Flows");
    expect(row.textContent).toContain("Flows that run work through stations");
    expect(screen.getAllByTestId("extension-install-hint")).toHaveLength(1);
    expect(screen.getByTestId("extension-install-hint").textContent).toBe("First hint. Second hint.");
  });

  it("hands a picked file to the installer that takes its suffix, and says so when none does", async () => {
    const r = setup();
    r.register(INSTALLER, { id: "zip", accepts: [".zip"], render: (file: File) => <div data-testid="ran">{file.name}</div> }, "plugins");
    const { container } = render(<HarnixUiProvider client={client} strings={en}><ExtensionsSection host={host} registry={r} /></HarnixUiProvider>);
    const input = container.querySelector<HTMLInputElement>('[data-testid="extension-file"]')!;
    fireEvent.change(input, { target: { files: [new File(["x"], "thing.HXEXT")] } });
    expect(notices.length).toBe(1);
    expect(screen.queryByTestId("ran")).toBeNull();
    fireEvent.change(input, { target: { files: [new File(["x"], "demo.ZIP")] } });
    expect(screen.getByTestId("ran").textContent).toBe("demo.ZIP");
  });
});
