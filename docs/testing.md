# 测试：LIVE 框架

> 读者：改 Harnix 的人；在 Harnix 上做应用、要给自己的应用写 LIVE 测试的人；写扩展包（WASM 扩展）的人。
>
> 为什么这样测见 [概念与架构](concept_and_architecture.md)。这里写怎么用：检查分几层、LIVE 怎么跑、两种载体怎么测、契约与快照测什么、
> 怎么写、怎么录像（含手做）、覆盖表怎么读、扩展包怎么测、应用怎么用 `@harnix/testkit` 写自己的 LIVE。

---

## 1. 一句话

**功能测试都对着真的 `harnix` 二进制跑。** 不用假 DOM，不 mock 中枢，不用假后端。后端经它自己的
协议测（`api` project，不开浏览器），界面在 chromium 里测（`ui` project）。只有一个运行器：
Playwright Test。两种拓扑（`single_duplex`、`split_streams`）各跑一遍；扩展包的套件再在进程载体（模式 3）上跑一遍（§3）。

`@harnix/core` 等前端包的 Vitest 是单元测试，**不算功能覆盖**。

## 2. 检查的分层：`scripts/check.sh`

```sh
scripts/check.sh                 # 这台机器能跑的每一层，便宜的先跑
scripts/check.sh --fast          # 跳过模型与浏览器
scripts/check.sh --only api      # 只跑一层（层名见下表）
scripts/check.sh --with-remote   # 另跑配对与 TLS 那条路（会在本机网络上开一个监听）
scripts/prune.sh                 # 清构建缓存：增量缓存全删，超过 25G 的 target 整个清掉
```

| 层 | 跑什么 | 要什么 |
|---|---|---|
| `build` | `pnpm install --frozen-lockfile`、外壳构建；`harnix-cli`（缺省带两种载体 `wasm`、`proc`）与 `harnix-testapp` 的发布构建；打包工具 `harnix-pack`（并照 `harnix-pack new` 起一个脚手架、`build` 一遍）、带 `wasm,proc` 的 `harnix-testapp`，编在 `target/packages`；`examples/hello-app` 照应用的方式构建 | — |
| `rust` | Harnix 各 crate 的 `cargo test`；`harnix-pkg-port` 带 `socket`、`harnix-pkg-vm`、`harnix-pkg-host` 带 `compile` 各再跑一遍；`harnix-testapp` 带 `proc` 跑 `ext_proc`（它自己重新执行成扩展进程）；`scripts/check-flow-copy.sh` 把流程库拷进一个单独的 workspace 再编、再测。契约、层次规则、方法表快照、沙箱的探针都在这一层（§2.1） | — |
| `clippy` | 同样的 crate 与 feature（含两个载体与 `socket`、`proc`），`-D warnings`、`--no-deps` | — |
| `offline` | `tests/crate-metadata.mjs`（版本、许可、Agix 钉，以及 `docs/harnix-ext.md` 版本表写的数）、`app-scripts`、`style-lint`、`readme-pairing`、`recordings`（录像名两头都对得上，§6）、`ui-layering`；桌面壳的 `check-no-ipc`、`check-rename` | — |
| `frontend` | 各包的 typecheck（含 `tests/live`，与各包一样 `strict`）与 Vitest；协议类型对着 Rust 重新生成再比；覆盖表 `--check`；扩展包带的 SDK 与 ui-kit 是否最新（`tests/app-ui-vendored.mjs`） | — |
| `api` | LIVE 的 `api` project，回放，两种拓扑；`HARNIX_COVERAGE_GATE=1`（§7）；真录的录像在其中严格回放（`strict-replay.spec.ts`，§3）；扩展包的套件在 `--carrier process` 下再跑一遍（`single_duplex`，§3）；方法表快照（§2.1） | — |
| `template` | `tests/app-template.mjs`：用 `scripts/new-app.mjs` 从 `templates/app` 建一个新应用（`--link-harnix --offline-lock`），离线构建，查 `--version` 的每一行（`target/template`） | — |
| `live` | `api` project 连真模型，两种拓扑 | 模型环境（`.env` 或 `../Agix/.env`）里有主 provider 的凭据 |
| `browser` | LIVE 的 `ui` project，两种拓扑（后端只给这一种，页面得自己走过去）；扩展包的套件在 `--carrier process` 下也跑两种拓扑 | chromium（`pnpm install:browser`） |
| `interface` | 起一个同时给两种拓扑的后端，`tests/topology-parity.mjs` 逐条比两边的答 | 模型 |
| `remote` | 绑非回环、带 TLS，`tests/remote-smoke.mjs` 走配对 | `--with-remote` 与模型 |
| `budget` | `tests/budget.mjs`：二进制体积（缺省构建带两种载体 ≤ 104 MB）、界面产物、冷启动、内存、延迟；扩展进程（带它自己的引擎，开着沙箱）的常驻、拉起到 `proc.hello`、`ctl.start` 到应答、启用与按需唤醒的冷启动；最后一个、单独跑 | 发布构建 |

可用 `pnpm live --matrix api`、`pnpm live --matrix browser` 或 `pnpm live --matrix live` 单独跑表中相应的整层。
每组结果保存在 `test-results/live/<项目>-<模型模式>-<拓扑>-<载体>/`。整层运行不接受用例过滤参数。
单独查一个用例时用 `pnpm live --project api --grep <关键词>`。完整 API 回放缺少调用记录或拿不到可调用方法表时，覆盖检查会失败。

**跳过的层要说，不能当作通过。** 缺模型、缺 chromium、没给 `--with-remote` 的层报 `skipped` 和原因，汇总里看得到；一层没跑不是一层过了。
层的输出写进临时文件，只有失败时才显示最后 30 行。

**时长**：一次完整的 `scripts/check.sh`（0.4.3 的第三轮）一共 2643 s，约 44 分钟，比没有进程载体时长；其中进程载体多出的
每层的用时在 `check.sh` 汇总里逐层打印，要看哪层变慢了看那里。

一次从零开始的全量检查要编几十 G。`check.sh` 开头看一眼剩余空间，不到 15G（`HARNIX_CHECK_NEED_GB`）就
拒跑并说明，免得跑到一半在某一层报出一个看不出原因的错。cargo 只增不删，每个里程碑、每次发布之后跑一次
`scripts/prune.sh`。**不要跑 `cargo test --workspace`**：会连带跑吸收进来的 Agix crate，Agix 的测试在 Agix 里跑。

