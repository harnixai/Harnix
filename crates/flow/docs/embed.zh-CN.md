# 嵌入指南：`harnix-flow`

[English](embed.en.md)

`harnix-flow` 是流程的库：读流程定义（流程包和其中的包）和运行状态（运行记录），把一个运行一站一站往前推，并且——带上
派工器（runner）——驱动宿主的会话照流程和 skill 把活干完。它不链 Harnix 的任何 crate，也不链 Agix，整个目录可以拷进别的
workspace 用。Harnix 自己的宿主是扩展 `harnix-ext-flow`（`crates/ext/flow`），它把这个库整个转出（`pub use harnix_flow::*`），
把 Harnix 的会话、进程和审批交给派工器，再把运行接到 Harnix 的方法和主题上。

流程是什么、怎么写（站、执行者、出口条件、规则、策略与权限、门禁、钩子、包……）见[流程指南](guide.zh-CN.md)和它的各章
（[门禁](guide/gates.zh-CN.md)、[确认](guide/confirm.zh-CN.md)、[交付](guide/deliver.zh-CN.md)）；本文只讲宿主怎么用这个库。

## 1. 拿到什么

```text
crates/flow/
  Cargo.toml           每个依赖都写明版本，不从 workspace 继承
  src/lib.rs           FLOW_API_VERSION、DEFINITION_FORMAT、RUN_FORMAT，根上的名字
  src/kernel/          内核：定义、校验、引用、运行记录、引擎、件与调用的判定、确认、选路、协议层
  src/store.rs         MemStore、FileStore、Hooked
  src/packs.rs         MemPacks、DirPacks、ProjectPacks
  src/bundle.rs        包：bundle.yaml、包的命令、设置、作业、要求
  src/builtin.rs       随库带的包（feature `bundles`），由 build.rs 编进来
  src/archive.rs       结束的运行的归档，读回来核对
  src/dryrun.rs        试运行：内核放在沙箱里，外面的一切都是假的
  src/wire.rs          库自己的行（DefRow、defs_list）
  src/plain.rs         PlainExec（feature `plain-exec`）：把进程当普通子进程起
  src/runner/          派工器（feature `runner`）：把运行的活放到宿主的会话里做
    host.rs            SessionHost——派工器向宿主要什么——和经过它的东西
    mod.rs             Runner、RunnerConfig、Changed、CatalogPacks
    testing.rs         ScriptedHost：按脚本答话的宿主
    …                  派发、会话、轮、主会话、子 Agent、门禁和它们的脚本、命令、钩子、审批、worktree 与子运行的分叉、
                       git、过程目录、归档、删除、自检、信任、流程自己的工具
  src/author.rs        编写工具（feature `runner`）：在对话里编写流程、操作运行
  src/conformance.rs   每个 SessionHost 都要做到的事，对着真宿主查
  packs/examples/      一个示例流程包（example-review）：拷走库的宿主用 `MemPacks::examples()` 加载、校验、跑它
                       （内容由库自己 `include_str!`）；Harnix 把它编进应用
  packs/xforge/        一个包：规格驱动的变更，按风险三条路径（quick、solid、major）、三条线的模型、工作包、基线；说明在它的 README.md
  docs/guide.*.md      流程指南（GUIDE_EN、GUIDE_ZH 就是它）
  docs/guide/          指南的各章，`flow_guide {topic}` 整章给出（GUIDE_TOPICS）
  docs/embed.*.md      本文
  tests/               内核的测试；runner.rs（派工器对着 ScriptedHost 从头跑到尾）；conformance.rs；surface.rs、deps.rs
                       两个守卫；golden.rs 和它在 tests/golden/ 下的金样运行；xforge*.rs 跑 tests/fixtures/ 下的
                       样例项目（xforge-textkit、demo）
  examples/flowctl.rs  命令行里的库：validate、schema、dry-run、run、show
  examples/demo_seed.rs  用真内核把几个演示流程跑到几种状态，写进一个 FileStore
```

Feature：

| feature | 缺省 | 带来 |
|---|---|---|
| `runner` | 开 | 派工器、`ScriptedHost`、一致性套件、编写工具（`tokio-util`、`futures`；tokio 的 `macros`） |
| `script` | 开 | 脚本门禁、`foreach` 脚本、包的命令与自检，跑在内嵌的 QuickJS 里（`rquickjs`）；隐含 `runner` |
| `plain-exec` | 关 | `PlainExec` 与 `run_plain`：把进程当作本进程的普通子进程起，什么都不隔离（tokio 的 `process`、`io-util`）——给在本机跑流程的工具（`flowctl`）用，不给应用的会话用 |
| `bundles` | 关 | `builtin`：`packs/` 下带 `bundle.yaml` 的包（`xforge`）编进来，给宿主在每个项目里提供（见下）。不多链任何东西；关着时 `build.rs` 什么都不读 |
| `ts` | 关 | 给定义、运行记录这些类型派生 TypeScript 声明（`ts-rs`），宿主自己生成 |

**挂上内置的包。** 开了 `bundles`，`builtin::write(dir)` 把每个包写进 `<dir>/<名>/`（整个目录替换：新的二进制就是新版本的包）。
宿主建 `DirPacks` 时把 `dir` 放在最前面、最底层（`DirPacks::new([dir, …])`，在它自己的流程包目录之前）：插件或项目里同名的包
就顶替它，项目要给某一站补几句写 `<项目>/<dir>/flows/<包>/skills/<名>/local.md`。只挂一部分、或要列出带了什么的宿主用
`builtin::names()`、`files(name)`、`version(name)`、`write_bundle(dir, name)`。两个包在什么都没备的项目里都能跑：各自要项目备什么、
不备时怎样，写在它的 `README.md`。它们要 `script`、给命令门禁的宿主 `Exec`、一个布局（`${project_dir}`，放数据的制品目录）。

`default-features = false` 时这个 crate 只剩内核。带着缺省 feature，它也不经网络发任何东西、不起流程的任何进程：钩子的投递是宿主的
`HookTransport`，每个进程（命令门禁的、`plan` 的 run、`flow.exec`）是宿主的 `Exec`（§2）；它自己只起参数写死的 `git`（§2「进程」）。`tests/deps.rs` 守着缺省构建做到这一点。

### 依赖

| crate | 版本 | 用途 | Harnix 的 workspace 也有 |
|---|---|---|---|
| `serde`（`derive`） | `1` | 定义、运行记录的序列化 | 有 |
| `serde_json` | `1` | 值、输出、历史 | 有 |
| `serde_yaml` | `0.9` | 定义与件的 YAML。上游已不再维护，先沿用 | 无 |
| `schemars` | `1` | 定义、运行记录的 JSON Schema | 无 |
| `jsonschema`（无缺省 feature） | `0.49` | 输出契约、输入的校验 | 无 |
| `async-trait` | `0.1` | 宿主 trait | 有 |
| `sha2` | `0.10` | 件的摘要（钉住）、证据、归档 | 有 |
| `uuid`（`v4`） | `1` | 认领的 token、`DirPacks` 写盘时的临时文件名 | 有 |
| `tokio`（`rt`、`sync`、`time`） | `1` | `FileStore` 的磁盘操作放到阻塞池；试运行的锁；事务重试之前的停顿 | 有 |
| `tracing` | `0.1` | `FileStore` 跳过的东西要说出来；运行之外起的进程 | 有 |
| `libc` | `0.2` | macOS 上 `FileStore` 的落盘（`fsync`）；输出目录名里的本地日期 | 有 |
| `regex` | `1` | `check: text` 门禁 | 有 |
| `rquickjs`（`std`、`loader`；feature `script`） | `0.12` | 在 QuickJS 里跑脚本——和 Agix 的同一个版本：一个二进制里两份 QuickJS 的 C 库链不起来 | 有 |
| `tokio-util`（`rt`；feature `runner`） | `0.7` | 派工器的任务，跟踪、叫停 | 有 |
| `futures`（feature `runner`） | `0.3` | 把会话读成一个帧流 | 有 |
| `ts-rs`（可选，feature `ts`） | `12` | TypeScript 声明 | 有 |
| 开发：`harnix-flow`（它自己，`plain-exec`） | — | 测试经库自己的后端起真进程 | — |
| 开发：`tempfile` | `3` | 测试的临时目录 | 有 |
| 开发：`tokio`（`rt`、`macros`、`test-util`） | `1` | `#[tokio::test]`、暂停的时间 | 有 |
| 开发：`syn`（`full`）、`quote` | `2`、`1` | `tests/surface.rs` 读源码 | 无 |

两边都有的，版本写得一样（Harnix 的 `tests/crate-metadata.mjs` 查）。

## 2. 宿主要提供什么

内核不知道运行存在哪、用户是谁、谁能做什么、门禁怎么跑、进程怎么起：这些都是 `kernel::host` 里的 trait，由宿主给。

| trait | 做什么 | 库里现成的 |
|---|---|---|
| `RunStore` | 运行记录与历史的读写；`commit` 必须原子、按 rev 比较；`delete(run, rev)` 删掉一个运行（缺省拒绝） | `MemStore`、`FileStore::new(dir)`；`Hooked` 包一层，测试里改 id、拦提交 |
| `Packs` | 流程包：流程、skill、规则、策略、门禁、钩子、脚本、包和包里的文件，目录（`Catalog`：这里认识哪些 scene、程序、门禁、工具……），哪些受管 | `MemPacks`（代码里给）、`DirPacks`（目录分层，`with_builtin`、`with_plugin`、`set_plugins`、`with_writable`）、`ProjectPacks`（项目自带的流程包，项目受信才读） |
| `Authorizer` | 谁能做什么（确认、认领、交付、编辑流程……，以及编写工具读什么）；`Actor` 由宿主解释——但确认、强制放行、放行搁置的站，不论它怎么说，不是人的一律拒绝（见下） | `AllowAll` |
| `Tools` | `tool` 门禁调的只读工具 | `NoTools` |
| `Gates` | 脚本门禁用 `function:` 点名的应用自己的检查（`host` 门禁），按名字；任务级出口用 `run_for_task` | — |
| `Programs` | `kind: program` 的任务：应用代码 | — |
| `Exec` | 库要起的每个进程（命令门禁、`plan` 的 run、`flow.exec`）都经它起，档位由调用方定，能不能上网也定好；说出它守住了什么（见下） | `PlainExec`（feature `plain-exec`）、`run_plain` |
| `Approvals` | 为 `via: mcp` 的 `confirm` 出口调 MCP server 的工具（见下） | — |
| `Clock` | 现在几点 | `SystemClock`、`FixedClock`、`ManualClock`（测试） |

`Engine::new(store, packs)` 建引擎，`with_authorizer`、`with_tools`、`with_clock`、`with_lease_ms`、`with_retries`、
`with_guarded`、`with_submit_scenes`、`with_main_scene`、`with_host_agents`、`with_workspaces`、`with_layout` 配它。
`with_host_agents(true)` 表示 `kind: agent` 任务的子 Agent 由宿主自己起（`SessionHost::start_agent`，见下）：这种任务的工作项
不带会话键、用结构化输出交付、站的契约作 output schema，协议层是说给子 Agent 听的；关着（缺省）时叫主 Agent 用它自己的
`Agent` 工具交给子 Agent、拿结果用 `flow_submit` 交，在主会话的一轮里做。每个操作（`create`、`submit`、`confirm`、
`tick`……）读、算、按 rev 提交——冲突之后停一下再试，每次停得久一点，至多 `DEFAULT_RETRIES` 次（`with_retries`）——提交成功
之后才交回一个 `Outcome { value, events, work, bookkeeping }`：

