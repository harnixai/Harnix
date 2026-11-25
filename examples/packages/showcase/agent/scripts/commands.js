// `showcase-steps` — a plugin command (RunExt, or `/showcase-steps` in the composer).
// argv is what follows the command's name; it answers from what it carries, and touches nothing.
const STEPS = [
  "echo: say a short text back",
  "count: count one more, kept across calls",
  "board: what the backend holds, its notes and its counter",
];

async function steps(argv, input, ctx) {
  if (argv[0] === "help") return "usage: showcase-steps | showcase-steps step <n>";
  if (argv[0] === "step") {
    const n = Number(argv[1]);
    if (!Number.isInteger(n) || n < 1 || n > STEPS.length) throw new Error(`usage: showcase-steps step <1-${STEPS.length}>`);
    return `showcase-cmd-5b1f step ${n}: ${STEPS[n - 1]}`;
  }
  return `showcase-cmd-5b1f: ${STEPS.map((s, i) => `${i + 1}. ${s}`).join("; ")} (${ctx.plugin.name} ${ctx.plugin.version})`;
}
