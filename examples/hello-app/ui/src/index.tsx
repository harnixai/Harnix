/**
 * hello-app's interface: two spaces and a HOME card, registered through the same points Harnix's
 * own use. Compiled into the application's interface by the shell build (`virtual:harnix-modules`).
 * It is the greeter extension's frontend part; its backend is `app/`, its Agent part `agent/`.
 *
 * The greeter's tab reaches the Agent part only through the backend: "Ask its plugin" calls
 * `greeter.phrase`, which calls the plugin's `phrase` function in the open session. The plugin's
 * `greet` command needs no button: `/greet en Ada` in the composer runs it.
 *
 * The greeter's tab also shows the channels for what a call and a topic do not fit: a long job and
 * its progress topic, whose result lands in the conversation as a card (an entry, drawn by the
 * `flow.block` below), and the extension's own link — an HTTP route and a WebSocket.
 *
 * And an approval card (docs/harnix-ext.md §10.1): the ticket is an entry in the conversation, its
 * state comes from the `greeter.approvals` topic, and the buttons call `greeter.approve`,
 * which only a person may.
 *
 * Its look is its own without a fork of `ui/` (docs/harnix-ext.md §8.6): the profile's `[brand]` names the
 * product, and here the module overrides the accent tokens and brings its words as a language pack
 * whose keys carry its name.
 */

import { useEffect, useRef, useState } from "react";
import { useHost, type HostApi, type Registry } from "@harnix/react";

export function register(r: Registry, host: HostApi): void {
  // The brand's colour: existing token names only — a module adds no colours of its own.
  r.tokens({ "--accent": "#2f6fb3", "--accent-soft": "rgba(47, 111, 179, 0.12)", "--accent-line": "rgba(47, 111, 179, 0.4)" }, "hello-app");
  r.strings("en", { "hello-app.greeter": "Greeter", "hello-app.greet": "Greet", "hello-app.notes": "Notes" }, "hello-app");
  r.strings("zh-CN", { "hello-app.greeter": "问候", "hello-app.greet": "打招呼", "hello-app.notes": "笔记" }, "hello-app");
  r.register(
    "space",
    {
      id: "greeter",
      icon: "globe",
      order: 30,
      title: () => host.t("hello-app.greeter"),
      center: { mode: "chat" },
      details: { tabs: [{ id: "greet", title: () => host.t("hello-app.greet"), render: () => <GreetTab /> }] },
    },
    "hello-app",
  );
  r.register("space", { id: "notes", icon: "file", order: 40, title: () => host.t("hello-app.notes"), center: { mode: "chat" } }, "hello-app");
  r.register("home.card", { id: "greeter.count", order: 10, title: () => host.t("hello-app.greeter"), render: () => <GreetedCard /> }, "hello-app");
  r.register(
    "flow.block",
    {
      id: "greeter.approval",
      match: (block: Shape) => entryOf(block, "approval") !== null,
      render: (block: Shape) => <ApprovalCard entry={entryOf(block, "approval")!} />,
    },
    "hello-app",
  );
  r.register(
    "flow.block",
    {
      id: "greeter.approval_decided",
      match: (block: Shape) => entryOf(block, "approval_decided") !== null,
      render: (block: Shape) => <DecisionLine entry={entryOf(block, "approval_decided")!} />,
    },
    "hello-app",
  );
  r.register(
    "flow.block",
    {
      id: "greeter.job_done",
      match: (block: Shape) => entryOf(block, "job_done") !== null,
      render: (block: Shape) => <JobDoneCard entry={entryOf(block, "job_done")!} />,
    },
    "hello-app",
  );
}

/** The `custom` block an entry becomes, as far as this module needs it. */
type Shape = { kind: string; type?: string; data?: unknown };
interface GreeterEntry {
  id: string;
  ns: string;
  event: string;
  payload: Record<string, unknown>;
}

/** The greeter's entry of this kind, if that is what the block is. */
function entryOf(block: Shape, event: string): GreeterEntry | null {
  if (block.kind !== "custom" || block.type !== "entry") return null;
  const entry = block.data as GreeterEntry | null;
  return entry?.ns === "greeter" && entry.event === event ? entry : null;
}

function JobDoneCard({ entry }: { entry: GreeterEntry }) {
  return (
    <div className="hx-blk" data-testid="job-done-card" data-entry={entry.id}>
      ✓ {String(entry.payload.job_id)}: counted to {String(entry.payload.total)}
    </div>
  );
}

interface Ticket {
  id: string;
  instance: string;
  session_id: string;
  title: string;
  state: "pending" | "approved" | "rejected";
  by: string | null;
}

/** The ticket as written, kept current by the session's approvals topic. */
function ApprovalCard({ entry }: { entry: GreeterEntry }) {
  const nest = useHost();
  const written = entry.payload as unknown as Ticket;
  const [ticket, setTicket] = useState<Ticket>(written);
  const [refused, setRefused] = useState<string | null>(null);
  useEffect(
    () =>
      nest.subscribe("greeter.approvals", { instance: written.instance, session_id: written.session_id }, (v) => {
        const now = (v as { tickets?: Ticket[] } | null)?.tickets?.find((t) => t.id === written.id);
        if (now) setTicket(now);
      }),
    [nest, written.id, written.instance, written.session_id],
  );
  const answer = (decision: "approve" | "reject") =>
    nest.call("greeter.approve", { ticket: written.id, decision }).catch((e: Error) => setRefused(e.message));
  return (
    <div className="hx-blk" data-testid="approval-card" data-ticket={written.id} data-state={ticket.state}>
      <div>Approval: {ticket.title}</div>
      {ticket.state === "pending" ? (
        <div>
          <button type="button" className="btn sm outline" data-testid="approval-approve" onClick={() => void answer("approve")}>
            Approve
          </button>
          <button type="button" className="btn sm outline" data-testid="approval-reject" onClick={() => void answer("reject")}>
            Reject
          </button>
        </div>
      ) : (
        <div data-testid="approval-outcome">
          {ticket.state} by {ticket.by}
        </div>
      )}
      {refused ? <div data-testid="approval-refused">{refused}</div> : null}
    </div>
  );
}

