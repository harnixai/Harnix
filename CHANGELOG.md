# Changelog

## Version policy

A release is named `Harnix-v<x.y.z>-<YYYYMMDD><NN>`, and each one pairs with exactly one Agix release.

Harnix is in a preview period. Until the first stable release every release raises only `z`, breaking changes
included; each release lists them one by one under **Breaking**, so read that part before you bump the pin. After
the first stable release a breaking change raises `y`, and `z` is for compatible changes only.

Inside one number the extension interface (`harnix-ext` and the facade), the wire protocol and the package
interface only grow. The extension API covers `harnix-ext` and the facade alone: a change to a first-party crate such
as `harnix_ext_flow` is not counted in it, and those crates carry their own numbers (the flow library has
`FLOW_API_VERSION`). A package's `harnix_api` and its `[[ui]] api_version` are accepted as a range, from the first
number after the last breaking change up to the current one (`docs/harnix-ext.md` section 16).

## Harnix-v0.4.13-2026122701

Agix: Agix-v0.5.1-2026122802

Since `Harnix-v0.4.12-2026121101`.

### Security

- Flow and Agix share rquickjs 0.15.0, addressing RUSTSEC-2026-0709.

- Wasmtime and WASI move to 50.0.5 for RUSTSEC-2026-0691, RUSTSEC-2026-0692 and RUSTSEC-2026-0693.
  The engine fingerprint changes. Recompile precompiled components for the new engine.
- Updated rustls to 0.23.49.

### Fixed

- On macOS, sandboxed package tools can read the selected Xcode bundle’s frameworks required by the Git shim.

- Each test kernel keeps its state and lock in its own temporary directory, leaving the developer's state alone.
- LIVE checks use one test matrix locally and in CI. Each combination keeps its own results.
  Full API replay fails if workers report no calls or cannot obtain the reachable methods.

### Development

- Added dual-transport Agix checks with DeepSeek Flash and a separate non-interactive Codex CLI check.

- Updated the Rust and front-end dependencies, including TypeScript 7.1.2 and Playwright 1.66.1.
  Vite stays on 7.3.7.

## Harnix-v0.4.12-2026121101

Agix: Agix-v0.5.0-2026120301

Since `Harnix-v0.4.11-2026120101`.

### Added

- Flow library: `ExecRequest::readable`, the paths a process must be able to read where a sandbox would hide them;
  a command gate names its `FLOW_CONTEXT_FILE` there, and Harnix passes them to the engine's `exec.run`.

### Changed

- On Agix 0.5.0, which splits the engine into a kernel and nine optional units. Harnix's `agix` dependency names
  every one of them — recording and replay, hooks, memory, the permission engine, the coding tools, scheduling,
  file watching, the admin methods and the history archive — so the engine does what it did; a test holds the build
  to all nine.
- A sub-agent whose scene has none of the coding tools is no longer told the working rules about them (Agix 0.5);
  a recording of such a sub-agent is recorded again for strict replay (`app-subagent` is).
- The engine asks the credential source for the `"default"` key only when its built-in provider is first called,
  and asks again after a call that got none (Agix 0.4.8).

### Fixed

- On Linux, a worktree run's command gate reads the run's context when the project is under `/tmp`: the engine's
  sandbox gives each command a `/tmp` of its own, and the gate's request now names the context file as readable.

### Breaking

- An application's `Cargo.toml` block must be written again (`node harnix/scripts/sync-app-deps.mjs`): the old
  block's `agix` features build an engine without its optional units — no permission rules among them — and
  `sync-app-deps.mjs --check` fails until it is.
- Host tools' and package tools' `input_schema` and `output_schema` are checked by Agix's own JSON Schema validator,
  which implements a subset: a schema using a keyword outside it (`unevaluatedProperties`, `dependentSchemas`,
  `$dynamicRef`, a `pattern` with look-around…) is refused when it is declared. Validation messages are worded
  differently; their codes are the same.

## Harnix-v0.4.11-2026120101

Agix: Agix-v0.4.7-2026113001

Since `Harnix-v0.4.10-2026113002`.

### Added

- A turn's host decisions are filed in the session's log (`harnix.decisions`), so the trajectory reads them after
  the hub's buffer has moved on and after a restart.
- Flow library: `Engine::with_app` (the host says its name and version), `Engine::bundle_unmet`, `deny_write` on
  `OpenSpec` and `AgentSpec`, `ArchiveReport::unchecked`; `flow.bundles` marks a bundle `readable`.
- Store catalogs carry `issued` and a `sequence` that only grows, and may carry several `signatures`;
  `harnix-pack index` / `sign-index` write them (`--sequence`, `--key` more than once).

### Changed

- The hub sends each client's frames on that client's own queue: a client that stops reading holds up only itself.
  A queue holds at most 1024 frames; a client that fills it is gone and catches up when it comes back.
- A bundle whose `requires` this Harnix does not meet is listed but refused at the start, saying what it lacks; the
  new-task dialog shows why and does not offer to start it. An archive check lists the digests it could not check.
- Every commit a flow run makes starts with the host's commit word, merges included (`<word> <run>: merge <branch>`).
- The shell's banner is the Toast primitive; observability's toggles are `Switch` and `SegmentedControl`.
- "Create a flow for this project" and `/flow` follow the flow space's advanced switch, off by default.

### Fixed