### 2.1 `rust` 层里的契约、快照与探针

这几样不开浏览器、不连模型，改了扩展接口、授予、载体或沙箱就先看它们：

| 测什么 | 在哪 |
|---|---|
| **层次与命名规则**：crate 之间谁能依赖谁（`l01`…`l25`）、源码里不许出现什么（`c01`…`c18`，如骨架不认任何第一方扩展 id、接缝之外没有 Agix、S1 类型都 `#[non_exhaustive]`、没有别名与垫片、一条 `#[ignore]` 都不剩）；读 `cargo metadata` | `crates/harnix/tests/layering.rs`（`cargo test -p harnix --test layering`）；前端一侧 `tests/ui-layering.mjs` |
| **扩展接口契约**：一个测试扩展只用 `harnix-ext` 的公开 API，把 `Registrar`、`ExtensionContext`、`Call` 的每个函数各用一次，跑在 `harnix::testing::Kernel` 上（真的路由器、假的引擎）；space 声称 | `crates/ext/api/tests/contract.rs`、`space_claim.rs` |
| **授予与准入**：少授、多授拒绝启动；扩展声明的能力能授、能要求；同样的授予给别的扩展就有同样的权力；动态描述违反结构约束的每条一例；范围与名字 | `crates/assembly/tests/grants.rs` |
| **子命令分派**：`ext-proc` 走登记的入口，不读 profile、不拿状态锁、不装配扩展 | `crates/assembly/tests/child_entry.rs` |
| **并发**：`ensure`、`harnix.session.create`、`attach`、`restart` 一起来，锁序的 `debug_assert!` 打开 | `crates/assembly/tests/instances_stress.rs` |
| **不受信的实例**：假的扩展实例刷大帧、刷频、伪造标题与 `turn_state`——被截断、降级、审计 | `crates/hub/tests/extension_trust.rs` |
| **扩展线**：每个端口方法往返、取消、截止时间、元数据只是提示、背压、超长帧 | `crates/pkg-port/tests/wire.rs`（`--features socket`） |
| **重入**：后端经产品回调自己，两种载体都当场答 `reentrant` | `crates/pkg-host/tests/chain.rs`、`crates/carrier/proc/tests/reentry.rs` |
| **监护**：退避、放弃、stdin 断开、进程组收割、只继承声明的 fd | `crates/supervise/tests/children.rs` |
| **载体（真进程）**：版本或指纹不符被拒、多报方法被拒并被杀、闲置回收后唤醒、崩溃三次置于一旁、它的引擎被收养成 `proc.<id>` | `crates/carrier/proc/tests/process.rs`、`crates/testapp/tests/ext_proc.rs` |
| **沙箱的探针**：见下 | `crates/supervise/tests/sandbox.rs`、`crates/pkg-proc/tests/sandbox.rs`、`crates/carrier/proc/tests/sandboxed.rs` |
| **不受信内容的渲染**：`trust: "extension"` 的会话里 HTML 只当文本、链接变文字、外部图片不加载 | `ui/packages/react/test/untrusted.test.tsx` |

**方法表快照**。每个能调的方法、主题、路由，谁拥有、对谁开放（设备、扩展、引擎、要不要能力、范围），固定在
`crates/harnix/tests/method-table.snap.json`，每种主体能碰到什么在 `reachable.snap.json`。两处比它：`crates/cli/tests/method_table.rs`（`rust` 层，
对 `harnix` 缺省装配的路由表）与 `tests/live/api/method-table.spec.ts`（对运行中的进程的 `harnix.diagnostics`、`harnix.reachable`）。改了一行就是改了客户端
能调什么：`HARNIX_UPDATE_SNAPSHOTS=1` 重写快照，**提交说明写为什么**。`method-table.spec.ts` 另守着一条：批准、拒绝、授予、撤销、安装、卸载、配对这类
人经界面做的决定不许对扩展开放。

**沙箱的探针**。`harnix-testapp` 带 feature `probe` 时，`ext-proc --probe` 在沙箱里试一遍它和它起的 shell 够得着什么，由 `harnix-supervise` 以真的
`SandboxSpec` 拉起。`crates/pkg-proc/tests/sandbox.rs` 查：读不到状态目录的 `token`、`devices.json`、别的扩展的数据、`main` 引擎根、自己的 `install.json`；
写不了自己的包目录；读写得了自己的 `run/`；连得上回环；`/bin/sh -c cat …` 继承同样的限制。macOS 总是跑（`sandbox-exec` 随系统）；
Linux 要有 Landlock 与 Yama，缺了就说「没跑」和原因，不算过。`harnix-testapp` 的探针由测试起一个嵌套的 cargo 构建，不是 dev-dependency
（那会让整次测试的 feature 合并打开 `compile`）。

流程会话任务的判轮（发任务、没交就催一次、退回修正、任务结束时打断还在跑的轮、重启后接着做）在 `rust` 层里测：
`crates/flow/src/runner/turns.rs` 的循环读一串帧、经一个 trait 发消息和打断，测试拿真内核配一个按脚本出帧的宿主（`ScriptedHost`），一轮一轮看；整个流程包从头跑到尾在 `crates/flow/tests/runner.rs`；
`command` 门禁和门禁结果碰上提交冲突的情况在 `crates/flow/src/runner/gate.rs`。LIVE 的 `ui/flow*.spec.ts` 看的是同一段逻辑过整个后端。

## 3. 跑 LIVE

```sh
pnpm install && pnpm install:browser   # 第一次
pnpm live                              # api 和 ui 两个 project，模型调用回放
pnpm live --project api                # 只跑 API
pnpm live --project api --topology split_streams   # API 套件走分离流
pnpm live --project ui --topology split_streams    # 界面：后端只给分离流，页面得自己回退过去
pnpm -r run test                       # 前端各包的 Vitest（会话状态、组件、注册表、i18n、外壳）
pnpm live --live                       # 连真模型：主 provider 是 HARNIX_LIVE_PRIMARY（缺省 cc），凭据见「模型环境」
pnpm live --no-model                   # 不碰模型：要模型的套件跳过（只给没有录像的机器用）
pnpm live --strict                     # 严格回放：请求与录像不一致的那次调用失败
pnpm live --carrier process            # 只跑扩展包的套件，每个包在自己的进程里（模式 3，开着沙箱）
pnpm live api/hub.spec.ts              # 一个文件；其余参数原样交给 playwright test
scripts/check.sh                       # 所有层，从便宜到贵
scripts/prune.sh                       # 清构建缓存：增量缓存全删，超过 25G 的 target 整个清掉
```

