/**
 * The new-task dialog's bundles, against a fake host: a bundle picked and started by its name, step
 * by step; its triage's candidates, or the triage taken to a conversation; what will not run in a
 * project that is not trusted.
 */

import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { HostProvider, Registry, setLocale, type HostApi } from "@harnix/react";

import { newTaskDialog } from "../src/NewTask";
import { registerFlowStrings } from "../src/strings";
import type { BundleRow, DefSummary, FlowDef } from "../src/types";

afterEach(cleanup);
setLocale("en");
registerFlowStrings(new Registry());

const settle = () => act(async () => {});

const DEF: FlowDef = { name: "xforge/quick", title: "Quick", bundle: "xforge", stations: [{ id: "lint", exit: [{ kind: "gate", gate: "lint" }] }] };

const BUNDLE: BundleRow = {
  name: "xforge",
  title: "XForge",
  flows: [
    { name: "xforge/quick", title: "Quick" },
    { name: "xforge/solid", title: "Solid" },
  ],
  start: { route: ["quick", "solid"], triage: "xforge/triage" },
};

function fakeHost(answers: Record<string, unknown> = {}) {
  const calls: [string, unknown][] = [];
  const dialogs: ((close: (r: unknown) => void) => unknown)[] = [];
  const host = {
    call: vi.fn(async (method: string, params?: unknown) => {
      calls.push([method, params]);
      const answer = answers[method];
      return typeof answer === "function" ? (answer as (p: unknown) => unknown)(params) : (answer ?? null);
    }),
    subscribe: vi.fn(() => () => {}),
    dialogs: { open: vi.fn(async (render: (close: (r: unknown) => void) => unknown) => void dialogs.push(render)) },
    t: (k: string) => k,
  } as unknown as HostApi;
  return { host, calls, dialogs };
}

const of = (calls: [string, unknown][], method: string) => calls.filter(([m]) => m === method).map(([, p]) => p);

describe("the new-task dialog's bundles", () => {
  const ROOT = "/work/alpha";
  const DEFS: DefSummary[] = [
    { name: "xforge/quick", title: "Quick", digest: "q", origin: "builtin", valid: true, inputs: { type: "object", properties: { size: { type: "integer" } } } },
    { name: "xforge/solid", title: "Solid", digest: "s", origin: "builtin", valid: true, inputs: { type: "object", properties: { risk: { type: "string" } }, required: ["risk"] } },
  ];
  const TRIAGE = { bundle: "xforge", skill: "xforge/triage", text: "Judge by size.", candidates: [{ flow: "xforge/quick", title: "Quick" }, { flow: "xforge/solid", title: "Solid" }] };

  it("starts a bundle by its name, step by step; its triage lists the flows to pick from, or takes it to a conversation", async () => {
    let answer: unknown = { run: null, triage: TRIAGE };
    const fake = fakeHost({
      "flow.defs": DEFS,
      "flow.bundles": [BUNDLE],
      "flow.def": { def: DEF, yaml: "", digest: "q", parts: { gates: { lint: "kind: command\n" } } },
      "flow.start": () => answer,
    });
    const started: [string, string][] = [];
    const triaged: unknown[] = [];
    const close = vi.fn();
    await newTaskDialog(fake.host, "flow", { root: ROOT, runs: () => [], trust: { status: async () => "untrusted" }, onTriage: (tr, draft) => void triaged.push([tr.bundle, draft]) }, (run, flow) => void started.push([run, flow]));
    const page = render(<HostProvider host={fake.host}>{fake.dialogs[0]!(close) as never}</HostProvider>);
    await settle();
    // A flow with a command gate, in a project not trusted.
    expect(page.getByTestId("task-untrusted").textContent).toContain("lint");
    fireEvent.click(page.getByTestId("task-bundle-xforge"));
    expect(page.getByTestId("task-bundle-xforge").getAttribute("aria-pressed")).toBe("true");
    // Every input of its flows, none required.
    expect(page.getByTestId("task-input-size")).toBeTruthy();
    expect(page.getByTestId("task-input-risk").textContent).not.toContain("*");
    expect(page.getByTestId("task-untrusted").textContent).toContain("bundle");
    fireEvent.change(page.getByTestId("task-subject"), { target: { value: "fix it" } });
    fireEvent.click(page.getByTestId("task-step"));
    await act(async () => fireEvent.click(page.getByTestId("task-start")));
    expect(of(fake.calls, "flow.start")[0]).toMatchObject({ flow: "xforge", subject: "fix it", project_root: ROOT, pace: "step" });
    // Nothing started: the triage, in the dialog.
    expect(close).not.toHaveBeenCalled();
    expect(page.getByTestId("task-triage").dataset.bundle).toBe("xforge");
    answer = { run: "r9", flow: "xforge/solid", pace: "step" };
    await act(async () => fireEvent.click(page.getByTestId("task-triage-xforge/solid")));
    expect(of(fake.calls, "flow.start")[1]).toMatchObject({ flow: "xforge/solid", pace: "step", reason: "picked from the triage's candidates in the new-task dialog" });
    expect(close).toHaveBeenCalledWith(true);
    expect(started).toEqual([["r9", "xforge/solid"]]);
    cleanup();

    // Taken to a conversation instead.
    answer = { run: null, triage: TRIAGE };
    const close2 = vi.fn();
    await newTaskDialog(fake.host, "flow", { root: ROOT, runs: () => [], onTriage: (tr, draft) => void triaged.push([tr.bundle, draft]) }, () => undefined);
    const again = render(<HostProvider host={fake.host}>{fake.dialogs[1]!(close2) as never}</HostProvider>);
    await settle();
    fireEvent.click(again.getByTestId("task-bundle-xforge"));
    fireEvent.change(again.getByTestId("task-subject"), { target: { value: "fix it" } });
    await act(async () => fireEvent.click(again.getByTestId("task-start")));
    await act(async () => fireEvent.click(again.getByTestId("task-triage-ask")));
    expect(close2).toHaveBeenCalledWith(null);
    expect(triaged).toEqual([["xforge", { subject: "fix it", inputs: undefined, title: undefined }]]);
  });
  it("lists a bundle whose requirements this application does not meet, says why, and starts nothing", async () => {
    const fake = fakeHost({
      "flow.defs": DEFS,
      "flow.bundles": [{ ...BUNDLE, readable: false, unmet: ["needs flow API 99"] }],
    });
    await newTaskDialog(fake.host, "flow", { root: ROOT, runs: () => [] }, () => undefined);
    const page = render(<HostProvider host={fake.host}>{fake.dialogs[0]!(vi.fn()) as never}</HostProvider>);
    await settle();
    fireEvent.click(page.getByTestId("task-bundle-xforge"));
    expect(page.getByTestId("task-bundle-unmet").textContent).toContain("needs flow API 99");
    fireEvent.change(page.getByTestId("task-subject"), { target: { value: "fix it" } });
    expect((page.getByTestId("task-start") as HTMLButtonElement).disabled).toBe(true);
    expect(of(fake.calls, "flow.start")).toEqual([]);
  });
});
