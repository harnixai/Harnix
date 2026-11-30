// A stand-in for an outside approval system: an MCP server over stdio (newline-delimited JSON-RPC)
// with the two tools a `via: mcp` confirmation calls. Used by api/flow-external.spec.ts.
//
// `approval_create {title, ...}` opens a request and answers `{id, url}`; every call it got is
// appended to `$FAKE_APPROVAL_DIR/calls.jsonl`. `approval_get {id}` answers `{status, approver}`:
// `pending` until the test writes `$FAKE_APPROVAL_DIR/<id>.decision` (its text is the status).

import { appendFileSync, existsSync, readFileSync } from "node:fs";
import { createInterface } from "node:readline";
import { join } from "node:path";

const dir = process.env.FAKE_APPROVAL_DIR ?? ".";
let next = 1;

const TOOLS = [
  {
    name: "approval_create",
    description: "Open an approval request.",
    inputSchema: { type: "object", additionalProperties: true },
  },
  {
    name: "approval_get",
    description: "Read where an approval request stands.",
    inputSchema: { type: "object", properties: { id: { type: "string" } }, required: ["id"] },
  },
];

const send = (msg) => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", ...msg }) + "\n");
const answer = (id, value) =>
  send({ id, result: { content: [{ type: "text", text: JSON.stringify(value) }], structuredContent: value } });

function call(name, args) {
  appendFileSync(join(dir, "calls.jsonl"), JSON.stringify({ tool: name, arguments: args }) + "\n");
  if (name === "approval_create") {
    const id = `REQ-${next++}`;
    return { id, url: `https://approvals.invalid/${id}` };
  }
  const file = join(dir, `${args.id}.decision`);
  const status = existsSync(file) ? readFileSync(file, "utf8").trim() : "pending";
  return { status, approver: status === "pending" ? null : "alice" };
}

createInterface({ input: process.stdin }).on("line", (line) => {
  let m;
  try { m = JSON.parse(line); } catch { return; }
  if (m.id === undefined) return; // a notification
  switch (m.method) {
    case "initialize":
      return send({
        id: m.id,
        result: {
          protocolVersion: m.params?.protocolVersion ?? "2025-06-18",
          capabilities: { tools: {} },
          serverInfo: { name: "fake-approvals", version: "0.0.1" },
        },
      });
    case "tools/list":
      return send({ id: m.id, result: { tools: TOOLS } });
    case "tools/call":
      return answer(m.id, call(m.params.name, m.params.arguments ?? {}));
    case "ping":
      return send({ id: m.id, result: {} });
    default:
      return send({ id: m.id, error: { code: -32601, message: `no method ${m.method}` } });
  }
});
