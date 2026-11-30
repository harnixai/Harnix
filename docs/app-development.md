# 在 Harnix 上开发应用：三种模式

[English](app-development.en.md)

> 三种模式都已实现。**缺省是模式 2**，Harnix 自己的二进制也是；模式 3 是选用的，给安全要求高的场景。
>
> 用词照 [术语](glossary.md)：「应用」是在 Harnix 上做出来的产品；往产品里登记方法、主题、space、界面、工具的东西都叫**扩展**，
> Rust 写、编进二进制的是**原生扩展**，装上的 `.hxext` 是**扩展包**。Agix 的包叫 **Agix 插件**，它可以是扩展包的一部分。
>
> 这是总览。原生扩展怎么写在 [原生扩展](harnix-ext.md)；扩展包怎么写（模式 2 / 3 共用）在 [扩展包](harnix-ext-package.md)；
> 为什么是这个形状在 [概念与架构](concept_and_architecture.md) §2.2、§4；Harnix 自带的 Harnix app（首页、会话、项目）、流程 space 与诊断在 [Harnix app](harnix-app.md)。

## 0. 一句话

**每个应用都是 Rust 写的。** 模式 1 是一个纯 Rust 应用；模式 2 在它上面再让扩展包跑在产品进程里（**缺省**）；
模式 3 让每个扩展包各跑在一个操作系统沙箱里的进程中，给安全要求高的场景（**选用，不是缺省**）。

Harnix 本身是**框架 + 第一方扩展**：Harnix app（首页、会话 space、项目 space）、设置、Agix 插件、观测、设备、用量记账、流程、定时、开发工具，都是用框架的公开扩展接口写的原生扩展；
管扩展包的 `packages` 也是。Harnix 自己发布的二进制 `harnix` 是全部第一方扩展加 `packages` 与两个载体，profile 不写载体时跑的是模式 2——
它本身就是一个模式 2 的应用。

### 三个部分 × 三种模式

一个扩展是一个身份（授予、审计），带至多三个部分，任意组合：**A Agent 部分**（一个 Agix 插件，原生扩展另有 Rust 一层）、**B 后端部分**（业务逻辑、数据、与 Harnix 和 Agix 的互通）、
**C 前端部分**（工作台的贡献点）。三种模式只改变 B 在哪跑，以及在模式 3 里包自己的 Agix 在哪跑；A 与 C 的写法在三种模式里一样。
方向只有一个：Harnix 调 Agix，Agix 插件从不调 Harnix（没有宿主 JS 库、没有回调）。部分的定义见 [术语](glossary.md)，各部分的写法见 [原生扩展](harnix-ext.md)（A §6、B §5、C §8）与 [扩展包](harnix-ext-package.md)（B §4、A §5、C §6）。

| 部分 | 模式 1：纯 Rust | 模式 2：同进程（缺省） | 模式 3：每个扩展一个进程 |
|---|---|---|---|
| **A Agent** | 原生扩展的 Rust 一层：`SceneLayer`、`Tool`/`ToolProvider`、`ToolHook`、`PromptGate`（要读宿主状态时用），在产品的引擎里；`EngineContribution::agent_package` 带一个 Agix 插件（宿主自带插件），也在产品的引擎里 | 同模式 1；扩展包的 `agent/` 装进 `install_into` 列出的产品实例，与产品的其它会话共用那个实例的 Agix，现在作用于该实例的每个会话（按 space 收窄等 harnixai/Agix#100） | 原生扩展同模式 1；扩展包的 `agent/` 装进**它自己进程里的 Agix**，只看得到自己 space 的会话；产品的 Rust 一层（`PromptGate`、工具钩子、场景层）不进它的引擎 |
| **B 后端** | 原生 `Extension` + `Registrar`，在产品进程里；没有扩展包，没有载体 | 同模式 1，再加 WASM 组件（WIT `harnix:ext@3.2.0`）：载体 `harnix-carrier-inproc`，每个包一台虚拟机，在产品进程里 | 同模式 1，再加同一个 WASM 组件：载体 `harnix-carrier-proc`（产品侧）+ `harnix-pkg-proc`（扩展进程的入口），在沙箱里的 `ext-proc`；产品只路由 |
| **C 前端** | 编进外壳的 UI 包 | 同模式 1，再加扩展包的 iframe 面与声明式行内点；受信发布者另可带进页面的 ES 模块 | 同模式 2，前端完全一样；它的会话内容外壳按不受信内容画 |
| 谁能写 | 产品方 | 同模式 1，加扩展包作者（第三方也可以） | 同模式 2，同一个包 |

B 给 Agent 工具与事件钩子，不碰提示词（提示词是 A 的）；B 经 `call-function` 调自己 A 部分的 `[[function]]`，经 `[events]` 听自己 space 的轮次。

### 加一样东西：用哪个接口

一行一件事，按部分分列；原生扩展的写法在三种模式里一样，扩展包只在模式 2、3 里有，Agix 插件（单独装的，或作为一个扩展的 A 部分）三种模式里都能用。
「原生」一列的 `r` 是 `register` 里的 `Registrar`，`cx` 是 `start` 拿到的 `ExtensionContext`；「✗」是这一种写不了，要找原生扩展。
「在哪讲」里 ext 是 [原生扩展](harnix-ext.md)，包是 [扩展包](harnix-ext-package.md)，harnix-app 是 [Harnix app](harnix-app.md)。

