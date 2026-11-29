// The xforge demo (`examples/xforge/`) and the flow library's sample project its tests run over
// (`crates/flow/tests/fixtures/xforge-textkit/`) are one project laid out for two hosts: the library's
// tests name the project directory `.proj` and the directory of artifacts `xforge`, Harnix names them
// `.harnix` and `harnix` (so the bundle's data is `harnix/xforge/`). File for file, past those names,
// they are the same bytes; the demo has its README and roles besides. A change made to one and not
// the other is a red check, not a demo whose story the tests no longer tell.
//
//   node tests/xforge-example.mjs

import { readFileSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join, relative } from "node:path";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const fixture = join(root, "crates", "flow", "tests", "fixtures", "xforge-textkit");
const example = join(root, "examples", "xforge");

const files = (dir) => {
  const out = [];
  const walk = (d) => {
    for (const e of readdirSync(d, { withFileTypes: true })) {
      const p = join(d, e.name);
      if (e.isDirectory()) {
        if (e.name !== "__pycache__") walk(p);
      } else out.push(relative(dir, p).split("\\").join("/"));
    }
  };
  walk(dir);
  return out.sort();
};

/** Where a fixture's file is in the demo. */
const inExample = (path) =>
  path.startsWith(".proj/")
    ? ".harnix/" + path.slice(".proj/".length)
    : path === "xforge/.gitignore"
      ? "harnix/.gitignore"
      : path.startsWith("xforge/")
        ? "harnix/" + path
        : path;
const ONLY_IN_EXAMPLE = ["README.md", ".harnix/roles.yaml"];

let failed = false;
const fail = (m) => {
  console.log("FAIL:", m);
  failed = true;
};

const want = files(fixture).map(inExample);
const have = files(example);
for (const p of want) if (!have.includes(p)) fail(`examples/xforge/${p} is missing (the fixture has it)`);
for (const p of have) if (!want.includes(p) && !ONLY_IN_EXAMPLE.includes(p)) fail(`examples/xforge/${p} is not in the fixture`);
for (const p of ONLY_IN_EXAMPLE) if (!have.includes(p)) fail(`examples/xforge/${p} is missing`);
for (const p of files(fixture)) {
  const q = inExample(p);
  if (!have.includes(q)) continue;
  if (!readFileSync(join(fixture, p)).equals(readFileSync(join(example, q)))) fail(`examples/xforge/${q} differs from the fixture's ${p}`);
}

if (failed) process.exit(1);
console.log(`ok — examples/xforge and the library's xforge-textkit fixture agree (${want.length} files)`);