`ui` project 从磁盘读构建好的界面（`--ui-dir ui/dist`），所以改了前端只要
`pnpm --filter @harnix/shell build`，不用重编后端。

`pnpm live` 每次都问一遍 cargo 要不要重建（cargo 是唯一知道要不要重建的东西；对着昨天的二进制跑出的
绿比不跑更糟）。刚构建过可以设 `HARNIX_BIN=target/release/harnix` 跳过。

**拓扑**：`--topology` 决定 API 套件说哪一种（缺省 `single_duplex`）；`ui` project 的后端只给这一种，页面得自己握手回退过去。
`scripts/check.sh` 两种各跑一遍，所以新写的功能两种拓扑都要过。

**载体**：`--carrier wasm|process` 决定扩展包跑在哪（缺省 `wasm`，产品进程里，模式 2；`process`，每个包一个 `<产品> ext-proc` 扩展进程，模式 3，开着沙箱）。
testkit 的 `carrier()` 读它，套件的 profile 里用 `onCarrier()` 把 `[ext.packages] carrier` 写成它。`process` 下只跑 `features.mjs` 的
`CARRIER_SUITES`（`api/packages*.spec.ts`、`ui/packages*.spec.ts`：两种载体都该成立的套件）；把载体钉在自己 profile 里的套件（`CARRIER_PINNED`，
即 `packages-process.spec.ts`）不再跑一遍，因为它每次都跑。只在一种载体成立的断言（两种载体的差异见 [扩展包](harnix-ext-package.md)）用
`test.skip(carrier() !== …)` 写明。`scripts/check.sh` 的 API 回放会额外覆盖 `single_duplex × process` 的扩展包套件。
浏览器矩阵和 Sidecar 专项会额外覆盖独立进程载体的两种拓扑。各回放组合独立报告，某一组失败时继续跑其他组。真模型矩阵在首次失败时停止。

**覆盖表有「进程载体」一列**（§7）：标了 `carrier` 的行在进程载体上也必须有用例，零就失败。

**扩展的引擎只从设置页的 provider 拿模型。** 扩展（包括进程载体里的包）自己的 Agix 看不到产品环境里的 `ANTHROPIC_*`，只有产品的 provider
（设置页的 `settings.setProvider`）会推给它；回放的会话用不着，真模型的要。所以要真模型的 LIVE 套件先调
`tests/live/api/packages-host.ts` 的 `provideModel(api)`：它是 `provideModels(api, ["ds"], { keyStored: true })`（见下面的「多模型」）加一句断言，
断言扩展的引擎（`proc.<id>`）拿到了；key 存进产品的密钥库，不靠环境变量，因为扩展的引擎看不到后端的环境
（`.env` 里没有模型就 `test.skip`）。`packages-runtime.spec.ts`、`packages-process.spec.ts` 里碰引擎的用例就是这样写的；
新写的、要扩展引擎调模型的用例照做，不要往后端的环境里塞变量。

### 三种模型模式

| 模式 | 用途 | 怎么选 |
|---|---|---|
| **回放**（默认） | 确定、离线、不花钱。引擎按位置重放 `tests/live/fixtures/recordings/` 里的调用 | 不加参数 |
| live | 刷新录像、冒烟 | `--live`（`HARNIX_MODEL=live`），读模型环境（下面「模型环境」） |
| 无模型 | 没有录像的机器 | `--no-model`。它看着像回放模式，覆盖却少得多，别误用 |

回放缺省按位置、非严格：请求与录下的不一样照样放回去，只在后端日志里记一行 `diverges from recording`。严格回放
（`harnix serve --replay-dir <目录> --replay-strict`、testkit 的 `replayStrict: true`、`pnpm live --strict` 即
`HARNIX_REPLAY_STRICT=1`）让不一样的那次调用失败（ipdrun-45）。引擎给回放的会话按录像开录那天定日期（Agix ipdrun-06），
日期不是问题；但拼出来的提示词写着工作目录、记忆与 scratchpad 的目录、操作系统和 shell，而每个后端都在自己的临时目录里（`target/live/` 下；不用系统的临时目录，macOS 上那是会话可写的根，引擎会略去其下包的 skill 目录），
所以对一般的用例，严格回放每一次调用都对不上。

**真录的那几份照严格回放跑**：`api/strict-replay.spec.ts`（`@strict`）把 `record-fixture.mjs` 录的每一份
（`api/recorded.ts` 的 `RECORDED`：每份怎么录的——那句话、场景、后端，扩展包的那几份在装着 showcase 的二进制上；
请求里带着工具当场编出来的 pid、任务 id 的三份写明 `varies`，只按位置回放）照录的那样起后端，在录的那个目录
（`/tmp/harnix-fixture/<名字>`，testkit 的 `STRICT_ROOT` 与 `fixedScratch`；目录旁边有锁，另一个检出的运行会等）、
用录的那句话、`SHELL=/bin/zsh` 重放，强制严格。它在 `api` 层里，两种拓扑都跑；提示词写着操作系统，所以只在 macOS 上跑，
别处跳过。子 Agent 的会话（`spawns-agent`、`app-subagent`）也一样严格：它继承父会话的 Environment，提示词里的日期是录像的。都得全过。
它红了，就是这个构建发给模型的东西变了（提示词、工具表、场景参数）：照 §6 重录，再看用它的用例断言的东西还在不在。

`HARNIX_REPLAY_REPORT=1`：任何一次回放的调用和录像对不上，就让它所在的用例失败（照样放回去、跑完）。在固定目录之外
每次调用都在路径上对不上，所以它是诊断用的：看一个改动让哪些请求变了，不进 `check.sh`。

`ui` project 永远回放：一个布局测试因为模型慢了而失败，大家就学会了无视它。它的预算是每个用例 120 s（里面的等待最长 30 s，
开页面再 15 s），失败的用例再跑一次（`retries: 1`）：第二次过了算 flaky，不算失败，但 `scripts/check.sh` 在那一层和汇总里
逐条列出来；两次都失败才是失败。

