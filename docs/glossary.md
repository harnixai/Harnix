# Harnix 术语

一个词只有一个意思。文档、代码、讨论都照这张表用词；要用表里没有的词，先加进来。
标「代码」的一栏是它在代码、协议、配置里的写法。

有争议、容易混的词放在每节末尾的「别混」里。

---

## 1. 整体

| 术语 | 代码 | 意思 |
|---|---|---|
| **Agix** | `agix/` | Agent 引擎。会话怎么跑、工具怎么派发、上下文怎么压缩，都是它的事。Harnix 带着它；应用只经 `harnix::engine`（Harnix 自己的引擎词汇）用到它，问题与需求提给 Harnix |
| **Harnix** | `harnix` | Agix 应用的公共底座：**框架 + 第一方扩展**。Harnix 自己发布的二进制 `harnix` 是框架加上全部第一方扩展、`packages` 与两个载体，缺省跑模式 2 |
| **框架** | `harnix` crate、`@harnix/core`、`@harnix/react`、`@harnix/shell` | 骨架、实例层、扩展接口与扩展宿主、载体、外壳核心。应用在它上面做 |
| **骨架** | — | 传输、路由与准入、中枢、装配四件事。写死，不可插拔 |
| **应用** | `App::builder()` | 在 Harnix 上做出来的产品，例如 Helm、IPDrun。一个应用 = 一个二进制 + 一份界面产物 |
| **Harnix app** | 扩展 `harnix-app`、UI 包 `@harnix/harnix-app` | Harnix 自带的一个第一方扩展：首页、会话 space、项目 space，新建会话、按时间看、按项目管理。不叫「最小应用」。见 [Harnix app](harnix-app.md) |
| **首页** | space `home`，点 `harnix-app.home.panels` | Harnix app 的落地处（`landing`）：新开的页面先到这里。一页区块——没做完时的首次运行、全局统计、待我处理、最近的会话与任务、全部定时、30 天的用量——各由拥有那份数据的包注册。不持有对话（`no_sessions()`）。见 [Harnix app](harnix-app.md) §10 |
| **诊断** | 设置 → 诊断，`settings.section` 的 `within: "diagnostics"` | 设置里外壳内建的一节：引擎、界面模块、扩展、被拒的贡献、自检，之后是别的包放进来的区块（扩展包运行状况、扩展日志）。见 [Harnix app](harnix-app.md) §12 |
| **诊断包** | `harnix.diagnostics.bundle` | 设置 → 诊断里生成的一份 JSON：版本、doctor、扩展、扩展日志、审计、解析后的 profile；密钥只留引用，本机路径只留哈希。报问题时附上它。见 [Harnix app](harnix-app.md) §12.3 |
| **用量记账** | 扩展 `metrics`（`harnix-ext-metrics`），`metrics.usage` | 本机的用量账本：中枢的轮次记录拆成行、一天一个文件，存在 `metrics` 自己的数据目录（不进项目），不含说了什么；缺省开、留 90 天，设置里能关、能清。首页与流程的用量有它时读它。见 [Harnix app](harnix-app.md) §7.4 |
| **开发工具** | 扩展 `devtools`、UI 包 `@harnix/devtools`，`[dev] devtools = true` | 开发用的 profile 里才登记的一个跨 space 的 space：任一会话的原始帧、Agix 插件的函数与一次调用、轮次记录。发布的 profile 里完全没有它。见 [应用开发](app-development.md) |
| **定时** | 扩展 `schedule`（`harnix-ext-schedule`），`Schedule`、`Receipt` | 到点由 Harnix 投递的一件事：往已有会话发一轮、在项目里新建会话发一轮、或起一个项目任务；时间按它的 IANA 时区算。每个到点留一条**投递回执**（已投递、跳过、失败），只说明交出去了。Harnix 没在跑时不投递，起来后按「错过」策略补最近一次或跳过。模型用引擎的 `CronCreate` 建的是「**模型建的定时**」：存在引擎里、按会话、按 UTC，这里只能看和删。不叫「定时任务」：「任务」另有所指。见 [Harnix app](harnix-app.md) §9 |
| **二开** | — | 在 Harnix 上做应用，不 fork Harnix |
| **profile** | `profiles/*.toml` | 一份声明式配置：引擎、实例、拓扑、品牌、各扩展的配置节。每一节有一个所有者，没有所有者的节、不认识的键都拒绝启动 |
| **状态目录** / **账本** | `~/.<product_id>/` | 程序自己的持久状态：令牌、设备、会话与 space 的绑定、实例账本、各扩展的数据与扩展包。不是会话内容。缺省 `~/.harnix/`，`HARNIX_STATE_DIR` 能挪 |
| **产品 id** | `[brand] product_id` | 决定状态目录 `~/.<product_id>`；同一台机器上的两个产品不共用令牌和账本 |
| **品牌** | `[brand]` | 产品名、图标、产品 id；配色和文案由扩展的令牌覆盖与语言包给 |

**名字里的 `app` 与 `ext`**：代码与路径里的 `app` 只剩两个意思，`ext` 只指「扩展」这个概念。

| 名字 | 指什么 |
|---|---|
| 应用（产品）、`App`、`AppBuilder` | 在 Harnix 上做出来的产品与把它装起来的入口（`harnix-assembly`，经门面 `harnix` 用） |
| `harnix-app`（扩展，`crates/ext/harnix-app`）、`harnix-app.*`、`@harnix/harnix-app` | Harnix app：它的后端扩展、方法、UI 包 |
| 二进制 `harnix`（crate `harnix-cli`） | Harnix 自己发布的产品 |
| `harnix-ext`、`harnix-ext-<id>`、`harnix-host-api` | 扩展接口、第一方扩展、宿主组件接口这几个 crate |
| `harnix-ext.toml`、`.hxext` | 扩展包的清单与包 |
| `/ext/<id>/…` | 一个扩展的 HTTP 路由、静态文件 |
| `ext__<id>__<工具>` | 扩展包的工具在会话里的名字（id 里的 `.` 换成 `_`） |
| `ext-proc` | 产品二进制拉起扩展进程用的子命令 |
| `harnix-pack` | 扩展包作者与商店用的打包工具 |

## 2. 运行时四层

