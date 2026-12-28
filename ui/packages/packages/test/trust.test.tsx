/** Trusting a publisher from the install dialog, the publishers trusted listed and taken back, the
 *  store's tab when there is no store yet, and the package's own words in both languages. */

import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import type { HarnixClient } from "@harnix/core";
import { HarnixUiProvider, Registry, en, zhCN, type HostApi } from "@harnix/react";

import { extension, register } from "../src/index.tsx";
import { FileInstaller } from "../src/settings.tsx";
import { STRINGS, registerPackagesStrings } from "../src/strings.ts";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const client = { status: "closed", detail: undefined, onStatus: () => () => undefined, call: async () => ({}) } as unknown as HarnixClient;
const wrap = (node: ReactNode) => <HarnixUiProvider client={client} strings={en}>{node}</HarnixUiProvider>;
const settle = () => act(async () => {});

function fakeHost(answers: Record<string, (params: Record<string, unknown>) => unknown>, confirm = true) {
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
      confirm: vi.fn(async () => confirm),
      open: vi.fn((draw: (close: (r: unknown) => void) => ReactNode) => new Promise((resolve) => (dialog = draw(resolve)))),
    },
  } as unknown as HostApi;
  return { host, calls, notices, dialog: () => dialog };
}

/** The Extensions section's group, as the settings package draws it. */
function group(host: HostApi): ReactNode {
  const r = new Registry();
  r.activate(extension, () => register(r, host));
  r.activate("settings", () => {
    r.definePoint("settings.extensions.group", { kind: "render" });
    r.definePoint("settings.extensions.installer", { kind: "register" });
  });
  r.settle();
  return r.list<{ render(): ReactNode }>("settings.extensions.group")[0]!.render();
}

const KEY = "ab".repeat(32);
const OFFERED = {
  id: "acme.notes",
  version: "0.2.0",
  consent: "required",
  digest: "d1",
  disclosure: {
    title: "Notes",
    publisher: "acme",
    trust: "store",
    trust_offer: { publisher: "acme", key: KEY },
    lines: [
      { capability: "prompt", value: "own" },
      { capability: "route", value: "POST /ext/acme.notes/route/hooks/gh" },
    ],
  },
};

const uploaded = () => vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ path: "/up/abc-notes.hxp" }), { status: 200 })));

describe("trusting a publisher from the install dialog", () => {
  it("offers it with the key, installs only once it is ticked, and sends the tick with the consent", async () => {
    registerPackagesStrings(new Registry());
    uploaded();
    const fake = fakeHost({
      "harnix.bulk.upload": () => ({ url: "http://h/bulk/abc", path: "/up/abc-notes.hxp" }),
      "packages.installFile": (p) => (p.consent === "d1" ? { id: "acme.notes", version: "0.2.0", title: "Notes", trust: "store", source: "file" } : OFFERED),
    });
    render(wrap(<FileInstaller host={fake.host} file={new File([new Uint8Array([1])], "notes.hxp")} />));
    await settle();
    render(wrap(fake.dialog()));
    const dialog = screen.getByTestId("package-disclosure");
    // What the disclosure says: a valid signature of a publisher nobody trusts, not the store's word.
    expect(dialog.textContent).toContain("Signed by its publisher, whom nobody here trusts yet");
    expect(screen.getByTestId("package-trust-offer").textContent).toContain(KEY);
    // The two new lines of a disclosure, as sentences with why.
    const lines = [...dialog.querySelectorAll("li[data-capability]")].map((l) => [l.getAttribute("data-capability"), l.textContent]);
    expect(lines[0]![1]).toContain("before the model does");
    expect(lines[1]![1]).toContain("POST /ext/acme.notes/route/hooks/gh");
    expect(lines[1]![1]).toContain("no credential of yours");
    // Not ticked: nothing to install with.
    const install = screen.getByTestId("package-consent") as HTMLButtonElement;
    expect(install.disabled).toBe(true);
    await act(async () => fireEvent.click(screen.getByTestId("package-trust")));
    expect(install.disabled).toBe(false);
    await act(async () => fireEvent.click(install));
    expect(fake.calls.at(-1)).toEqual(["packages.installFile", { path: "/up/abc-notes.hxp", consent: "d1", trust_publisher: true }]);
    expect(screen.getByTestId("package-file-status").dataset.step).toBe("installed");
  });

  it("a package nobody needs to trust a publisher for is installed as it was, with no tick", async () => {
    uploaded();
    const plain = { ...OFFERED, disclosure: { ...OFFERED.disclosure, trust: "trusted", trust_offer: undefined } };
    const fake = fakeHost({
      "harnix.bulk.upload": () => ({ url: "http://h/bulk/abc", path: "/up/abc-notes.hxp" }),
      "packages.installFile": (p) => (p.consent === "d1" ? { id: "acme.notes", version: "0.2.0", trust: "trusted" } : plain),
    });
    render(wrap(<FileInstaller host={fake.host} file={new File([new Uint8Array([1])], "notes.hxp")} />));
    await settle();
    render(wrap(fake.dialog()));
    expect(screen.queryByTestId("package-trust-offer")).toBeNull();
    await act(async () => fireEvent.click(screen.getByTestId("package-consent")));
    expect(fake.calls.at(-1)).toEqual(["packages.installFile", { path: "/up/abc-notes.hxp", consent: "d1" }]);
  });
});

