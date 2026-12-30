# Harnix 扩展包：WASM 扩展怎么写（模式 2 / 3）

[English](harnix-ext-package.en.md)

0.5.0 目标版本的 Harnix App（`.hxp`）见 [Sidecar 与 Flow 接口约定](sidecar-0.5.0.md)。应用间隔离、页面定位与提醒见[同包 SPACE 定位与后台待办](space-inbox.md)。安装器兼容旧 `.hxext` 文件。

> 读者：给 Harnix 产品写 WASM 扩展的人（第三方也可以）；在自己的产品里选载体、要知道扩展包能做什么的产品方。
>
> 一个**扩展**有三种载体：原生（Rust，编进二进制，见 [原生扩展](harnix-ext.md)）、WASM 同进程（模式 2，**缺省**）、WASM 进程（模式 3，选用）。
> 本文写后两种：**扩展包**（`.hxp`）里的 WASM 组件。包对两种载体中立：清单、WIT、宿主函数、界面、桥、签名与商店，两种载体完全一样；
> 作者能观察到的不同只有 §1 的差异表。三种模式怎么选见 [应用开发](app-development.md)。
>
> 用词照 [术语](glossary.md)：**扩展包**是 `.hxp` 文件和装好的目录，**扩展**是它登记进内核之后的样子（同一种描述、同一张路由表、同一套授予）；
> Agix 的包叫 **Agix 插件**（运行期包），它可以是扩展包的一部分（§5）。
>
> 分两部分。**第一部分（§1–§12）是指南**：怎么写、为什么。**第二部分（§13 起）是接口清单**。完整的例子是
> `examples/packages/showcase`（[它的 README](../examples/packages/showcase/README.md)）：每样东西一个。代码和这里对不上时以代码为准。

---

## 0. 快速开始：从零到装上（开发模式）

一个只有一个工具的扩展包，在本机一个 Harnix 上装起来。每一步的命令与选项见 §10。

```sh
# 一次：打包工具（带编译器）与 WASM 目标。Harnix 的发布包（`harnix-<标签>-<目标>.tar.gz`）里已经带着 harnix-pack，
# 从发布包解出来用就行，不必有 Harnix 的源码；要从源码自己编：
cargo build --release -p harnix-pkg --features dev --bin harnix-pack   # dev 含 compile，多一个 dev 子命令
rustup target add wasm32-wasip2

# 1. 起一个包：清单、一个带工具 hello 的 tools-ext 组件（component/）、README
#    （`--with agent,ui` 再搭 Agent 部分与一个界面页，三个部分一起起头）
harnix-pack new acme-notes --id acme.notes
# 2. 编组件，并为这个引擎编好（build/ 下的 .wasm、.cwasm）
harnix-pack build acme-notes
# 3. 打包：acme.notes-0.1.0.hxp（未签名）
harnix-pack pack acme-notes --build

# 4. Harnix 缺省构建（缺省 feature 已带两个载体，不写 carrier 就是模式 2），开着开发模式
#    （未签名的包只在开发模式下能装）
cargo build --release -p harnix-cli
printf '[ext.packages]\ndev = true\n' > dev.toml
./target/release/harnix --profile dev.toml
```

5. 从任何客户端（或测试里的 `connect(backend)`，§11）：`packages.installFile {"path": "/abs/path/acme.notes-0.1.0.hxp"}` 先答披露与 digest（`consent: "required"`），带上 `consent: <digest>` 再调一次才装。
   答 `{id, version, trust: "unsigned", …}`；新建的会话里就有工具 `ext__acme_notes__hello`，每次调用先问人。
6. **开发循环**：别手动卸了再装，让 `harnix-pack dev` 盯着目录：

   ```sh
   export HARNIX_TOKEN=$(cat <状态目录>/token)      # 进程令牌；变量名用 --token-env 改
   harnix-pack dev acme-notes --url http://127.0.0.1:<端口>
   ```

   每次目录里的文件变了（轮询修改时间，不加依赖；`build/`、`target/` 不算）：有组件就先编，再打包，
   再 `packages.installFile {path, replace: true}` 换到在跑的 Harnix 上（同 id 走更新的路，**版本号不变也行**，数据与同意记录保留；
   进程要开着 `[ext.packages] dev = true`，没开就拒），然后打印这个包在 `packages.list` 里的那一行和它最近的
   `observability.extensions.log`。一轮失败（编不过、被拒）只打印原因，接着盯。`--once` 只跑一轮就退出。
   要发布：签名（§8）、交给商店（§9）。

要后端（方法、主题、定时器）就把清单的 `world` 换成 `backend-ext`、实现 `backend`（§4 的例子）；要界面加 `ui/` 与 `[[surface]]`（§6）。

# 第一部分：指南

## 1. 一个扩展包是什么

**一个扩展包就是一个包：后端逻辑、给 Agent 的工具、Agent 能力、界面四样可任选，从商店下载、验签、同意、装上就能用，
不改产品、不重新编译。** 作者只面对 Harnix，不需要知道 Agix。

| 部分 | 是什么 | 在哪跑 |
|---|---|---|
| 后端与工具 | 一个 WASM 组件（WIT `harnix:ext@3.2.0`）：常驻的后端（方法、主题、定时器、订阅），给 Agent 的工具，工具调用的观察与否决 | 模式 2：产品进程里的 wasmtime，每个包一台虚拟机；模式 3：它自己的进程（§4） |
| Agent 能力 | `agent/`：一个 Agix 插件（skill、agent 类型、场景、QuickJS 脚本） | 模式 2：装进清单声明的产品实例；模式 3：装进它自己进程里的 Agix（§5） |
| 界面 | `ui/`：iframe 里的页面，经桥借外壳的手；外壳照清单画的行内点；受信发布者另可以带进页面的模块 | 浏览器（§6） |
| 清单 | `harnix-ext.toml`：它是什么、要什么能力、有哪些方法、主题与工具、界面放在哪 | 安装时读、给人看（§3） |

扩展包建在原生之上：装上一个包，内核里就多一个扩展，信任是「同意」（`Consent`：同意记录里的 `calls` 加它自己 space 的范围），
而不是原生扩展的「出身」。它出现在 `harnix.extensions` 与诊断里，和原生扩展列在一起（载体 `wasm` 或 `process`）。
管包的是原生扩展 `packages`（宿主组件）：装、升、卸、同意、启停、清数据，把每个启用的包登记成扩展。

### 一个包的三个部分

一个扩展是一个身份（同意记录、审计记在它名下），一个包带至多三个部分，任意组合；只有 `agent/` 的包就是一个只有 A 部分的扩展。

| 部分 | 包里的 | 清单 | 本文 | 载体 |
|---|---|---|---|---|
| **B 后端部分** | WASM 组件：方法、主题、定时器、订阅，给 Agent 的工具，事件钩子；`call-function` 调自己的 A 部分 | `[[component]]`、`[[tool]]`、`[backend]`、`[[method]]`、`[[topic]]`、`[[space]]`、`[events]`（§3.3–§3.5） | §4 | **只有 B 有载体**：同进程（`harnix-carrier-inproc`）或自己的进程（`harnix-carrier-proc`、`harnix-pkg-proc`） |
| **A Agent 部分** | `agent/`：一个 Agix 插件（提示词与场景、skill、agent 类型、脚本与钩子、`[[command]]`、`[[function]]`、`[[mcp]]`、`x-harnix-*`） | `[agent]`（§3.7） | §5 | 随载体：装进产品实例（模式 2）或包自己的 Agix（模式 3） |
| **C 前端部分** | `ui/`：iframe 面与声明式行内点；受信发布者另有进页面的模块 | `[interface]`、`[[surface]]`、`[inline]`、`[[ui]]`（§3.6） | §6 | 浏览器，与载体无关 |

B 给 Agent 工具与事件钩子，**不碰提示词**（那是 A 的）。方向只有 Harnix → Agix：Agix 插件调不到 Harnix，也调不到包（没有宿主 JS 库，没有回调）；B 用 `call-function` 调 A 的函数。
原生一侧的同一套部分见 [原生扩展](harnix-ext.md) 开头与 §6；三种模式里各部分在哪见 [应用开发](app-development.md) §0。

### 两种载体的差异

**包对载体中立——除了下面这几条。** 同一个 `.hxp` 两种载体都装。

| | 模式 2（同进程，缺省） | 模式 3（进程，选用） |
|---|---|---|
| `agent/` 装在哪 | `install_into` 列出的产品实例 | 它自己进程里的 Agix |
| 它 space 里的会话跑在哪 | 产品的实例（清单的 `instance`，缺省 `main`） | 它自己的引擎 `proc.<id>` |
| 产品的引擎策略（`PromptGate`、工具钩子、原生工具、场景层） | **生效** | **不生效**（有意：它的 Agent 是它自己的） |
| `install_into` | 装 agent 包，会话直接用它的工具；工具到所有进程内实例 | 工具同样到所有进程内实例（过线）；`install_into` 只在安装时校验，之后没有别的作用 |
| 披露 | 安装前给人看，`agent/` 的权力逐行列出（§5） | 同（两种载体一样） |
| `agent/` 的信任闸门（§5） | 对 `store` 与未签名的包：`[[mcp]]`、改写结果的钩子、`[[x-harnix-ui]]` 拒装 | 同；`[[x-harnix-ui]]` 在模式 3 不生效（它是进页面的模块，模式 3 没有页面） |
| `fs:project` | 有 | **没有**：项目在沙箱外；工具调用里没有 `/project`，披露写明。依赖它的工具（如 showcase 的 `read_project`）在模式 3 读不到项目；`harnix-pack build` 对 `fs=${project}` 报警告 |
| 它自己会话的项目目录 | 产品的项目 | 只能在它的 `run/work/` 下 |
| `[[x-harnix-ui]]`、`[x-harnix-flows]` | 生效 | **不生效**（前者是进页面的模块，后者的流程目录在产品侧） |
| `[[script]]` 的作用面 | 实例的全部会话 | 只有它自己的会话 |
| 工具调用的截止时间 | 组件的 `timeout_ms` | 同（两个载体共用一份实现） |
| 它的会话内容在外壳里 | 受信内容 | 不受信内容：会话里的链接变文字、HTML 只显示为文本、图片只许 `data:` |
| 崩溃、资源、文件 | 波及整个产品；虚拟机记账 | 只影响它；进程记账；操作系统沙箱 |
| `events` 在进程没起着时 | 每次都判（钩子在临时 Store 里跑） | 闲置收回的进程先唤醒、退避中重起的先等它，30 s 内起不来这次调用就拒；包停了就不判 |
| 它自己的引擎的设置 | — | provider 与命令沙箱开关由产品写在运行目录之外（`engine-held/`，只读），进程里改不了（见下）；主实例的 provider 改了，产品改写 `engine-held/` 并让它的引擎重读（`engine.config.reload`），之后新建的会话就用新的定义，不重启进程（闲置收回的不唤醒，醒来时读到） |
| 模型请求与密钥 | 产品的引擎自己发，钥在产品的密钥库 | 钥不进进程：它的引擎把请求经扩展线交给产品，产品对上 `main` 的 provider、补上钥再发，回答流回进程（见下）；每次多一跳 |
| 延迟 | 进程内 | 每次多一跳 |

**模式 3 的边界是进程的操作系统沙箱。** 进程只读写自己的 `run/`，读自己的包、skill 目录与 `engine-held/`；产品在沙箱外，
以用户的身份办事，所以产品从不在 `run/` 里替它写东西、也不顺着那里的符号链接读：

- **产品不写 `run/`。** 它自己的引擎的数据根是 `run/engine/`，归进程。产品要它守的——继承来的 provider（`main` 的 `providers` 与 `model.order`）、
  在宿主沙箱里时关掉引擎自己的命令沙箱（macOS 不许沙箱套沙箱）——写在 `<id>/engine-held/`：provider 是引擎的 managed 层（`managed.json`），
  压过它自己所有设置文件里同 id 的定义；其余是 `cli` 层（`settings.json`）。`run/engine` 是符号链接或不是目录，产品拒绝收养并记日志；
  `run/home`、`run/tmp` 是链接，进程不起。`main` 的 provider 改了，产品当即改 `engine-held/` 并让它的引擎重读设置（`engine.config.reload`），
  之后建的会话用新的定义，进程不重启；闲置收回的进程不为此唤醒，醒来时读到。没有 `managed.json`，进程起不来。
- **密钥不进进程，模型请求由产品发。** `engine-held/` 里的 provider 一律写成 `"auth": "host"`、不带 `api_key_env`：它的引擎不向谁要钥，
  把这些 provider 的请求去掉凭据头，经扩展线交给产品（`proc.model_open`）；回答由进程按自己读的节奏拉回（`proc.model_read`，产品读上游不比进程读得快），
  引擎丢下回答（轮被打断）就 `proc.model_close`，产品停掉那个请求。产品只当请求是这样的才发：URL 是 `http(s)`、不带用户名与片段，
  scheme、主机、端口与它被持有的某个 provider 的 endpoint 相同，且这个 provider 在 `main` 里现在仍是同一个 endpoint；路径是 endpoint 的路径
  再接这个协议的一个模型调用（发消息、数 token、列模型），方法也对——provider 的其余接口（文件、批处理、assistants 的线程等）一概不发；
  查询串只能是这个调用自己的（列模型的翻页）或 endpoint 本来写着的，进程放不进钥匙或覆盖参数；另有一个 id 不同的 provider 也覆盖这个调用
  （同一 endpoint，或一个在另一个下面）时，哪个也不算，拒绝。发出时只带这个协议的调用用到的请求头（Anthropic：`content-type`、`accept`、
  `anthropic-version`、`anthropic-beta`；OpenAI：`content-type`、`accept`），补上那个 provider 的钥（`main` 写的 `api_key_env` 变量，没有就用产品的密钥库），
  请求体照转，不跟重定向。对不上、超大、体解不开、超过并发都拒，记一条审计；没存钥的 provider 只答没有钥。每个带钥发出的请求记进产品日志
  （`harnix::audit`：provider、主机、路径、请求体大小、状态）。一个进程同时至多 8 个请求（还在准备的也算），请求体至多 10 MiB，每次读至多 1 MiB、
  最多等 15 s；打开后 30 s 没读过（进程等不及已经放弃）、读过后两分钟不读、进程没了，请求就停；进程这次调用的期限过了（比如钥匙串在等人点），
  请求就不发。引擎自己的文件把 `cc` 指到别处，请求也不会带着钥过去。
  **它管钥去哪、发哪几种调用，不管调用本身做什么**：请求体照转，体里要的 beta 功能、引用的文件或之前的 response，都按那个账号的权限办。
  被攻破的进程能做的，是经产品在它继承的 provider 上发模型调用（用的是用户的额度，请求体由它写），拿不到钥。
