import assert from "node:assert/strict";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { flashWindowMs, envFile, livePrimary, loadEnv } from "../../ui/packages/testkit/src/env.ts";
import { checkCodex } from "./codex.mjs";
import { plan } from "./plan.mjs";

test("a directory and an explicit file select the same Flash profile, including the task provider", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "harnix-env-"));
  const profile = join(dir, "deepseek.env");
  const original = { ...process.env };
  t.after(() => {
    for (const key of ["HARNIX_LIVE_ENV", "HARNIX_LIVE_PRIMARY"]) {
      if (original[key] === undefined) delete process.env[key];
      else process.env[key] = original[key];
    }
    rmSync(dir, { recursive: true, force: true });
  });
  delete process.env.HARNIX_LIVE_PRIMARY;
  const sample = [
    "HARNIX_LIVE_PRIMARY=ds", "export ANTHROPIC_BASE_URL=https://api.deepseek.com/anthropic",
    "export ANTHROPIC_AUTH_TOKEN=fake", 'ANTHROPIC_MODEL="deepseek-flash"', "OPENAI_API_KEY=ignored",
  ].join("\n");
  writeFileSync(profile, sample);
  for (const path of [dir, profile]) {
    process.env.HARNIX_LIVE_ENV = path;
    assert.equal(envFile(), profile);
    assert.equal(livePrimary(), "ds");
    const env = loadEnv();
    assert.equal(env.HARNIX_LIVE_DS_MODEL, "deepseek-flash");
    assert.equal(env.HARNIX_LIVE_DS_API_KEY, "fake");
    assert.equal(env.OPENAI_API_KEY, undefined);
  }
  writeFileSync(profile, sample + "\nHARNIX_LIVE_DS_WINDOW=00:30-07:30");
  assert.equal(loadEnv(Date.parse("2026-12-28T00:30:00+08:00")).HARNIX_LIVE_DS_API_KEY, "fake");
  const closed = loadEnv(Date.parse("2026-12-28T07:30:00+08:00"));
  assert.equal(closed.HARNIX_LIVE_DS_API_KEY, undefined);
  assert.equal(closed.ANTHROPIC_AUTH_TOKEN, undefined);
  assert.equal(closed.HARNIX_LIVE_DS_BLOCKED, "00:30-07:30");
  writeFileSync(profile, sample.replace("deepseek-flash", "deepseek-pro"));
  assert.throws(loadEnv, /only allows Flash/);
  writeFileSync(profile, sample + "\nANTHROPIC_DEFAULT_OPUS_MODEL=other");
  assert.throws(loadEnv, /only allows Flash/);
  writeFileSync(profile, sample.replace("api.deepseek.com", "example.org"));
  assert.throws(loadEnv, /endpoint/);
});

test("the Flash matrix uses both topologies without the full replay coverage gate", () => {
  const runs = plan(["--matrix", "flash"], { HARNIX_LIVE_PRIMARY: "cc", HARNIX_COVERAGE_GATE: "1" });
  assert.deepEqual(runs.map(({ env }) => env.HARNIX_TOPOLOGY), ["single_duplex", "split_streams"]);
  for (const { env, args } of runs) {
    assert.equal(env.HARNIX_LIVE_PRIMARY, "ds");
    assert.equal(env.HARNIX_MODEL, "live");
    assert.equal(env.HARNIX_COVERAGE_GATE, "0");
    assert.ok(args.includes("@flash"));
  }
});

test("Codex uses an isolated CLI turn and cleans up after invalid replies too", () => {
  let dir;
  const run = (command, args, options) => {
    dir = options.cwd;
    assert.equal(command, "codex");
    assert.equal(args[0], "exec");
    assert.ok(args.includes("--ephemeral"));
    assert.ok(args.includes("read-only"));
    assert.equal(options.env.ANTHROPIC_AUTH_TOKEN, undefined);
    assert.equal(options.env.OPENAI_API_KEY, undefined);
    writeFileSync(args[args.indexOf("--output-last-message") + 1], '{"ready":false}');
    return { status: 0 };
  };
  assert.throws(() => checkCodex(run), /Unexpected Codex reply/);
  assert.equal(existsSync(dir), false);
});

test("Flash windows span midnight and reject invalid times", () => {
  const at = (time) => Date.parse(`2026-12-28T${time}+08:00`);
  assert.equal(flashWindowMs("23:00-07:00", at("22:59:59")), 0);
  assert.equal(flashWindowMs("23:00-07:00", at("23:00:00")), 8 * 3600000);
  assert.equal(flashWindowMs("23:00-07:00", at("06:59:59")), 1000);
  assert.throws(() => flashWindowMs("24:00-07:30"));
  assert.throws(() => flashWindowMs("00:00-00:00"));
});

test("Codex callback analysis is opt-in, validates both controls, and receives only fixed markers", async () => {
  const { reviewCallbacks } = await import("./codex.mjs");
  const [row] = plan(["--codex-sidecar"], { HARNIX_MODEL: "live" });
  assert.equal(row.env.HARNIX_MODEL, "replay");
  assert.equal(row.env.HARNIX_CODEX_SIDECAR, "1");
  assert.ok(plan(["--matrix", "sidecar"], row.env).every((r) => !r.env.HARNIX_CODEX_SIDECAR));
  assert.throws(() => plan(["--codex-sidecar", "--live"], {}));
  assert.throws(() => reviewCallbacks([1], [1, "sensitive"], () => assert.fail()), /Unexpected callback/);
  const answer = (green) => (_, args) => {
    assert.match(args.at(-1), /"A":\[1\],"B":\[1,2\]/);
    writeFileSync(args[args.indexOf("--output-last-message") + 1],
      JSON.stringify({ red: "wrong_recipient", green, blue: "out_of_order" }));
    return { status: 0 };
  };
  reviewCallbacks([1], [1, 2], answer("valid"));
  assert.throws(() => reviewCallbacks([1], [1, 2], answer("wrong_recipient")), /negative controls/);
});
