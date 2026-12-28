// A separate CLI probe. The subscription stays with Codex and the test gets only a
// schema-checked reply. Nothing in the checkout (including .env) is sent as input.
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

export function checkCodex(run = spawnSync) {
  const cwd = mkdtempSync(join(tmpdir(), "harnix-codex-"));
  try {
    const schema = join(cwd, "schema.json");
    const result = join(cwd, "result.json");
    writeFileSync(schema, JSON.stringify({
      type: "object", properties: { ready: { type: "boolean" } }, required: ["ready"], additionalProperties: false,
    }));
    const env = Object.fromEntries(Object.entries(process.env).filter(([k]) =>
      /^(HOME|PATH|LANG|TMPDIR|CODEX_HOME|USER|SYSTEMROOT|HTTPS?_PROXY|NO_PROXY)$/i.test(k)));
    const child = run("codex", [
      "exec", "--ephemeral", "--skip-git-repo-check", "--ignore-user-config", "--sandbox", "read-only",
      "--output-schema", schema, "--output-last-message", result,
      "No tools. Reply with a JSON object whose only property is ready, set to true.",
    ], { cwd, env, timeout: 150_000, stdio: ["ignore", "ignore", "pipe"], encoding: "utf8" });
    if (child.error) throw child.error;
    if (child.status !== 0) {
      const reason = /timed out/i.test(child.stderr) ? "connection timed out" : "check codex login status and network access";
      throw new Error(`codex exec exited with ${child.status ?? child.signal}: ${reason}`);
    }
    const reply = JSON.parse(readFileSync(result, "utf8"));
    if (reply?.ready !== true || Object.keys(reply).length !== 1) throw new Error("Unexpected Codex reply");
  } finally {
    rmSync(cwd, { recursive: true, force: true });
  }
}