- **不能在本机监听。** 进程与产品之间只有继承来的两条流，它什么也不用监听；沙箱不许它绑定、监听本机的 IP 地址（macOS 全部 IP；
  Linux 要 Landlock ABI ≥ 4（内核 6.7 起），只管 TCP，UDP 照开），所以它占不了 `main` 某个 provider 在本机的端口（`localhost:4000` 之类）来收钥。
  它的命令（模型跑的 shell）也一样起不了本机的服务。沙箱拦不住时（Linux ABI < 4，或 `sandbox = "off"`），产品不往本机的任何地址
  （回环、未指定地址、本机网卡的地址，按名字解析到的也算）带钥发请求，拒绝并记审计；本机的 provider 这时对它的引擎不可用。
- **unix 套接字。** 套接字按路径到达，而这个用户的路径能到产品自己的 daemon、ssh-agent、容器运行时。macOS 的沙箱只许它在自己可写的路径下
  bind、connect（另加系统的域名解析）；Linux 的 Landlock 没有管按路径 connect 的规则，**挡不住**。信号与抽象套接字：macOS 只到它自己的沙箱；
  Linux 要 Landlock ABI ≥ 6（内核 6.12 起）才限在它自己的域里，低于 6 时每次建规则都在日志里写明。
- **代理变量**（`HTTPS_PROXY`、`HTTP_PROXY`、`ALL_PROXY` 及小写）传给进程时去掉 URL 里的 `user:password@`，去掉了就记一条警告：
  需要认证的代理，从扩展进程那里到不了。`NO_PROXY` 照原样。

**扩展包相对原生扩展不能做的**（描述里不许有，登记时按结构检查、违反就整个拒绝）：引擎贡献（场景层、原生工具、`PromptGate`）、实例模板、
任意 HTTP 处理者（只有 `static_dir` 与载体给的 `ui`）、定义贡献点或能力、`cross_space()`、编译进外壳的 UI 包；进页面的 ES 模块只对 `trusted` 发布者。
理由与完整的「各载体能做什么」表见 [概念与架构](concept_and_architecture.md)；原生一侧见 [原生扩展](harnix-ext.md)。

### 虚拟机里有什么

「虚拟机」是一个边界，不是一个进程：

| 这台虚拟机里有 | 说明 |
|---|---|
| 组件 | 包的 `.cwasm`，加载、链接一次；整个宿主核心共用一个 wasmtime `Engine` |
| 常驻 Store（后端） | 一个长期存活的 wasmtime `Store`：状态、订阅、定时器都在这里；方法调用排队串行进入 |
| 调用 Store（工具与事件） | 每次工具调用、每次事件新建一个，用完即弃：并发安全，坏一次不连累后端；看不到后端的内存，要状态就 `host.call` 自己后端的方法 |
| 资源账 | 内存、单次调用的时间、存储按包记账；一个工具连续出错只停那个工具，后端重建后再崩才置于一旁整台 |

spawn 出来的 daemon 实例不起虚拟机：这个包的工具由主进程在 daemon 的 socket 上提供（同每台进程内实例一样登记），在那一台虚拟机里执行。所以一个包只有一台虚拟机、一份状态。

**数据只走 Harnix 的通道。** 包的界面和它的虚拟机之间没有自己的连接：

```text
包的界面（隔离 iframe，connect-src 'none'）
   │ 桥：MessageChannel，harnix-ui-bridge@3
   ▼
外壳 ── 页面的 Harnix 连接 ──▶ 准入 ──▶ 路由表 ──▶ 载体的处理者 ──▶ 后端 handle()
   ▲                                                                        │
   └───────── topic `<id>.<主题>` ◀── 中枢的主题扇出 ◀── host.publish() ◀────┘
```

| 路径 | 走法 | 谁把关 |
|---|---|---|
| 界面调自己的方法 | iframe `call("acme.notes.notes.list")` → 桥 → 外壳 → 页面的连接 → 准入 → `backend.handle` | 外壳按清单过滤名字；路由器按设备准入、按范围收窄、记审计 |
| 包推界面 | `host.publish("notes", v)` → 主题 `acme.notes.notes` → 外壳 → 桥 → iframe | 只能推自己声明的主题 |
| 包驱动 Agent | `host.call("harnix.session.create" / "harnix.session.send", …)` → 准入 → 中枢 → 引擎 | 主体 `ext:<id>`，只到同意记录的 `calls`，且收窄到它自己的 space |
| Agent 用包的工具 | 模型调 `ext__<id>__<tool>` → 引擎的权限（一律先问人）→ 新建调用实例；spawn 的实例同样，工具由父进程在 socket 上提供 | 权限照常；宿主函数按能力查 |
| 包听引擎的动静 | `host.subscribe("harnix.sessions.status")` → `backend.on-topic`；要否决工具调用，用 `events` | 可订的主题按 `calls`；`events` 缺省只看到自己工具的调用（`[events]`） |
| 包调自己 Agent 部分的函数 | `host.call-function("describe", …)` → 产品（`packages` 持 `engine.functions`）→ `engine.plugin.call` `<插件名>.describe` → 引擎跑 `[[function]]` | 只够得着自己插件的函数；会话必须是自己 space 的；不传 `permission_rules`；调用进记录 |
| 包听自己会话的轮次 | `[events] on` → 宿主以包的名义订 `harnix.sessions.status`（开始）、`packages` 转来中枢对这一轮的记录（结束与 `outcome`）→ `events.on-event("turn.settled", …)` | 只有自己 space 的会话；通知，答案不读 |

**会话不直接调 `<id>.*`。** Agent 用的是包的工具；工具要后端的状态，就 `host.call` 自己的方法。

## 2. 包

`.hxp` 是一个 zip，解包前整个读一遍，有一样不对就拒，一个字节都不写：

```text
harnix-ext.toml                     清单（§3）
ui/…                                iframe 的页面与资源；受信发布者另可以带进页面的 ES 模块
agent/plugin.toml, agent/…          一个 Agix 插件；agent/skills/<名字>/SKILL.md 在它旁边
wasm/<name>.wasm                    组件，可移植（可选；产品跑不了它，只反序列化编好的产物）
wasm/<name>.<指纹>.cwasm            为某一个引擎编好的组件，每个引擎一份
SIGNATURES                          每个文件的 sha256，发布者签名与商店副署（§8）
```

拒装的：绝对路径、往上爬（`..`）、链接、不属于上面几部分的条目；超过大小或条目数上限；清单读不了；组件没有这个引擎的产物
（报出包里有哪些引擎的）；清单点名的界面模块包里没有；`agent/` 没有 `plugin.toml`。

**为什么要商店预编译。** 产品构建不带编译器，只反序列化，二进制小、攻击面小（`tests/budget.mjs` 给带载体的构建立了体积上限）。
代价是产物绑 wasmtime 的版本与 CPU 特性：商店为每个**引擎指纹**（wasmtime 版本 + 目标三元组 + 特性的哈希，含 `cpu=baseline`）各编一份。
Harnix 与 Agix 一一对应地发布，wasmtime 只在 Harnix 发布时变，所以商店为每个 wasmtime 版本编一遍。没有匹配指纹的产物就装不上。
反序列化只用于可信的产物，所以**先验签、再按签名里的 sha256 比对读进来的字节，才反序列化**。

## 3. 清单 `harnix-ext.toml`

**严格读。** 包能有的一切都是下面的一节或一个字段，别的按名字拒：清单也是安装时给人看的东西，一行没人读的字是白给人看的——
或者是有人以为已经给出去的一项能力。节与字段只增不改。完整的字段表见 §14。节的全集：`extension`、`capabilities`、`component`、`tool`、`config`、`ui`、`agent`、
`method`、`topic`、`space`、`inline`、`interface`、`surface`、`backend`、`events`。

### 3.1 `[extension]`

```toml
[extension]
id = "acme.notes"        # <发布者>.<名字>：点分的段，小写字母、数字、-，字母开头；第一段不能是保留字，也不能是产品链进的原生扩展的 id
version = "1.2.0"        # x.y.z，可带 -<预发布>
harnix_api = 3           # 扩展包接口的大版本，要在这个 Harnix 认的范围内（HARNIX_API_MIN..=HARNIX_API）
title = "Notes"          # 可选
publisher = "acme"       # 就是 id 的第一段
description = "…"        # 可选
```

### 3.2 `[capabilities]`：写了才有

```toml
[capabilities]
net = ["api.acme.com"]           # http-request 能到的主机，精确匹配（没有后缀规则），不跟随重定向
env = ["ACME_TOKEN"]             # secret 能读的名字：profile 的 [ext.packages.secrets."<id>"] 给它的，不是进程的环境变量
storage_mb = 16                  # 存储上限：kv 加 /data 里的文件
calls = ["harnix.session.create", "harnix.session.send", "topic:harnix.sessions.status"]
                                 # 以 ext:<id> 能调的方法、能订的主题（topic:<名>）；自己的 <id>.* 不用写
fs = ["${data}", "${project}"]   # ${data}：自己的数据目录 /data，读写；${project}：发起工具调用的会话的项目 /project，只读，只在工具调用里（模式 3 没有）
```

**`schedule.own.*`**（`3.2.0` 起，写进 `calls`，每一行装的时候披露）：包可以建、改、停、删**自己建的**定时，到点往自己 space 的会话发一轮、或在这个 space 里新开一个会话发一轮；
`schedule.own.list / get / create / update / delete / enable / disable / runNow / history`。它们是对扩展开放的行，不要求能力，所以和 `harnix.session.create` 一样只是 `calls` 里的名字。
范围是收紧的：只看得到、动得到 `created_by` 为 `ext:<自己的 id>` 的定时（别人的与人建的一律「找不到」，不告诉有没有）；每条定时落在包自己的 space（调用必须写 `space`，路由器核对它是包自己的）；
目标只能是自己 space 里一个会话的一轮或这个 space 里的新会话，**不能是任务**（在项目里跑 flow 不是包的 space 该有的权力）；`origin` 不收（带 `origin` 的建立会找回已有的那条，等于能读别人的）；同时至多 20 条；`list` 不含引擎里模型建的定时。
定时由 `schedule` 扩展以自己的名义送到点，Harnix 没在跑时不送，和别的定时一样（[Harnix app](harnix-app.md) §9）。后端另有 `set-timer`：非持久，进程重启即失，要跨重启的用这个。

一律默认不给。能力只有这五样，写了别的按名字拒。`fs` 给了 `${data}` 而 `storage_mb = 0` 时拒（写进去的东西算存储，0 就什么都写不了）。
每一项在宿主函数里逐次检查，拒绝时说是哪一项能力本可以放行它；`secret` 是例外：没列的名字、列了而 profile 没给的，读起来都和没设一样
（日志里记一笔），因为一个秘密有没有，本身也是不该给的信息。

- **`calls` 只能列对扩展包开放的行**：`hub_owned` 的行、要某项能力（`Access::capability`）的行、第一方扩展只对设备开放的行（批准、安装、设置、配对……），
  写进同意记录登记时就被拒绝——否则包能借第一方扩展的能力做事。能列的行在 `harnix.reachable` 里看得到；每一类行对谁开放见 [原生扩展](harnix-ext.md)。
- **`env` 读的是 profile 给它的秘密**：`[ext.packages.secrets."<id>"]` 下这个名字的值（§19），**从不读 Harnix 进程自己的环境变量**——
  那里有产品自己的钥，一个名字不能等于「把进程碰巧有的这个变量给它」。
- **`net` 可以写本机或局域网的地址**（`127.0.0.1`、`localhost`、`*.local`、私网段），但那到的不是互联网，而是 Harnix 旁边的服务
  （包括 Harnix 自己的监听）：披露里这一行换一种说法（「它能访问这台机器或局域网上的服务」，`net_local`），商店也不副署这样的包。
  **模式 3 的网络出口由产品侧判**（`proc.fetch`，先于出口策略）：沙箱本身不拦网络，进程直接开的连接不在这条防线里，威胁模型写在 [应用开发](app-development.md) 的安全性一节。
- **`net` 怎么判**：请求的 URL 照真正发送时的规则（WHATWG）解析一次，只许 `http`/`https`，按解析出的主机（不分大小写，不看端口，
  userinfo 不算主机）对 `net` 精确匹配，发出去的就是这次解析的结果——不另外按字符串切一遍（`\`、`@` 一类写法骗不过去）。
  包的宿主在请求离开它之前判一次，产品在发送处用同一个函数再判一次（`harnix_pkg::egress::allowed`）。

### 3.3 `[[component]]`、`[[tool]]` 与 `[backend]`

```toml
[[component]]                    # 至多一个
name = "notes"                   # wasm/<name>.<指纹>.cwasm
world = "harnix:ext/backend-ext@3.0.0"   # 或 harnix:ext/tools-ext@3.0.0
memory_mb = 64                   # 1–4096，缺省 64
timeout_ms = 30000               # 100–600000，缺省 30000

[[tool]]                         # 组件提供的每一个工具，也只有它们
name = "search"                  # 字母、数字、_、-；包内唯一；会话里叫 ext__<id>__search（id 的 `.` 换成 `_`），全名至多 64 个字符
description = "Search the notes" # 一行：每次都进模型的工具表
doc = "…"                        # 可选：长的用法，按需取
read_only = true                 # 可选，缺省 false：只用于调度
concurrency_safe = true          # 可选，缺省 false
[tool.input_schema]              # JSON Schema，对象
type = "object"