标着 `replayed: true` 的 API 套件在 live 模式下也自己起一个回放的后端：它的价值就是每次在同一处
调同一个工具，对着真模型就成了另一个同名的测试。标着 `needsLiveModel` 的只在 `--live` 下跑
（`turns` 要真实耗时的轮，`recordings` 要的是录像**被写下**，回放的会话不写）。

### 模型环境

`pnpm live --matrix flash` 在两种连接方式下检查 Agix 版本与能力、输出模式校验、结构化回复和子任务模型。主模型和子任务都只用 Flash。
将本地配置保存在 `.env/deepseek.env`（权限 600），设置 `HARNIX_LIVE_PRIMARY=ds`、`ANTHROPIC_AUTH_TOKEN`、
`ANTHROPIC_BASE_URL=https://api.deepseek.com/anthropic` 和 `ANTHROPIC_MODEL=deepseek-flash`。所有模型别名也必须使用 Flash。

在配置文件中设置 `HARNIX_LIVE_DS_WINDOW=00:30-07:30`，可限制 DeepSeek 真实调用时段。使用北京时间，包含开始时间，不包含结束时间，支持跨午夜。
窗口外不向测试后端提供 DeepSeek 密钥。窗口结束时 testkit 会终止持有该密钥的测试后端，正在执行的测试可能失败。离线回放不受限制。

`pnpm live --codex` 单独用当前登录的 Codex CLI 非交互验证结构化回复，不经过 Harnix 协议。需要代理时可设置 `HTTPS_PROXY`。
`pnpm live --matrix browser` 先检查 Chromium 能否启动，再执行浏览器回归。包含设置页原生授权、状态复核和撤权。需要先构建前端，并准备与源码匹配的后端和打包工具。

### macOS 原生扩展验收

- `pnpm live --matrix sidecar` 对两种传输和两个 WASM 载体分别执行本机授权、项目沙箱用例。后者必须在可运行 sandbox-exec 的普通 macOS 终端执行。前置检查不通过时相应组显示 blocked，退出码为 2。已失败的功能测试按其失败码退出。测试不会自动把沙箱组降级为本机执行。
- 原生测试先编译 C 程序，使用 codesign 本地临时签名，并验证去掉签名的副本被拒绝。另用测试发布者密钥签署 .hxp，覆盖用户安装、签名预装和被篡改的包。这不能替代发布时的 Developer ID 和公证流程。
- 通过文件变化触发主动事件。两个 SPACE 的订阅分别验证程序 PID、投递顺序、注销和重连。只读与读写目标分别探测项目内写入及项目外的读写，沙箱组须拒绝越界。
- `pnpm live --codex-sidecar` 在已登录 Codex CLI 的 Mac 上执行一次双 SPACE 测试。仅将测试用数字标记及错投、乱序对照交给非交互式 CLI 分类。程序断言先执行，再检查分类结果。普通回放不调用 Codex，此项无需 DeepSeek。

模型的凭据从一个文件读，目录按其中的 `deepseek.env` 处理。`HARNIX_LIVE_ENV` 点名的那个；没点名就用这个检出里的 `.env`（里面有模型的 key 时）；再没有就用旁边的
`../Agix/.env`——引擎自己的 LIVE 层读的那份，变量相同（DeepSeek 是 `ANTHROPIC_*`，Claude 是 `CLAUDE_*`）。只有 `ANTHROPIC_*`、
`CLAUDE_*`、`HARNIX_*` 交给后端：和别的检出共用的文件里可能有后端用不着的 token。

**主 provider** 是 `HARNIX_LIVE_PRIMARY`（环境变量或文件里写都行）：缺省 `cc`——Claude 的端点（`CLAUDE_BASE_URL`，官方地址就不写；
`CLAUDE_API_KEY`），引擎用它自己的缺省模型（Sonnet）；`ds` 是 DeepSeek（文件里的 `ANTHROPIC_*` 照原样）。live 模式下后端的引擎
缺省用主 provider，`record-fixture.mjs` 也用它录；另一个是下面多模型用例的第二个 provider。不论哪个是主的，DeepSeek 的变量都另存一份
`HARNIX_LIVE_DS_BASE_URL`、`HARNIX_LIVE_DS_API_KEY`、`HARNIX_LIVE_DS_MODEL`，Claude 的留在 `CLAUDE_*`。这些都由 testkit 的 `loadEnv`
（`ui/packages/testkit/src/env.ts`）做，套件和 `scripts/check.sh` 用的是同一个：`check.sh` 的 `has_model` 问它主 provider 有没有 key。

### 多模型

跨厂商的用例用两个 provider，都从模型环境读（`tests/live/api/models.ts` 的 `liveProviders()`）：

| id | 厂商 | 端点与 key | 模型 |
|---|---|---|---|
| `ds` | DeepSeek，走它的 Anthropic 兼容端点（`api "anthropic"`） | 文件里的 `ANTHROPIC_BASE_URL`、`ANTHROPIC_AUTH_TOKEN`（后端环境里是 `HARNIX_LIVE_DS_*`） | `ANTHROPIC_MODEL`（flash），`tiers {strong: 它}` |
| `cc` | Claude 官方端点（`vendor "anthropic"`） | `CLAUDE_BASE_URL`（官方地址就不写）、`CLAUDE_API_KEY` | `HARNIX_LIVE_CC_MODEL`，没设就 `claude-sonnet-5-5`，`tiers {strong: 它}` |

key 不写进设置：provider 的 `api_key_env` 指向后端环境里的变量，`--live` 把模型环境交给后端。变量缺哪个，`liveProviders()` 里那一项就是 `null`。

- `provideModels(api, ids, { order })`：用 `settings.setProvider` 写这几个 provider，`model.order` 设成 `order`（第一个是缺省），
  等到引擎报出它们；某个 id 的变量缺了就 `test.skip` 并说缺哪个。
