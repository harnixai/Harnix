# Recorded model calls

Fixtures for replay. Each directory is one recorded session — the requests
that went to the model and the responses that came back — and replaying one
makes an agent's behaviour deterministic and free: no provider, no network, no
waiting, and the same tool calls every time.

Recorded with `harnix` in its ordinary mode (recording is always on — §6.4);
played back with `--replay-dir`, which is an **operator's** flag. A client
cannot ask for replay, and outside replay the fixture name means nothing.

Two kinds. **Recorded** ones were made by `record-fixture.mjs` against a real
model, each as `tests/live/api/recorded.ts` says — its message, its scene,
its backend (the showcase's on the binary that hosts applications). Their
requests are this build's, byte for byte, and `api/strict-replay.spec.ts`
replays each strictly — but for the three whose requests carry something a
tool made up that run (a pid, a task id): those replay by position, and the
table says why. **Hand-made** ones (the rest) were edited from another
recording: their responses are what the test needs, their requests are the
recording they were copied from, so they replay by position only. Why each of
those is still made by hand is under the table.

`node tests/recordings.mjs` (the `offline` layer) checks that every name a test
replays is a directory here and that every directory here is replayed by
something.

| Fixture | What it exercises |
|---|---|
| `says-ready` | The plain path: one turn, text out ("fixture ready"), no tools. Recorded |
| `calls-a-tool` | A `Bash` tool call (`echo harnix-fixture`) — the tool row, its result, the details pane. Recorded |
| `asks-permission` | A `Bash` call that needs permission (`rm -f /tmp/harnix-fixture-probe`) — the ask, the broadcast, the answer. Recorded |
| `spawns-agent` | An `Agent` call: a sub-agent that is a task of its session, not a session in the list. Recorded, the sub-agent's calls as a second session |
| `sets-a-goal` | A `GoalCreate` call (objective "Keep the fixture tests green"), then "Goal set.": a session with a goal. The engine opens the next round itself; the recording has nothing for it, the round fails and the goal is left ongoing but disarmed. Made from `calls-a-tool` by hand: the tool, its input and the text differ |
| `runs-a-team` | Two sessions: the parent calls `TeamCreate` (team `ui-team`, one stage, member `alpha` — a `code`-scene tool, shown only with `team.enabled` in the global tier, found with `ToolSearch` first), the member says "alpha here", the parent "Team done.". Replay binds live sessions to recorded ones in the order they first call, so the member is a session of its own here. Recorded; by position only (its task ids) |
| `messages-a-subagent` | Two sessions: the parent starts a background `Agent`, which runs ten seconds of Bash (`perl`, as in `runs-a-while`) and then says "sub-agent done"; the parent says "Started it in the background.". A sub-agent still in its turn, to be told something (`messageTask`). Recorded; by position only (its task id) |
| `leaves-a-process` | A `Bash` call that leaves a `tail -f /dev/null` in the background and prints its pid (ipdrun-07), then "started". Recorded; by position only (the pid) |
| `writes-a-file` | A `Write` call (`notes.txt`, the one line `harnix-changes-fixture`, a relative path so it lands in whichever project the test runs in), then "written": a turn whose tool result carries the files it wrote, which the hub keeps as the turn's changes (`harnix.changes`); the rewind suites (`api/rewind.spec.ts`, `ui/rewind.spec.ts`) go back to before it, which deletes the file again. Recorded |
| `calls-a-native-tool` | A call to `ProbeFixed`, the tool `harnix-testapp`'s native scene contributes (ipdrun-10). Made from `calls-a-tool` by hand: only the tool input and the text differ |
| `flow-analyze` | The flow module's `analyze` station (xops-01): one call to `flow_submit` with `{findings: [one low finding]}`, then a line of text. Made from `calls-a-native-tool` by hand; `harnix-testapp` names a session task's recording `flow-<station>` |
| `flow-report` | The same for the `report` station's `summary` task: `flow_submit` with `{summary}` |
| `flow-propose` | One turn of four calls: `TodoWrite` (which `harnix-testapp` guards as a write, so the flow refuses it), `flow_propose {kind: rework, to: propose}`, `flow_submit {done: true}`, a line of text. Made from `calls-a-native-tool` by hand |
| `flow-shared` | Two turns in one session (`per_run`): each calls `flow_submit` with its own `step` and says a line; nothing between them — the memory extraction after a turn is an auxiliary call, matched by its purpose, and a recording without one makes the engine skip it. Made the same way |
| `flow-main` | The run's main session of `demo-main` (`api/flow-main.spec.ts`): two turns, each `TodoWrite` (the write the station being worked on allows or not) and then `flow_submit` — `{text: "a draft"}`, then `{edited: true}`. Made from `flow-shared` by hand |
| `flow-main-propose` | The run's main session of `demo-main-propose` (`api/flow-main.spec.ts`): `flow-propose` with the proposal's station changed — `TodoWrite` (refused under `guard: strict`), `flow_propose {kind: rework, to: draft}`, `flow_submit {done: true}`, a line of text. Made from `flow-propose` by hand |
| `flow-agent` | The sub-agent of `demo-agent`'s station, which the host starts under the run's main session (`session.startAgent`); the main session itself calls no model. One call to `StructuredOutput` with `{files: [README.md]}`, then a line of text. Made from `flow-local` by hand: the tool input and the text differ |
| `flow-asked` | The `edit` station of `demo-asked`: `TodoWrite` (which the station's policy asks a person about), then `flow_submit {edited: true}`. Made from `flow-shared` by hand |
| `flow-write` | The `write` station of `demo-task` (`api/flow-task.spec.ts`): `Write {file_path: notes.txt}` — a relative path, so it lands in the task's project or worktree — then `flow_submit {written: true}`, then a line of text. Made from `flow-propose` by hand |
| `flow-outside` | The `outside` station of `demo-outside` and `demo-outside-strict`: `Write` on `/tmp/harnix-flow-outside-probe.txt` — outside the project: refused under `auto`, held under `strict` — then `flow_submit {tried: true}`, then a line of text. Made the same way |
| `flow-reserved` | The `reserved` station of `demo-reserved`: `Write {file_path: .harnix/notes.md}` — relative, into the project's data directory, outside the engine's `state/scratchpad`, `state/memory` that a task may write — refused under `auto` even under an `allow` over the whole workspace, then `flow_submit {tried: true}`, then a line of text. Made from `flow-outside` by hand |
| `flow-local`, `flow-remote` | xops-02: a station's session on a template instance (in process / spawned) hands in by structured output — one call to `StructuredOutput` with `{findings: [one low finding]}`, then a line of text. Made the same way, with `StructuredOutput` as the tool |
| `flow-guarded`, `flow-bypassed` | xops-02: `TodoWrite` (refused by the session's `deny` permission rule — for `flow-bypassed` on an instance set to `bypassPermissions`), then `StructuredOutput {done: true}`, then a line of text |
| `flow-author-unfocused` | xops-02: a `flow-author` conversation calls `flow_update` with no flow selected (and is told to ask for a selection) |
| `flow-author-edit` | xops-02: three `flow-author` turns — `flow_schema`, `flow_validate`, `flow_create` · `flow_show`, `flow_update`, `flow_dry_run` · `flow_delete` — back to back, as in `flow-shared` |
| `flow-author-project` | A `flow-author` conversation writing a flow for one project (`api/flow-project.spec.ts`): `flow_create {yaml, project_root: /tmp/harnix-fixture-project-flows}` — refused while that project is untrusted, saved in its `.harnix/flows/` once trusted — then a line of text. The test makes the project at that path, because the recording names it. Made from `flow-author-unfocused` by hand |
| `flow-ui-edit` | the flow space in the browser: one `flow-author` turn — `flow_show`, then `flow_update {flow: example-review, yaml}` with the Harnix app's `example-review` retitled "Example: reviewed in conversation" and then a line of text. Made from `flow-author-unfocused` by hand |
| `runs-a-while` | A `Bash` call that waits four seconds (in `perl`: the engine refuses a `sleep` of 2 s or more), then "waited": a turn that is still running when something is steered into it (ipdrun-13). Recorded |
| `many-turns` | `says-ready`'s one call sixty times over: a session long enough to compact (eight turns), whichever call comes next — a turn, a memory extraction, a compaction's summary — answered the same. Made by `python3` from `says-ready`, sequence numbers renumbered |
| `streams-output` | A `Monitor` call (a `code`-scene tool) whose command prints a line every quarter second for ten seconds: a running task whose output grows. Made from `leaves-a-process` by hand: the tool's name and input differ |
| `app-echo`, `app-count`, `app-config`, `app-read-project`, `app-vetoed` | The showcase application (`examples/packages/showcase`): one call to its tool `ext__example_showcase__<tool>` — `echo {text: showcase-echo-42}`, `count {key: visits}`, `config {}`, `read_project {path: README.md}`, `vetoed {}` — then a line of text. Recorded, on the binary that hosts applications with the showcase installed |
| `app-slow`, `app-slow-long` | The same for `slow {steps: 3, ms: 300}` and `slow {steps: 100, ms: 300}`: a tool that reports progress, and one still working when its turn is cancelled (recorded uncancelled, it ran past the application's call timeout, and the reply says so). Recorded |
| `app-subagent` | Two sessions: the parent calls `Agent` with the showcase's own agent type (`showcase-guide`), the sub-agent calls `ext__example_showcase__echo {text: showcase-sub-7}` and says a line, the parent says "The sub-agent used the showcase's tool.". Recorded |
| `app-crash` | The showcase's `crash {}` three times in one turn — a tool that traps, until it is set aside — then a line of text. Recorded |
| `app-board` | The showcase's `board {}`: its tool that asks the backend for its state with `host.call` (`tests/live/api/packages-backend.spec.ts`), then a line of text. Recorded |
| `app-backend-session` | One call, text only: "The showcase's backend started this conversation." — the session the showcase's backend creates and prompts (`session.start`). Made from `app-echo`'s first request by a script |
| `app-spawn-echo` | A spawned daemon's session calls `ext__example_showcase__echo {text: showcase-over-mcp}` — the showcase's tool, registered on the daemon's socket by this process — then a line of text. Made the same way |
| `app-runext` | The model calls `RunExt {command: "showcase-steps step 1"}` — the showcase's plugin command, read-only, run without an ask (`tests/live/api/packages-agent-part.spec.ts`) — then a line of text. Made from `app-echo` by hand: only the tool, its input and the text differ |
| `thinks-first` | "fixture ready" after a line of thinking that names it: the thinking row. The `says-ready` of before it was recorded again (Agix 0.1.0, the `code` scene), kept as it was because the provider of the recorded ones streams no thinking text. Hand-made in that sense: its requests are another scene's |
| `says-markdown` | A reply in markdown: a `sh` code block, a table and a link — what the conversation draws of a reply. Recorded |
| `asks-a-question` | The `code` scene's `AskUserQuestion` (header Color, options `r` red and `b` blue), answered `b`; then the model says "blue": the question card, and the answer told to every watcher (`ask_answered`). Recorded, its answer given by `api/recorded.ts` |
| `reviews-a-plan` | `permission_mode: plan`: a plan (the line Plan and a list under it), then `ExitPlanMode`; changes asked for (`PLAN_FEEDBACK` in `api/recorded.ts`), a revised plan and `ExitPlanMode` again, approved; then "plan approved". The plan's review card. Recorded, its answers given by `api/recorded.ts` |
| `enters-plan-mode` | An `EnterPlanMode` call (a `code`-scene tool, allowed without an ask), then "In plan mode.": the model putting its own session in plan mode, which the engine says in a `permission_mode_changed` frame and the composer's permission button follows. Recorded |

### Still made by hand, and why

- `thinks-first`: the provider of the recorded ones streams no thinking text.
- `many-turns`: sixty answers to whatever comes, compaction summaries included; a model would have to
  fill a context window over eight turns to make a real one.
- `sets-a-goal`: its test needs the round the engine opens after the goal to *fail* for want of a
  recording; a real recording would hold that round.
- `streams-output`: the Monitor's lines go back to the model as turns of their own, as many as the
  timing makes, so no two recordings are alike; the hand-made one keeps the one call the suites expect.
- `app-runext`: nothing stops recording it; it waits for a run of `record-fixture.mjs` on the binary
  that hosts applications, the showcase installed, as `app-echo` was made.
- `calls-a-native-tool`, the `flow-*` ones, `app-spawn-echo`, `app-backend-session`: the session is not
  one `record-fixture.mjs` makes — it lives on a template instance or a spawned daemon, or a flow's
  station or the showcase's backend creates and prompts it — and the flows' calls (`flow_submit` with
  given findings) are what the suites assert.

## Re-recording one

```sh
# with a model configured in .env
node tests/live/record-fixture.mjs <name>                                # one of api/recorded.ts, as it says
node tests/live/record-fixture.mjs <name> "<the message>"                # a new one
node tests/live/record-fixture.mjs --scene code <name> "<the message>"   # another scene
```

It records in `/tmp/harnix-fixture/<name>` (`STRICT_ROOT` in `@harnix/testkit`),
not a temporary directory, and copies the session — with any sub-agent or team
member it started — here. A new recorded fixture gets a row in `RECORDED` in
`api/recorded.ts`, with what it was recorded with.

## Two things they cannot be

**They are not strict everywhere.** The assembled prompt names the working
directory, the memory and scratchpad directories, the operating system and
the shell. The date is not a problem (the engine dates a replayed session by
its recording), but a session in a temporary directory matches nothing but
itself. So the recorded ones replay strictly only as
`api/strict-replay.spec.ts` replays them: in the directory they were recorded
in, with `SHELL=/bin/zsh`, on macOS. Every other suite replays by position,
and a divergence there is played back and logged; `HARNIX_REPLAY_REPORT=1`
fails the test it happened in instead (a diagnostic: outside the fixed
directory every call diverges on the paths). A host-settable `environment`
seam in the engine would lift this; it is filed.

**They are not a model.** A fixture answers the prompt it was recorded
against. Change what the test sends and the recorded response is still what
comes back — which is exactly why they are useful for testing *the host* and
useless for testing *the model*.