| 要加的 | 部分 | 原生扩展 | 扩展包（模式 2 / 3） | Agix 插件 | 在哪讲 |
|---|---|---|---|---|---|
| 模型能调的工具 | A / B | `Tool`、`ToolProvider`：`r.engine().provider(..)`；每台进程内实例都要：`r.engine_everywhere()` | `[[tool]]` + 组件的 `tools`（有状态、要 `net`、`secret` 的放这里） | `[[mcp]]`（外部进程）；`[[command]]` 经 `RunExt` | ext §6.1、§6.4；包 §3.3 |
| 改模型看到的提示词、场景 | A | `SceneLayer`：`r.engine().scene(..)`（块的来源由宿主记成 `harnix:<id>`） | `agent/` 里的 Agix 插件 | `[scene]`、`[[script]]` 的 `prompt.block` | ext §6.1、§6.3 |
| skill、agent 类型 | A | 随二进制带一个 Agix 插件：`r.engine().agent_package(AgentPackage::new(..))`（只到 `main`；space 自己的实例在 `InstanceTemplate::contribute` 里给）；例：`examples/hello-app/agent/`（起步模板在 `templates/app`） | `agent/` 的 `skills/`（按 space 给）、`[[agent]]` | `skills/`、`[[agent]]` | ext §6.3；包 §5 |
| 拦人说的话 | A | `PromptGate`：`r.engine().prompt_gate(..)` | `[events] on = ["prompt.before"]`：只观察与否决（不改写），只限包自己 space 的会话；模式 2（`main` 实例的会话）；模式 3 的会话在包自己的引擎里，没有这道门 | ✗（设置层的 `UserPromptSubmit` hook 是引擎的） | ext §6.1 |
| 工具调用前拦、加话 | A / B | `ToolHook`（`ToolProvider::hooks()`），要读宿主状态时用 | `[events]` 的 `tool.before` | `[[script]]` 的 `tool.around`、`tool.result` | ext §6.5 |
| 人或模型用的 `/命令` | A | 同 Agix 插件（经 `agent_package`）；例：hello-app 的 `greet`（`examples/hello-app/agent/`） | 同 Agix 插件（`agent/`） | `[[command]]`（工具 `RunExt`，输入框的 `/名字`） | ext §6.3、§6.4 |
| 宿主按名字调的一段 Agent 侧逻辑 | A，B 调它 | 写进带的插件；调：`engine.plugin.call`（能力 `engine.functions`） | 写进 `agent/`；后端调：`call-function`（只能调自己 A 部分的） | `[[function]]`（不进模型的工具表；Agix 插件调不到 Harnix） | ext §6.3；包 §4 |
| 方法、主题 | B | `r.method(..)`、`r.topic(..)` | `[[method]]`、`[[topic]]` + `backend-ext` 组件 | ✗ | ext §5.3；包 §3.4 |
| 自己的会话、驱动一轮 | B | `cx.sessions()`：`create`、`send`、`tap`；`SessionSpec` | 后端 `host.call("harnix.session.create" / "harnix.session.send", ..)`（只在自己的 space，要列进 `calls`） | ✗ | ext §7、§17.6 |
| 听轮次、记用量 | B | `cx.sessions().tap(..)`（一个会话）；`cx.turns()`（每个会话的记录，`sessions.observe`） | `[events] on = ["turn.started", "turn.settled"]`（自己 space 的） | ✗ | ext §17.5；包 §15 |
| 在一个会话下起子 Agent | B | `engine.session.startAgent`（`engine.control`） | ✗ | ✗ | ext §21.2 |
| space | B + C | `r.space(SpaceDecl)` + UI 包注册点 `space` | `[[space]]` + 面 `space`、`space.sidebar` | ✗（不能新增 space） | ext §8.2；包 §3.4、§6.2 |
| 一个 space 的独立实例 | B | `r.template(InstanceTemplate)`，`SpaceDecl::instance("template:..")` | ✗（模式 3 的包有它自己的引擎） | ✗ | ext §6.2 |
| 右栏页签、详情页 | C | 点 `sidebar.tab`、`details.panel` | 面 `sidebar.tab`、`space.tab`、`details.panel` | 界面模块（`[[x-harnix-ui]]`），不能往别的 space 加页签 | ext §22.3、§22.7；包 §6.2 |
| 设置里的一节 | C | 点 `settings.section` | 面 `settings.section` | 界面模块 | ext §22.3；包 §6.2 |
| 首页的区块、空对话下的卡 | C | 点 `harnix-app.home.panels`（Harnix app 定义）、`home.card` | 面 `harnix-app.home.panels`、`home.card` | 界面模块 | harnix-app §10；包 §6.2 |
| 对话里的卡片（扩展条目）、批准卡 | B + C | `cx.sessions().append_entry(..)` + 点 `flow.block`；批准走 `Access::device()` 的方法 | `[[inline.flow_block]]`（按钮调自己的方法） | ✗ | ext §7.2、§10.1；包 §6.5 |
| 工具行的样子 | C | 点 `tool.row` | `[[inline.tool_row]]` | 界面模块 | ext §22.3；包 §6.5 |
| 会话动作、快捷键、中区视图、跟着会话的代码 | C | 点 `session.action`、`shortcut`、`conversation.view`、`conversation.follower` | `[[inline.session_action]]`、`[[inline.shortcut]]`；面 `conversation.view` | 界面模块（`conversation.follower` 也收） | ext §22.3、§22.8、§22.10 |
| 进页面的界面模块 | C | 编进外壳的 UI 包 | `[[ui]]`（只 `trusted` 发布者） | `[[x-harnix-ui]]` | ext §22.6；包 §6.6 |
| 自己的能力 | B | `Manifest::defines(CapabilitySpec)` | ✗ | ✗ | ext §5.2、§17.4 |
| 自己的贡献点 | C | 后端 `r.ui().point(..)` + UI 包 `definePoint` | ✗ | ✗ | ext §22.3 |
| HTTP 路由、入站 webhook | B | `r.route(..)`、`r.static_dir(..)` | `[[route]]`：后端以 `route:<名>` 收到，来者匿名，产品先按清单判方法、路径、体积，进审计与披露；另有 `ui/` 的静态文件 | ✗ | ext §5.3；包 §3.3 |
| 定时 | B | 调 `schedule.*`（要被授予 `schedule.manage`） | 持久的：`calls` 里写 `schedule.own.*`，只管自己建的、落在自己 space 的会话（不能是任务）；另有非持久计时器（`set-timer`，进程重启即失） | ✗（模型用引擎的 `CronCreate`） | harnix-app §9；包 §3.2 |
| 流程包 | B | `Flow::builder().packs(..)`（内置的 xforge：feature `harnix/flow-bundles`）；项目自带 `<项目>/.harnix/flows/` | ✗ | `[x-harnix-flows] dir = ".."` | ext §23 |
| 流程的程序、只读工具、检查、外部审批、进程、钩子的出网 | B | `FlowBuilder::programs`、`tools`、`gates`、`approvals`、`exec`、`hook_transport` | ✗ | 检查与程序步骤：`[x-harnix-flows.gates]`、`.steps` | ext §23；`crates/flow/docs/guide.zh-CN.md` |

拿不准时：要读宿主状态的 Agent 侧逻辑只能在原生的 Rust 一层；要隔离、要第三方能写的，是扩展包；只改 Agent 行为、不要后端的，一个 Agix 插件就够了。

## 1. 三种模式

