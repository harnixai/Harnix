import { spawnSync } from "node:child_process";

function sandboxError() {
  const result = spawnSync("/usr/bin/sandbox-exec", ["-p", "(version 1)(allow default)", "/usr/bin/true"],
    { encoding: "utf8", timeout: 5000 });
  if (result.status === 0) return null;
  return result.error?.message || result.stderr?.trim() || "sandbox-exec unavailable";
}

// Keep independent replay rows running after a failure. Paid model runs stop at first failure.
export function execute(runs, run, probe = sandboxError, platform = process.platform) {
  const results = [];
  let sandbox;
  for (const row of runs) {
    const { label, scope, env } = row;
    let reason;
    if (scope && platform !== "darwin") reason = "macOS target required";
    else if (scope === "sandbox") {
      if (sandbox === undefined) sandbox = probe();
      reason = sandbox;
    }
    if (reason) {
      results.push({ label, state: "blocked", reason });
      continue;
    }
    const code = run(row);
    results.push({ label, state: code === 0 ? "passed" : "failed", code });
    if (code !== 0 && env.HARNIX_MODEL === "live") break;
  }
  return results;
}
