import { readFileSync } from "node:fs";
import { join } from "node:path";

import { INVALID_PARAMS } from "@harnix/core/protocol";
import { ROOT, expect, hasModel, livePrimary, loadEnv, test } from "@harnix/testkit";

const tags = { tag: ["@feature:sessions", "@layer:api", "@flash"] };
const schema = {
  type: "object",
  properties: { ready: { type: "boolean" } },
  required: ["ready"],
  additionalProperties: false,
};

test("the running engine matches the checkout and exposes Harnix's optional modules", tags, async ({ api }) => {
  const manifest = readFileSync(join(ROOT, "agix", "Cargo.toml"), "utf8");
  const version = /^version\s*=\s*"([^"]+)"/m.exec(manifest)?.[1];
  expect(version).toBeTruthy();
  const { versions } = await api.call("harnix.diagnostics");
  expect(versions.agix.version).toBe(version);
  expect(versions.agix.modules).toEqual(expect.arrayContaining([
    "agents", "mcp", "skills", "scripts", "plugin-packages", "schedule", "watch",
    "admin-rpc", "history-archive", "coding-tools", "telemetry", "hooks", "memory", "permissions",
  ]));
  expect(versions.agix.capabilities).toEqual(expect.arrayContaining([
    "session_settings", "provider_tiers", "task_output_offsets", "agent_token_budget", "exec_readable",
  ]));
});

test("invalid output schemas are refused before a valid session can start", tags, async ({ api }) => {
  const create = (output_schema: unknown) => ({ project_root: api.project, options: { output_schema } });
  const error = await api.refused("harnix.session.create", create({ type: "invalid" }));
  expect(error?.code).toBe(INVALID_PARAMS);
  expect(error?.message).toContain("output_schema");
  const { session_id } = await api.call("harnix.session.create", create(schema));
  await api.call("harnix.session.delete", { session_id });
});

test("DeepSeek Flash returns a schema-checked result on the settled turn", tags, async ({ api, mode }) => {
  test.skip(mode !== "live" || livePrimary() !== "ds", "requires the Flash LIVE profile");
  const env = loadEnv();
  expect(hasModel(env)).toBe(true);
  const model = env.HARNIX_LIVE_DS_MODEL;
  expect(model).toMatch(/^deepseek-(?:v4-)?flash$/);
  expect((await api.call("harnix.hello")).engine.model).toBe(model);
  const { session_id } = await api.call("harnix.session.create", {
    scene: "harnix", project_root: api.project, options: { output_schema: schema, model },
  });
  try {
    await api.call("harnix.session.attach", { session_id });
    const { turn_id } = await api.call("harnix.session.send", {
      session_id, message: 'Call StructuredOutput with {"ready":true}. Use no other tools.',
    });
    const { params } = await api.waitFor(
      (f) => f.method === "harnix.turn_settled" && f.params.turn_id === turn_id && f.params.session_id === session_id,
      { timeout: 120_000, describe: "Flash structured turn" },
    );
    expect(params.error?.code).toBeUndefined();
    expect(params.outcome.structured_output).toEqual({ ready: true });
    expect(params.outcome.usage).toBeTruthy();
  } finally {
    await api.call("harnix.session.delete", { session_id });
  }
});