| | 模式 1：纯 Rust 应用 | 模式 2：Rust + 同进程的扩展（缺省） | 模式 3：Rust + 每个扩展一个进程（选用） |
|---|---|---|---|
| 是什么 | 用 Rust 写原生扩展，把 Harnix 装配成一个产品；不装扩展包 | 模式 1 的产品，再装扩展包：扩展包跑在产品进程里，每个包一台 WASM 虚拟机 | 模式 1 的产品，再装扩展包：每个扩展包一个进程，产品二进制以子命令 `ext-proc` 重新执行自己，里面是宿主核心、虚拟机与它自己完整的 Agix，关在操作系统沙箱里；产品只路由 |
| 谁写什么 | 产品方写原生扩展（`Extension`、引擎贡献、编进外壳的 UI 包） | 同模式 1；扩展包由扩展包作者写（第三方也可以）：WASM 组件（WIT `harnix:ext`）+ Agix 插件（QuickJS、skill、agent 类型）+ 界面（iframe 页面与声明式行内点） | 同模式 2，**同一个包** |
| 扩展包的能力从哪来 | — | 清单申请，签名、披露、人同意，记在同意记录里 | 同模式 2，产品侧复核 |
| 构建 | 库 `harnix`，不开载体的 feature；二进制里没有 wasmtime | feature `wasm`（`harnix` 二进制缺省开） | feature `proc`（`harnix` 二进制缺省也开） |
| profile | — | `[ext.packages] carrier = "wasm"`（只链了它、或两个都链又没写时不用写） | `[ext.packages] carrier = "process"`；平台要套得上沙箱 |
| 扩展包怎么分发 | — | 商店：发布者签名 + 商店副署，预编译 `.cwasm` | 同模式 2 |
| 给什么场景 | 功能都由产品方自己写、自己审，不让别人往里加东西 | 产品方挑选、可信度高的扩展包；省内存，一个进程 | 扩展包来自许多发布者、可信度参差：要隔开故障、文件与令牌 |

三种模式里产品方的原生扩展都一样，差别只在要不要装扩展包、装了跑在哪。

两种 WASM 载体都**建在原生之上**：`packages` 是一个原生扩展，它把每个装上的包照清单与同意记录登记成一个扩展，和原生扩展同一个描述、同一张路由表、同一套审计。
所以在内核里，扩展包就是一个扩展，只是信任是「同意」、能做的是原生的一个子集（[概念与架构](concept_and_architecture.md) §4.5）。

## 2. 模式 2 与模式 3

三个部分在各模式里的样子见 §0 的「三个部分 × 三种模式」。

- **基本二选一，但不写死在代码里。** 两个载体可以同时链进来（`harnix` 二进制就是），`packages` 按 `[ext.packages] carrier` 的名字取载体（两个都链又没写，取 `wasm`）；
  骨架与宿主组件的代码里没有按 feature 的分支。这一版里一个产品的全部扩展包都跟产品选的那一个载体走；按扩展包选载体的位置已经留在安装记录里。
  「扩展包的 Agent 在哪」（§10）是载体的属性，作者不该依赖它。
- **扩展包对载体中立。** 同一个 `.hxext` 在各个产品、两种载体下都能装。商店只有一种包，作者只写一遍。
- **缺省是模式 2。** Harnix 自己的二进制是它，推荐给要装扩展包的产品方的也是它；模式 3 是一个产品为了安全有意选的，不是升级路线。
  `templates/app` 起步时不开载体，是模式 1，要装扩展包时再开 feature。
  新建应用用 `node scripts/new-app.mjs <name> <dir>`（`--link-harnix` 把 `harnix/` 链到当前检出、`--offline-lock` 以 Harnix 的 `Cargo.lock` 起步：`tests/app-template.mjs` 就是这样建的）：它复制模板、改名、写 `[brand]`、生成依赖块，有 `harnix/` 时再跑 `check-pins`，没有就打印加子模块的命令（[原生扩展指南](harnix-ext.md) §4）。
  模板的 workspace 把 Harnix 的 crate 收作成员（它们要按应用的依赖表解析），但 `default-members = ["app"]`：在应用里直接 `cargo build` / `cargo test` 只动应用自己，不会把 Harnix 的全部 crate 一起编、一起测。

## 3. 资源使用

| | 模式 1 | 模式 2 | 模式 3 |
|---|---|---|---|
| 二进制 | 不带载体：没有 wasmtime，比带载体的小几 MB | 带载体 ≤ 104 MB（`budget` 层的上限；`harnix` 的缺省构建实测 52.9 MB）：带的是 wasmtime 的运行时，不带编译器 | 同模式 2：**同一个二进制也是扩展进程**，没有第二个程序要分发 |
| 每个扩展包的常驻开销 | — | 常驻 Store 的线性内存：以清单的 `memory_mb` 封顶，通常几 MB；整个进程共用一个引擎，`.cwasm` 代码按文件映射 | 一个进程：虚拟机、异步运行时、有 `agent/` 或 `[[space]]` 时它自己的一台 Agix。代码页与产品共享同一个文件映射。上限 ≤ 80 MB；实测（带它自己的 Agix、开着沙箱）空载 25.4 MB，开一个会话 28.8 MB |
| 工具调用 | 进程内 | 每次一个调用 Store，用完即弃 | 它自己引擎里的会话在进程里本地调；产品实例的会话经扩展线过去，多一跳 |
| 起来与闲着 | — | `resident = "on-demand"` 的扩展包闲置后卸下后端，下一次调用冷启动（毫秒级） | 启用到能答 ≤ 4 s，实测约 44–47 ms；闲置后连进程一起停，下一次要它做事时再拉起，按需唤醒实测 31–35 ms；只读的列表由产品侧存下的会话列表答，不唤醒它 |
| 上限与记账 | 产品自己的 | 每台虚拟机：内存、单次调用时间（epoch 中断）、存储（kv + `/data`）；一个工具连续出错只停那个工具，后端反复崩溃就置于一旁 | 进程里同样的虚拟机记账；另有进程级的：Linux 上的地址空间上限，存储由产品在快照时量，超上限 10% 停掉它 |
| 规模感 | — | 几个到二十来个扩展包，合计几十到一两百 MB | 每个扩展包一个进程，内存随扩展包数线性增长 |

## 4. 安全性

谁在什么边界里，能碰到什么：

