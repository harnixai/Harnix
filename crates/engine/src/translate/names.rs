//! The names Agix gives its methods, events, frames and capabilities.

pub const SESSION_CREATE: &str = "session.create";
pub const SESSION_GET: &str = "session.get";
pub const SESSION_LIST: &str = "session.list";
pub const SESSION_SUBSCRIBE: &str = "session.subscribe";
pub const SESSION_RESUME: &str = "session.resume";
pub const SESSION_HISTORY: &str = "session.history";
pub const SESSION_TASKS: &str = "session.tasks";
pub const SESSION_RUN_TURN: &str = "session.run_turn";
pub const SESSION_INTERRUPT: &str = "session.interrupt";
pub const SESSION_RENAME: &str = "session.rename";
pub const SESSION_SET_MODEL: &str = "session.setModel";
pub const SESSION_SET_PROMPT: &str = "session.setPrompt";
pub const SESSION_SET_SKILL_DIRS: &str = "session.setSkillDirs";
pub const SESSION_SET_PERMISSION_MODE: &str = "session.setPermissionMode";
pub const SESSION_CLOSE: &str = "session.close";
pub const SESSION_DELETE: &str = "session.delete";
pub const SESSION_FORK: &str = "session.fork";
pub const SESSION_APPEND_ENTRY: &str = "session.appendEntry";
pub const SESSION_RESPOND: &str = "session.respondToPrompt";
pub const CONFIG_RELOAD: &str = "config.reload";
pub const DAEMON_SUBSCRIBE_EVENTS: &str = "daemon.subscribeEvents";
pub const MCP_STATUS: &str = "mcp.status";
pub const DAEMON_PING: &str = "daemon.ping";
pub const DAEMON_AUTH: &str = "daemon.auth";
pub const DAEMON_SET_HOST_TOOLS: &str = "daemon.setHostTools";
pub const DAEMON_SET_HOOKS: &str = "daemon.setHooks";
pub const SESSION_RESPOND_TOOL_CALL: &str = "session.respondToolCall";
pub const SESSION_REPORT_TOOL_PROGRESS: &str = "session.reportToolProgress";
pub const SESSION_RESPOND_HOOK: &str = "session.respondHook";
pub const SESSION_CALLS: &str = "session.calls";
pub const SESSION_CALL: &str = "session.call";
pub const SESSION_CALL_BLOB: &str = "session.callBlob";
pub const SESSION_SEARCH: &str = "session.search";
pub const SESSION_REWIND: &str = "session.rewind";
pub const SESSION_CHECKPOINTS: &str = "session.checkpoints";
pub const CONFIG_GET: &str = "config.get";
pub const COMMANDS_LIST: &str = "commands.list";
pub const CONFIG_GET_PROVIDER: &str = "config.getProvider";
pub const PROJECT_STATUS: &str = "project.status";
pub const PLUGIN_LIST: &str = "plugin.list";
pub const PLUGIN_CALL: &str = "plugin.call";
pub const MCP_CALL_TOOL: &str = "mcp.callTool";
pub const EXEC_RUN: &str = "exec.run";

/// What an engine says when the host may list and call its MCP servers' tools itself
/// (`mcp.tools`, `mcp.callTool`, `mcp.cancel`): a build with its `mcp` module.
pub const MCP_CALL: &str = "mcp_call";

/// What an engine says (`daemon.ping`'s `capabilities`) when the host may run its own commands in
/// its sandbox (`exec.run` / `exec.cancel`): only an engine in this process, on the connection it
/// serves its embedder, and only when it was started so. Not required of a link — a spawned or
/// attached daemon never has it — so whoever needs it reads it in the engine's identity.
pub const HOST_EXEC: &str = "host_exec";

/// What a daemon must say it has (`daemon.ping`'s `capabilities`) for a link to take it: the
/// tools and hooks a connection registers, a session's own `attended`, `skill_dirs` and settings
/// (`options.settings`: its effort, permission mode and rules, and the scene layer's prompt, one
/// block per source), its recorded calls, their search and one sent again, the entries a host
/// appends, a host tool's own `permit`, a sub-agent's own provider, a sub-agent the host starts
/// (`session.startAgent`) with a token budget of its own, the task and session a sub-agent's
/// question names, and the plugins' functions a host calls (`plugin.call`) for up to ten minutes,
/// with the connection's hooks asked about one made with no session (without that, it waits out
/// its timeout), cut off the network and denied paths to read (`network`, `deny_read`), a
/// sub-agent held to where it may write (`writes`), declared tools that wait up to 1860 s, the
/// built-in scenes' and commands' descriptions in both languages, and a managed layer read again on
/// `config.reload`. An engine without one of these ignores the parameter that would tighten.
pub const REQUIRED_CAPABILITIES: &[&str] = &[
    "host_tool_provider",
    "host_tool_permit",
    "subagent_provider",
    "session_settings",
    "prompt_append_blocks",
    "host_hooks",
    "host_tool_progress",
    "session_attended",
    "session_skill_dirs",
    "session_calls",
    "session_search",
    "session_rerun",
    "extension_entries",
    "host_agents",
    "agent_token_budget",
    "prompt_task",
    "plugin_functions",
    "plugin_call_hooks",
    "plugin_call_long",
    "plugin_call_limits",
    "agent_writes",
    "host_tool_long",
    "builtin_descriptions",
    "managed_reload",
];

