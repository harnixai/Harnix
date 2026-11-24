/**
 * Recording a fixture against a real model, and checking the recordings kept (testing.md §6).
 *
 * `record` is `tests/live/record-fixture.mjs` as a library: the backend is the one the suites start,
 * in `<STRICT_ROOT>/<name>` so that a strict replay there sends the recorded requests byte for byte;
 * every permission ask is permitted, so a tool call is recorded rather than stopped at its ask; the
 * recording is copied out after the backend has stopped, the sub-agents' sessions merged into it.
 */

import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { type TestClient, connect, runTurn } from "./api.ts";
import { RECORDINGS, STRICT_ROOT, hasModel, loadEnv } from "./env.ts";
import { type Backend, type LaunchOptions, startHarnix } from "./launcher.ts";

/**
 * Several recordings as one: the first one's header, then each one's records, its sequence numbers
 * moved past the ones before it (a chunk names its call by number, so they must not collide).
 */
export function mergeRecordings(froms: readonly string[], to: string): void {
  mkdirSync(join(to, "blobs"), { recursive: true });
  const lines: string[] = [];
  let offset = 0;
  for (const [i, from] of froms.entries()) {
    cpSync(join(from, "blobs"), join(to, "blobs"), { recursive: true, force: false });
    const records = readFileSync(join(from, "calls.jsonl"), "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l));
    let top = 0;
    for (const record of records) {
      if (record.type === "recording") {
        if (i === 0) lines.push(JSON.stringify(record));
        continue;
      }
      for (const key of ["seq", "seq0", "call"]) {
        if (typeof record[key] === "number") {
          record[key] += offset;
          top = Math.max(top, record[key] + (record.texts?.length ?? record.args?.length ?? 1));
        }
      }
      lines.push(JSON.stringify(record));
    }
    offset = Math.max(offset, top) + 1;
  }
  writeFileSync(join(to, "calls.jsonl"), lines.join("\n") + "\n");
}

export interface RecordOptions {
  /** What the session is sent. */
  message: string;
  /** The scene it is created in; `null`: the binary's default. Default `harnix`. */
  scene?: string | null;
  /**
   * Starts the backend, given the launch options `record` has chosen (the strict directory, one
   * topology): for a recording that needs another binary, a profile or a seeded settings file.
   * Default `startHarnix`.
   */
  backend?: (base: LaunchOptions) => Promise<Backend>;
  /**
   * Plays the session on the connected client and says which one it was: for a recording that
   * installs a package first, answers asks its own way, or waits for what a turn started.
   * Default: create a session in `scene`, send `message`, permit every ask.
   */
  play?: (api: TestClient) => Promise<{ session_id: string }>;
  /** Where the recordings go. Default `RECORDINGS`. */
  into?: string;
}

export interface Recorded {
  /** The directory written. */
  dir: string;
  /** How many sessions went into it (above one: sub-agents). */
  sessions: number;
  /** The reply's first 80 characters, and how many tool calls the session made. */
  text: string;
  toolUses: number;
}

/** Record one fixture against a real model; needs a model in `.env`. */
export async function record(name: string, options: RecordOptions): Promise<Recorded> {
  const env = loadEnv();
  if (!hasModel(env)) throw new Error("no model in .env — a fixture is a recording of a real call");
  const base: LaunchOptions = { env, topologies: ["single_duplex"], fixedScratch: join(STRICT_ROOT, name) };
  const backend = await (options.backend ?? startHarnix)(base);
  try {
    const api = await connect(backend, { topology: "single_duplex" });
    let session_id: string;
    if (options.play) ({ session_id } = await options.play(api));
    else {
      const scene = options.scene === undefined ? "harnix" : options.scene;
      const created = await api.call("harnix.session.create", { ...(scene ? { scene } : {}), project_root: api.project, options: {} });
      session_id = created.session_id;
      const session = { instance: "main", session_id };
      await api.call("harnix.session.attach", session);
      await runTurn(api, session, options.message, { timeout: 240_000 });
    }
    const toolUses = api.eventsOfKind("tool_use").length;
    const text = api.text(session_id).slice(0, 80);
    api.close();

    // Ended before copying: the engine writes the recording out as it stops.
    await backend.halt();
    const recorded = join(backend.scratch, "engine", "recordings");
    const sessions = readdirSync(recorded);
    if (!sessions.includes(session_id)) throw new Error(`no recording for ${session_id} in ${sessions.join(", ")}`);
    const dir = join(options.into ?? RECORDINGS, name);
    rmSync(dir, { recursive: true, force: true });
    // The session first, then any it started — a sub-agent records as a session of its own — in one
    // recording: replay binds live sessions to recorded ones in the order they first call.
    mergeRecordings([session_id, ...sessions.filter((s) => s !== session_id).sort()].map((s) => join(recorded, s)), dir);
    return { dir, sessions: sessions.length, text, toolUses };
  } finally {
    await backend.dispose();
  }
}

/**
 * What is wrong with the recordings kept, one line each: a directory without a readable
 * `calls.jsonl`, a first line that is not the `recording` header, a line that is not JSON. Which
 * names the suites replay is `tests/recordings.mjs`'s to check; this is the files' own shape.
 */
export function recordingsCheck(dir: string = RECORDINGS): string[] {
  const problems: string[] = [];
  if (!existsSync(dir)) return [`${dir} does not exist`];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const file = join(dir, entry.name, "calls.jsonl");
    if (!existsSync(file)) {
      problems.push(`${entry.name}: no calls.jsonl`);
      continue;
    }
    const lines = readFileSync(file, "utf8").split("\n").filter(Boolean);
    let first: { type?: string } | undefined;
    for (const [i, line] of lines.entries()) {
      try {
        const parsed = JSON.parse(line);
        if (i === 0) first = parsed;
      } catch {
        problems.push(`${entry.name}: line ${i + 1} of calls.jsonl is not JSON`);
        break;
      }
    }
    if (!lines.length) problems.push(`${entry.name}: calls.jsonl is empty`);
    else if (first && first.type !== "recording") problems.push(`${entry.name}: calls.jsonl does not start with the recording header`);
  }
  return problems;
}
