import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import teardown from "./teardown.ts";

test("the API gate needs evidence from this run and combines all its workers", (t) => {
  const outputDir = mkdtempSync(join(tmpdir(), "harnix-coverage-"));
  const dir = join(outputDir, ".api-coverage");
  const config = { projects: [{ name: "api", outputDir }] };
  const previous = process.env.HARNIX_COVERAGE_GATE;
  t.after(() => {
    rmSync(outputDir, { recursive: true, force: true });
    if (previous === undefined) delete process.env.HARNIX_COVERAGE_GATE;
    else process.env.HARNIX_COVERAGE_GATE = previous;
  });
  const report = (id, reachable, called) => {
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, id), JSON.stringify({ reachable, called, errored: [], codes: [] }));
  };
  process.env.HARNIX_COVERAGE_GATE = "0";
  teardown(config);
  process.env.HARNIX_COVERAGE_GATE = "1";
  assert.throws(() => teardown(config), /no worker reported/);
  report("1", [], ["a"]);
  assert.throws(() => teardown(config), /harnix.reachable/);
  report("1", ["a", "b"], ["a"]);
  assert.throws(() => teardown(config), /b is reachable/);
  report("1", ["a", "b"], ["a"]);
  report("2", ["a", "b"], ["b"]);
  teardown(config);
  assert.equal(existsSync(dir), false);
});
