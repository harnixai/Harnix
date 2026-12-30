// `pnpm live` — Playwright Test, with this repository's own flags in front.
//
//   --live                 the model in `.env` instead of the recordings
//   --no-model             nothing model-shaped
//   --topology <t>         what the API suites speak (single_duplex by default)
//   --strict               replayed calls that no longer match their recording fail
//   --carrier <c>          what the package suites run packages on: `wasm` (the default), or
//                          `process`, which runs only the suites that hold on both
//                          (features.mjs, CARRIER_SUITES)
//
//   --matrix <layer>       api, live, browser, inbox, sidecar or flash
//   --codex-sidecar        check real callback traces and two negative controls with Codex
//   --codex                exercise the authenticated CLI separately
//
// Everything else goes to `playwright test` as is.

import { spawnSync } from "node:child_process";
import { dirname } from "node:path";
import { fileURLToPath } from "node:url";

import { checkCodex } from "./codex.mjs";
import { execute } from "./matrix.mjs";
import { plan } from "./plan.mjs";

let runs;
try {
  if (process.argv[2] === "--codex") {
    if (process.argv.length !== 3) throw new Error("--codex takes no additional options");
    checkCodex();
    console.log("Codex non-interactive structured reply passed");
    process.exit(0);
  }
  runs = plan(process.argv.slice(2), process.env);
  if (process.argv[2] === "--codex-sidecar" && process.platform !== "darwin") {
    throw new Error("Codex Sidecar acceptance requires the macOS fixture");
  }
  if (runs.some(({ env }) => env.HARNIX_MODEL === "live")) {
    const { loadEnv } = await import("../../ui/packages/testkit/src/env.ts");
    const profile = loadEnv();
    if (profile.HARNIX_LIVE_DS_BLOCKED && (profile.HARNIX_LIVE_PRIMARY === "ds" || runs.some(({ env }) => env.HARNIX_LIVE_PRIMARY === "ds"))) {
      throw new Error(`DeepSeek LIVE is restricted to ${profile.HARNIX_LIVE_DS_BLOCKED} (Asia/Shanghai)`);
    }
  }
  if (process.argv[2] === "--matrix" && process.argv[3] === "browser") {
    // A browser that cannot start would otherwise fail every test and retry identically.
    const { chromium } = await import("@playwright/test");
    const browser = await chromium.launch();
    await browser.close();
  }
} catch (error) {
  console.error(error.message);
  process.exit(2);
}
const outcomes = execute(runs, ({ label, args, env }) => {
  if (label) console.log(`── ${label} ──`);
  const output = label ? ["--output", `../../test-results/live/${label}`] : [];
  const result = spawnSync("pnpm", ["exec", "playwright", "test", ...output, ...args], {
    cwd: dirname(fileURLToPath(import.meta.url)), env, stdio: "inherit",
  });
  if (result.error) console.error(result.error.message);
  return result.status ?? 1;
});
for (const row of outcomes) {
  if (row.label) console.log(`${row.state.padEnd(8)} ${row.label}${row.reason ? " — " + row.reason : ""}`);
}
process.exitCode = outcomes.find((r) => r.state === "failed")?.code
  ?? (outcomes.some((r) => r.state === "blocked") ? 2 : 0);
