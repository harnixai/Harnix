/**
 * Where things are, and what this machine can reach.
 */

import { readFileSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

/** The Harnix checkout: four levels above this file. */
export const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "..");

/** Recorded model calls, replayed by position (testing.md §6). */
export const RECORDINGS = join(ROOT, "tests", "live", "fixtures", "recordings");

/**
 * Where a backend's directory and a suite's own scratch go: `<checkout>/target/live/`, not the
 * system's temporary directory. On macOS that is `/var/folders/…/T`, which the engine's sessions
 * may write, and the engine leaves out a skill directory under a root its sessions write: every
 * package's skills would be missing (harnix-ext-package.md §5). A backend under it runs with
 * git's ceiling there (`GIT_CEILING_DIRECTORIES`), so the engine does not take the checkout for
 * its project's repository.
 */
export const SCRATCH_ROOT = join(ROOT, "target", "live");

/**
 * Where a backend runs whose model requests have to be byte for byte the recorded ones: the
 * prompt names the directories the engine works in (the project, the memory, the scratchpad),
 * so a recording made in a temporary directory matches nothing but itself. `record-fixture.mjs`
 * records in `<STRICT_ROOT>/<recording>` and the strict suite replays there
 * (`LaunchOptions.fixedScratch`). The prompt also names the operating system: these replay
 * strictly only where they were recorded, on macOS.
 */
export const STRICT_ROOT = "/tmp/harnix-fixture";