- `events`：发生了什么（`EVENT_KINDS` 是全部的种类），宿主转给它的订阅者；
- `work`：提交之后要宿主去做的 `WorkItem`——`Task`（会话、子 Agent、程序或命令步骤的任务，已由 `flow:dispatch` 认领，带 token
  和它的 `writes`）、`Gate`（要跑的门禁，结果经 `gate_result` 交回）、`TaskGate`（任务级出口的门禁，经 `task_gate_result` 交回）、
  `Items`（`foreach` 脚本的工作项，经 `foreach_items` 交回）、`Approval`（要发起或轮询的外部审批，经 `approval_*` 各方法交回）、
  `Fork` 与 `Join`（建子运行的 worktree、再合回去，经 `subflow_forked`、`subflow_joined`）、`CloseSession`（一个被取消的任务
  用过的会话）；
- `bookkeeping`：只是租约往前挪了，运行的摘要没变，宿主不必重发运行列表。

把活做掉——开会话、发 skill、收交付、答权限问句、跑门禁和脚本、起进程、钩子、worktree、过程目录、归档——是派工器的事
（`harnix_flow::runner::Runner`，见下）。只用内核的宿主自己做，执行工作项时自己调 `Gates`、`Programs`；它们不交给 `Engine`。

### 谁来决定：人

确认一站、强制放行一站（不管它的条件）、放行一个搁置的站，只能由人决定。`Engine::confirm`、`force`、`release` 先于一切拒绝
不是人的 `by`（`FlowError::Denied`，「… is not a person …」），不管 `Authorizer` 准不准：能调它们的模型就能给自己的活放行。
`Actor::is_person()` 对 `PERSON_KINDS` 里的种类为真——`person`（`Actor::person(id)`，宿主所称的一个人）和 `device`
（`Actor::device(id)`，经发起调用的那台设备的一个人）。替人说话的对话（`conversation`）、交自己任务的会话（`agent`）、内核
（`flow`）、扩展或调度器，以及别的任何种类，都不是。人里面谁能决定（确认的 `who`、`Op::Confirm`、`Op::Force`、`Op::Release`）
仍由宿主的 `Authorizer` 定。
预算暂停的运行的 `Engine::resume`，以及 `Engine::switch`，同样只能由人做：别的 `by` 一样被拒绝，预算因此拦得住模型。`Engine::retry` 只在人重试时清零 `TaskRec::attempt`（重新得到完整的重试次数），模型重试不清零（用完重试的任务再得一次尝试）；`TaskRec::manual_retries` 记重试的次数。

没有面向模型的工具做这些：编写工具里一个都没有（§4），站里的会话被告知它们做不了，宿主给自己的人另开一条路（Harnix：流程
space 里的按钮，算作设备）。`via: mcp` 的 `confirm` 出口只由它的审批系统决定（`approval_decided`）：人投的票对它不算数；
一站的确认全是 `via: mcp` 时，对它的 `Engine::confirm` 被拒。

**一人审批。** 只有一个人的宿主——装在某人自己机器上的应用，确认的就是「用户」，记成 `Actor::person("user")`——打开
`Engine::with_one_approver(true)`：这时一个人批准就过 `confirm` 出口、驳回一次就驳回，不管它的 `min`、`distinct`、`reject`、
`not: [author]`、`separate` 怎么写。这些字段不读（它们指向的 `${settings.*}` 也不读，运行不会在开始时因它们停下），仍留在定义里
给要计票的宿主；`binds` 和 `timeout` 照写的算，每一票照旧记下，`via: mcp` 的出口照旧由它的审批系统决定——多人审批走那里。
`Engine::view`（以及 `Engine::get`）按这个办法计票并标明（`RunView::one_approver`；人决定的出口的 `Votes::min` 是 1）；
自由函数 `view` 照出口写的计。关着（缺省）就照出口写的计票。开不开，`Authorizer` 都照问（`Op::Confirm` 带着出口的 `who`）。

### 进程：`Exec`

流程要起的进程库自己不起。它要起的每个进程——命令门禁的命令（`sh -c <command>`）、`plan` 的 run（它们的 `argv`）、包脚本的
`flow.exec`——都是一个 `ExecRequest { argv, cwd, profile, network, env, inherit_env, timeout, stdin, keep, deny_read, readable }`，
交给 `RunnerConfig.exec` 的 `Exec::run`，它答 `ExecOutcome { code, signal, stdout, stderr, timed_out, truncated, ms,
enforced }` 或 `ExecError`（`Refused`、`NotStarted`、`Lost`）。档位（`ExecProfile`）由调用方定：`Read`（不写项目里的任何
东西——门禁、plan、自检、只读的命令、运行之外的任何命令）、`Workspace { writable }`（运行的目录、包的数据目录、站的 `writes`、
命令门禁声明的 `writable`），或 `Host`。网络关着，除非门禁或包的 `exec` 声明了；环境是它们点名的那些，减去
`RunnerConfig.env_deny` 和应用的机密；`deny_read` 里的目录不许读，`readable` 里的路径要读得到（Linux 的沙箱给每个进程一个自己的 `/tmp`，门禁的 `FLOW_CONTEXT_FILE` 在它外面时就放在这里）。能隔离的后端在 `Enforcement { backend, filesystem,
network, unmet }` 里说它守住了什么；不隔离的说 `Enforcement::none`。每个进程都记一笔：运行里记一条历史 `exec`
（`Engine::note_exec`；从不记输出），运行之外记一条 `tracing`（target `flow::exec`）；`runner::exec_record` 是这条记录的
样子，给自己也起进程的宿主照着记。

不给 `Exec` 就一个进程都不起：命令门禁和 plan 是 `error`（「the host runs no processes」），`flow.exec` 不提供（调用就抛错），
不管 `command_gates` 怎么说。`PlainExec`（feature `plain-exec`）把请求当普通子进程起，放在它自己的进程组里，到时间整组杀掉，
什么都不隔离；`run_plain(req, enforced)` 做的就是这个，给把请求包一层（沙箱的命令行）再自己起的后端用。Harnix 给的 `Exec`
走引擎的 `exec.run`，在引擎的沙箱里。

库自己起的只有 `git`，给 worktree 里的运行和读改动用：基线、改动列表（`flow.git.*` 也是它）、提交、worktree 的建与删、分叉与
合回、删运行前的检查。参数是写死的，不经 `Exec`，也就没有沙箱可依——可 git 会按仓库自己的配置起程序，所以每次都是同一行
（`runner/git.rs` 的 `git(dir)`）：`git --no-pager -c core.pager=cat -c core.fsmonitor=false -c core.hooksPath=/dev/null
-c commit.gpgsign=false -c merge.verifySignatures=false -c tag.gpgsign=false -C <dir> …`——不分页、不起 fsmonitor、不跑项目的
钩子（提交与合并另加 `--no-verify`）、不签名也不验签名（`gpg.program` 不起）。读 diff 的调用另加 `--no-ext-diff --no-textconv`
（`diff.external`、`diff.<驱动>.textconv` 不起）。仓库自己的配置（`--local`）定义的过滤器（`filter.<名>.clean`、`smudge`、
`process`）每次都换成空的、`required=false`：`.gitattributes` 选中它们时 `git add` 与检出都不起它；用户与系统配置里的过滤器
（Git LFS）照旧，那是用户的文件该怎么存，检出也带不进来。父进程 git 留下的 `GIT_DIR`、`GIT_WORK_TREE`、`GIT_INDEX_FILE` 等变量
去掉，`GIT_TERMINAL_PROMPT=0`、`LC_ALL=C`。仓库自己的配置定义的合并驱动（`merge.<驱动>.driver`）
换成 `false`：两边都改了的文件不经它合，算冲突，库的合并就停下、不改项目。

一个进程只让跑那么久的后端，在 `Exec::max_timeout` 里说（缺省没有）：门禁的 `timeout_seconds` 要得更长时就跑这么久，
它的结果带一条 `warn` 发现（规则 `timeout_seconds`），两个数都写上。Harnix 的说引擎的 1800 秒。

### 外部审批：`Approvals`

`via: mcp` 的 `confirm` 出口点名一个 MCP server，以及建审批单、读审批单的工具。内核交出 `WorkItem::Approval`；派工器调
`RunnerConfig.approvals` 的 `Approvals::call(run, server, tool, arguments)`，每一轮建一次单，之后每隔 `poll` 查一次，经
`Engine::approval_requested`、`approval_polled`、`approval_decided`（记成一次 `via: mcp` 的确认，决定者是审批系统给的名字，
带着单的引用）和 `approval_failed`（出口是 `error`，直到有人重跑这一站的检查，`Engine::rerun_gates`）报回。建好的单记在
运行里（`StationRec::approvals`）：重启后接着查，不另建。没有 `Approvals` 时这种出口是 `error`。Harnix 调它引擎的
`mcp.callTool`。

### 派工器与宿主的会话：`SessionHost`

`Runner::new(engine, host, RunnerConfig)` 建派工器；`start()` 接着做存储里说已派出、还没答复的活，把每个活跃运行的主会话
开起来或重新看住，再去找过期的租约；`stop(grace)` 让它的任务不再等（运行不取消——下次启动会接着做）。引擎每次调用的结果都经
`apply`（结果没点名运行时用 `apply_for(run, ..)`，整个 Result 用 `settle(result)`）：事件广播出去（`events()`），碰到的运行
投影进过程目录并告诉宿主（`changes()` → `Changed { runs, substantive }`，给要发主题的宿主），钩子得到通知，每个工作项起在
派工器自己的任务上。`start_run(input, by)` 照派工器的做法启动一个运行（先问信任、读包的设置、建 worktree、占输出目录）；
`delete_run(run, by)` 删一个已结束的运行（§3）；`run_command(CommandCall)` 跑包的一个命令（§3），`is_read_only` 说一次调用
写不写；`end_worktree`、`ensure_main`、`hook_status`、`agents_of`、`run_of_session`、`set_trust`、`hear`、`exec` 是宿主的
方法会用到的其余几个。`set_agents_per_run(n)`（在 `start` 之前；缺省 `AGENTS_PER_RUN`，即 4）是派工器让宿主同时为一个运行起
多少个子 Agent：其余的等位置，期间续租——比引擎在一个会话下同时跑的上限小，给主 Agent 自己起的子 Agent 留位置。

`RunnerConfig` 是宿主提供给会话的和交进来的东西：`profiles`（定义里写的场景名，目录会列出来）、`submit_profiles`（其中用
`flow_submit` 交付的）、`main_profile`、`project_profiles`（其会话需要项目的：没有项目的运行在自己的目录里做）、`guarded`
（`DEFAULT_GUARDED`）、`command_gates`（命令门禁到底能不能跑）、`env_deny`（不论门禁点名什么，都不给任何进程的变量；名字
不分大小写，可以以 `*` 开头或结尾；门禁与包自己的 `env` 前缀至少 3 个字符）、`lease_ms`、`tick_ms`、`hook_headers`（投递头的前缀；Harnix 传 `X-Harnix`）、`recording` 与
`main_recording`（回放的宿主用）、`programs`、`gates`、`approvals`、`hook_transport`、`exec`，以及 `trust`（与流程包共用的
`Arc<ProjectTrust>`）。用 `..Default::default()` 建它：字段会加。`CatalogPacks::new(&cfg, templates)` 把宿主的流程包包
一层，加上派工器要往目录里添的东西（场景、守住的工具、命令门禁跑不跑、宿主自己的模板），并给每个项目一个视图（先 `set_layout`）。

