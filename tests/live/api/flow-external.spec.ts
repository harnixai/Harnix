/**
 * Two things a flow's run does outside the model, in `harnix-testapp` (needs `target/debug/harnix-testapp`
 * or the release one `testkit` finds, and `pnpm --filter @harnix/shell build`; replay mode, no model):
 *
 * - a `confirm` exit `via: mcp` asks an outside approval system: the engine calls its MCP server's
 *   tools (`tests/live/fixtures/fake-approval-mcp.mjs`, configured in the engine's settings),
 *   polls it, and the run goes on when the decision reads approved;
 * - a command gate runs with none of the application's credentials, whatever their names end in
 *   (`*_API_KEY`, `*_TOKEN`, `*_PASSWORD`, `AWS_*`…), even when its `env` names them, while a plain
 *   variable it names is passed.
 */

import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { type Backend, type TestClient, connect, expect, launchFor, startHarnix, test } from "@harnix/testkit";

import { PROBE_PROFILE } from "./testapp";

const TAGS = { tag: ["@feature:flow", "@layer:api"] };
const FAKE = join(dirname(fileURLToPath(import.meta.url)), "..", "fixtures", "fake-approval-mcp.mjs");

type View = { record: any; unmet: Record<string, any[]> };

let backend: Backend;
let api: TestClient;
let desk: string;

const SECRETS: Record<string, string> = {
  OPENAI_API_KEY: "sk-openai-probe",
  DEEPSEEK_API_KEY: "sk-deepseek-probe",
  MY_SERVICE_API_KEY: "svc-probe",
  GITHUB_TOKEN: "ghp-probe",
  SOME_DB_PASSWORD: "pw-probe",
  AWS_ACCESS_KEY_ID: "aws-probe",
};

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  desk = mkdtempSync(join(tmpdir(), "harnix-approvals-"));
  backend = await startHarnix(
    launchFor("replay", {
      bin: "harnix-testapp",
      env: { HARNIX_CREDENTIAL_PROBE_KEY: "s3cret-value", HARNIX_PLAIN_PROBE: "visible", ...SECRETS },
      profile: PROBE_PROFILE,
      // The engine reads its settings at startup: the approval system is a server of its own.
      seed: (scratch) => {
        const engine = join(scratch, "engine");
        mkdirSync(engine, { recursive: true });
        writeFileSync(
          join(engine, "settings.json"),
          JSON.stringify({
            mcp: {
              servers: {
                approvals: { type: "stdio", command: process.execPath, args: [FAKE], env: { FAKE_APPROVAL_DIR: desk } },
              },
            },
          }),
        );
      },
    }),
  );
});
test.afterAll(async () => {
  await backend?.dispose();
  rmSync(desk, { recursive: true, force: true });
});
test.beforeEach(async () => {
  api = await connect(backend);
});
test.afterEach(() => api?.close());

async function until(run: string, ok: (v: View) => boolean, describe: string, timeout = 90_000): Promise<View> {
  const sub = await api.call("harnix.topics.subscribe", { topic: "flow.run", params: { run } });
  if (sub.value && ok(sub.value)) return sub.value;
  const frame = await api.waitFor(
    (f) => f.method === "harnix.topic" && f.params.topic === "flow.run" && f.params.params?.run === run && ok(f.params.value),
    { timeout, describe: `${run}: ${describe}` },
  );
  return frame.params.value;
}

const station = (v: View, id: string) => v.record.stations[id];
const calls = () =>
  readFileSync(join(desk, "calls.jsonl"), "utf8").trim().split("\n").map((l) => JSON.parse(l));

test("an approval via mcp opens a request in the outside system, polls it, and the run goes on when it reads approved", TAGS, async () => {
  const yaml = [
    "name: outside-approved",
    "stations:",
    "  - id: approve",
    "    exit:",
    "      - kind: confirm",
    "        via: mcp",
    "        mcp:",
    "          server: approvals",
    "          request: {tool: approval_create, arguments: {title: 'publish ${subject}', run: '${run}'}}",
    "          status: {tool: approval_get, arguments: {id: '${request.id}'}}",
    "          decision: {path: status, approved: [approved], rejected: [rejected]}",
    "          by: approver",
    "          link: url",
    "          poll: 30s",
    "",
  ].join("\n");
  await api.call("flow.save", { yaml });
  try {
    const { run } = await api.call("flow.start", { flow: "outside-approved", subject: "the brief" });

    // The request is opened at once, and what it gave back is kept on the run.
    const asked = await until(run, (v) => (station(v, "approve")?.approvals ?? []).length > 0, "the request is opened");
    expect(station(asked, "approve").approvals[0]).toMatchObject({ request: { id: "REQ-1" }, link: "https://approvals.invalid/REQ-1" });
    expect(asked.record.status).not.toBe("finished");
    const created = calls().find((c) => c.tool === "approval_create");
    expect(created.arguments).toMatchObject({ title: "publish the brief", run });

    // No person's confirmation is needed, or taken: the system's decision is what counts, at its next poll.
    writeFileSync(join(desk, "REQ-1.decision"), "approved\n");
    const done = await until(run, (v) => v.record.status === "finished", "the decision is read", 120_000);
    expect(JSON.stringify(station(done, "approve"))).toContain("alice");
    expect(calls().some((c) => c.tool === "approval_get" && c.arguments.id === "REQ-1")).toBe(true);
    // Asked once: a poll does not open another request.
    expect(calls().filter((c) => c.tool === "approval_create")).toHaveLength(1);
  } finally {
    await api.call("flow.delete", { name: "outside-approved" }).catch(() => {});
  }
});

test("a command gate cannot see the application's credentials, whatever their names end in", TAGS, async () => {
  // The test application runs with SECRETS (and the probe credential) in its environment, and one
  // plain variable that is the control. A gate gets the basics and what its `env` names, less the
  // deny list: it names every one of them here, and only the plain one comes through.
  const secretNames = [...Object.keys(SECRETS), "HARNIX_CREDENTIAL_PROBE_KEY", "ANTHROPIC_API_KEY"];
  const names = secretNames.join("|");
  await api.call("flow.part.save", {
    kind: "gate",
    name: "no-secrets",
    text: [
      "name: no-secrets",
      "kind: command",
      `command: 'leaked=$(env | grep -cE "^(${names})="); test "$leaked" = 0 && echo "clean plain=$HARNIX_PLAIN_PROBE"'`,
      `env: [${[...secretNames, "HARNIX_PLAIN_PROBE"].join(", ")}]`,
      "",
    ].join("\n"),
  });
  await api.call("flow.save", { yaml: "name: no-secrets-run\nstations: [{id: a, exit: [{kind: gate, gate: no-secrets}]}]" });
  try {
    const { run } = await api.call("flow.start", { flow: "no-secrets-run", subject: "secrets" });
    const done = await until(run, (v) => v.record.status === "finished" || station(v, "a")?.status === "unmet", "the gate is judged");
    const check = station(done, "a").checks.find((c: any) => c.kind === "gate");
    expect(check, JSON.stringify(station(done, "a"))).toMatchObject({ status: "pass" });
    expect(check.detail).toContain("clean plain=visible");
    for (const value of Object.values(SECRETS)) expect(JSON.stringify(done)).not.toContain(value);
  } finally {
    await api.call("flow.delete", { name: "no-secrets-run" }).catch(() => {});
    await api.call("flow.part.delete", { kind: "gate", name: "no-secrets" }).catch(() => {});
  }
});