| | 模式 1 | 模式 2 | 模式 3 |
|---|---|---|---|
| 信任来源 | 出身：编进二进制，产品方负责审查；特权只是装配时授予的那几项能力 | 扩展包：签名，商店副署（store）、受信发布者（trusted）；未签名只在开发模式跑。能力来自人同意的清单 | 同模式 2 |
| 后端代码 | 原生 Rust：内核级源码，结构约束只防误 | 扩展包在 WASM 沙箱里：内存安全；没有环境里的文件与网络，`net` 精确主机、`env` 名单、`fs` 预开目录、`storage` 上限，逐项在宿主函数里查 | 同模式 2，外加进程边界与操作系统沙箱（macOS `sandbox-exec`、Linux Landlock） |
| 对 Harnix 的调用 | 以 `ext:<id>` 进路由表，按每行的访问与它被授予的能力判 | 扩展包以 `ext:<id>` 进同一张路由表，只到同意的 `calls` 与自己的名字，再收窄到自己的 space 与会话；被拒的记审计 | 同模式 2；调用经扩展线进产品，元数据只是提示，产品重签调用 id、重算调用链 |
| Agent 部分（QuickJS、skill） | 原生，可信 | **弱点**：扩展包的 Agix 插件装进产品的实例，QuickJS 在实例共用的 Agix 里跑，看得到那个实例里其它会话的事件；它的信任来自签名，不来自沙箱 | 在扩展自己的 Agix 里跑，只看得到这个扩展自己的会话；**产品的引擎策略（`PromptGate`、工具钩子、场景层）也不进它的引擎** |
| 界面 | 编进外壳的 UI 包，可信 | 扩展包的界面进隔离的 iframe（不透明源、`sandbox`、CSP `connect-src 'none'`），只经桥；它能调什么由服务端取「设备的权力 ∩ 清单」；受信发布者可以带进页面的模块 | 同模式 2，前端完全一样；它的会话内容外壳按不受信内容画 |
| 故障 | 产品自己的 | 虚拟机的陷阱、超时、内存超限被接住，只停这一个扩展包；**但** wasmtime 或宿主函数的 bug、Agix 插件里的问题会波及整个产品进程 | 只影响这个扩展进程；监护器退避重起，反复崩溃就置于一旁 |
| 文件与数据 | 产品自己的 | 每个扩展包自己的 kv 与 `/data`；同一个进程，靠代码边界分开 | 沙箱里只看得见自己的运行目录与包：读不到令牌、设备、别的扩展、产品引擎的数据、自己的同意记录 |
| **网络与模型凭据** | 产品自己的 | `net` 在产品侧判，对 WASM 是边界 | **挡不住**：沙箱里网络开着，被攻破的进程可以直接连任何主机，包括回环上别的服务；它的引擎用的是产品写给它的 provider（只有设置页的，产品环境里的 `ANTHROPIC_*` 不进它），模型凭据在它手里 |

**一句话**：模式 2 的隔离靠 WASM 沙箱、路由表、同意与签名，挡得住「扩展包越权」，挡不住「宿主出 bug」，也不隔开 Agent 部分；
模式 3 加上进程边界与操作系统沙箱，隔开故障、资源与文件，Agent 部分也是它自己的——**但不隔开网络，也不藏住模型凭据**。

模式 3 里**进程沙箱是唯一的边界**：它自己 Agix 的 shell 工具继承同一个沙箱，Agix 自己的命令沙箱在里面关掉（macOS 不许嵌套沙箱）；
代价是模型的命令能改写这个扩展自己的引擎设置（含权限），但出不了进程沙箱。`[ext.packages] sandbox = "off"`（只给开发用）时没有进程沙箱，Agix 自己的命令沙箱照开。
逐项的表与理由见 [概念与架构](concept_and_architecture.md) §6.6。

## 5. 目标市场

| 模式 | 给谁 | 典型场景 | 为什么是这个模式 |
|---|---|---|---|
| **模式 1** | 功能全由自己写的产品团队 | 功能固定、不开放给别人扩展的领域产品与内部工具 | 没有载体，二进制最小、没有 wasmtime；进程里只有自己审过的源码 |
| **模式 2**（缺省） | 做垂直产品的团队（ISV、企业内部平台）；个人与团队用户；设备与边缘的集成方 | 领域产品（如 IPDrun、Grabix）带产品方自己定、自己审的一批扩展包，或者自己的商店；通用的 Agent 工作台（Harnix 本身）；工控机、边缘盒子、一体机与展示终端、离线现场，单租户 | 领域能力要原生 Rust；扩展包精选、可信度高，进程内最省、协作最方便；内存与盘紧、常常只有一个进程的预算时，弱隔离的风险可以接受 |
| **模式 3**（选用） | 安全要求高的产品：面向开放商店的，以及给它写扩展包的第三方开发者 | 资源宽的桌面或服务器，扩展包来自许多发布者 | 来源参差，一个扩展崩了不能拖垮产品，文件与令牌要隔开；网络与模型凭据仍要靠发布者的信任与审核 |

云端多租户不在这个系统里：一个进程服务一个用户（[概念与架构](concept_and_architecture.md) §1.1）。

## 6. 怎么选

- **做产品的**：
  - 领域能力写成原生扩展；不让别人往里加东西，就停在模式 1。
  - 要让别人往产品里加东西：扩展包由你挑选、资源要省，用模式 2（缺省）；面向开放商店、要隔开故障与文件，用模式 3。
  - 构建时链哪个载体、profile 里选哪个；模式 3 的平台要能套上沙箱（macOS，或有 Landlock 的 Linux），套不上就拒绝拉起。
- **写扩展包的**：
  - 只写一个扩展包，不用关心宿主是哪个产品、哪种载体，只有 §10 那张表例外。
  - 要原生代码、引擎贡献（场景、提示的闸门）、实例模板、任意 HTTP 处理者，就不是扩展包该做的事：找产品方做成原生扩展，或者给 Harnix 提 issue。
- **原生代码只在产品自己的原生扩展里。** 扩展包在模式 2 和 3 里都只有 WASM 与 QuickJS。
  - 模式 3 有了进程，看起来可以放原生二进制，但不放：放了包就不能在模式 2 里跑，而且签名、审核与跨平台都要另起一套。

## 7. 原生扩展：三种模式都从这里起

接口在 [原生扩展](harnix-ext.md)、[贡献点](contribution_points.md)。要点：