派工器只通过 `SessionHost` 这个 trait（`runner::host`）认识会话：宿主开会话、往里发话、把帧流出来、答它的问句。经过它的一切
都用流程自己的词——会话是宿主在 `open` 里给出的不透明 `SessionId`，派工器记进运行记录：

| 方法 | 宿主做什么 |
|---|---|
| `open(OpenSpec) -> Opened { id, existed }` | 按 spec 开会话，或者答回它的 `key` 已经指着的那个 |
| `lookup(id) -> Option<SessionInfo>` | 记录里记的会话还在不在（只在盘上的拉回来） |
| `watch(id) -> Watch { frames, info }` | 从现在起的帧，以及此刻是否有一轮在跑 |
| `send(id, text)` | 一条消息，排在正在跑的一轮后面 |
| `interrupt(id)`、`close(id)` | |
| `answer(id, ask, Decision)` | 答一个权限问句：`Allow`，或 `Deny { reason }` |
| `note(id, Note)` | 往会话记录里写一张给人看的卡片（`flow_propose` 的提案） |
| `project_trusted(root)` | 项目是否受信（Harnix 问它的引擎） |
| `agent_tasks(parent, tag) -> Option<Vec<AgentTask>>` | `parent` 下标着 `tag` 的子 Agent 现在的样子，旧的在前（以最新的为准）：主 Agent 为子 Agent 任务起的，按它那次 `Agent` 调用的 `description` 标（`agent_tag(run, station, task)`）；派工器让宿主起的，按 `AgentSpec::tag` 标；宿主分不出时 `None`——主会话对子 Agent 任务的 `flow_submit` 于是照它说的收下；起子 Agent 的宿主必须分得出（缺省 `None`） |
| `run_over(run)` | 运行结束了：宿主专为它做的东西可以收回（缺省什么都不做） |
| `run_deleted(run, sessions)` | 运行在删除：它的会话（主会话、按键共用的、任务自己的、子 Agent 的）和宿主为它留的别的东西可以删；续删时会再问一次，会话已经没了不算错（缺省什么都不做） |
| `starts_agents()` | 宿主自己起不起子 Agent；引擎 `with_host_agents(true)` 时必须起，否则每个子 Agent 任务都失败并说明（缺省 `false`） |
| `start_agent(AgentSpec) -> AgentStarted { task, agent }` | 在 `spec.parent`（运行的主会话）下立刻起一个子 Agent；那里正跑着太多时答 `AgentError::Busy`（派工器过一会儿再起，不算失败），其余答 `AgentError::Host`（这次尝试失败）（缺省拒绝） |
| `stop_agent(parent, task)` | 停掉它；已经结束的答 `Ok`（缺省什么都不做） |

`OpenSpec` 带 `key`（任务自己的会话 `flow:<run>/<station>/<task>@<token>`，共享的 `flow:<run>#<key>`，主会话
`flow:<run>@main`）、`run`、`main`、`profile`、主会话的 `title`、`project_root`、`Placement`（模型、provider、`effort`，
以及 `instance`/`template`/`params`/`space`——宿主自己解释的名字，不认识的要拒开，不能悄悄忽略）、`asks`（这些工具模式的
每一次调用都必须作为 `Frame::Asked` 送来）、`output_schema`（`Delivery::StructuredOutput` 时）、`delivery`、`shown_in`、
`recording`、`tools`（要注册的流程工具，§4）、`deny_read`（会话不许读的目录，绝对路径：在自己 worktree 里的子运行读不到
父运行和兄弟子运行的 worktree——宿主在沙箱里也要拒读，不只在它的文件工具里；Harnix 把它们交给引擎作会话的读禁止）、`deny_write`
（会话的写文件工具不许写的目录，绝对路径：运行的过程目录与它的包的数据目录，后者只由包的命令和归档写——数据目录与包同名、
运行的目录在它里面时，列的是它此刻有的和它的 `archive/`，不含 `runs/`；Harnix 交给引擎作写工具的禁止，派工器被问到这样的写时也拒，
不看权限），以及
`token_budget`（任务自己的会话：这一站的预算，每次尝试都一样，给能按会话设上限的引擎——Harnix 把它交给 Agix 的
`session.token_budget`；无论如何内核都按它把所有尝试合计起来管住这个任务）。它是 `#[non_exhaustive]`：只加字段，不删。
引擎在预算处截住的一轮，最好报成带用量的 `TurnEnd::Error { retryable: false, kind: TurnEnd::BUDGET_EXCEEDED, .. }`：这个
任务失败、之后不再尝试，花的 token 照记——记下的再少也一样，因为引擎可能一次模型都没调就截住。

`Frame` 是宿主报告的会话动静：`TurnStarted { turn, text }`、`ToolCall`、`ToolResult`、`Asked { turn, ask, call, tool,
paths, agent }`、`AgentStarted`、`AgentEnded`、`TurnSettled { turn, end: TurnEnd, output, usage }`、`AgentTask(AgentTask)`、
`AgentAsked { task, agent, ask, call, tool, paths }` 和 `Lagged`。两个 `Agent…` 帧是派工器让宿主起的子 Agent 的，出在父会话
的帧里，不属于任何一轮（`turn()` 为 `None`）：`AgentTask` 在它起来、状态变了、结束时各来一次——`task`、`tag`、`agent`（它
自己的会话）、`status`（`AgentStatus`：`Running`、`Waiting`（等回答）、`Done`、`Failed`、`Stopped`）、它用结构化输出交的
`output`、它自己的模型调用的 `usage`（结束时记到它的任务上，只记一次：父会话的轮次里不能再含它）、`error`；`AgentAsked` 是它
问的权限问句，带它的 `task`，不知道时带它自己的会话 `agent`。`agent_tasks` 答的也是 `AgentTask`，两种子 Agent 都是。
`AgentSpec`（`#[non_exhaustive]`）是派工器起子 Agent 用的：`run`、`parent`、`tag`（`flow:<run>/<station>/<task>@<token>`，
每次认领一个；同一次认领下为补正输出再起的子 Agent 用同一个）、`prompt`（协议层、规则、skill）、`description`、
`agent_type`、`model`、`provider`、`output_schema`（站的契约，引擎按它校验输出）、`disallowed_tools`（`flow_submit`）、
`token_budget`（任务还剩多少；引擎在这里截住的子 Agent 以 `failed` 结束、`error` 以 `budget_exceeded` 开头，任务失败、之后
不再尝试）、`deny_read` 与 `deny_write`（运行的，同 `OpenSpec` 的）和 `writes`（为这个任务解析好的站的 `writes`：派工器按它答子 Agent
关于写的问句，能在沙箱里把子 Agent 限在其中的宿主照着限）。`TurnEnd` 是 `Done`、`Interrupted` 或
`Error { retryable, kind, message }`——不会好转的失败（没凭据）立刻让这次尝试失败；可能会好的（限流）当作一轮什么都没交。
`HostError` 是 `Gone`（尝试失败：「the session went away」）、`Refused`（尝试失败并带原因）、`Unavailable`（派工器放弃、
不记失败；租约过期后下次启动恢复）或 `Other`（记日志，当 `Unavailable`）。

一轮的 `usage`（`Usage`）是它的模型调用花的：输入、输出、缓存读与写，以及 `by_model`（模型 → `Tokens`）——调用实际去的各个
模型各花了多少，宿主按引擎每次调用的 `served` 模型填（会话自己的调用与它的子 Agent 的）；说不出去了哪的（旁路调用）不在里面，
所以各项加起来可以少于合计。`Usage::budgeted()` 是 token 预算算的那些（输入、写入缓存的、输出）。每一轮的 token 只记一次，
记在它做的任务上或运行上：任务自己的会话按它的轮记，主会话按看着它的那一路记（关会话之前等最后一轮收尾，至多 30 秒），
派工器起的子 Agent 在它结束或被停时记。

**契约**（派工器依赖的；一致性套件查它，§5）：

- 帧按顺序到达：`TurnStarted(t)` 先于 `t` 的一切，`TurnSettled(t)` 最后。宿主落后了可以掉中间的帧，用 `Lagged` 说一声；
  **不能掉 `TurnSettled`**。
- `open` 幂等：同一 `key` 再开答同一个 id，`existed: true`；同一 key 配别的 spec 是 `Refused`。做得到的宿主（Harnix，id 从
  key 推出）跨自己的重启也保持；做不到的至少在进程内保持。
- `send` 排队：正在跑的一轮不被打断，一次 send 起且只起一轮，它的 `TurnStarted.text` 就是发出的文本（派工器靠它在主会话里
  认出自己的轮）。
- `interrupt` 对空闲会话是 `Ok`；对运行中的一轮，之后必有 `TurnSettled { end: Interrupted }`。`answer` 对轮已结束的问句是
  `Ok` 或 `Gone`。`close` 之后，看着它的流结束，`send` 得 `Gone`。
- 只有权限问句作为 `Asked` 送来；要话的问句（模型的、MCP server 的）是人的。宿主为 spec 的 `asks` 点名的工具发 `Asked`，
  也为它自己拦下的（项目外的写、保留目录里的写）发。
- `deny_read` 点名的，会话用什么工具都不读；`deny_write` 点名的，会话的写文件工具不写。
- 派工器只靠不再等来停，从不要求宿主取消。任务结束时轮还在跑的，打断并等它结束（30 秒），会话才给下一个任务。
- 分得出子 Agent 的宿主对主 Agent 自己起的也答 `agent_tasks`，按它那次 `Agent` 调用给的 description；从没调过的 description
  什么都不答。
- 起子 Agent 的宿主把每个子 Agent 从起到结束都作为 `AgentTask` 报在父会话的帧里，带上它的 `tag`（至少带 `task`）；主 Agent
  自己起的子 Agent 照旧（`AgentStarted`、`AgentEnded`、带 `agent` 的 `ToolCall`）。子 Agent 的权限问句作为 `AgentAsked` 送来，
  带它的任务，宿主只知道它的会话时带会话；认不出是哪个子 Agent 的问句不发 `AgentAsked`，留给人答。`answer` 发到父会话。
  收到 `Lagged` 后，派工器对它等着的每个子 Agent 问一次 `agent_tasks`；宿主不认识了的，在同一次认领下再起一次。只有认领丢了
  （任务取消、过期、运行结束）派工器才调 `stop_agent`；派工器停下时子 Agent 照跑，下次启动按 tag 接回。
- 带 `ToolReply::end_turn` 的工具回答结束这一轮（§4）。

`ScriptedHost`（`runner::testing`）是按脚本的轮（`Turn::{Ends, Runs, Asks, Errors, Spent, Delegates}`，按站、主会话、
共享键）答话的 `SessionHost`：有了它，派工器不用模型就能把整个流程包从头跑到尾（`tests/runner.rs`、`examples/flowctl.rs`）。
`Turn::Delegates { description, output, then }` 演主 Agent 的一次 `Agent` 调用；`agent_task(tag, task)` 与
`tells_agent_tasks()` 说 `agent_tasks` 对这些答什么。`agent(station, starts)` 给它起的子 Agent 写脚本，每起一次用一个
`AgentScript::{Hands, Ends, Fails, Runs, Asks, Busy}`；`agents_started`、`agents_now`、`agents_running`、`agent_stops`、
`finish_agent`、`spend_agent`、`forget_agent`（引擎重启过）是测试看它们、动它们用的；`interrupted_turns_spend(u)` 让被打断的
轮像引擎的那样稍后才收尾、花掉 `u`。

