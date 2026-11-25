/**
 * The usage ledger (`metrics`, harnix-app.md §10.3) and the diagnostics bundle (settings →
 * diagnostics), as a device calls them: a replayed turn is recorded with no content, read back as
 * totals and tools; the ledger turned off and on, kept another number of days, and cleared. The
 * bundle is one JSON of versions, the extension log and the redacted profile.
 */

import { type Backend, type TestClient, connect, expect, finish, launchFor, startHarnix, test } from "@harnix/testkit";

const TAGS = { tag: ["@feature:shell", "@layer:api"] };

let backend: Backend;
let api: TestClient;

test.beforeAll(async () => {
  backend = await startHarnix(launchFor("replay"));
  api = await connect(backend);
});
test.afterAll(async () => {
  api?.close();
  await backend?.dispose();
});

test("a turn is in the ledger, with no content; the ledger can be kept for other days, turned off and cleared", TAGS, async () => {
  const { session_id } = await api.call("harnix.session.create", { project_root: api.project, options: { recorder: { name: "many-turns" } } });
  try {
    await api.call("harnix.session.attach", { session_id });
    const { turn_id } = await api.call("harnix.session.send", { session_id, message: "Say exactly: fixture ready (ledger)" });
    await api.waitFor((f) => f.method === "harnix.turn_settled" && f.params.turn_id === turn_id, { timeout: 30_000, describe: "the turn to settle" });

    const status = await api.call("metrics.status", {});
    expect(status).toMatchObject({ enabled: true, dropped: 0 });
    expect(status.retention_days).toBeGreaterThan(0);

    // The ledger hears of the turn on its feed: read until it is there.
    const mine = { filter: { session_id }, days: 1 };
    let usage: any;
    for (let i = 0; i < 50; i += 1) {
      usage = await api.call("metrics.usage", mine);
      if (usage.totals?.turns >= 1) break;
      await new Promise((r) => setTimeout(r, 100));
    }
    expect(usage.enabled).toBe(true);
    expect(usage.totals.turns, JSON.stringify(usage)).toBe(1);
    expect(JSON.stringify(usage)).not.toContain("fixture ready");
    const tools = await api.call("metrics.tools", mine);
    expect(Array.isArray(tools.tools)).toBe(true);
    expect((await api.refused("metrics.usage", { days: 0 })).code).toBeLessThan(0);

    // Another number of days, and back to the profile's.
    expect((await api.call("metrics.configure", { retention_days: 7 })).retention_days).toBe(7);
    expect((await api.refused("metrics.configure", { retention_days: 0 })).message).toContain("retention_days");
    const back = await api.call("metrics.configure", { retention_days: null });
    expect(back.retention_days).toBe(status.retention_days);
    expect(back.set.retention_days).toBe(false);

    // Off, nothing more is recorded; on again.
    expect((await api.call("metrics.configure", { enabled: false })).enabled).toBe(false);
    expect((await api.call("metrics.configure", { enabled: null })).enabled).toBe(true);

    const cleared = await api.call("metrics.clear", {});
    expect(cleared.rows).toBeGreaterThanOrEqual(1);
    expect((await api.call("metrics.usage", mine)).totals.turns ?? 0).toBe(0);
  } finally {
    await finish(api, session_id);
  }
});

test("the diagnostics bundle holds versions, the extension log and the profile, its secrets as references", TAGS, async () => {
  const bundle = await api.call("harnix.diagnostics.bundle", {});
  expect(bundle.bundle).toBe(1);
  expect(bundle.generated_at_ms).toBeGreaterThan(0);
  expect(bundle.versions).toBeTruthy();
  expect(Array.isArray(bundle.extension_log) || typeof bundle.extension_log === "object").toBe(true);
  expect(bundle.profile).toBeTruthy();
  expect(JSON.stringify(bundle)).not.toContain(backend.token);
});