- 应用仓库就是自己的 crate 加上 `harnix` 依赖，用 `App::builder()` 装配。能装配的有：
  - 原生扩展（trait `Extension`）：方法、主题、space、HTTP 路由、工具、界面的声明、数据迁移；
  - 引擎贡献：给 `main` 实例与每台进程内实例的场景层、原生工具、`ToolProvider`、工具钩子、`PromptGate`；
  - 实例模板：给一个 space 一台独立的实例；
  - 自己定义的能力与贡献点；
  - 第一方扩展：`harnix::first_party::standard()` 整套（含用量记账 `metrics`），或挑几个；开发工具另经 `.devtools(harnix::first_party::devtools())`（下面）；可选的两个另加：流程（`standard_with_flow(..)`，feature `flow`：流程、项目里的任务、项目自带的流程，[原生扩展](harnix-ext.md) §23）、
    定时（`.with(Schedules::new(), SCHEDULE_GRANTS)`，feature `schedule`：到点往会话发一轮、新建会话、起一个任务，[Harnix app](harnix-app.md) §9）；
  - 前端的 UI 包、品牌与 profile。
- **品牌用自己的名字，连项目里的目录和引擎的自称一起。** profile 写了 `[brand] product_id` 的应用，状态在 `~/.<product_id>/`，
  项目数据目录是 `<项目>/.<product_id>/`（引擎的项目层、项目自带的流程 `flows/` 都在这里），流程的制品目录是 `<项目>/<product_id>/`，引擎自称 `[brand] name`
  （模型看到的、请求的 User-Agent、worktree 的分支前缀，流程运行的提交开头 `<product_name> run`）；`harnix` 自己仍是 `.harnix` 与 Harnix。两个名字都可以在 `[brand]` 里另写
  （`project_dir`、`product_name`），不合引擎的规则就启动不了，报错说该写哪个键（[原生扩展](harnix-ext.md) §18）。`product_name` 就是引擎的 `product`；
  引擎自己的名字（插件脚本里的全局名、`AgixError`）保持引擎的缺省 `agix`，不随品牌变，写给 Agix 的插件原样能用。扩展从
  `cx.product()` 读这两个名字，不写死 `.harnix`。模式 3 的扩展进程自带的引擎这一版仍用 `.harnix` 与 Harnix。
- **信任按出身，特权按授予。** 编进二进制的扩展都是可信的源码，但它能做的特权只是 `main.rs` 里写下的那几项能力；少授、多授、授了没定义的都拒绝启动。
  第一方扩展也一样，没有「内建」这种特权。
- 要装扩展包时开 feature `wasm`（模式 2）或 `proc`（模式 3），链上 `packages` 并授予它 `extensions.manage`（`harnix::first_party::standard_with(packages())` 连同它的授予）；profile 的 `[ext.packages]` 照 [扩展包](harnix-ext-package.md) 配。
- 产品可以给自己的商店换公钥与地址（`[ext.packages] store`、受信发布者），也可以不开商店，只用 `installFile` 装本地文件（签了名的照样验签，未签名的只在开发模式）。
- **看 profile 解析成了什么：`<app> dev profile [--profile p]`。** 离线，不起进程、不碰状态目录：读 profile 文件、叠上命令行的旗标
  （`--port`、`--scene`、`--model`、`--launch-link`、`--ui-dir` 写在 `dev` 前面，和起服务时一样），按节打印：`from`（`file` 文件写了这一节、
  `product default` 没点名 profile 时产品给的 `[engine]`、`default` 什么都没写）、`flags`（盖在这一节上的旗标）、`value`（解析后的值）。
  键名像密钥的字符串值（`key`、`token`、`secret`、`password`）打印成 `<redacted>`，`*_env`、`*_file` 这类只说密钥在哪的照常打印。
  引擎设置（settings 各层）的「为什么」不在这里，在设置页的 `config.explain`。
- **开发工具：开发用的 profile 写 `[dev] devtools = true`。** 产品把 `devtools` 扩展链进来（feature `devtools`，
  `App::builder()….devtools(harnix::first_party::devtools())`，`harnix` 自己就这样），它只在 profile 写了这一行时才登记：
  不写（发布用的 profile 都不写）就完全没有它，没有方法、没有 space、路由表里没有它的行，界面包 `@harnix/devtools` 也就不激活。
  `harnix --dev` 等价于 profile 里 `[dev] devtools = true` 加 `[ext.packages] dev = true`（开发工具登记、扩展包的开发者模式开），启动时打印一行提示；profile 里 `[ext.packages]` 的其它键不动。后一半是产品二进制用 `AppBuilder::dev_flag("packages", "dev")` 交给装配层的，装配层本身不认识任何扩展；自己的产品可以同样给自己的扩展挂一个。`dev profile` 打印 `[dev]` 这一节，`--dev` 加上的行在 `ext` 节里。它授予 `engine.inspect`、`engine.functions`、`sessions.observe`、`recordings.rerun`，space `devtools` 跨 space
  （`cross_space`），在左栏底部，左栏下面是四个面与所有 space 的会话：
  - **原始帧**：选中会话的帧，和中枢发给客户端的一模一样（`devtools.frames`：第一次读时开一个 tap，留最近 2000 帧，带游标 `after`
    接着读，按 `turn_id` 筛；同时至多看 8 个会话，`devtools.unwatch` 放开）；
  - **Agix 插件**：引擎里插件的 `[[function]]`（`devtools.functions`），用写下的输入调一次（`devtools.call`，以扩展的名义经
    `engine.plugin.call`，记进时间线；不带会话也不给目录时在扩展自己的数据目录里跑；不另加权限规则），旁边是引擎对选中会话的说法
    （`devtools.session`：脚本、插件健康、已花费，以及它的任务）；
  - **重跑调用**：选中会话录下的一次调用（经 observability 读：`observability.trace` 列出，`observability.trace.call` 取全文），
    换掉或去掉系统块、删掉消息，可以另选 provider 与模型，再发给真实的 provider（`devtools.rerun {instance?, session_id, index,
    generation?, edits?, provider?, model?}`，以扩展的名义经引擎的 `engine.session.rerunCall`，要 `recordings.rerun`，记进时间线），
    新回答与录下的并排看：文字、工具调用（逐个位置）、结束原因、用量。不写录像、不改会话、不计入会话的花费，但要花 provider 的钱；
    录像重写过（`generation` 对不上）就被拒，重新读一遍再发。轨迹检查器里的「改了重发」把那次调用直接带到这里；
    回放照旧是整个进程的决定，这条路不放开它；
  - **轮次记录**：每一轮结束、每件任务完成时中枢做的记录（`devtools.turns`，留最近 500 条，带游标；主题 `devtools.turns` 每来一条推最新的 50 条）。

  都只在内存里，进程停了就没了。帧里有会话说了什么，重跑把整段系统提示词发出去，所以它只给开发的人用，不进发布的 profile；
  `recordings.rerun` 也只有它有。