### 它在项目里写在哪：`ProjectLayout`

库没有自己的项目数据目录名，也不知道 worktree 放哪：由宿主给，`ProjectLayout { dir, worktrees_root, branch_prefix,
agent_dirs, runs, artifacts, process_in_artifacts, commit_word }`（`Engine::with_layout`；没有缺省值；用 `ProjectLayout::new`
和 `with_*` 建）。Harnix 给的是 `.harnix`、流程扩展数据目录下的 `worktrees`、`harnix/flow`，以及引擎沙箱允许会话写的 `.harnix/`
子目录（`with_agent_dirs`），过程目录用缺省的 `runs`，制品目录 `harnix`（`with_artifacts_dir`：包的运行自己的目录和包的数据），
提交词 `Harnix run`；
在 Harnix 上做的带品牌的应用给的是它自己的 `.<product_id>`、`<name>/flow`、`<product_id>` 与 `<name> run`。
Codix 给的是
`ProjectLayout::new(".codix", <repository root>/.wkts, "codix/flow").with_agent_dirs(["state/scratchpad", "state/memory"]).with_runs_dir("state/codix/runs")`。

```text
<project>/<dir>/flows/          项目自己的流程包，随项目提交（ProjectPacks::new 收这个布局；
                                项目受信才读）
<project>/<dir>/<runs>/<run>/   运行的过程目录（<runs>：缺省 `runs`，`with_runs_dir` 改；
                                相对数据目录）
<project>/<artifacts>/runs/<run>/  有 `with_artifacts_dir` 时：包的运行自己的目录
                                （它的 `${output_dir}`），随运行建；有 `with_process_in_artifacts`
                                时每个运行的过程目录改在其中的 `_run/`
<project>/<artifacts>/<bundle>/ 包的数据目录（`${data_dir}`），归档在
                                `archive/`
<worktrees_root>/<run>/         运行的 worktree，分支 <branch_prefix>/<run>：在宿主的状态目录里，
                                或在项目里（git 忽略它时）
```

`with_commit_word(word)` 是运行的提交开头的词（不给就是 `DEFAULT_COMMIT_WORD`，`Flow run`）：分叉、交付、合回的提交落在
用户的历史里，所以宿主写自己的名字。每个自动提交都以它开头：`<词> <运行> (<流程>): …`、`<词> <运行>: before merging <分支>`，
合并提交是 `<词> <运行>: merge <分支>`。

制品目录是包的：别的流程的运行在那里什么都不建，包的运行启动时才建它（连同它的 `.gitignore`）。`with_process_in_artifacts(true)`
把每个运行的过程目录放进它在那里自己的目录（`<artifacts>/runs/<run>/_run/`），给想让一个运行留下的东西都在一处的宿主；这时
不往数据目录里写。`ProjectLayout::process_dir(base, run)` 说一个运行的在哪。

项目数据目录可以和别人共用——Harnix 的 `.harnix` 与它的引擎共用，引擎在那里放设置、记忆和它自己的 worktree——所以库在里面
只用 `flows/` 和过程目录，别的不碰，`.gitignore` 只加自己那一行。

**过程目录不进仓库。** 第一个任务启动时（worktree 运行在建 worktree 之前），库先问 git 过程目录是否已被仓库的规则忽略
（`git check-ignore`，对着 `<dir>/<runs>/`）：已忽略的——比如落在引擎的 `state/` 下——什么都不写；没被忽略、或者问不了 git
（没装、不是仓库）时，往 `<dir>/.gitignore` 补一行过程目录的相对路径（缺省就是 `runs/`），文件里别的行不动。包的运行自己的
目录照样不进仓库：运行启动时 `<artifacts>/.gitignore` 补一行 `runs/`（有 `with_process_in_artifacts` 时只有这一行）。
`runner::ignored_places(project, layout)` 逐个问 git 这些地方，给宿主的自检告诉人哪个没被忽略。这个文件来自克隆的仓库，所以：`<dir>` 本身是符号链接、或解析到项目外的，
不写；`.gitignore` 用 `O_NOFOLLOW` 打开，是符号链接的不动，也不碰它指向的文件。写不了只记日志，运行照常。

**worktree 可以放在项目里**（`<repository root>/.wkts/<run>`，和引擎自己的 worktree 放一起）：仓库要忽略那个目录（Agix 把
`.wkts/` 加进仓库根的 `.gitignore`）——库不替它加，没忽略时只在日志里说一声。库不依赖 worktree 在项目外：过程目录按运行
记下的项目推算，不看 worktree 在哪；提交 worktree 里的改动时，worktrees_root 在仓库里的那个位置（`.wkts/`，引擎的子 Agent
的 worktree 放在那里）和项目数据目录一样不提交；git 已经不认识的 worktree 目录，只有在 `worktrees_root` 下面（解析符号链接
之后、不是根本身、不含项目）才当作运行的删掉，别处一概不删。库不把 `worktrees_root` 算进 `reserved`：项目里的任务写到别的
运行的 worktree 里，由引擎的守卫管。

判定一次调用（`judge_under`）时还要给出「在项目里、但算项目外」的目录（`Call::reserved`；`ProjectLayout::reserved(root)`
给的就是项目数据目录）：任务的工具碰不得，除非有一条 `allow` 的 `paths` 指到它里面——写 `${workspace}/**` 的不算。其中宿主
点名为会话自己的子目录（`Call::agent_dirs`；`ProjectLayout::agent_dirs_in(root)`）按项目里的普通路径判。宿主自己往那里写的
东西（编写工具存的流程、过程目录）不经判定。站的 `writes`（glob 列表）再收窄任务在项目里的写：`WorkItem::Task::writes`
带着解析好的（`WriteScope`），自己判定调用的宿主在 `judge_under` 之后调 `narrow_writes(&scope, verdict, &call, station)`。

### 会话是怎么开的

会话任务的 `WorkItem::Task` 带一个 `Placement`：模型、provider、`effort`（模型推理多用力，取值见 `EFFORTS`；不写随宿主的
设置），以及会话放哪（`instance`、`template`、`params`、`space`——宿主自己解释的名字；不认识的宿主要拒开，不能悄悄忽略）。
宿主照它开会话，再告诉内核开的时候用了什么：`attach_session(.., session_key, opened_with, ..)`、`attach_main(run, session,
opened_with)`。运行把它记在键上（`BoundSession { id, opened_with }`）：同一个键后来的任务先和它比对，一样才在那个会话里做。
`opened_with` 是宿主自己的 JSON，内核只负责记着。

`CreateIn::shown_in` 是宿主还把运行的主会话展示在哪——宿主起名的地方（Harnix：流程的 space 之外的一个 space）；内核把它记在
运行上。

## 3. 存储、流程包，以及在项目里写什么

- **运行**：一个 `RunStore`——`FileStore::new(dir)` 在 `dir` 里放 `<id>.json`、`<id>.history.jsonl`、`ids.json` 和
  `FORMAT`；`MemStore` 给测试和试运行。`RunQuery` 按流程、状态、主题、父运行、项目和 `ended_before`（毫秒；没结束的运行
  不匹配）筛。历史的一条可以记下它出自哪一轮、它的任务交给了哪个子 Agent（`History::turn`、`agent_task`、`agent_session`），
  由引擎的 `*_from` 方法按 `Correlation` 写；加上会话的 id，它们就是按轮次、按任务的账本拿来关联的键。`RunSummary::sessions`
  列出运行的会话，子 Agent 自己的也在其中。
- **删除已结束的运行**：`Engine::mark_deleted(run, by)` 在一次提交里把它和它下面所有运行标成删除中（`RunRecord::deleting`）——
  其中有还在跑的就拒绝，消息里写明是哪个、在什么阶段——按先子后父交回；标了的运行其他操作一律拒绝，`list` 也不列，除非
  `RunQuery::deleting` 只要它们。之后 `Engine::forget(run)` 删掉记录与历史（`RunStore::delete`，事件 `run.deleted`），先子
  后父。内核不碰文件：用派工器的宿主调 `Runner::delete_run(run, by)`，它做这两步，中间一个运行一个运行地收拾它留下的东西——
  派工器为它记着的、它的会话（`SessionHost::run_deleted`）、过程目录、它在制品目录里自己的目录（`<artifacts>/runs/<run>/`，
  其中有 `_run/` 就先删它）、没有项目的运行自己的目录、它的 worktree 与分支（子运行自己的，以及子运行结束时留下的分支，都在其中）。
  worktree 有没提交的改动（或输出目录里有 git 忽略的文件）、分支上有项目 `HEAD` 里没有的提交，就留下；没有项目的运行的目录里
  有交付物或包的数据目录，也留下；输出目录从来不删——只有流程包运行自己的目录，在运行归档之后删：归档里有它交付的东西，归档从来不碰。
  包的数据目录正在被写（命令、归档）时什么都不删：那是 `failed: data_dir`。交回
  `Deleted { runs: [DeletedRun { run, deleted, removed, kept, failed }] }`，每项是 `Item { what, path, branch, why }`。
  `failed` 里有东西，这个运行就保持标记（`deleted: false`）：再删一次接着做，做过的每一步都已是做完的样子。
- **流程包**：一个 `Packs`——`DirPacks::new([dirs…])` 从分层目录读 `flows/*.yaml`、`skills/<name>/SKILL.md`、`rules/*.md`、
  `policies/*.yaml`、`gates/*.yaml`、`hooks/*.yaml`、`scripts/*.js` 和包（`with_writable` 指定可写的一层，`with_builtin` 垫一个
  `MemPacks`，`with_plugin` 挂插件的只读一层，`with_catalog` 给宿主认识的名字）；派工器用 `CatalogPacks` 再包一层。
- **包**（模块 `bundle`）：流程包目录里带 `bundle.yaml` 的子目录是一个包——一个或几个流程加它们用的全部件，对外叫
  `<bundle>/<flow>`（`flow.yaml` 就叫包名）和 `<bundle>/<name>`；流程里写的名字都改成包里的（`bundle::qualify`），不往别处找。
  项目里带 `bundle.yaml` 的包整包代替下面同名的那个；不带的目录只给 skill 加 `local.md`。`Packs::bundle_file` 读包里的文件
  （`templates/`、`commands/`、`lib/`）。运行的 id 由流程名把 `/` 换成 `.` 得来。`bundle.yaml` 写的是（`BundleMeta`）：
  `requires: {app: ">=x.y.z", flow_api: N}`（`BundleRequires::unmet(app, version)` 对着宿主自己的名字与版本、以及库的
  `FLOW_API_VERSION` 查它；宿主用 `Engine::with_app(name, version)` 说自己是谁，不满足的包按它的流程名、按包名都起不了，
`Engine::route`、`resolve_start`、`create` 都拒并写明哪一项不够——`Engine::bundle_unmet` 是这张单子；不说的宿主只查
`flow_api`）、`flows`（它们的顺序）、`start: {route, triage}` 与 `pace`、`commands`、`settings: {file,
  defaults}`、`exec: {network, env}`、`doctor`、`jobs`、`archive`。包的命令名、流程名和站 id 是一个空间（`help`、`status`
  保留）；宿主的命令行拒哪些名字，是宿主的事。