- `probe(api, id)` / `requireUsable(api, id)`：provider 配好之后问引擎列一次模型（`settings.listModels`，不花 token），key 被端点拒就返回原因，
  用例据此 `skip`，不失败，也不悄悄通过；端点不列模型（`MODELS_UNSUPPORTED`）不说明 key 有问题，算能用。每个 worker 只问一次。
  `CLAUDE_API_KEY` 过期或被拒时（`authentication_error`）只有用 `cc` 的用例跳过，所以凡是用 `cc` 的用例都先 `requireUsable`，其余只用 `ds` 的照跑。
  把用 `cc` 的用例单独写成一个 `test(...)`，别和 `ds` 的混在一个里。
- `scripts/check.sh` 的 live 层的 `has_model` 只看主 provider 的 key；第二个 provider 的 key 没有或被拒时，用它的用例自己跳过，不影响这一层的结果。

路由（Agix 0.4.2）：会话的调用从它的路由头部发出（流程里自己有会话的任务、run 的主会话各自点名 provider）；子 Agent 只写档位
（`model: strong`）时用主会话那家的同一档，写了 `provider` 时从那家起，其余照主会话的路由回退。子 Agent 点名的 provider
必须在主会话的 `model.order` 里，所以 `provideModels` 把 `ds`、`cc` 都写进去。`api/flow-models.spec.ts` 有三条：

- `models-ds`：`t_ds` 在自己的会话里，断言 `observability.trace` 每次调用的 provider 与 model；`agents` 站两个子 Agent 只写档位，都由 `ds` 服务
  （`ds` 只配了 flash，三档同一个模型）。
- `models-mixed`：同一站里 `t_ds`、`t_cc` 各在自己的会话里并行，逐次核对 provider 与 model。
- `models-sub`：主会话在 `ds`，子 Agent `a_ds` 只写档位、`a_cc` 写 `provider: cc`；按 `observability.usage` 里每个子 Agent 的模型断言各由哪家服务。

```sh
pnpm live --live api/flow-models.spec.ts   # 只跑它；不加 --live 整个套件跳过
```

## 4. 结构

```text
ui/packages/core/            @harnix/core：协议类型（生成）、协议客户端、会话状态；Vitest
ui/packages/react/           @harnix/react：对话组件、贡献注册表、i18n、令牌；Vitest（jsdom）
ui/packages/shell/           @harnix/shell：界面本身；Vitest，构建到 ui/dist
ui/packages/ext-sdk/         @harnix/ext-sdk：扩展包界面在隔离 iframe 里的一侧（桥 harnix-ui-bridge@3、mock 宿主）；Vitest
ui/packages/ext-kit/          @harnix/ext-kit：iframe 里的外壳令牌与基础组件；Vitest
ui/packages/testkit/         @harnix/testkit
  src/launcher.ts            startHarnix：独立的 HOME、数据根、引擎根、项目、端口、拓扑、回放目录；都在 target/live/ 下（scratchDir）
  src/api.ts                 connect：基于 @harnix/core/client 的测试客户端；finish、inconclusive；覆盖计数
  src/fixtures.ts            Playwright 夹具：harnix（每个 worker 一个）、api（每个用例一个）、mode
  src/suite.ts               defineSuite：0.3 套件形状的适配
tests/live/
  playwright.config.ts       两个 project：api、ui
  api/<名字>.spec.ts          API 套件
  ui/<名字>.spec.ts           界面套件（ui/page.ts：开页面、按录像建会话、打字）
  fixtures/recordings/       模型录像
  features.mjs               功能模块的行，以及每一层为什么可以是零
  coverage.mjs → coverage.md 覆盖表（生成）
  record-fixture.mjs         录一份新的录像
```

## 5. 写一个测试

### 新写的：直接用夹具

```ts
import { expect, finish, test } from "@harnix/testkit";

const TAGS = { tag: ["@feature:sessions", "@layer:api"] };

test("a new session is idle and in the list", TAGS, async ({ api }) => {
  const { session_id } = await api.call("harnix.session.create", { scene: "harnix", project_root: api.project });
  try {
    expect((await api.call("engine.session.get", { session_id })).turn_state).toBe("idle");
    const { sessions } = await api.call("harnix.sessions.list");
    expect(sessions.some((s) => s.session_id === session_id)).toBe(true);
  } finally {
    await finish(api, session_id);
  }
});
```

界面测试拿 `page` 和 `harnix`：`await page.goto(harnix.url)`。

界面测试按元素是什么来找，不按它画成什么样：用 `data-testid`、角色（`getByRole`：外壳的菜单、树、页签、对话框都有角色）、
数据属性。状态读 `data-state`（或 `aria-selected`、`aria-pressed` 这类 ARIA 属性），不读 `.on` 这类样式类：改了外壳的样式，
行为没变的测试不该跟着坏。常用的几个在 `tests/live/ui/page.ts`：`connected`、`spaceEntry`、`sessionRow`、`settingsSection`、`tab`。

要一个配置不同的后端（种子数据、只开一种拓扑、带某个 profile 段），在用例里
`startHarnix({ seed, topologies, profile })`，用完 `await backend.dispose()`（等进程退出再删目录；`stop()` 不等，已标 `@deprecated`）。

### 0.3 迁过来的：`defineSuite`

0.3 的 17 个 API 套件原样搬了过来（M1-6），形状保留，好让「迁移后的套件与迁移前逐条对得上」
可以一眼核对：

```ts
defineSuite("hub", { feature: "sessions" }, {
  needsModel: true,           // 没有模型也没有录像时跳过
  setup: async ({ backend }) => ({ /* 并进每个用例的上下文 */ }),
  tests: {
    "what this shows": async ({ client, backend, replay }) => { /* 抛错即失败 */ },
  },
});
```

Playwright 会把这些用例的位置记成 `suite.ts`（`test()` 在那里调用）。看用例名前面的套件名即可。

### 客户端

- `call(method, params)`：被拒就抛出 JSON-RPC 错误。
- `refused(method, params)`：返回错误，走通了返回 `null`。
- `waitFor(predicate, { timeout, describe })`：等一帧；`describe` 是超时消息里写的「在等什么」。
  **等条件，不等时钟**：这是「慢」和「不稳」的区别。
- `eventsOfKind(kind, sessionId)`、`text(sessionId)`：收到了什么。
- `handshake`、`project`、`backend`。

客户端之外，testkit 还给：`runTurn(api, session, message, { decision, timeout })`（发一句、用 `decision` 答这轮里的每个
权限提问，子 Agent 的也算、答过的不再答，等结算；返回结算帧和答过的提问）；`alive(pid)`、`gone(pid, within)`；
`dropSessions(api)`（见「收尾」）。