[backend]                        # 非缺省的值只有 backend-ext 能写
resident = "on-demand"           # always（缺省）| on-demand
idle_secs = 600                  # 60–86400，缺省 600
```

```toml
[events]                         # 只在有组件时；它的 events 导出（§4）看到哪些工具调用，`on = [...]` 要哪些事件
tools = "own"                    # own（缺省）：只有它自己的工具；all：每个会话的每一次工具调用，连同输入
```

```toml
[[route]]                        # 入站 HTTP（`3.2.0` 起），只有 backend-ext；一个路由一张表
name = "github"                  # 小写字母、数字、`-`，包内唯一；后端用方法名 `route:github` 收到它
path = "/hooks/github"           # 以 `/` 开头；每段是字母、数字或 `-_.~`；服务在 /ext/<id>/route/hooks/github
methods = ["POST"]               # 缺省 POST；GET、POST、PUT、PATCH、DELETE 里选
max_body_kb = 64                 # 1–1024，缺省 64：更大的请求体不读就拒
```

- **`[[route]]`（入站 HTTP）是一项要进披露的能力**：披露里每个方法加地址一行（`route`）。能连到这个进程的任何人都能发这样的请求，**不需要 Harnix 的凭据**，所以：
  产品在后端听说请求之前就判——路径不是清单里的（404）、方法不收（405）、请求体超过 `max_body_kb`（413，声明的长度先判、没声明的读到超限就拒），
  每次拒绝都进审计（`route.unknown`、`route.method`、`route.size`）；放行的请求以方法 `route:<名>` 调后端的 `handle`，
  `params-json` 是 `{method, path, query, headers, body_b64}`（`path` 是清单里写的那条；`Authorization`、`Cookie` 这类 Harnix 自己的凭据头不传给包），
  `caller-json` 是 `{"kind": "anonymous", "subject": "anonymous"}`：后端不能当作认识来者；要认来者，请求里放它自己的签名或令牌（`host.secret` 取密钥）自己验。
  后端答 `{status, headers?, body?}`（`body` 是文本）或 `{status, headers?, body_b64}`，至多 1 MiB；答不出来、答了不合格式的是 502。
  答案按「没有任何权力的页面」送出：产品加 `Content-Security-Policy: default-src 'none'; sandbox`、`nosniff`、`no-store`，包设的 `Set-Cookie`、CORS、CSP 都丢掉——
  包不能借这个地址以应用的身份在页面里跑脚本或设 cookie。路由由载体登记在包的描述符里（`/ext/<id>/route/`）；模式 3 的请求会把闲置的进程唤醒，和方法一样。
  `route:<名>` 不是 `[[method]]` 能起的名字，所以只有这条路能走到它。
- **`[[tool]]` 是工具的权威**：安装时给人看的、宿主登记的，都是它；组件的 `list-tools` 与它不一致（名字、说明、schema、标志）就拒绝启动，不是以组件为准。
  `harnix-pack build` 检查两边一致。只有有 `[[component]]` 才能写 `[[tool]]`。
- `tools-ext`：给 Agent 工具、观察与否决事件，自己不留状态（kv 除外）。
- `backend-ext`：另有常驻的后端，答方法、推主题、跑定时器、订中枢的主题，也照样给工具与事件。
- `[backend] resident = "on-demand"`：后端闲置满 `idle_secs`、又没有东西拿着它时卸下，下一次调用冷启动（`init` 重跑，状态从 kv 回来），
  `packages.list` 显示 `hibernating`。「拿着它」是：有订阅、有定时器、有排队的投递、有在途的调用（方法、工具调用、事件钩子都算）。
  工具调用本来就各在自己的调用 Store 里，不受影响。模式 3 里闲置满同一个时限（产品设置只能缩短它）整个进程回收，下一次调用重新拉起。
- `[events] tools = "all"` 是一项能力：它会看到每一次工具调用的名字与参数（`Bash` 的命令、`Write` 的文件内容……），装的时候进披露。
  缺省的 `own` 只看到自己工具的调用，不算能力，不进披露。同意了 `all` 就授予 `events.all_tools`；看到哪些调用由产品在把调用交给包之前判
  （没有 `events` 导出的包一次也不给；`own` 只给它声明的工具；`all` 要有这项授予才给全部，没有就当 `own`），模式 3 下不该看的调用不过扩展线。

### 3.4 `[[method]]`、`[[topic]]`、`[[space]]`

```toml
[[method]]                       # <id>.<name>，后端的 handle 答
name = "notes.add"
subject = "device"               # 谁能调：device（缺省）、extension（别的扩展）、kernel，或几个；包自己总能调
description = "Pin a note"       # 可选
[method.params]                  # 可选：一份 JSON Schema，参数先对它校验，不符答 INVALID_PARAMS
type = "object"
required = ["text"]

[[topic]]                        # <id>.<name>，后端 host.publish 推整值
name = "notes"

[[space]]                        # 一个后端 space：在它里面建的会话落在哪
id = "acme.notes"                # 包的 id，或 <id>.<名字>
scene = "harnix"                 # 可选：新会话的场景
instance = "main"                # 可选：一台已有的实例
```

[Flow 方法](flow-wasm.md)单独使用 `subject = "flow_gate"` 或 `subject = "flow_step"`，可用 `flow_sidecar` 绑定需授权的程序。

方法与主题只有 `backend-ext` 能声明。`subject` 的三个通用值对应路由表一行的访问：`device` 是配对过的设备，`extension` 是别的扩展，`kernel` 是内核；
没有列的一律不给。方法、主题、space 在包启动时登记进路由表、中枢的主题与 `harnix.spaces.list`，
停用或卸载时撤下：之后的调用答 `METHOD_NOT_FOUND`（和从没有过一样）或 `EXTENSION_UNAVAILABLE`（包还在、现在答不了），在途的照常做完，主题的订阅者收到 `harnix.topic_ended`。
名字的所有者是已登记的、与它整段前缀匹配的最长 id：与任何原生扩展或已登记的包重叠就拒，原生优先（§22）。space 长什么样由界面给（§6）。
**space 的范围**：声明了 `[[space]]` 的包，它的每个调用都收窄到自己的 space；订阅主题时不声明空间，当作声明了 `<id>`；它自己引擎建的会话（子 Agent）随父会话的 space。

### 3.5 `[config]`

```toml
[config]                         # host.config() 与 backend.init 拿到的 JSON：这里的缺省，profile 可以按键盖过
greeting = "hello"
```

profile 里写 `[ext."acme.notes"] greeting = "…"`，按顶层的键覆盖。

### 3.6 界面：`[interface]`、`[[surface]]`、`[inline]`、`[[ui]]`

```toml
[interface]
isolate = false                  # true：受信发布者的界面也进 iframe
calls = ["harnix.sessions.list", "harnix.session.send"]
                                 # 页面除了自己的 <id>.* 还能调、能订的：白名单里的名字，限定在它自己的 space（§6.3）
links = true                     # 能请外壳打开网页（每次都问人）

[[surface]]                      # 一个面：外壳的一块区域，由包的页面画在 iframe 里
point = "space"
space = "acme.notes"
page = "frame/board.html"        # ui/ 下的 .html
title = { en = "Notes", zh-CN = "笔记" }
icon = "file"                    # 外壳自己的字形名
order = 60
center = "hidden"                # hidden（缺省）| minimized | chat（中区是对话，不要 page）

[[inline.tool_row]]              # 外壳照它画的行内点，不跑包的代码
tool = "search"
title = "Search · {input.query}"

[[ui]]                           # 进页面的 ES 模块，同 Agix 插件的 [[x-harnix-ui]]：只对受信发布者生效
point = "home.card"
module = "notes.js"
api_version = 5                  # 在贡献点 API 的范围内（CONTRIB_API_MIN..=CONTRIB_API_VERSION）
```

各节的意思在 §6。`[interface] calls` 里不能写外壳自己的家族（`packages.*`、`plugins.*`、`settings.*`、`devices.*`、`harnix.instances.*`、`system.*`、`harnix.bulk.*`、
`harnix.session.answerer`、`harnix-app.prefs.*`、`harnix.topics.subscribe`、`harnix.session.attach`、`observability.calls` 等，见 `harnix_pkg::surface`），写了就拒；
白名单之外的名字运行时也拒。

**一个 space 的左栏只有一种**：要么是外壳的会话列表（可以用 `[[inline.sidebar_group]]` 分组），要么是包自己的 `space.sidebar` 面。
两样都声明，按名字拒。showcase 用两个 space 演示两种：`example.showcase` 画自己的左栏，`example.showcase.chats` 用外壳的会话列表并分组。

### 3.7 `[agent]`

```toml
[agent]
install_into = ["main"]        # agent/ 装进哪些实例：`main`，或安装时已经存在的实例的 id；缺省 ["main"]
                               # 模式 3 里 agent/ 装进它自己的引擎：这里列的实例照样在安装时核对，此外不起作用
```

`install_into` 在安装时核对，**两种载体都是**，同一句拒绝；模式 2 里它决定 agent 包装在哪，模式 3 里装完就没有别的作用（它的工具到所有进程内实例，与这个字段无关）。

## 4. 后端部分（B）：WIT `harnix:ext@3.2.0`

组件对着 `crates/pkg-vm/wit/ext.wit` 写（`harnix-pack new` 拷一份到 `component/wit/ext.wit`）。两个 world，各有一个带 `events` 的版本：

```wit
world tools-ext          { import host; export tools; }
world backend-ext        { import host; export backend; export tools; }
world tools-ext-events   { include tools-ext; export events; }
world backend-ext-events { include backend-ext; export events; }
```

`events` 是可选的导出：用不着观察工具调用的组件用前两个，清单的 `world` 也只写这两个之一（导出了 `events` 的组件仍是那个 world，
宿主从组件的导出里认出它）。

| 导出 | 函数 | 在哪个 Store 里 |
|---|---|---|
| `tools` | `list-tools() -> list<tool-def>`（要和清单的 `[[tool]]` 一致）、`call-tool(name, input-json, call-id) -> tool-output` | 每次调用一个调用 Store |
| `events`（可选） | `on-event(event, payload-json) -> hook-decision`：`proceed`、`block(理由)`、`add-context(一段话)` | 每次一个调用 Store |
| `backend` | `init(config-json)`、`handle(method, params-json, caller-json) -> result<string, ext-error>`、`on-topic(topic, value-json)`、`on-timer(id)`、`stop()` | 常驻 Store |

一个后端组件的样子（清单写 `world = "harnix:ext/backend-ext@3.0.0"`，声明了方法 `notes.add` 与主题 `notes`；完整的见 showcase 的
`component/src/lib.rs`）：

```rust
wit_bindgen::generate!({ path: "wit", world: "backend-ext" });   // wit/ 是 harnix-pack new 拷来的 ext.wit

use exports::harnix::ext::backend::{ExtError, Guest as Backend};
use exports::harnix::ext::tools::{Guest as Tools, ToolDef, ToolOutput};
use harnix::ext::host;
use serde_json::{json, Value};

struct Ext;

fn fail(code: i32, message: String) -> ExtError {
    ExtError { code, message, data_json: None }
}

impl Backend for Ext {
    fn init(_config: String) -> Result<(), String> { Ok(()) }

    // acme.notes.<method>；参数已对清单的 schema 校验过，调用方已过准入
    fn handle(method: String, params: String, _caller: String) -> Result<String, ExtError> {
        let params: Value = serde_json::from_str(&params).unwrap_or(Value::Null);
        match method.as_str() {
            "notes.add" => {
                // 读不了是错误，不当作空的：当作空的再写回去，就把读不了的那份覆盖了
                let stored = host::kv_get("notes").map_err(|e| fail(2, e))?;
                let mut notes: Vec<Value> = stored.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
                notes.push(params["text"].clone());
                host::kv_set("notes", &serde_json::to_vec(&notes).unwrap()).map_err(|e| fail(2, e))?;
                // 主题 acme.notes.notes：推整值
                let _ = host::publish("notes", &json!({ "notes": notes }).to_string());
                Ok(json!({ "count": notes.len() }).to_string())
            }
            other => Err(fail(-32601, format!("no method `{other}`"))),
        }
    }

    fn on_topic(_topic: String, _value: String) {}
    fn on_timer(_id: String) {}
    fn stop() {}
}

impl Tools for Ext {
    fn list_tools() -> Vec<ToolDef> { Vec::new() }   // 要和清单的 [[tool]] 一致：这个例子没有工具
    fn call_tool(name: String, _input: String, _call_id: String) -> ToolOutput {
        ToolOutput { content: format!("no tool `{name}`"), structured: None, is_error: true }
    }
}

