/** A `.hxext` from this machine: the section's installer of it, the upload, the disclosure in the
 *  store's dialog and only its "Install" installing, and how it went said under the button. */

import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import type { HarnixClient } from "@harnix/core";
import { HarnixUiProvider, Registry, en, type HostApi } from "@harnix/react";

import { extension, register } from "../src/index.tsx";
import { FileInstaller, uploadFile } from "../src/settings.tsx";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const client = { status: "closed", detail: undefined, onStatus: () => () => undefined, call: async () => ({}) } as unknown as HarnixClient;
const wrap = (node: ReactNode) => <HarnixUiProvider client={client} strings={en}>{node}</HarnixUiProvider>;
const settle = () => act(async () => {});

const ASKED = {
  id: "acme.notes",
  version: "0.2.0",
  consent: "required",
  digest: "d1",
  disclosure: { title: "Notes", publisher: "Acme", trust: "trusted", lines: [{ capability: "net", value: "api.acme.test" }] },
};

function fakeHost(answers: Record<string, (params: Record<string, unknown>) => unknown>) {
  const calls: [string, Record<string, unknown>][] = [];
  const notices: string[] = [];
  let dialog: ReactNode = null;
  const host = {
    call: vi.fn(async (method: string, params: Record<string, unknown> = {}) => {
      calls.push([method, params]);
      const answer = answers[method];
      if (!answer) throw new Error(`no ${method}`);
      return answer(params);
    }),
    subscribe: () => () => undefined,
    shell: { notice: (text: string) => void notices.push(text) },
    dialogs: {
      confirm: async () => false,
      open: vi.fn((draw: (close: (r: unknown) => void) => ReactNode) => new Promise((resolve) => (dialog = draw(resolve)))),
    },
  } as unknown as HostApi;
  return { host, calls, notices, dialog: () => dialog };
}

const uploaded = () => vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ path: "/up/abc-notes.hxext" }), { status: 200 })));
const file = () => new File([new Uint8Array([1, 2, 3])], "notes.hxext");