function DecisionLine({ entry }: { entry: GreeterEntry }) {
  return (
    <div className="hx-blk" data-testid="approval-decided" data-ticket={String(entry.payload.ticket)}>
      {String(entry.payload.ticket)} {String(entry.payload.state)} by {String(entry.payload.by)}
    </div>
  );
}

function GreetTab() {
  const nest = useHost();
  const [name, setName] = useState("world");
  const [answer, setAnswer] = useState<string | null>(null);
  return (
    <div data-testid="greet-tab">
      <input value={name} onChange={(e) => setName(e.target.value)} />
      <button
        type="button"
        className="btn sm outline"
        data-testid="greet"
        onClick={() =>
          nest
            .call<{ greeting: string; count: number }>("greeter.greet", { name })
            .then((r) => setAnswer(`${r.greeting} (${r.count})`))
            .catch((e: Error) => setAnswer(e.message))
        }
      >
        Greet
      </button>
      {answer ? <div data-testid="greeting">{answer}</div> : null}
      <button type="button" className="btn sm outline" data-testid="greet-insert" onClick={() => nest.composer.insert(`Say hello to ${name}.`)}>
        Ask the Agent
      </button>
      <AgentPart name={name} />
      <Job />
      <OwnLink />
      <RequestApproval />
    </div>
  );
}

/** The Agent part, through the backend: its plugin's `phrase` function, run in the open session. */
function AgentPart({ name }: { name: string }) {
  const nest = useHost();
  const [said, setSaid] = useState<string | null>(null);
  const ask = () => {
    const session = nest.session.current();
    if (!session) return setSaid("open a conversation first");
    nest
      .call<{ phrase: string }>("greeter.phrase", { instance: session.instance, session_id: session.sessionId, name })
      .then((r) => setSaid(r.phrase))
      .catch((e: Error) => setSaid(e.message));
  };
  return (
    <div data-testid="agent-part">
      <button type="button" className="btn sm outline" data-testid="phrase" onClick={ask}>
        Ask its plugin
      </button>
      {said ? <div data-testid="phrase-said">{said}</div> : null}
    </div>
  );
}

/** A long job: the call answers with an id at once, the progress arrives on `greeter.job`. */
function Job() {
  const nest = useHost();
  const [job, setJob] = useState<string | null>(null);
  const [progress, setProgress] = useState<{ done: number; total: number; finished: boolean } | null>(null);
  useEffect(() => (job ? nest.subscribe("greeter.job", { job_id: job }, (v) => setProgress(v as typeof progress)) : undefined), [nest, job]);
  const start = async () => {
    const session = nest.session.current();
    const started = await nest.call<{ job_id: string }>("greeter.count_to", {
      to: 20,
      ...(session ? { instance: session.instance, session_id: session.sessionId } : {}),
    });
    setProgress(null);
    setJob(started.job_id);
  };
  return (
    <div data-testid="job">
      <button type="button" className="btn sm outline" data-testid="job-start" onClick={() => void start()}>
        Count to 20
      </button>
      {progress ? (
        <div data-testid="job-progress" data-finished={progress.finished}>
          <progress max={progress.total} value={progress.done} /> {progress.done}/{progress.total}
        </div>
      ) : null}
    </div>
  );
}

/** Ask, in the open conversation, for a person's approval. */
function RequestApproval() {
  const nest = useHost();
  const ask = () => {
    const session = nest.session.current();
    if (!session) return;
    void nest.call("greeter.request_approval", {
      instance: session.instance,
      session_id: session.sessionId,
      title: "Greet everyone at once",
    });
  };
  return (
    <button type="button" className="btn sm outline" data-testid="approval-request" onClick={ask}>
      Ask for approval
    </button>
  );
}

/** The extension's own link: a route and a WebSocket under `/ext/greeter/`, the credential the host's. */
function OwnLink() {
  const nest = useHost();
  const [said, setSaid] = useState<string | null>(null);
  const [echoed, setEchoed] = useState<string | null>(null);
  const socket = useRef<WebSocket | null>(null);
  useEffect(() => () => socket.current?.close(), []);
  const fetchHello = async () => {
    const response = await nest.ext("greeter").fetch("hello");
    setSaid(`${response.status} ${await response.text()}`);
  };
  const echo = () => {
    const ws = nest.ext("greeter").socket("echo");
    socket.current = ws;
    ws.onopen = () => ws.send("ping");
    ws.onmessage = (event) => {
      setEchoed(String(event.data));
      ws.close();
    };
  };
  return (
    <div data-testid="own-link">
      <button type="button" className="btn sm outline" data-testid="route-fetch" onClick={() => void fetchHello()}>
        GET /ext/greeter/hello
      </button>
      {said ? <div data-testid="route-said">{said}</div> : null}
      <button type="button" className="btn sm outline" data-testid="route-echo" onClick={echo}>
        WebSocket echo
      </button>
      {echoed ? <div data-testid="route-echoed">{echoed}</div> : null}
    </div>
  );
}

function GreetedCard() {
  const nest = useHost();
  const [count, setCount] = useState<number | null>(null);
  useEffect(() => nest.subscribe("greeter.greeted", undefined, (v) => setCount((v as { count?: number } | null)?.count ?? 0)), [nest]);
  return <div data-testid="greeted-count">{count === null ? "…" : `${count} greeted`}</div>;
}