describe("the Extensions section", () => {
  const answers = (extra: Record<string, () => unknown> = {}) => ({
    "packages.list": () => ({ packages: [] }),
    "packages.catalog": () => ({ unavailable: true, store: "https://store.harnix.dev/index.json", packages: [] }),
    "packages.trustedPublishers": () => ({ publishers: [] }),
    ...extra,
  });

  it("binds native access to the disclosed digest and resets full access after authorization", async () => {
    const sha256 = "a".repeat(64);
    const id = "acme.notes";
    const line = { capability: "native", value: `demo persistent read aarch64-apple-darwin ${sha256}` };
    let grants: object[] = [];
    const fake = fakeHost({
      ...answers(),
      "packages.list": () => ({ packages: [{ id, enabled: true, version: "1.0.0", ext: { lines: [line] } }] }),
      "packages.sidecarGrant": (p) => {
        if (p.action === "authorize") grants = [{ ...p, grant: "G" }];
        if (p.action === "revoke") grants = [];
        return { grants, allowUnrestricted: true };
      },
    });
    render(wrap(group(fake.host)));
    await settle();
    const path = screen.getByRole("textbox");
    const full = screen.getByRole("checkbox") as HTMLInputElement;
    expect(full.checked).toBe(false);
    fireEvent.change(path, { target: { value: "relative" } });
    expect((screen.getByTestId("native-authorize") as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(path, { target: { value: "/tmp/proj" } });
    fireEvent.click(full);
    await act(async () => fireEvent.click(screen.getByTestId("native-authorize")));
    expect(fake.calls).toContainEqual(["packages.sidecarGrant", {
      action: "authorize", id, program: "demo", project: "/tmp/proj", sha256, unrestricted: true,
    }]);
    expect(full.checked).toBe(false);
    await act(async () => fireEvent.click(screen.getByTestId("native-revoke")));
    expect(fake.calls).toContainEqual(["packages.sidecarGrant", { action: "revoke", id, grant: "G" }]);
    expect(screen.queryByTestId("native-revoke")).toBeNull();
  });

  it("says the store is coming, not a network failure, when there is no store to reach", async () => {
    const fake = fakeHost(answers());
    render(wrap(group(fake.host)));
    await settle();
    const coming = screen.getByTestId("package-store-coming");
    expect(coming.textContent).toContain("The store is coming soon");
    expect(coming.textContent).toContain("Install an extension from a file");
    expect(screen.queryByTestId("package-offered")).toBeNull();
  });

  it("lists the publishers trusted from the installer with what was installed on it, and takes the trust back after asking", async () => {
    const fake = fakeHost(
      answers({
        "packages.trustedPublishers": () => ({ publishers: [{ publisher: "acme", key: KEY, at_ms: 1_780_000_000_000, packages: ["acme.notes"] }] }),
        "packages.untrustPublisher": () => ({ switched_off: ["acme.notes"] }),
      }),
    );
    render(wrap(group(fake.host)));
    await settle();
    const row = screen.getByTestId("publisher-trusted");
    expect(row.dataset.publisher).toBe("acme");
    expect(row.textContent).toContain("acme.notes");
    await act(async () => fireEvent.click(screen.getByTestId("publisher-revoke")));
    expect((fake.host.dialogs.confirm as ReturnType<typeof vi.fn>).mock.calls[0]![0]).toContain("acme.notes");
    expect(fake.calls.filter(([m]) => m === "packages.untrustPublisher")).toEqual([["packages.untrustPublisher", { publisher: "acme", key: KEY }]]);
    expect(fake.notices.at(-1)).toContain("acme");
  });

  it("does not take the trust back when the person says no", async () => {
    const fake = fakeHost(
      answers({ "packages.trustedPublishers": () => ({ publishers: [{ publisher: "acme", key: KEY, at_ms: 1, packages: [] }] }) }),
      false,
    );
    render(wrap(group(fake.host)));
    await settle();
    await act(async () => fireEvent.click(screen.getByTestId("publisher-revoke")));
    expect(fake.calls.some(([m]) => m === "packages.untrustPublisher")).toBe(false);
  });
});

describe("the package's words", () => {
  it("are the same keys with the same placeholders in both languages, all under the owner", () => {
    expect(Object.keys(STRINGS["zh-CN"]).sort()).toEqual(Object.keys(STRINGS.en).sort());
    const holes = (text: string) => [...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
    for (const key of Object.keys(STRINGS.en)) {
      expect(holes(STRINGS["zh-CN"][key]!), key).toEqual(holes(STRINGS.en[key]!));
      expect(key.startsWith("packages."), key).toBe(true);
      // The shell's own dictionaries do not already say it: a pack adds, it does not rewrite.
      expect(key in en || key in zhCN, key).toBe(false);
    }
  });
});