| 术语 | 代码 | 意思 |
|---|---|---|
| **实例** | `instance` | 一台 Agix 引擎（一个会话池）。**隔离单位**：数据根、设置、provider、MCP、Agix 插件、场景都是它自己的 |
| **`main` 实例** | `main` | profile 的 `[engine]` 建的缺省实例，内核拥有，谁都不能停 |
| **引擎根** / **数据根** | `data_root`；`main` 的是 `<状态目录>/engine`（`--engine-dir`） | 一台实例的引擎读写的目录：设置分层、transcript、记忆、技能、录像。`main` 的在 Harnix 自己的状态目录里，别的引擎客户端的目录（`~/.agix`）不读 |
| **项目数据目录** | `.harnix`；带品牌的应用 `.<product_id>`（`ExtensionContext::product().project_dir()`） | 项目里属于工具的那一个目录：引擎的项目层（设置、agents、hooks、规则、记忆、它的 worktree）与 Harnix 写的（流程的 `runs/`、项目的 `flows/`）同在一处。引擎启动时带这个 `project_dir` 和产品名；`.agix` 不读。引擎自己的本机数据在它下面的 `state/`（记忆、scratchpad、遥测、超长工具结果），不进仓库 |
| **产品名** | `ProductNames::product_name()`，`[brand] product_name`；引擎的 `EmbedConfig.product` | 引擎自称的名字：模型的提示词、请求的 User-Agent、worktree 的分支前缀。`harnix` 是 `Harnix`，带品牌的应用缺省是 `[brand] name`。与界面上的品牌名不同，只能是 ASCII 字母开头的字母、数字、`-`、`_`，小写后不能是引擎在项目 `state/` 里用的名字（`memory`、`history`…） |
| **引擎名** | 引擎的 `EmbedConfig.engine`，Harnix 不设 | 引擎在脚本与文件名里的名字：插件脚本里基础库的全局名、错误名 `AgixError`、`~/.agix`。Harnix 与带品牌的应用都用引擎的缺省 `agix`，写给 Agix 的插件原样能用；不是产品名，profile 里没有它的键 |
| **实例载体** | `InstanceCarrier` | 一台实例怎么跑：**进程内**（经 `agix::embed` 起在本进程里，经内存双工连）、**spawn**（Harnix 起子进程并看护）、**attach**（连一台只给这个 Harnix 用的 daemon）、**收养**（扩展进程里的引擎） |
| **实例登记表** | `harnix-instance` | 建、确保、停、重启实例，模板、账本、拥有者都在这里；中枢只经 `InstanceBook` 问它 |
| **模板** | `InstanceTemplate` | 建实例的规格：实例载体、场景、数据根规则、允许填的参数、能不能由界面用。扩展与界面都只能按模板建实例 |
| **拥有者**（实例的） | `owner` | 实例归谁：`kernel`、某个扩展、某个 space（界面建的）。跨拥有者停、重启要能力 `instances.admin` |
| **实例的信任** | `InstanceTrust` | `Product`（产品自己拉起或连上的）或 `Extension`（扩展进程里的引擎，第三方代码控制）。中枢对后者设限、外壳把它的会话当不受信内容画 |
| **收养的实例** | `proc.<扩展 id>` | 模式 3 里扩展进程自己的引擎，由产品收养进实例登记表。不是模板建的，一个扩展至多一台 |
| **会话** | `session`，全名 `(instance, session)` | 实例里的一条轮次循环，同一时刻至多一轮。创建时定了场景，场景决定工具集 |
| **后台任务** | `task`，全名 `(instance, session, task)` | 属于某个会话、在会话之外继续跑的工作：子 Agent、团队成员、后台 Shell、模型建的定时与唤醒、监视器、dream。是 Agix 的东西，Harnix 只看、只转发停止。界面与文档里说「后台任务」，单说「任务」指项目任务（§7） |
| **轮** | turn | 一次「用户消息 → 模型若干步 → 结束」 |
| **步** | step | 一轮里的一次模型调用及其工具执行 |
| **场景** | scene | Agix 的概念：一套系统提示词与工具集。会话创建时选定 |
| **场景层** | `SceneLayer` | 原生扩展包装一个场景的写法：只说要改的几样（追加的系统块、工具、交互方式、是否要项目、命名），其余照底版；由中枢在建会话时展开 |
| **追加块** | `AppendBlock`，`prompt.append` 的 `[{name, text}]` | 中枢发给引擎、追加在提示词后的块，一个来源一块，块名就是来源：`harnix:<扩展 id>`（扩展的场景层，宿主记的）、`session`（调用方自己的文本），同名的加 `.2` 起的序号。引擎列成 `host.<名>`、各自计 token，上下文页签照名字标来源 |
| **关联键** | `(instance, session_id, turn_id)`，`TurnRef`、`CallMeta::turn` | 一轮在哪都叫的同一个名字：`turn_id` 是 Harnix 开这一轮时起的，引擎的录像与遥测用同一个；调用、审计、扩展日志都带它。见 [concept](concept_and_architecture.md) §5.5 |
| **轮次记录** | `SessionRecord`（`TurnRecord`、`TaskRecord`），`ExtensionContext::turns()`，能力 `sessions.observe` | 中枢给每一轮收尾、每件任务完成做的无内容的记录：步骤、工具（含宿主工具的 `structured` 输出，超过 64 KiB 只记大小）、子 Agent 的步与工具（`delegate_steps`/`delegate_tools`，带 `agent_session_id`）、链路自己做的裁决（`decisions`：权限代答、工具钩子、门、`not_here`）、压缩、换 provider、引擎的合计与 `usage_breakdown`、为谁、在哪；没听全的标 `partial`。只喂给被授予 `sessions.observe` 的原生扩展 |

**别混**：

- 「实例」**只**指 Agix 实例。space 左栏里用户新建的东西叫**条目**；虚拟机里的是 **Store**（§4）；流程的一次执行叫**运行**（§7）。都不叫实例。
- 「载体」要说清是哪一种：**实例载体**是一台引擎怎么跑，**扩展载体**是一个扩展怎么跑（§4）。
- 「子 Agent」是一种**后台任务**，不是实例，也不是顶层会话。
- 「任务」「后台任务」「工作项」是三回事：项目里按流程跑的叫**任务**（项目任务，§7），引擎的是**后台任务**，流程一站里的执行单位是**工作项**（§7）。代码里三者都叫 task。
- 「Agent」单独出现时指「扩展的 Agent 部分」（§4）或泛指模型侧行为，不指实例。

## 3. 中枢与通道

| 术语 | 代码 | 意思 |
|---|---|---|
| **中枢** | `harnix-hub` | 会话的持有者：订阅、缓冲、turn、队列、会话与 space 的绑定。不变量：**中枢永远比任何客户端先订阅** |
| **观看者** | watcher | 正在看某个会话的一方：客户端，或服务端的 tap |
| **客户端** | client | 连上 Harnix 的浏览器、Tauri 窗口、测试客户端 |
| **服务端调用方** | — | 内核或扩展，不经客户端驱动会话。与客户端同语义 |
| **无头会话** | headless session | 由服务端调用方创建、驱动的会话。界面随时可以 attach 旁观 |
| **tap** | `cx.sessions().tap(..)` | 服务端的观看者。有界、按 `seq`；落后了收到 `Lagged` 再追赶 |
| **OnBusy** | `Queue / Reject / Interrupt / Steer` | 会话正忙时一条新消息怎么处理 |
| **steer** | — | 在运行中的一轮的步骤边界把消息送进去，不中断 |
| **seq** | `seq` | 中枢按会话分配的帧序号，追赶靠它 |
| **追赶** | catch_up | 观看者从中枢的缓冲里补齐它没收到的帧 |
| **resync** | `harnix.session_resync` | 中枢重建一个会话的缓冲后，通知客户端照刷新那条路重新 attach |
| **回退** | rewind、`harnix.session.rewind` | 把会话的文件、对话或两者退回到之前的一点（两轮之间，或只回文件时一次工具调用之前），引擎按它的 checkpoint 做；先 `dry_run`，人确认后才做。撤掉的轮在日志里作废、不删。界面上是消息菜单的「回到这里」 |
| **结算** | settle，`harnix.turn_settled` | 中枢认定一轮结束，清掉这一轮的状态 |
| **引擎链接** | `EngineLink`、`EngineOps`、`EngineEvent` | 中枢与一台实例之间有类型的接口：一样操作一个方法，事件带中枢要用的类型。每种实例载体都实现它；只交给中枢，扩展拿不到 |
| **降级** | `Degraded` | 实例的链接断了或在刷屏：那边的轮照跑，Harnix 在重连或在丢帧。收养的实例在它的扩展进程没了时也是降级，等下一次运行 |
| **通道语义** | — | 五种：unary、宿主事件流、会话事件流、带外应答、大负载旁路。写死 |
| **拓扑** | topology | 用几条连接承载通道语义：单双向流、分离流、纯请求。可选 |
| **主题** | topic | 宿主事件流上的一个主题，推**整值快照**，可带订阅参数。内核的在 `harnix.*` 下，扩展的在 `<扩展 id>.*` 下 |
| **整值快照** | — | 推完整状态，客户端不做增量合并 |