describe("installing a .hxext from a file", () => {
  it("is the Extensions section's installer of .hxext, owned by the extension", () => {
    const { host } = fakeHost({});
    const r = new Registry();
    r.activate(extension, () => register(r, host));
    r.activate("settings", () => {
      r.definePoint("settings.extensions.group", { kind: "render" });
      r.definePoint("settings.extensions.installer", { kind: "register" });
    });
    r.settle();
    expect(r.refusals()).toEqual([]);
    const installers = r.list<{ accepts: string[]; hint?(): string }>("settings.extensions.installer");
    expect(installers.map((i) => [i.id, i.owner, i.accepts])).toEqual([["packages", "packages", [".hxext"]]]);
  });

  it("shows what the agent part of the package can do, line by line", async () => {
    uploaded();
    const asked = {
      ...ASKED,
      disclosure: {
        ...ASKED.disclosure,
        lines: [
          { capability: "agent", value: "main" },
          { capability: "agent_mcp", value: "gh (stdio)" },
          { capability: "agent_hook", value: "tool.around" },
          { capability: "agent_command", value: "go" },
        ],
      },
    };
    const fake = fakeHost({
      "harnix.bulk.upload": () => ({ url: "http://h/bulk/abc", path: "/up/abc-notes.hxext" }),
      "packages.installFile": () => asked,
    });
    render(wrap(<FileInstaller host={fake.host} file={file()} />));
    await settle();
    render(wrap(fake.dialog()));
    const rows = [...screen.getByTestId("package-disclosure").querySelectorAll("li[data-capability]")];
    expect(rows.map((r) => [r.getAttribute("data-capability"), r.querySelector("code")?.textContent])).toEqual([
      ["agent", "main"],
      ["agent_mcp", "gh (stdio)"],
      ["agent_hook", "tool.around"],
      ["agent_command", "go"],
    ]);
  });

  it("uploads it, shows the disclosure, and installs on consent to its digest", async () => {
    uploaded();
    const fake = fakeHost({
      "harnix.bulk.upload": () => ({ url: "http://h/bulk/abc", path: "/up/abc-notes.hxext" }),
      "packages.installFile": (p) => (p.consent === "d1" ? { id: "acme.notes", version: "0.2.0", title: "Notes", trust: "trusted", source: "file" } : ASKED),
    });
    render(wrap(<FileInstaller host={fake.host} file={file()} />));
    await settle();
    expect(fake.calls.slice(0, 2)).toEqual([
      ["harnix.bulk.upload", { name: "notes.hxext", bytes: 3 }],
      ["packages.installFile", { path: "/up/abc-notes.hxext", ask: true }],
    ]);
    expect(screen.getByTestId("package-file-status").dataset.step).toBe("asking");
    // The store's dialog: what it would be granted, and its "Install".
    render(wrap(fake.dialog()));
    expect(screen.getByTestId("package-disclosure").textContent).toContain("api.acme.test");
    await act(async () => fireEvent.click(screen.getByTestId("package-consent")));
    expect(fake.calls.at(-1)).toEqual(["packages.installFile", { path: "/up/abc-notes.hxext", consent: "d1" }]);
    const status = screen.getByTestId("package-file-status");
    expect(status.dataset.step).toBe("installed");
    expect(status.textContent).toContain("Notes 0.2.0");
  });

  it("installs nothing when the dialog is closed, and says a refusal", async () => {
    uploaded();
    const declined = fakeHost({
      "harnix.bulk.upload": () => ({ url: "http://h/bulk/abc", path: "/up/abc-notes.hxext" }),
      "packages.installFile": () => ASKED,
    });
    render(wrap(<FileInstaller host={declined.host} file={file()} />));
    await settle();
    render(wrap(declined.dialog()));
    await act(async () => fireEvent.click(screen.getByText("Cancel")));
    expect(declined.calls.filter(([m]) => m === "packages.installFile")).toHaveLength(1);
    expect(screen.getByTestId("package-file-status").dataset.step).toBe("declined");
    cleanup();

    uploaded();
    const refused = fakeHost({
      "harnix.bulk.upload": () => ({ url: "http://h/bulk/abc", path: "/up/abc-notes.hxext" }),
      "packages.installFile": () => {
        throw new Error("the package is unsigned, and installing an unsigned package from a file needs `[ext.packages] dev = true`");
      },
    });
    render(wrap(<FileInstaller host={refused.host} file={file()} />));
    await settle();
    const status = screen.getByTestId("package-file-status");
    expect(status.dataset.step).toBe("failed");
    expect(status.textContent).toContain("unsigned");
    expect(refused.host.dialogs.open).not.toHaveBeenCalled();
  });

  it("a failure on consent is said where the install is, not as declined", async () => {
    uploaded();
    const fake = fakeHost({
      "harnix.bulk.upload": () => ({ url: "http://h/bulk/abc", path: "/up/abc-notes.hxext" }),
      "packages.installFile": (p) => {
        if (p.consent) throw new Error("an instance named `notes` is there already");
        return ASKED;
      },
    });
    render(wrap(<FileInstaller host={fake.host} file={file()} />));
    await settle();
    render(wrap(fake.dialog()));
    await act(async () => fireEvent.click(screen.getByTestId("package-consent")));
    const status = screen.getByTestId("package-file-status");
    expect(status.dataset.step).toBe("failed");
    expect(status.textContent).toContain("already");
    expect(fake.notices).toEqual([]);
  });

  it("refuses a file over the upload limit before sending it", async () => {
    const fetch = vi.fn();
    vi.stubGlobal("fetch", fetch);
    const { host, calls } = fakeHost({});
    await expect(uploadFile(host, new File([new Uint8Array(10)], "big.hxext"), 4)).rejects.toThrow(/big\.hxext/);
    expect(calls).toEqual([]);
    expect(fetch).not.toHaveBeenCalled();
  });
});
