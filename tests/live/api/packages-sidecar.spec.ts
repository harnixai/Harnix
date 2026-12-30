import { rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { connect, expect, scratchDir, test, topology } from "@harnix/testkit";
import { installFile, installFileRefused, SHOWCASE_ID as id, SHOWCASE_CHATS, startApps } from "./packages-host";
import { reviewCallbacks } from "../codex.mjs";
import { MOCK_PUBLISHER } from "./packages-store";
import { app, tamper, withSidecar } from "./sidecar-host";

const tags = (native: boolean) => ({ tag: ["@feature:packages", "@layer:api", native ? "@native-consent" : "@project-sandbox"] });
test("WASM can operate its own Flow runs, with native execution separately gated", tags(true), async () => {
  const project = scratchDir("hx-flow-");
  const backend = await startApps({ profile: `sandbox = "off"\n[ext.packages.trusted_publishers]\nexample = ["${MOCK_PUBLISHER}"]\n` });
  const api = await connect(backend, { topology: topology() });
  try {
    expect((await installFileRefused(api, { path: app(project, true) }))?.message).toContain("sidecar digest");
    const path = app(project);
    expect((await installFileRefused(api, { path: tamper(project, path) }))?.message).toMatch(/signed|signature/i);
    expect((await api.call("packages.list")).packages).toEqual([]);
    await installFile(api, { path });
    expect(await api.call(`${id}.native.call`, { input: { action: "list" } })).toEqual([]);
    await api.refused(`${id}.native.call`, { input: { action: "open", grant: "fake" } });
    await api.refused("packages.sidecarGrant", { id, action: "authorize", project, program: "demo", sha256: "0".repeat(64), unrestricted: true });
    const flow = (target: string, input: object) => api.call(`${id}.workflow.call`, { target, input });
    await api.call("flow.save", { yaml: "name: app-step\nstations:\n  - id: check\n    exit: [{kind: confirm}]\n" });
    const params = { flow: "app-step", subject: "repo" };
    const other = await api.call("flow.start", params);
    const { run } = await flow("flow.start", params);
    expect((await flow("flow.list", {})).map((r: any) => r.id)).toEqual([run]);
    expect((await flow("flow.get", { run })).record.id).toBe(run);
    for (const target of ["flow.get", "flow.cancel"]) await api.refused(`${id}.workflow.call`, { target, input: { run: other.run } });
    await api.refused(`${id}.workflow.call`, { target: "flow.confirm", input: { run, station: "check" } });
    await flow("flow.cancel", { run, reason: "done" });
    await api.call("flow.cancel", { run: other.run, reason: "done" });
  } finally {
    api.close();
    await backend.dispose();
    rmSync(project, { recursive: true, force: true });
  }
});

for (const preinstall of [false, true]) {
  for (const unrestricted of [true, false]) {
    test(`private native callbacks, unsubscribe and revocation (unrestricted=${unrestricted}, preinstall=${preinstall})`, tags(unrestricted), async () => {
      test.skip(process.platform !== "darwin", "macOS native target");
      await withSidecar(preinstall, unrestricted, async ({ api, project, sha256 }) => {
        expect((await api.call("packages.list")).packages[0]).toMatchObject({ id, enabled: true, source: preinstall ? "preinstall" : "file" });
        // The settings page loads all programs concurrently. Reads must not
        // compete for the installation lock or leave another program disabled.
        const initial = await Promise.all(["demo", "report"].map(() =>
          api.call("packages.sidecarGrant", { id, action: "list" })));
        for (const row of initial) expect(row).toMatchObject({ grants: [], allowUnrestricted: unrestricted });
        const auth = { id, action: "authorize", project, program: "demo", sha256, unrestricted };
        await api.refused("packages.sidecarGrant", { ...auth, sha256: "0".repeat(64) });
        const { grant } = await api.call("packages.sidecarGrant", auth);
        const native = (action: string, args = {}) => api.call(`${id}.native.call`, { input: { action, grant, ...args } });
        const { handle } = await native("open");
        const probe = await native("invoke", { handle, method: "probe" });
        expect(probe).toMatchObject({ state: "done", result: { outside: unrestricted, write: 1, escape: Number(unrestricted) } });
        const { subscription } = await native("subscribe", { handle, event: "tick" });
        const { request } = await native("request", { handle, method: "work" });
        await expect.poll(() => native("status", { handle, request })).toMatchObject({ state: "done", result: 42 });
        await expect.poll(() => api.call(`${id}.native.event`)).toMatchObject({ handle, grant, subscription, event: "tick", seq: 1, params: { n: 1 } });
        expect(await native("unsubscribe", { handle, subscription })).toEqual({ removed: true });
        expect(await native("invoke", { handle, method: "work" })).toMatchObject({ result: 42 });
        expect(await native("status", { handle })).toMatchObject({ seq: 1 });
        await api.call("packages.sidecarGrant", { id, action: "revoke", grant });
        expect(await native("list")).toEqual([]);
        const report = await api.call("packages.sidecarGrant", { ...auth, program: "report" });
        expect(await native("run", { grant: report.grant, method: "report" })).toEqual({ state: "done", result: 42 });
        expect(await native("run", { grant: report.grant, method: "probe" })).toMatchObject({
          state: "done", result: { outside: unrestricted, write: Number(unrestricted), escape: Number(unrestricted) },
        });
        await api.refused(`${id}.native.call`, { input: { action: "status", grant, handle } });
        await api.call("packages.disable", { id });
        expect((await api.call("packages.sidecarGrant", { id, action: "list" })).grants).toEqual([]);
      });
    });
  }
}

for (const unrestricted of [false, true]) {
  test(`two spaces share a native PID and own independent callbacks (unrestricted=${unrestricted})`, tags(unrestricted), async () => {
    test.skip(process.platform !== "darwin", "macOS native target");
    await withSidecar(true, unrestricted, async ({ api, project, sha256 }) => {
      const { grant } = await api.call("packages.sidecarGrant", { id, action: "authorize", program: "demo", sha256, project, unrestricted });
      const watch = (space: string) => api.call(`${id}.native.watch`, { grant, space });
      const events = (space: string) => api.call(`${id}.native.events`, { space });
      const a = await watch(id);
      const b = await watch(SHOWCASE_CHATS);
      expect(a.handle).toEqual(b.handle);
      expect(a.subscription).not.toEqual(b.subscription);
      const { handle } = a;
      const native = (action: string, method?: string) => api.call(`${id}.native.call`, { input: { action, grant, handle, method } });
      const { result: { pid } } = await native("invoke", "probe");
      expect(pid).toBeGreaterThan(0);
      // No RPC triggers this event. The program observes the project change.
      const signal = (marker: number) => writeFileSync(join(project, "signal"), Buffer.from([marker]));
      const message = (subscription: string, marker: number) => ({ subscription, grant, handle, params: { marker, pid } });
      signal(1);
      await expect.poll(() => events(id)).toMatchObject([message(a.subscription, 1)]);
      await expect.poll(() => events(SHOWCASE_CHATS)).toMatchObject([message(b.subscription, 1)]);
      const markers = async (space: string) => (await events(space)).map((event: { params: { marker: number } }) => event.params.marker);
      const board = await markers(id);
      expect(await api.call(`${id}.native.unwatch`, { space: id })).toEqual({ removed: true });
      signal(2);
      await expect.poll(() => events(SHOWCASE_CHATS)).toMatchObject([message(b.subscription, 1), message(b.subscription, 2)]);
      expect(await events(id)).toEqual([]);
      const observed = await markers(SHOWCASE_CHATS);
      expect(await native("status")).toMatchObject({ seq: 3, subscriptions: { [b.subscription]: "changed" }, dropped: 0, deliveryErrors: 0 });
      await native("close");
      const fresh = await watch(SHOWCASE_CHATS);
      expect(fresh.handle).not.toBe(handle);
      await api.refused(`${id}.native.call`, { input: { action: "status", grant, handle } });
      await api.call("packages.sidecarGrant", { id, grant, action: "revoke" });
      expect(await native("list")).toEqual([]);
      const renewed = await api.call("packages.sidecarGrant", { id, action: "authorize", program: "demo", sha256, project, unrestricted });
      const resumed = await api.call(`${id}.native.watch`, { grant: renewed.grant, space: SHOWCASE_CHATS });
      expect(resumed.handle).not.toBe(fresh.handle);
      expect(await events(SHOWCASE_CHATS)).toEqual([]);
      await api.call("packages.sidecarGrant", { id, grant: renewed.grant, action: "revoke" });
      if (unrestricted && process.env.HARNIX_CODEX_SIDECAR === "1") reviewCallbacks(board, observed);
    });
  });
}

test("running helpers stop on replacement and uninstall, cancellation and EOF have distinct results", tags(true), async () => {
  test.skip(process.platform !== "darwin", "macOS native target");
  await withSidecar(false, true, async ({ api, project, sha256 }) => {
    const authorize = () => api.call("packages.sidecarGrant", { id, action: "authorize", program: "demo", sha256, project, unrestricted: true });
    const native = (action: string, params: object) => api.call(`${id}.native.call`, { input: { action, ...params } });
    const launch = async (grant: string) => {
      const { handle } = await native("open", { grant });
      const { result: { pid } } = await native("invoke", { grant, handle, method: "probe" });
      expect(pid).toBeGreaterThan(1);
      return { grant, handle, pid };
    };
    const stopped = async (pid: number) => {
      await expect.poll(() => {
        try { process.kill(pid, 0); return false; }
        catch (e) { return (e as NodeJS.ErrnoException).code === "ESRCH"; }
      }).toBe(true);
    };
    const { grant } = await authorize();
    const first = await launch(grant);
    await native("subscribe", { ...first, event: "changed" });
    writeFileSync(join(project, "signal"), Buffer.from([42]));
    const pending = async () => (await api.call("packages.inbox.list")).items;
    await expect.poll(pending).toMatchObject([{ owner: id, id: "signal", location: { marker: 42 } }]);
    await api.call(id + ".review.update", { action: "resolve", item: { id: "signal", revision: 2 } });
    expect(await pending()).toEqual([]);
    const { request } = await native("request", { ...first, method: "wait" });
    expect(await native("cancel", { ...first, request })).toMatchObject({ state: "cancelled" });
    expect(await native("status", { ...first, request })).toMatchObject({ state: "cancelled" });
    expect(await native("invoke", { ...first, method: "exit" })).toMatchObject({ state: "disconnected" });
    await stopped(first.pid);
    await native("close", first);
    const second = await launch(grant);
    await native("request", { ...second, method: "wait" });
    await installFile(api, { path: app(project), replace: true });
    await stopped(second.pid);
    expect(await native("list", {})).toEqual([]);
    const third = await launch((await authorize()).grant);
    await api.call("packages.uninstall", { id });
    await stopped(third.pid);
    expect((await api.call("packages.sidecarGrant", { action: "list", id })).grants).toEqual([]);
  });
});