- **包的命令**：`commands/<name>.js`，在 `bundle.yaml` 里声明（一个列表：所有子命令都算会写；或
  `{name: {read_only: [first args…], description}}`），随运行钉住；在库的 QuickJS 里跑，只写得了运行的目录（`_run/` 除外）
  和包的数据目录。`Runner::run_command(CommandCall { bundle, command, args, run?, by: CommandBy { kind: person |
  model | station, id }, project_root?, … })` 有无运行都能跑（没有运行：用当前的包，只写数据目录；第一个参数声明为只读的调用
  拿到一个一写就抛的 writer；运行之外模型只能做这些）。同一个包数据目录的写入跨运行串行。
- **包的设置**，按运行钉住：`start_run` 读项目里的文件，合并到缺省之上并钉住（`Prepared::settings`、`Pinned::settings`）。
  文件的路径可以从 `${project_dir}` 起（`bundle::PROJECT_DIR_REF`、`SettingsDecl::path`），即布局的 `dir`：同一个包在 Harnix 里读
  `.harnix/governance/x.yaml`，在 Codix 里读 `.codix/governance/x.yaml`；
  `confirm` 出口的 `min`、`reject`、`separate` 和 `not` 可以写 `${settings.<path>}`（`OrSetting`），运行启动时核对。
- **制品与归档**：有制品目录时，包的运行在 `<artifacts>/runs/<run>/` 里做，派任务之前按模板把交付物放进去；结束的运行归档到
  `<data_dir>/archive/<name>/`，带一个 `record.json` 列出每个文件和它的摘要，运行记下它（`RunRecord::archive`、
  `Engine::note_archive`）。`archive` 模块读回来核对：`verify(dir, ledger)`、`ledger_record`。`record.json` 里证据的路径相对归档
（worktree 里的运行也一样，合回之后照样对得上）；记录引了摘要、归档里却没有那个文件的（门禁读了项目里运行目录之外的文件）列在
`ArchiveReport::unchecked`，不算对不上。
- **包的自检**：`doctor(packs, layout, bundle, project)`（feature `script`）在运行之外为一个项目跑包的自检脚本，只读，回一个
  `DoctorReport`（`findings` 分 `info`、`warn`、`error`，每条带一句给人看的 `fix`）；`doctor_with(…, Some(&DoctorExec))` 让它
  经宿主的 `Exec` 起进程。
- **包建议的作业**（`bundle.yaml` 的 `jobs`，`JobDecl`）：只查形状（作业可写 `time_zone`，是它的 cron 所在的 IANA 时区）；库一个都不跑——把它们加进项目的日程是宿主的事。
- **没有项目的运行**：`Engine::with_workspaces(dir)`——没有项目、又需要目录的运行（`project_profiles` 场景上的会话、门禁、
  输出目录）得到 `<dir>/<run>`。既没有项目、也没有这样的目录的运行没有自己的地方，进程工作的地方什么都不建。
- **在项目里**（`ProjectLayout`，见上）：项目自己的流程包在 `<project>/<dir>/flows/`，受信时才读；每个运行的过程目录
  `<project>/<dir>/<runs>/<run>/`——`task.json`（运行现状，每次变化重写）、`flow.yaml`（启动时钉住的定义与件）、
  `stations/<station>/` 里每次交付（`output.json`，或每个任务一个 `<task>.json`）、命令门禁的 `context.json` 和
  `gate-<gate>.log`；仓库没忽略它时 `<dir>/.gitignore` 补一行它的相对路径（缺省 `runs/`）。没有项目的运行在自己的目录下同样是
  `<dir>/<runs>/<run>/`。运行的输出目录（启动给的 `output_dir`，否则流程的，否则 `flows/${flow}-${date}${seq}`）启动时建在
  项目里（worktree 运行建在它的 worktree 里）。
- **worktree**（`workspace: worktree`）：启动时从项目的 `HEAD` 建 `<worktrees_root>/<run>`，分支 `<branch_prefix>/<run>`
  （`RunRecord::base_commit`）；运行结束后 `Runner::end_worktree(run, how, by)` 把分支合进项目当前分支（能快进就快进，否则合并
  提交；冲突是 `EndError::Conflict { files, .. }`，项目不动）、保留分支，或丢弃。worktree 里的项目数据目录不提交，只有它的
  `flows/` 提交。父运行在 worktree 里时，`workspace: worktree` 的子运行有自己的 worktree，从父运行的 worktree 在一个分叉提交上
  分出，交付时合回去（`WorkItem::Fork`、`WorkItem::Join`）；它的会话读不到父运行和兄弟子运行的 worktree（`deny_read`）。
- **插件**：`DirPacks::with_plugin(name, dir)` 挂一个插件带来的流程包（布局同上），只读；`set_plugins(Vec<PluginPack>)` 在用着
  的时候换掉整个插件层（插件装上、停用、卸载之后），`plugin_list()` 读回来；`Packs::set_plugins` 让包着它的 `CatalogPacks` 或
  `ProjectPacks` 也转得过去。`PluginPack { name, dir, governed }` 可以管它的流程（`Governed::No`、`All`，或 `Only` 一组流程；
  已经挂上的用 `with_governed`）：受管的流程和插件带来的每个件，在每个项目里都是插件的——项目里同名的被挡下
  （`Withheld::Governed`），存不进去；这样的运行是 `RunRecord::governed`，`Engine::force` 拒绝它。叠加顺序从上到下：项目自己的
  （`ProjectPacks`）> 可写层 > 插件（按插件名）> `DirPacks::new` 的目录 > `with_builtin`。插件的流程和件的来源是
  `Origin::Plugin`，插件名由 `Packs::source(flow)`、`Packs::part_source(kind, name)` 给（`DefRow::source`、各行的 `source`）；
  可写层再存一份的是 `Origin::Override`（`source` 仍是那个插件：删掉覆盖回到它那份）。两个插件有同名的流程或件，插件名排在
  前面的胜出；输了的流程记在 `withheld_flows` 里（`Withheld::Shadowed`，一个名字一条——这个名字照常提供、照常能启动，列表里
  也只有胜出的那一行），流程和件的明细在 `DirPacks::shadowed()`（`Shadowing { kind, name, plugin, by }`）。同一个插件名再挂
  一次，换掉它的目录。插件停用或卸载之后，它的流程不再提供；已经在跑的运行照常跑完——定义、策略、门禁、脚本和命令启动时就钉在
  运行记录里；skill 和规则在派活时才读（进站时只钉摘要），插件带走的那份在之后的任务消息里就没有了。Harnix 自己挂：流程扩展
  读每个启用的 Agix 插件 `plugin.toml` 里的 `[x-harnix-flows] dir = "…"`（相对插件根目录；出了根目录的拒绝），每次读取都带上
  整组调 `set_plugins`。
- **钩子**：运行的每个事件告诉流程包（和项目的）里想要它的钩子，经宿主的 `HookTransport`（`RunnerConfig.hook_transport`；
  一次尝试至多 `HOOK_TIMEOUT`）`POST` 出去，头是 `<prefix>-Event`、`-Delivery`、`-Timestamp`，有 `secret_env` 时还有
  `-Signature`（`<timestamp>.<body>` 的 HMAC-SHA256）；`Runner::hook_status()` 列出每个钩子和它最近一次投递。库里没有 HTTP
  客户端：不给 transport 就不投递，每个钩子的状态里写明。`flowctl` 把每次投递打印出来（`PrintHooks`）；Harnix 的流程扩展
  自己投递（`docs/harnix-ext.md`）。
- **开发用的换钉**：`Engine::repin(run, by)` 把没结束的运行换钉成它的流程在流程包里现在的样子，留着它的设置与各站的记录。
  只给开发包用：宿主决定什么时候调，不提供给任何模型。

### 包的 JavaScript：import 与 `flow.*`

包的脚本（`scripts/*.js`：门禁、plan、`foreach` 的工作项、自检）和命令（`commands/*.js`）在库的 QuickJS 里跑（feature
`script`）。

- 它们可以按相对路径 `import` 同一个包里的别的文件（`../lib/specs.js`）；`lib/` 是该放的地方。裸的说明符（`fs`）、出了包的
  路径，或包之外的流程里的任何 import，都是错误。运行的脚本和命令 import 的东西随运行钉住（`Pinned::libs`）；加载器只读这些。
- `flow.yaml.{parse, stringify, parseFrontmatter, stringifyFrontmatter}`、`flow.glob.{test, filter}`（纯函数；
  `flow.glob(pattern)` 列文件）、`flow.path.*`（同 `path.posix`）、`flow.sha256` / `flow.hash.sha256`（只收字符串）、
  `flow.json.validate(schema, value)`。
- `flow.git.base()`（`RunRecord::base_commit`，也是 `${base_commit}`）、`flow.git.head()`、`flow.git.changed({since?})`
  （之后提交的、暂存的、未暂存的和未跟踪的；排好序；不含布局点名的——制品目录、数据目录）；`flow.runs.list({bundle?,
  active?})` 与 `flow.runs.get(id)`（项目的运行的一份快照）。
- `flow.settings`：运行钉住的包的设置（没声明设置的包是 `{}`）；运行之外的命令和门禁试跑里，是项目里的文件此刻合并在缺省之上
  的样子。
- `flow.project.dir`：布局给的项目目录名（`.harnix`），相对工作目录；没有布局时是 `null`。引用里同样是 `${project_dir}`（门禁的
  `params`、skill 正文、门禁脚本的 `input.project_dir`），命令门禁的环境里是 `FLOW_PROJECT_DIR`。
- `flow.exec({argv, cwd?, timeout_seconds?, stdin?})` → `{code, signal, stdout, stderr, timed_out, truncated, ms,
  enforced}`，经宿主的 `Exec`：只收 argv（没有 shell），`cwd` 在脚本的目录里，每路输出至多 4 MiB（留开头；`truncated`），
  时限至多是脚本剩下的。档位按调用方：门禁、plan、`foreach`、自检的脚本，只读的子命令，运行之外的一切命令 → `Read`；运行里
  会写的子命令与命令步骤 → `Workspace`（运行的目录、包的数据目录、站的 `writes` 每条的固定前缀）。网络与环境按 `bundle.yaml`
  的 `exec` 声明的，减去宿主的拒绝表。只在 `command_gates` 开着、给了 `Exec`、项目受信时提供。退出非 0、被信号杀、超时是回答；
  被拒、起不来、调用写错抛错（`code: "exec"`）。

## 4. 流程自己的工具，和它答的问句

每个流程会话都有流程自己的工具——`flow_state`、`flow_submit {output}`、`flow_propose {kind, to?, reason}` 和
`flow_command {command, args, run?}`（包的命令）——由宿主注册给会话（`OpenSpec::tools` 带着它们的 spec；没有派工器时
`runner::tool_specs()` 也给），每次调用带上会话 id 转给 `Runner::tools().call_in(session, tool, input, CallAt { turn,
project })`（`call` 不带 `CallAt`）：派工器找到这个会话在做的任务，用文本答，`ToolReply { text, is_error, end_turn }`。
`CallAt::turn` 是调用所在的那一轮，写进运行的历史；`CallAt::project` 是会话不服务任务时 `flow_command` 为哪个项目答——主对话
在运行之外以 `bundle:command` 跑包的命令，`command_tool_spec()` 只给这一个工具的 spec。Harnix 把它的每个场景包成
`flow-<scene>`，加上这些工具；走引擎 RPC 的宿主把它们注册为会话的宿主工具，同样答每次调用。

