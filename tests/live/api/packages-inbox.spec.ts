import { rmSync } from "node:fs";
import { connect, expect, scratchDir, test, topology } from "@harnix/testkit";
import { installFile, SHOWCASE_ID as owner, startApps } from "./packages-host";
import { review, reviewApp } from "./inbox-host";

const tags = { tag: ["@feature:packages", "@layer:api"] };
test("a background WASM item survives restart, deduplicates and cannot revive after resolution", tags, async () => {
  const dir = scratchDir("hx-reviews-");
  let backend = await startApps({ profile: 'sandbox = "off"\n' });
  let api = await connect(backend, { topology: topology() });
  const update = (action: string, item: object) => api.call(owner + ".review.update", { action, item });
  const list = async () => (await api.call("packages.inbox.list", {})).items;
  try {
    await installFile(api, { path: reviewApp(dir) });
    await api.refused("packages.inbox.upsert", review);
    await api.refused(owner + ".review.update", { action: "upsert", item: { ...review, space: "another.app" } });
    await api.refused(owner + ".review.update", { action: "upsert", item: { ...review, location: { text: "体".repeat(6000) } } });
    await api.call("harnix.topics.subscribe", { topic: "packages.inbox.changed" });
    await api.call(owner + ".review.queue", review);
    const push = await api.waitFor(f => f.method === "harnix.topic" && f.params.topic === "packages.inbox.changed", { describe: "inbox invalidation" });
    expect(Object.keys(push.params.value)).toEqual(["nonce"]);
    await expect.poll(list).toMatchObject([{ owner, ...review }]);
    expect(await update("upsert", review)).toEqual({ applied: false });
    api.close();
    backend = await backend.restart();
    api = await connect(backend, { topology: topology() });
    expect(await list()).toMatchObject([{ owner, ...review }]);
    expect(await update("list", {})).toMatchObject({ items: [{ owner, ...review }] });
    const [initial] = await list();
    await update("upsert", { ...review, revision: 2, title: "Revised" });
    await api.refused("packages.inbox.open", initial);
    expect(await api.call("packages.inbox.open", (await list())[0])).toMatchObject({ title: "Revised", location: review.location });
    const other = await connect(backend, { topology: topology() });
    try {
      await other.call(owner + ".review.update", { action: "resolve", item: { id: review.id, revision: 3 } });
    } finally { other.close(); }
    expect(await update("upsert", { ...review, revision: 4 })).toEqual({ applied: false });
    expect(await list()).toEqual([]);
    await update("upsert", { ...review, id: "expires", expires_at: Date.now() + 800 });
    await expect.poll(list).toEqual([]);
    await update("upsert", { ...review, id: "withdraw" });
    await update("withdraw", { id: "withdraw", revision: 2 });
    expect(await list()).toEqual([]);
    await update("upsert", { ...review, id: "stop" });
    await api.call("packages.disable", { id: owner });
    expect(await list()).toEqual([]);
    await api.call("packages.uninstall", { id: owner });
    await installFile(api, { path: reviewApp(dir) });
    expect(await list()).toEqual([]);
    await update("upsert", review);
    await api.refused("packages.inbox.open", initial);
  } finally {
    api.close();
    await backend.dispose();
    rmSync(dir, { recursive: true, force: true });
  }
});

test("project trust, run ownership and cancellation restrict app inbox rows", tags, async () => {
  const project = scratchDir("hx-review-project-");
  const backend = await startApps({ profile: 'sandbox = "off"\n' });
  const api = await connect(backend, { topology: topology() });
  try {
    await installFile(api, { path: reviewApp(project) });
    const item = { ...review, project_root: project };
    await api.call("harnix-app.workspaces.create", { path: project, title: "Pending" });
    await api.refused(owner + ".review.update", { action: "upsert", item });
    await api.call("harnix-app.projects.trust", { project_root: project, trusted: true });
    await api.call("flow.save", { yaml: "name: wait-review\nstations: [{id: review, exit: [{kind: confirm}]}]" });
    const input = { flow: "wait-review", subject: "review", project_root: project };
    const foreign = await api.call("flow.start", input);
    await api.refused(owner + ".review.update", { action: "upsert", item: { ...item, run: foreign.run } });
    const { run } = await api.call(owner + ".workflow.call", { target: "flow.start", input });
    await api.call(owner + ".review.update", { action: "upsert", item: { ...item, run } });
    await api.call(owner + ".review.update", { action: "upsert", item: review });
    const list = async () => (await api.call("packages.inbox.list")).items;
    expect(await list()).toHaveLength(2);
    await api.call(owner + ".workflow.call", { target: "flow.cancel", input: { run, reason: "done" } });
    expect(await list()).toHaveLength(1);
    await api.call(owner + ".review.update", { action: "upsert", item: { ...item, id: "private" } });
    const saved = (await list()).find((row: { id: string }) => row.id === "private");
    expect(saved).toBeDefined();
    await api.call("harnix-app.projects.trust", { project_root: project, trusted: false });
    expect(await list()).toMatchObject([{ project_root: null }]);
    await api.refused("packages.inbox.open", saved);
  } finally {
    api.close();
    await backend.dispose();
    rmSync(project, { recursive: true, force: true });
  }
});