每个用例**自己一个客户端**。事件日志是按客户端记的，共用一个时，一个用例能匹配到前一个用例产生
的帧，有两个用例就这样隔一次绿一次红。

### 收尾

起过一轮的用例都以 `finish(client, sessionId)` 结束：中断，**等结算**，再删除。删一个还在跑的
会话，引擎会继续为一个不存在的东西干活，下一个用例来买单。

共用 worker 后端（`harnix` 夹具）的界面用例在 `afterEach` 里 `dropSessions(api)`：后端上每个实例、每个 space 的会话都停下、删掉，
上一个用例留在提问上的会话、多出来的一行列表，不归下一个用例数。

### 三种结果，不是两种

通过、失败，以及**不确定**：权限测试的模型压根没去调工具，就没有证明权限是好的；报绿是撒谎，报红
会让人学会无视红。抛 `inconclusive(reason)`，报告里是跳过，原因写在注释里。

## 6. 录像

```sh
node tests/live/record-fixture.mjs <名字>                            # 需要模型环境；api/recorded.ts 里的一份，照它写的录
node tests/live/record-fixture.mjs <名字> "<提示词>"                 # 需要模型环境；harnix 场景
node tests/live/record-fixture.mjs --scene code <名字> "<提示词>"    # 别的场景
node tests/live/record-fixture.mjs --check                              # 已有的录像文件形状对不对（不要模型）
```

用套件自己的 `startHarnix` 与 `connect` 起后端（同一个二进制、`HARNIX_BIN`、同样的参数与目录布局），在
`/tmp/harnix-fixture/<名字>` 里建会话，发提示词，所有权限提问一律允许（否则工具调用的录像停在提问那里），轮结束后
停掉后端，把录像拷到 `tests/live/fixtures/recordings/<名字>/`；会话起过子 Agent 的，子 Agent 的调用作为第二个会话
并进同一份。用例建会话时带 `options: { recorder: { name: "<名字>" } }`，回放模式下的后端就取这一份；不在回放模式时
这个名字被忽略，调的是真模型。录完在 `api/recorded.ts` 的 `RECORDED` 里加一行（名字、那句提示词，以及场景、后端这些
和缺省不一样的），在 `recordings/README.md` 的表里加一行。`RECORDED` 里已有的，`record-fixture.mjs <名字>` 照它写的重录。

`record-fixture.mjs` 只是命令行的薄壳：录像本身是 `@harnix/testkit` 的 `record(name, { message, scene?, backend?, play? })`（[harnix-ext.md](harnix-ext.md) §24），
应用要录自己的录像也调它；`api/recorded.ts` 管的是每一条怎么起后端（`backend`）、怎么玩（`play`）。`--check` 即 `recordingsCheck()`。

`node tests/recordings.mjs`（`offline` 层）查两件事：用例回放的每个名字（`recorder: { name }`、`join(RECORDINGS, …)`、
参数名是 `fixture`/`recording` 的辅助函数收到的字面量、`harnix-testapp` 给流程会话起的 `flow-…`）都是一个录像目录；
每个录像目录都有东西回放它（被点名，或者是某个流程站点的 `flow-<站点>`）。

方法或主题改名后，录像里说过旧名字的块（工具描述、`flow_guide` 返回的指南）要改写：`node scripts/rewrite-recordings.mjs`
把块里的旧名字换成新名字，块按新内容重算摘要（文件名与 `calls.jsonl` 里的引用一起改）；`--check` 只查不写，有要改的就退出 1。

**读录像的测试**（轨迹的调用与轮、用量，对话里的请求信封）不能用回放的会话：回放的会话不录，读者经引擎的协议只读
会话自己录下的那份。它们在一个录制的后端上（`launchFor("none")`：没有可回放的、也没有模型，所以不跑轮）建一个会话，把一份录像
放到 `main` 录它的地方，录像里原来的会话 id 换成这个会话的（`ui/page.ts` 的 `recorded`）；会话的第一次调用才会重写录像，
它一次也不调。手写的行要带引擎的读者要的字段（`recording` 行的 `name`，`call` 行的 `provider`、`params.thinking_mode`、`tools` 等）。

录像按位置回放。每个后端都有自己的数据根、HOME 和项目，全局记忆与 telemetry 不会串进来（N-003）。
隔离以后回放仍然错位（同一轮里可选的旁路调用时有时无），就向 Agix 提「按调用种类匹配」，不在
Harnix 侧绕过。

### 手做一份录像

会话不是 `record-fixture.mjs` 建的（模板实例、spawn 的 daemon、流程站点、应用后端建的会话），或者测试要的回答真模型给不出来的，
录像是手做的（`recordings/README.md` 表下写了每份为什么）。照已有的 `app-*` 做（`tests/live/fixtures/recordings/README.md` 里每一份都写了是从哪一份改出来的）：

1. 拷一份结构相同的：一次工具调用加一句话的，从 `calls-a-native-tool` 或 `app-echo` 拷；两个会话的（子 Agent），从 `app-subagent` 拷。
2. 改 `calls.jsonl` 里属于它自己的那几行：`tool_args_chunks` 的 `args`（工具输入的 JSON 文本）、`kind: "tool_use"` 那一块的 `name` 与 `input`、
   `text_chunks` 的 `texts`（最后那句话）。扩展包的工具名是 `ext__<id 的 . 换成 _>__<工具>`，进程内与 spawn 的实例里一样。
3. `blobs/` 里是请求的内容（按哈希存）。缺省回放按位置、不严格，请求和录下的不一样只记日志，所以 blob 可以原样留着。手做的录像
   严格回放过不了，也不进 `strict-replay.spec.ts`；要它也过，就得用 `record-fixture.mjs` 真录一份。
4. 在 `recordings/README.md` 的表里加一行：它演示什么、从哪一份改出来、改了什么。
5. 用例建会话时带 `options: { recorder: { name: "<名字>" } }`。

已有的手做录像里，`app-runext` 是模型调 `RunExt` 跑 showcase 插件的命令（`api/packages-agent-part.spec.ts`），从 `app-echo` 改出来。
`ui/three-parts.spec.ts`（hello-app 的 greeter：三个部分）和 `ui/spaces.spec.ts` 一样要 hello-app 的发布构建
（`examples/hello-app/scripts/build.sh`），没构建就跳过。