## 4. 扩展

| 术语 | 代码 | 意思 |
|---|---|---|
| **扩展** | `Extension`、`ExtensionDescriptor` | 往一个 Harnix 产品里登记方法、主题、space、界面、工具的东西。**一个身份**（授予、审计都记在它名下），**至多三个部分**（Agent、后端、前端，任意组合，见下「部分」）。**一个描述，三种载体**；载体只管后端部分怎么跑 |
| **部分**（扩展的） | — | 一个扩展的三个组成，任意组合：**Agent 部分**（A：一个 Agix 插件，提示词、skill、agent 类型、脚本与钩子、`[[command]]`、`[[function]]`、`[[mcp]]`，原生扩展另有 Rust 一层）· **后端部分**（B：业务逻辑、数据、与 Harnix 和 Agix 的互通，原生或 WASM）· **前端部分**（C：工作台的贡献点：编进外壳的 UI 包、进页面的模块、iframe 面与声明式行内点）。载体只在后端部分里有。方向只有一个：Harnix 调 Agix，**Agix 插件从不调 Harnix**。见 [原生扩展](harnix-ext.md)、[扩展包](harnix-ext-package.md) |
| **扩展载体** | — | 一个扩展的后端部分怎么跑：**原生** · **WASM 同进程**（模式 2）· **WASM 进程**（模式 3）。只有后端部分有载体 |
| **原生扩展** | `impl Extension` | Rust 写、编进二进制的扩展，产品在 `main.rs` 里列出并授予能力。信任来自出身 |
| **WASM 扩展** | — | 一个装上的扩展包所成的扩展，跑在同进程（模式 2）或它自己的进程（模式 3）。能力来自同意记录 |
| **第一方扩展** | `harnix-ext-<id>`、`harnix::first_party` | Harnix 自己带的原生扩展：`harnix-app`、`settings`、`plugins`、`observability`、`devices`、`metrics`、`flow`、`schedule`、`devtools`。**是出处，不是特权**：它们的权力就是被授予的那几项能力 |
| **宿主组件** | `packages`、`harnix-carrier-inproc`、`harnix-carrier-proc` | 写成扩展的形状、但要碰宿主管道的那几个，凭能力 `extensions.manage` 拿 `harnix-host-api` 的服务 |
| **`packages`** | `harnix-ext-packages` | 管扩展包的宿主组件：安装记录、商店、披露与同意、升级与回滚、启停、卸载，按名字选载体，把每个启用的包登记成扩展 |
| **扩展宿主** | `harnix-host` | 骨架里登记、迁移、启动、停用扩展，查授予，把描述装进路由表、中枢、传输层与界面板的那部分 |
| **模式 1 / 2 / 3** | 模式 2：feature `wasm`；模式 3：feature `proc` + `[ext.packages] carrier = "process"` | 在 Harnix 上做应用的三种模式，产品都是 Rust 写的：**模式 1** 纯 Rust 应用，不装扩展包；**模式 2** Rust 加同进程的扩展，扩展包在产品进程里、每个包一台 WASM 虚拟机，**是缺省**；**模式 3** Rust 加每个扩展一个进程，每个扩展包一个关在操作系统沙箱里的扩展进程，给安全要求高的场景，**不是缺省**。见 [应用开发](app-development.md) |
| **扩展包** | `.hxext` | 一个扩展的分发单位（三个部分都可以带）：清单 `harnix-ext.toml`、预编译的 `.cwasm`（后端部分）、`agent/`（Agent 部分：一个 Agix 插件）、`ui/`（前端部分）、`SIGNATURES`。对载体中立：同一个包在模式 2、3 里都能装；只有 `agent/` 的包就是一个只有 Agent 部分的扩展 |
| **清单** | `harnix-ext.toml` | 扩展包是什么、要什么能力、能调什么、有哪些方法、主题、space、工具（`[[tool]]`）、面与行内点。严格读，未知的节与字段按名拒；也是装前给人看的披露 |
| **扩展进程** | `<产品> ext-proc` | 模式 3 里一个扩展包的进程：产品二进制以子命令重新执行自己。它自己的 Agix 与 WASM 在里面是完整的，宿主只路由；关在沙箱里 |
| **沙箱** | `[ext.packages] sandbox` | 扩展进程所在的操作系统沙箱（macOS `sandbox-exec`、Linux Landlock），由产品在 exec 之前套上：只看得见自己的运行目录与包。**不挡网络**。是唯一的边界：沙箱开着时 Agix 自己的命令沙箱在里面关掉 |
| **扩展线** | `harnix-ext-wire@1` | 扩展进程与产品之间、继承的 socketpair 上的 JSON-RPC。进程发的方法是 `proc.*`，产品发的是 `ctl.*` |
| **监护器** | `harnix-supervise` | 产品侧拉起、看护、退避、回收子进程（daemon 与扩展进程）的那部分 |
| **虚拟机** | `harnix-pkg-vm` | 一个扩展包的那一台 WASM「虚拟机」：一个边界，不是一个进程。里面是常驻 Store 与每次工具调用、每次事件的调用 Store |
| **常驻 Store** / **调用 Store** | wasmtime 的 `Store` | 组件跑在里面的那份内存与状态。常驻 Store 是后端：长期存活，状态、订阅、定时器在这里，方法调用排队串行进入；超时、越过配额时换一个新的。调用 Store 每次工具调用、每次事件新建一个，用完即弃 |
| **宿主核心** | `harnix-pkg-host` | 两种载体共用的那一份：生命周期、注册表、健康、分派、休眠。模式 2 在产品进程里，模式 3 在扩展进程里 |
| **信任等级** | `store` / `trusted` / `unsigned` | 扩展包由签名定的出身：商店副署、受信发布者签全、未签名（只在开发模式） |
| **休眠** | `hibernating`，`[backend] resident = "on-demand"` | `on-demand` 的扩展包闲置、没有东西拿着它时卸下后端（模式 3 连进程一起停），下一次要它做事时再起。不是故障 |
| **置于一旁** | `faulted` | 扩展包的后端或进程反复崩溃，不再拉起；行留在表里，答 `EXTENSION_UNAVAILABLE`。停用再启用会重来 |
| **Agix 插件** | `plugin.toml`，`plugins` 扩展 | Agix 的包：QuickJS 脚本与钩子（`tool.around`、`prompt.block`……）、skill、agent 类型、`[[command]]`（`RunExt`）、`[[function]]`（宿主按名字调）、`[[mcp]]`、manifest，装进实例、由引擎判能力与披露。可以带宿主的段 `x-harnix-*`：`[[x-harnix-ui]]`、`[x-harnix-flows]`（Harnix 读，引擎不管）。它**不能调 Harnix**。扩展的 Agent 部分就是一个；单独装的 Agix 插件是只有 Agent 部分的扩展 |
| **宿主自带插件** | `EngineContribution::agent_package`、`host-plugins/<名>/` | 原生扩展随二进制带的一个 Agix 插件（文件）：宿主写到实例数据根下，引擎起来时当作宿主的插件装上，随扩展启停。现在作用于该实例的每个会话，按 space 收窄要等 harnixai/Agix#100 |
| **界面模块** | Agix 插件的 `[[x-harnix-ui]]`；扩展的 `ui.modules` | 给浏览器加载的预编译 ES 模块，从页面的 import map 拿 React。与页面同级；扩展包只有 `trusted` 发布者才能带 |
| **UI 包** | `@harnix/<扩展 id>` | 编译进外壳产物的一个原生扩展的界面，导出 `extension` 与 `register(r, host)`；外壳按 `hello` 只激活启用了的扩展的包 |
| **外壳核心** | `@harnix/shell` | 每个产品都要的那部分界面：外框、space 切换、对话区、会话菜单、设置面板的框、扩展包界面的运行时。不认识任何第一方 UI 包 |
| **面** | surface，`[[surface]]` | 外壳的一块区域，扩展包的页面画在里面的一个隔离 iframe 里 |
| **行内点** | `[inline]` | 扩展包在外壳自己的视图里声明的样子：工具行、流块卡片、命令、侧栏分组。外壳照声明画，不跑包里的代码 |
| **桥** | `harnix-ui-bridge@3`，`@harnix/ext-sdk` | 扩展包的 iframe 与外壳之间的协议：一个 `MessageChannel` 端口上的请求、应答与事件。iframe 只能经它请外壳去做；它的调用在服务端可辨 |
| **space** | `space` | 总称：一块产品面。分两半，各有各的声明，用同一个 id 对上；单说 space 时看上下文是哪一半，要分清就说下面两个词 |
| **界面 space** | 贡献点 `space` | 外壳里的那块：左栏 + 中区（缺省是对话）+ 右栏，原子注册 |
| **后端 space** | `SpaceDecl`、清单的 `[[space]]`、`harnix.spaces.list`、`SPACE_MISMATCH` | 会话的归属：在它里面建的会话落在哪台实例、用哪个场景，会话永远属于建它的 space。由扩展声明，内核不认识任何 space id |
| **缺省 space** | `SpaceDecl::default_space()` | 不声称 space 的设备调用按它检查的 space；一个进程至多一个（Harnix app 的 `sessions`） |
| **跨 space 的 space** | `SpaceDecl::cross_space()` | 声称它的设备调用可以观看、操作任何 space 的会话。**防误的标志，不是能力**；只有原生扩展能声明，第一方里只有开发用的 `devtools`，调试面用 |
| **不收会话的 space** | `SpaceDecl::no_sessions()`、`harnix.spaces.list` 行的 `no_sessions` | 一个存在、能被声称、但不持有会话的后端 space：在它里面建、导入、挪进会话都答 `SPACE_MISMATCH`。首页 `home` 就是 |
| **展示**（会话的） | `harnix.session.expose`、`cx.sessions().expose`、行的 `exposed_to` / `exposed_from` | 建会话的扩展让它在另一个 space 里也能打开：只看（`view`）或还能说（`interact`）。归属、实例不变，关闭、删除等仍只能从它自己的 space 做。项目里的任务就是这样进项目 space 的 |
| **条目** | entry | space 左栏里用户新建的东西，例如项目 space 的项目（工作区）、Helm 的关注组。存在拥有它的扩展的数据里 |
| **前台 space** | — | 当前显示的 space。中区、输入框、右栏只操作它自己的会话 |
| **space 的缺省实例** | `SpaceDecl::instance(..)` | space 里新建会话缺省落在哪台实例：`main`、一台固定实例、或 `template:<id>` |
| **固定部分** | — | 外壳里不随 space 变的东西：顶部的标识、新建对话、搜索，底部的头像（设置入口，外圈表示连接）。其余都是 space 的 |
| **贡献点** | contribution point | 前端的接缝。**内核点** 13 个：`space`、`home.card`、`tool.row`、`flow.block`、`details.panel`、`sidebar.group`、`command`、`settings.section`、`session.action`、`sidebar.tab`、`shortcut`、`conversation.view`、`conversation.follower`。外加扩展定义的点 |
| **扩展定义的贡献点** | `r.definePoint("<id>.<名>", ..)` | 一个原生扩展的界面定义、别的扩展往里注册的点，例如 `harnix-app.home.panels`。不算进 13 个 |
| **宿主 API** | `HostApi`、`useHost()` | 前端代码拿到的全部能力。拿不到 Harnix 自己的连接 |
| **停靠面** | `SurfaceState`，`harnix.sidebar.v1.<会话>` | 一个会话在右栏里的那一份：开着的页签、哪一页在前、布局树（本版一格）。存在浏览器本地，刷新后还在；会话之间互不影响 |
| **页签类型** | 贡献点 `sidebar.tab` | 右栏能打开的一种页：资源类按 `patterns` 认领资源地址，页类按 `kind` 打开。一个 `kind` 至多一份 extension 加一份 builtin，extension 生效 |
| **资源地址** | `harnix-resource://<类型>/<路径>` | 右栏打开的一个资源的名字，由页签类型认领：按优先级档、模式长度、注册顺序 |
| **导航控制器** | `host.sidebar` | 进右栏的每条路：`openResource`、`openTab`、`close`、`active`、`isExpanded`、`toggleExpanded`。同一内容只开一份 |
| **页签域** | `useTabInfo()` | 一个打开的页签的正文拿到的东西：它是哪一页、怎么被导航到的（`params`、`revision`）、`signal`、它能做的动作、关闭处理器 |
| **引导页** | `kind: "guide"` | 停靠面的缺省页：列出各页签类型 `guide` 入口的卡片；恰好一个入口时直接开那一页。外壳的 builtin，扩展可以顶替 |
| **中区的视图** | 贡献点 `conversation.view`，`host.conversation` | 中区画一个打开的会话的一种画法：对话是缺省，别的由注册方给；顶上「对话 \| …」切换，每个会话各记自己的选择 |
| **轨迹** | trajectory，`@harnix/observability` | 一个会话记录下来的每一次模型调用，按轮列成一张表（人的话、调用与它的工具调用、子 Agent、旁边的调用），带时间概览和检查器。中区的一种视图 |
| **常驻页签** | `sidebar.tab` 的 `pinned` | 每个会话的右栏页签栏末尾都有、不能关的页签类型；上下文页签（`@harnix/observability`）是 |
| **上下文**（页签） | `observability.context` | 会话下一次调用将要带的东西：系统块与来源、工具、消息、实测与估算的 token，生效的技能、钩子、MCP 服务器，被项目信任扣下的项 |
| **令牌覆盖** | `r.tokens` | 扩展改主题已有令牌的值；不能新增令牌名 |
| **语言包** | `r.strings` | 扩展带的文案；key 以它的 owner 开头 |
| **引擎贡献** | `EngineContribution`，`Registrar::engine()` / `engine_everywhere()` | 原生扩展交给进程内实例的东西：场景层、原生工具（`Tool`、`ToolProvider`）、工具钩子（`ToolHook`）、`PromptGate`，以及上面的宿主自带插件。是 Agent 部分的 Rust 一层（「Harnix 形状的 Agix Rust 插件」，要读宿主状态时用）；扩展包没有 Rust 一层，只有 `agent/` |
| **扩展的 HTTP 路由** | `Registrar::route`、`static_dir`，`/ext/<id>/` | 原生扩展自己的 HTTP 路由与静态文件。同源、同一个准入，但不享受 Harnix 通道的保证 |
| **扩展条目** | extension entry | 扩展往会话时间线写的、只给人看的条目，由 `flow.block` 画出来；命名空间是写它的扩展的 id |
| **反馈** | `harnix.session.feedback`，条目 `harnix.feedback` / `rating` | 人对一轮回答的赞或踩，可带类别和备注。中枢记成会话日志里的条目，只给人看，同一轮后来的盖过先前的；不往任何地方送，持 `feedback.read` 的扩展才收得到 |