**收下的交付结束它那一轮。** 被接受的 `flow_submit` 带 `ToolReply::end_turn`——站自己的会话和主会话都一样（主会话的每一轮都是
一个任务的）——拒收的从不带，模型改了再交。宿主带着这个回答结束发起调用的那一轮，之后不再调模型（走 RPC 的引擎：工具结果的
`end_turn`；Harnix：Agix 的 `end_turn`，这一轮以 `ended_by_tool` 完成）。不结束的话，这一轮会再调一次模型，而最后一站的那一轮
会在运行关闭时被半路停下：整份 prompt 白付，记成 `cancelled`。不理这个标志的宿主也不过如此。协议和 `flow_submit` 的说明都叫
模型先把别的事做完。

任务的权限问句由派工器来答：宿主开会话时要让 `OpenSpec::asks` 里的工具（每个守住的工具和流程的权限点名的每个工具；
`ask_rules(&asks)` 就是 Harnix 交给引擎的规则表）的每次调用都作为 `Frame::Asked` 送来，派工器按这一轮所做任务的权限经
`SessionHost::answer` 答——`allow` 放行，`deny` 带原因拒绝，`ask` 留给人（运行等 `approval`；宿主照常把问句给人看）。
没有任务拥有的轮（人在和主 Agent 说话）的问句派工器不答。

### 编写工具：`author`

在对话里编写流程、操作运行的是另一组工具，在 `harnix_flow::author`（feature `runner`）：`flow_list`、`flow_show`、
`flow_schema`、`flow_validate`、`flow_create`、`flow_update`、`flow_delete`、`flow_part_set`、`flow_part_delete`、
`flow_dry_run`、`flow_gate_try`、`flow_start`、`flow_guide`、`flow_runs`、`flow_run`，以及操作运行的 `flow_pause`、
`flow_resume`、`flow_cancel`、`flow_rework`、`flow_retry`、`flow_switch`（`RUN_TOOLS`）。没有确认、强制放行、放行搁置的站的
工具：那些是人的（§2），`flow_run` 叫对话去问用户。宿主把 `author::tool_specs()` 注册给允许编写流程的对话——每个宿主里名字、
参数、文字都一样——每次调用转给 `AuthorTools::call(session, tool, input, &by)`；`AuthorTools::new(&runner, sandbox, host)`
在派工器建好之后建。工具经引擎、派工器（真的启动、项目的信任）和试运行的 `Sandbox` 做事，用文本答（`ToolReply`）。

- **目标**：作用于流程的工具在 `flow` 里给出流程，作用于运行的在 `run` 里给出运行。不给时用宿主的「当前」
  （`AuthorHost::current`、`current_run`）；都没有就拒绝，文字是 `AuthorHost::no_current`。把一个对话绑在一个流程上的宿主
  用 `AuthorHost::pinned` 说明：点名的不是当前流程、运行属于别的流程，都拒绝（Harnix：对话旁边选中的流程）。
- **作用域**：工具动手之前，以 `by`（宿主给的 `Actor`，带着调用的会话；操作运行的工具是 `CONVERSATION_KIND`，不是人）问引擎的
  `Authorizer`：`read_flows`（列表、schema、校验）、`read_flow`（查看）、`list_runs`、`read_run`（带运行）、`dry_run`、
  `edit_flow`/`edit_part`（写任何东西之前），以及照旧在引擎里问的——启动的 `create`、带运行的各个运行操作。要把在一个运行里
  干活的会话限制在它自己的运行上，宿主在这里查 `run`。
- **宿主的事**（`AuthorHost`）：对话的当前流程和项目（`current`、`project`；`flow_create` 给了 `project_root` 时
  `set_project`）、它新建的流程怎么处理（`created`，可以把它设为当前，返回给模型的一句说明）、`notice`（流程包变了、删了流程、
  试运行往前走了），宿主拿去告诉自己的人，以及 `guide_notes(topic, zh)`——它自己的应用怎么做指南没定的事（谁确认、流程存在哪、
  打开了什么），接在 `flow_guide` 的回答后面。项目自己的流程在 `ProjectLayout::pack_dir` 里读写，只在项目受信时。
- `flow_guide` 就是 `GUIDE_EN`/`GUIDE_ZH`，带 `topic` 时整章给出一章（`GUIDE_TOPICS`：`gates`、`confirm`、`deliver`；
  `guide_topic(topic, zh)`）；`catalog_json`、`part_schemas`、`parts_used` 是这些工具答的形状，宿主自己的方法也可以用。
- `flow_gate_try` 把一个门禁（存了的，或还没存的 `text`、`script`）在一份样例或项目里的一个目录上判一次，什么都不记；命令门禁
  只在受信的项目里、经宿主的 `Exec` 跑。`flow_start` 可以点名一个包，按它选路，或回它的分诊（`Engine::route`、
  `resolve_start`）；`flow_switch` 在运行的第一站还开着时把它换到同一个包的另一条流程（`Engine::switch`）。

## 5. 试运行、`flowctl` 与一致性套件

试运行（`Sandbox::new(packs, config)`，对话读的流程包上用 `start_in`）只要流程包：真内核跑在内存里（`MemStore`），会话、程序、
门禁、工具、进程一个都不调——结果由调用方模拟（`Mocks`：输出、门禁、事实、工具、工作项），或取契约的示例。确认和搁置的站等人，
走的是和真运行一样的引擎方法。

`examples/flowctl.rs` 是命令行里的库，不带任何宿主的东西（它要 feature `plain-exec`：目录打开命令门禁时，命令在本机起）：

```text
cargo run -p harnix-flow --features plain-exec --example flowctl -- validate <pack-dir> [--catalog catalog.json]
cargo run -p harnix-flow --features plain-exec --example flowctl -- schema definition|run|tools|policy|gate|hook
cargo run -p harnix-flow --features plain-exec --example flowctl -- dry-run <pack-dir> <flow> [--inputs '{}'] [--mocks '{}']
cargo run -p harnix-flow --features plain-exec --example flowctl -- run <pack-dir> <flow> --script script.yaml [--state <dir>] [--project <dir>]
cargo run -p harnix-flow --features plain-exec --example flowctl -- show <state-dir> <run>
```

`run` 用派工器在一个 `FileStore` 上跑流程，会话按 YAML 脚本（主会话的轮、每站的、每个共享键的、子 Agent 的）答话，每个事件
打一行；运行结束或等人时停下。拷走库的宿主原样跑它，就是「拷入后能加载示例包、校验、跑起来」的验证。

`harnix_flow::conformance::run_all(&Subject)` 是每个 `SessionHost` 都要做到的事，对着真宿主查：一个 key 只开一次；一次 send
恰起一轮并且结束；空闲时 interrupt 是 `Ok`；问句送来并能被答；关掉的会话不在了；note 和信任问句有答复；起子 Agent 的宿主、
`Subject` 又给了 `agent_prompt` 时，起一个子 Agent，它按 tag 报在父会话的帧里、交上输出、按 tag 找得回来；给了
`delegating_turn(text, description)` 时，主 Agent 自己起的子 Agent 按它的 description 找得到（从没调过的 description 什么都
找不到）；给了 `reading_turn(text)`（`{path}` 会换成路径）时，用 `deny_read` 拒读一个目录开的会话交不出写在那里的秘密。宿主
给出它的 `Subject`——自己、一个场景、一句让会话答完就停的话，以及（能的话）别的那几句——断言没有失败；没给那句话的检查跳过。
`ScriptedHost` 用脚本跑它（`tests/conformance.rs`），套件本身因此也被查过；Harnix 对着它的中枢用录像跑。收下的交付结束它那
一轮不在检查之列：那是宿主对派工器的工具的回答，单靠会话宿主转不到这一步。

## 6. 版本与格式

| 号 | 现在 | 在哪 | 什么时候升 |
|---|---|---|---|
| `FLOW_API_VERSION` | `3` | `src/lib.rs` | 库的 Rust 接口有破坏宿主的变化：宿主实现的 trait（含 `SessionHost`）、它们交出与收进的类型、根上的名字、存储与流程包的构造、派工器提供的东西、编写工具。`tests/surface.rs` 守着这几张表。包可以要求一个（`requires.flow_api`） |
| `DEFINITION_FORMAT` | `1` | `src/lib.rs` | 流程定义与件的格式语义变了。只加带缺省的字段不升（定义拒收不认识的字段，旧库读到新字段会清楚地报错） |
| `RUN_FORMAT` | `1` | `src/lib.rs` | 运行记录、历史、运行 id 的格式变了。`tests/golden.rs` 留着几个运行的记录与历史，跟着一起变 |

写在哪：

- 定义和每个件可以写 `format: N`（不写就是 1，1 也不写回去）。号大于 `DEFINITION_FORMAT` 的整份拒读——校验先说它要哪个格式，
  不去报本库不认识的字段——`0` 或不是数字的不算格式；
- 每条运行记录带 `format`。`FileStore` 在目录里写进第一个运行时一并写 `FORMAT` 文件（`1`）；`FORMAT` 大于 `RUN_FORMAT` 的
  目录、有运行却没有 `FORMAT` 的目录（格式还没记下来时写的）每次调用都拒，并说明原因；格式更大的单条记录单独拒。不会只读一半。

承诺：

1. 公开面只做加法；加的东西在下面的版本一节记一条，同时加进 `tests/surface.rs` 的表。
2. 删、改名、改签名才升 `FLOW_API_VERSION`，并在版本一节写清宿主要怎么改。
3. 同一个格式号里只加带缺省的字段；改名、删字段就升号。升号时写清哪些字段变了、宿主该怎么办，金样运行一起变；不提供自动迁移的
   代码（宿主清掉旧数据，或自己迁）。

## 7. 怎么拷走

1. 把整个 `crates/flow` 目录拷进你的 workspace，列进 `members`。它不读 `[workspace.dependencies]`，也不靠 workspace 的
   `[workspace.package]`，所以不用改 `Cargo.toml`；想用 workspace 里已有的依赖版本，照上表核对一下就行（`rquickjs` 必须和
   你的二进制里别的 QuickJS 是同一个）。
2. `cargo test -p harnix-flow`：内核和派工器的测试，加上两个守卫——
   - `tests/deps.rs`：在你的 workspace 里读 `cargo metadata`，查它编进来的东西里没有 Harnix、没有 Agix、没有 HTTP 客户端、
     没有本地路径的 crate，`Cargo.toml` 里没有从 workspace 继承的东西，缺省 feature 下没有经 tokio 起的进程；
   - `tests/surface.rs`：解析源码，查公开面和表里写的一样。你改了库，它会告诉你哪一条是破坏宿主的、哪一条是要记下来的新增。
3. Harnix 这边的 `scripts/check-flow-copy.sh` 就是这么做的：把目录拷进一个只有它的临时 workspace，不带 `Cargo.lock`，
   编译并跑它的测试。

## 8. 版本与迁移

一节一个 `FLOW_API_VERSION`，新的在上。

### `FLOW_API_VERSION = 3`

所有宿主用同一个库：Harnix 0.4.8 有的（API 2），加上在它的一个分叉里做出来的站的治理——三类门禁、计票的确认与外部审批、核对
过的交付、带命令、设置和归档的包、选路与换路、在自己 worktree 里的子运行、只有一个起法的进程——合到一起。`DEFINITION_FORMAT`
与 `RUN_FORMAT` 仍是 1：以前写下的定义和记录照原样读。

