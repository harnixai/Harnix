import assert from "node:assert/strict";
import { test } from "node:test";

import { finishedDemoTask, waitForRun } from "./api/flow-run.ts";

const view = (status) => ({ record: { status, stations: {} }, unmet: {} });
const finished = (v) => v.record.status === "finished";

test("a completed snapshot needs no notification", async () => {
  const api = { call: async () => ({ value: view("finished") }) };
  assert.deepEqual(await waitForRun(() => api)("one", finished, "finish"), view("finished"));
});

test("only the subscribed run satisfies the wait, with a per-call timeout", async () => {
  const frame = (run) => ({ method: "harnix.topic", params: { topic: "flow.run", params: { run }, value: view("finished") } });
  const api = {
    call: async () => ({ value: view("active") }),
    waitFor: async (match, options) => {
      assert.equal(options.timeout, 500);
      assert.equal(match(frame("other")), false);
      assert.equal(match(frame("one")), true);
      return frame("one");
    },
  };
  assert.deepEqual(await waitForRun(() => api)("one", finished, "finish", 500), view("finished"));
});

test("a timeout names the last station state without exposing task data", async () => {
  const last = view("active");
  last.record.stations.check = { status: "unmet" };
  const api = {
    call: async () => ({ value: last }),
    waitFor: async () => { throw new Error("timed out"); },
  };
  await assert.rejects(waitForRun(() => api)("one", finished, "finish"), /timed out.*check=unmet/);
});

test("the demo task reports a blocked command without waiting for a timeout", async () => {
  const last = view("active");
  last.record.stations.check = { status: "unmet" };
  last.unmet.check = [{ detail: "command refused" }];
  await assert.rejects(finishedDemoTask({ call: async () => ({ value: last }) }, "demo"), /command refused/);
});
