/**
 * An Agix plugin that carries host sections (`x-` prefixed, the engine reads none of them), made
 * at test time and installed through the `plugins` extension: what `plugin-sections.spec.ts` and
 * `ui/plugin-flows.spec.ts` share.
 *
 *   [[x-harnix-ui]]   an interface module, read by the `plugins` extension (harnix-ext.md §22.6)
 *   [x-harnix-flows]  a flow pack, read by the flow extension (harnix-ext.md §23): its one flow is
 *                     offered as the plugin's, "Plugin: acme-flows" in the flow space
 *   [x-acme-notes]    a host section nobody here reads: ignored by the engine and by Harnix alike
 */

import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";

import { CONTRIB_API_VERSION } from "@harnix/core/protocol";
import { type Backend, type TestClient, expect } from "@harnix/testkit";

import { type Entries, writeZip } from "./packages-host";

export const PLUGIN = "acme-flows";
/** The flow its pack offers. */
export const PLUGIN_FLOW = "acme-greeting";

const MANIFEST = `[plugin]
name = "${PLUGIN}"
version = "1.0.0"
api_version = "0.1"
description = "A flow pack and an interface module, in host sections"

[[x-harnix-ui]]
point = "tool.row"
module = "rows.js"
api_version = ${CONTRIB_API_VERSION}

[x-harnix-flows]
dir = "pack"

[x-acme-notes]
note = "a section for some other host"
`;

const FLOW = `name: ${PLUGIN_FLOW}
title: A greeting from a plugin
stations:
  - id: sign
    exit: [{kind: confirm}]
`;

const MODULE = `import { jsx } from "react/jsx-runtime";
export function register(registry) {
  registry.register("tool.row", { id: "${PLUGIN}.never", match: () => false, render: () => jsx("div", {}) });
}
`;

/** The plugin's zip, under `dir`. */
export function pluginZip(dir: string): string {
  const entries: Entries = new Map([
    ["plugin.toml", Buffer.from(MANIFEST)],
    ["ui/rows.js", Buffer.from(MODULE)],
    [`pack/flows/${PLUGIN_FLOW}.yaml`, Buffer.from(FLOW)],
  ]);
  const path = join(dir, `${PLUGIN}.zip`);
  writeZip(path, entries);
  return path;
}

/** Upload the zip at `path`, have the engine install it, and switch it on. */
export async function installPlugin(api: TestClient, backend: Backend, path: string): Promise<any> {
  const zip = readFileSync(path);
  const grant = await api.call("plugins.upload", { name: `${PLUGIN}.zip` });
  const uploaded = await fetch(`${backend.url.replace(/\/$/, "")}${grant.url}`, { method: "POST", body: zip });
  expect(uploaded.ok, `upload of ${PLUGIN}`).toBe(true);
  const installed = await api.call("plugins.install", {
    path: grant.path,
    name: PLUGIN,
    version: "1.0.0",
    checksum: createHash("sha256").update(zip).digest("hex"),
  });
  await api.call("plugins.enable", { name: PLUGIN });
  return installed;
}
