// Model settings: the engine's model parameters, the tier each task uses, and a provider's key,
// tiers and models as the settings page reads and writes them.
//
// Every key is one the engine reads (agix/docs/schemas/settings.schema.json). What an endpoint
// serves is asked through `settings.listModels`, and the endpoints here are not there, so what is
// checked is that the asking fails as the engine says, and that nothing about the key comes back
// with it.

import { isDeepStrictEqual } from "node:util";

import { INVALID_PARAMS, REFUSED } from "@harnix/core/protocol";
import { assert, connect, defineSuite, expect, launchFor, startHarnix, test } from "@harnix/testkit";

type Field = { key: string; type: string; section: string; options?: string[]; suggestions?: string[]; tiers: Record<string, unknown>; effective: unknown };

const TASKS = ["main", "subagent", "compact", "memory", "title", "web_search", "web_fetch"];
const TIERS = ["strong", "balanced", "fast"];

/** A provider the tests route to: the engine builds a client for it without calling it. */
const PROVIDER = "test-models";
const CONFIG = { vendor: "openai", api: "openai_chat", base_url: "https://example.invalid/v1", api_key: "sk-secret-value-wxyz", models: ["m-default", "m-other"], tiers: { strong: "m-default" } };

/** One provider's row, as the settings page reads it. */
const row = async (client: { call(method: string, params?: unknown): Promise<any> }, id = PROVIDER) =>
  (await client.call("settings.describe", {})).providers?.providers?.find((p: { id: string }) => p.id === id);

defineSuite("settings-models", { feature: "settings" }, {
  tests: {
    "the model parameters and the tier of each task are described as the engine reads them": async ({ client }) => {
      const described = await client.call("settings.describe", {});
      const field = (key: string): Field => {
        const found = described.fields.find((f: Field) => f.key === key);
        assert(found, `${key} is not described`);
        return found;
      };
      assert(JSON.stringify(field("model.effort").options) === JSON.stringify(["low", "medium", "high", "xhigh", "max"]), JSON.stringify(field("model.effort")));
      assert(field("model.thinking").type === "select", JSON.stringify(field("model.thinking")));
      assert(field("model.max_tokens").type === "number", JSON.stringify(field("model.max_tokens")));
      for (const task of TASKS) {
        const tier = field(`model.tasks.${task}`);
        assert(tier.type === "select" && tier.section === "task-models" && JSON.stringify(tier.options) === JSON.stringify(TIERS), JSON.stringify(tier));
      }
    },

    "a provider's tiers and models are read back as configured": async ({ client }) => {
      await client.call("settings.setProvider", { provider_id: PROVIDER, config: CONFIG });
      try {
        const provider = await row(client);
        assert(provider && provider.tiers?.strong === "m-default" && JSON.stringify(provider.models) === JSON.stringify(["m-default", "m-other"]), JSON.stringify(provider));
      } finally {
        await client.call("settings.setProvider", { provider_id: PROVIDER, delete: true });
      }
    },

    "a task is given a tier, and a tier that does not exist is refused by name": async ({ client }) => {
      const written = await client.call("settings.write", { tier: "global", changes: { "model.tasks.title": "balanced", "model.tasks.compact": "strong" } });
      try {
        const field = (key: string): Field => written.fields.find((f: Field) => f.key === key);
        assert(field("model.tasks.title").tiers.global === "balanced", JSON.stringify(field("model.tasks.title")));
        assert(field("model.tasks.compact").tiers.global === "strong", JSON.stringify(field("model.tasks.compact")));

        const before = await client.call("settings.describe", {});
        const e = await client.refused("settings.write", { tier: "global", changes: { "model.tasks.memory": "huge" } });
        assert(e && e.code === INVALID_PARAMS, `answered ${JSON.stringify(e)}`);
        assert(e.data?.errors?.[0]?.key === "model.tasks.memory", `named ${JSON.stringify(e.data)}`);
        const after = await client.call("settings.describe", {});
        assert(after.revision === before.revision, "a refused tier was written");
      } finally {
        await client.call("settings.write", { tier: "global", changes: { "model.tasks.title": null, "model.tasks.compact": null } });
      }
    },

    "effort, thinking and the output limit are written and given back": async ({ client }) => {
      const changes = { "model.effort": "low", "model.thinking": "off", "model.max_tokens": 16000 };
      const written = await client.call("settings.write", { tier: "global", changes });
      try {
        for (const [key, value] of Object.entries(changes)) {
          const field: Field = written.fields.find((f: Field) => f.key === key);
          assert(field.tiers.global === value && field.effective === value, `${key}: ${JSON.stringify(field)}`);
        }
        const e = await client.refused("settings.write", { tier: "global", changes: { "model.effort": "extreme", "model.thinking": "sometimes" } });
        assert(e && e.code === INVALID_PARAMS, `answered ${JSON.stringify(e)}`);
        const named = (e.data?.errors ?? []).map((x: { key: string }) => x.key).sort();
        assert(JSON.stringify(named) === JSON.stringify(["model.effort", "model.thinking"]), `named ${JSON.stringify(named)}`);
      } finally {
        await client.call("settings.write", { tier: "global", changes: Object.fromEntries(Object.keys(changes).map((k) => [k, null])) });
      }
    },

    "a provider's key is only ever said to be saved, and the variable it may come from by name": async ({ client }) => {
      await client.call("settings.setProvider", { provider_id: PROVIDER, config: { ...CONFIG, api_key_env: "HARNIX_TEST_MODELS_KEY" } });
      try {
        const described = await client.call("settings.describe", {});
        const provider = described.providers?.providers?.find((p: { id: string }) => p.id === PROVIDER);
        assert(provider?.key_saved === true, `read back as ${JSON.stringify(provider)}`);
        assert(provider.api_key_env === "HARNIX_TEST_MODELS_KEY", JSON.stringify(provider));
        // Whether the engine has a key for it, as it says: one is stored.
        assert(provider.credential_present === true, `credential_present: ${JSON.stringify(provider)}`);
        assert(!JSON.stringify(described).includes("sk-secret-value"), "the key came back in the clear");
      } finally {
        await client.call("settings.setProvider", { provider_id: PROVIDER, delete: true });
      }
    },

    "a provider's models are objects with their own limits, and their shape is checked first": async ({ client }) => {
      const models = ["m-default", { id: "m-other", max_output: 4096, context_window: 64000 }];
      await client.call("settings.setProvider", { provider_id: PROVIDER, config: { ...CONFIG, models } });
      try {
        const described = await client.call("settings.describe", {});
        const provider = described.providers?.providers?.find((p: { id: string }) => p.id === PROVIDER);
        assert(isDeepStrictEqual(provider?.models, models), JSON.stringify(provider));
        const e = await client.refused("settings.setProvider", { provider_id: PROVIDER, config: { models: [{ id: "m", max_output: 0 }] } });
        assert(e && e.code === INVALID_PARAMS && /max_output/.test(e.message), `answered ${JSON.stringify(e)}`);
      } finally {
        await client.call("settings.setProvider", { provider_id: PROVIDER, delete: true });
      }
    },

    "an endpoint that cannot be asked for its models says so, and nothing of the key comes back": async ({ client }) => {
      await client.call("settings.setProvider", { provider_id: PROVIDER, config: CONFIG });
      try {
        const e = await client.refused("settings.listModels", { provider: PROVIDER });
        assert(e && e.code !== INVALID_PARAMS, `answered ${JSON.stringify(e)}`);
        assert(!JSON.stringify(e).includes("sk-secret-value"), "the key came back with the failure");
        const unknown = await client.refused("settings.listModels", { provider: "not-configured" });
        assert(unknown && unknown.code === INVALID_PARAMS, `answered ${JSON.stringify(unknown)}`);
        // The engine's own method stays off a device.
        const direct = await client.refused("engine.config.listModels", { provider: PROVIDER });
        assert(direct && direct.code === REFUSED, `answered ${JSON.stringify(direct)}`);
      } finally {
        await client.call("settings.setProvider", { provider_id: PROVIDER, delete: true });
      }
    },

    "a provider's vendor is taken when the engine knows it, and one it does not know is refused": async ({ client }) => {
      await client.call("settings.setProvider", { provider_id: PROVIDER, config: { ...CONFIG, vendor: "deepseek" } });
      try {
        const provider = await row(client);
        assert(provider?.vendor === "deepseek", JSON.stringify(provider));
        const e = await client.refused("settings.setProvider", { provider_id: PROVIDER, config: { vendor: "nowhere" } });
        assert(e && e.code === INVALID_PARAMS && /vendor/.test(e.message), `answered ${JSON.stringify(e)}`);
      } finally {
        await client.call("settings.setProvider", { provider_id: PROVIDER, delete: true });
      }
    },
  },
});