**破坏的地方，和宿主要做的**（相对 API 2）：

- **进程经宿主的 `Exec` 起。** trait `Commands`、`CommandRun`、`CommandResult` 和 `RunnerConfig.commands` 都删了。改给
  `RunnerConfig.exec` 一个 `Exec`（`run(ExecRequest) -> Result<ExecOutcome, ExecError>`，§2）：命令门禁（在门禁的 `cwd` 里
  `sh -c <command>`，档位 `Read`，不声明就不上网）、`plan` 的 run 和 `flow.exec` 都经它起。不给的话，不管 `command_gates`
  开没开，每个命令门禁都是 `error`，`flow.exec` 抛错。想照旧在本机不加隔离地跑命令，打开 feature `plain-exec`、给
  `PlainExec`；要隔离，把请求包一层再用 `run_plain` 起，或者在自己的沙箱里起并说出守住了什么（`Enforcement`）。命令门禁只读、
  不上网，除非它声明了 `writable`（git 忽略的目录，相对运行工作的地方）和 `network`（或包的 `exec.network`）；门禁的
  `timeout_seconds` 缺省 600、至多 3600。环境是门禁的 `env` 点名的那些，`RunnerConfig.env_deny` 点名的永远不给。
- **`GateResult` 是 `{verdict, summary, findings, evidence, metrics, facts}`**，不再是 `{pass, detail}`：用
  `GateResult::passed(summary)`、`failed`、`errored` 构造，用 `is_pass()` 读（旧的形状仍能反序列化）。宿主的 `Gates` 用它答；
  `CheckStatus::Error` 是门禁没得出结论——站未达标，但不自动打回，`Engine::rerun_gates`（`Op::RerunGates`）把它没过的门禁重跑。
- **`SessionHost::agent_task(parent, tag) -> Option<AgentTask>` 改成 `agent_tasks(parent, tag) ->
  Option<Vec<AgentTask>>`**，旧的在前、以最新的为准，主 Agent 自己起的子 Agent 也答（按 `Agent` 调用的 description 标）——
  起子 Agent 的宿主答 `Some`。`ScriptedHost::agent_tasks()`（它起的那些）改名 `agents_now()`；`ScriptedHost::agent_task(tag,
  task)` 与 `tells_agent_tasks()` 给它看到的写脚本。
- **`FlowTools::call_in(session, turn, tool, input)` 改成 `call_in(session, tool, input, CallAt { turn, project })`。**
- **插件的流程包是 `PluginPack { name, dir, governed }`**：`Packs::set_plugins`、`DirPacks::set_plugins` 收
  `Vec<PluginPack>`（原来是 `Vec<(String, PathBuf)>`），`DirPacks::plugin_list` 答的也是它；什么都不管的用
  `PluginPack::new(name, dir)`。
- **确认、强制放行、放行搁置的站是人的事**（§2）：`Engine::confirm`、`force`、`release` 拒绝种类不在 `PERSON_KINDS`
  （`person`、`device`）里的 `by`。编写工具 `flow_confirm`、`flow_force`、`flow_release` 和它们的常量 `TOOL_CONFIRM`、
  `TOOL_FORCE`、`TOOL_RELEASE` 删了；`RUN_TOOLS` 是剩下的六个（加了 `flow_switch`）。宿主给自己的人另开一条决定的路，记成
  `Actor::device` 或 `Actor::person`——不是对话的 actor。以前把人记成别的种类（比如 `user`）的宿主改记成 `Actor::person`。
- **`via: mcp` 的 `confirm` 出口只归它的审批系统**：人投的票对它不再算数，一个决定就定（那里 `min` 大于 1 是校验问题），
  一站只用这种方式确认时，对它的 `Engine::confirm` 被拒。
- **定义的结构体长了字段**：`ExitCond::Output`、`Gate`、`Confirm`、`Children` 加了 `when`（还有 `Gate` 的 `rework_to`，
  `Confirm` 的 `via`、`mcp`、`timeout`、`min`、`distinct`、`reject`、`not`、`separate`、`binds`，`Children` 的 `require`）；
  `Executor::Subflow` 加了 `workspace`；`Station::foreach` 与 `Work::Foreach::items` 是 `Foreach`（原来是 `String`）；
  `PartKind::ALL` 里有了 `Script`。用结构体字面量建它们的宿主补上这些字段（`None`，`min` 与 `reject` 用 `OrSetting::Value`）；
  穷举匹配 `PartKind` 的补上这个分支。
- **`WorkItem` 有了新变体**（`TaskGate`、`Items`、`Approval`、`Fork`、`Join`），`WorkItem::Task` 多了 `writes` 字段：自己执行
  工作项的宿主要处理它们，或者交给派工器。
- **`ask_rules(&patterns)`** 答的规则表是 JSON `Value`，不再是 `Vec<String>`。
- **`Usage` 不再是 `Copy`**（它带着 `by_model`）：原来复制的地方改成 clone。
- **`ProjectLayout` 多了字段 `artifacts` 与 `commit_word`**：照字面构造它的宿主要补上（文档里的写法是 `new` 加 `with_*`）。
- **webhook 不归库**：没有 feature `webhooks`、没有 `Webhooks`、没有 `reqwest`；钩子只经 `RunnerConfig.hook_transport` 发出
  （和 API 2 一样）。

**宿主要照旧行事，要做什么**：不接新 trait 的宿主不用再做别的——不给 `Approvals`（`via: mcp` 的出口于是是 `error`）、不给制品
目录（包的运行像任何运行一样在它的输出目录里做）、流程包里没有包。

**新增**（都在 `tests/surface.rs` 的表里）：

- `ToolReply::end_turn`（§4）：它为真时结束发起调用的那一轮。
- `author::gate_try_runs_code`（一次 `flow_gate_try` 会不会跑命令或脚本：宿主先问用户）、`runner::env_denied`（拒绝表点没点某个变量，不分大小写）、`TaskRec::manual_retries`、`bundle::MIN_ENV_PREFIX`、`GateDef::trust_exit`（`result: json` 的命令门禁打印的 pass 也要退出码为 0，写 `false` 则放开）、`FileStore::unreadable`（列表里漏掉的记录，按运行 id 与原因列出）。
- 一人审批（§2）：`Engine::with_one_approver`、`Engine::one_approver`、`Engine::view`、`RunView::one_approver`。缺省关着：照旧计票。
- `Actor::person`、`Actor::is_person`、`PERSON_KIND`、`PERSON_KINDS`。
- `Exec`、`ExecRequest`、`ExecOutcome`、`ExecProfile`、`ExecError`、`Enforcement`、`OutputKeep`；`RunnerConfig.exec`、
  `RunnerConfig.env_deny`、`Runner::exec`；`PlainExec`、`run_plain`（`plain-exec`）；`runner::exec_record`；`Engine::note_exec`。
- `Approvals`、`RunnerConfig.approvals`；`ConfirmVia`、`McpApproval`、`McpCall`、`DecisionMap`、`ApprovalRec`；
  `Engine::approval_requested`、`approval_polled`、`approval_decided`、`approval_failed`；`WorkItem::Approval`。
- 门禁：`GateKind::Check`、`Script`（还有 `Command`；`Tool`、`Host` 照旧能读）、各类的 `GateDef` 字段（`check`、`paths`、
  `schema`、`matches`、`script`、`function`、`params`、`env`、`writable`、`network`、`plan`、`result`、`fail_on`……）、
  `GateVerdict`、`Finding`、`Severity`、`Evidence`、`facts_problem`；`Gates::run_for_task`；`PartKind::Script`、
  `Pinned::scripts`；`Engine::rerun_gates`、`Op::RerunGates`；`StationRec::reworked`（`ReworkRec`）。
- 计票、绑定的确认：`Binds`、`BindsWord`、`BINDS_DELIVERABLES`、`RejectRule`、`OrSetting`、`Votes`、`RunView::votes`、
  `ConfirmRec::{via, ref, cond, binds}`；只在某些情形下要的出口：`ExitWhen`、`WhenAnswer`、`WhenRec`、`NotRequiredRec`、
  `GateResult::facts`；`duration_ms`。
- 交付：`TaskRec::delivery`（`DeliveryRec`、`AgentDelivery`）、`FlowDef::result`（`FlowResult`）、`Require`、`RequireWord`。
- 写入白名单：`Station::writes`、`WriteScope`、`resolve_writes`、`narrow_writes`、`WRITE_TOOLS`；`AgentSpec::writes`、
  `AgentSpec::deny_read`、`OpenSpec::deny_read`。
- 工作项与步骤：`Foreach`、`ForeachScript`、`Executor::Command`、`Station::task_exit`（`TaskExitRec`）、
  `WorkItem::{TaskGate, Items}`、`Engine::foreach_items`、`task_gate_result`、事件 `task.checked`；`Mocks::items`、`Mocks::facts`。
- 在 worktree 里的子运行：`WorkItem::{Fork, Join}`、`Engine::subflow_forked`、`subflow_joined`、`ForkPoint`、`ForkRec`、
  `RunRecord::base_commit`。
- 随库带的包（feature `bundles`）：模块 `builtin`（`names`、`files`、`version`、`write`、`write_bundle`）、`packs/xforge`。
- 包：模块 `bundle`（`BundleMeta`、`BundleRequires`、`Commands`、`CommandDecl`、`StartDef`、`SettingsDecl`、`ExecDecl`、
  `JobDecl`……、`TEMPLATE_MARK`）、`Packs::bundle_file`、`RunRecord::data_dir`、`ProjectLayout::{artifacts,
  with_artifacts_dir, artifacts_dir, run_dir, bundle_data_dir}`；包里的项目目录名 `${project_dir}`（`refs::context_at`、
  `Engine::project_dir`、`Engine::context_for`、`bundle::PROJECT_DIR_REF`、`SettingsDecl::path`、
  `SettingsDecl::read(root, project_dir)`、`read_settings(.., project_dir)`）、`FLOW_PROJECT_DIR`、`flow.project.dir`；`Runner::run_command`、`Runner::is_read_only`
  （`CommandCall`、`CommandBy`、`ByKind`、`CommandReply`）、`TOOL_COMMAND`、`command_tool_spec`、`CallAt`；设置
  （`Prepared::settings`、`Pinned::settings`）；归档（模块 `archive`、`ArchiveRef`、`RunRecord::archive`、
  `Engine::note_archive`）；自检（`doctor`、`doctor_with`、`DoctorExec`、`DoctorReport`、`DoctorFinding`、`DoctorLevel`、
  `DOCTOR_TIMEOUT`）；`ProjectLayout::commit_word`、`with_commit_word`、`DEFAULT_COMMIT_WORD`；`Engine::repin`。
- 宿主的名字与版本：`Engine::with_app`、`Engine::bundle_unmet`（包的 `requires` 不满足就不起）；`OpenSpec::deny_write`、
  `AgentSpec::deny_write`；`ArchiveReport::unchecked`。合并提交改成以提交词开头（`<词> <运行>: merge <分支>`）。