## 8. 扩展包：两种载体共用的写法

在 [扩展包](harnix-ext-package.md)：包与清单的每一节（含 `[[tool]]`）、WIT 与宿主函数、Agent 部分、界面（面、桥、`@harnix/ext-sdk`、`@harnix/ext-kit`、行内点）、
信任等级、签名、商店与同意、`harnix-pack` 工具、测试，以及它们的接口清单。两种载体下这些完全一样；作者能观察到的不同只在 §10。
开发循环是 `harnix-pack dev <包目录> --url <地址>`：改了就编、打包，以 `packages.installFile {replace: true}` 换到在跑的、开着 `[ext.packages] dev = true` 的 Harnix 上（[扩展包](harnix-ext-package.md) §0、§10）。

## 9. 两种载体的运行时

### 9.1 模式 2：同进程

这一节是 §0 表里 B 与 A 两行的细节。

- **虚拟机**：每个扩展包一台 WASM 虚拟机，只在主进程里，共用一个引擎。
- **扩展包的 Agent**：Agix 插件装进 `install_into` 列出的产品实例。子 Agent 与产品的其它会话共用那个实例的 Agix，只靠上下文隔离；
  它的会话受产品的引擎策略约束。
- **工具**：载体的一个 `ToolProvider` 经每台进程内实例进每个会话；spawn 出来的 daemon 不起虚拟机，主进程在它的 socket 上提供这些工具、在主进程执行。这样扩展包的状态只有一份。
- **闲置休眠**：`[backend] resident = "on-demand"` 的扩展包同时满足下面几条，就卸下后端，下一次调用时冷启动（`init` 重跑，状态从 kv 回来）：
  - 没有订阅；
  - 没有定时器；
  - 没有排队的投递（主题值、定时器的触发）；
  - 没有在途的调用：方法调用、工具调用、事件钩子都算；
  - 闲置满 `idle_secs`（缺省 600 秒，60–86400）。

  工具调用跑在自己的调用 Store 里，不唤醒后端，除非它 `host.call` 后端。

### 9.2 模式 3：结构

这一节是 §0 表里 B 与 A 两行的细节：B 在 `ext-proc`，包的 A 在它自己的 Agix 里。

```
前端（外壳 + 扩展包的 iframe） ──Harnix 协议──▶ 产品进程（路由、中枢、准入、监护、同意）
                                                  │  每个扩展包一对继承的 socketpair：
                                                  │  fd 3 扩展线（harnix-ext-wire@1） · fd 4 引擎线（Agix daemon 协议）
                                                  ▼
                                   <产品> ext-proc（每个扩展包一个，在沙箱里）
                                   ├─ 宿主核心（与模式 2 同一份）
                                   ├─ harnix-pkg-vm（同一份）
                                   └─ 它自己的 Agix：装它的 Agix 插件和工具；产品收养成实例 proc.<id>
```

### 9.3 产品的职责：路由与旁路管理

- **路由**：
  - 前端对 `<id>.*` 的调用与订阅是路由表里的行，处理者经扩展线转给扩展进程。
  - 扩展进程调 `harnix.*` 时反向走，主体是 `ext:<id>`，判定与审计都在产品里做；它发来的调用 id、父调用、调用链、截止时间都只是提示，由产品重签、重算。
  - **它 space 里的会话**落在它自己的引擎 `proc.<id>` 上，但仍由产品的中枢持有：先订阅、给 `seq`、管队列；前端只和产品说话。
    中枢按「扩展的信任」防着这台引擎：不转发它的引擎事件（它的轮开始、结束由中枢照自己读到的另发 `harnix.host_event`，标 `trust: "extension"`）、
    限它的帧（令牌桶：每秒 200 帧、突发 2000 帧；结束一轮的帧不丢）、截断它报的标题与状态，到它的 `engine.config.*`、`engine.plugin.*` 谁都不能调。
  - **谁够得着它的引擎**：点名 `proc.<id>` 的调用（建会话、挪会话、`engine.*` 直通）只对这个扩展自己（含它的 iframe）、它的 space、跨 space 的调用（`cross_space()` 的 space）开放，
    别的一律 `SPACE_MISMATCH`，在唤醒它之前就判。它的引擎自己建的会话（子 Agent 的）随父会话的 space，没有父会话就是它的 space。
- **旁路管理**（不在数据路径上）：
  - 安装、验签、披露与同意：与模式 2 同一份代码（`packages`）。
  - 登记：产品照同意记录自己拼描述、自己登记；进程报上来的只做「⊆」与摘要比对，不同就杀掉。
  - 拉起与监护：建 socketpair、绑主体、套沙箱、fork + exec 本二进制；就绪、健康检查、退避重起、置于一旁、闲置回收与唤醒。
  - provider：把 `main` 的 provider 写进它引擎根的设置，变了推过去；这是它的引擎拿模型的唯一来源（进程的环境是清空的）。
    进程沙箱开着时，同一份设置里关掉 Agix 自己的命令沙箱（§4）。
  - 秘密：只把同意过的 `env` 名字的值交给它。
  - 出口：`net` 在产品侧判，HTTP 请求经扩展线由产品代发。
  - 设置 → 诊断里的「扩展包运行状况」：状态、调用、被拒的、进程 stderr 的最后几行。
- 产品不跑扩展包的代码，也不跑它的 Agent。

### 9.4 扩展进程、扩展线与失败

- **`ext-proc` 是产品二进制的子命令**：
  - 没有第二个程序。门面在 feature `proc` 下替产品登记这个子命令，产品的 `main.rs` 一行不改；`[ext.packages] proc_program` 可以指向另外构建的、更瘦的二进制。
  - 子命令在读 profile、拿状态锁、装配任何扩展之前就分派：它不读 profile、不碰状态目录。
  - 启动时拿到：继承的 fd、包目录、运行目录；环境清空，`HOME`、`TMPDIR`、工作目录都在运行目录下。
  - 第一帧报它的版本、它链的 Agix 版本、虚拟机引擎的指纹，三样与产品逐字相等才放行。
- **扩展线**：继承的流上的 NDJSON JSON-RPC 2.0，双向；进程发的方法是 `proc.*`，产品发的是 `ctl.*`。**没有监听套接字**：别的进程没有东西可以连，
  身份就是拉起时拿到 fd 3 的那个子进程。**只做同机**：端口上的路径照路径传（解包后的包、运行目录都由进程自己读），所以两边必须在同一台机器上。
