/**
 * An Agix plugin's host sections (harnix-ext.md §6.3): the engine reads none of what is `x-`
 * prefixed, and Harnix reads its own two — `[[x-harnix-ui]]` in the `plugins` extension,
 * `[x-harnix-flows]` in the flow extension. A plugin made at test time carries both and a third,
 * `[x-acme-notes]`, that is nobody's here (`plugin-flows.ts`).
 *
 * Plugin flow packs: the pack's flow is offered among the flows as the plugin's (origin `plugin`,
 * source the plugin's name), read-only, and goes when the plugin is switched off. Read-only is the
 * pack's: the packs are writable (`writable` in `flow.def` says so of the packs, as for a built-in
 * flow), so the flow saved again is an override in the writable layer, over the plugin's and still
 * naming it; the plugin's file is not touched, and deleting the override brings its flow back
 * (embed.en.md §3, "Plugins"). The flow
 * extension asks the engine for its plugins again at most every 5 s when the flows are read, so
 * the cases below wait for the list to follow.
 */

import { readFileSync, rmSync } from "node:fs";
import { join } from "node:path";

import { CONTRIB_API_VERSION } from "@harnix/core/protocol";
import { type Backend, type TestClient, connect, expect, launchFor, scratchDir, sleep, startHarnix, test } from "@harnix/testkit";

import { PLUGIN, PLUGIN_FLOW, installPlugin, pluginZip } from "./plugin-flows";

const PLUGINS = { tag: ["@feature:plugins", "@layer:api"] };
const FLOWS = { tag: ["@feature:flow", "@layer:api"] };

test.describe.configure({ mode: "serial" });

let backend: Backend;
let api: TestClient;
let scratch = "";
let installed: any;

/** `flow.defs` once `ok` holds of it, read again while the flow extension catches up. */
async function defsUntil(ok: (defs: any[]) => boolean, what: string): Promise<any[]> {
  const deadline = Date.now() + 20_000;
  for (;;) {
    const defs = await api.call("flow.defs");
    if (ok(defs)) return defs;
    if (Date.now() > deadline) throw new Error(`flow.defs never ${what}: ${JSON.stringify(defs).slice(0, 600)}`);
    await sleep(250);
  }
}

test.beforeAll(async () => {
  scratch = scratchDir("hx-plugin-sections-");
  backend = await startHarnix(launchFor("replay"));
  const client = await connect(backend);
  try {
    installed = await installPlugin(client, backend, pluginZip(scratch));
  } finally {
    client.close();
  }
});
test.afterAll(async () => {
  await backend?.dispose();
  if (scratch) rmSync(scratch, { recursive: true, force: true });
});
test.beforeEach(async () => {
  api = await connect(backend);
});
test.afterEach(() => api?.close());

test("the engine installs a plugin with host sections and reads none of them", PLUGINS, async () => {
  expect(installed.success, JSON.stringify(installed)).toBe(true);
  // What the engine discloses is its own: nothing of the host sections reaches the model.
  const disclosed = JSON.stringify(installed.disclosure ?? {});
  for (const word of ["x-harnix", "x-acme", "a section for some other host", PLUGIN_FLOW]) expect(disclosed).not.toContain(word);
  const listed = (await api.call("engine.plugin.list")).plugins.find((p: any) => p.name === PLUGIN);
  expect(listed).toMatchObject({ name: PLUGIN, enabled: true });
});

test("[[x-harnix-ui]] is the plugins extension's: its module is offered, and the section nobody reads is not mentioned", PLUGINS, async () => {
  const listed = await api.call("plugins.list");
  const mine = listed.contributes.find((c: any) => c.plugin === PLUGIN);
  expect(mine, JSON.stringify(listed.contributes)).toBeTruthy();
  expect(mine.ui.map((e: any) => [e.point, e.module, e.api_version])).toEqual([["tool.row", "rows.js", CONTRIB_API_VERSION]]);
  expect(mine.inert).toEqual([]);
  expect(JSON.stringify(mine)).not.toContain("x-acme");
  // Owned as `plugin:<name>`, apart from a native extension of the same name.
  expect((await api.call("harnix.ui")).contributions).toContainEqual(expect.objectContaining({ plugin: `plugin:${PLUGIN}`, point: "tool.row" }));
});

test("[x-harnix-flows] is the flow extension's: the pack's flow is offered as the plugin's, read-only", FLOWS, async () => {
  const defs = await defsUntil((d) => d.some((x) => x.name === PLUGIN_FLOW), "listed the plugin's flow");
  expect(defs.find((d) => d.name === PLUGIN_FLOW)).toMatchObject({ origin: "plugin", source: PLUGIN, valid: true, title: "A greeting from a plugin" });
  // The built-in example is still there beside it.
  expect(defs.map((d) => d.name)).toContain("example-review");
  const def = await api.call("flow.def", { name: PLUGIN_FLOW });
  expect(def).toMatchObject({ origin: "plugin", source: PLUGIN, valid: true, writable: true });
  // Saved again, it is an override over the plugin's; the plugin's own file stays as it was.
  const root = (await api.call("engine.plugin.list")).plugins.find((p: any) => p.name === PLUGIN)?.root;
  expect(root, "the engine says where the plugin is").toEqual(expect.any(String));
  const file = join(root, "pack", "flows", `${PLUGIN_FLOW}.yaml`);
  const shipped = readFileSync(file, "utf8");
  const edited = def.yaml.replace("A greeting from a plugin", "A greeting of our own");
  expect((await api.call("flow.save", { yaml: edited })).origin).toBe("override");
  try {
    expect(await api.call("flow.def", { name: PLUGIN_FLOW })).toMatchObject({ origin: "override", source: PLUGIN, def: { title: "A greeting of our own" } });
    expect(readFileSync(file, "utf8")).toBe(shipped);
  } finally {
    await api.call("flow.delete", { name: PLUGIN_FLOW });
  }
  expect(await api.call("flow.def", { name: PLUGIN_FLOW })).toMatchObject({ origin: "plugin", source: PLUGIN, def: { title: "A greeting from a plugin" } });
  // It runs like any other flow: to the confirmation, and finished once confirmed.
  const { run } = await api.call("flow.dry_run.start", { flow: PLUGIN_FLOW });
  expect((await api.call("flow.dry_run.run", { run })).status).toBe("active");
  await api.call("flow.confirm", { run, station: "sign", pass: true });
  expect((await api.call("flow.get", { run })).record.status).toBe("finished");
});

test("switched off, the plugin takes its flow off offer; on again, it is back", FLOWS, async () => {
  await api.call("plugins.disable", { name: PLUGIN });
  await defsUntil((d) => !d.some((x) => x.name === PLUGIN_FLOW), "dropped the plugin's flow");
  await api.call("plugins.enable", { name: PLUGIN });
  await defsUntil((d) => d.some((x) => x.name === PLUGIN_FLOW && x.origin === "plugin"), "offered it again");
});