**别混**：

- 「扩展」是 Harnix 的：原生扩展、WASM 扩展都是它。Agix 的包说「**Agix 插件**」，不单说「插件」；第一方扩展 `plugins` 管的就是 Agix 插件。
- 「扩展包」是分发单位（一个 `.hxext` 文件），「WASM 扩展」是它装上之后在内核里的那个扩展。说运行时的事说扩展，说装、签名、商店说扩展包。
- 「第一方」只说出处。第一方扩展能做的，任何被授予同样能力、声明同样 space 的扩展都能做。
- 「宿主组件」也是扩展，经同一个登记口、同一套授予进来；它们多拿的只有 `harnix-host-api` 那几样，凭的是 `extensions.manage`。
- 「Harnix app」是一个第一方扩展；它和 Harnix 自己发布的二进制 `harnix` 不是一回事，和装配（`harnix-assembly`）也不是一回事。
- 扩展的三个组成叫「部分」（Agent 部分、后端部分、前端部分），不再说 space 的部分；Agix 插件里的界面段叫「界面模块」，编进外壳的扩展界面叫「UI 包」。
- 「功能模块」是 LIVE 覆盖表的一行（`tests/live/features.mjs`），不是代码里的东西。
- 产品的形状只按**模式 1 / 2 / 3** 说，不另起「某某版」这类产品版本的名字。桌面壳（`templates/desktop`）只是装界面的窗口，和浏览器里是同一个产品，不是一种模式。

