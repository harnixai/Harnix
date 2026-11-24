// A flow's command gate, run by the engine: one command line through Bash, under the engine's
// sandbox and permissions, in the directory the host called it in. The flow extension builds the
// line (the run's variables exported, the command in a subshell, its exit status printed last),
// so the line itself exits 0 and Bash hands its output back; it fails only when it is refused or
// runs out of time.
async function command(input, ctx) {
  try {
    const r = await tools.Bash({
      command: input.command,
      timeout_ms: input.timeout_ms,
      description: "a flow's command gate",
    });
    return { stdout: r.stdout, stderr: r.stderr, exit_code: r.exit_code, timed_out: !!r.timed_out };
  } catch (e) {
    const message = String((e && e.message) || e);
    return { error: message, timed_out: /\[timed out after \d+ms\]/.test(message) };
  }
}
