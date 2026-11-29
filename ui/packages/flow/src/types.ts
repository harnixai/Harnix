/**
 * The flow module's wire shapes, as the interface reads them.
 *
 * The definitions, the run records and the module's own rows and params are generated from the
 * Rust types that serialize them (`./generated/flow.ts`, by `crates/harnix/tests/ts_export.rs`) and
 * re-exported here under the names the interface uses. What the module builds by hand —
 * `flow.def`, `flow.part`, `flow.hooks`, `flow.sessions`, `flow.catalog`, the proposal entries —
 * and Agix's shapes are declared here, loosely: fields the interface does not need may be absent.
 */

import type { Actor, CheckRec, Executor, ExitCond, FlowDef, Granted, Origin, PartKind, Phase, Problem, RunView as RunViewRecord, SessionBinding, TaskRec as TaskRecord } from "./generated/flow";

export type {
  // ① The definition (YAML, parsed).
  Assert,
  InputDef,
  Effect,
  Permission,
  Granted,
  SessionBinding,
  Executor,
  ExitCond,
  TaskSpec,
  Retry,
  OnUnmet,
  Station,
  MainSession,
  FlowDef,
  Guard,
  ExitWhen,
  Foreach,
  ForeachScript,
  Pace,
  ConfirmVia,
  McpApproval,
  McpCall,
  DecisionMap,
  OrSetting,
  RejectRule,
  Binds,
  BindsWord,
  Require,
  RequireWord,
  FlowResult,
  Deliverable,
  ArchiveDef,
  ArchiveWhen,
  CommandDecl,
  ExecDecl,
  // The parts of a pack.
  PartKind,
  PolicyDef,
  GateKind,
  GateDef,
  CheckKind,
  HookKind,
  HookDef,
  Pinned,
  // ② The run record (snapshot + history).
  RunStatus,
  StationStatus,
  TaskStatus,
  Actor,
  Usage,
  Tokens,
  Phase,
  Lease,
  AskRec,
  CheckStatus,
  CheckRec,
  Finding,
  Severity,
  Evidence,
  Votes,
  WhenRec,
  NotRequiredRec,
  ApprovalRec,
  ConfirmRec,
  ForcedRec,
  ReworkRec,
  DeliveryRec,
  AgentDelivery,
  TaskExitRec,
  ForkPoint,
  ForkRec,
  StationRec,
  ParentRef,
  PauseRec,
  DeleteRec,
  BoundSession,
  RoutedRec,
  RoutedBy,
  SwitchRec,
  ProposalRec,
  ProposalKind,
  ProposalStatus,
  ArchiveRef,
  Workspace,
  Trigger,
  WorktreeEnd,
  WorktreeOutcome,
  WorktreeRec,
  RunRecord,
  RunSummary,
  RunQuery,
  History,
  // ③ The module's rows and params.
  Origin,
  Withheld,
  Delivery,
  Problem,
  DefRow,
  StartParams,
  StartTrigger,
  StartedFrom,
  DryRunSummary,
  DryStep,
  DryProgress,
} from "./generated/flow";

/** A JSON Schema, as written in the definition. Not interpreted here beyond display. */
export type JsonSchema = Record<string, unknown>;

/**
 * How a session task picks its session: the run's main session (`main`, the default without a
 * `scene`), a new one (the default with a `scene`), one per run, or one per key.
 */
export type SessionAlloc = SessionBinding;

export type ExecutorKind = Executor["kind"];
export type ExitKind = ExitCond["kind"];

/** Milliseconds since the epoch (the kernel's `Clock::now_ms`). */
export type Millis = number;

/** What a run is doing now (xops-03 §3). */
export type PhaseState = Phase["state"];

/** The session a `session` task runs in. */
export interface TaskSession {
  instance: string;
  session_id: string;
}

/**
 * How a run record names a task's session: the flow module writes `"<instance>/<session_id>"`.
 * `sessionOf()` reads it.
 */
export type TaskSessionRef = string;

/** A task as a run view carries it: a dry run's session task also has its `preview`. */
export type TaskRec = TaskRecord & {
  /** A dry run's session task: what its session would have been sent (xops-02 §5). */
  preview?: TaskPreview | null;
};

/**
 * A dry run's session task, mocked: the session it would have opened and the whole first message
 * it would have been sent (protocol layer and skill).
 */
export interface TaskPreview {
  round?: number | null;
  attempt?: number | null;
  scene?: string | null;
  message: string;
  placement?: Record<string, unknown> | null;
  delivery?: string | null;
  output_schema?: JsonSchema | null;
  session_key?: string | null;
}

