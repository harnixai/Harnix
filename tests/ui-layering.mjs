// The interface's layering rules (U1–U6), asserted rather than described.
//
//   U1  the shell's core names no first-party space and imports no first-party UI package
//   U2  a first-party UI package imports only React, `@harnix/react` and `@harnix/core`
//   U3  no package mentions the old private channels (`__client`, `__chain`, `app.client`,
//       `onNotify`, `FRAME_HUB`)
//   U4  the engine's tool names that decide behaviour (the file tools, the command tools) are
//       string literals only in `@harnix/core` (`protocol/tools.ts`); everywhere else asks its predicates
//   U5  `@harnix/core` holds the generated types several packages read (the kernel's, the engine's
//       readers, the packages' and the settings' that the shell and other packages draw), and
//       nothing else: a first-party extension's own types are generated into its own package
//       (`flow/src/generated`, `schedule/src/generated`), and core never imports its package
//   U6  the shell's sources hold no `"observability.` string literal: the shell reads nothing of
//       the observability extension; what it shows of it, the package registers (a follower, a block)
//
// A rule that does not hold yet is in `PENDING`, by rule and file, until the work that makes it
// hold lands. The table can only get shorter: a violation that is not listed fails, and so does
// a listed one that is gone — the list never keeps promising work that is already done.

import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const packages = join(root, "ui", "packages");

// The first-party UI packages: a space or a part of one, each its own package.
const FIRST_PARTY = ["flow", "harnix-app", "settings", "plugins", "devices", "packages", "observability", "schedule", "devtools"];
const SPACE_IDS = ["sessions", "projects", "flow", "harnix-app", "devtools"];
const PRIVATE = ["__client", "__chain", "app.client", "onNotify", "FRAME_HUB"];
// Spelled as a literal in a package's source, a tool name is a second copy of the engine's. A
// literal after a colon is a dictionary's value or a display table's (`Edit: "Update"`), a word
// for people and not the engine's name, so it is left alone.
const TOOL_NAMES = ["Write", "Edit", "MultiEdit", "NotebookEdit", "Bash", "Monitor"];
const TOOL_LITERAL = new RegExp(`(?<!:\\s*)(["'\`])(?:${TOOL_NAMES.join("|")})\\1`);
// What `core/src/protocol/generated` may hold: each read by the shell or by more than one package.
const CORE_GENERATED = ["contract.ts", "readers.ts", "packages.ts", "settings.ts"];
const ALLOWED_IMPORTS = ["react", "react-dom", "react/jsx-runtime", "@harnix/react", "@harnix/core"];

// Violations that exist now, as `<rule> <file>`: none. A rule that stops holding is listed here
// only with the work that makes it hold again. `node tests/ui-layering.mjs --list` prints what is
// violated.
export const PENDING = [];

function files(dir) {
  const out = [];
  for (const name of readdirSync(dir)) {
    if (name === "node_modules" || name === "dist") continue;
    const path = join(dir, name);
    if (statSync(path).isDirectory()) out.push(...files(path));
    else if (/\.(ts|tsx|mjs|js|jsx)$/.test(name)) out.push(path);
  }
  return out;
}

/** Source with its comments blanked: what the code says, not what its prose does. */
function code(text) {
  return text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/[^\n]*/g, "$1");
}

// `import … from "x"`, `export … from "x"`, `import "x"` and `import("x")`: not any `from` or
// `import(` that happens to sit before a string (`t("packages.from", …`), or a name that ends in `import` (`"harnix-app.sessions.import"`).
const IMPORT = /(?<![\w.-])(?:(?:import|export)\b[^;"'`]*?\bfrom\s*|import\s*\(?\s*)["']([^"']+)["']/g;

const imports = (text) =>
  [...text.matchAll(IMPORT)].map((m) => m[1]).filter((spec) => !spec.startsWith("."));

const packageDirs = readdirSync(packages).filter((n) => statSync(join(packages, n)).isDirectory());

export function violations() {
  const found = new Set();
  const add = (rule, file) => found.add(`${rule} ${relative(root, file)}`);
  for (const pkg of packageDirs) {
    const src = join(packages, pkg, "src");
    if (!statSync(src, { throwIfNoEntry: false })?.isDirectory()) continue;
    for (const file of files(src)) {
      const text = code(readFileSync(file, "utf8"));
      if (PRIVATE.some((word) => text.includes(word))) add("U3", file);
      if (pkg !== "core" && TOOL_LITERAL.test(text)) add("U4", file);
      if (pkg === "core") {
        const reachesPackage = imports(text).some((spec) =>
          FIRST_PARTY.some((p) => spec === `@harnix/${p}` || spec.startsWith(`@harnix/${p}/`)),
        );
        if (reachesPackage) add("U5", file);
      }
      if (pkg === "shell") {
        const quoted = SPACE_IDS.some((id) => new RegExp(`(["'\`])${id}\\1`).test(text));
        const firstParty = imports(text).some((spec) => FIRST_PARTY.some((p) => spec === `@harnix/${p}` || spec.startsWith(`@harnix/${p}/`)));
        if (quoted || firstParty) add("U1", file);
      }
      if (pkg === "shell" && /["'`]observability\./.test(text)) add("U6", file);
      if (FIRST_PARTY.includes(pkg) && imports(text).some((spec) => !ALLOWED_IMPORTS.includes(spec))) add("U2", file);
    }
  }
  const generated = join(packages, "core", "src", "protocol", "generated");
  for (const name of statSync(generated, { throwIfNoEntry: false }) ? readdirSync(generated) : []) {
    if (!CORE_GENERATED.includes(name)) add("U5", join(generated, name));
  }
  return [...found].sort();
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const now = violations();
  if (process.argv.includes("--list")) {
    console.log(now.map((v) => `  "${v}",`).join("\n"));
    process.exit(0);
  }
  const unlisted = now.filter((v) => !PENDING.includes(v));
  const stale = PENDING.filter((v) => !now.includes(v));
  for (const v of unlisted) console.error(`ui-layering: ${v} — a violation that is not pending`);
  for (const v of stale) console.error(`ui-layering: ${v} — pending, and no longer violated: remove it from PENDING`);
  if (unlisted.length || stale.length) process.exit(1);
  console.log(`ui-layering: ok (${PENDING.length} pending)`);
}