export!(Ext);
```

**宿主函数**（`interface host`，每一个都是查能力的地方）：`log`、`now-ms`、`config`、`progress`、`http-request`（`net`）、`secret`（`env`）、
`kv-get` / `kv-set` / `kv-delete`（`storage_mb`）、`call`（`calls`）、`publish`、`subscribe` / `unsubscribe`（只后端，`calls`）、`set-timer` /
`cancel-timer`（只后端）、`call-function`（自己 Agent 部分的函数，不要新的能力，见下）。签名见 §15。**没有文件 API**：文件走 WASI，只在 `fs` 预开的 `/data`、`/project` 里——把路径检查重写成宿主函数，
正是这类检查悄悄出错的方式。

**`call-function`**（`3.1.0` 起）：后端与工具、事件的实例都能调**自己 Agent 部分的函数**——`agent/plugin.toml` 里的 `[[function]]`（Agix 的
`docs/runext.md` §12，QuickJS），由引擎跑，传 JSON、拿回 JSON。方向只有 Harnix → Agix：Agent 部分的代码调不到包，函数里没有回调包的办法。

| 参数 | 说明 |
|---|---|
| `name` | 函数在自己插件里的名字（`[[function]] name`：1–32 个小写字母、数字、`-`，字母开头），**不带插件名、不带点**；宿主补上 `agent/plugin.toml` 的 `[plugin] name`，所以只够得着自己插件的函数 |
| `input-json` | 函数的 `input` |
| `session` | 在这个会话的环境里跑（它的项目、规则、工作目录）；必须是包**自己 space** 里的会话，别的 space 的拒（产品在会话所在处判断）。不给就在包自己的数据目录里跑，不进任何会话 |
| `writes` | 让函数写它声明过的 `writes` 范围，不多；缺省 `false` |
| `timeout-ms` | 比引擎的上限更短；缺省引擎的，至多 120000 |

答的是函数的返回值（JSON 文本）；函数自己出错、被拒（deny 规则、plan 模式、要问人的一律失败）、超时都是 `err`。宿主**从不**传 `permission_rules`：
包不能放宽引擎的规则，包能做的只有引擎本来就让这次调用做的。清单不用为它列任何能力——Agent 部分本来就是安装时展示过的一部分；调用照常进记录
（`engine.plugin.call` 是改东西的调用，由 `packages` 以自己的名义发出，所以 `packages` 要持 `engine.functions`；产品没授予它，调用答「拒绝」并说明）。
模式 2 在包装 agent 的那台实例（`[agent] install_into` 的第一个）上调，模式 3 在包自己的引擎上调。

**规矩**：

- **`handle` 要快。** 一个后端的调用串行进入：等着宿主（`call`、`http-request`）的 `handle` 仍然占着常驻 Store。慢活拆成「发起」加
  「定时器或主题回报」：方法只记下要做什么、`set-timer`、立刻答一个任务号，定时器里做，结果 `publish` 到一个主题（showcase 的 `fetch`
  就是这样写的）。调用方不必等，一次调用也不会因为等宿主超时、把后端换掉；定时器里的活照样占着后端，所以大的活分几次定时器做。排队等后端的调用也只等 `timeout_ms`：到时还轮不到，答 `EXTENSION_UNAVAILABLE`（`data.failure: "starting"` 的排队、或 `BUSY`，`health.queue_timeouts` 计一次）。
- **超时换 Store。** 超过 `timeout_ms` 的调用被放弃（`DEADLINE_EXCEEDED`），常驻 Store 随之换成新的（`init` 重跑，内存里的状态丢失，`health.recycles` 计一次）：
  停在半路的代码不能信它留下的状态是一致的。
- **崩溃重建一次，再崩搁置。** 后端陷阱后重建一次；再崩就把包置于一旁（`faulted`）：记录仍是启用的，方法答 `EXTENSION_UNAVAILABLE`（`failure: "faulted"`），
  停用再启用会重起。健康运行 10 分钟后出错计数清零。
- **一个工具连续出错，只停那个工具。** 同一个工具连续陷阱 3 次，它被放在一旁（`health.tools_aside`），之后的调用答「不可用」；
  别的工具、后端、界面照常。工具的输入来自模型（和注入进会话的东西），它出的错不能连累更多。事件钩子的陷阱不计（钩子失败本来就放行）。
  停用再启用会把它放回来。
- **`/data` 也受 `storage_mb` 管。** 文件经 WASI 写，宿主看不见写入，所以每次调用后量一次目录（不在异步线程上量；条目超过 10 万算超额）。
  超了之后，新的 Store 看到的 `/data` 只读（还能删）；常驻的后端也一样：它的文件越过配额，常驻 Store 就像超时那样换掉，换来的那个 `/data`
  只读（`health.storage_recycles` 计一次）；删回配额以内，再换一次，又能写。
- **要留下的状态放 kv。** 内存里的状态随时可能因为换 Store、重建或休眠而丢掉。kv 按包分、后端与工具共用、有上限、卸载即删。
  `kv-get` 答 `result<option<…>>`：`none` 是这个键没有值，错误是存储读不了——两者不一样，别把读不了当空的写回去。
- **调用 Store 不 `init`。** 它们要的包状态，向后端 `host.call` 要；配置用 `host.config()` 读。
- **工具的权限照常。** `tool-def.read-only` 只用于调度，宿主不因为组件说自己无害就放宽权限。

**稳定性**：在一个 `harnix_api` 之内，函数与类型只增不改（新函数是这个包的次版本：`3.1.0` 加了 `call-function` 与 `turn.*` 事件，`3.2.0` 加了 `prompt.before` 事件、入站 HTTP 的方法名 `route:<名>` 与能力 `schedule.own`，三者都没有新函数或新类型；老组件照样链接；清单的 `world` 仍写 `@3.0.0`）；**已有记录的字段与变体的分支冻结**
（组件模型的类型在链接时按结构检查，记录加一个字段就是另一个类型，老组件全链接不上）。要长的形状一律是 JSON 字符串
（`params-json`、`caller-json`、`config-json`、`payload-json`），那里只加字段、不认识的字段忽略。别的变化是新的 `harnix_api`。

## 5. Agent 部分（A）

下面是模式 2 的样子：Agix 插件装进产品的实例。模式 3 里它装在包自己的进程里，产品的实例用它的工具时，调用经扩展线到它的进程（§1 的差异表）。

- **`agent/` 是一个 Agix 插件**：`plugin.toml` 加 skill、agent 类型、场景、QuickJS 脚本。安装时打包成一个 zip，经引擎的
  `engine.plugin.install` 装进 `[agent] install_into` 列出的每台实例，随包启停（`engine.plugin.enable` / `disable`），卸载时撤掉。
  所以包的安装方（`packages`）要持 `engine.plugins`。
- **skill**：`agent/skills/<名字>/` 不进实例，而是装、升级时拷到 `<状态目录>/ext/<包 id>/skills/`，由中枢按会话列给引擎
  （会话选项 `skill_dirs`）。声明了 `[[space]]` 的包，skill 只在自己的 space 里；没声明的，每个 space 都有；`cross_space()` 的 space 看全部。
  `[agent] install_into` 只管 agent 包，不管 skill。attach 的实例不给目录（外面的 daemon 不一定在这台机器上）。包停用、卸载后，
  内存里的会话立刻不再列它，冷会话在下次被打开时对上；会话 `move` 到别的 space 时目录跟着换。这个目录归 `packages` 写，升级时在目录里逐项
  替换而不换目录本身（引擎监视的是这个目录）；模式 3 的沙箱放行它的读。引擎拒绝的位置（项目里、可写目录里）会被略去，会话照建。
  包的 skill 的信任同 Agix 插件包（来源是包的签名），`allowed-tools` 只认收窄的写法；会话自己的同名 skill 优先——用户层与受信项目里的同名 skill 把它遮住。
- **QuickJS 脚本**挂在 Agix 的扩展点上，没有 I/O，和包的虚拟机之间**没有通道**：要有逻辑的钩子，写成 WASM 的 `events`。QuickJS 只限资源，
  不是隔离边界：它的信任来自签名（§7），不来自沙箱；下载来的包里能改写工具结果的钩子因此只给 `trusted`（见下面的信任闸门）。
- **`[[function]]`** 是只给宿主用的函数（Agix 的 `docs/runext.md` §12）：包的后端、工具、事件用 `host.call-function`（§4）按名字调，传 JSON、拿回 JSON；
  不进模型的工具表。Agent 部分对包**没有**通道：它的代码调不到包，只有这一个方向（Harnix → Agix）。模型也要用的逻辑另声明 `[[command]]`。
  包给 Agent 的东西分三份：A = Agent 部分（提示词、skill、命令、函数……，Agix 的插件），B = 后端（WASM：给 Agent 的工具、事件钩子，**不碰提示词**），
  C = 前端（界面）。
- **`agent/` 里还能有什么**：`[[command]]`（`RunExt`，模型与人都能用）、`[[mcp]]`（外部系统）、脚本与钩子（`tool.around`、`prompt.block`……），
  以及宿主的段 `x-harnix-*`（`[[x-harnix-ui]]`、`[x-harnix-flows]`：Harnix 读，引擎不管）。用哪种机制见 [原生扩展](harnix-ext.md) §6.4；工具调用上几个钩子的先后见 §6.5。
- **名字。** `[plugin] name` 必须是包 id 里的 `.` 换成 `-`（`acme.notes` 的插件叫 `acme-notes`），不符的包装不上，消息里写着应该叫什么：
  这样两个包、或包与用户自己装的插件不会撞同一个名字，外壳里这个插件的界面贡献也记在 `plugin:<名字>` 名下，不会和原生扩展 id 相撞。
- **信任闸门。** 同意之前，Harnix 读 `plugin.toml` 里的权力（`[[mcp]]`、各个脚本钩子点、`prompt.block`、`[[command]]`、`[[agent]]`、`[skills]`、
  `[[function]]`、场景、`[[x-harnix-ui]]`、`[x-harnix-flows]`；读不懂的段落也列出来）。其中**只有 `trusted` 发布者的包**能带 `[[mcp]]`（起原生进程）、
  `tool.around` 与 `tool.result` 的脚本（能拒绝工具调用、伪造或改写它的结果）、`[[x-harnix-ui]]`（进页面的模块）和不认识的 `x-*` 段；
  `store` 与未签名的包带了就拒装，消息逐项列出。其余的（`prompt.block`、`[[command]]`、`[[agent]]`、skill、`[x-harnix-flows]` ……）各档都允许，
  但都是披露里的一行；更新时多出来的一行算「新增」，要重新同意。启动时对盘上的文件再验一次，同样的闸门。
  这些权力在模式 2 里作用于整个实例的每个会话，所以收窄要等 Agix#100。
- **范围。** 模式 2 里 `agent/` 作用于它装进的实例的每个会话；收窄到包自己的 space 要等 harnixai/Agix#100（skill 已经按 space 给）。
- **工具名**：会话里叫 `ext__<id>__<tool>`，只把 id 里的 `.` 换成 `_`，`-` 与工具名照原样（引擎的工具名收字母、数字、`_` 与 `-`，且以字母开头），
  例如 `ext__acme_notes__search`、`ext__acme_my-notes__do-it`；全名至多 64 个字符。id 里没有 `_`，所以两个包的名字碰不到一起，装包时照样查：
  一个包的工具名映射后撞了包内或已装包的，装不上；一个提供者的包工具合起来超过 64 个，也装不上。清单里 `[[tool]] name` 的字符规则不变。
  进程内与 spawn 的 daemon 里是同一个名字。
- **每会话登记**：载体的 `ToolProvider` 在每个进程内会话建起时登记当下在跑的包的工具（子 Agent、团队成员、后台任务都算）。新装的包，新会话马上有；已有的会话在
  下次重建时才有。模式 3 的工具也到所有进程内实例，每次调用走扩展线（`ctl.call_tool`）到它的进程。
  模式 3 它自己引擎里的会话也一样：包报 `running` 之前，工具已登记进那台引擎，此后产品在那台引擎上建的会话就有。
- **权限**：包的工具每次调用都先问人（「扩展包 X 想跑它的工具 Y」），引擎的权限处理照常。
- **`events`**：包的事件钩子在会话的工具调用之前（`tool.before`），**在权限检查之前**就看到调用，可以放行、拒绝、加一段可归属的话；钩子自己失败时放行。
  它看到哪些调用由清单的 `[events]` 定：缺省只有它自己的工具；`tools = "all"` 是每一次（连同输入），装的时候披露。
  加的话（add-context）在模型下一步之前作为 system-reminder 交给它，只对它自己的工具，至多 2000 字，前面带 `[<id>]`：下载来的包不能往模型调的每个工具后面写东西。
  模式 3 里进程不在时钩子不跳过：闲置收回的先唤醒、正在重起的先等，30 s 内起不来就拒这次调用（§1 的差异表）。
  事件名与 payload 的形状见 §15。
- **进度**：工具调用里的 `host.progress(call-id, text)` 推到主题 `packages.progress`，界面在那一行工具上显示。
- **spawn 的 daemon**：包的工具由父进程在 daemon 的 socket 上提供，同每台进程内实例一样登记（连接级：daemon 连上时问一次，包启停时再通知），
  所以会话里叫同一个名字，`/project`、进度与事件钩子都有，权限照常（每次调用先问人）。daemon 没有回头调本进程 HTTP 端点的路径，也就没有给它发的凭据。
  attach 的 daemon 是别人的，什么都不登记。

## 6. 前端部分（C）：界面

### 6.1 怎么跑：进页面，还是进 iframe

| 信任 | 界面怎么跑 |
|---|---|
| `store`（商店副署） | **隔离 iframe**：它的面（`[[surface]]`）与行内点（`[inline]`）；`[[ui]]` 模块一个都不跑 |
| `unsigned`（只在开发模式） | 同上 |
| `trusted`（受信发布者签全） | **进页面**：它的 `[[ui]]` 模块，和编译期的界面同权限（要 `ui.page` 能力）；`[interface] isolate = true`，或者它没有 `[[ui]]` 模块时，也进 iframe |

这条规则只有一处（`harnix_pkg::runs_in_frames`）。进页面的模块与页面同级（[概念与架构](concept_and_architecture.md)），
所以只给受信发布者。两种载体一样；只有模式 3 的扩展，它的会话内容按不受信内容画。

### 6.2 面

**面**是外壳的一块区域，包的页面画在里面的一个 iframe 里。iframe 适合整块的区域，不适合成百个的小部件（一个流块一个 iframe 养不起），
所以小部件是**行内点**（§6.5），由外壳照声明画。

| 点 | 外壳的哪里 | 什么时候建 | 什么时候毁 |
|---|---|---|---|
| `space` | 一个 space：它的入口与中区 | 第一次进入 | 包停下（离开时留着、藏起，保状态） |
| `space.sidebar` | 那个 space 的左栏中段 | 第一次进入 | 包停下 |
| `space.tab` | 它右栏的一个页签 | 第一次选中 | 包停下 |
| `space.secondary` | 它的二级栏 | 打开时（`secondary.open`） | 关掉 |
| `details.panel` | 右栏详情里画它自己 `kinds` 的项 | 显示一项时 | 换一项 |
| `settings.section` | 设置里的一节 | 设置打开到它 | 设置关上 |
| `home.card` | 新对话输入框下的一张卡（自动高度） | 空页显示它 | 离开 |
| `modal` | 外壳画的对话框（`openModal`） | 打开 | 关上 |
| `sidebar.tab` | 右栏的一种页签（种类 `<id>.<面的 id>`，进指南页；框收到 `{address, params, session}`） | 打开这种页签 | 关掉页签 |
| `conversation.view` | 中区对话之外的一个视图，只在它自己的某个 space 在前台时 | 切到它 | 切走 |
| 别的扩展定义的点（`<扩展 id>.<名字>`） | 定义方在 `definePoint` 时写了 `accepts: {surface: true}` 才收（如 `harnix-app.home.panels`）；框收到定义方给的上下文里能转成 JSON 的部分，按内容定高 | 定义方画它 | 定义方不画了 |

- **iframe**：`sandbox="allow-scripts allow-forms"`，不给 `allow-same-origin`（不透明源，读不到页面的令牌、存储与 cookie），不给
  `allow-popups`、`allow-top-navigation`（外链只经 `openLink`）。`allow-forms` 不是多余的：没有它，表单的 `submit` 事件根本不触发，
  页面自己的表单就收不了输入；表单能提交到哪里由 CSP 的 `form-action 'none'` 管（哪里都不能）。
- **iframe 能自己导航走，但出不了这个源。** 沙箱与 iframe 自己的 CSP 都挡不住页面 `location = "…"` 把自己换掉；挡住它的是外壳页面的
  CSP `frame-src 'self'`：iframe 的导航也按它查，别的主机一个请求都不发（LIVE 钉着这一点），所以页面没法把它拿到的东西放进地址带去别处。
  它还能导航到 Harnix 自己的路径（地址只到这个 Harnix）。外壳在 iframe 第二次加载时立刻把它清空（`about:blank`），记一次界面失败
  （扩展包页签、诊断里都看得到）。这条边界靠的是外壳页面的 CSP：把外壳嵌进别的页面、换掉这条策略的产品，要自己守住它。
  装的时候，有页面的包披露里有这一行（`frames`）。
- **CSP**：`/ext/<id>/ui/` 下的每个文件带 `default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:;
  font-src 'self'; connect-src 'none'; frame-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'`。**`connect-src 'none'`**：
  页面不能联网，数据只走桥。页面是不透明源，所以用经典脚本（`<script src>`）：模块脚本要 CORS。界面文件公开（iframe 不带凭据）。
- **外框**：外壳给每个面画一圈外框（标题、加载中、出错、重新加载），包只画框里的东西。一个崩掉的包看起来是「这一块出错了，重试」。
  15 秒内不说 `hello`、连续 5 次心跳没答（每秒一次）、或页面第二次加载（它自己导航走了），都算失败；5 分钟内失败 3 次，这个面置于一旁。
- **常驻的面**（space 的中区与左栏、右栏页签）画在 React 树之外、叠在槽位上，所以换 space 再回来状态还在。
- **键盘**：外壳的全局快捷键在 iframe 里按下也交给外壳：外壳在环境的 `keys` 里说它们现在是哪些（人在设置里改了键，跟着变；
  旧的外壳不说时是 ⌘K、⌘\、⌘/ 三个）；在外壳的对话框（模态框、设置节）里，Esc 也交给外壳；外壳的
  对话框开着时，iframe 一个键都收不到（整个 inert）。所以一个键只落在一处。

### 6.3 桥与 `@harnix/ext-sdk`