/**
 * What this device may do at one station, when the module says (`RunView.may`): whether it may
 * vote on the station's `confirm` exits, and why not — the author kept from voting, a role it
 * does not have. Absent, the interface offers the vote and the module's authorizer answers.
 */
export interface StationMay {
  confirm?: boolean | null;
  why?: string | null;
}

/** A run as a reader sees it (`run {run}`, `flow.get`), with what the module may add for this device. */
export type RunView = RunViewRecord & {
  /** Station id → what this device may do there. */
  may?: Record<string, StationMay> | null;
};

/**
 * A history entry with `op: "exec"`: one process the run started — a command gate, a plan's run,
 * `flow.exec` — as the library's `exec_record` writes it. What it printed is never in it.
 */
export interface ExecLine {
  /** What it was for: `gate semgrep`, `flow.exec in commands/x.js`. */
  for?: string | null;
  argv?: string[] | null;
  cwd?: string | null;
  /** `{kind: "read" | "workspace" | "host", writable?}`, or the bare name. */
  profile?: { kind: string; writable?: string[] | null } | string | null;
  network?: boolean | null;
  deny_read?: string[] | null;
  code?: number | null;
  signal?: number | string | null;
  timed_out?: boolean | null;
  truncated?: boolean | null;
  ms?: number | null;
  /** What the backend actually enforced of the profile. */
  enforced?: { backend?: string | null; filesystem?: boolean | null; network?: boolean | null; unmet?: string[] | null } | null;
  /** It did not run to an outcome: refused, not started, lost. */
  error?: string | null;
}

/** An exit condition that does not hold right now (`RunView.unmet`, `ForcedRec.unmet`): a check not passed. */
export type Unmet = CheckRec;

/** One line of `flow.defs` and of the `flow.defs` topic. */
export type { DefRow as DefSummary } from "./generated/flow";

/* ━━ ③ The module's other answers ━━ */

/** A hook over a flow, as `flow.def` lists it. */
export interface HookBrief {
  name: string;
  title?: string | null;
  on?: string[] | null;
  kind: string;
  action: string;
}

/** A hook's last delivery (`flow.hooks`). */
export interface HookDelivery {
  at: Millis;
  event: string;
  run?: string | null;
  status: "delivered" | "failed" | string;
  code?: number | null;
  error?: string | null;
  tries?: number | null;
}

/** One line of `flow.hooks`. */
export interface HookInfo extends HookBrief {
  description?: string | null;
  flows?: string[] | null;
  signed?: boolean | null;
  last?: HookDelivery | null;
}

/** One part, read (`flow.part {kind, name}`). */
export interface PartInfo {
  kind: PartKind;
  name: string;
  text: string;
  digest?: string | null;
  origin?: Origin | null;
  /** The plugin it is of, for a plugin's (and an override of one). */
  source?: string | null;
  title?: string | null;
  description?: string | null;
  parsed?: unknown;
  problems?: string[] | null;
  flows?: string[] | null;
  writable?: boolean | null;
}

/** The texts of the parts a flow uses, by the kind's directory (`null`: not in the packs). */
export interface UsedParts {
  skills?: Record<string, string | null> | null;
  rules?: Record<string, string | null> | null;
  policies?: Record<string, string | null> | null;
  gates?: Record<string, string | null> | null;
  scripts?: Record<string, string | null> | null;
}

/** `flow.def {name}`: the parsed definition, its YAML, its digest, the parts it uses. */
export interface DefInfo {
  def: FlowDef;
  yaml: string;
  digest: string;
  parts?: UsedParts | null;
  /** The hooks of the pack over this flow. */
  hooks?: HookBrief[] | null;
  /** Each station's rules (the flow's and its own) and its permissions in order (xops-04). */
  stations?: Record<string, { rules?: string[] | null; permissions?: Granted[] | null }> | null;
  /** The protocol layer each station's sessions get, by station id, when the module gives it. */
  protocol?: Record<string, string> | null;
  origin?: Origin | null;
  /** The plugin it is of, for a plugin's (and an override of one). */
  source?: string | null;
  valid?: boolean | null;
  /** What keeps it from validating; empty when valid. */
  problems?: (Problem | string)[] | null;
  /** Whether the packs can be written (the conversation's tools save there). */
  writable?: boolean | null;
}

/** The `flow.focus {instance, session_id}` topic and the `focus` method's answer. */
export interface Focus {
  flow: string | null;
}

/** A session as the module names it on the wire. */
export interface SessionWire {
  instance: string;
  session_id: string;
}

