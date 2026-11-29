/**
 * The providers a multi-model LIVE test runs on, read from the model environment (`loadEnv` in
 * `@harnix/testkit`: `.env`, else `../Agix/.env`; docs/testing.md, "多模型").
 *
 * Two of them, so a test can tell which one served a call:
 *
 * - `cc`: Claude's own endpoint, a sonnet model (`CLAUDE_BASE_URL`, `CLAUDE_API_KEY`,
 *   `HARNIX_LIVE_CC_MODEL`, else `claude-sonnet-5-5`).
 * - `ds`: DeepSeek's Anthropic-compatible endpoint, a flash model (`ANTHROPIC_BASE_URL`,
 *   `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_MODEL` in the file, kept as `HARNIX_LIVE_DS_*` by `loadEnv`).
 *
 * `mainProvider()` is the main one (`HARNIX_LIVE_PRIMARY`, `cc` by default), the one a live run's
 * engine defaults to; the other is the second provider of a comparison.
 *
 * The key is never written into a setting: `api_key_env` names the variable the backend reads, and
 * a live run hands the backend all of `loadEnv()` (`launchFor`). A provider whose variables are
 * missing is `null`, and a test that needs it skips with the reason rather than failing.
 */

import { type TestClient, expect, livePrimary, loadEnv, sleep, test } from "@harnix/testkit";

export type ProviderId = "ds" | "cc";

/** The main provider (`HARNIX_LIVE_PRIMARY`: `cc` unless it says `ds`), and the second one. */
export const mainProvider = (): ProviderId => livePrimary();
export const secondProvider = (): ProviderId => (mainProvider() === "cc" ? "ds" : "cc");

export interface LiveProvider {
  id: ProviderId;
  /** The provider's settings, as `settings.setProvider` takes them (no key: it is in the environment). */
  config: Record<string, unknown>;
  /** The model the tests ask this provider for. */
  model: string;
}

/** The provider the env names, or why it cannot be had. */
function build(id: ProviderId, env: Record<string, string>): LiveProvider | { missing: string } {
  if (id === "ds") {
    const missing = ["BASE_URL", "API_KEY", "MODEL"].filter((k) => !env[`HARNIX_LIVE_DS_${k}`]);
    if (missing.length) return { missing: `DeepSeek's ${missing.join(", ")} (ANTHROPIC_*) not in the model environment` };
    const model = env.HARNIX_LIVE_DS_MODEL!;
    return {
      id,
      model,
      config: {
        vendor: "deepseek",
        api: "anthropic",
        base_url: env.HARNIX_LIVE_DS_BASE_URL,
        api_key_env: "HARNIX_LIVE_DS_API_KEY",
        models: [model],
        tiers: { strong: model },
      },
    };
  }
  if (!env.CLAUDE_API_KEY) return { missing: "CLAUDE_API_KEY not in the model environment" };
  const model = env.HARNIX_LIVE_CC_MODEL || "claude-sonnet-5-5";
  return {
    id,
    model,
    config: {
      vendor: "anthropic",
      api: "anthropic",
      // Left out for the official endpoint: the engine's own default is that.
      ...(env.CLAUDE_BASE_URL && !/^https?:\/\/api\.anthropic\.com\/?$/.test(env.CLAUDE_BASE_URL) ? { base_url: env.CLAUDE_BASE_URL } : {}),
      api_key_env: "CLAUDE_API_KEY",
      models: [model],
      tiers: { strong: model },
    },
  };
}

/** The two providers; `null` for one whose environment is missing. */
export function liveProviders(env: Record<string, string> = loadEnv()): Record<ProviderId, LiveProvider | null> {
  const pick = (id: ProviderId) => {
    const made = build(id, env);
    return "missing" in made ? null : made;
  };
  return { ds: pick("ds"), cc: pick("cc") };
}

/** The providers named, or the test skipped saying which variable is missing. */
export function requireProviders(ids: ProviderId[]): LiveProvider[] {
  const env = loadEnv();
  return ids.map((id) => {
    const made = build(id, env);
    test.skip("missing" in made, `provider ${id}: ${"missing" in made ? made.missing : ""}`);
    return made as LiveProvider;
  });
}

/**
 * Write these providers into the backend's global settings with `model.order` as given (the first
 * is the default), and wait until the engine lists them all. Skips the test when one's environment
 * is missing. A backend of a test owns its settings, so nothing is put back.
 */
export async function provideModels(
  api: TestClient,
  ids: ProviderId[],
  {
    order = ids,
    keyStored = false,
    reloaded,
  }: {
    order?: ProviderId[];
    keyStored?: boolean;
    /** Filled with every instance a write reloaded (`reloaded_instances`): the ones inheriting `main`'s providers. */
    reloaded?: string[];
  } = {},
): Promise<Record<ProviderId, LiveProvider>> {
  const providers = requireProviders(ids);
  const env = loadEnv();
  for (const p of providers) {
    // `keyStored`: the key goes to the product's key store instead of being named by variable, for
    // an engine that has none of the backend's environment (an extension's own).
    const { api_key_env, ...rest } = p.config;
    const config = keyStored ? { ...rest, api_key: env[api_key_env as string] ?? "" } : p.config;
    const set = await api.call("settings.setProvider", { provider_id: p.id, config });
    reloaded?.push(...(set.reloaded_instances ?? []));
  }
  // `default_provider` moves one to the front; going from the last to the first leaves `order`.
  for (const id of [...order].reverse()) {
    const set = await api.call("settings.setProvider", { provider_id: id, default_provider: id });
    reloaded?.push(...(set.reloaded_instances ?? []));
  }
  const deadline = Date.now() + 15_000;
  for (;;) {
    const listed = ((await api.call("settings.describe", {})).providers?.providers ?? []).map((p: { id: string }) => p.id);
    if (ids.every((id) => listed.includes(id))) break;
    expect(Date.now(), `the engine did not list ${ids.join(", ")}: ${listed.join(", ")}`).toBeLessThan(deadline);
    await sleep(100);
  }
  return Object.fromEntries(providers.map((p) => [p.id, p])) as Record<ProviderId, LiveProvider>;
}

const probed = new Map<ProviderId, Promise<{ ok: true } | { ok: false; reason: string }>>();

/**
 * Whether the provider can be called, asked of its endpoint once per worker (the credentials are
 * the same for every backend): the engine lists the provider's models with its own key, which
 * costs no tokens and fails on a rejected key. An endpoint that does not list models says nothing
 * about the key, so it counts as usable; anything else that fails, with its kind, is the reason.
 * The provider must be configured on `api`'s backend (`provideModels`).
 */
export function probe(api: TestClient, id: ProviderId): Promise<{ ok: true } | { ok: false; reason: string }> {
  let known = probed.get(id);
  if (!known) {
    known = (async () => {
      try {
        await api.call("settings.listModels", { provider: id });
        return { ok: true as const };
      } catch (e: any) {
        // MODELS_UNSUPPORTED: the endpoint does not list models; the key is not in question.
        if (e?.code === -32027) return { ok: true as const };
        const kind = e?.data?.kind ? ` (${e.data.kind})` : "";
        // The message may quote the endpoint; the key is never in it, but keep it short anyway.
        return { ok: false as const, reason: `provider ${id} is not usable${kind}: ${String(e?.message ?? e).slice(0, 160)}` };
      }
    })();
    probed.set(id, known);
  }
  return known;
}

/** Skip the test, with the reason, unless the provider can be called (`probe`). */
export async function requireUsable(api: TestClient, id: ProviderId): Promise<void> {
  const result = await probe(api, id);
  test.skip(!result.ok, result.ok ? "" : result.reason);
}