// Whether the engine has a key for a provider is its own word (`credential_present`), from what is
// stored or the variable named. A provider it would have no key for never gets that far: the page's
// write is tried first and one without a key does not route — nor does an engine start with one,
// and a hand edit of the global tier is not read while it runs. So "missing" is the interface's to
// draw should the engine say it; what is checked here is the engine saying "present" for a key taken
// from a variable, and refusing the keyless one.
test("a provider's key from a variable is present as the engine says, and one with no key at all is refused", { tag: ["@feature:settings", "@layer:api"] }, async () => {
  const { api_key: _key, ...keyless } = CONFIG;
  const backend = await startHarnix(launchFor("none", { env: { HARNIX_TEST_MODELS_KEY: "sk-from-the-environment-abcd" } }));
  try {
    const client = await connect(backend);
    const e = await client.refused("settings.setProvider", { provider_id: PROVIDER, config: { ...keyless, api_key_env: "HARNIX_TEST_MODELS_KEY_NOT_SET" } });
    expect(e?.code, JSON.stringify(e)).toBe(INVALID_PARAMS);
    expect(e?.message).toContain("api_key");
    expect(await row(client)).toBeUndefined();
    await client.call("settings.setProvider", { provider_id: PROVIDER, config: { ...keyless, api_key_env: "HARNIX_TEST_MODELS_KEY" } });
    const provider = await row(client);
    expect(provider?.credential_present, JSON.stringify(provider)).toBe(true);
    expect(provider?.api_key_env).toBe("HARNIX_TEST_MODELS_KEY");
    expect(JSON.stringify(provider)).not.toContain("from-the-environment");
    client.close();
  } finally {
    await backend.dispose();
  }
});