- A session's earlier recording is moved into `.runs/` when the daemon alone restarted; a product restart under a
  running daemon no longer moves the recording that daemon is writing.
- A worktree run's archive checks out in full after it is merged: evidence paths in `record.json` no longer carry the
  run directory's prefix, and a digest the archive cannot check is reported in `unchecked` rather than skipped.
- Builds and passes clippy on Rust 1.100. The release workflow builds Apple silicon on `macos-15` (`macos-14` is
  retired; 0.4.10's release run was cancelled for it).
- An extension process's engine takes its run directory as its sessions' project explicitly.
- The `check` workflow passes on Linux for the first time: the supervisor's sandbox on Landlock, the Agix release tag
  fetched for the submodule, and the LIVE suites under the engine's bwrap sandbox (its own pid namespace and `/tmp`).
  Every layer runs even after one fails, and a failed run keeps the layers' logs as an artifact.

### Breaking

- `@harnix/core`: the client's `withToken` is removed, and the shell's `credentialed` with it; a plugin interface
  module is imported by its bare address and admitted by the page's session cookie.
- A store that has given a `sequence` has every later catalog without one refused.

### Security

- `/ext/plugins/ui` and `/ext/<id>/ui` module addresses no longer carry the token (it showed in `import.meta.url`
  and logs); the page sets the session cookie (HttpOnly, SameSite=Strict) that admits them.
- A catalog older than one already believed from the same store is refused (`store catalog older than one already
  seen`); a store can rotate its key with both keys signing for a while.
- The flow library's own git calls start nothing a repository's config names: no pager, fsmonitor, external diff,
  textconv, repository-defined filter or merge driver, or gpg program (a file a repository's merge driver would
  have merged is a conflict, and the merge stops).
- A session's write tools may not write a run's process directory or its bundle's data directory (main session,
  task sessions and sub-agents).

## Harnix-v0.4.10-2026113002

Agix: Agix-v0.4.7-2026113001

Since `Harnix-v0.4.9-2026113001`.

### Added

- Agix 0.4.7 (Agix-v0.4.6-2026112802 → Agix-v0.4.7-2026113001); the engine link requires its `plugin_call_limits`,
  `agent_writes`, `host_tool_long`, `builtin_descriptions` and `managed_reload`, since an engine without one ignores
  the parameter that would tighten.
- `SkillRow.descriptions`: a built-in skill's description in English and Chinese, as the engine gives it.

### Changed

- A declared tool waits up to 1860 s (was 600 s), so a command gate's try in the flow-author conversation is no longer cut short.
- A change to `main`'s providers reaches an extension process's own engine at once (`engine.config.reload`), without
  restarting the process; `reloaded_instances` lists `proc.<id>` again. The providers held for that engine are judged
  by the engine's own checks (`check_providers`, `check_managed`) instead of a copy of its rules.
- A sub-agent station's `writes` goes to the engine's `session.startAgent` and is enforced there; an empty `writes` is
  `writes: []` instead of the write tools being removed.
- Built-in scenes, commands and skills show the engine's own description in the interface's language; Harnix no
  longer keeps a copy of those texts. A scene layer with its own description shows only that.
- `harnix-pkg` reads packages with zip 9, the zip Agix links, so the lock holds one.
- The engine's automatic session titles follow the session's language (Agix #125); recordings that hold the naming
  request were made again.

### Breaking

- The minimum Rust version is 1.97 (wasmtime 50), up from 1.88.
- `localizedDescription` (`@harnix/react`) takes the row (`{description, descriptions}`) instead of a key.
- The extension wire's `proc.provider_key` is gone; an extension process asks for model calls with `proc.model_open`,
  `proc.model_read` and `proc.model_close` instead.

### Security

- An extension process's own engine (mode 3) holds no model provider's key: its providers are `"auth": "host"`, and
  the product sends its model requests, only to the endpoints of the `main` providers it inherits and only their model
  calls, adds the key itself and streams the answer back.
- A mode 3 extension process can no longer listen on an IP address of this machine (macOS: any; Linux: TCP, on
  Landlock ABI 4 and later). The relay forwards only each protocol's own headers and query parameters, refuses a call
  that two providers' endpoints both cover, and sends no key to this machine where the sandbox cannot stop listening.
- The engine's commands never inherit `HARNIX_CREDENTIAL_*` (Agix's `host_secrets`).
- A plugin's flow gate runs with `network: false` and the run's `deny_read`, as a command gate does.
- zip's six advisories are fixed rather than ignored (`deny.toml`).

## Harnix-v0.4.9-2026113001

Agix: Agix-v0.4.6-2026112802

Since `Harnix-v0.4.8-2026112501`.

### Added

- Agix 0.4.6 (Agix-v0.4.4-2026112405 → Agix-v0.4.6-2026112802): `exec.run` for embedders (command gates run through it), a host
  tool's result can end the turn, the per-session memory-extraction switch, and the usage of an interrupted model call.
- `AppBuilder::dev_flag(id, key)`: a product ties an extension's developer mode to `--dev` (`[ext.<id>] <key> = true`, the
  profile's other lines kept), so the assembly names no first-party extension; the `harnix` binary uses it for `packages`.
- Turn records keep what the link decided by itself (`TurnRecord.decisions`: a host tool's permission answered, a
  tool hook's block or note, a prompt gate's refusal, a call of a tool the host does not offer, each with who decided,
  the outcome, the call and how long it took), what a turn's sub-agents did (`delegate_steps`, `delegate_tools`, each
  with its `agent_session_id`), and a host tool's `structured` output with its call (cut at 64 KiB: past it only its size).