/** A file's `KEY=value` lines, read the way a shell would. */
function readEnvFile(path: string): Record<string, string> {
  const env: Record<string, string> = {};
  for (const line of readFileSync(path, "utf8").split("\n")) {
    const match = line.match(/^\s*(?:export\s+)?([A-Z_][A-Z0-9_]*)\s*=\s*(.*)\s*$/);
    if (!match) continue;
    env[match[1]!] = match[2]!.trim().replace(/^["']|["']$/g, "");
  }
  return env;
}

const hasKeys = (env: Record<string, string>) => Boolean(env.ANTHROPIC_AUTH_TOKEN || env.ANTHROPIC_API_KEY || env.CLAUDE_API_KEY);

/** A checkout can keep several local profiles under .env/ or use a single legacy file. */
function profileFile(path: string): string | null {
  const profile = statSync(path, { throwIfNoEntry: false })?.isDirectory() ? join(path, "deepseek.env") : path;
  return statSync(profile, { throwIfNoEntry: false })?.isFile() ? profile : null;
}

export function envFile(): string | null {
  if (process.env.HARNIX_LIVE_ENV) return profileFile(process.env.HARNIX_LIVE_ENV);
  const own = profileFile(join(ROOT, ".env"));
  if (own && hasKeys(readEnvFile(own))) return own;
  return profileFile(join(ROOT, "..", "Agix", ".env")) ?? own;
}

export function livePrimary(file?: Record<string, string>): "cc" | "ds" {
  const path = file ? null : envFile();
  const primary = process.env.HARNIX_LIVE_PRIMARY ?? (file ?? (path ? readEnvFile(path) : {})).HARNIX_LIVE_PRIMARY;
  return primary === "ds" ? "ds" : "cc";
}

/** Milliseconds left in the configured Beijing-time window. The end is exclusive. */
export function flashWindowMs(window: string, now = Date.now()): number {
  const match = /^([01]\d|2[0-3]):([0-5]\d)-([01]\d|2[0-3]):([0-5]\d)$/.exec(window);
  if (!match) throw new Error("HARNIX_LIVE_DS_WINDOW expects HH:mm-HH:mm (Asia/Shanghai)");
  const [h1, m1, h2, m2] = match.slice(1).map(Number) as [number, number, number, number];
  const day = 86_400_000;
  const start = (h1 * 60 + m1) * 60_000;
  const end = (h2 * 60 + m2) * 60_000;
  if (start === end) throw new Error("DeepSeek window must have different start and end times");
  const elapsed = (now + 8 * 3_600_000 - start + day) % day;
  return Math.max(0, (end - start + day) % day - elapsed);
}

/**
 * The environment a backend with a model is started with: the `ANTHROPIC_*`, `CLAUDE_*` and
 * `HARNIX_*` variables of `envFile()`, with the
 * engine's default provider (`ANTHROPIC_BASE_URL`, `ANTHROPIC_API_KEY` / `ANTHROPIC_AUTH_TOKEN`)
 * made the main one's (`livePrimary`):
 *
 * - `cc`: Claude's endpoint, `CLAUDE_BASE_URL` (none for the official one) and `CLAUDE_API_KEY`;
 *   the engine asks it for its own default model, a Sonnet.
 * - `ds`: DeepSeek's, as the file has it.
 *
 * DeepSeek's variables are also kept as `HARNIX_LIVE_DS_BASE_URL`, `HARNIX_LIVE_DS_API_KEY`,
 * `HARNIX_LIVE_DS_MODEL`, whichever is the main one, so a test can configure it as a second
 * provider (`tests/live/api/models.ts`); Claude's stay `CLAUDE_*`.
 *
 * Tests that need a model are skipped without one rather than failed: a missing credential is a
 * fact about the machine, and turning it into a red test trains people to ignore red tests.
 */
export function loadEnv(now = Date.now()): Record<string, string> {
  const path = envFile();
  if (!path) return {};
  // The model's variables and Harnix's own only: a file shared with another checkout (`../Agix/.env`)
  // may hold tokens a backend has no business with.
  const file = Object.fromEntries(Object.entries(readEnvFile(path)).filter(([k]) => /^(ANTHROPIC|CLAUDE|HARNIX)_/.test(k)));
  const env: Record<string, string> = { ...file };
  const dsKey = file.ANTHROPIC_AUTH_TOKEN || file.ANTHROPIC_API_KEY;
  if (dsKey && (livePrimary(file) === "ds" || file.ANTHROPIC_BASE_URL?.includes("deepseek.com"))) {
    if (!/^https:\/\/api\.deepseek\.com\/anthropic\/?$/.test(file.ANTHROPIC_BASE_URL ?? "")) {
      throw new Error("DeepSeek LIVE requires the official Anthropic-compatible endpoint");
    }
    for (const [key, value] of Object.entries(file)) {
      if (/^ANTHROPIC_.*MODEL$/.test(key) && !/^deepseek-(?:v4-)?flash$/.test(value)) {
        throw new Error(`DeepSeek LIVE only allows Flash (${key})`);
      }
    }
    file.ANTHROPIC_MODEL ??= "deepseek-flash";
    env.ANTHROPIC_MODEL = file.ANTHROPIC_MODEL;
  }
  if (dsKey) env.HARNIX_LIVE_DS_API_KEY = dsKey;
  if (file.ANTHROPIC_BASE_URL) env.HARNIX_LIVE_DS_BASE_URL = file.ANTHROPIC_BASE_URL;
  if (file.ANTHROPIC_MODEL) env.HARNIX_LIVE_DS_MODEL = file.ANTHROPIC_MODEL;
  const window = file.HARNIX_LIVE_DS_WINDOW;
  if (dsKey && window !== undefined && !flashWindowMs(window, now)) {
    // Remove both aliases before selecting a primary or secondary provider.
    for (const key of Object.keys(env)) {
      if (key.startsWith("ANTHROPIC_") || key.startsWith("HARNIX_LIVE_DS_")) delete env[key];
    }
    env.HARNIX_LIVE_DS_BLOCKED = window;
  }
  env.HARNIX_LIVE_PRIMARY = livePrimary(file);
  if (env.HARNIX_LIVE_PRIMARY === "cc") {
    for (const k of Object.keys(env)) if (k.startsWith("ANTHROPIC_")) delete env[k];
    if (file.CLAUDE_API_KEY) env.ANTHROPIC_API_KEY = file.CLAUDE_API_KEY;
    if (file.CLAUDE_BASE_URL && !/^https?:\/\/api\.anthropic\.com\/?$/.test(file.CLAUDE_BASE_URL)) {
      env.ANTHROPIC_BASE_URL = file.CLAUDE_BASE_URL;
    }
  }
  return env;
}

/** Whether `env` (from `loadEnv`) has a main model to call. */
export function hasModel(env: Record<string, string>): boolean {
  return Boolean(env.ANTHROPIC_AUTH_TOKEN || env.ANTHROPIC_API_KEY);
}

/**
 * How this run reaches a model.
 *
 * - `replay` (the default): the engine plays recorded calls back. Deterministic,
 *   offline, free.
 * - `live`: the main provider of `loadEnv()`. For recording fixtures and smoke runs —
 *   `pnpm live --live`, or `HARNIX_MODEL=live`.
 * - `none`: nothing model-shaped runs.
 */
export type ModelMode = "replay" | "live" | "none";

export function modelMode(): ModelMode {
  const asked = process.env.HARNIX_MODEL;
  return asked === "live" || asked === "none" ? asked : "replay";
}

/**
 * The topology this run is about: `HARNIX_TOPOLOGY`, duplex by default. `scripts/check.sh` runs
 * each LIVE layer once per topology, so whatever a test speaks without saying otherwise is this.
 */
export function topology(): "single_duplex" | "split_streams" {
  return process.env.HARNIX_TOPOLOGY === "split_streams" ? "split_streams" : "single_duplex";
}

/**
 * The carrier the package suites run their packages on: `HARNIX_CARRIER`, `wasm` (in this process)
 * by default, or `process` (each package in a process of its own). `pnpm live --carrier process`
 * runs the suites that hold under both (`features.mjs`, `CARRIER_SUITES`) once more on the second;
 * a suite about one carrier says which in its own profile and ignores this.
 */
export function carrier(): "wasm" | "process" {
  return process.env.HARNIX_CARRIER === "process" ? "process" : "wasm";
}

export const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