- **调用链随调用过线**：宿主核心发出的调用把它正在服务的那次入站调用当父调用；后端经产品回调自己时，产品算出的链里已经有这个扩展，
  进程里的宿主核心当场拒绝（`EXTENSION_UNAVAILABLE{reentrant}`），而不是等到超时把后端换掉。取消是调用的一部分（`$/cancel`），截止时间在接收方也执行。
- **扩展进程崩了**：
  - 它的方法答 `EXTENSION_UNAVAILABLE{starting}`（退避中）或 `{faulted}`（置于一旁）；`proc.<id>` 答 `INSTANCE_UNAVAILABLE`。
  - 产品不撤它的行，前端的订阅不随进程重启抖动；它的会话靠 Agix 的持久化回来，重新接上后 resync。
  - 起来之后 60 秒内崩溃 3 次就置于一旁；停用再启用会重来。进程自己查出的致命错（继承的 fd 不对、虚拟机引擎建不起来、`.cwasm` 哈希不符）以退出码 78 退出，不重试；
    沙箱套不上是产品在拉起之前查出来的，根本不拉起。
  - 它的引擎刷屏（连续 3 秒超出帧的上限）：产品杀掉这个扩展进程，不论它跑了多久都算一次崩溃；`proc.<id>` 留着、列成降级，下一次运行重新接上。
- **产品重启了**：扩展进程随 stdin 断而退出；产品起来后照安装记录重新拉起、重新登记。

### 9.5 这一版没有的

- **按扩展包选载体**：一个产品的扩展包都跟产品选的那一个载体。
- **跨机的扩展进程、进程池与预热**：线是流上的 NDJSON，换成别的流不改协议，但这一版只做本机、按需拉起。
- **扩展进程的断网与模型中继**：网络开着、模型凭据在它的引擎里（§4）。出口已经只在产品侧判，provider 只是交给进程的一个字段，所以补上这两样不改线、不改包。

## 10. 作者在两种载体之间能观察到的不同

**包对载体中立——除了下面这几条。** [扩展包](harnix-ext-package.md) 列同一张表：

| | 模式 2（同进程，缺省） | 模式 3（进程） |
|---|---|---|
| `agent/` 装在哪 | `install_into` 列出的产品实例 | 它自己进程里的 Agix |
| 它 space 里的会话跑在哪 | 产品的实例（清单的 `instance`，缺省 `main`） | 它自己的引擎 `proc.<id>` |
| 产品的引擎策略（`PromptGate`、工具钩子、原生工具、场景层） | **生效** | **不生效**（有意：它的 Agent 是它自己的） |
| `install_into` 的产品实例 | 装 agent 包，会话直接用它的工具；工具到所有进程内实例 | 工具同样到所有进程内实例（过线）；`install_into` 只在安装时校验 |
| `fs:project` | 有 | **没有**：项目在沙箱外；工具调用里没有 `/project`，披露写明。依赖它的工具（如 showcase 的 `read_project`）在模式 3 读不到项目 |
| 它自己会话的项目目录 | 产品的项目 | 只能在它的 `run/work/` 下 |
| 它的会话内容在外壳里 | 受信内容 | 不受信内容：HTML 只当文本显示、链接变成文字、图片只许 `data:` |
| `agent/` 的 `[[x-harnix-ui]]`、`[x-harnix-flows]` | 生效 | **不生效**：前者是进页面的模块，后者的流程目录在产品侧 |
| `[[script]]` 的作用面 | 实例的全部会话 | 只有它自己的会话 |
| `events` 在进程没起着时 | 每次都判（钩子在临时 Store 里跑） | 闲置收回的进程先唤醒、退避中重起的先等，30 s 内起不来这次调用就拒；包停了就不判 |
| 工具调用的截止时间 | 组件的 `timeout_ms` | 同（两个载体共用一份实现） |
| 崩溃、资源、文件 | 波及整个产品；虚拟机记账 | 只影响它；进程记账；沙箱（§4） |
| 延迟 | 进程内 | 每次多一跳 |

其余方面完全相同：清单、WIT、宿主函数、界面、桥、签名、商店、同意。作者只要守一条规矩：**不依赖两种载体之间的差异**。比如，不要假设自己的会话和产品的其它会话在同一个 Agix 里，
也不要假设产品的提示闸门或工具钩子会替你挡住什么。

**各载体能做什么**（扩展包是原生的子集，理由见 [概念与架构](concept_and_architecture.md) §4.5）：

| | 原生 | WASM 同进程 | WASM 进程 |
|---|---|---|---|
| 方法、主题、space、工具规格、iframe 面、行内点 | ✔ | ✔（清单） | ✔（清单） |
| 编译进外壳的 UI 包 | ✔ | ✗ | ✗ |
| 进页面的 ES 模块 | ✔ | 只 `trusted`（`ui.page`） | 只 `trusted` |
| 工具的实现 | `Tool`、`ToolProvider` | 组件的 `tools`，经载体的 `ToolProvider` | 同，在它自己的引擎里本地调；给产品实例的过线 |
| 工具钩子 | ✔ | ✔（`events`：观察与否决） | ✔（在它自己的引擎里；产品实例上的过线） |
| 场景层、`PromptGate` | ✔ | ✗ | ✗（它自己的引擎用它自己的场景） |
| 实例模板 | ✔ | ✗ | ✗（它的引擎是收养的，不是模板） |
| 任意 HTTP 处理者 | ✔ | ✗（`static_dir`） | ✗ |
| 定义贡献点、定义能力、`cross_space()` | ✔ | ✗ | ✗ |
| 能力 | 内核目录与扩展声明的 native 项，装配时授予 | package 项，经同意 | 同，产品侧复核 |
| 范围 | 照 `Access` | 只限自己的 space 与会话 | 同 |

## 11. 共享代码与分层