## 5. 调用、能力与安全

| 术语 | 代码 | 意思 |
|---|---|---|
| **主体** | `Subject` | 一次调用的调用方，四种：`kernel`（本二进制）、`device:<id>`（一个人）、`ext:<id>`（一个扩展以自己的身份）、`engine:<实例>`（一个实例的引擎，审计记它做的事，如扩展的引擎发得太多；没有哪一行对它开）。审计照这个写法记 |
| **设备** | `Device` | 一个配对过的客户端，或本机带令牌的页面。代表一个人。**设备永远不持有能力** |
| **准入** | `harnix-authz`（`Devices`、`ChildBindings`） | 唯一的准入点：设备、本机令牌、启动链接、扩展进程的绑定，状态都在这里，一处发、撤、审计 |
| **路由表** | `harnix-router` | 方法、主题（`topic:<名>`）、路由（`route:<扩展 id>`）都是表里的一行：所有者、处理者、谁能用、要什么能力、范围。一次调用判定一次 |
| **所有者**（名字的） | `Owner` | 已登记的、与一个名字整段前缀匹配的最长 id：内核（`harnix`）、引擎（`engine`）或某个扩展。只有所有者能登记它名下的名字 |
| **访问** | `Access` | 一行对谁开放：只对设备（`Access::device()`，人经界面做的决定）；设备与扩展（`.with_extensions()`）；只对扩展；某一个扩展；持有某项能力的扩展；引擎主体；或谁都不行（中枢独占） |
| **范围** | `RowScope` | 一行作用在什么上：`Open`（与 space、会话无关）、`Space`、`Session`。扩展包只在自己的 space 与会话上（它引擎自己建的子会话随父会话的 space） |
| **调用上下文** | `CallContext`；线上是 `CallMeta` | 一次调用随身带的：主体、客户端、调用 id、父调用、调用链、取消、截止时间 |
| **调用链** | `chain` | 正等着这次调用的扩展与它们被占着的那次调用。宿主核心据此当场拒绝重入，而不是等到超时 |
| **能力** | `Capability` | 一项有名字的特权。**内核目录**一份（`instances.admin`、`engine.inspect`……），原生扩展可以声明自己的（`<id>.<名>`） |
| **授予** | `.grant([..])` | 产品在装配时给一个原生扩展的能力；违反启动检查就拒绝启动 |
| **同意记录** | `ext/<id>/install.json` | 装扩展包时人同意了的：清单的摘要、能力、能调的名字（`calls`）、工具。扩展包的权力只从这里来 |
| **信任** | `Trust` | `Origin`（原生：出身即信任，按每行的访问判）或 `Consent`（扩展包：只到同意的 `calls`，再收窄到自己的范围） |
| **受信项目** | `engine.project.trust`；`harnix-app.projects.trust` | 引擎的概念：项目根受信了，项目自己的设置（hook、MCP 服务器、更宽的权限与沙箱、provider、agent 类型、带命令的 skill）才生效；缺省不受信，只能收紧，放不开的叫「被扣下」。记在实例全局层的 `settings.local.json`。界面上的动作是「信任这个项目」「不再信任这个项目」，见 [Harnix app](harnix-app.md) §3.1 |
| **引擎直通** | `engine.*` | 经中枢转给引擎的方法：每一条是表里显式的一行，有自己的访问与范围 |
| **中枢独占** | `hub_owned` | 绕过中枢的引擎方法（`run_turn`、`subscribe`……）：谁都不能调，不能授予 |
| **披露** | disclosure | 装包或链进扩展时给人看的「它能做什么、替谁做」。扩展包的在装之前、人同意了才装；Agix 插件的在装之后（引擎的顺序） |
| **安全边界** | — | 对恶意代码也成立的约束 |
| **防误** | — | 只防 bug、不防恶意的约束。文档里必须明说是这一种 |

**别混**：「受信项目」（引擎的项目信任）、扩展的「信任」（`Trust`）、「实例的信任」（`InstanceTrust`）、扩展包的「信任等级」是四回事。

## 6. 构建、测试、版本

