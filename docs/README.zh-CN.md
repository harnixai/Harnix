# Harnix

[English](../README.md) | 简体中文

**[Agix](https://github.com/harnixai/Agix) 应用的公共底座。** 在 Harnix 上做的应用是一个 Rust 二进制：Agent 引擎、
Web 服务、应用自己的原生扩展和界面编译在一起。这类产品需要、又不值得各自去造的东西由 Harnix 提供——由服务端持有的会话、
引擎实例、授权、传输、外壳与 space、每次调用带了什么的视图、可选的流程引擎，以及跑在 WebAssembly 沙箱里的扩展包的宿主——它自己保持薄，
产品是应用自己的。Harnix 本身就是这个框架加上第一方扩展：Harnix app（首页、会话 space 与项目 space）、流程 space 都在其中。

![Harnix](images/harnix.png)

只有一个概念，**扩展**：一个身份，至多三个部分——Agent 部分（一个 Agix 插件）、后端、前端——后端有三种载体：原生（编进二进制的 Rust）、
产品进程里的 WebAssembly、独立进程里的 WebAssembly。扩展接口与协议在两次升号之间只增不改；依赖某个版本就钉住它的标签（`Harnix-v<x.y.z>-<日期><n>`）。

Harnix 处于预览期（破坏性变更也只升 `z`，逐条列在 Breaking 里）；见 [CHANGELOG.md](../CHANGELOG.md)。

## 快速开始

```sh
git clone --recurse-submodules https://github.com/harnixai/Harnix.git
cd Harnix
pnpm install && pnpm --filter @harnix/shell build   # 界面；二进制把它嵌进去
cargo build --release -p harnix-cli                  # 出 `harnix` 二进制；不带 -p 会编整个工作区
./target/release/harnix                              # → http://127.0.0.1:4080/
```

需要 Rust 1.88 以上、Node 和 pnpm。`--recurse-submodules` 不能少：Agix 在 `agix/`。跑起来的是 Harnix app 与流程 space：
落地的首页、会话、项目、左栏底部的流程，还有扩展包的宿主（模式 2，进程内）。

不需要任何环境变量。没配模型也能启动，页面会提示：**配置模型**（或头像 → **设置 → 模型与凭据**）添加 provider——
Anthropic 或兼容 OpenAI 的 API，其中一个是缺省——provider 存在引擎的设置里（`~/.harnix/engine/settings.json`），
密钥存在产品自己的密钥库（macOS 上是登录钥匙串，别处是只有你能读的文件），不会出现在浏览器或日志里。
`ANTHROPIC_AUTH_TOKEN`（可加 `ANTHROPIC_BASE_URL`）也行。
新对话的空页用三张卡带着走完第一次：模型、一个项目，以及会话从什么开始——`harnix` 场景和缺省的权限模式，
旁边推荐 `code`（在项目里写代码的 Agent）。每一张做完或关掉就不再出现。

只是使用 `harnix` 程序、不做开发：见[用户指南](../user-guide/README.zh-CN.md)（也有 [English](../user-guide/README.md)）。

想看带数据的样子：`scripts/harnix-demo.sh start`（还有 `stop`、`restart`、`status`）在单独的目录（仓库里的 `demo/`，git 不收）里
跑 Harnix app，带示例流程、运行和会话，端口用 4080 起第一个空着的，什么都不用设；删掉这个目录就从头来。

## 架构

```
              浏览器 / 桌面壳（Tauri）                  别的客户端、别的扩展
                        │  一套协议：帧、seq、主题、方法
 ┌──────────────────────▼──────────────────────────────────────────────────┐
 │ transport   一套通道语义跑在两种拓扑上；静态面；/ext/<id>/…
 │ router      一张路由表：每个方法、主题、路由都是表里的一行——所有者、处理者、
 │             谁能用、要什么能力、范围
 │ authz       唯一的准入点：四种主体（内核、设备、扩展、引擎）× 行，缺省拒绝；审计环
 │ hub         服务端持有会话：订阅、按 seq 补发缓冲、轮次归属、排队、引导、打断、
 │             无头会话的 tap、主题
 │ extensions  原生：编进来的 Rust，能力在产品加它的地方授予——Harnix 自己的
 │             （harnix-app、observability、settings……）与产品的
 │             扩展包：装上的 .hxext，WebAssembly 在本进程里（模式 2，缺省）或每个
 │             扩展一个沙箱里的进程（模式 3）；按同意准入
 │ instances   一条链路后面的多个 Agix 引擎：进程内、spawn 的 daemon、attach 的、收养的；
 │             由模板建、彼此隔离、记在台账里跨重启
 └──────────────────────┬──────────────────────────────────────────────────┘
                        ▼
              harnix-engine，唯一用 Agix 的 crate（agix/）：轮次、工具、scene、权限、包
```

- **一轮对话属于服务端，不属于某个标签页。** hub 在任何客户端开口之前就订阅了每个会话；刷新、换设备、断线都按 `seq`
  补上。客户端和应用自己的扩展用同一套语义驱动会话。
- **一个概念：扩展。** 一个原生的 `harnix::ext::Extension` 声明它贡献什么——方法、主题、space、路由、工具、界面、实例模板——
  拿到的是一个上下文，不是 hub 的内部；它的特权是产品在加它的地方授予的能力。迁移或启动失败的扩展只停掉它自己，原因写在诊断页上。
  一个扩展是一个身份（授予、审计），带至多三个部分：Agent 部分（一个 Agix 插件，原生扩展另有 Rust 一层）、后端部分（原生或 WebAssembly，载体只在这一部分）、
  前端部分（工作台的贡献点）。方向只有 Harnix 调 Agix，没有回头路。
- **扩展包跑在沙箱里。** 一个扩展包是一个签了名的 `.hxext`——WebAssembly 的后端与工具、Agent 一侧的 Agix 插件、隔离 iframe 里的界面——
  它要的每一项能力都写在清单里，得到的是人同意的那些。模式 2（缺省）里它跑在产品进程里；模式 3 里每个包一个自己的进程，
  带着自己的 Agix，关在操作系统沙箱里，Harnix 只路由。两种都登记成同一种扩展、进同一张路由表。
- **界面按 space 分三栏**：space 自己的左栏、中区（缺省是对话，旁边可以开二级栏）、右栏——打开的会话自己的停靠面，
  任何包都能往里注册页签（文件、改动、输出、流程进度，末尾常驻下一次调用的上下文），和 space 自己的页签并排。
  Harnix 自带的 space——Harnix app 的三个与流程 space——都是例子，产品自己决定留哪些。
- **对话里的卡片**：扩展往会话日志里写条目——刷新、回放、分叉都在，模型看不见。
- **流程**（`harnix-ext-flow`，可选）：一张站的图，带着一个对象走过由运行的主 Agent、子 Agent、应用代码或外部完成的工作；
  每次工具调用按流程的权限判，每一站按出口条件和门禁判，钩子把进度告诉别的系统。在项目里跑的流程是一个任务：
  从项目、项目里对话的 `/flow` 或定时起，在项目或它的 worktree 里干活。
  流程本身是一个单独的库 `harnix-flow`，不链 Harnix 也不链 Agix：它只经一个 trait `SessionHost` 拿到会话，扩展是 Harnix 对它的实现。
- **定时**（`harnix-ext-schedule`，可选）：到点往一个会话发一轮、新建一个会话、或起一个任务——由 Harnix 执行，按定时自己的时区。

为什么是这个形状，一层一层讲：[概念与架构](concept_and_architecture.md)。

```
crates/harnix          应用依赖的那个 crate：ext、engine、first_party、App
crates/assembly        App::builder()：profile、启动顺序、诊断
crates/host            扩展宿主：座位、生命周期、动态登记、包表、扩展进程
crates/contract        线上词汇与扩展接口的基本类型（S1）
crates/kernel          骨架内部的接口
crates/router          那一张路由表
crates/authz           准入与审计
crates/transport       通道语义、拓扑、握手、静态面、/ext/<id>/…
crates/hub             会话中枢
crates/instance        实例登记表：一条链路后面的 Agix 实例
crates/engine-api      扩展用的引擎词汇，不带 Agix（S1）：Tool、SceneLayer、PromptGate……
crates/engine-link     骨架眼里的引擎（S3）：链路、问它什么、它主动说什么
crates/engine          唯一用 Agix 的 crate
crates/supervise       子进程：fork + exec、沙箱、收割
crates/ext/api         harnix-ext，扩展接口（S1）
crates/host-api        宿主组件的接口（S3）：载体、拉起进程、收养
crates/ext/<id>        Harnix 自己的扩展：harnix-app、settings、plugins、
                       observability、devices、metrics（用量记账）、flow 与 schedule（可选）、
                       devtools（开发用的 profile 才有）、packages
crates/carrier/*       扩展包的两个载体：inproc（模式 2）、proc（模式 3），以及它们共用的部分
crates/pkg、pkg-port、pkg-host、pkg-vm、pkg-proc
                       扩展包：清单、签名与商店、端口、宿主核心、wasmtime（唯一链它的地方）、扩展进程
crates/client          应用自己的工具链接的轻量客户端
crates/flow            harnix-flow，流程库：定义、运行、内核与派工器，会话经 SessionHost；
                       不链 Harnix 也不链 Agix，可以整个拷走
crates/cli             `harnix` 二进制：全部第一方扩展，带流程、定时与开发工具
crates/testapp         给测试用的应用
ui/packages/           @harnix/core（协议、客户端、会话状态）、@harnix/react（宿主 API、贡献注册表、i18n、tokens）、
                       @harnix/shell（外壳核心）、每个第一方扩展一个 UI 包（@harnix/harnix-app、flow……）、
                       @harnix/testkit，@harnix/ext-sdk 与 @harnix/ext-kit（扩展包在 iframe 里的页面用）
templates/             app（新应用）、desktop（Tauri 壳）
examples/hello-app     照应用的方式做的一个应用
examples/packages/showcase  每样东西都有一个的扩展包
tests/live/            LIVE 测试：Playwright Test 对着真二进制
agix/                  Agix（子模块）
```

## 在 Harnix 上二开

在 Harnix 的检出里跑 `node scripts/new-app.mjs <名字> <目录>` 建一个——它复制 `templates/app`、改名、写好 `[brand]`、打印接下来要敲的命令——
把 `harnix/` 加成唯一的子模块（`git submodule update --init --recursive` 带上 Harnix 依赖的一切），
照 [原生扩展](harnix-ext.md) 做：前半是指南，后半是它用到的每个接口。应用只认 Harnix——crate `harnix`、
`@harnix/*` 的包——问题与需求都提 Harnix 的 issue。`examples/hello-app` 是一个完整的应用：两个 space（其中一个是三个部分都有的扩展：后端、界面与自己的 Agix 插件——一条命令、一个后端调的函数）、自己的实例、一个带结果卡片的
长任务、自己的 HTTP 路由和 WebSocket、一张审批卡片、自己的品牌。

```rust
fn main() -> anyhow::Result<()> {
    harnix::App::builder()
        .name("hello-app", env!("CARGO_PKG_VERSION"))
        .extensions(harnix::first_party::standard())   // Harnix 自己的扩展
        .extension(Greeter::default()).ungranted()     // 你的
        .run()
}
```

三种模式，没有分开的产品版本：

| 模式 | 是什么 |
|---|---|
| 模式 1 | 纯 Rust 应用：你的原生扩展加第一方扩展，不装任何东西 |
| 模式 2 | Rust + 进程内的扩展（扩展包，WebAssembly 跑在产品自己的进程里）。**缺省**——原生扩展加模式 2 就是 `harnix` 自己发布的形状，也是建议产品采用的形状 |
| 模式 3 | Rust + 每个扩展一个进程（每个扩展包一个沙箱里的进程），给高安全的场景。不是缺省：在 `[ext.packages]` 里写 `carrier = "process"` 选它 |

要做什么、写什么、去哪看：

| 想要 | 写什么 | 看哪里 |
|---|---|---|
| 后端行为 | 一个原生扩展（`harnix::ext::Extension`）：方法、主题、路由、原生工具、scene、模板 | [原生扩展](harnix-ext.md) |
| 自己的界面 | 一个 space 和贡献（`spaces/*/ui`，构建进外壳） | [贡献点](contribution_points.md) |
| 自己的样子 | `[brand]`、主题 tokens、语言包 | [原生扩展](harnix-ext.md) |
| 让 Agent 按流程干活 | 流程：站、skill、规则、策略、门禁、钩子 | 流程 space 的「参考」页、`crates/flow/docs/guide.*.md` |
| 桌面应用 | `templates/desktop`（Tauri 2，本地或连远程） | `templates/desktop/README.md` |
| 让别人往产品里装东西 | 扩展包：一个签了名的 `.hxext`，WebAssembly 后端、Agix 插件、隔离的界面——在你的进程里（模式 2）或各一个进程（模式 3） | [扩展包](harnix-ext-package.md) |
| 对着真二进制的测试 | `@harnix/testkit`：回放模型调用，接口与浏览器测试 | [测试](testing.md) |

profile 说明这个进程是什么，命令行开关覆盖它：

```toml
[brand]
name = "Hello"
icon = "brand.svg"
product_id = "hello-app"            # 状态在 ~/.hello-app

[extensions]
off = ["flow"]                      # 链进来、但要关掉的扩展，连同它们的行

[ext.greeter]                       # 每个扩展自己的一节
```

| 开关 | 意思 |
|---|---|
| `--profile` | 上面那份 profile；每一节都有所有者，都拒绝它不认识的键 |
| `--port` / `--host` | `4080` / `127.0.0.1`；绑非回环地址要 TLS 和已配对的设备 |
| `--engine-dir` | 引擎的目录：缺省是程序状态目录下的 `engine/` |
| `--data-dir` | 项目在哪：`$HARNIX_DATA_DIR`，再是 `~/Documents` |
| `--ui-dir` / `--headless` | 从某个目录提供界面 / 不提供界面 |
| `--launch-link` | 令牌不进页面：浏览器从一次性链接进来 |

程序自己的状态在 `~/.<product_id>/`（缺省 `~/.harnix`，`HARNIX_STATE_DIR` 可以挪走），引擎的目录在它里面（`engine/`）；项目在
`~/Documents/`，里面不藏任何东西；项目自己的设置与数据在它的 `.harnix/` 里。

## 文档

| 文档 | 讲什么 |
|---|---|
| [概念与架构](concept_and_architecture.md) | Harnix 是什么——框架与第一方扩展——由哪些部分组成、每条边界为什么在那儿 |
| [应用开发](app-development.md) | 总览：三种模式（模式 1 纯 Rust；模式 2 Rust + 进程内的扩展，缺省；模式 3 Rust + 每个扩展一个进程，给高安全场景），它们的资源、安全、目标市场，怎么选，代码怎么分层 |
| [原生扩展](harnix-ext.md) | 用 Rust 在上面做应用：指南，以及每个类型、方法、profile 键、开关、目录、主题 |
| [扩展包](harnix-ext-package.md) | 写一个扩展包（模式 2 / 3）：包、清单、WIT、界面、信任、商店、工具、两种载体，以及它的接口 |
| [Harnix app](harnix-app.md) | Harnix app：首页、会话 space 与项目 space，它们的 profile 开关，怎么做出来的；右栏的上下文与输出、流程 space、设置里的诊断，以及每一样从哪读 |
| [贡献点](contribution_points.md) | 界面的贡献点，由代码生成 |
| [测试](testing.md) | LIVE 测试框架：检查的分层、运行器与拓扑、录像、覆盖表、给应用用的 testkit |
| [流程库的嵌入指南](../crates/flow/docs/embed.zh-CN.md) | 把流程库接进别的宿主：它要什么、`SessionHost`、写在哪、版本与格式、怎么拷走 |
| [术语](glossary.md) | 用词，一个词一个意思 |

在 Harnix 上做应用的项目提的需求记在 [GitHub issue](https://github.com/harnixai/Harnix/issues) 里，每个项目一个标签
（代码里用的编号与 issue 的对照在 [docs/issues](issues/README.md)）。

## 测试

```sh
scripts/check.sh                # 这台机器能跑的每一层，便宜的先跑
scripts/check.sh --fast         # 跳过模型和浏览器
scripts/check.sh --only api     # 只跑一层
scripts/prune.sh                # 清构建缓存：跑一次全量要约 15 GB 空余
```

LIVE 测试把真二进制当黑盒：`api` 用它自己的协议驱动后端，`ui` 在 chromium 里像人一样操作界面；模型调用缺省从录像回放，
加 `--live` 用真模型。**不要跑 `cargo test --workspace`**：会连带跑吸收进来的 Agix crate。Agix 的测试在 Agix 里跑。

## 安全与免责

Harnix 处于开发者预览期，没有经过独立审计。运行之前请先读这一节。

- **Agent 在你的机器上执行。** 通过 Harnix，Agent 能以你的权限运行命令、读写文件。缺省下它的工具调用要先问你，你批准的就会执行。
  请在你愿意让它改动的机器与项目目录里运行，并留好备份。
- **信任分级。** 扩展包与 Agix 插件按签名和你的同意记录所给的级别运行：包里的 WebAssembly 每次调用都对着你同意的范围检查；
  插件的脚本在引擎里跑，按签名者信任；原生扩展是产品自己的代码，不在沙箱里。
- **模式 3 的沙箱因平台而异。** macOS 用 `sandbox-exec`，Linux 用 Landlock，有些保证（比如挡住对产品进程发信号）要较新的内核。
  套不上沙箱时 Harnix 拒绝拉起进程；不支持 Windows。沙箱是一层防护，不是隔离的证明（[概念 §6.6](concept_and_architecture.md)）。
- **信任发布者就是信任他的原生代码。** 包里的 `.cwasm` 是发布者编好的机器码，Harnix 无法重编；信任一位发布者，就是让他编的东西在你的进程里
  （模式 3 是在沙箱进程里）运行。
- **隐私。** Harnix 本身不发遥测。用量账本只在本机、不含内容、可关可清。唯一的缺省出站地址是扩展商店，只在你打开商店时用。
- **不提供担保。** Harnix 按 Apache-2.0 许可「按原样」提供，不附带任何形式的担保；Agent 用你给它的权限做了什么，作者不负责。

漏洞请私下报告：[SECURITY.md](../SECURITY.md)。

## 参与贡献

[CONTRIBUTING.md](../CONTRIBUTING.md) 写了怎么构建、`scripts/check.sh` 跑什么、拉取请求要带什么；参与的人都遵守[行为准则](../CODE_OF_CONDUCT.md)。

## 许可

[Apache-2.0](../LICENSE)。