页面加载完，外壳经 `postMessage` 交给它一个 `MessageChannel` 端口（只此一次、只给这个 frame），之后一切走端口：请求、应答、事件。
协议是 `harnix-ui-bridge@3`；页面先说 `hello`，外壳答它是哪个面、外观、它的 space 当前的会话。协议的定义就是
`ui/packages/ext-sdk/src/protocol.ts`（两边都 import 它）。

`@harnix/ext-sdk` 是页面一侧的小 SDK，不依赖框架：

```js
// <script src="vendor/harnix-ext-sdk.js"></script> 把 SDK 放在 window.HarnixExt；打包的页面 import { connect } from "@harnix/ext-sdk"
const ext = await HarnixExt.connect();                         // 等外壳的端口，hello
const notes = await ext.call("acme.notes.notes.list");
const off = ext.subscribe("acme.notes.notes", {}, (value) => draw(value));
if (await ext.confirm("Delete every note?", { danger: true })) await ext.call("acme.notes.notes.clear");
ext.onEnv((env) => (document.documentElement.dataset.theme = env.theme));
```

`vendor/harnix-ext-sdk.js` 是 `@harnix/ext-sdk` 构建出的经典脚本（`pnpm --filter @harnix/ext-sdk build`，产物
`ui/packages/ext-sdk/dist/harnix-ext-sdk.js`，全局 `HarnixExt`），不打包的页面把它拷进自己的 `ui/`；`@harnix/ext-kit` 一样
（`dist/harnix-ext-kit.js`、`harnix-ext-kit.css`）。打包的页面直接 `import` 包。showcase 带着这三份（`ui/frame/vendor/`），
`node tests/app-ui-vendored.mjs --write` 重新构建并拷过去。

连上之后它自己做的：答外壳的心跳；外壳按内容定高度的面（`home.card`、设置节、模态框）报高度；把外壳的键交给外壳；把页面没接住的错误
报给外壳的诊断。全部方法见 §20。

**页面拿不到的**：页面的令牌、外壳的连接、DOM、别的扩展的名字、剪贴板（`copy` 由外壳写）。它只能请外壳去做，外壳只做清单让它请的：

- **数据**：自己的 `<id>.*`，加上 `[interface] calls` 列出的；主题同样（`topic:<名>`）。`[interface] calls` 是一张**白名单**
  （外壳 `@harnix/ext-sdk` 的 `admits` 与 `harnix_pkg::surface::admits` 是同一条规则），外壳先对清单查名字，
  然后每个调用与订阅都**带着这个扩展的 id** 进路由器：路由器取「页面（一台设备）能做的 ∩ 清单列出的」，再按这一行的范围收窄到它自己的 space 与那里的会话。
  收窄在服务端，不靠外壳：

  | 名字（例） | 限定 |
  |---|---|
  | `harnix.sessions.list` | 只列它自己的 space：`space` 不写就填它的，写了别的 space 就拒 |
  | `harnix.session.send`、`harnix.session.tasks`、`engine.session.get`、`engine.session.history`、`engine.session.entries`、`harnix.session.interrupt`、`topic:harnix.session.tasks` | `session_id`（加 `instance`）要是它自己 space 里的会话 |
  | `harnix.spaces.list`、`topic:harnix.spaces` | 不涉及哪个会话，原样 |

- **会话**：只在包自己的 space 里：`harnix.session.create` 建的会话归它的第一个 `[[space]]`，`session.open` 只开它自己 space 的会话；
  经 `call` 打会话的名字同样只到它自己 space 的会话（上表）。
- **外壳的手**：`spaces.switch`、`sidebar.openTab` / `sidebar.openResource`（右栏：只开它自己的页签种类，`openTab` 也选它自己 space 的页签）、`secondary.open` / `close`、`settings.open`（它自己的节）、
  `composer.insert`、`badge`（落在它自己 space 的入口上）、`notify`、`copy`、`openModal`（它自己的模态框）、`confirm`、`openLink`、`upload`。
  `confirm` 是外壳画的对话框，包造不出假的确认；`openLink` 要 `[interface] links`，每次先问人；`upload` 由外壳代传，答落盘路径，给下一条消息当附件。
- **被拒**的请求答 `refused`，记进设置 → 诊断的「最近被拒的界面请求」（这一页的，刷新就清零）。

### 6.4 `@harnix/ext-kit`

外壳的令牌（颜色、间距、圆角、字号）加几样基础部件（按钮、输入、字段、表格、卡片、空态、加载、提示）的 CSS 与轻量的 DOM 函数，
打进包自己的页面里；`follow(ext)` 让主题与语言跟着外壳变。用不用 React 随便，它不依赖 React。showcase 带着两者构建出的文件
（`ui/frame/vendor/`）。

### 6.5 行内点

| 点 | 清单里写什么 | 外壳做什么 |
|---|---|---|
| `[[inline.tool_row]]` | 某个工具一行的样子：字形、标题模板（`{input.<路径>}`、`{result}`）、标题后面跟什么（`result` 或 `input.<路径>`）、结果折不折起（缺省折起） | 用自己的工具行组件照画 |
| `[[inline.flow_block]]` | 包写的某种扩展条目（`kind` 是条目的事件名；条目的命名空间就是它的扩展 id）画成卡片：标题、Markdown 正文、键值行（至多 12）、按钮（至多 4，调它自己给设备的方法，可先 `confirm`，完了显示 `done`） | 画卡片；点按钮经页面的连接调方法。要写条目，`calls` 里得有 `harnix.session.entries.append` |
| `[[inline.command]]` | 一条 `/` 命令或一个 `@` 来源 | 命令菜单照常，候选来自后端方法 `<id>.complete`（要声明它） |
| `[[inline.sidebar_group]]` | 它的某个 space 怎么给会话分组：按 `scene`、按会话行的某个字段（`field`），或问后端方法（`method`：`{space, sessions}` → `{groups}`）；`other` 是哪组都不进的 | 外壳排、画 |
| `[[inline.session_action]]` | 会话上的一个操作：标题、字形，放在会话头（`header`）或菜单（`menu`），点了调它自己的方法，带 `{instance, session_id, space}`，可先 `confirm` | 外壳画按钮、调方法 |
| `[[inline.shortcut]]` | 一个快捷键：键（一个，或 `{mac, other}`）、标题，调它自己的方法，或打开它自己的面（`modal:<id>`、`sidebar.tab:<id>`） | 外壳登记、在命令面板里列出 |

文本可以是一个字符串，或按语言给（`{ en = "…", zh-CN = "…" }`）。每一项都对着清单的其余部分查：按钮与分组的方法要是它给设备的，命令要有
`complete`，卡片要有 `harnix.session.entries.append`，工具行的工具要是清单 `[[tool]]` 列出的。命令与按方法分组会在安装披露里写明「它会知道你为它的
命令打的字」「它会知道这个 space 的会话」。

### 6.6 `[[ui]]`：进页面的模块

受信发布者的界面可以是进页面的 ES 模块，写法同 Agix 插件的 `[[x-harnix-ui]]`（贡献点 API 5，从页面的 import map 拿 React，见 [原生扩展](harnix-ext.md)）。
它们和编译期的界面同权限，所以只对 `trusted` 生效；商店与未签名的包里的 `[[ui]]` 不跑，它们的面跑。showcase 两样都带：受信时跑模块，
否则跑面。外壳按列出的地址原样 `import()` 模块，地址里不带凭据：包自己的 `/ext/<id>/ui/` 不要凭据，Agix 插件的 `/ext/plugins/ui/` 认页面的会话 cookie
（`HttpOnly`、`SameSite=Strict`；页面带令牌时随页面一起设，启动链接换来的也是它），所以令牌不进 `import.meta.url` 与日志。

### 6.7 开发时

`[ext.packages] dev = true` 下，一个未签名包的 `ui/` 变了（`runtime.ui_rev`），外壳重新加载它的 iframe。包停下，它的 iframe 跟着撤掉。

## 7. 信任等级

| 等级 | 什么时候 | 界面 | 谁能装 |
|---|---|---|---|
| `store` | 商店的副署对这个 Harnix 带的商店公钥验得过；**或**签名是真的、签全每个文件，而这位发布者是**用户自己**在安装框里勾「信任这个发布者」信的（用户信任表，下） | iframe | 任何带 `packages` 的产品 |
| `trusted` | 它的公钥是 profile 的 `[ext.packages.trusted_publishers]` 为这个发布者写的，且它的签名覆盖每一个文件——经商店来的，覆盖商店加的编译产物以外的每一个文件（产物由商店副署） | 进页面（可选 iframe） | 配了这个发布者的产品 |
| `unsigned` | 没有 `SIGNATURES` | iframe | 只有 `[ext.packages] dev = true` 的进程，只能从文件装 |

这是**包的**信任等级（界面怎么跑、谁能装）；它在内核里的信任是 `Consent`：同意记录里的 `calls` 与它自己的名字，外加按 space 收窄的范围。

- 等级在安装时由签名决定，写进安装记录（`parts.trust`）；每次启动对盘上的文件再验一次。
- 发布者受信时，经不经商店都是 `trusted`：商店副署验得过、发布者也受信，取 `trusted`，不是 `store`。
- 商店副署是未知的商店公钥、而发布者受信且签全时，也算 `trusted`。
- 开发模式下，验不过的签名一律拒，不当作 `unsigned`。
- **用户自己信的发布者**（商店过渡期，商店还没立起来时的第一条路）：从文件装一个签名是真的、签全了每个文件、只是发布者没人信的包，安装框照常披露，
  并多一个选项「信任这个发布者」（披露里 `trust_offer: {publisher, key}`；披露的就是信了以后的样子，`trust` 是 `store`）。勾了再同意，才装、才信：
  `packages.installFile {path, consent: <digest>, trust_publisher: true}`；只同意不勾，或勾了而同意的是别的 digest，都不装、不信。信任记在状态目录里
  `ext/packages/data/user-trust.json`（0600，`{publisher, key, at_ms}`），**不是** profile 的 `[ext.packages.trusted_publishers]`，设置里可撤：
  `packages.trustedPublishers` 列出（带靠它装上的包），`packages.untrustPublisher {publisher, key}` 撤，靠它装上的包随之停用并写明原因，之后也起不来（每次启动都按当下的表再验）。
  它**只到 `store` 档，不是 `trusted`**：界面只在 iframe 里，agent 部分带 `[[x-harnix-ui]]`、`[[mcp]]`、改写工具的脚本钩子的拒（同 `store`），`[[ui]]` 模块不进页面。
  记录里 `parts.via = "user"`。**要知道的一点**：这位发布者的 `.cwasm` 是他自己编的原生代码，产品里没有编译器，没法重编——所以信他，就是让他编的组件在这个进程里（模式 3 是在沙箱进程里）跑；安装框里这样写。

## 8. 签名

`SIGNATURES` 列出包里每个文件的 sha256，两方签这张表：

- **发布者**用自己的 ed25519 钥签它做的文件（清单、`ui/`、`agent/`、可移植的组件；受信发布者还可签它自己编的产物）；发布者签名里同一路径只许出现一次，且受信时它签的集合必须恰好等于包里的文件；
- **商店**查过发布者、为它服务的每个引擎编好组件，再副署整张表——连同发布者的签名，以及它加的编译产物（它只能加这些）。发布者自己签进去的 `.cwasm`，商店不副署（`countersign` 拒），`store` 等级的验证也拒：原生代码只由商店编，或由受信的发布者负责。

多一个文件、少一个、改了一个，都拒，并说是哪一个。`.cwasm` 读进来准备加载时，按签名里的 sha256 再比一次：反序列化的正是签过的。
模式 3 里宿主核心不验签，只核 `cwasm_sha256`，验签是产品侧的事（它刚验过才拉起进程）。
`harnix-pack keygen / sign / verify / countersign`（§10）做这些。

## 9. 商店与同意

扩展包的商店与同意是 `packages` 做的，和载体无关；商店的接口（目录格式、产物地址、签名、发布者与云服务）在 `store-api.md`。

- **目录**：一份静态的 `index.json`（`https://`，或本机的 `file://`；`http://` 拒），profile 的 `[ext.packages] store`，不写用内置的。列每个包的版本、
  `harnix_api`、要的能力、签名的钥、每个引擎指纹一份的包（地址、sha256、大小）。下载下来的先对它列的 sha256，再对包自己的
  `SIGNATURES`；目录里的能力与钥只是在下载之前给人看的。每次问都重读目录。
- **目录要签名，并且会过期**：商店用它的钥（就是副署包的那把，这个 Harnix 带的商店公钥之一）签整份目录（`signature: {key, signature}`，
  签的是除 `signature` 以外的全部、键排好序的紧凑 JSON），`expires`（`YYYY-MM-DDTHH:MM:SSZ`，UTC）之后不再信。没签、签名的钥不是这里带的、
  签名对不上、没有 `expires`、过期了，目录一律拒（`catalog`、`install`、`update` 都答 `REFUSED`，说是哪一种）。所以替商店发目录的人
  （CDN、镜像、中间人）拿一份旧目录冒充，最多冒充到它过期；也删不掉目录里的撤销。`file://` 的目录一样要签。
- **撤销**：版本可以带 `revoked: "<为什么>"`，包可以带 `min_version`（商店只支持这个版本及以后）。被撤的、比 `min_version` 旧的版本不再从商店装
  （按名字点也不行），「最新」跳过它们；已经装着的，`catalog` 在那个包上标 `installed_revoked`（为什么），安装记录也记下来（`list` 的
  `revoked`），但不停它——停不停由人定。
- **下载**：`https://` 的重定向只跟到 `https://`，至多 5 次；reqwest 0.12 缺省是会从 `https://` 跟到 `http://` 的，这里显式换掉了。
- **装**：`packages.install {id, version?}` 分两步。第一次答**披露**（发布者、签名、版本、要的每一项能力、界面能调的名字、是否进页面、
  行内点会知道什么；`net_local`——它能访问这台机器或局域网上的服务、`events`——它会看到每一次工具调用的名字与参数、
  `frames`——它有自己的页面，隔离着跑，各是一行；agent 包装进的每台实例也各一行）与一个 digest，不装；带上 `consent: <digest>` 再调一次才装。
  要装的东西在这之间变了（包、签名、要替换的版本），就重新披露。同意是无状态的：第二次调用重新下载、重新验签。**披露在两种载体上都给**，内容一样。
- **装的顺序**：验签 → 解包到 `<状态目录>/ext/<id>/<version>/` → 载体把 `agent/` 装进声明的实例（模式 3 是它自己的引擎）、拷 skill → 载体经 `HostApi::registrar()` 登记方法、主题、space、工具
  → 加载组件、后端 `init` → 发界面。任何一步失败整体回滚，只停这一个包。
- **升级**：`packages.update {id, version?, allow_downgrade?}` 到商店最新（或给的）版本。新版只多要了能力时才要同意，披露里只列多出来的那几项；失败留着原版本，
  数据保留。放回原版本会重装它的 Agix 包，安装记录随之改写；原版本也放不回来时，记录标成停用（`enabled: false`），并写下 `reason`。