/// The two notifications an engine sends.
pub const SESSION_EVENT: &str = "session.event";
pub const DAEMON_EVENT: &str = "daemon.event";

// What a session's events are called.
pub(super) const TEXT_DELTA: &str = "text_delta";
pub(super) const THINKING_DELTA: &str = "thinking_delta";
pub(super) const TOOL_ARGS_DELTA: &str = "tool_args_delta";
pub(super) const TOOL_USE: &str = "tool_use";
pub(super) const TOOL_RESULT: &str = "tool_result";
/// What a file-editing tool's result carries of the files it wrote (daemon protocol §7.5).
pub(super) const FILE_CHANGES: &str = "file_changes";
pub(super) const PROMPT: &str = "prompt";
pub(super) const PROMPT_RESOLVED: &str = "prompt_resolved";
pub(super) const SUBAGENT_PROGRESS: &str = "subagent_progress";
/// The kind of ask a permission is.
pub(super) const PERMISSION: &str = "permission";
pub(super) const GOAL_CHANGED: &str = "goal_changed";
/// A host set the session's permission mode, or the model went into or out of plan mode.
pub(super) const PERMISSION_MODE_CHANGED: &str = "permission_mode_changed";
pub(super) const TEAM_PROGRESS: &str = "team_progress";
pub(super) const TASK_STARTED: &str = "task_started";
pub(super) const TASK_FINISHED: &str = "task_finished";
pub(super) const TASK_UPDATED: &str = "task_updated";
pub(super) const COMPACT: &str = "compact";
pub(super) const STEP_START: &str = "step_start";
pub(super) const STEP_END: &str = "step_end";
pub(super) const MEMORY_EXTRACTED: &str = "memory_extracted";
/// What a memory extraction is recorded as: the kind of its task's record.
pub(super) const MEMORY_TASK: &str = "memory";
pub(super) const PROVIDER_SWITCHED: &str = "provider_switched";
pub(super) const TURN_COMPLETE: &str = "turn_complete";
/// A host rewound the session (daemon protocol §6.3): `seq` is how many messages it has now.
pub(super) const REWOUND: &str = "rewound";
pub(super) const SUBSCRIPTION_DROPPED: &str = "subscription_dropped";
pub(super) const HOST_TOOL_CALL: &str = "host_tool_call";
pub(super) const HOST_TOOL_CALL_RESOLVED: &str = "host_tool_call_resolved";
pub(super) const HOOK_CALL: &str = "hook_call";
pub(super) const HOOK_CALL_RESOLVED: &str = "hook_call_resolved";
/// The two hook events a connection registers for.
pub(super) const PRE_TOOL_USE: &str = "PreToolUse";
pub(super) const USER_PROMPT_SUBMIT: &str = "UserPromptSubmit";
/// How a hook-call frame, or a host tool call's, says it was taken back.
pub(super) const WITHDRAWN: &str = "withdrawn";

// What the engine's own events are called.
pub(super) const TURN_STARTED: &str = "turn_started";
pub(super) const TURN_COMPLETED: &str = "turn_completed";
pub(super) const SESSION_CREATED: &str = "session_created";
pub(super) const SESSION_RESUMED: &str = "session_resumed";
pub(super) const SESSION_EVICTED: &str = "session_evicted";
pub(super) const SESSION_CLOSED: &str = "session_closed";
pub(super) const SESSION_DELETED: &str = "session_deleted";
pub(super) const EVENTS_LAGGED: &str = "events_lagged";
/// An MCP server the engine could not connect, and the module whose methods report on it.
pub(super) const MCP_CONNECT_FAILED: &str = "mcp_connect_failed";
pub(super) const MCP_CONNECTED: &str = "mcp_connected";
pub(super) const MCP_MODULE: &str = "mcp";

/// A question whose answer is words, not a permission.
pub(super) const QUESTION: &str = "question";
/// An MCP server's ask of the person, in one of its tool calls.
pub(super) const MCP_ELICITATION: &str = "mcp_elicitation";
/// Why a question was not answered, when the person said no more than that.
pub(super) const DECLINED: &str = "declined";
/// What a session names the asks its host answers with (`session.create`'s `options`).
pub(super) const PROMPT_TYPES: &str = "prompt_types";
/// The tool a plan is handed in by: leaving plan mode is asked as a permission, and the plan waits
/// on a review.
pub(super) const PLAN_TOOL: &str = "ExitPlanMode";

/// A project's own skills, under its root.
pub(super) const PROJECT_SKILLS: &str = ".agents/skills";