## 7. 覆盖表

每个用例带两个标签：`@feature:<id>`（`tests/live/features.mjs` 里的一项）、
`@layer:api|ui`。`tests/live/coverage.md` 由标签生成：

```sh
pnpm --filter @harnix/live-tests coverage          # 重新生成
node tests/live/coverage.mjs --check               # scripts/check.sh 跑的就是它
```

`--check` 在这几种情况下失败：

- `coverage.md` 和标签算出来的不一样（删了一个用例、加了一个没重新生成）；
- 用例没带标签，或者标了不存在的 `feature`；
- 某一行在某一层是零，`features.mjs` 里又没写 `na`（不适用，写理由）或 `pending`（哪个里程碑补）；
- 一行已经有用例了，还标着 `pending`；
- 「进程载体」一列：行标了 `carrier`（`features.mjs`，经扩展包的行）而在 `--carrier process` 下一个用例也没有，或者没标却有（该列数的是 `CARRIER_SUITES` 在进程载体下列出的用例，API 与界面合计）；
- 一个 `@gap` 用例没写等什么修。

不算覆盖的两种：

- 声明处就 `test.skip`、`test.fixme` 的用例不计数，表下面只写个数（运行时才跳的，`--list` 看不到，照常计数）。
- **钉住已知缺口**的用例打 `@gap`：它把一个已知的错误行为照原样断言（缺口在时它绿），好让修好那天它红。它不计进行里，
  在表下面「已知缺口」一节单列，带着等什么修。`defineSuite` 的套件在 meta 里写 `gaps: { "<用例名>": "<等什么修>" }`；
  直接用 `test` 的写 `tag: ["@gap", …]` 加 `annotation: { type: "gap", description: "<等什么修>" }`。修好之后改成正确的断言、去掉 `@gap`。

### API 方法覆盖

跑完 `api` project 会打印两组数，比的是后端 `harnix.reachable` 说客户端能调的方法，不是手写的清单：

```text
── API coverage ──
  56/56 reachable methods called (100%)
  25/56 also driven into an error (45%)
```

第二个数存在，是因为第一个数太容易满足。一个只回答过、从没被拒绝过的方法，参数没被检查过，前置
条件没被测过，拒绝路径没走过。**它不会也不该到 100%**：不带参数的方法（`harnix.hello`、各种
`*.list`）没有失败可走。它的用处是：加了一个有参数的方法，这个数掉了，那就是信号。

第一个数是门槛：`scripts/check.sh` 跑整个 `api` project 时设 `HARNIX_COVERAGE_GATE=1`，后端说能调、却没有用例调到的
方法让这一层失败，除非 `features.mjs` 的 `UNCALLED` 写了它和理由；`UNCALLED` 里的方法有用例调到了也失败，免得清单
替已经做完的事继续开脱。只跑一个文件时不设，只打印。

## 8. 扩展包的测试

扩展包（WASM 扩展）的套件跑缺省构建的 `harnix`：它带着两种载体（`wasm`、`proc`）。

| 东西 | 在哪 |
|---|---|
| `harnix` | 缺省构建（`target/release`），同 `pnpm live`；载体由 `--carrier` 定（`tests/live/api/packages-host.ts`） |
| 打包工具 `harnix-pack` | `cargo build --release -p harnix-pkg --features compile --bin harnix-pack --target-dir target/packages`；`scripts/check.sh` 编好（设了 `HARNIX_BIN` 时套件不再问 cargo），单跑时套件自己编 |
| 带 `wasm,proc` 的 `harnix-testapp` | 同一个目录；信 mock 商店、能缩短休眠的只有它（见下面的两个构建方法） |
| 示例包 | `examples/packages/showcase`：测试开始时编组件（`wasm32-wasip2`）、为这个引擎编译、打成 `.hxp`，按源码哈希缓存在 `target/packages/showcase/` |
| mock 商店 | `tests/live/api/packages-store.ts` 在 `target/live/` 下的临时目录里用 `harnix-pack sign` / `countersign` / `index` 把 showcase 做成两个版本（0.2.0 多要几项能力）、写出 `index.json`，经 `[ext.packages] store = "file://…"` 给后端；mock 的发布者与商店密钥在 `tests/live/fixtures/store/`，只是测试钥 |

**Rust 这边**（载体与沙箱的测试见 §2.1）：

- `harnix-pkg-vm` 拿真组件跑：`crates/pkg-vm/tests/fixtures/` 下的组件用 `cargo build --target wasm32-wasip2` 现编（rustc 的 wasip2 链接器直接出组件，
  不需要别的工具），按源码哈希缓存在 `target/tmp/` 下。第一次之前 `rustup target add wasm32-wasip2`。它跑两遍：`cargo test -p harnix-pkg-vm` 是产品的
  构建（不带编译器，那里的测试加载编译工具编出的产物），`cargo test -p harnix-pkg-vm --features compile` 跑组件测试。
- `cargo test -p harnix-pkg-host --features compile`：宿主核心对着假的 `Kernel` 与 `Agent`，它们与 `Control` 每个方向的每次调用都经
  `harnix-pkg-port` 的回环适配器（feature `loopback`）用 `serde_json` 编码再解码，证明这条边界能搬上 RPC。
- `cargo test -p harnix-ext-packages`：`packages` 的装、用、停、卸与装到一半失败的回滚（`crates/ext/packages/tests/lifecycle.rs`）。
- 签名、目录、披露的逻辑另有单测（`crates/pkg/src/{signature,store,disclosure,publish}.rs`）；休眠的规则在
  `crates/pkg-host/tests/idle.rs`（闲置时限由 `Start::limits` 给）与 `crates/pkg-vm/tests/hibernate.rs`。

**LIVE 这边**（都在 `tests/live/{api,ui}/packages*.spec.ts`，另有 `package-ui.spec.ts`）：装与运行时、后端、商店、iframe、行内点、休眠，API 与界面各一份，
两种拓扑都跑，进程载体再跑一遍（§3）。`api/packages-process.spec.ts` 只在进程载体上成立：重启、置于一旁、版本与复核、它的 space 的会话在 `proc.<id>`、
唤醒、沙箱开着的 showcase 加 agent 包（真的 showcase 起来、它的 Agix 调一次 shell 工具；要模型的几条先 `provideModel`）。