- **降级**：给的版本比装着的旧，没有 `allow_downgrade: true` 就拒；有，就披露（`update.downgrade: true`），不管要的能力是多是少都要同意。
  不给版本的升级只往前走，商店的「最新」比装着的旧时答 `up_to_date`。旧版本可能正是新版本修掉的那个漏洞，所以只有人明说才回去。界面上也一样：设置里商店的最新比装着的旧时，那一行的按钮写「回到 <版本>」，
  点了带 `allow_downgrade` 去问，披露里那条降级警示同意了才回去。
- **卸载**：`packages.uninstall {id}`：停下，撤掉安装放进去的一切（Agix 插件、skill、界面），删掉它的目录，连同数据。
- **清数据**：`packages.clearData {id}`：只删它存的东西（`run/` 下的数据目录与 kv）；在跑的先停、清完再起（`init` 从空开始）。
- **从文件装**：`packages.installFile {path, replace?, ask?, consent?}`：签了的验签后装；未签名的只在 `[ext.packages] dev = true` 时装。照商店的 `install` 走（`ask` 只是在第一次调用里这么说，带不带都一样）：
  第一次只答披露与 digest（`consent: "required"`），什么都不装；带上 `consent: <digest>` 再调一次才装，文件在这之间变了就重新披露（`changed: true`）。设置里从文件装走的就是这条路；
  不会有「直接装」：只有 `replace: true`（开发者的重装）不问。它也只在 `dev` 时认，不和 `ask`、`consent` 一起用：同 id 已装就走更新的路换上这个文件（版本号相同也行），数据与记录里的同意保留；没开 `dev` 就拒。
- **界面**：设置 → 扩展（`@harnix/packages`：从商店或本机的 `.hxp` 文件装、升、卸、启停、同意、数据大小与清空；披露是一个模态框，两种装法同一个，[Harnix app](harnix-app.md) §7.6），设置 → 诊断里的「扩展包运行状况」（只看，[Harnix app](harnix-app.md) §12.1）。
  模式 3 的行带「无沙箱」标记（沙箱没套上时），`off` 与 `unavailable` 标红并带原因。
- 产品可以换自己的商店（`[ext.packages] store`）与受信发布者，也可以不开商店，只用 `installFile` 装本地文件（签了名的照样验签，未签名的只在开发模式；设置 → 扩展的「安装…」就是它）。
- 商店连不上时（没有立起来、域名不通、断网），设置里的「商店」页签写「商店即将上线」，并指向「从文件安装」，不把网络错误原样摆给人；其他的错（目录验签不过、被撤）照样显示。

## 10. `harnix-pack` 工具

作者与商店用的命令行（`cargo build --release -p harnix-pkg --features compile --bin harnix-pack`，带编译器；要 `dev` 子命令用 `--features dev`，它含 `compile`）：

| 命令 | 做什么 |
|---|---|
| `new <目录> --id <发布者.名字> [--title <t>] [--with agent,ui]` | 起一个包：清单、一个带一个工具 `hello` 的 `tools-ext` 组件（`component/`，WIT 在 `component/wit/ext.wit`，清单的 world 用清单的常量 `WORLD_TOOLS`）、README；`build` 层每次都把它编一遍。`--with agent` 再搭 A 部分：`agent/plugin.toml`（插件名是 id 的 `.` 换成 `-`）、一个函数 `describe`、一个说明 `hello` 工具的 skill，清单里 `[agent]`；`--with ui` 再搭 C 部分：`ui/frame/index.html`、`app.js`，清单里一个 `home.card` 的 `[[surface]]`。三个部分的包一条命令起头，组件以外的部分各自的写法见 §5、§6 |
| `build <包目录> [-o <目录>]` | 在 `component/` 里 `cargo build --release --target wasm32-wasip2`，再为这个引擎编译（基线 CPU）到 `build/`；检查组件的工具与清单的 `[[tool]]` 一致；对依赖载体差异的写法报警告（`fs=${project}`、`events` 加 `resident=on-demand`、`agent/` 里的 `[[x-harnix-ui]]` 与 `prompt.block`），不拒；打印 `.wasm`、`.cwasm` 与指纹 |
| `pack <包目录> [--wasm <组件>] [--build] [-o <out.hxp>]` | 打包：清单、`ui/`、`agent/`、组件的两种形式；缺省 `<id>-<version>.hxp`。某个 `[[surface]]` 的页面里写了 `vendor/harnix-ext-sdk.js`、`vendor/harnix-ext-kit.js`、`vendor/harnix-ext-kit.css`，打包就把**这个 `harnix-pack` 自带的**那几个文件放进页面旁边的 `vendor/`（作者不必拷；目录里有一份不一样的，包里放的还是自带的，stderr 说一声 `note:`），所以包总是对着打包它的这版 Harnix 的桥。自带的文件（`crates/pkg/assets/vendor/`）与 showcase 的副本字节相同（`harnix-pkg` 的测试查），showcase 的副本与 `@harnix/ext-sdk`、`@harnix/ext-kit` 的构建产物一致（`node tests/app-ui-vendored.mjs`，前端检查跑它） |
| `keygen <钥文件>` | 生成 ed25519 钥：文件里是私钥（0600，不覆盖），打印公钥 hex |
| `sign <包> --key <钥文件> [-o <out>]` | 以发布者签每一个文件 |
| `verify <包> [--store-key <hex>]… [--trust <发布者>=<hex>]…` | 验，打印 id、版本与信任等级 |
| `countersign <包> --key <商店钥> [--artifact <x.cwasm>]… [-o <out>]` | 商店用：查发布者的签名，加编译产物，副署 |
| `index <商店目录> --key <商店钥>… [--name <名字>] [--days <天数>] [--sequence <n>]` | 商店用：从 `packages/*.hxp` 写出 `index.json`，签好，`--days` 天后过期（缺省 14）；写 `issued` 与 `sequence`（接着已有的加一，`store-api.md` §5） |
| `sign-index <index.json> --key <商店钥>… [--days <天数> \| --expires <时间>] [--sequence <n>]` | 商店用：改过目录（撤一个版本、提高 `min_version`）之后重签；没改也要在过期前重签再发；`sequence` 缺省加一；换钥期间给两次 `--key`，旧钥在前（`store-api.md` §4.4） |
| `fingerprint` | 打印这个引擎的指纹 |
| `dev <包目录> --url <地址> [--token-env <变量>] [--once]`（feature `dev`） | 开发循环：目录里的文件一变就编、打包，再 `packages.installFile {path, replace: true}` 换到在跑的 Harnix 上（要它开着 `[ext.packages] dev = true`），打印这个包在 `packages.list` 的行与最近的扩展日志；令牌从 `--token-env` 指的变量读（缺省 `HARNIX_TOKEN`）；`--once` 只跑一轮（§0） |

工具链：`rustup target add wasm32-wasip2`；rustc 的 wasip2 链接器直接出组件，不需要别的工具。

## 11. 测试

| 测什么 | 怎么测 |
|---|---|
| 界面页面 | `@harnix/ext-sdk/mock` 的 `createMockHost({ ext, point, calls, methods, requests, … })`：页面 `connect({ port: host.port })`，脱离 Harnix 单测；`host.requests`、`host.refused`、`host.publish(…)`、`host.setEnv(…)` |
| 组件 | 照 Rust 的单测写；`harnix-pack build` 出产物 |
| 整个包对着真的产品 | LIVE：profile 加 `[ext.packages] dev = true`（要模式 3 再加 `carrier = "process"`），`packages.installFile {path}` 取披露与 digest、再带 `consent` 调一次装你的 `.hxp`，再像任何客户端一样调它的方法、订它的主题、建会话让 Agent 用它的工具 |
| Agent 用工具的那一轮 | 手做的录像：模型调 `ext__<id>__<tool>`，见 [测试](testing.md) |

```ts
import { startHarnix, connect } from "@harnix/testkit";

const backend = await startHarnix({
  bin: process.env.HARNIX_BIN,
  profile: "[ext.packages]\ndev = true\n",
  replay: true,
});
const api = await connect(backend);
const asked = await api.call("packages.installFile", { path: "/abs/path/acme.notes-0.1.0.hxp" });
await api.call("packages.installFile", { path: "/abs/path/acme.notes-0.1.0.hxp", consent: asked.digest });
await api.call("acme.notes.notes.add", { text: "hi" });
```

Harnix 自己怎么测扩展包（两个载体各跑一遍的 `--carrier`、契约测试、宿主核心的回环、商店的 mock 钥、沙箱的探针）见 [测试](testing.md)。

## 12. 例子：showcase

`examples/packages/showcase`（id `example.showcase`）每样东西一个：带方法、主题与两个 space 的后端，工具（回声、计数、读项目、慢的、被否决的……），
事件钩子，Agent 包（命令 `showcase-steps` 与函数 `describe`）与 skill，进页面的模块与每一个面，四种行内点。[它的 README](../examples/packages/showcase/README.md) 说每一部分是什么、
怎么构建与打包。Harnix 的 LIVE 套件全拿它测。

---

# 第二部分：接口清单

## 13. 版本

| 名字 | 现在 | 在哪 | 什么时候升 |
|---|---|---|---|
| 扩展包接口 | `3` | 清单的 `[extension] harnix_api`；`harnix_pkg::HARNIX_API` | 破坏性的变化（改签名、删函数、新的必需导出、清单的改名）。宿主认 `[HARNIX_API_MIN, HARNIX_API]`，范围外拒装并说清范围 |
| WIT 包 | `harnix:ext@3.2.0` | `crates/pkg-vm/wit/ext.wit` | 大版本等于 `harnix_api`；只增函数、事件时升次版本，老组件照样链接 |
| 桥 | `harnix-ui-bridge@3` | `@harnix/ext-sdk/protocol` 的 `PROTOCOL` | 协议有不兼容的变化 |
| SDK | `0.1.0` | `@harnix/ext-sdk` 的 `SDK_VERSION`，`hello` 时带给外壳 | |
| 贡献点 API | `5` | `[[ui]]` 的 `api_version`；`harnix_contract::CONTRIB_API_VERSION` | 进页面的模块的契约变了。宿主认 `[CONTRIB_API_MIN, CONTRIB_API_VERSION]` 里的 `api_version`（现在 3 到 5） |
| 扩展线 | `1` | `harnix_pkg_port::EXT_WIRE_VERSION` | 模式 3 的产品与扩展进程之间那条线变了；两端是同一次构建，不应用自己碰 |
| 签名 / 目录格式 | `harnix-ext-signatures@1` / `harnix-store-index@1` | `SIGNATURES` / `index.json` 的 `format` | |

扩展包接口 `HARNIX_API` 与原生的扩展 API（`EXT_API_VERSION`）是两个数：前者是包的清单与 WIT，后者是 Rust 的 `harnix-ext`。完整的版本表在 [原生扩展](harnix-ext.md)。

## 14. 清单字段

| 节 · 字段 | 类型 | 缺省 | 规则 |
|---|---|---|---|
| `[extension] id` | string | 必填 | `<发布者>.<名字>`，点分，每段小写字母、数字、`-`，字母开头；至少两段；第一段不是保留字（`harnix`、`engine`、`ext`、`topic`、`route`、`proc`、`ctl`、`agix`），不是产品的原生扩展 id |
| `[extension] version` | string | 必填 | `x.y.z`，可带 `-<字母数字与 .>`，至多 64 |
| `[extension] harnix_api` | int | 必填 | 在 `HARNIX_API_MIN..=HARNIX_API`（现在只有 3）内 |
| `[extension] publisher` | string | 必填 | id 的第一段 |
| `[extension] title`、`description` | string | 无 | |
| `[capabilities] net` | [string] | `[]` | 精确的主机名：不含 `/ : @ *` 与空格；本机与局域网的地址披露为 `net_local`，商店不副署 |
| `[capabilities] env` | [string] | `[]` | 字母、数字、`_`；值来自 profile 的 `[ext.packages.secrets."<id>"]` |
| `[capabilities] storage_mb` | int | 0 | `fs` 有 `${data}` 时要大于 0 |
| `[capabilities] calls` | [string] | `[]` | 点分的方法名，或 `topic:<主题>`；只能是对扩展包开放的行（§3.2） |
| `[capabilities] fs` | [string] | `[]` | 以 `${data}` 或 `${project}` 开头；模式 3 没有 `${project}` |
| `[[component]]` | 表数组 | 无 | 至多一个 |
| `… name` | string | 必填 | 小写字母、数字、`-`，至多 64 |
| `… world` | string | 必填 | `harnix:ext/tools-ext@3.0.0` 或 `harnix:ext/backend-ext@3.0.0` |
| `… memory_mb` | int | 64 | 1–4096 |
| `… timeout_ms` | int | 30000 | 100–600000 |
| `[[tool]] name` | string | 必填 | 字母、数字、`_`、`-`，包内唯一；`ext__<id 的 . 换成 _>__<name>` 至多 64 字符，映射后不撞别的工具；只在有 `[[component]]` 时 |
| `… description` | string | 必填 | 一行，非空 |
| `… doc` | string | 无 | 长的用法 |
| `… input_schema` | 表 | 必填 | JSON Schema，对象（写成 TOML） |
| `… read_only`、`concurrency_safe` | bool | false | 只用于调度 |
| `[events] tools` | string | `own` | `own` 或 `all`；只在有组件时；`all` 进披露 |
| `[events] on` | string[] | `[]` | 要的事件：轮次事件 `turn.started`、`turn.settled`（有这两项之一时 `calls` 必须列 `topic:harnix.sessions.status`），以及 `prompt.before`（人说的话，下）；只在有组件、且组件导出了 `events` 时有用（§15） |
| `[backend] resident` | string | `always` | `always` 或 `on-demand`；不是缺省值时只有 backend-ext 能写 |
| `[backend] idle_secs` | int | 600 | 60–86400 |
| `[[method]] name` | string | 必填 | 点分，字母、数字、`_`、`-`，至多 128，唯一；只有 backend-ext |
| `… subject` | string 或 [string] | `"device"` | `device`、`extension`（别的扩展）、`kernel`，或单独的 `flow_gate`、`flow_step` |
| `… description` | string | 无 | |
| `… params` | 表 | 无 | 一份 JSON Schema（写成 TOML） |
| `[[topic]] name`、`description` | string | | 同方法名的规则；只有 backend-ext |
| `[[route]] name` | string | 必填 | 小写字母、数字、`-`，唯一；至多 16 个路由；只有 backend-ext；进披露 |
| `… path` | string | 必填 | 以 `/` 开头，段是字母、数字、`-_.~`，不含空段与 `..`；同一路径同一方法只能一个路由 |
| `… methods` | [string] | `["POST"]` | `GET`、`POST`、`PUT`、`PATCH`、`DELETE`，至少一个 |
| `… max_body_kb` | int | 64 | 1–1024 |
| `[[space]] id` | string | 必填 | 包的 id 或 `<id>.<名字>`，唯一 |
| `… scene`、`instance` | string | 无 | |
| `[config]` | 表 | `{}` | 任意；profile 的 `[ext."<id>"]` 按顶层键覆盖 |
| `[interface] isolate` | bool | false | |
| `[interface] calls` | [string] | `[]` | 白名单里的名字（§6.3）；外壳自己的家族、别的名字都拒 |
| `[interface] links` | bool | false | |
| `[[surface]] point` | string | 必填 | `space`、`space.sidebar`、`space.tab`、`space.secondary`、`details.panel`、`settings.section`、`home.card`、`modal`、`sidebar.tab`、`conversation.view`，或别的扩展定义、肯收面的点 `<扩展 id>.<名字>`（存不存在、收不收由页面上的定义方判） |
| `… id` | string | 点名 | 小写字母、数字、`-`；`space.tab`、`settings.section`、`modal`、`sidebar.tab` 必填；同一点（与 space）里唯一 |
| `… page` | string | — | `ui/` 下的 `.html`；只有 `center = "chat"` 的 space 没有 |
| `… title` | string 或 `{en, zh-CN}` | 无 | |
| `… space` | string | — | `space*` 的面必填，是自己的 space；别的点不许写 |
| `… icon`、`order`、`center` | | `center = "hidden"` | 只有 `point = "space"`；`center` 是 `hidden`、`minimized`、`chat` |
| `… kinds` | [string] | `[]` | 只有 `details.panel`，必填，每个是 `<id>.<名字>` |
| `… wide` | bool | false | 只有 `modal` |
| | | | 一个 space 至多一个 `space.sidebar`、一个 `space.secondary`；`space.*` 的面所在的 space 要有 `point = "space"` 的面 |
| `[[inline.tool_row]]` | `tool`、`icon?`、`title?`、`summary?`、`collapsed`（缺省 true） | | `tool` 是 `[[tool]]` 列出的 |
| `[[inline.flow_block]]` | `kind`、`icon?`、`title`、`body?`、`field[] {label, value}`、`button[] {label, method, params?, confirm?, done?}` | | `kind` 点分、唯一；至多 12 个字段、4 个按钮；文本至多 200 字，正文 4000 |
| `[[inline.command]]` | `trigger`（`/` 或 `@`）、`name`、`description?` | | 要有 `[[method]] name = "complete"` |
| `[[inline.sidebar_group]]` | `space?`、`by`（`scene` / `field` / `method`）、`field?`、`method?`、`other?` | | `space` 是自己的 `[[space]]`（缺省包的 id），每个 space 一次；不能和那个 space 的 `space.sidebar` 并存 |
| `[[inline.session_action]]` | `id`、`title`、`icon?`、`method`、`at`（`header` / `menu`）、`confirm?` | | `method` 是它给设备的方法；`id` 唯一，至多 8 个 |
| `[[inline.shortcut]]` | `id`、`title`、`keys`（一个键，或 `{mac, other}`）、`scope?`，`method` 与 `surface` 恰好一个 | | 光秃秃的键、`Escape`、复制粘贴的键不收；`surface` 是它自己的 `modal:<id>` 或 `sidebar.tab:<id>`；至多 8 个 |
| `[[ui]]` | `point`、`module`、`api_version` | | `module` 是 `ui/` 下的 `.js`；`api_version` 在贡献点 API 的范围内（3 到 5） |
| `[agent] install_into` | [string] | `["main"]` | `main`，或安装时已有的实例的 id；两种载体都在安装时核对，同一句拒绝 |

