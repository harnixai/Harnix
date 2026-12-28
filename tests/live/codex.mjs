// A separate CLI probe. The subscription stays with Codex and the test gets only a
// schema-checked reply. Nothing in the checkout (including .env) is sent as input.
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

function turn(run, properties, prompt) {
  const cwd = mkdtempSync(join(tmpdir(), "harnix-codex-"));
  try {
    const schema = join(cwd, "schema.json");
    const result = join(cwd, "result.json");
    writeFileSync(schema, JSON.stringify({
      type: "object", properties, required: Object.keys(properties), additionalProperties: false,
    }));
    const env = Object.fromEntries(Object.entries(process.env).filter(([k]) =>
      /^(HOME|PATH|LANG|TMPDIR|CODEX_HOME|USER|SYSTEMROOT|HTTPS?_PROXY|NO_PROXY)$/i.test(k)));
    const child = run("codex", [
      "exec", "--ephemeral", "--skip-git-repo-check", "--ignore-user-config", "--sandbox", "read-only",
      "--output-schema", schema, "--output-last-message", result,
      prompt,
    ], { cwd, env, timeout: 150_000, stdio: ["ignore", "ignore", "pipe"], encoding: "utf8" });
    if (child.error) throw child.error;
    if (child.status !== 0) {
      const reason = /timed out/i.test(child.stderr) ? "connection timed out" : "check codex login status and network access";
      throw new Error(`codex exec exited with ${child.status ?? child.signal}: ${reason}`);
    }
    return JSON.parse(readFileSync(result, "utf8"));
  } finally {
    rmSync(cwd, { recursive: true, force: true });
  }
}

export function checkCodex(run = spawnSync) {
  const reply = turn(run, { ready: { type: "boolean" } },
    "No tools. Reply with a JSON object whose only property is ready, set to true.");
  if (reply?.ready !== true || Object.keys(reply).length !== 1) throw new Error("Unexpected Codex reply");
}

// Only the two numeric test markers leave the test process. Never send host paths,
// program output, subscription IDs, or the contents of the project.
export function reviewCallbacks(board, markers, run = spawnSync) {
  if (!Array.isArray(board) || board.length !== 1 || board[0] !== 1 || !Array.isArray(markers) || markers.length !== 2 || markers[0] !== 1 || markers[1] !== 2) {
    throw new Error("Unexpected callback markers");
  }
  const [first, second] = markers;
  const cases = {
    red: { A: [first, second], B: [first] },
    green: { A: [board[0]], B: [first, second] },
    blue: { A: [first], B: [second, first] },
  };
  const verdict = { type: "string", enum: ["valid", "wrong_recipient", "out_of_order"] };
  const answer = turn(run, { red: verdict, green: verdict, blue: verdict },
    "No tools. Classify each independent callback trace. A and B both subscribed before marker 1. " +
    "A unsubscribed immediately after 1, then marker 2 occurred. Delivery must be exactly once and ordered. " +
    "Use wrong_recipient if the recipients are incorrect, out_of_order if only order is incorrect, otherwise valid. " +
    JSON.stringify(cases));
  if (answer?.red !== "wrong_recipient" || answer.green !== "valid" || answer.blue !== "out_of_order") {
    throw new Error("Codex did not distinguish the actual delivery from both negative controls");
  }
}