- iframe 的套件装 showcase：未签名、商店签的界面画在沙箱 iframe 里，受信发布者的进页面，`[interface] isolate = true` 时同一个包也进 iframe
  （套件用 mock 发布者的钥匙现签一份）。iframe 里的东西用 `page.frameLocator` 找，看它自己的世界（存储、令牌、网络）用 `frame.evaluate`。
- `@harnix/ext-sdk` 与 `@harnix/ext-kit` 有自己的 Vitest（SDK 带 mock 宿主）；showcase 带着两者构建出的文件（`ui/frame/vendor/`），
  `node tests/app-ui-vendored.mjs` 在 `frontend` 层查它们是不是最新的（`--write` 重新生成）。
- 休眠的套件在测试里把 showcase 改成 `[backend] resident = "on-demand"`（`watch_sessions = false`，`init` 不订阅），跑在带 `wasm,proc` 的 `harnix-testapp` 上。

**测试应用的两个构建方法**（`harnix-testapp` 用，`harnix` 缺省构建里 profile 改不了）：

| 方法 | 做什么 | `harnix-testapp` 怎么用 |
|---|---|---|
| `Packages::store_keys(keys)` | 用这些 hex 的 ed25519 公钥验商店副署，替掉内置的商店公钥 | mock 商店的公钥（`tests/live/fixtures/store/mock-store.pub`） |
| `Packages::idle(duration)` | 所有 `on-demand` 后端闲置这么久就休眠，替掉清单的 `idle_secs`（不短于一分钟的那条规则只对清单） | 环境变量 `HARNIX_TESTAPP_APP_IDLE_MS`（毫秒），休眠的套件设它 |

它的 `fakehost` 扩展持 `extensions.manage`，经宿主的登记口装一个假包，测运行期登记与撤下（`crates/testapp/src/fake_app.rs`）。
`harnix` 内置的是商店自己的公钥，所以 mock 商店在它那里什么也装不上（套件也测这一条）。

## 9. 应用写自己的 LIVE：`@harnix/testkit`

在 Harnix 上做的应用用同一套东西测自己：`@harnix/testkit` 起进程、连客户端、给 Playwright 夹具。导出与选项的全表见
[Harnix 扩展](harnix-ext.md)。

- **起谁**：`startHarnix({ bin })` 的 `bin` 写应用二进制的绝对路径（不写是 `harnix`）。每个后端有自己的 HOME、数据根、引擎根、项目、端口。
- **配什么**：`profile`（追加在 `[transport]` 之后的 TOML）、`env`、`args`、`topologies`、`seed`（引擎读之前就要在的状态）、`uiDir`。
- **模型**：`replay: true` 读的是 Harnix 自己的 `tests/live/fixtures/recordings`；应用要用自己的录像，`args: ["--replay-dir", <目录>]`；
  `replayStrict: true` 是严格回放。
- **标签**：用例打 `@feature:<功能>`、`@layer:api|ui`，应用可以照 `tests/live/coverage.mjs` 生成自己的覆盖表。
- **收尾**：`await backend.dispose()`（等进程退出再删目录），不要用 `stop()`；起过一轮的用例以 `finish(client, sessionId)` 结束。
- **组件测试**：`link:` 进来的 `@harnix/react` 会从 `harnix/` 那边解析 `react`，vitest 里写 `resolve: { dedupe: ["react", "react-dom"] }`。

写扩展包的人测法一样：`bin` 指带 `wasm`（或 `proc`）的二进制，profile 写 `[ext.packages]` 的 `dev = true` 与 `carrier`，`packages.installFile` 装自己的 `.hxp`（先答披露与 digest，带 `consent: <digest>` 再调一次才装；`tests/live/api/packages-host.ts` 的 `installFile` 把两步合成一个）
（见 [扩展包](harnix-ext-package.md)）；要真模型的用例先 `provideModel`（§3）。

## 10. 协议类型

`@harnix/core/protocol` 的 `generated/` 由 Rust 里真正序列化到线上的类型生成（`crates/harnix/tests/ts_export.rs`，ts-rs），
一个来源一个文件：`contract.ts` 是 `harnix-contract`（版本号、错误码、握手，`harnix.hello`、中枢的帧与行，
`harnix_contract::wire`），`readers.ts` 是 `harnix-engine-api` 的 readers（`observability.*` 的答），
`packages.ts` 是 `harnix-ext-packages`（`packages.list` 的行，连同清单的 `[inline]`）。只有一个第一方包读的生成进那个包：
`@harnix/flow` 的 `src/generated/flow.ts` 是流程库 `harnix-flow`（流程定义、运行记录、试运行、`flow.defs` 的行）与 `harnix-ext-flow`（`flow.start` 的参数），由它的 `types.ts` 转出：

```sh
cargo test -p harnix --features ts --test ts_export                     # 改了这些类型后：重新生成，连生成的文件一起提交
HARNIX_TS_CHECK=1 cargo test -p harnix --features ts --test ts_export   # 只比对：有漂移就失败，并点名文件
```

`scripts/check.sh` 的 `frontend` 层跑第二条，手改生成的文件或忘了重新生成都会失败。`ts-rs` 只在各 crate 的 `ts` feature 下
链接（`harnix` 的 `ts` 把它们一起打开），不进发布的二进制。

**加一个字段或一个方法**：字段加在序列化它的 Rust 结构上（中枢的帧与行在 `harnix_contract::wire`，各扩展的答在它自己的
`wire` 模块），加法就写成 `Option` 加 `skip_serializing_if`（并标 `ts(optional)`），重新生成，再在 `ui/packages/core/src/protocol/frames.ts`
的 `Methods` / `Notifications` 表里把新方法或新通知接到它的类型上；界面包从 `@harnix/core` 拿类型，不自己再声明一份。
引擎的形状（`harnix.event` 的负载、`engine.*` 的答、`SessionInfo`）不生成，手写在 `engine.ts`，照 `hello.engine_protocol`：
它们是 Agix 的，不在这个协议的加法承诺里。一个新的 Rust 来源要在 `ts_export.rs` 里加一个文件（`Generated`），
它的 crate 加一个 `ts` feature，`harnix` 的 `ts` feature 带上它。
