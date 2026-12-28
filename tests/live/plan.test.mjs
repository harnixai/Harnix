import assert from "node:assert/strict";
import { test } from "node:test";

import { plan } from "./plan.mjs";

test("replay checks both topologies and repeats just the package suites on process", () => {
  const inherited = { HARNIX_MODEL: "live", HARNIX_CARRIER: "process", HARNIX_COVERAGE_GATE: "1" };
  for (const [layer, project] of [["api", "api"], ["browser", "ui"]]) {
    const runs = plan(["--matrix", layer], inherited);
    const gate = layer === "api" ? "1" : "0";
    assert.deepEqual(runs.map(({ env }) => [env.HARNIX_TOPOLOGY, env.HARNIX_CARRIER, env.HARNIX_COVERAGE_GATE]), [
      ["single_duplex", "wasm", gate],
      ["split_streams", "wasm", gate],
      ["single_duplex", "process", "0"],
    ]);
    for (const { args, env } of runs) {
      assert.deepEqual(args, ["--project", project]);
      assert.equal(env.HARNIX_MODEL, "replay");
    }
  }
});

test("live runs the API on both topologies without a replay gate", () => {
  const runs = plan(["--matrix", "live"], { HARNIX_COVERAGE_GATE: "1" });
  assert.deepEqual(runs.map((r) => r.label), ["api-live-single_duplex-wasm", "api-live-split_streams-wasm"]);
  for (const { env } of runs) assert.equal(env.HARNIX_COVERAGE_GATE, "0");
});

test("single runs keep Playwright options and do not change the shell", () => {
  const shell = { HARNIX_MODEL: "live" };
  const [run] = plan(["--project", "api", "--no-model", "--strict", "--grep", "turn"], shell);
  assert.deepEqual(run.args, ["--project", "api", "--grep", "turn"]);
  assert.deepEqual(run.env, { HARNIX_MODEL: "none", HARNIX_REPLAY_STRICT: "1" });
  assert.equal(shell.HARNIX_MODEL, "live");
});

test("reject typos, missing values and accidental partial matrices", () => {
  for (const args of [["--topology"], ["--topology", "split"], ["--carrier", "proc"], ["--matrix", "ui"],
    ["--matrix", "api", "--grep", "one"]]) assert.throws(() => plan(args, {}));
});