- Extension packages: the agent part (`plugin.toml`) is read for what it can do (MCP servers, hook points, prompt
  blocks, commands, agent types, skills, page modules, flows); each is a disclosure line, and a new one on an update
  asks for consent again.
- Flows: a person's retry gives a task its retries again, and `TaskRec::manual_retries` counts them; a fork child
  that ends kept brings the files git ignores among its deliverables back to its parent's worktree first, and a clash
  keeps its worktree and says so; a worktree ended as merged or kept does the same for the run's output and run
  directories.
- `harnix-flow` builds with the `runner` feature alone (commands and the `flow_command` handler sit behind `script`).
- `FlowBuilder::env_deny_replace`; the default list of denied credentials is far longer (`*_KEY`, `*_TOKEN`, `*_SECRET`,
  `*_PASSWORD`, `*_CREDENTIAL*`, `AWS_*`, `AZURE_*`, `GH_*`, `SSH_AUTH_SOCK` and more), matched in any case.
- A package's `harnix_api` and `[[ui]] api_version` are accepted as a range instead of one number.
- Release and CI run on a clean machine; the release package carries NOTICE (Harnix's and Agix's).

### Changed

- Settings: a provider's saved key survives a refused edit and is not sent to another host unless typed again or
  `keep_key` is passed; `project_root` must be a project harnix-app knows.
- A runner's start renews the claims held when the last process stopped; a task in the main session renews its claim
  by the wall clock instead of per frame.
- Audit: what reaches the session timeline is bounded (method names kept at 256 bytes, unknown names never written to
  a transcript, writes through a bounded queue).
- The default package store is `https://store.harnix.app/index.json`.
- Quick start builds `harnix-cli` only; profiles name the current model.

### Breaking

- `TurnRecord`, `TaskRecord`, `StepRecord` and `CallSummary` carry `usage` as `Option<Tokens>` (`input_tokens`, `output_tokens`,
  `cache_read_input_tokens`, `cache_creation_input_tokens`, from `harnix::ext::Tokens`) instead of the engine's JSON; what
  else the engine said is in `usage_raw`. The four keys keep their names on the wire.
- Resuming a run its token budget paused, and switching a run to another flow, are a person's alone: a model's call
  is refused with "ask the user". A retry no longer clears a task's attempt count.
- In the flow-author conversation a model's `flow_start` and its `flow_gate_try` of a command or script gate now ask
  the user.
- `FlowBuilder::env_deny` adds to the default list instead of replacing it; a gate's or bundle's env prefix needs at
  least three characters.
- A store or unsigned package that carries an MCP server, a `tool.around` or `tool.result` script or an `x-harnix-ui`
  module is refused at disclosure, install and start; the plugin name must be the package id with `.` as `-`, and
  the page's owner for a plugin's interface modules is `plugin:<name>`.
- `harnix.session.create` from a frame goes through the manifest check, carries the package tag and passes only model
  and effort options.
- Packages: a publisher signature that names a path twice is refused, a trusted publisher's signed set must equal the
  package's files, and entry names equal under case or Unicode normalization are refused.
- The engine fingerprint is `wasmtime-50.0.3+…`: a package's `.cwasm` compiled for 47.0.3 no longer loads, so the
  store compiles each package again for this release.

### Security

- Package signatures and distribution: repeated paths, links and special files, unsigned compiled components and
  downloads without a length are all closed; `packages.installFile` verifies the copy it unpacks.
- Transport: a request is authorized before its body is read; `/upload` streams to disk under the grant's ceiling;
  `/pair` refuses a foreign Origin and limits tries per source.
- Frames: the files under `/ext/<id>/ui` carry the frame's CSP with its sandbox and `nosniff`; a card's Markdown body
  is drawn untrusted.
- Processes a project or bundle starts are denied far more credentials by default.
- Dependencies past their open advisories: wasmtime and wasmtime-wasi 47.0.3 → 50.0.3 (the WASI filesystem sandbox
  escapes through trailing slashes, symlink renames and Windows drive prefixes, and the guest-triggered host panics and
  allocations), rustls 0.23.46, rustls-webpki 0.103.17, webpki-roots 1.0.12, url 2.5.9, tokio 1.54.1, and axum-server
  0.9 (no more rustls-pemfile). zip stays on 2 with Agix; `deny.toml` lists what is left and why.

## Harnix-v0.4.8-2026112501

Agix: Agix-v0.4.4-2026112405

Harnix 0.4.8