| 术语 | 代码 | 意思 |
|---|---|---|
| **子仓** | submodule | 应用只有一个：`harnix/`。它自己带 `agix/`（Agix），应用经 `--recursive` 取到、不单独引入 |
| **钉** | pin | 子仓指针指向的提交。应用钉 Harnix；Harnix 钉 Agix，应用随之拿到同一份 |
| **版本标识** | `Harnix-v<x.y.z>-<YYYYMMDD><NN>` | 发布的标签名，见 CLAUDE.md |
| **稳定层级** | S1 · S2 · S3 · U | S1 扩展接口（Rust、包、界面三份）与 S2 线上协议在两次升号之间只做加法；S3 是骨架内部的接口，不对外承诺；U 不在任何承诺里 |
| **扩展接口版本** | `EXT_API_VERSION` | `harnix-ext` 的版本，写进文档与 `--version`；破坏性的变化才升；兼容性靠 crate 的 semver |
| **贡献点 API 版本** | `CONTRIB_API_VERSION`，`[[ui]] api_version` | 界面的接口照哪一版写的 |
| **协议版本** | `PROTOCOL_VERSION`、`hello.engine_protocol` | 线上协议的版本；随 Agix 变的那两块由 `engine_protocol` 另行标明 |
| **扩展包接口版本** | `harnix_api` | 清单、WIT、桥、`@harnix/ext-sdk` 合起来的版本 |
| **扩展线版本** | `EXT_WIRE_VERSION` | 扩展线的版本；扩展进程总是产品二进制自己，逐字相等才放行 |
| **层次规则** | `crates/harnix/tests/layering.rs` | 依赖方向与源码约束的断言：谁能依赖谁、哪里不许出现哪些名字 |
| **方法表快照** | `method-table.snap.json` | 产品缺省装配的路由表，每一行的所有者与访问；改了要在提交说明里写明 |
| **LIVE 测试** | `tests/live/` | 对着真的二进制跑的功能测试：API 层和 Playwright 层，两种拓扑，扩展包的套件再按两种载体（`--carrier`）各跑一遍 |
| **录像 / 回放** | recording / replay | 引擎记下的模型调用；测试缺省**严格**回放，比对系统块、工具表与每条消息的摘要 |
| **live 模式** | `--live` | 连真实模型服务跑测试，可以写回录像 |

## 7. 流程（可选扩展 `flow`）

产品链了 `flow` 扩展才有这些东西；不链的产品里这些词不出现。