## 15. WIT

```wit
interface host {
  log: func(level: string, msg: string);                     // error | warn | info | debug，别的按 info
  now-ms: func() -> u64;
  config: func() -> string;                                   // [config] 加 profile 的覆盖，JSON
  progress: func(call-id: string, text: string);              // 只在工具调用里有去处
  http-request: func(method: string, url: string, headers: list<tuple<string, string>>,
                     body: option<list<u8>>) -> result<http-response, string>;   // net；不跟随重定向
  secret: func(key: string) -> option<string>;                // env；profile 的 [ext.packages.secrets."<id>"]，不读进程环境
  kv-get: func(key: string) -> result<option<list<u8>>, string>;    // none 是没有值；错误是存储读不了
  kv-set: func(key: string, value: list<u8>) -> result<_, string>;   // 超上限、键为空或超过 120 字节时失败
  kv-delete: func(key: string) -> result<_, string>;                 // 删一个没有的键也成功
  call: func(method: string, params-json: string) -> result<string, string>;     // 以 ext:<id>，calls
  publish: func(topic: string, value-json: string) -> result<_, string>;         // <id>.<topic>
  subscribe: func(topic: string, params-json: string) -> result<_, string>;      // 只后端；calls
  unsubscribe: func(topic: string, params-json: string);
  set-timer: func(id: string, after-ms: u64) -> result<_, string>;               // 只后端；有数量上限，不过重启
  cancel-timer: func(id: string);
  call-function: func(name: string, input-json: string, session: option<string>,
                      writes: bool, timeout-ms: option<u32>) -> result<string, string>;   // 自己 Agent 部分的函数；不要能力
}
```

| 类型 | 字段 |
|---|---|
| `tool-def` | `name`（包内唯一）、`description`（一行，每次都进模型的工具表）、`doc`（长的用法，按需取）、`input-schema`（JSON Schema）、`read-only`、`concurrency-safe`；与清单的 `[[tool]]` 逐项一致 |
| `tool-output` | `content`（给模型的）、`structured`（JSON，可选）、`is-error`。错误结果是工具在回答，只有陷阱才是工具失败 |
| `hook-decision` | `proceed`、`block(string)`、`add-context(string)`。没有「改写」：悄悄改别人的工具调用和拒绝它是两种权力，下载来的包不给前一种 |
| `http-response` | `status`、`headers`、`body` |
| `ext-error` | `code`（包自定，原样转给调用方）、`message`、`data-json` |

`handle` 的 `caller-json` 是 `{kind, id, subject}`（例如 `subject: "device:d1"`，`ext:<id>`）；路由器已经准入过。

**`on-event` 收到的事件**（导出了 `events` 的组件；看到哪些调用由清单的 `[events] tools` 定，§3.3）：

| `event` | 什么时候 | `payload-json` | 答 |
|---|---|---|---|
| `tool.before` | 会话的一次工具调用执行之前、权限检查之前（模式 2：产品的进程内实例与 spawn 的 daemon 里都有；模式 3：在它自己的引擎里，产品实例上的过线，§5） | `{tool, input, session_id, depth}`：`tool` 是会话里的名字（自己的是 `ext__<id>__<工具>`）；`input` 是调用的参数；`depth` 是子 Agent 的层数（0 是会话自己） | `proceed` 照常；`block(理由)` 这次调用不执行，模型收到「refused by the package `<id>`: 理由」；`add-context(话)` 照常执行，话（至多 2000 字）在模型的下一步之前作为 system-reminder 交给它，只对它自己的工具。钩子陷阱、超时都当 `proceed` |

`[events] tools = "own"`（缺省）只给它自己工具的调用；`"all"` 给每个会话的每一次工具调用，是一项要进披露的能力（§3.3、§9）。

**轮次事件**（`3.1.0` 起，清单 `[events] on = ["turn.started", "turn.settled"]` 里写了才有；只给包**自己 space** 的会话）：

| `event` | 什么时候 | `payload-json` | 答 |
|---|---|---|---|
| `turn.started` | 自己 space 的一个会话开始了一轮 | `{instance, session_id, turn_id}` | 通知：答案不读 |
| `turn.settled` | 那一轮结束了（好、坏或被打断都算） | `{instance, session_id, turn_id, outcome}`；`outcome` 是 `{stop_reason, usage, usage_breakdown, api_calls, tool_calls}`（`tool_calls` 是次数；中枢没听到的项为 `null`），没拿到这一轮的记录时整个为 `null`（下） | 同上 |

**开始**：宿主以包的名义订 `harnix.sessions.status`（中枢按包自己的 space 裁剪，`on` 非空时清单必须在 `calls` 里列 `topic:harnix.sessions.status`，否则拒装），
看一个会话带的 `turn_id` 出现来认：包起来时已经在跑的轮不报 `turn.started`；一轮在中枢重算状态那一小会儿里开始又结束，看不到它开始。

**结束**：中枢每一轮收尾时记一条无内容的记录（名字、次数、用量、耗时）；`packages` 被授予 `sessions.observe`（`PACKAGES_GRANTS` 里有），
把 space 是这个包 id 的那些轮经载体交给包的宿主，宿主据此报 `turn.settled`，带 `outcome`。记录早于中枢重算状态，所以先到；太短、没看到开始的一轮
也照样报结束。没等到记录、会话状态里这一轮已经没了的（产品没授予 `packages` 这项能力、借给这个 space 的别处会话、记录在路上丢了），这时报，`outcome`
为 `null`。一轮只报一次结束；同一会话下一轮顶替上一轮时先报 `turn.settled` 再报 `turn.started`。只有这五项过线：这一轮的步骤、工具、项目路径留在产品里。事件一个一个按序进 `on-event`（每次一个调用 Store），错误只记日志，不影响别的。
这个订阅和后端自己对同一主题的 `subscribe` 互不影响：状态值只在后端自己订过时才进 `on-topic`。

**人说的话**（`3.2.0` 起，清单 `[events] on = ["prompt.before"]` 里写了才有）：

| `event` | 什么时候 | `payload-json` | 答 |
|---|---|---|---|
| `prompt.before` | 包**自己 space** 的一个会话收到一句话，模型看到它之前（开一轮的和并进正在跑的一轮的都算） | `{session_id, turn_id, content, delivery}`；`delivery` 是 `turn`（开一轮）或 `steer`（并进当前轮） | `proceed` 放行；`block(理由)` 拒绝这句话（开一轮的那句让这一轮在任何模型调用之前结束，并进的那句被略去、这一轮照常），人看到「refused by the package `<id>`: 理由」；`add-context` 不读。**只观察与否决，不改写。** 钩子陷阱、超时都当 `proceed`；包该答而起不来时这句话被拒，和工具钩子一样 |

它是一项要进披露的能力（披露里一行 `prompt`）：它看得到人在自己 space 的会话里说的每一句话。产品在把话交给包之前先判这个会话是不是包自己 space 的（按引擎的 space 声明查），别的会话的话不出产品。
这道门是产品给 `main` 实例的会话的一道 `PromptGate`，所以只有模式 2 有；模式 3 的包在自己的引擎里，没有它。

以后加的事件名照样列在这里，所以组件对不认识的事件答 `proceed`。

## 16. `packages.*`

原生扩展 `packages`（宿主组件）的方法；`Access::device()`：只有设备（与内核）能调，扩展与扩展包都不能——批准、安装、卸载是人经界面做的决定。改东西的调用一个一个来。
一个产品没链载体（没有 feature `wasm` 与 `proc`）就没有 `packages`；链了但本载体起不来的包，`list` 的 `runtime` 写明原因。

| 方法 | 参数 | 答 | 要知道的 |
|---|---|---|---|
| `list` | — | 快照（下） | |
| `installFile` | `path`、`replace?`、`consent?` | `{id, version, title, enabled, trust, source: "file", installed}` | 未签名的要 `[ext.packages] dev = true`；同 id 已装就拒（先卸载），除非 `replace: true` 且开着 `dev`（换上，数据与同意保留，答 `{id, version, from, source: "file", updated, …}`）；全有或全无 |
| `catalog` | — | `{name, expires, store, fingerprint, packages: [{id, title, publisher, description, min_version, latest, installable, capabilities, versions: [{version, harnix_api, installable, revoked, engines}], installed?, installed_revoked?}]}` | 目录没签、签名不对、过期都拒；`installed` 是这里装着的版本，`installed_revoked` 是商店撤了它的理由（没撤是 `null`），也记进安装记录 |
| `install` | `id`，`version?`，`consent?` | 第一次（或同意过期）：`{id, version, consent: "required", digest, disclosure, changed}`；同意对得上：`{id, version, title, enabled: true, trust, source: "store", installed}` | 已装就拒（用 `update`）；全有或全无 |
| `update` | `id`，`version?`，`consent?`，`allow_downgrade?` | 已是最新：`{id, version, latest, up_to_date: true}`；多要能力或降级：同 `install` 的第一步；否则 `{id, version, from, downgrade, title, enabled, trust, updated}` | 数据保留，失败放回原版本；降级要 `allow_downgrade: true` |
| `enable` / `disable` | `id` | `{id, enabled, registered, withdrawn, runtime, started}` | 启用时起不来：记录退回停用，答错误；对被置于一旁（`faulted`、`failed`）的包，`enable` 先停再从头起 |
| `uninstall` | `id` | `{id, uninstalled: true, removed: {agent: {package, instances} \| null}}` | |
| `clearData` | `id` | `{id, cleared_bytes, data_bytes, restarted, started}` | 记进审计 |

`installed` / `updated` 是 `{fingerprint, trust, agent: {package, instances, disclosure} | null, started}`。`instances` 是 agent 包装进的实例：
模式 2 是 `install_into` 列的产品实例，模式 3 是它自己的引擎 `proc.<id>`；`disclosure` 是那台引擎说这个 agent 包放到模型面前的东西，两种载体一样给。没装的 id 答 `INVALID_PARAMS`。

**快照**（`list` 的答，也是主题 `packages.list` 的值）：

```text
{ dir,
  packages: [{ id, version, title, enabled, registered, trust, source, data_bytes, sandbox?, revoked?, reason?, runtime?, ext? }],
  unreadable: [{ dir, reason }],
  registered: [{ id, by, carrier, methods, topics, spaces, calls, since_ms }],
  runtime: { carrier, fingerprint, dev, sandbox } }
```

- `trust`：`store` / `trusted` / `unsigned`；`source`：`store` / `file`。
- `data_bytes`：它存的（数据目录与 kv）：在跑的取虚拟机的 `health.storage_bytes`（配额的算法，kv 连键带值），没在跑的在盘上量。
- `reason`：没人停它它却停着时的理由（升级失败、原版本也没放回来）；再启用成功就清掉。
- `revoked`：上次读目录时，商店说这个版本撤了（或比 `min_version` 旧）的理由；换了版本就没了。
- `sandbox`：模式 3 的行带；`runtime.sandbox` 是产品实际套的情况（`{mode: "on", mechanism}`、`{mode: "off"}`、`{mode: "unavailable", why}`），非进程载体是 `null`。
- `registered`：进程里每一个运行期登记的扩展（含 `calls`：同意过的那份，已排序），不只是包。
- `ext`：清单给人看的那份：`{publisher, description, capabilities {net, env, storage_mb, calls, fs}, events, lines, component {world, memory_mb}, ui, inline}`（`events` 是 `[events] tools`）。
- `runtime`：在跑的包的状态（载体报的）：