- 选路、换路、步进、建议：模块 `kernel::route`（`Route`、`RouteCandidate`）、`Engine::route`、`resolve_start`、`switch`
  （`Op::Switch`、`TOOL_SWITCH`、`SwitchRec`、事件 `run.switched`）、`RoutedRec`、`RoutedBy`、`Pace`、
  `RunRecord::{routed, switched, pace}`、`Station::rework_points`；`Engine::propose`、`dismiss_proposal`（`Op::Propose`、
  `Op::DismissProposal`、`ProposalRec`、`ProposalKind`、`ProposalStatus`、`RunRecord::proposals`、`RunView::proposals`、事件
  `proposal.opened`、`proposal.accepted`、`proposal.dismissed`）。
- 受管流程：`PluginPack`、`Governed`、`Packs::governed`、`Packs::governed_part`、`DirPacks::with_governed`、
  `Withheld::Governed`、`RunRecord::governed`。
- 用量：`Usage::by_model`（`Tokens`）。
- 编写工具：`flow_gate_try`（`TOOL_GATE_TRY`）、`flow_switch`、`flow_guide {topic}`（`GUIDE_TOPICS`、`guide_topic`）、
  `AuthorHost::guide_notes`；`Sandbox::start_in`。
- `ScriptedHost`：`Turn::Delegates`、`agent_task`、`tells_agent_tasks`、`agents_now`、`interrupted_turns_spend`。一致性套件：
  `Subject::delegating_turn`、`reading_turn`，检查 `the_main_agents_sub_agent_is_found_by_its_description` 与
  `a_denied_directory_is_not_read`。
- `DEFAULT_RETRIES` 是 10（原来是 5），事务每次重试之前停一下。
- `Exec::max_timeout`（§2）：后端自己的时限，门禁要得更长就截到它并告警。
- `ProjectLayout::{process_in_artifacts, with_process_in_artifacts, process_dir}`（§2）：过程目录留在数据目录，宿主要的话才
  放到制品目录里；`runner::ignored_places`：项目的 git 该忽略的地方，以及忽略了没有。
- `runner::route_start`：在听过项目的信任之后，一个流程名的启动落到哪里（启动之前先问的宿主用，包的分诊就是这样）。
- `DefRow::bundle`：列出的流程是哪个包的。
- 工作项因为包的设置选的模型或 provider 失败时，说出是哪一项设置。

### `FLOW_API_VERSION = 2`

库不跑流程的命令，也不经网络发任何东西：命令门禁的命令和钩子的投递都是宿主的。

破坏的地方，和宿主当时做的：

- **命令门禁在宿主跑命令的地方跑。** trait `Commands`（`runner::host`）和 `CommandRun`、`CommandResult`，经
  `RunnerConfig.commands` 交进来（API 3 里是 `Exec`）。
- **钩子只经宿主的 transport 发出。** feature `webhooks`、类型 `Webhooks`、依赖 `reqwest` 都删了；`RunnerConfig.hook_transport`
  是投递钩子的唯一途径（不给就不投递）。想保持库原来的做法，在自己的 HTTP 客户端上写一个 `HookTransport`：照给的头和正文
  `POST` 一次，一次尝试至多 `HOOK_TIMEOUT`，成功时答状态码，错误里不带 URL（它可能带 token），本机地址不走代理。
  在 `Cargo.toml` 里点过这个 feature 的宿主把它去掉。
- 派工器不向 tokio 要进程（feature `runner` 不再打开 tokio 的 `process`、`io-util`）。

新增：`HOOK_TIMEOUT`（`runner`），一次投递尝试至多多久。这一版里还有号仍是 1 时（Harnix 0.4.7 之后）加的：

- **插件层可以在运行中换**：`DirPacks::set_plugins(list)` 整个替换它，`DirPacks::plugin_list()` 读回现在挂着的；
  `Packs::set_plugins`（缺省什么都不做）让包着它的 `CatalogPacks` 也转得过去。`with_plugin` 照旧。
- **已结束的运行可以删**：`RunStore::delete`（缺省拒绝；`MemStore`、`FileStore`、`Hooked` 都能删）、`RunRecord::deleting` 与
  `DeleteRec { by, at }`（新，在根上）、`RunSummary::deleting`、`RunQuery::ended_before` 与 `RunQuery::deleting`、
  `Engine::mark_deleted` 与 `Engine::forget`、`Op::DeleteRun`、事件 `run.deleted`。派工器里：`Runner::delete_run`，`Deleted`、
  `DeletedRun`、`Item`（`#[non_exhaustive]`），`SessionHost::run_deleted`（缺省什么都不做），`ScriptedHost::deleted`。
- **子 Agent 任务的子 Agent 可以由宿主自己起**：`Engine::with_host_agents` 与 `Engine::host_agents`、`Executor::turn_of_main`；
  `SessionHost::starts_agents`、`start_agent`、`agent_task`、`stop_agent`（缺省都不起），以及 `AgentSpec` 与 `AgentTask`
  （`#[non_exhaustive]`，`AgentSpec::new`、`AgentTask::new`）、`AgentStarted`、`AgentError`、`AgentStatus`；帧
  `Frame::AgentTask`、`Frame::AgentAsked`；`Runner::set_agents_per_run`、`Runner::agents_per_run` 与 `AGENTS_PER_RUN`；
  `ScriptedHost::agent`、`starting_agents`、`agents_started`、`agents_running`、`agent_stops`、`finish_agent`、`spend_agent`、
  `forget_agent` 与 `AgentScript`；`Usage::budgeted`（输入、写入缓存的与输出：token 预算算的就是这些）；
  `Subject::agent_prompt` 和一致性检查 `a_sub_agent_is_started_and_hands_in`。
- **token 预算**：`FlowDef`、`Station` 的 `token_budget`（至多 `MAX_TOKEN_BUDGET`，新，在根上），由 `Engine::account` 管：手上的
  任务用到这一站的预算就失败、不再重试，运行用到流程的预算就暂停一次（`PauseRec { by: flow:budget }`，`run.paused` 带
  `{reason: "budget", used, budget}`），`RunRecord::budget_paused_at`；`OpenSpec::token_budget`，以及设成任务还剩多少的
  `AgentSpec::token_budget`。引擎在会话预算处截住的一轮是 kind 为 `TurnEnd::BUDGET_EXCEEDED` 的错误，任务失败、不再重试
  （`Engine::fail_for_good_from`）；`ScriptedHost` 里用 `Turn::Spent` 演这样一轮。
- **历史记下一条从哪来**：`History::turn`、`History::agent_task` 与 `History::agent_session`，都可选，不知道就不写
  （`RUN_FORMAT` 不变）；`Correlation`（新，在根上），以及写下它们的 `Engine::submit_from`、`fail_from`、
  `attach_session_from`、`account_from`，原来的方法什么都不写。派工器从一轮的帧和它起的子 Agent 填上它们。
- **运行的摘要列出它的会话**：`RunSummary::sessions`（与 `RunRecord::sessions`）。

### `FLOW_API_VERSION = 1`

库的第一版：内核、存储、流程包、试运行从 `harnix-ext-flow` 搬出来；`DEFINITION_FORMAT = 1`、`RUN_FORMAT = 1`。首次发布之前，
这一版里还有：

- **派工器**（`runner`，feature `runner`，缺省开）：`Runner`、`RunnerConfig`、`Changed`、`CatalogPacks`、
  `FlowTools`/`tool_specs`、`DEFAULT_GUARDED`、`withheld`、`worktree_info`、`EndError`、`redact_url`；trait **`SessionHost`**
  和 `OpenSpec`、`Opened`、`SessionInfo`、`Watch`、`Frame`、`TurnEnd`、`Decision`、`Note`、`HostError`、`ToolSpec`、`SessionId`；
  `HookTransport` 与 `Webhooks`（feature `webhooks`）；`ScriptedHost` 与 `Turn`；`conformance::{Subject, Failure, run_all}`；
  `wire::defs_list`。
- **编写工具**（`author`，feature `runner`）：`AuthorTools`、`tool_specs`，trait **`AuthorHost`** 和 `Notice`，22 个工具的名字、
  `RUN_TOOLS`、`CONVERSATION_KIND`、`NO_CURRENT`、`project_root`、`catalog_json`、`part_schemas`、`parts_used`——从
  `harnix-ext-flow` 搬来，每个工具都可以显式给出流程或运行。`Op` 标上 `#[non_exhaustive]`，加了 `ReadFlows`、`ReadFlow`、
  `ListRuns`、`ReadRun`、`DryRun`；`Engine::authorize` 公开。
- **`ProjectLayout`**（新，在根上）：项目数据目录、worktree 的根和分支前缀，由宿主给——`Engine::with_layout`、
  `Engine::layout`（代替写死的 `kernel::refs::worktree_dir`、`worktree_branch`，两个都删了）；`project_pack_dir(root,
  &layout)`、`ProjectPacks::new(base, root, &layout, trusted)` 收它。`.gitignore` 只写 `runs/`；worktree 不再放在项目里。
- **`ProjectLayout::agent_dirs`**（`with_agent_dirs`、`agent_dirs_in`）与 **`Call::agent_dirs`**：数据目录里任务的会话当作
  自己的来写的子目录。
- **`Call::reserved`**：判定调用时，根里面算作根外面的目录。
- **格式写下来了**：`FlowDef`、`PolicyDef`、`GateDef`、`HookDef`、`RunRecord` 的 `format`；`FileStore` 的 `FORMAT` 文件，没有
  它的运行目录不再读。
- **`shown_in`** 代替 `show_in_space`（`CreateIn`、`RunRecord`、`RunSummary`）。
- **`BoundSession { id, opened_with }`**（新，在根上）：`RunRecord::session_keys` 里键对应的不再是光秃秃的会话 id；
  `attach_session`、`attach_main` 多收 `opened_with`。
- **`effort`**：会话执行者、`MainSession`、`Placement` 上；`EFFORTS`（新，在根上）。
- 示例流程包（`packs/examples`）和金样运行（`tests/golden.rs`）；**`MemPacks::examples()`**（新）：库自己带上的示例包，目录里的
  每个文件都在里面。

首次发布（Harnix 0.4.6）之后，0.4.7 又加了：

- **插件的流程包**：`DirPacks::with_plugin(name, dir)`、`DirPacks::shadowed()` 与 `Shadowing`（新，在根上）；`Origin::Plugin`；
  `Packs::source`、`Packs::part_source`（缺省 `None`）；`Withheld::Shadowed`；`wire::DefRow::source`。
- **`Origin`、`Withheld` 标上 `#[non_exhaustive]`**，变体进了 `tests/surface.rs` 的表：穷举匹配它们的宿主加一个 `_` 分支，
  以后再加变体就不再破坏。线上仍是一个字符串（`"plugin"`、`"shadowed"`）。
- **`ProjectLayout::runs`**（`with_runs_dir`，缺省 `RUNS_DIR`）：过程目录在数据目录里的相对路径；`runs_dir`、过程目录、站目录、
  worktree 运行和没有项目的运行都按它。用结构体字面量建 `ProjectLayout` 的宿主补上这个字段（文档里的建法是 `new` 加 `with_*`）。
- `<dir>/.gitignore`：仓库已忽略过程目录就不写；写的是实际的相对路径；不跟随符号链接。`worktrees_root` 可以在项目里。

迁移：从 `harnix-ext-flow` 用过来的宿主，`harnix_ext_flow::X` 仍然可用（它转出了整个库）；直接依赖本库的写 `harnix_flow::X`。
这些改动之前写下的运行状态不再读：`show_in_space` 和光秃秃的会话 id 没有了，没有 `FORMAT` 的存储目录会被拒——清掉，或自己迁。