| 术语 | 代码 | 意思 |
|---|---|---|
| **流程库** | crate `harnix-flow`（`crates/flow`），`FLOW_API_VERSION` | 流程本身：定义、运行记录、内核、派工器、存储、流程包、试运行。不链 Harnix 也不链 Agix，别的宿主可以整个拷走；见它的嵌入指南 `crates/flow/docs/embed.zh-CN.md` |
| **派工器** | runner，`harnix_flow::runner::Runner` | 流程库里把内核交出的工作项做掉的那一层：开会话、发消息、判权限询问、跑门禁、投钩子、开收 worktree。只经 `SessionHost` 认识会话；要起的进程交给宿主的 `Exec`，外部审批交给 `Approvals`，钩子交给 `HookTransport`，库自己不起进程、不出网；包的脚本在库里的 QuickJS 跑 |
| **宿主**（流程库的） | `SessionHost`；Harnix 的是 `HarnixSessionHost`（`harnix-ext-flow`） | 把会话交给派工器的那一方：开（同一个键再开是同一个会话）、看帧、发、打断、答权限。Harnix 的经中枢；测试与 `flowctl` 用按脚本答话的 `ScriptedHost`，每个宿主都要过一致性测试 `harnix_flow::conformance` |
| **项目布局** | `ProjectLayout {dir, worktrees_root, branch_prefix, agent_dirs, runs, artifacts, process_in_artifacts, commit_word}` | 宿主告诉流程库它在项目里写到哪：项目数据目录的名字（Harnix `.harnix`，带品牌的应用 `.<product_id>`；库只用里面的 `flows/` 和过程目录的 `runs/`）、制品目录（Harnix 缺省 `harnix/`）、运行的提交开头的词（Harnix `Harnix run`）、worktree 的根（Harnix：流程扩展的数据目录下 `worktrees/`）、分支前缀（Harnix `harnix/flow`，带品牌的应用 `<产品名小写>/flow`）、数据目录里任务的会话能当作自己的写的子目录（Harnix：`state/scratchpad`、`state/memory`）。库里没有缺省 |
| **格式号** | `format`；`DEFINITION_FORMAT`、`RUN_FORMAT`，存储目录的 `FORMAT` 文件 | 定义与件、运行记录各自的格式，缺省 1；比库新的整份拒读，不读半份。没有 `FORMAT` 却有运行的存储目录也拒 |
| **流程 space** | space `flow`（场景 `flow-author`），`registerFlowSpace` | 流程自己的 space，入口在左栏底部（`place: "bottom"`）：左栏是通用会话、流程与它们的运行，中区是选中项的对话，右栏是流程、运行、参考。见 [Harnix app](harnix-app.md) §11 |
| **流程** | `FlowDef` | 站组成的有向无环图，一份 YAML，随流程包分发 |
| **运行** | `RunRecord`，`run` | 一条流程的一次执行，处理一个对象（`subject`）。不叫「实例」：实例只指 Agix 实例 |
| **项目任务** | `RunRecord.project_root`，`flow.start {project_root}` | 在一个项目里按指定流程执行的运行，界面上简称「**任务**」：带 `project_root`（已存在的绝对目录），`workspace` 是 `project`（缺省）或 `worktree`；`trigger` 记下是手动还是定时起的。从项目的「新任务」、项目里对话的 `/flow`、或定时起；主会话展示给发起它的 space，在项目 space 的中区打开。不带项目的运行在自己的 `scratch` 目录里干活。和流程里的**工作项**（`TaskRec`）、引擎的**后台任务**都不是一回事 |
| **输出目录** | `output_dir`，`RunRecord.output_dir` | 一个运行的交付物放的地方，属于用户、不加 ignore：相对项目的路径模板（`${flow}`、`${date}`、`${seq}`、`${title}`、`${inputs.<k>}`），这次启动给的 > 流程写的 > 缺省 `flows/${flow}-${date}${seq}`；启动时解析、建好，必须落在项目（或 worktree）里。站的消息里告诉 Agent，skill、权限、门禁里写 `${output_dir}` |
| **过程目录** | `<项目>/.harnix/runs/<运行>/` | 软件用的中间过程与状态：`task.json`、钉住的 `flow.yaml`、各站的输出与命令门禁的上下文和日志。被 ignore：`<项目>/.harnix/.gitignore` 里的 `runs/`（`.harnix/` 与引擎共用，引擎的条目由引擎自己加）。只是投影，权威的是数据目录里的账本。宿主可以把它放进运行在制品目录里自己的目录（`_run/`，`ProjectLayout::with_process_in_artifacts`），Harnix 不这样做 |
| **制品目录** | `ProjectLayout::artifacts`，`FlowBuilder::artifacts_dir`；Harnix `<项目>/harnix/`（带品牌的应用 `<product_id>/`） | 项目里放流程包制品的目录，用户看得到、能提交：包的运行自己的目录 `runs/<运行>/`（被 ignore；包的运行在这里干活，它就是 `${output_dir}`），包的数据目录 `<包>/`（`${data_dir}`：基线、台账、归档 `archive/<名>/`）。不叫「输出目录」：输出目录是一个运行的交付物，制品目录装着包的运行与包的数据；第一个包的运行时才建，别的流程的运行不碰它 |
| **站** | `Station` | 流程里的判定单位：出口条件、返工、确认、强制通过都按站算 |
| **工作项** | `TaskRec`，`tasks` | 流程里一站的执行单位：一站 0..N 个，每个交一份结构化输出。界面与文档里说「工作项」，代码、协议、事件名（`task.asking`）里仍是 task |
| **执行者** | `Executor` | 做一个工作项的那一方：`session`（会话）· `agent`（主会话下的子 Agent）· `program`（应用代码）· `external`（人或外部 Agent 来认领）· `subflow`（子运行） |
| **主会话** / **主 Agent** | `RunRecord::main_session`，会话键 `@main` | 每个运行一个，运行建好就开：没写 `scene` 的会话站在它里面一轮一轮地做，子 Agent 站的子 Agent 挂在它下面跑；落点与模型写在流程级 `main:`。写了 `scene` 的会话站是**独立会话** |
| **会话键** | `RunRecord.session_keys`：键 → `BoundSession {id, opened_with}` | 同一个键的工作项进同一个会话（`@main` 是主会话）；记下会话和开它时的设置（场景、模型、推理强度、落点），开法不一样的工作项不进那个会话 |
| **子 Agent 站** | `kind: agent` | 宿主在主会话下给每个工作项起一个子 Agent（Harnix：`engine.session.startAgent`；库：`SessionHost::start_agent`），不占主会话的一轮，同一站的几个并排跑；子 Agent 用 `StructuredOutput` 照站的契约交付，标签 `flow:<run>/<station>/<task>@<认领>`，重启后按它找回。`agent_type`、`model`、`provider` 可选。宿主不起子 Agent 时（`with_host_agents` 关着）退回旧路：主 Agent 在自己的一轮里用 `Agent` 工具交出去，拿到结果用 `flow_submit` 交 |
| **token 预算** | 流程与站的 `token_budget` | 一个运行、一个工作项至多花的 token，内核按记下的用量软执行：工作项超了就失败、不再尝试，运行超了暂停一次。Harnix 另把站的预算作为任务会话的引擎预算（`SessionSpec::token_budget`）交出去 |
| **运行状态** | `Phase` | 读者看到的：`running` · `waiting`（`reason`：approval / confirm / held / unmet / failed / external / children / work）· `pausing` · `paused` · `finished` · `cancelled`。由 `RunStatus` 与「此刻有没有活在手上」推出 |
| **暂停** | `pause` / `resume`，`RunRecord.paused` | 手上的活跑完、照常记下，不进下一站、不派新工作项；恢复后接着走。状态仍是 `active` |
| **用量** | `Usage` | 一个工作项各轮的 token 合计（`TaskRec.usage`；宿主起的子 Agent 结束时记一次它自己的）；主会话里不属于工作项的轮次记在运行的 `usage_other`；`by_model` 按实际去的模型拆，被打断的那次调用也算 |
| **流程会话** / **通用会话** | `flow.session {flow?}` | 每条流程一个 `flow-author` 对话，它的当前流程就是这条、改不了；里面的编写与运行操作直接执行，不审批；不属于哪条流程的是通用会话（新建流程、问帮助），在里面新建的流程把它认作自己的会话 |
| **纯关卡** | — | 没有工作项的站，进站就判出口 |
| **出口条件** | `ExitCond` | 出站要满足的结构化条件：`output` · `gate` · `confirm` · `children` |
| **门禁** | `GateDef`，`gates/<名>.yaml` | 流程包里有名字的确定性检查，`{kind: gate, gate: <名>}` 引用它：`check`（声明，库自己判：文件在且不空、JSON Schema、正则、某站的输出、读过的文件此后没改）· `script`（包的 `scripts/<名>.js`，只读，在库的 QuickJS 里跑；或 `function:` 应用或插件的函数）· `command`（在运行工作目录跑命令，或 `plan` 算出的几条；应用 `command_gates(true)`、项目受信才跑；Harnix 经引擎在沙箱里跑；`timeout_seconds` 缺省 600、库许至多 3600，Harnix 经引擎截到 1800）。`tool`（调应用的只读工具、对结果断言）、`host`（应用自己的检查 `Gates`）照读。运行建立时连同定义一起钉住；判出的是**门禁结论** |
| **门禁结论** | `GateResult {verdict, summary, findings, evidence, metrics, facts}`，`GateVerdict` | `pass`（过）· `fail`（不过：这一站要改，`on_unmet` 打回，下一轮被告知 findings）· `error`（门禁没得出结论：站未达标，但不自动打回，要人看、重跑门禁）。**findings** 是逐条的发现（严重度、规则、`path:line`、内容；`warn` 级的是告警），**evidence** 是判时读过的文件与 hash，**metrics** 是数，**facts** 是给出口的 `when` 读的事实 |
| **进程档位** | `ExecProfile`：`Read` · `Workspace {writable}` · `Host` | 库要起的进程能写什么，由调用方定：门禁、`plan`、自检、只读的命令是 `Read`（不写项目里的任何东西）；会写的命令与命令步骤是 `Workspace`（运行的目录、包的数据目录、站的 `writes`、门禁声明的 `writable`）。网络缺省关（门禁的 `network`、包的 `exec.network` 才开），环境只有点名的变量，减去拒绝表（`ENV_DENY`）。Harnix 经引擎的 `exec.run` 起，后端在 `Enforcement` 里说守住了什么 |
| **规则** | `rules/<名>.md` | 有名字的散文：整个流程里应当怎样。流程级、站级 `rules` 引用，放进会话工作项的消息里（skill 之前），进站时固定摘要；**从不拦** |
| **策略** | `PolicyDef`，`policies/<名>.yaml` | 有名字的一组权限，流程级、站级 `policies` 引用；运行建立时钉住 |
| **权限** | `Permission`、`Granted` | 一条 `allow` / `ask` / `deny`：`tools`（名字或 `ns__*`）＋可选 `paths` / `commands` / `args` 范围、`message`。一个工作项的权限 = 流程级策略 → 流程级权限 → 站级策略 → 站级权限，派工时解析引用、定下来 |
| **判定** | `judge_under` | 一次工具调用：命中的权限里 `deny` > `ask` > `allow`；都没命中时不受限的工具放行，受限工具和项目之外的路径按流程的执行语义（`guard`）。流程会话（主会话、独立会话）对受限工具与权限提到的工具都 `ask`，由 `flow` 扩展按这一轮所属工作项的权限答；作者写的 `ask` 留给人（工作项 `asking`，运行 `waiting: approval`），人不答引擎到时（引擎设置的 `permissions.prompt_timeout_secs`，缺省 300 秒）当拒绝 |
| **执行语义** | `guard`：`auto` · `strict` | 流程顶层的一项，定没有权限说话时怎么判。`auto`（缺省）不审批：受限工具在项目（或 worktree）里放行，项目之外的路径拒绝、理由给会话看，不卡住；带 `paths` 的 `allow` 能放开外面的地方。`strict`：受限工具拒绝，项目之外的路径转给人。两种下作者写的 `ask`、`confirm`、`hold` 都等人。没有项目的运行，「项目」是它自己的工作目录 |
| **钩子** | `HookDef`，`hooks/<名>.yaml` | 把运行的事件告诉外面：`on`、`flows` 过滤，`kind: webhook`（现在只此一种）、`action` 是 URL、`secret_env` 可签名。**不写在流程里**，放进包里就生效；失败重试三次，从不卡住流程。经宿主的 transport 发出（Harnix：`HarnixWebhooks`，应用可用 `hook_transport` 换） |
| **返工** | rework | 退回上游某站：它和它的全部下游过期、重来 |
| **强制通过** | force | 有人在条件不满足时放行一站，带理由、留痕；只有人能做，受管的流程不能 |
| **受管** | `governed`（`[x-harnix-flows]`、`RunRecord.governed`） | 插件声明管着的流程：项目里同名的盖不住、不能另存覆盖、运行不能强制通过 |
| **建议** | `flow_propose`，`RunRecord.proposals` | 站的会话提出的回退（到某站）或取消，记在运行上，人采纳（`flow.proposal.accept`）或忽略（`flow.proposal.dismiss`） |
| **租约** | lease | 认领一个工作项的期限与 token；过期可再认领，旧 token 交不进来 |
| **流程包** | bundle，`<包>/bundle.yaml`；层是 `Packs`（`DirPacks`、`MemPacks`） | 一个自洽的目录：`bundle.yaml`（名字、版本、`requires`、流程的顺序、起法 `start`、步调 `pace`、设置、命令、进程的网络与环境、自检）、同一件事的几条流程（几条路径）和它们用的全部件、脚本、命令、骨架；流程名 `<包>/<流程>`。在流程的上下文里简称「**包**」。由应用实现的 `Packs` 分层给：内置、可写、插件、项目，同名的高层盖低层；不属于包的流程与件（`PartKind`：skill、规则、策略、门禁、钩子、脚本）照旧能用 |
| **内置的包** | `harnix_flow::builtin`（feature `bundles`）：xforge | 流程库随带的包。Harnix app 开箱挂上：每次启动写到流程扩展数据目录的 `bundles/`，作最底下的一层，同名的可写层、插件、项目的包盖过它 |
| **`${project_dir}`** | `bundle::PROJECT_DIR_REF`，`FLOW_PROJECT_DIR`，JS `flow.project.dir` | 包里写项目数据目录的名字（Harnix `.harnix`）：设置文件的路径、门禁的 `params`、skill 正文都用它，同一个包在哪个应用里都找得到项目的文件 |
| **包的命令** | `commands/<名>.js`，`flow_command`，`flow.command` | 包里处理结构化数据（增量、台账、清单）的 JS，只写得了运行的目录与包的数据目录；站的会话用 `flow_command` 调，人在流程 space 里经 `flow.command` 调（记成用户）。`read_only` 列出只读的子命令 |
| **分诊** | `start.triage`，`flow.start` 答的 `triage` | 只给包名启动、输入定不了走哪条流程时，照包指定的 skill 判；`flow.start` 那时什么都不起，答 skill 与候选流程，判过之后带 `reason` 再起。按输入选中的叫**选路**（`routed`），第一站没过之前换到包的另一条叫**换路**（`flow.switch`、`flow_switch`） |
| **步进** | `pace: step` | 每一站进站都搁置，人一站一站放行；写在 `bundle.yaml`、流程或启动时。缺省 `auto` |
| **换钉** | `Engine::repin`，`HARNIX_DEV_REPIN` | 开发用：把没结束的运行换钉成它的流程在流程包里现在的样子，留着设置与各站的记录。只经环境变量在启动时做，不给模型、没有方法 |
| **一人审批** | `Engine::with_one_approver`，`FlowBuilder::one_approver`（Harnix 缺省开），`RunView.one_approver` | 一个人确认一次就过 `confirm` 出口、驳回一次就驳回，出口的 `min`、`distinct`、`reject`、`not`、`separate`、`who` 不计，`binds`、`timeout` 照算。Harnix 里做决定的人就是**用户**，记成 `Actor::person("user")` |
| **外部审批** | `confirm` 出口的 `via: mcp`，`Approvals` | 在外部审批系统里建单、查单，由它的决定过出口；人在 Harnix 里投的票对它不算。多人审批走这里。Harnix 经引擎的 `mcp.callTool` 调 |
| **协议层** | — | `flow` 扩展在站的 skill 正文前注入的一段：交什么、怎么交、受哪些权限与门禁，再接这一站的规则 |
| **落点** | placement，`Placement` | 站的会话建在哪：space、实例或模板实例（`instance` / `template` + `params`），用哪个模型（`model` / `provider`）、多大推理强度（`effort`） |
| **交付方式** | `Delivery` | 会话怎么交输出：结构化输出（`structured_output`，缺省：契约作为会话的 `output_schema`，模型调 `StructuredOutput`）或 `flow_submit`（`flow-*` 包装 scene） |
| **受限工具** | `guarded_tools` | 没有权限说话时由执行语义定的工具（缺省引擎的 shell、文件编辑、notebook、解释器）：`auto` 在项目里放行，`strict` 拒绝；流程会话对它们都 `ask`，由 `flow` 扩展判 |
| **来源** | `Origin` | 流程包里一条流程从哪来：`builtin`（随应用）· `override`（可写层里覆盖内置的那份）· `user`（只在可写层）· `project`（项目自带，`<项目>/.harnix/flows/`，只对这个项目的任务生效，项目受信才读） |
| **项目自带的流程** | `ProjectPacks`，`Origin::Project`，`flow.defs {project}` | 随项目仓库提交的流程包，放在 `<项目>/.harnix/flows/`：在这个项目里是最上面一层，同名的流程和件以它为准；项目没受信时只按文件名列出（`reason: "untrusted"`，「信任项目后可用」），不读、不跑 |
| **当前流程** | focus | 一个 `flow-author` 对话操作的那条流程：流程会话的就是它自己那条；别的对话是 `flow.focus` 设的，或 `flow_create` 刚建的 |
| **试运行** | dry run，`dry-` 运行 | 在沙箱里真跑流程的内核、外部全部模拟：不建会话、不调应用代码、不花模型费用；`mocks` 给站的输出、命令 / 宿主门禁、工具门禁的工具结果 |