| 层 | crate | 管什么 | 模式 1 | 模式 2 | 模式 3 |
|---|---|---|---|---|---|
| 骨架 | `harnix-contract`、`harnix-kernel`、`harnix-authz`、`harnix-router`、`harnix-transport`、`harnix-hub`、`harnix-instance`、`harnix-engine-api`、`harnix-engine-link`、`harnix-engine`、`harnix-supervise`、`harnix-host`、`harnix-assembly` | 协议、内部接口、准入、路由表、传输、中枢、实例登记表、引擎词汇（扩展的一半 S1、骨架的一半 S3）、Agix 接缝、子进程看护、扩展宿主、装配 | ✔ | ✔ | ✔（产品侧） |
| 扩展接口 | `harnix-ext`；门面 `harnix` | 扩展接口（S1）；`harnix::ext`、`harnix::engine`、`App`、`first_party`、`carriers` | ✔ | ✔ | ✔ |
| 第一方扩展 | `harnix-ext-{harnix-app,settings,plugins,observability,devices,metrics,flow,schedule,devtools}` | 各一个原生扩展，只依赖 `harnix-ext`（`settings` 过渡期另依赖 `harnix-host-api`，见 harnix-ext.md §17.8；`flow` 另依赖流程库） | ✔ | ✔ | ✔ |
| 流程库 | `harnix-flow` | 流程的定义、运行记录、内核、派工器、存储与流程包；会话只经 trait `SessionHost`。不依赖任何 Harnix crate，也不依赖 Agix，整个目录可以拷走（`crates/flow/tests/deps.rs`、`scripts/check-flow-copy.sh` 守着） | ✔ | ✔ | ✔ |
| 宿主组件接口 | `harnix-host-api` | 运行期登记、拉起扩展进程、收养（S3，凭 `extensions.manage`） | | ✔ | ✔ |
| 扩展包的管理 | `harnix-ext-packages` | 安装记录与同意、商店、升级与回滚、按名字选载体、把包登记成扩展 | | ✔ | ✔ |
| 载体 | `harnix-carrier-inproc` · `harnix-carrier-proc` | 模式 2 的载体 · 模式 3 载体的产品侧（拉起、复核、扩展线的产品一端、`proc.<id>` 的收养） | | ✔ · | · ✔ |
| 载体共用 | `harnix-carrier-shared` | 两个载体共用的部分：运行中包的名册、界面条目、包的工具在会话里的样子、`/ext/<id>/` 的 `ui` 路由 | | ✔ | ✔ |
| 分发与信任 | `harnix-pkg` | 清单 `harnix-ext.toml`、包 `.hxext`、签名、商店与下载、披露、出口策略；打包工具 `harnix-pack` | | ✔ | ✔ |
| 端口与线 | `harnix-pkg-port` | 宿主核心要外面做的（`Kernel`：产品的；`Agent`：引擎的）与外面要它做的（`Control`），每个调用带 `CallMeta`；feature `socket` 是流上的扩展线 | | ✔ | ✔ |
| 宿主核心 | `harnix-pkg-host` | 生命周期、注册表、健康、分派、进度、休眠 | | ✔ | ✔（扩展进程侧） |
| 虚拟机 | `harnix-pkg-vm` | wasmtime 的引擎、Store、健康、记账、休眠；feature `compile` 带 Cranelift | | ✔ | ✔（扩展进程侧） |
| 扩展进程的入口 | `harnix-pkg-proc`（库） | `ext-proc` 子命令跑的那一份：宿主核心 + 虚拟机 + 线的客户端 + 它自己的 Agix；沙箱由产品在 exec 时套好 | | | ✔ |
| 前端 | 外壳核心、第一方 UI 包、桥、`@harnix/ext-sdk`、`@harnix/ext-kit`、行内点 | | ✔ | ✔ | ✔（完全一样） |

feature 的链：库 `harnix` 的缺省不带载体，应用自己选；`harnix-cli` 缺省开 `wasm`、`proc`、`flow`、`schedule`、`devtools`、`otel`（两个载体都链，不写 `carrier` 取 `wasm`）。`flow` 链进 `harnix-ext-flow` 与它的库 `harnix-flow`，`schedule` 链进 `harnix-ext-schedule`，`devtools` 链进 `harnix-ext-devtools`（只在 `[dev] devtools = true` 时登记）；`otel` 给引擎带上 OTLP 导出：库 `harnix` 缺省不开，官方二进制 `harnix-cli` 缺省开（设了 `telemetry.otlp_endpoint` 才发）。`wasm` 链进 `harnix-ext-packages` 与 `harnix-carrier-inproc`；
`proc` 链进 `harnix-ext-packages`、`harnix-carrier-proc` 与 `harnix-pkg-proc`，并登记子命令 `ext-proc`。两个都不开的构建里这些 crate 一个都不链，二进制里没有 wasmtime。

- **编译器**：产品构建不带 Cranelift。`harnix-pkg` 的 `compile` 拉上 `harnix-pkg-vm/compile`，只给打包工具 `harnix-pack` 和测试用。
- **HTTP 出口**：扩展包的 HTTP 请求在产品侧按 `net` 判，由产品发出；模式 3 经扩展线（`proc.fetch`）交给产品。

这些边界由 `crates/harnix/tests/layering.rs` 守着：

- 分发与信任、端口、宿主核心这三层，不依赖骨架的内部（kernel、router、hub、instance、authz、transport、host、assembly）、扩展接口、HTTP 框架、wasmtime 和 Agix 的任何 crate；
  `harnix-pkg` 对 `harnix-pkg-vm` 的依赖必须是可选的，`harnix-pkg-port` 的外部依赖不超出 async-trait、serde、serde_json（tokio 只在 `socket` 下）。
- 只有 `harnix-pkg-vm` 链 wasmtime；它自己不依赖任何 Harnix crate，也不依赖 Agix。`harnix-pkg-vm` 只被宿主核心、扩展进程的入口与 `harnix-pkg`（可选）依赖；
  宿主核心只被模式 2 的载体与扩展进程的入口依赖。
- `harnix-ext-packages` 不依赖任何载体与虚拟机；模式 3 载体的产品侧不链虚拟机与宿主核心，也不链扩展进程的入口；扩展进程的入口不链骨架的内部与扩展接口。
- `harnix-carrier-shared` 只被两个载体依赖，自己不依赖任一载体、扩展进程的入口、虚拟机、宿主核心与 `harnix-engine`；两个载体彼此不依赖。
- 只有 `harnix-engine` 依赖 Agix；第一方扩展只依赖 `harnix-ext`，宿主组件另可依赖 `harnix-host-api`；`harnix-host-api` 只被装配与宿主组件依赖。
- 骨架、扩展接口、宿主组件的代码里没有按 feature 选载体的分支；只有门面与 `harnix-cli` 可以有。
- 端口要过一遍线（`UnixStream::pair` 上跑同一份代码：每个方法往返、取消、截止时间、伪造的元数据被纠正、背压、超长帧断开），证明两种载体是同一套语义。