- Agix 0.4.4 (engine protocol 5), not compatible: SessionSpec ask/deny, session options under
  `options.settings`, `EngineProfile`'s four numbers optional, the engine's new settings keys
  (an instance's own files moved at start), provider keys in the product's key store; Harnix
  refuses an engine without the capabilities it uses.
- Extensions in three parts: crates renamed (`harnix-pkg*`, `harnix-host`, carrier `inproc`),
  `harnix-ext.toml` `[extension]` with `harnix_api = 3`, contribution API 5 (thirteenth point
  `conversation.follower`; Agix plugins' modules under `[[x-harnix-ui]]`), bridge `@3`;
  `EXT_API_VERSION` 2, audit declared on the row (`.consequential()`).
- Flows: commands and webhooks out of the library (`FLOW_API_VERSION` 2: `Commands`,
  `HookTransport`); command gates run through the engine (at most 600 s, under `env -i`);
  sub-agent stations started by Harnix with `engine.session.startAgent`, side by side, with
  token budgets; a sub-agent that hands in nothing is followed by another told so; a finished
  run can be deleted with its sessions, directories, worktree and branch (#70).
- Context by source (one prompt block per source, `host.<source>`), the correlation key, the
  turn-record feed and the `metrics` usage ledger (local, no content, 90 days), devtools
  (`[dev] devtools = true`: frames, plugin functions, turn records, rerunning a recorded call),
  `<app> dev profile`, `harnix-pack dev`, the diagnostics bundle.
- Mode 3: an extension process's engine asks the product for the keys of the providers it
  inherited from `main`, over the extension wire, and holds them in memory only.
- A compacted session attaches with its history counted from the compaction.

Checked: the full scripts/check.sh on the merged tree (build, rust, clippy, offline, frontend,
api, template, live, browser with one flaky retry, interface, budget); after the version bump,
build, offline and template again. Not run: remote (needs --with-remote).

## Harnix-v0.4.7-2026111901

Agix: Agix-v0.3.20-2026111802

Harnix 0.4.7

- Agix 0.3.20: the embedding config's `product` (the engine's own name stays `agix`); the
  engine's local data in its project directory's `state/`, which flow tasks now write
  (`state/scratchpad`, `state/memory`); product names that are `state/` names are refused.
- A running session's permission mode: `harnix.session.setPermissionMode` and the
  `permission_mode_changed` frame; the composer's permission button shows the session's mode,
  changes it at once, and says when settings clamp it.
- harnix-flow: plugins' flow packs (`Origin::Plugin`, `source`, `DirPacks::with_plugin`,
  `Withheld::Shadowed`; #68); the runs directory where the host says
  (`ProjectLayout::with_runs_dir`), a `.gitignore` written only when git does not already
  ignore the runs and never through a link, worktrees inside the project (#69).
  `Origin` and `Withheld` are now `#[non_exhaustive]`.
- The 19 recordings against a real model made again on Agix 0.3.20, plus `enters-plan-mode`.

Checked on the changed parts (the maintainer's scope): build, clippy, unit tests of the touched
crates, layering, ts_export, method_table, catalog_doc, check-flow-copy, metadata/lock/style
checks, frontend typecheck and vitest, budget; LIVE api and ui projects in full in both
topologies plus the process carrier, strict replay 20/20. Not run: check.sh's extra clippy
passes (wasm compile, testapp proc), tests of untouched crates, the template, live, interface
and remote layers.

## Harnix-v0.4.6-2026111701

Agix: Agix-v0.3.18-2026111701

0.4.6 — a home page, the flow space, the flow as a library of its own.

- Home page: global figures, usage, what waits on me, recent sessions and tasks, all schedules, and the
  first-run steps while unfinished. The system space is gone (code and points); the flow space takes its
  place with only flow management. Every session's right column ends in a pinned context tab.
  Diagnostics (extension log, package health) live in Settings. A device stops a background task and
  rewrites or takes out a message; the composer switches model, effort and thinking by default.
- Project directory: the engine's project tier and Harnix's runs/ and flows/ are one directory,
  .harnix (a branded app: .<product_id>, the engine named after the brand). No reading of .agix.
  main's engine root is <state>/engine (--engine-dir). Engine worktrees at the repository's .wkts/.
- Settings and MCP are written through the engine (config.set, mcp.*): no file writes of Harnix's own.
  Models listed from the endpoint, per-model parameters, credential presence; a session's own effort
  and thinking; schedule delivery idempotent (caller-given session ids); the service's word on a 429.
- Flow (#66, #67): crates/flow (harnix-flow) is a library to copy: kernel, store with FORMAT, packs
  (MemPacks::examples()), the runner behind SessionHost, ScriptedHost, conformance suite, golden runs,
  flowctl, the authoring tools (harnix_flow::author, explicit flow/run, the host's Authorizer), an
  embedding guide; guarded by surface, dependency and copy checks. FLOW_API_VERSION 1, formats 1.
  ext/flow is Harnix's host. Task agents may not write the project directory but scratchpad/, memory/.

Checked: full check.sh green at 4057b7da (remote not run). After it, only what changed: build, clippy,
frontend, budget; tests of the touched crates; layering, ts_export, catalog_doc; check-flow-copy; LIVE
api replay of the flow, brand, settings, schedule, observability, model-switch, task-stop,
method-table, packages-seen and strict-replay specs (147, both topologies). Not re-run after it:
the full rust, template, browser and live layers (template and the GUI specs passed on their branches).

Downstream: no compatibility. Old run stores are refused (FORMAT); show_in_space is shown_in;
SessionSpec::session_id; [brand] project_dir / product_name; re-run sync-app-deps and re-lock;
delete the old .agix/.harnix line in the repository's .gitignore; finish flow worktrees before upgrading.

## Harnix-v0.4.5-2026111601

Agix: Agix-v0.3.16-2026111505

0.4.5 — the platform used directly.

- Tasks: a session of a project run by a flow. No approvals by default (guard: auto; outside the
  project refused, author's ask/confirm/hold honoured; guard: strict is 0.4.4's behaviour). Outputs
  in flows/<flow>-<YYYYMMDD><NN> (or the flow's output_dir), process data in .harnix/runs (ignored),
  an optional git worktree merged/kept/discarded at the end, flows shipped with a trusted project in
  .harnix/flows. Started from the project, from /flow in a conversation, or on a schedule; opened in
  the projects space (sessions exposed across spaces by their owner). Authoring flows needs no approval.
- Conversations: answering the model's questions and plan reviews and MCP elicitations; rewind with a
  dry-run plan; the turn rail; feedback kept in the session log and never uploaded; import.
- The right column is a docking surface per session (files, preview, changes, output, context, usage,
  the task's flow); the trajectory is a view beside the conversation.
- Schedules (new first-party extension schedule): sessions, new sessions and tasks, run by Harnix.
- Settings drawn from one field table: display, shortcuts, models and routing by task, permissions,
  sandbox, network, MCP (add/edit/remove/OAuth), privacy, advanced. Project trust. First-run steps.
- System space: usage summary, extension log, effective hooks and skills; errors told in words.
- On Agix 0.3.16; protocol types generated from Rust; contribution API 4 (sidebar.tab, shortcut,
  conversation.view); release binaries per tag; user guide in English and Chinese.

Downstream: re-run sync-app-deps and re-lock; [[ui]] api_version = 4; Op::Worktree; ToolCx::depth() > 0;
flows relying on unmatched restricted tools being denied need guard: strict.

## Harnix-v0.4.4-2026111502

Agix: Agix-v0.3.15-2026111503

Harnix 0.4.4: Agix 0.3.15, used through its daemon protocol alone.

- The engine is started through agix::embed; every instance (in process, spawned, attached, an
  extension's own process) is a DaemonLink. Only crates/engine/src/embed.rs names Agix, only
  translate.rs its methods and frames; the layering rules keep it so.
- Host tools and hooks are offered on the link (daemon.setHostTools / setHooks); a host tool's
  permission is answered by its own Permission; spawned daemons get the packages' tools from this
  process, and the MCP route is gone.
- Scene layers are expanded by the hub (base scene + prompt.append, the layer's own tools,
  attended, auto_name, permission rules); harnix.session.setPrompt is the hub's.
- Skills per session: each package has a static skill directory, a session is given those of its
  space (session.setSkillDirs on move and on enable/disable).
- The readers read through the protocol (session.calls/call/callBlob/search); a session is
  recorded where the engine's recorder.root says, and its recording goes with it.
- S1 is by crate: harnix-ext, harnix-engine-api, harnix_contract::s1 (non_exhaustive); the
  skeleton's engine words are harnix-engine-link. The extension interface and the wire only grow
  from 0.4.4 on.
- Review fixes: a package's egress is judged on the URL it sends; host services are handed out by
  the provider's capability check; a package's events see only the calls they were granted; a
  fork reads its own recording; a missing host tool is answered at once; extension panics are
  contained.
- Breaking for applications: the engine half of the extension interface changed once (see the
  migration notes for 0.4.4); harnix::agix is gone; Rust 1.88.

## Harnix-v0.4.3-2026111501

Agix: Agix-v0.3.9-2026110803

Harnix 0.4.3: the architecture refactor. Not compatible with 0.4.2 and does not read its state (see the local migration note).

- One concept, the extension, with three carriers: native Rust, WASM in the product process, WASM in its own process.
- Three modes: 1 a pure Rust app; 2 Rust + in-process extensions (default); 3 Rust + each extension in its own process under an OS sandbox (for high-security scenes).
- Access replaces Principal: Access::device() is device + kernel only; named capabilities are granted in the assembly, never by id.
- Wire methods renamed (packages.*, /ext/<id>/), package format .hxext / harnix-ext.toml / harnix-pack / ext.wit; @harnix/ext-sdk and @harnix/ext-kit.
- Mode 3: the process sandbox is the only boundary (Agix's own command sandbox off inside it); hub frame bounds with a token bucket; host turn events for extension engines.
- Docs: harnix-ext.md (native extensions) and harnix-ext-package.md (packages); the extension interface only grows from 0.4.3 on.

## Harnix-v0.4.2-2026110901

Agix: Agix-v0.3.9-2026110803

Harnix 0.4.2-2026110901 — the plugin-app system, and the fixes from the four-area review

- The plugin-app system lands on main: the `wasm`, `app-package`, `app-port`, `app-host` and `apps`
  crates, the `apps` cargo feature, the signed store, and `examples/apps/showcase`.
- Security:
  - The static path no longer reads arbitrary files.
  - A revoked device is cut off.
  - Paired devices persist across restarts.
  - `[events]` is own/all, `[interface] hub` is an allowlist, and MCP is loopback-only.
  - A daemon gets one credential per process; a crashed and restarted daemon gets a new one.
  - The store catalog is signed and expires, downloads are https-only, and zip bombs are refused.
- Robustness:
  - Shutdown stops the listener before the modules.
  - Split-stream SSE reconnects.
  - Bounded queues, with an idle sweep.
  - The flow store is crash-safe.
  - Gate results survive conflicts.
- Structure:
  - `run()` is a series of steps; one frame and handshake code serves both topologies.
  - flow dispatch, the VM and the system space are split.
  - The data-root writers move into the instance layer.
  - `Kernel`/`Agent` traits; `AppsPlugin` is renamed `AppsBridge`.
- Interface:
  - The permission card's primary button can be seen again.
  - Menus and modals have focus management, a layer stack and arrow keys.
  - Narrow screens get drawers.
  - The system space can be reached by keyboard.
  - Contrast is linted.
- Tests:
  - No fixed ports.
  - The second topology is really exercised.
  - Recordings replay strictly in `check.sh` (19 re-recorded against the model).
  - `tests/live` is strict TypeScript.
  - Locators find the interface by role and name.
- Docs and comments match the code; about 300 references to removed design records are gone, and
  style-lint stops new ones.
- Checks: full `scripts/check.sh` on c241e07 passed 11 layers (build, rust, clippy, offline,
  frontend, api both topologies, template, live, browser both topologies, interface, budget).
  - remote was not run.
  - browser's `ui/system.spec.ts:785` (system-about) passed on a retry (flaky, cause unknown).
  - The version commit itself was checked with crate-metadata, offline and cargo check.

## Harnix-v0.4.1-2026110806

Agix: Agix-v0.3.8-2026110802

Harnix 0.4.1-2026110806 — LIVE coverage for teams and sub-agent messages

- runs-a-team and messages-a-subagent recordings; API and interface tests for the team board and for
  telling a running sub-agent something.
- The team board's member status follows its stage when the member has no task of its own.
- Checks: only the interface code and the tests changed since 0805 (full check.sh passed there), so
  the affected layers were run: frontend (typecheck, unit), offline, coverage, api (both topologies,
  coverage gate), browser (both topologies, 146/146). remote not run.

## Harnix-v0.4.1-2026110805

Agix: Agix-v0.3.8-2026110802

Harnix 0.4.1-2026110805 — the rest of the DSH alignment

- Goals written from the Agent pane (set, pause, resume, edit, clear).
- "Plan review" state (`waiting: "plan"`), live once openatta/Agix#40 is fixed.
- Talk to a running sub-agent or teammate (the system tasks message method); team boards (`teams`).
- Pushes: the process topic, goals on rows, usage on row changes, task output from task_progress.
- detailsWidth under 1 is a share of the window (system space 45%); unread marks survive a reload.
- check.sh: every layer that ran passed; remote not run (needs --with-remote).

## Harnix-v0.4.1-2026110804

Agix: Agix-v0.3.8-2026110802

Harnix 0.4.1-2026110804 — export archive, system space phase 3

- the session export method `format: "archive"`: the engine's zip with sub-agents, images, entries and a
  manifest (Agix #37); the export dialog offers it in place of the bundle.
- The Agents list: search, filter by who started it, a running turn's clock (`turn_started_ms`),
  "done, not yet seen", hover card, two-press stop, a sub-agent's transcript paged back, narrow widths.
- A Chinese sweep of the system space.
- check.sh: clippy failed on an item after the hub's test module (fixed; clippy over every crate clean);
  browser had one flow-actions failure that did not recur (that spec 4/4 alone, the whole UI project
  144/144 in both topologies after); every other layer passed; remote not run (needs --with-remote).

## Harnix-v0.4.1-2026110803

Agix: Agix-v0.3.8-2026110802

Harnix 0.4.1-2026110803 — system space, phase 2

- The right column: a main Agent's model, context ring, goal (read only) and this run's figures as DSH
  counts them; a sub-agent's own figures and messages; a task's facts and output.
- Task output follows by offset (Agix #36); the system goal method; goals on the active tab's rows.
- check.sh: every layer that ran passed; remote not run (needs --with-remote).

## Harnix-v0.4.1-2026110802

Agix: Agix-v0.3.8-2026110802

Harnix 0.4.1-2026110802 — system space, phase 1

- The centre lists the Agents by main Agent, in active / all / diagnostics tabs: state as DSH draws it,
  a Harnix mark for what a module or the kernel started, sub-agents, tasks, tokens and model time on the
  row; opened, the sub-agent tree and the tasks.
- The strip: OS threads, Agents (active/all), waiting on a person.
- Additions: session rows' `waiting` and `started_by`; the process topic `threads`; the system usage method.
- The right column drags to 70% of the window in every space; the system space opens it at 720.
- check.sh: every layer that ran passed (offline rerun after a style-lint fix; the affected UI specs
  rerun in both topologies); remote not run (needs --with-remote).

## Harnix-v0.4.1-2026110801

Agix: Agix-v0.3.8-2026110802

Harnix 0.4.1-2026110801

- Agix moves from 0.3.6-2026110702 to 0.3.8-2026110802; no interface change on the Harnix side.
- One Agix release per Harnix release: the pinned commit must carry exactly one Agix-v tag
  (tests/crate-metadata.mjs), and a release's tag message names it on its first line.
- LIVE: recordings without the memory-extraction filler (auxiliary calls replay by purpose);
  the instance-tree test holds its turn on an ask; the queue tests stop their turn.
- check.sh: every layer that ran passed; remote not run (needs --with-remote).

## Harnix-v0.4.1-2026110704

Harnix-v0.4.1-2026110704

- LIVE: the interface's remaining gaps covered (UI 102 → 138 tests): shell, conversation, system space, flow space, phone width, zh-CN.
- Over split streams a turn that ended no longer stays "running" when the send's answer arrives late.
- A session compacted in a turn the hub did not start shows the compacted transcript when reopened.
- The live compaction row works (event `compact`); the compacted message is a row of its own.
- harnix.instances.sessions rows carry `tasks`; the system space lists a task that outlives its turn, stops it, and its tabs keep updating.
- An empty ANTHROPIC_API_KEY is no credential; the flow history method of an unknown run is not found.

## Harnix-v0.4.1-2026110703

Harnix-v0.4.1-2026110703

- System space phase 3: export a session (markdown, or a JSON bundle with the recording only when
  asked; the session export method); edit a queued message in place (the queue edit method); follow a
  running task's output.
- Agix issues #36 and #37 filed for incremental task output and an engine-packed export.

## Harnix-v0.4.1-2026110702

Harnix-v0.4.1-2026110702

- System space phase 2: each call's time to first token and output rate; a time line of the calls
  to narrow by a stretch of time, and a search; a Turns tab summing each turn (the system turns method).
- Fixed an out-of-order session-list refresh that could put an older list back.

## Harnix-v0.4.1-2026110701

Harnix-v0.4.1-2026110701

- Agix 0.3.6-2026110702; the harnix scene by default, served attended; flow offers harnix, code, mini.
- An application carries only harnix/ (the engine comes as harnix/agix) and names only the harnix crate
  (harnix::agent, harnix::scenes); problems and requests go to Harnix issues.
- LIVE tests: API coverage gate, strict replay, new API and interface cases; focus and hand-in fixes.
- System space phase 1: measured vs estimated context, fork from a message, jumps between the
  conversation and the system space, compaction rows.

## Harnix-v0.4.1-2026110601

Harnix 0.4.1-2026110601

- Agix pinned to Agix-v0.3.2-2026110503 (kernel + modules; daemon's default
  build keeps agents, MCP and skills). Harnix follows the renames: Scene,
  scene::ChatScene / CodingScene / SceneRegistry.
- Grabix: grabix-01..04 — SpaceContribution.newSession, detailsWidth,
  headerActions; topic unsubscribe/resubscribe no longer ends unsubscribed.
- IPDrun: ipdrun-33..55 — page-title badge, slash-command args, narrow
  right column, composer.insert per session, @ candidates first, modal state,
  space tabs, session.reveal, harnix-client, desktop shell as its own client,
  --replay-strict, new_session / group / disabled / context / narrow_details,
  the session move method, window.__HARNIX_SHELL__, listSession, reenter.
- XOps: flow-1..5 — the flow module, its second side panel and grouped guide.
- Docs: architecture and building on Harnix only; downstream requests live in
  GitHub issues.

check.sh: all 11 layers that ran passed (live and browser included);
remote not run (needs --with-remote).

## Harnix-v0.4.0-2026102801

Harnix-v0.4.0-2026102801

- agix/ pinned to Agix-v0.2.9-2026102702 (a228cf2): Agix ipdrun-05, prompt middleware sees a message's attachments through PromptMiddleware::inspect_with_attachments (default hands off to inspect)
- harnix / harnix_module re-export PromptAttachment, PromptAttachmentKind

## Harnix-v0.4.0-2026102704

Harnix-v0.4.0-2026102704

helm-01 (from Helm): a module learns which device answered a tool's
permission prompt. The shell sends the prompt's tool_use_id with its
answer; the hub keeps the answering device and strips the field before the
engine; the prompt answerer method {session_id, tool_use_id} reads it once
(modules and the kernel; at most 1024 kept). Agix unchanged.

## Harnix-v0.4.0-2026102703

Harnix-v0.4.0-2026102703

ipdrun-13, the shell part:
- the event union knows user_message_refused
- a steered message the module refuses leaves the pending list, and the
  flow says why
- a turn refused at its start (stopped_by_hook with a message) shows the
  reason in the flow
- optional messageRefused string; without these frames nothing changes

## Harnix-v0.4.0-2026102702

Harnix-v0.4.0-2026102702

IPDrun's requirements (docs/issues/ipdrun-*), backend and shell:
- agix/ pinned to Agix-v0.2.9-2026102701 (prompt middleware, steer
  refusals, process-group reaping)
- ipdrun-07: InstanceTemplate::reap_on_stop() - a spawned daemon's
  session is ended when it stops, is killed or is restarted
- ipdrun-10: InstanceTemplate::native(f) - native contributions on
  both carriers; a spawned daemon builds them again from --template
- ipdrun-13: PromptMiddleware and friends re-exported from harnix;
  user_message_refused reaches clients
- the earlier backend batch (01-05, 08, 09, 11, 12, 14, 15, 17, 31,
  32) and the shell batch (01, 12, 15-30)

check.sh: all 11 layers that ran passed (remote not asked for).
Helm builds, lints, tests and typechecks against it unchanged.

## Harnix-v0.4.0-2026102701

Harnix-v0.4.0-2026102701：外壳按 Helm 设计 11 补三处——space 可 place: bottom（左栏底部、系统之上）；右栏开合按 space 各记各的（details 默认值）；页签可 align: end。check.sh 只跑了 offline、frontend 两层（本机磁盘不足 15 GB，未跑 build/browser/interface）；Helm testkit 界面用例覆盖新行为。

## Harnix-v0.4.0-2026102607

Harnix 0.4.0-2026102607

- Desktop (macOS): the traffic lights are measured and centred in the 26pt line the sidebar toggle,
  the brand and the top bar's title share, on any macOS version.
- The sidebar toggle stays beside the lights, open or rail, and no longer fades with the column.

## Harnix-v0.4.0-2026102606

Harnix 0.4.0-2026102606

- Desktop (macOS): no title bar; the traffic lights sit in the page's top band and the top bars
  drag the window. The page's only request to the shell is dragging / double-click maximize
  (capabilities/window-drag.json, loopback pages, main window); check-no-ipc enforces that.
- The sidebar toggle stays right of the traffic lights whether the sidebar is open or a rail.
- Top bar after Claude desktop: the session's name with a chevron opens its menu; quieter facts.

## Harnix-v0.4.0-2026102605

Harnix 0.4.0-2026102605

- Enterprise blue palette; sans throughout.
- One standard composer everywhere (new session, overview ask, conversation): + menu with file,
  image, @ reference, / command; a model menu that switches the session's model.
- The sidebar drops its Search entry; the right column is a tab strip with maximize / restore and
  close, no title bar.
- The settings panel keeps one size across sections.
- Starts with no credentials and says a model is needed; several providers (Anthropic or
  OpenAI-compatible) are added, edited and made default from Settings -> Models, written to the
  global ~/.agix/settings.json and applied without a restart.
- Fix: the settings module could not reload the engine or read providers back.

## Harnix-v0.4.0-2026102604

Harnix 0.4.0-2026102604 — a task's output in the system space, on Agix 0.2.9

- Agix pinned to 0.2.9 (Agix-v0.2.9-2026102603): session.taskOutput; shell commands and
  monitors record their output as they run; a foreground sub-agent's answer is recorded.
- the system task output method {task_id, tail_bytes?} wraps it for the system space
  (session.taskOutput joins the kernel's inspection methods, granted to the system module).
- The tasks tab shows the chosen task's output, read again every second while it runs.
- Migration guides pin the latest release tag rather than a commit on m7.

## Harnix-v0.4.0-2026102603

Harnix 0.4.0-2026102603 — M8, M9: the shell frame, runtime UI modules, brand, desktop

- Shell frame: a space is left column + centre + right column, each customisable; the
  centre is chat by default and a space may drop it. Fixed chrome: logo, new chat,
  search; the avatar at the bottom opens settings and its ring shows the connection.
  Both side columns resize and remember their width.
- Three built-in spaces, each removable with [shell] spaces (replaces [system_space]):
  sessions (by time), projects (a tree, one expanded at a time), system (a console of
  what is running — instance → session → task; the right column shows each model
  call's input and output, the context, tasks and raw frames). HOME is gone; its cards
  sit under a new chat's input.
- the process topic, the system trace methods.
- Runtime UI modules v2 (CONTRIB_API_VERSION=2): a package's UI module runs on the
  shell's React through an import map whose hash the server puts in the CSP; v1 entries
  are inert with the reason; [ui] runtime_modules = false turns them all off.
- Brand: [brand] name, icon, product_id; program state in ~/.<product_id> (default
  ~/.harnix, HARNIX_STATE_DIR moves it); Documents holds projects only. r.tokens and
  r.strings for theme overrides and language packs.
- Desktop: templates/desktop (Tauri 2, local or remote, no IPC); --exit-with-stdin.
- Docs as built: architecture, SDK guide and reference, READMEs; the 0.4 design doc is
  frozen; migration guides for Helm and IPDrun.
- Agix stays at 0.2.8 (Agix-v0.2.8-2026102602).

## Harnix-v0.4.0-2026102602

Harnix 0.4.0-2026102602 — M7: a module's conversation and its own link

- Entries: a module writes cards into a session's log (ctx.sessions().append_entry /
  entries; hub method the entries append method, namespace forced to app.<module>, devices
  refused). In the log, so refresh, replay and a whole fork see them; never the model's.
  Drawn through flow.block as custom/entry blocks placed by `at`.
- session.entries passes through, checked against the claimed space.
- Host API: space(id).fetch / socket reach a module's routes under /apps/<id>/.
- hello-app: a long job with progress and a result card; its own HTTP route and
  WebSocket; an approval card on the public contract alone (only a person may answer,
  timeout counts as reject, decisions recorded as entries).
- Agix pinned to 0.2.8 (Agix-v0.2.8-2026102602): session.appendEntry, session.entries,
  extension_entry frames, whole fork keeps trailing entries, recorder kept on resume.
- Build caches: dev debug info line-tables-only; check.sh refuses to start below 15 GB
  free; scripts/prune.sh.

scripts/check.sh: all 11 layers that ran passed; remote not run (opens a listener).

## Harnix-v0.4.0-2026102601

Harnix 0.4.0

The first release under the Harnix name, and the 0.4 architecture through M6.

- Agix 0.2.7 underneath, built as its own workspace and linked as a library.
- Live tests under Playwright Test, against the real binary: 180 API and 37
  interface tests, both transport topologies.
- Applications assembled from modules (the built-ins are modules too), with
  three subjects, /apps/<id>/ routes, failure isolation and credentials.
- Instances: in-process, spawned and attached daemons behind one link, with
  templates, a ledger, reconnect and resync; server-side sessions for modules.
- A React interface (the IPDrun conversation panel) in Helm's look, with
  eight contribution points, embedded in the binary.
- Spaces: a session belongs to one, checked on the server; HOME; an example
  application (examples/hello-app).
- The system space: instances, sessions, tasks, each call's envelope, the
  next call's context, and operations on all of them, audited; off by profile.

scripts/check.sh: every layer passed except remote (not run). One browser
test timed out while the machine was also building Agix and passed on a
rerun of that layer.