**别混**：

- 「流程」指这个扩展的流程定义；贡献点 `flow.block` 与外壳文案里的 `flow.*` 指**对话流**（转录里的一块），两回事。
  流程扩展的界面文案用 owner `flowui`。
- 「运行」不是「实例」，也不是「会话」：一条运行有一个主会话，还可能有独立会话与子 Agent 的侧链会话。
- 流程的「子 Agent」就是 Agix 的子 Agent（父会话的一件**后台任务**、一条侧链会话）；流程的**工作项**（`TaskRec`）是另一回事。
- 「任务」只指项目任务；流程一站里的那一份活说「工作项」，外面认领的是「外部工作项」（`kind: external`）。
- 「输出目录」属于用户、进版本库与否由用户定；「过程目录」是软件的，已 ignore。两者都在项目里，不要混用。
- 流程的「来源」（`Origin`：`builtin`、`override`、`user`、`project`）和扩展的「信任」（`Trust::Origin`）是两回事；项目自带的流程等的「信任」是项目信任（引擎的 `project.status`），也不是扩展的信任。
- 流程的上下文里「包」是**流程包**（`bundle.yaml`），不是扩展包（`.hxext`），也不是 Agix 插件包；插件可以带流程包。
- 「输出目录」是一个运行的交付物，「制品目录」是项目里放所有运行与包的数据的目录；包的运行的输出目录就是它在制品目录里自己的目录。
- 门禁的 `fail` 与 `error` 不混：`fail` 是判了、不过，会打回；`error` 是没判出来，不打回，等人。
- 「试运行」是一条真的运行，只是活在沙箱里：运行号以 `dry-` 开头，不进 `runs`，最多留最近 20 条；不叫「模拟运行」。
  这个沙箱是流程自己的模拟环境，和扩展进程的操作系统沙箱无关。
- 界面上，人还没答的权限询问（`ask`，运行的 `waiting: approval`）说「待批准」；站的 `hold`（进站后等人放行）说「等人放行」
  「待放行」，不说「暂停」——「暂停」只指 `pause`。
