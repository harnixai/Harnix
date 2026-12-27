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
//   --matrix <layer>       the complete api, live or browser layer of scripts/check.sh
//
// Everything else goes to `playwright test` as is.

import { spawnSync } from "node:child_process";
import { dirname } from "node:path";
import { fileURLToPath } from "node:url";

import { plan } from "./plan.mjs";

let runs;
try {
  runs = plan(process.argv.slice(2), process.env);
} catch (error) {
  console.error(error.message);
  process.exit(2);
}
for (const { label, args, env } of runs) {
  if (label) console.log(`── ${label} ──`);
  const output = label ? ["--output", `../../test-results/live/${label}`] : [];
  const result = spawnSync("pnpm", ["exec", "playwright", "test", ...output, ...args], {
    cwd: dirname(fileURLToPath(import.meta.url)),
    env,
    stdio: "inherit",
  });
  if (result.error) console.error(result.error.message);
  if (result.status !== 0) process.exit(result.status ?? 1);
}
