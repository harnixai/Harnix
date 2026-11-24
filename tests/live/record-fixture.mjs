// Record one fixture against a real model.
//
//   node tests/live/record-fixture.mjs app-echo                 # one of api/recorded.ts, as written there
//   node tests/live/record-fixture.mjs calls-a-tool "Use the Bash tool to run: echo hi"
//   node tests/live/record-fixture.mjs --scene code streams-output "…"
//   node tests/live/record-fixture.mjs --check                  # the recordings kept are well formed
//
// Needs `.env`. The recording itself is `record()` in `@harnix/testkit` (ui/packages/testkit/src/record.ts):
// the backend the suites start, in `<STRICT_ROOT>/<name>`, every permission ask permitted, the
// sub-agents' sessions merged in. This file is the command line over it, and what `api/recorded.ts`
// knows of each entry: its backend (the apps binary, a profile, seeded settings) and how it is played
// (a package installed first, asks answered, background tasks waited for). A name not in
// `api/recorded.ts` is recorded from the command line; add it there, with what it was recorded with,
// so it is replayed strictly.

import { record, recordingsCheck, startHarnix } from "@harnix/testkit";

import { RECORDED, backendFor, play } from "./api/recorded.ts";

const argv = process.argv.slice(2);
if (argv.includes("--check")) {
  const problems = recordingsCheck();
  for (const p of problems) console.error(`  ${p}`);
  console.log(problems.length ? `${problems.length} problem(s)` : "recordings ok");
  process.exit(problems.length ? 1 : 0);
}
let scene;
const at = argv.indexOf("--scene");
if (at !== -1) [, scene] = argv.splice(at, 2);
const [name, message] = argv;
const listed = RECORDED.find((r) => r.name === name);
const entry = message ? { name, message, scene: scene ?? "harnix" } : listed;
if (!name || !entry) {
  console.error('usage: node tests/live/record-fixture.mjs <name in api/recorded.ts>\n       node tests/live/record-fixture.mjs [--scene <scene>] <name> "<message>"\n       node tests/live/record-fixture.mjs --check');
  process.exit(2);
}
if (message && listed && message !== listed.message) console.error(`  note: api/recorded.ts has another message for ${name}; replace it there`);

let result;
try {
  result = await record(name, {
    message: entry.message,
    scene: entry.scene,
    backend: (base) => backendFor(entry, base, startHarnix),
    play: (api) => play(api, entry),
  });
} catch (e) {
  console.error(e instanceof Error ? e.message : e);
  process.exit(2);
}
console.log(`  scene=${entry.scene === undefined ? "harnix" : entry.scene ?? "(default)"}  tool_use=${result.toolUses}  text="${result.text}"`);
console.log(`  → tests/live/fixtures/recordings/${name}${result.sessions > 1 ? ` (${result.sessions} sessions)` : ""}`);