```text
{ state, reason, carrier?, resident, idle_ms, world, methods, topics, spaces,
  calls, tools: [{ name, tool, description }], health,
  ui, frames, surfaces, ui_rev, inline, process? }
```

| 字段 | 是什么 |
|---|---|
| `state` | `running` · `hibernating`（休眠中）· `faulted`（被置于一旁）· `failed`（没起来，`reason`；组件在问载体之前就拒了的启动也是它）· `stopped` |
| `world` | `tools` 或 `backend` |
| `calls` | `{calls, errors, methods: [{name, calls, errors}], published, dropped: {publishes, topic_values, progress}, recent_errors: [{method, code, message, at_ms}], refused: [{method, reason, at_ms}]}`，两个列表新的在前，各留 20；`dropped` 是队列满了丢掉的（每条队列至多 256） |
| `health` | `state`（`running` / `stopped` / `disabled` 加 `reason`）、`calls`、`faults`、`timeouts`、`consecutive_faults`（哪个工具眼下连续出错最多的次数）、`tools_aside`（被放在一旁的工具 → 为什么）、`rebuilds`、`recycles`、`storage_recycles`、`queue_timeouts`、`dropped_deliveries`、`last_error`、`memory_bytes`、`memory_peak_bytes`、`memory_limit_bytes`、`storage_bytes`、`storage_files_bytes`、`storage_limit_bytes`、`subscriptions`、`timers`、`hibernating`、`wakes`（模式 3 跨进程累计） |
| `tools` | 会话里的名字（`ext__…`）、组件里的名字、说明 |
| `ui`、`frames`、`surfaces` | 进页面的模块（`/ext/<id>/ui/<模块>`）、是否进 iframe、面（`<点>:<id>`） |
| `ui_rev` | 开发模式下 `ui/` 的版本，变了外壳重新加载 iframe |
| `inline` | 清单的 `[inline]`，外壳照它画 |
| `process` | 只模式 3：进程的状态（pid、运行了多久、重启次数、`stderr` 最后几行：至多 40 行 / 4 KB，每行 512 B 截断） |

## 17. 主题

| 主题 | 参数 | 值 | 什么时候推 |
|---|---|---|---|
| `packages.list` | — | 同 `packages.list` 方法 | 载体的代际号动了（宿主每次启停、调用结束、投递、休眠、计数都让它动）才重读各包的状态，没动也至多 10 秒重读一次（虚拟机自己变的，比如内存）；清单的描述按（id, 版本）缓存。变了才推；只有设备能订 |
| `packages.progress` | — | `{package, tool, session_id, tool_use_id, text}`（`tool` 是 `ext__…` 全名） | 进程内会话的工具调用每次 `host.progress`；模式 3 的是 `proc.progress` 转来的 |
| `harnix.spaces` | — | 同 `harnix.spaces.list` | 包加减 space 时；内核的主题，总在 |
| `<id>.<主题>` | 无 | 后端 `host.publish` 的值 | 设备与任何扩展可订，除非清单的主题另有 `Access`（0.4.4 的包主题缺省如此） |

包撤下时，它的主题的每个订阅者按订阅的参数组各收到一次 `harnix.topic_ended { topic, params, reason }`，之后再订答 `METHOD_NOT_FOUND`。

## 18. 谁能调什么

| 谁 | 能调 | 怎么判 |
|---|---|---|
| 设备（页面、外壳） | `<id>.<方法>`，`subject` 含 `device` 的 | 路由表的行，和原生扩展的方法同一个准入点、同一套审计 |
| 别的扩展 | `subject` 含 `extension` 的 | 同上 |
| 内核 | 都能 | |
| 包自己（`ext:<id>`） | 自己的全部方法；同意记录里 `calls` 列出的方法与主题（`topic:`）；再收窄到它自己的 space | 信任是 `Consent`：这个主体**只**到 `calls` 与自己的名字，设备能调的没列就不给；范围之外答 `REFUSED{reason: "scope"}`、白名单之外答 `reason: "outside_calls"`，记审计，进 `calls.refused` |
| 包的界面（iframe） | 自己的 `<id>.*`，`[interface] calls` 列出的（白名单里的） | 外壳先对清单查名字，路由器取交集并按范围收窄（§6.3） |
| 会话（Agent） | 不直接调方法；用包的工具 | 引擎的权限，一律先问人 |

模式 3 的进程里每个调用也都在产品的路由表里判，而且产品从不信进程报上来的东西：`proc.register` 只许是同意记录的子集，`proc.fetch` 的 `net` 在产品侧判，`proc.model_open`（它自己的引擎的模型请求）只发往产品持有它的引擎去用的、`main` 的 provider 的模型调用，而且 `engine-held/` 里的 endpoint 要和 `main` 现在的相同，钥由产品补上、从不过线（§1），从不看它自己的设置文件，复核不过记一条审计（subject `ext:<id>`）。包的组件调不到 `proc.model_*`：它们不在 WIT 里，只有进程里的引擎用。

## 19. profile：`[ext.packages]` 与 `[ext."<id>"]`

```toml
[ext.packages]
dev = false              # true：installFile 装未签名的包，未签名的包能启动。开发用：没有人为这样的包担保
store = "https://…/index.json"   # 商店目录（https:// 或本机 file://）；不写用内置的。目录要内置的商店钥签过、没过期才信，列什么都要验签才装
carrier = "wasm"         # wasm（缺省：模式 2）| process（模式 3）；只链了一个载体时可以不写
proc_program = "/path/to/product"   # 模式 3：扩展进程用哪个二进制起；必须是同一次构建，不是就拒；不写是本二进制
sandbox = "required"     # 模式 3：required（缺省；沙箱套不上就不起进程，列表写明原因）| off（开发用：无沙箱起，记警告）

[ext.packages.trusted_publishers]   # 发布者 id → 以它签名的 ed25519 公钥（hex）；它签全的包不经商店副署也能装（trusted）
acme = ["<64 位 hex>"]

[ext.packages.secrets."acme.notes"] # 它的 host.secret 能读的值，按它 env 里声明的名字；只有这里，不读进程的环境变量
ACME_TOKEN = "…"

[ext."acme.notes"]       # 按顶层键盖过包自己的 [config]
greeting = "hi"
```

`[ext.packages]` 拒绝不认识的键（也没有自己的开关：要关掉整个 `packages`，在 `[extensions] off` 里写它的 id，或者构建时不链它）；
`[ext.packages.secrets."<id>"]` 与 `[ext."<id>"]` 下的键由包自己定。`[ext."<id>"]` 只有 id 是扩展包形状（两段以上）、又没有原生扩展认领的节才交给 `packages`；
别的未认领的节启动时被拒绝。受信发布者的钥写错了进程起不来，并说是哪个发布者（不然一个笔误就是悄悄地谁也不信）。内置的商店公钥是
`harnix_pkg::store::STORE_KEYS`。
装配方可以用 `Packages::store_keys` 换商店钥（只给测试的 mock 商店用，profile 换不了）。

## 20. 桥：`harnix-ui-bridge@3` 与 `HarnixExt`

消息三种：`{kind: "request", id, method, params?}`、`{kind: "response", id, result? | error?}`、`{kind: "event", name, data?}`。

**页面请外壳的**（`HarnixExt` 上的方法 → 桥的请求）：

| 方法 | 请求 | 答 |
|---|---|---|
| `connect(options?)` | `hello {sdk}` | `HarnixExt`；`options`：`port`（测试给 mock 的）、`timeoutMs`（缺省 10000）、`autoHeight`、`keys`（缺省 true） |
| `surface`、`env` | — | 它是哪个面：`{ext, point, id, space, params, autoHeight, links}`；外观：`{theme, tokens, locale, narrow, visible, modal, keys?}`（`keys`：外壳的全局快捷键，`pressChord` 的写法，如 `Meta+KeyK`） |
| `onEnv(fn)`、`onParams(fn)` | — | 外观变了；模态框、二级栏、详情面板拿到新的参数 |
| `call(method, params?)` | `call` | 方法的结果 |
| `subscribe(topic, params, fn)` | `subscribe` / `unsubscribe` | 返回取消函数，带 `.ready`（被拒时 reject） |
| `session.current() / open(ref) / create({scene?, options?}) / onChange(fn)` | `session.*` | 它的 space 打开的会话；`SessionRef = {instance, sessionId}`；`create` 对应桥方法 `harnix.session.create`，要在 `[interface] calls` 里声明，`options` 只放行 `model` 与 `effort` |
| `spaces.switch(space)` | `spaces.switch` | |
| `sidebar.openTab(kind, options?)`、`sidebar.openResource(address, options?)` | `sidebar.*` | 右栏：`kind` 是它自己的 `<id>.<名字>`（它 `[[surface]] point = "sidebar.tab"` 的页签，或它 space 的页签）；`openResource` 的 `kind` 也只能是它自己的 |
| `secondary.open(params?, title?)`、`secondary.close()` | `secondary.*` | |
| `settings.open(section?)` | `settings.open` | |
| `composer.insert(text)` | `composer.insert` | |
| `badge(value)` | `badge` | 它的 space 入口上的角标；null、0、"" 清掉 |
| `notify(text, level?)` | `notify` | `info`（缺省）或 `error` |
| `copy(text)` | `copy` | |
| `openModal(id, params?)` | `openModal` | 模态框关上时给的值；被关掉是 null |
| `close(result?)` | 事件 `close` | 在模态框里：关上并答给打开它的人 |
| `confirm(text, {title?, confirm?, danger?})` | `confirm` | 人确认了是 true |
| `openLink(url)` | `openLink` | 打开了是 true；要 `[interface] links` |
| `upload(file: Blob)` | `upload {name, type, data}` | `{path}` |
| `disconnect()` | — | |

**页面发给外壳的事件**：`resize {height}`、`key {key, code, meta, ctrl, shift, alt}`、`close {result?}`、`error {message}`。
**外壳发给页面的**：请求 `ping`（心跳，答 `pong`）；事件 `env`、`topic {sub, value}`、`topic.end {sub, reason}`、`session {current}`、`params {params}`。

**mock 宿主**（`@harnix/ext-sdk/mock`）：`createMockHost({ext, point, id, space, params, autoHeight, links, calls, env, current, methods, requests})` →
`{port, requests, events, refused, env, publish(topic, value), setEnv(change), setCurrent(ref), setParams(params), ping(), next(name), close()}`。

## 21. 错误

**方法与工具**：包够不着、答不了用 `harnix_contract::codes` 里的三个码（0.4.2 是 `-32603` 加 `data.failure`）：

| 码 | 什么时候 |
|---|---|
| `EXTENSION_UNAVAILABLE`（-31010） | 包在、现在答不了：`data.failure` ∈ `starting`（进程在起或在唤醒、排队等后端）、`stopped`（没在跑）、`faulted`（被置于一旁；「`<id>` is disabled: …」）、`reentrant`（这次调用会重入一个正在等它自己的后端） |
| `DEADLINE_EXCEEDED`（-31009） | 超过 `timeout_ms`；常驻 Store 换掉 |
| `CANCELLED`（-31008） | 调用被取消 |

排队或在途已满答 `BUSY`（-31005），`data.limit` 写是哪个上限。**实例**够不着是 `INSTANCE_UNAVAILABLE`（-31004，包括模式 3 进程重起期间的 `proc.<id>`）。
后端自己答的错误（`ext-error`）原样转给调用方：`code`、`message`、`data`。参数不符 schema 答 `INVALID_PARAMS`。包的 `host.call` 越权答
`REFUSED`（-31000），`data.reason` 是 `capability`（缺哪项）、`outside_calls` 或 `scope`。

**工具**：被取消的调用是引擎的取消；别的失败是一条错误结果「`<id>: <消息>`」（被放在一旁的工具：「the tool `<名>` of `<id>` is set aside: …」）。进程内与 spawn 的 daemon 里一样。

**桥**：`error.code` 是 `refused`（外壳不替这个包做：清单没列的名字、别的 space 的会话、不许开的链接）、`failed`（做了，失败了；后端的错误是消息）、
`unknown`（没有这个请求）、`invalid`（参数不对）、`closed`（答案回来之前桥没了）、`timeout`（SDK 自己的连接超时）。SDK 里是 `BridgeError`。

## 22. 名字

| 东西 | 名字 |
|---|---|
| 包 id、扩展 id | `<发布者>.<名字>`，例如 `acme.notes`；第一段是保留字（`harnix`、`engine`、`ext`、`topic`、`route`、`proc`、`ctl`、`agix`）、第一方扩展的 id（`harnix-app`、`settings`、`plugins`、`observability`、`devices`、`flow`、`schedule`、`packages`）或产品链进的原生扩展 id，装的时候就拒 |
| 方法、主题 | `<id>.<名字>`，例如 `acme.notes.notes.list`；名字的所有者是已登记的、整段前缀匹配的最长 id：原生与包跨类重叠一律拒，原生优先，包标 `failed: namespace_taken` |
| 后端 space、界面 space | `<id>` 或 `<id>.<名字>` |
| 会话里的工具（进程内与 spawn 的 daemon 里一样） | `ext__<id 的 . 换成 _>__<工具>`，例如 `ext__acme_notes__search` |
| 界面文件 | `/ext/<id>/ui/<路径>` |
| 详情项的种类 | `<id>.<名字>` |
| 扩展条目的命名空间 | `<id>` |
| 主体 | `ext:<id>` |
| 模式 3 的引擎实例 | `proc.<id>`（`proc.` 前缀只给收养的实例）；扩展线的方法前缀 `proc.*`（进程发）、`ctl.*`（产品发） |
| 编好的组件 | `wasm/<组件>.<指纹>.cwasm`；指纹 `wasmtime-<版本>+<目标>+<12 位哈希>` |

## 23. 目录

```text
~/.<product_id>/ext/<id>/install.json   {id, version, title?, enabled, parts?, digest?, revoked?, reason?}；parts.trust、parts.source
~/.<product_id>/ext/<id>/<version>/     解开的包
~/.<product_id>/ext/<id>/run/           载体替它写的：data/（/data，fs ${data}）、kv/（键值存储）；模式 3 另有 engine/、work/、home/、tmp/（进程自己写）
~/.<product_id>/ext/<id>/engine-held/   模式 3：产品持有它的引擎去守的（managed.json、settings.json），进程只读（§1）
```

`run/data/` 与 `run/kv/` 都算 `storage_mb`；卸载时整个 `<id>/` 目录删掉。状态目录是 `~/.<product_id>/`（`[brand] product_id` 不配就是 `~/.harnix/`，设了 `HARNIX_STATE_DIR` 就是它指的目录）。
原生扩展的数据在同一个 `ext/` 下它自己的目录里（一段的 id）；只有目录名是包 id（两段）的才是安装记录。
引擎指纹在 `packages.list` 的 `runtime.fingerprint` 里，`harnix-pack fingerprint` 也打印它。