/** `flow.session {flow?}`: a flow's own conversation, or (no flow) the general one. */
export interface FlowConversation extends SessionWire {
  flow?: string | null;
}

/** One of `engine.session.tasks`: a main session's sub-agent, shell command, monitor… (Agix's shape). */
export interface SessionTask {
  task_id: string;
  kind: string;
  status: string;
  started_ms?: Millis | null;
  ended_ms?: Millis | null;
  detail?: { agent_type?: string | null; description?: string | null; command?: string | null; [k: string]: unknown } | null;
  error?: string | null;
  /** The flow task a sub-agent works on, read off its description. */
  flow?: { station: string; task: string } | null;
}

/** A sub-agent of a run's main session, as the session's events showed it (xops-03 §2). */
export interface RunAgent {
  agent_session_id: string;
  instance: string;
  agent_type?: string | null;
  tool_use_id?: string | null;
  description?: string | null;
  /** The flow task it works on, read off its description. */
  flow?: { station: string; task: string } | null;
  status?: "done" | "failed" | string | null;
}

/**
 * `flow.sessions {run}`: the run's main session, its sub-agents (`agents`), its sessions of
 * their own; and what Agix lists of the main session's tasks and side chains.
 */
export interface RunSessions {
  main?: SessionWire | null;
  agents?: RunAgent[] | null;
  own?: { station: string; task: string; session: SessionWire }[] | null;
  tasks?: SessionTask[] | null;
  /** Whether the engine had the main session in memory to list `tasks`; when not, only its scheduled tasks are there. */
  tasks_active?: boolean | null;
  sidechains?: ({ session_id: string; instance: string; name?: string | null; title?: string | null; created_at?: unknown } & Record<string, unknown>)[] | null;
}

/** `flow.guide {lang}`: the guide to flows, markdown. */
export interface Guide {
  text: string;
  lang: string;
}

/** An entry of the app's catalog: a bare name, or a name with what it is. */
export type CatalogEntry = string | { name: string; description?: string | null; [key: string]: unknown };

/** `flow.catalog`: what this application registered for definitions to name. */
export interface Catalog {
  scenes?: CatalogEntry[] | null;
  steps?: CatalogEntry[] | null;
  /** The application's own checks, which `host` gates name. */
  checks?: CatalogEntry[] | null;
  tools?: CatalogEntry[] | null;
  command_gates?: boolean | null;
  templates?: CatalogEntry[] | null;
  instances?: CatalogEntry[] | null;
  spaces?: CatalogEntry[] | null;
  models?: CatalogEntry[] | null;
  /** The tools refused unless a permission allows them. */
  guarded?: CatalogEntry[] | null;
  /** The parts on offer, by kind. */
  parts?: Partial<Record<PartKind, string[]>> | null;
  writable?: boolean | null;
}

/** The payload of a `flow` entry with `event: "proposal"`, written by `flow_propose`. */
export interface Proposal {
  run: string;
  station: string;
  kind: "rework" | "cancel";
  to?: string | null;
  reason: string;
  /** The session it was written in: where its acceptance is recorded. */
  session?: TaskSession | null;
}

/** A `flow` entry with `event: "proposal_handled"`: a proposal was accepted, once. */
export interface ProposalHandled {
  entry: string;
  action: "rework" | "cancel";
  by: Actor;
}

/** The app-side method names, relative to the module id (`<module>.<name>`). */
export type FlowMethod =
  | "list"
  | "get"
  | "history"
  | "start"
  | "runOf"
  | "defs"
  | "def"
  | "schema"
  | "catalog"
  | "validate"
  | "claim"
  | "heartbeat"
  | "submit"
  | "fail"
  | "confirm"
  | "force"
  | "rework"
  | "release"
  | "retry"
  | "cancel"
  | "proposal"
  | "focus"
  | "session"
  | "sessions"
  | "pause"
  | "resume"
  | "guide"
  | "parts"
  | "part"
  | "part.save"
  | "part.delete"
  | "hooks"
  | "dry_run.start"
  | "dry_run.step"
  | "dry_run.run"
  | "dry_run.list"
  | "workspace_info"
  | "worktree.merge"
  | "worktree.keep"
  | "worktree.discard";

/**
 * `workspace_info {project_root}`: whether a task of the project can run in a worktree — a git
 * repository with a commit — and, when not, why (`reason`, with git's words in `detail`).
 */
export type WorkspaceInfo =
  | { git: true; branch?: string | null; prefix?: string }
  | { git: false; reason: "not_a_repository" | "bare" | "no_commit" | "no_git" | string; detail?: string };
