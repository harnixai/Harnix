# Harnix 原生扩展：用 Rust 在 Harnix 上做应用

[English](harnix-ext.en.md)（指南部分 §1–§14）

> 读者：在 Harnix 上做产品的人（Helm、IPDrun、Grabix，以及以后的应用）。
>
> 这是**原生扩展**的文档：用 Rust 写扩展，把 Harnix 装配成一个产品。原生扩展是模式 1（纯 Rust 应用）的全部，
> 也是模式 2 / 3 里产品自己那一半——产品自己的领域逻辑写成原生扩展，第三方的东西装成扩展包。
> 三种模式怎么选见 [应用开发](app-development.md)；扩展包（WASM 扩展）怎么写见 [扩展包](harnix-ext-package.md)；
> Harnix 自带的 Harnix app（首页、会话、项目）、流程 space 与设置里的诊断见 [Harnix app](harnix-app.md)。
>
> 分两部分。**第一部分（§1–§14）是指南**：怎么做、为什么。**第二部分（§16 起）是接口清单**：每个类型、方法、
> profile 键、命令行开关、目录、线上方法与主题、贡献点的形状，以及迁移时要知道的缺口。指南讲到接口就链到第二部分，不重复。
>
> 示例就是真实的签名：`examples/hello-app` 是能编译、有测试的完整例子（它的 greeter 是三个部分都有的范例：B `app/`、A `agent/`、C `ui/`；A 部分还有 Rust 一层的原生 `Tool`（带权限）、`ToolHook`、`SceneLayer`，在 `app/src/main.rs` 的 `engine_pieces`），`templates/app`、
> `templates/desktop` 是起步用的模板。`crates/testapp` 是**测试夹具**：LIVE 套件驱动的、有些故意失败的扩展，用来验证接口的行为，不是该照着写的范例。用词照 [术语](glossary.md)。为什么是这个形状见 [概念与架构](concept_and_architecture.md)。

### 一个扩展的三个部分

一个扩展是**一个身份**（授予、审计记在它名下），带至多**三个部分**，任意组合。第一部分的章节按部分排：

| 部分 | 是什么 | 本文 | 扩展包里对应 | 接口清单 |
|---|---|---|---|---|
| **B 后端部分** | 业务逻辑、数据、与 Harnix 和 Agix 的互通：`Extension` + `Registrar`（原生）或 WASM 组件 | §5（会话 §7 是它的主要对象） | [扩展包](harnix-ext-package.md) §4 | §17、§18、§21 |
| **A Agent 部分** | 一个 Agix 插件：提示词与场景、skill、agent 类型、脚本与钩子、`[[command]]`、`[[function]]`、`[[mcp]]`、`x-harnix-*`；原生扩展另有 Rust 一层 | §6（选型表 §6.4、钩子次序 §6.5） | 同上 §5 | §17.3 |
| **C 前端部分** | 工作台的贡献点：编进外壳的 UI 包（原生）、进页面的模块、iframe 面与行内点（扩展包） | §8 | 同上 §6 | §22 |

载体（原生、WASM 同进程、WASM 进程）只在 B 里有；三种模式只改变 B 在哪跑（[应用开发](app-development.md) §0 的「三个部分 × 三种模式」）。
方向只有一个：Harnix 调 Agix。**Agix 插件从不调 Harnix**：没有宿主 JS 库，没有回调；A 要读宿主状态，就写原生的 Rust 一层；要宿主的数据进 A，由 B 经 `engine.*` 把它交过去。

---

## 1. Harnix 是什么

**Harnix 是 Agent 应用的公共底座**：一个框架，加上用这个框架做的一组第一方扩展（Harnix app 的首页、会话 space 与项目 space、
观测、设置、设备……）。你做的产品是框架上的另一组扩展，和第一方扩展同一种做法，只是更大。
你的应用只认 Harnix：仓库里一个子仓 `harnix/`，代码里一个 crate `harnix`（前端是 `@harnix/*` 的包）。
Agent 引擎是 Harnix 带进来的，你不单独引入它、不钉它的版本，也不直接找它。

| 层 | 管什么 | 你要不要改它 |
|---|---|---|
| **Harnix**（含它带的 Agent 引擎） | 轮次循环、工具、权限、上下文、压缩、Agix 插件；会话的持有与追赶、多设备、授权、传输、外壳、space、实例管理 | 不 fork。缺什么、哪里坏了，提 Harnix 的 issue（§2.1）；公共改动在 `harnix/` 子仓里做、回推 |
| **你的应用** | 领域服务、数据库、产品面板、场景与原生工具、品牌 | 全是你的 |

运行时按四层组织：

```text
Harnix 进程
 ├─ 实例 main（进程内）             ← 隔离单位：数据根、设置、provider、MCP、插件、场景
 │   ├─ 会话 a                      ← 一条轮次循环，同一时刻至多一轮
 │   │   └─ 后台任务：子 Agent、后台 Shell、定时唤醒……
 │   └─ 会话 b
 ├─ 实例 research（进程内，你的扩展按模板建的，带你的原生工具）
 └─ 实例 sandbox（daemon，本机另一个进程，配置完全独立）
```

界面是三栏：左栏是 space 入口与条目，中区是所有 space 共用的对话，右栏是当前 space 的页签。
**一个 space 有三个部分，任意组合**：

| 部分 | 你写什么 | 在哪跑 |
|---|---|---|
| 前端 | React 组件 + 注册（一个 UI 包） | 浏览器 |
| 后端 | 一个 Rust `Extension` | Harnix 进程内 |
| Agent | 原生工具、场景层（经扩展的 `engine()`，类型从 `harnix::engine` 取）；或 Agix 插件（运行期包） | 实例里 |

**有几件事是写死的，你改不了，也不该想改**：传输的通道语义、授权（默认拒绝）、中枢（会话的唯一
持有者，「中枢永远比任何客户端先订阅」）、装配顺序。这些正是「刷新不丢内容、多设备一致、turn 不挂
在连接上」的来源。

**扩展是一个概念，三种载体**：原生（本文，Rust 编进二进制，信任按出身）、WASM 同进程（模式 2，缺省）、WASM 进程（模式 3，选用）。
后两种是扩展包，由第一方扩展 `packages` 代为登记，权力来自人的同意；它们登记进的是同一张路由表。
要让别人往你的产品里装东西（第三方的工具、界面、后端逻辑），见 [应用开发](app-development.md) 与 [扩展包](harnix-ext-package.md)：
Harnix 自己发布的二进制缺省就带模式 2；你的产品用 `harnix::first_party::standard_with(..)` 或自己列 `packages` 即可。

## 2. 什么写在应用里，什么放进 Harnix

> **只有在公开契约之上做不出来，或者做出来会破坏 Harnix 不变量的东西，才进 Harnix。**

两个应用都要，不等于要进 Harnix。先在你的应用里用扩展接口做；等两份实现证明是同一个形状，再提议
收进 Harnix。

| 例子 | 放哪 | 为什么 |
|---|---|---|
| 交易、关注组、需求规格、工位、xflow | 应用 | 领域的东西 |
| 通用的流程引擎：站、工作项、出口条件、返工、租约 | Harnix 的可选第一方扩展 `harnix-ext-flow`，应用列进去才有 | IPDrun、XOps 两份实现是同一个形状；流程**定义**和领域的站仍在应用里。站的会话可落到任一实例、模板实例、space 与模型，经结构化输出交付、经权限规则限写。Harnix 自己的二进制带它；`harnix` 门面不带（§23） |
| sqlite 运行态、git 原语、代码扫描 | 应用 | 扩展自己选库、自己管数据 |
| 批准卡（交易要人点头） | 应用 | 扩展接口够用，做法见 §10.1 |
| MCP 服务端、角色令牌 | 应用 | Harnix 暂不提供，见 §10.4 |
| 无头会话、tap、OnBusy | Harnix | 要和客户端共用排队与 `seq`，在外面做不出来 |
| 会话和 space 的对应关系 | Harnix | 各写一份就会串会话 |
| 一个通用的界面组件缺了个开关 | Harnix（回推） | 契约的一部分 |

### 2.1 问题与需求：只提 Harnix 的 issue

缺一个能力、碰到一个缺陷，不管它最后落在哪一层，都在 [Harnix 的 GitHub issue](https://github.com/harnixai/Harnix/issues)
里提：标题 `<项目>-NN：一句话`，打上你项目的标签，正文写现象或需求（带代码位置）、想要的接口、验收方式。
在哪一层实现、要不要改引擎、什么时候进哪个版本，由 Harnix 决定；落地后 issue 里回复提交与版本标签，你升级 `harnix/` 子仓就拿到。
应用不跟踪引擎的版本，也不在引擎那边开分支。

## 3. 应用仓库长什么样

```text
<app>/
├── Cargo.toml              workspace 根，唯一的锁文件
├── Cargo.lock
├── harnix/                 子仓 → Harnix（唯一的子仓；--recursive 带上它依赖的一切）
├── app/                    bin crate：main.rs 里 App::builder()…
├── spaces/
│   └── <x>/
│       ├── backend/        Rust crate，实现 harnix::ext::Extension（可选）
│       ├── agent/          原生工具与场景，可以并进 backend（可选）
│       └── ui/             pnpm 包：React 组件 + register()（可选；模板带 spaces/hello/ui）
├── pnpm-workspace.yaml     packages: spaces/*/ui（不收 harnix/ui/packages/*，见下）
├── pnpm-lock.yaml          应用自己的锁
├── .gitignore
├── profiles/<app>.toml
└── scripts/build.sh        pnpm build → cargo build
```

**只有 `harnix/` 一个子仓。** 它依赖的东西（包括 Agent 引擎）由它自己带，`git submodule update --init --recursive`
一次取齐，版本永远是这一版 Harnix 测过的那一份。你要的改动不管在哪一层，都提 Harnix 的 issue（§2.1）。

**两个 pnpm workspace，互不相交。** `harnix/` 用它自己的（`pnpm --dir harnix install`，外壳在那里构建，Vite
把 `react`、`@harnix/react`、`@harnix/core` 去重到外壳那一份）；应用根下自己的 workspace 只收 `spaces/*/ui`
和测试包，`@harnix/react` 用 `link:../../../harnix/ui/packages/react` 引进来，`react` 的版本写成和 Harnix 一样。
退路是根 workspace 收 `harnix/ui/packages/*`、只装一次。
照这样做还要知道三点：

- 两边都要装：模板的 `scripts/build.sh` 先 `pnpm --dir harnix install`，应用根有 `pnpm-workspace.yaml` 时再 `pnpm install`，然后才构建外壳——
  外壳构建要从应用的 workspace 里解析 space 的 import（第三方包也是）。
- 类型检查：`@harnix/react` 的 `exports` 指向 `.ts` 源码，应用的 `tsc` 会一起检查它，所以应用的 tsconfig 要有
  `allowImportingTsExtensions`（继承 `harnix/tsconfig.base.json` 就有；继承自己的 base 时自己加）。
- 组件测试里的两份 React：见 §12。

Cargo 这边要知道三件事：

1. 应用的 workspace 把 `harnix/crates/*`、`harnix/crates/ext/*` 与 `harnix/crates/carrier/*` 收为**成员**，
   `exclude = ["harnix/agix", "harnix/crates/ext", "harnix/crates/carrier", "harnix/crates/testapp"]`：
   crate 分在 `ext/`、`carrier/` 两层之后，只写 `harnix/crates/*` 不够，Cargo 会把没有清单的 `crates/ext` 当成成员而报错。
2. 根 `Cargo.toml` 里有一段带标记的区块，由 `harnix/scripts/sync-app-deps.mjs` 生成，**不要手改**。它把
   Harnix 的 crate 需要的依赖指到以应用根为基准的路径。升级 Harnix 之后重新跑一次。你自己的 crate 只写
   `harnix = { workspace = true }`，用不着这一段里的其他名字。
3. `[profile.release]`、`[patch]` 写在应用根，Harnix 根目录里的那些对你不生效。模板里已经带好了。

**profile 是产品不写代码就能定的那一半**，一个产品一份（`profiles/<app>.toml`）：

| 段 | 定什么 |
|---|---|
| `[brand]` | 产品是谁：名字、图标、程序自己的目录 `~/.<product_id>`（§5.4、§8.6） |
| `[shell]`、`[ui]` | 外壳的几样行为；界面从哪来、扩展包的界面进不进页面（§13） |
| `[extensions]` | `off`：关掉链进来的扩展，连同它的行一起撤；`default_space` |
| `[engine]` | `main` 实例的场景与模型 |
| `[[instances]]`、`[[instance_templates]]` | 固定的实例；界面能按它建实例的模板（§6.2） |
| `[ext.<id>]` | 你的扩展自己的节，`Extension::Config` 读；密钥只写引用（`{ credential = "helm/quote-api" }`） |
| `[ext.packages]`、`[ext.plugins]` | 扩展包的宿主（商店、开发模式、载体、沙箱）、Agix 插件的界面模块 |
| `[transport]` | 怎么监听 |

全部的键、缺省与例子见 §18。**每一节有一个所有者**：没有所有者的节、节里不认识的键，都拒绝启动并说是哪一行；
`[ext.<id>]` 的内容由那个扩展的 `Config` 类型读，你的扩展可以选择拒绝未知键（第一方的一律拒绝）。

## 4. 起步：从模板建一个应用

1. 在 Harnix 的检出里跑 `node scripts/new-app.mjs <name> <dir>`：复制 `templates/app`、把 `myapp` 改成 <name>、写好 profile 的 `[brand]`、生成依赖块，并打印接下来要敲的命令；
   然后在 <dir> 里 `git init`、`git submodule add` 加上 `harnix/`、`git submodule update --init --recursive`。
   （手工的做法：复制 `harnix/templates/app`、自己改名。）
2. 加上 `harnix/` 之后跑 `node harnix/scripts/check-pins.mjs .`；换了 Harnix 的版本就再跑一次 `node harnix/scripts/sync-app-deps.mjs .`。
3. `scripts/build.sh`，然后 `./target/release/<app> --profile profiles/<app>.toml`。
4. 打开启动链接，看到的是你在 `main.rs` 里列进去的第一方扩展的界面：模板列的是 `harnix::first_party::standard()`——
   Harnix app 的首页、会话、项目三个 space（[Harnix app](harnix-app.md)），头像即设置。
   底部的流程 space 只在你列了 `flow` 扩展时出现（§23）。
5. 模板带着一个 space：`spaces/hello/ui`（界面入口 `src/index.tsx`），以及应用自己的 pnpm 工作区
   （`pnpm-workspace.yaml`、`pnpm-lock.yaml`）与 `.gitignore`。改它的名字，或在 `spaces/` 下再加一个，在
   `app/src/main.rs` 里 `.extension(...)` 加上后端；界面入口 `spaces/<x>/ui/src/index.tsx` 由模板的 `scripts/build.sh` 自动接进构建（§8.2）。
6. 在 profile 里写上 `[brand]`；不要某个第一方扩展就不列它，或者 `[extensions] off = ["observability"]`。

## 5. 后端部分（B）：写一个扩展

> B 是扩展的业务逻辑与数据，以及它与 Harnix、Agix 的互通。它给 Agent 的是工具与事件钩子（§6.1、§6.5），**不碰提示词**——提示词是 A 的（§6）。
> 载体只在这里：原生（本章）、WASM（[扩展包](harnix-ext-package.md) §4）。

### 5.1 最小的扩展

```rust
use harnix::prelude::*;
use serde::Deserialize;

#[derive(Default)]
pub struct Watchlist;

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Config {
    db: String,
    quote_api_key: Option<CredentialRef>,  // { credential = "helm/quote-api" }；没有 Default，缺省要 Option
}

struct State { db: Db, key: Option<harnix::Secret> }

#[derive(Deserialize)]
struct ListParams { filter: Option<String> }

#[harnix::async_trait]
impl Extension for Watchlist {
    type Config = Config;                  // [ext.watchlist]；没有配置写 ()

    fn manifest(&self) -> Manifest {
        Manifest::new("watchlist", env!("CARGO_PKG_VERSION"))
            .disclosure("读写关注组；提供「关注组」space")
    }

    fn register(&self, r: &mut Registrar<'_, Config>) {
        // 全名 watchlist.list；缺省谁都不能调，这里给设备
        r.method("list")
            .access(Access::device())
            .describe("关注组列表")
            .schema(serde_json::json!({"type": "object"}))   // 可选，进诊断页
            .handler(list_groups);                           // 参数按类型反序列化，不符返回 INVALID_PARAMS
        r.topic("groups").published();                       // watchlist.groups；推整值快照
        r.topic("job").param("job_id").published();          // 带参数：每组参数一个值
        r.space(SpaceDecl::new("watchlist"));
    }

    async fn start(&self, cx: ExtensionContext) -> anyhow::Result<()> {
        let cfg: Config = cx.config()?;                                  // [ext.watchlist]
        let key = match &cfg.quote_api_key {
            Some(r) => Some(cx.credentials().get(&r.credential).map_err(anyhow::Error::msg)?),
            None => None,
        };
        let db = Db::open(cx.data_dir().join(&cfg.db))?;                // 数据目录是你自己的
        cx.provide(State { db, key });                                   // handler 里用 call.state::<State>()
        cx.topics().publish("groups", serde_json::json!({}), Vec::<Group>::new()).await?;
        Ok(())
    }
}

async fn list_groups(call: Call, p: ListParams) -> Result<Vec<Group>, RpcError> {
    call.state::<State>()?.db.groups(p.filter)
}
```

```rust
// app/src/main.rs
fn main() -> anyhow::Result<()> {
    harnix::App::builder()
        .name("helm", env!("CARGO_PKG_VERSION"))
        .extensions(harnix::first_party::standard())
        .extension(watchlist::Watchlist::default()).ungranted()   // 不要特权就 ungranted；要就 .grant([...])，见 §5.2
        .extension(trade::Trade::default()).ungranted()
        // .credentials(MyKeychain)       // 默认读环境变量
        .run()
}
```

### 5.2 `Extension` 的全貌，与能力

trait 的函数分两类（每个何时调、做什么见 §17.2）：

- **`manifest` 与 `register`** 只**声明**这个扩展有什么：各调一次，不该有副作用。扩展包的描述由 `packages` 照清单拼，
  原生扩展的描述就是 `register` 说出来的——同一个 `ExtensionDescriptor`、同一条宿主路径。
- **生命周期函数**（`migrate`、`start`、`stop`）做事。

**启动顺序**：注册（同时查授予）→ 按顺序 `migrate` → 建实例 → 按顺序 `start` → 开始服务。所以 `start` 里实例已经在，监听还没开。

**退出**：Harnix 自己接 SIGINT 与 SIGTERM，走同一条收尾，倒序调 `stop`。扩展不要在 `start` 里另装 SIGTERM 处理：两边都会收到信号，
扩展那份会抢在 `stop` 前面把进程带走。

**失败只影响你自己**：注册冲突、`migrate` 失败、`start` 失败，都只停用这个扩展和它的方法、路由、
space、实例，其余照常启动，原因写在诊断页。所以 `start` 里别吞错误：返回 `Err`，让诊断页说清楚。
已经交给 `main` 的引擎贡献摘不掉，留到下次启动，诊断写明。

**`ExtensionContext` 是扩展拿到的全部**：配置、数据目录、凭据、主题，以 `ext:<id>` 的身份经同一个准入点调方法，会话（§7）与实例（§6），
进程监听的地址（全表见 §17.5）。**没有**中枢、没有直连实例的 `EngineLink`、没有路由表与授予表：所有会话操作都经过中枢，这正是
「刷新不丢、多设备一致」对扩展也成立的原因。

**诊断**：`harnix.extensions`（每个扩展的信任、载体、版本、授予、行数、停用理由）与 `harnix.diagnostics`（每行的所有者、谁能调、范围、schema）
是排查扩展的第一处；profile 里没有对应扩展的 `[ext.<id>]`（拼错的节）也在那里。

**能力：特权是有名字的授予，没有「第一方」这一类，也没有按 id 给的特权。**

- 扩展在 `Manifest::requires([...])` 里写它**必须**有的能力，`optional([...])` 里写有了更好的（没给就按 `cx.grants().has(..)` 降级）。
  产品在装配时 `.extension(e).grant([caps::...])` 授予，或 `.ungranted()`。
- **启动时检查，违反就拒绝启动**并写明扩展与能力：`requires` 的每一项都要授予；授予的必须是内核目录（`harnix::caps`）或某个已链进的
  扩展声明过的 `native` 项，并且在 `requires` / `optional` 里——多给的特权是看不见的特权。
- 内核目录列在 §17.4；要新的能力，在 `Manifest::defines(CapabilitySpec::new("<id>.<名>", 披露))` 里声明，自己的行用 `Access::capability(..)` 要求它，
  授予照常在装配时写。例：IPDrun 的 `billing` 声明 `billing.charge`，只让持有它的扩展调某几个方法，不改 Harnix。
- 能力只在三处查：路由器（`Access::requires`）、`ExtensionContext` 的服务（调用时查，缺了答 `REFUSED`，`data.capability` 写明是哪项）、
  实例登记表的拥有者检查。
- **设备自己永远没有能力。** 设备调你的方法，你以自己的身份、用自己的能力去调内核或引擎；两次调用各判定一次，审计里是一棵树。
  `Manifest::disclosure` 写明你替设备做什么。

### 5.3 方法、主题、路由的规矩

- 方法名在 `<扩展 id>.*` 下，参数与返回带 schema。**名字的所有者是已登记的、与它整段前缀匹配的最长 id**：原生 `example` 与扩展包
  `example.showcase` 不能同时登记，冲突时原生优先。
- 主题推**整值快照**，不推增量。要按对象订阅就带参数：`trade.job { job_id }`。`.published()`：你推整值；`.computed(every, f)`：有人订时才算、变了才推。
- **一行对谁开放，写在 `Access` 上**（§17.4）。方法缺省谁都不能调。要记住两个写法：
  - `Access::device()`：**只对设备（与内核）**，不含扩展。「人经界面做的决定」都该是它：批准、授予、设置、配对、系统动作。别的扩展、
    扩展包、引擎都调不了它。
  - 扩展也要调的行，**明写 `Access::device().with_extensions()`**：`Access::extensions()` 是只有扩展，`Access::capability(c)` 是只有持有能力 c 的扩展，
    `Access::only(id)` 是只给某一个扩展。
  - 主题缺省设备与任何扩展可订。
  - 扩展包被收窄到它自己的 space，也够不着不对扩展包开放的行；你的行默认不对它们开放，除非你写了 `with_extensions()` 并且它在同意记录的 `calls` 里。
- 自有路由挂在 `/ext/<id>/` 下：`r.route(prefix, access, handler)`，用 `harnix::ext::http::axum::router(axum::Router)` 包一个 axum 路由。
  与界面同源，准入走同一套授权（带握手拿到的 `credential`：`Authorization: Bearer …` 或 `?credential=`；回环上也认
  进程令牌与启动链接的 cookie）；一个扩展的路由共用一种 `Access`。它**不享受**拓扑无关、`seq` 追赶这些保证，所以只在 Harnix 通道不合适
  时用（§9）。`r.static_dir(prefix, dir, access)` 出只读目录。

### 5.4 数据与迁移

Harnix 只管什么时候迁、失败了怎么办，不管用什么迁。数据库、迁移工具、连接池你自己选。你的数据放在
`cx.data_dir()`（`~/.<product_id>/ext/<id>/data/`）里，和 Harnix 的账本分开。`migrate` 迁的是**你自己的**数据，不是 Harnix 的。
没有 `--dry-run` 和备份钩子，要的话在你的 `migrate` 里自己做。

**目录的规矩**（维护者 2026-10-26 定）：

- 程序自己的配置与状态（令牌、设备、`kernel/spaces.json`、`kernel/instances.json`、实例数据根、各扩展的
  `data_dir`）放 `~/.<product_id>`，不配 `[brand]` 就是 `~/.harnix`；`HARNIX_STATE_DIR` 能挪。
- 项目根（选项目从这里开始、新项目建在这里）是 `cx.projects_dir()`：缺省 `~/Documents`，`--data-dir` / `HARNIX_DATA_DIR` 能改。
  Documents 里只放项目，不放隐藏目录。
- 项目里，项目自己的数据与配置一律放项目数据目录 `<项目>/.harnix/`（引擎的项目层也在这里），不另开别的目录。带品牌的应用的是
  `<项目>/.<product_id>/`（`[brand] project_dir` 可另起名，§18），引擎、Harnix 和扩展都用它：扩展从 `cx.product().project_dir()`
  读名字、`cx.product().data_dir_of(项目)` 拿路径，不写死 `.harnix`（`harnix::engine::PROJECT_DIR` 只是 Harnix 自己的名字）。
  引擎在里面占着设置、agents、hooks、rules 等，它这台机器、这个用户的数据（记忆、scratchpad、`teams/`、遥测、超长工具结果）都在 `state/` 下，
  `.gitignore` 里它只维护 `state/`、`settings.local.json`、`mcp.local.json` 三行；扩展用自己的子目录（流程用 `runs/`、`flows/`，与 `state/` 平级）。
  `state/<product_id>/` 是引擎留给产品的，Harnix 这一版不用。沙箱里的命令在这里只写得了引擎的 `state/scratchpad/`、`state/memory/`，
  扩展的子目录由扩展自己（宿主进程）写。引擎的 worktree 不在这里，在仓库根的 `.wkts/`。

## 6. Agent 部分（A）

A 是扩展交给 Agent 的东西：改提示词、加 skill 与 agent 类型、给模型与人用的命令、挂在工具调用与提示组装上的钩子。分两层：

| 层 | 是什么 | 在哪写 | 能读宿主状态吗 |
|---|---|---|---|
| **Rust 一层** | Harnix 形状的「Agix Rust 插件」：`SceneLayer`、`Tool`/`ToolProvider`/`ToolHook`、`PromptGate`；在本进程执行 | 只有原生扩展，§6.1 | 能 |
| **包一层** | 一个 Agix 插件包：QuickJS 脚本与钩子、skill、agent 类型、`[[command]]`、`[[function]]`、`[[mcp]]`、宿主的 `x-harnix-*` 段 | 原生扩展用 `EngineContribution::agent_package` 带一个，作为宿主自带插件；`.hxext` 的 `agent/`；单独装的 Agix 插件就是只有 A 部分的扩展。§6.3 | 不能 |

- **方向只有 Harnix → Agix。** Agix 插件里的脚本、命令、函数调不到 Harnix：没有宿主 JS 库，没有回调。A 要读宿主状态（会话、设置、扩展自己的数据）只能用 Rust 一层；B 要驱动 A，用 `engine.plugin.call` 调它的 `[[function]]`（§6.3）。
- **范围。** 一个 A 部分现在作用于它所在实例的每个会话；收窄到扩展自己的 space 要等 harnixai/Agix#100。skill 已经按 space 给（[扩展包](harnix-ext-package.md) §5）。
- 选哪种机制见 §6.4，工具调用上几个钩子的先后见 §6.5。§6.2（实例）说的是给 space 一台实例，A 的两层都装在实例里。

### 6.1 Rust 一层：给 `main` 加原生工具和场景

扩展的 `register` 里 `r.engine()` 拿到一个 `EngineContribution`，里面放要给 `main` 实例的东西。类型都是 Harnix 自己的词，从 `harnix::engine` 取，
**没有 Agix 的类型**，不用另加依赖：

| 要写什么 | 类型 |
|---|---|
| 原生工具 | `harnix::engine::Tool`（`spec()`、`permission()`、`call(ToolCx, Value)`）、`ToolSpec`、`ToolOutput`、`ToolError`、`Permission` |
| 给实例的每个会话提供工具 | `harnix::engine::ToolProvider`（`tools()`、可选 `hooks()`、可选 `changes()`，都不带参数：工具集是实例级的，不按会话定） |
| 一次工具调用之前的拦截 | `harnix::engine::ToolHook`：`HookDecision::{Proceed, Block, AddContext}`；`ToolCallFacts` 带 `name()`、`input()`、`session_id()`、`depth()`、`cwd()` |
| 场景 | `harnix::engine::SceneLayer`（建在 `SceneBase::builtin("harnix")` 之类的底上：`.prompt(..)`、`.tool(..)`、`.interactive(..)`、`.requires_project(..)`、`.auto_name(..)`、`.prompts_from(source)`）；`PromptText::plain(..)`/`cached(..)`、`.with_source(..)`/`.source()` |
| 拦截人的消息 | `harnix::engine::PromptGate`：`PromptDecision::{Proceed, Block}` |

完整的例子是 `examples/hello-app`（`app/src/main.rs` 的 `engine_pieces`：一个带 `Permission::Ask` 的原生工具、一个拦 `rm -rf` 的 `ToolHook`、一个 `SceneLayer`）；`crates/testapp` 是测试夹具，里面有 `PromptGate` 的用法（`Blocklist`）。

```rust
fn register(&self, r: &mut Registrar<'_, ()>) {
    r.engine().scene(research_scene());
    r.engine().provider(Arc::new(QuoteTools::default()));
}
```

多个扩展的贡献由 Harnix 按装配顺序组合。`r.engine_everywhere()` 是给**每一台进程内实例**的：只许工具提供者（不带钩子）；场景、门、钩子、agent 包只属于 `main`，放进 `engine_everywhere` 会在注册时被拒。**引擎贡献是原生才有的**：扩展包不能给引擎贡献，只能经清单的 `[[tool]]`
与 `agent/` 装进产品的实例（见 [扩展包](harnix-ext-package.md)）。

没有 Agix 自己类型的逃生口：贡献只用上面这些词，引擎的变化由 Harnix 吸收。

这些贡献都在**本进程**里执行：引擎（进程内的或 spawn 的 daemon）经它的 daemon 链路向 Harnix 要工具的执行、钩子与门的裁决，所以两种载体上行为一致。
几条规则：

- **工具集是实例级的**：`ToolProvider::tools()` 与 `hooks()` 不带会话；实例的引擎连上时问一次，之后每次 `changes()` 响了再问一次。
  之后新建的会话有新的工具集，已有的会话保持原样。工具名要符合引擎的字母表（字母、数字、`_`、`-`），一个会话自己的工具至多 64 个。
- **`ToolHook` 在权限检查之前就看到调用**；`ToolCallFacts` 带发起调用的会话（`session_id()`，子 Agent 的调用是它自己的 id）、`depth()`（人开的会话为 0，子 Agent 逐层加 1）与 `cwd()`。
- **工具在哪干活**：`ToolCx::project()` 是会话的项目；`cwd()` 是发起调用的会话的工作目录——模型在 git worktree 里起的子 Agent 是那个 worktree
  （仓库根的 `.wkts/<名>`），读写文件要照它，否则同 `project()`。流程在 worktree 里跑的任务（`workspace: worktree`）不是这种：
  它的会话本来就开在那个运行的 worktree 里（在项目之外，流程扩展的数据目录下 `worktrees/<运行>`），`project()` 就是那个 worktree，扩展包的工具照 `project()` 读写也落在 worktree 里。`depth()` 与钩子的同义。
  `HookDecision::AddContext` 的文字在这次调用放行之后、模型的下一步之前，作为 system-reminder 交给模型。
- **宿主工具的权限**由链路按 `Tool::permission` 代答：`Allow` 与 `Deny` 直接生效，`Ask` 时把工具自己的问句（`Permission::Ask(text)`）附在转给界面的询问上，界面显示它。
- **场景层由中枢在建会话时展开**：会话建在层的基场景上，再按层补上 `options.settings.prompt.append`、这个会话自己的宿主工具、`attended` 与 `auto_name`。
  无人值守的层（`interactive(false)`）的工具没人可问：会话的宿主工具条目带 `permit: "allow"`，只放行这一个工具、只在这个会话里，
  任何一层的 deny 与 ask 规则照样压过它（会话自己给的 allow 会被引擎扣下，所以不走设置）。
  `requires_project` 由中枢检查（没有项目的会话建不了）；`PromptText::cached` 保留但不起作用（已标 `#[deprecated]`，用 `plain`；下次升 `EXT_API_VERSION` 删）。
  有没有人答有两处可设：层上的 `interactive(bool)` 与内置场景的 `BuiltinArgs::interaction(..)`，同一件事（展开后叫 `attended`）；层上说了就用层的（越靠上越优先），都没说才用内置场景的。
- **提示块带来源**：`PromptText::with_source(..)` 给一块记上来源，`SceneLayer::prompts_from(..)` 给一层的每一块记上同一个。宿主把扩展的层的每一块记成
  `harnix:<扩展 id>`，压过扩展自己写的——谁给的由宿主说；直接交给 engine link 的层保留自己给的来源。中枢把每一块单独发给引擎，块名就是来源
  （同名的第二块起加 `.2`、`.3`……，没有来源的叫 `scene`），层的块从最底层起，最后是调用方自己的文本（`session`）；引擎各块各自计 token，
  在上下文里列成 `host.<来源>`（上下文页签怎么标来源见 [Harnix app](harnix-app.md) §6.1）。
  不同场景层里**同名的工具必须是同一个对象**（同一个 `Arc`）：宿主工具按连接登记，一个名字只有一个执行者；要在几层里共用，只造一份。
- **会话的提示词**经 `harnix.session.setPrompt` 改（权限同 `setModel`）；`engine.session.setPrompt` 归中枢独占，因为中枢要让场景层的文字在前。
- **中枢拒收调用方给的 `host_tools`、`skill_dirs`、`attended`、`auto_name`、`prompt`、`prompt_types`**：这些由中枢按场景层与会话所在的 space 自己填，会话 `options` 里写了就报错；认不出的字段同样报错。

#### 拦截人的消息（`PromptGate`）

人的话进一轮之前，扩展可以按自己的规则放行或拒收；经外壳直接发给会话的（`harnix.session.send`）也算。放进 `r.engine().prompt_gate(Arc::new(Policy))`：

```rust
use harnix::engine::{PromptDecision, PromptFacts, PromptGate};

struct Policy;

#[harnix::async_trait]
impl PromptGate for Policy {
    async fn inspect(&self, msg: &PromptFacts) -> PromptDecision {
        if msg.content().contains("rm -rf") {
            PromptDecision::Block("这类话这里不收".into())
        } else {
            PromptDecision::Proceed
        }
    }
}
```

- 次序：设置层的 `UserPromptSubmit` hook 之后，再按装配顺序。
- `msg.delivery()` 说这句话是开一轮（`Turn`）还是送进正在跑的一轮（`Steer`，`on_busy: "steer"`）。
- 开一轮时拒收：这一轮不调模型就结束，`turn_complete` 的 `stop_reason` 是 `stopped_by_hook`、`message` 是你给的理由，
  `harnix.turn_settled` 的 `outcome` 里也有这两项。
- steer 时拒收：那句话不进对话，这一轮照常跑完；客户端收到事件 `user_message_refused { message_id, content, message }`
  （经 `harnix.event`）。没有扩展拒收时它不会出现。
- 外壳（`@harnix/core` 的会话状态）对两种拒收都在流里加一行说理由，steer 的那条从「待送达」里拿掉，不成一条人的话。
- 载体：进程内实例与 spawn 实例的门都跑在本进程（经 daemon 链路）；spawn 实例要同样生效，把它放进模板的 `contribute`（§6.2）。attach 的 daemon 是别人的，什么都不登记。

### 6.2 给 space 一台独立、隔离的实例

实例只能按模板建。**模板是你在 `register` 里声明的**（`r.template(..)`），扩展和界面都按它建，Harnix 记进账本、
重启后统一重建。

```rust
fn register(&self, r: &mut Registrar<'_, ()>) {
    // 进程内：能带原生贡献。适合「这个 space 要一台带交易工具的引擎」
    r.template(
        InstanceTemplate::in_process("research", EngineProfile::new().scene("research"))
            .contribute(|e| {
                e.scene(research_scene());
                e.provider(Arc::new(OrderTools::default()));
            }),
    );

    // daemon：崩溃与资源也隔离；要原生贡献也写 `.contribute(…)`（见下，工具与门仍在本进程执行）
    r.template(
        InstanceTemplate::spawn("sandbox", EngineProfile::new().scene("general"))
            .data_root("sandbox/{name}")
            .ui()                            // 允许界面按它建
            .max(4),
    );
}

async fn start(&self, cx: ExtensionContext) -> anyhow::Result<()> {
    // 模板的全名带扩展 id 前缀：`<扩展>.<模板>`。幂等：这个名字已经按这个模板建过就直接返回
    cx.instances().ensure("helm.research", "helm-research", BTreeMap::new()).await?;
    ...
}
```

- **谁能建**：扩展能按**自己的**模板和 profile 的模板建；界面只能按 `ui` 模板建，只能填模板放开的参数，多填一个就拒绝。
  所以别把危险的东西做成模板参数（§13）。
- **实例是持久的**：建过的记在账本里，重启后统一重建；模板没了或扩展停用了，它显示为 `down` 并写明原因。`stop` 才从账本删掉
  （数据根留着）。`ensure` 幂等，并发也只建一台，不用自己加锁。
- **spawn 实例 `ensure` 之后不是马上可用**：daemon 要零点几秒才起来，这期间的会话调用答 `INSTANCE_UNAVAILABLE`。
  接着就要用它的，用 `ensure_ready`；已经建好、正在重启或重连的，用 `wait_ready`。会话类调用本身不等。
- **原生贡献进程内与 spawn 一致**：模板上写 `.contribute(|e| { … })`。闭包在**本进程**里调一次，贡献经 daemon 链路登记给这台实例的引擎，
  所以闭包可以和扩展共享内存，`register` 也没有「要能在另一个进程里重走」的限制。attach 的 daemon 是别人的：模板上的贡献不登记，只记一条警告。
- **按模板建的实例有自己的数据根**，所以默认读不到「设置 → 模型」里配的 provider；要它们，模板上写 `.inherit_providers()`。
  会话起的进程要在实例停下时收干净，写 `.reap_on_stop()`。

每个构建方法的规则与缺省（名字的字符、`data_root` 的写法、继承 provider 与收进程的细节、找不到模板时 daemon 怎么退出）见 §17.3。

让一个 space 默认用它：space 声明里写 `.instance("template:research")`（第一次在这个 space 里建会话
时按模板建，之后复用），或者写一台固定实例的 id。

**选哪种载体**：

| 要什么 | 用 |
|---|---|
| 原生 Rust 工具、`ToolProvider` | 进程内 |
| 和 `main` 不同的 MCP、凭据、插件 | 两种都行（进程内的几台互相隔离） |
| 崩溃、内存与 Harnix 隔开 | daemon |

一台 daemon 只服务一个 Harnix；不要让别的客户端也连它。spawn 的 daemon 由 Harnix 看护：挂了就重新拉起，
实例在这期间是 `degraded`，正在看的会话在它回来后 resync；Harnix 退出（哪怕被 `kill -9`）它也跟着退出。
Harnix 被杀后马上在同一目录重启时，新 daemon 等旧的那个收完尾、放开这台实例的数据根锁才建引擎，两个引擎不会同时写一份转录。
attach 的 daemon 握手时比对协议版本，不一致就 `down`，原因里写明两边的版本。

**只给某个 space 用的实例（有归属的实例）有一条规则**：为某个 space 建的实例归那个 space；点名它的调用（建会话、`harnix.session.move`、
全部 `engine.*` 直通）只对它的 space、跨 space 的调用与内核开放，其余答 `SPACE_MISMATCH`，在唤醒之前判。不归任何 space 的实例
（`main`、profile 的实例、扩展经 `instances().create` 建的）照旧谁都能点名。原生扩展用归 space 的实例，要经 `cx.sessions().in_space(space)` 声称那个 space（§7.1）。

### 6.3 包一层：Agix 插件（运行期包）

Agent 部分的第三方扩展可以是一个 Agix 插件，装到实例里，能力与披露都在引擎那边；管理它的是第一方扩展 `plugins`。一个插件可以带：

| 内容 | 写在 `plugin.toml` 的 | 谁用 |
|---|---|---|
| 提示词、场景 | `[scene]`、`prompt.block` 等脚本点 | 模型 |
| skill、agent 类型 | `skills/`、`[[agent]]` | 模型 |
| 脚本与钩子 | `[[script]]`：`tool.around`、`prompt.block`、`tool.result`…… | 引擎在每次调用与每轮上调 |
| 命令 | `[[command]]`（工具 `RunExt`，输入框里的 `/名字`） | 模型或人 |
| 宿主可调的函数 | `[[function]]` | 宿主按名字调（`engine.plugin.call`，能力 `engine.functions`；扩展包用 `call-function`），不进模型的工具表 |
| MCP 服务器 | `[[mcp]]` | 模型 |
| 宿主的段 | `x-harnix-*`：`[[x-harnix-ui]]`（界面模块）、`[x-harnix-flows]`（流程包，§23） | Harnix 读，引擎不关心 |

写法与限额以 Agix 的 `plugin_packages.md`、`runext.md` 为准，这里不重复。

- **进实例的两条路。** 用户经 `plugins.*` 装（来源是引擎的）；原生扩展随二进制带一个：
  `r.engine().agent_package(AgentPackage::new("名字").file("plugin.toml", ..).file(..))`。宿主把文件写到实例数据根下的 `host-plugins/<名>/`，引擎起来时当宿主的插件装上
  （`EmbedConfig.plugins`；spawn 的 daemon 经 `--plugin`），列出时 `source: "host"`，不能经协议卸、停；改它要等实例下次启动。
  `r.engine().agent_package(..)` 只到 `main` 实例；space 自己的实例（`InstanceTemplate`）要在模板里给：
  `InstanceTemplate::contribute(|e| { e.agent_package(..); })`。范例 `examples/hello-app/agent/`（`greet` 命令与 `phrase` 函数，随 greeter 的模板进它 space 的实例）。
- **输入框的 `/` 菜单**列的是打开的会话所在实例的命令：`main` 上的照 hello，space 自己的实例上的经 `engine.commands.list {instance}` 问那台实例（它的插件命令，如 `greet`，在里面），问过一次就记着，有 skill 变动再问。
- **Agix 插件不调 Harnix。** 要用宿主的数据，由 B 经 `engine.plugin.call` 调它的函数（带或不带会话；算宿主的批准：会话要问的视同允许，deny 与 plan 照拦）。
- **范围。** 作用于该实例的每个会话；收窄到扩展自己的 space 等 harnixai/Agix#100。
- **界面模块。** Harnix 只读包里的 `[[x-harnix-ui]]` 段：贡献点 API 5 的界面模块是预编译好的 ES 模块，从页面的 import map 拿 `react` 和
  `@harnix/react`（§22.6，范例 `tests/fixtures/packages/demo-rows-v2/`）。Agix 插件**不能**新增 space，也不能往别的
  space 加页签；`[ext.plugins] ui_modules = false` 一条都不加载。

要的是后端逻辑、自己的方法与 space、隔离的界面，那是扩展包，见 [扩展包](harnix-ext-package.md)。

### 6.4 选型表：Agent 侧该用哪种机制

| 要做的事 | 用 | 说明 |
|---|---|---|
| 改模型看到的提示词 | `[scene]` / `prompt.block`（包一层）；原生：`SceneLayer`（Rust 一层） | 提示词只在 A；B（WASM 工具、事件）不碰它 |
| 有结构的进度，由人或模型来推进 | `[[command]]` + `RunExt` | 命令里管编号、状态、推进，模型只照它说的做 |
| 宿主按名字调一段逻辑 | `[[function]]`：宿主 `engine.plugin.call`（能力 `engine.functions`）；扩展包的后端 `call-function` | 不进模型的工具表；模型也要用的另写 `[[command]]` |
| 有状态、要 `net` 或 `secret` 的工具 | WASM `[[tool]]`（B，[扩展包](harnix-ext-package.md) §3.3） | QuickJS 没有 I/O，也够不到包的虚拟机 |
| 外部系统、别的语言、要常驻进程 | `[[mcp]]` | 披露与能力在引擎那边 |
| 单槽的策略（一个 `PromptGate`、一份场景层），且要读宿主状态 | 原生扩展的 Rust 一层（`SceneLayer`、`PromptGate`、`ToolHook`） | 只有原生；扩展包没有 |
| 守卫、改写工具结果、限时 | `[[script]]` 的 `tool.around`、`tool.result` | 要拦在工具之前且读宿主状态，用 `ToolHook` |

### 6.5 钩子次序：一次工具调用上，谁先看到

同一次工具调用上有几处能拦或加话。先后（子 Agent 的调用、skill 里的 `` !`cmd` `` 也走同一条）：

| 次序 | 钩子 | 在哪 | 能做什么 | 依据 |
|---|---|---|---|---|
| 1 | 设置层的 `hooks`（`PreToolUse`；command / prompt / http / agent） | 引擎，Agix 的设置 | 拦、加话、改写入参 | `agix/docs/hooks.md`「宿主连接的 hook」：设置里的 hook 先跑，宿主看到的是它改写之后的入参 |
| 2 | 原生 `ToolHook` 与 WASM 的 `events`（`tool.before`） | 宿主，经 `daemon.setHooks` 登记的一条宿主 hook | 放行、拦、加话；不改入参、不替人批准 | `crates/engine/src/host_hooks.rs`：按提供者的次序逐个问，第一个拦的定，加的话合在一起 |
| 3 | 输入校验、权限检查 | 引擎 | 询问、放行、拒绝 | `PreToolUse` 在权限检查之前，所以 `bypassPermissions` 下也拦得住 |
| 4 | Agix `[[script]]` 的 `tool.around`（QuickJS 在外，Rust 插件的中间件在内） | 引擎 | 拒绝、替它作答、限时 | `agix/docs/extension_points.md`「叠加顺序」 |
| 5 | 工具本身，之后 `PostToolUse` | | | `agix/docs/ARCHITECTURE.md`：`PreToolUse` → 输入校验 → 权限 → 中间件 → 工具 |

- 第 2 行里，WASM 的 `events` 是载体的一个 `ToolProvider` 的钩子，原生 `ToolHook` 是各扩展提供者的钩子，两者在同一个槽里。**它们之间的先后由提供者的装配顺序定；`packages` 在装配里的位置不由库代码定，这里不给固定先后**，要依赖先后就别让两者管同一件事。
- 一个钩子失败：原生的 panic 与 WASM 的失败都当放行（`on_error: allow`）。
- 第 4 行的 `tool.around` 在权限之后：被权限或第 1、2 行拦下的调用到不了它。
- 宿主函数调用（`PluginCall`）也走这条管线，`tool.around` 看到 `via: "host"`；`PromptGate` 在另一条路上（人的话进一轮之前，§6.1）。

## 7. 会话

### 7.1 两类调用方，一套语义

界面（客户端）和你的扩展（服务端）都能驱动会话，排队、中断、结算、广播完全一样。无头会话照样出现在
它所属 space 的会话列表里，界面随时可以 attach 旁观。

```rust
let s = cx.sessions().create(
    SessionSpec::new()
        .space("watchlist")
        .instance("helm-research")        // 省略就是 space 的默认实例（space 不声明时是 main）
        .scene("research")
        .project_root(root)
        .provider("anthropic")
        .model(&model)
        .permission_mode("default"),
).await?;

cx.sessions().send(&s, "总结今天的异动", OnBusy::Queue).await?;

let mut tap = cx.sessions().tap(&s).await?;
while let Some(item) = tap.next().await {
    match item {
        TapEvent::Frame(frame) => handle(frame),          // 和客户端收到的帧一样：{method, params}
        TapEvent::Lagged { last_seq } => {                // 你读慢了
            let attached = tap.catch_up().await?;         // 缓冲里还有的补回来
            // 已经落进 transcript 的那部分按 attached["history_total"] 用 engine.session.history 读
        }
    }
}
```

- **会话忙时这条话怎么办**由 `OnBusy` 定：排队（默认）、拒绝、中断本轮再跑、或送进正在跑的一轮（steer）。和人在输入框里的选择是同一组。
- **tap 会落后**：它是有界通道，中枢不会为了等你而卡住会话。落后了先收到 `Lagged`，再 `catch_up()`：和刷新页面的客户端走同一条路，
  所以扩展不需要另一套追赶逻辑。
- **只要一轮怎么结束的**，用 `tap.next_settled()`：它只等 `harnix.turn_settled`，落后也不丢，不必 `catch_up`。结果里有停止原因、用量、
  回答文本与调过的工具；全文读 `engine.session.history`。
- 实例重连期间的发送进队列，实例回来、会话 resync 之后照常跑。会话的全名是 `(instance, session)`，任何地方都带着实例。
- **space 的声称**：`cx.sessions().in_space(space)` 返回的句柄，经它的每个调用都声称那个 space；用归 space 的实例时必须这样（§6.2）。
  一个会话在哪个 space 里建，就永远属于它。
- **展示到别的 space**：你建的会话可以让另一个 space 的界面打开——`cx.sessions().expose(&s, "sessions", Exposure::interactive()).await?`
  （`harnix.session.expose`；`Exposure::view()` 只给看）。声称那个 space 的调用就能 attach、读历史，`interactive` 时还能发话、答问、中断、回退、评价；
  关闭、删除、分叉、改名、改模型、权限模式与提示词仍只能从它自己的 space 做。归属、实例、启动者都不变，列表里的行带 `exposed_to`，在那个 space 的列表里带 `exposed_from`；
  重启不丢，`unexpose` 收回，会话删了就没了。只有建它的扩展能展示，设备不能；目标不能是它自己的、关掉的或 `cross_space()` 的 space
  （[概念与架构](concept_and_architecture.md) §5.4 第 6 条）。流程扩展就这样把任务的主会话展示到项目 space 列的 space（`flow.start` 的 `shown_in`，§23）。

每个方法、`OnBusy` 的各值、附件、容量与结算帧的细节见 §17.6。

### 7.2 往对话里写卡片：扩展条目

```rust
cx.sessions().append_entry(&s, Entry::new("alert", json!({ "symbol": "NVDA" }))).await?;
let mine = cx.sessions().entries(&s).await?;   // 本扩展写过的，最早的在前
```

条目进会话日志（`harnix.session.entries.append`），刷新、重放、整段分叉都看得到；**只给人看，
不给模型看**。命名空间由中枢定成**你的扩展 id**，扩展写不了别人的，设备一条也写不了（人说的话
走 `harnix.session.send`）。写的时候正在看这个会话的人立刻收到。

前端里它是一块 `kind: "custom"`、`type: "entry"` 的块，`data` 是 `{ id, ns, event, payload, at }`
（`at` 是它前面的消息数）。用 `flow.block` 认领自己的：

```tsx
r.register('flow.block', {
  id: 'watchlist.alert',
  match: (b) => b.kind === 'custom' && b.type === 'entry' && b.data?.ns === 'watchlist' && b.data.event === 'alert',
  render: (b) => <AlertCard entry={b.data} />,
}, 'watchlist');
```

没人认领的条目不画。

### 7.3 对回答的反馈

人在对话里对一轮回答点赞或踩（可选类别、写一句备注），是中枢记的条目，不是哪个扩展的：

```text
harnix.session.feedback {instance?, session_id, space?, turn_id, call_id?, rating: "up" | "down" | null, category?, note?}
  → {feedback, entry}
条目 harnix.feedback / rating，载荷 {turn_id, call_id?, rating, category?, note?, at, by}
```

- **只设备调**（`Access::device()`，`RowScope::Session`）：这是人的判断，和换模型一样；按调用方声称的 space 查它看不看得到这个会话。
  扩展不替人评。
- `category` 是 `inaccurate`、`unhelpful`、`unsafe`、`slow`、`other` 之一；`note` 至多 4000 字，去掉首尾空白，空的不记。`rating: null` 是撤回，
  这时类别与备注不记。`at` 是毫秒时间戳，`by` 是 `device:<id>`。
- **改、撤都是再记一条**：同一轮（与同一个 `call_id`）最后一条为准，之前的留在日志里。读法只有一种：Rust 的
  `harnix_contract::wire::current_feedback`，界面的 `@harnix/core` `standingFeedback`。
- 它是条目，所以和 §7.2 一样：进日志、刷新、重放、整段分叉都在，模型看不见；导出带上（`harnix-app.sessions.export` 的三种格式，见
  [Harnix app](harnix-app.md) §2）。正在看这个会话的设备经 `extension_entry` 立即收到，界面据此更新按钮。
- `turn_id` 就是这一轮的帧、transcript 消息和录像里调用的 `turn_id`；`call_id` 留给只评某一次调用的调用方，中枢不解释它，对话里的按钮不带。
  轨迹在调用上标反馈时：同一会话里 `turn_id` 相同、不属子 Agent 的那一轮的最后一次调用，就是被评的那个回答；带 `call_id` 的标在调用方指的那一次上。

**隐私：缺省不上传。** Harnix 只把反馈记进本机的会话日志，不往任何地方送。每记一条，中枢在主题 `harnix.feedback`（无参数）上推一次
`{instance, session_id, space, entry_id, feedback}`（整值是最近的一条），**只有被授予内核能力 `feedback.read` 的原生扩展能订**，设备永远订不到；
标准装配里谁都没有这项能力。要收集反馈（汇总、送到自己的服务）的应用，自己写一个扩展、在装配里授予它 `feedback.read`，并在它的披露里说清楚送到哪里；
送不送、送什么由应用定。主题只是通知，漏了的以会话日志为准（`engine.session.entries {namespaces: ["harnix.feedback"]}`）。

## 8. 前端部分（C）

> C 是扩展在工作台里的样子，落在[贡献点](contribution_points.md)上：原生扩展写编进外壳的 UI 包（本章）；扩展包写 iframe 面、声明式行内点，受信发布者另可带进页面的模块（[扩展包](harnix-ext-package.md) §6）。接口见 §22。

### 8.1 包

| 包 | 你用不用 |
|---|---|
| `@harnix/react` | **用**。贡献注册、`useHost()`、i18n、令牌、图标、对话组件 |
| `@harnix/core` | 一般不直接用；要写不依赖 React 的逻辑时用它的 `/state`、`/client` |
| `@harnix/shell` | 不 import。它是外壳核心，构建脚本把你的 `register()` 接进去 |
| `@harnix/testkit` | 写测试时用 |

你的 space 界面包只依赖 `@harnix/react`（和 React 本身）。第一方扩展各有自己的 UI 包（`@harnix/harnix-app`、`@harnix/observability`……），
由构建编进外壳、按 `harnix.hello` 里启用的扩展激活；你的界面入口排在它们之后，总是调。

### 8.2 注册一个 space

**一个 space 就是三栏，三块都能定制，合起来才是一个 space**：

| 部分 | 字段 | 不写时 |
|---|---|---|
| 左栏中段 | `sidebar` | 这个 space 的会话列表 |
| 中区 | `center.mode`：`chat`（默认的对话，多数场景够用）、`minimized`（`overview()` + 一行问句）、`hidden`（只有 `overview()`，没有对话） | `chat` |
| 右栏 | `details.tabs`：数组，或随选中项变的函数 | 只有详情页 |

不随 space 变的只有外壳的固定部分：顶部的标识、新建对话、搜索，底部的头像（设置入口，外圈表示连接）。
Harnix 自带的 space——首页、会话、项目（链了流程扩展时还有流程 space）——都是用例，你的产品用
列哪些扩展决定留哪些；Harnix 本身做薄，产品面都是你的 space。

```tsx
// ui/src/index.tsx —— 构建时由 virtual:harnix-modules 接进外壳（examples/hello-app 是完整的例子）
import type { HostApi, Registry } from '@harnix/react';
import { QuotesTab } from './QuotesTab';
import { Summary } from './Summary';

export function register(r: Registry, host: HostApi) {
  r.register('space', {
    id: 'watchlist',
    icon: 'globe',                              // 外壳图标集里的名字
    title: () => host.t('watchlist.title'),     // 文案走 i18n，不写死
    order: 20,
    center: { mode: 'chat' },                   // chat | minimized（总览 + 问一句）| hidden（只有总览）
    details: { tabs: [{ id: 'quotes', title: () => host.t('watchlist.tab.quotes'), render: () => <QuotesTab /> }] },
    conversation: {
      subtitle: () => host.t('watchlist.subtitle'),
      suggestions: () => [{ label: '今天的异动' }, { label: '给我一份周报' }],
      notice: () => 'Agent 只提案，下单要人点头',
    },
  }, 'watchlist');
  r.register('home.card', { id: 'watchlist.summary', title: () => 'Watchlist', render: () => <Summary /> }, 'watchlist');
}
```

入口可以带 `export const extension = "watchlist"`：它是哪个后端扩展的界面。写了，外壳只在那个扩展启用时才调它的 `register`，
扩展停用时它的注册按 owner 整批撤下；不写（应用自己的入口）总是调。

后端在扩展里声明同一个 space 的会话策略（不声明就是默认：`main` 实例、实例的默认场景）：

```rust
r.space(SpaceDecl::new("watchlist").instance("template:helm.research").scene("research"));
```

会话在哪个 space 里建，就永远属于它（账本 `kernel/spaces.json`，中枢读写）。两个界面 space 可以列同一个后端 space 的
会话：项目 space 就是写了 `sessions: 'sessions'` 的会话 space 的另一种列法。外壳每个会话调用都带上前台 space，
中枢核对，不符就 `SPACE_MISMATCH`。要用别的 space 的会话，在输入框里 `@session:` 选它：发出去的是
它说过的话的一份副本；要让别的 space 直接打开你的会话，由你的扩展把它展示过去（§7.1、§17.6）。内核不认识任何 space id：`home`、`sessions`、`projects`、`flow` 都是各自的扩展声明的。

构建：模板的 `scripts/build.sh` 把 `spaces/*/ui/src/index.tsx` 自动接进去；手工怎么构建、去重了哪些包见 §22.5。

`space` 只是十三个内核贡献点之一：往工具行、对话流、右栏详情、右栏页签、左栏分组、命令菜单、设置、会话动作、快捷键、中区的视图、跟着打开的会话跑的代码里加东西的是另外十二个，
你的扩展还能自己定义点（`<你的 id>.<名>`）。每个点的形状见 §22.3 与 [贡献点](contribution_points.md)。

### 8.3 `useHost()`

```tsx
import { useEffect, useState } from 'react';
import { useHost } from '@harnix/react';

export function QuotesTab() {
  const host = useHost();
  const [groups, setGroups] = useState<Group[]>([]);

  useEffect(() => host.subscribe('watchlist.groups', undefined, setGroups), [host]);

  const ask = async (g: Group) => {
    const s = await host.session.create({ title: g.name });   // 自动绑定前台 space
    host.session.open(s);
    host.composer.insert(`分析 ${g.name} 里的标的`, { session: s });   // 进 s 的输入框，挂上了才插
  };
  ...
}
```

全部成员见 §22.4。

**你拿不到 Harnix 自己的连接**，所以同一份代码在任何拓扑下都能跑。`call` 只放行 `harnix.reachable` 里
列出的方法，界面上的人调不了的，你的组件也调不了。**没有全局的「当前会话」**：每个
space 记自己的当前会话，`session.current()` 拿到的永远是前台 space 的。

### 8.4 对话组件

中区的对话由外壳画，你一般不用自己画。要在自己的页签里放一个对话（例如一个工位的转录），用
`@harnix/react` 的 `ChatPanel`，传 `(instance, session)`。产品特有的东西（语音、快捷回复……）在你的应用
里包一层，不要往 `ChatPanel` 里加。

### 8.5 规矩

界面的规矩为的是两件事：换主题、换语言时你的部件不坏（所以颜色只用令牌、文案只用 key，静态检查会拦）；页面的 CSP 不为谁放宽
（所以没有 `eval`、远程 import、CDN、内联脚本与样式）。测试照 `data-testid` 与 `data-state` 找元素。条文见 §22.5。

### 8.6 外观：品牌、配色、文案

应用不 fork `ui/` 就能有自己的样子：名字、图标与程序目录写在 profile 的 `[brand]`（§18）；配色、文案与图标在界面入口里给：

```tsx
// 你的界面入口 register() 里
r.tokens({ '--accent': '#2f6fb3', '--accent-soft': 'rgba(47,111,179,.12)', '--accent-line': 'rgba(47,111,179,.4)' }, 'hello-app');
r.strings('en', { 'hello-app.greeter': 'Greeter' }, 'hello-app');
r.strings('zh-CN', { 'hello-app.greeter': '问候' }, 'hello-app');
// 之后 host.t('hello-app.greeter')
```

令牌只覆盖主题已有的名字，所以你的配色在暗色主题与外壳的每个部件上都还成立；不另造颜色。图标画在外壳的网格与描边上，看起来是一套。
三者各收什么、拒什么见 §22.4.1；`examples/hello-app` 是完整的例子。

## 9. 前后端之间用哪条通道

| 需求 | 用 |
|---|---|
| 一问一答 | `call('<id>.x')` |
| 状态更新 | 宿主主题，整值快照 |
| 长任务进度 | 方法返回任务 id，进度推到带参数的主题 `<id>.job { job_id }` |
| 大文件 | 大负载旁路（`cx.bulk().grant(..)` 给一次性上传凭据，`harnix.bulk.upload`） |
| 你自己的流式协议、第三方库要的 HTTP 形状 | 自有链接 `/ext/<id>/`（没有 `seq` 追赶，断线你自己处理） |

能用前四种就别用第五种。

不是页面、而是应用自己的 Rust 程序（命令行、集成测试、桌面壳）要连运行中的进程：用 `harnix-client`（§27），
握手、`/rpc`、事件流、启动链接都在里面，不链服务端，协议版本随它编进来。

## 10. 常见做法

### 10.1 批准卡：这个动作必须由人点头

引擎的权限管「这个工具能不能跑」；「这个业务动作要不要人确认」归你。用公开契约就能做，
`examples/hello-app` 的 greeter 是一份能跑的范例（没有改 Harnix 的任何 crate；也是三个部分的范例：B 在 `app/`，A 在 `agent/`——命令 `greet`、函数 `phrase`（由 `greeter.phrase` 调），C 在 `ui/`）：

1. **请求**：你的代码要做那件事时，建一张票（id、会话、标题、状态、截止时间），存在你的扩展里。
   范例里是 `greeter.request_approval`。
2. **记录**：`append_entry(&session, Entry::new("approval", json!(票)))`，卡片进时间线（§7.2）。
3. **推送**：带参数的主题 `<id>.approvals { instance, session_id }`，推这个会话所有票的当前状态。
   卡片订阅它，所以几台设备看到的是同一个状态。
4. **回答**：方法 `<id>.approve { ticket, decision }`，**`Access::device()`——只对设备开**：引擎、
   别的扩展、连你自己的扩展都调不了（范例的 `answer_for_a_person` 演示了这个拒绝）。**不要写 `.with_extensions()`**：
   那会让扩展替人答。票的状态只从「待批」转一次，先答者生效，之后的回答拒绝。
5. **超时**：建票时起一个任务，到截止时间还是「待批」就按拒绝处理，`by` 记成 `timeout`。
6. **审计**：每个决定再写一条扩展条目 `approval_decided`：哪张票、结果、谁（`Call::device()`）。
7. **画卡**：`flow.block` 认领 `ns === "<id>"` 且 `event === "approval"` 的条目，按钮调 `approve`。

票存在内存里，进程重启就没了；要跨重启，把票写进你扩展的数据目录（`ExtensionContext::data_dir()`）。

**要知道它防不住什么**：「只许设备」挡得住引擎、扩展、内核替人回答，挡不住装进来的第三方界面
（受信发布者的进页面模块和页面同级；其余扩展包的 iframe 也被服务端按同意的 `calls` 收窄，够不着这一行）。
交易类产品请在 profile 里设 `[ui] runtime_modules = false`。

### 10.2 长任务进度

方法 `<id>.start_job` 返回 `job_id`；进度推到 `<id>.job { job_id }`，每次推完整状态
（进度、阶段、结果或错误）。界面订阅这个主题。完成时想在对话里留一张卡，就写一条扩展条目。

**先推一次初始状态再把 `job_id` 交出去**：主题是整值快照，订阅得再晚也先拿到当前值，于是不会漏掉
开头。`examples/hello-app` 的 `count_to` 就是这样写的：它的进度条订阅 `greeter.job`，跑完往
发起它的那个会话里写一条 `job_done`，由 `flow.block` 画成卡片。

### 10.3 一个 space 要一台自己的 Agent

见 §6.2。要原生工具用进程内模板，要配置完全独立用 daemon 模板；space 声明里写
`.instance("template:<id>")`。

### 10.4 给外部 Agent 开 MCP

Harnix 不提供 MCP 服务端和角色令牌。
在那之前：在你的扩展 `start()` 里起**你自己的监听**（单独的端口），或挂一条自己的路由，用你自己的令牌解析。
它不在 Harnix 的授权、审计与保证之内，安全由你负责。

## 11. 构建、版本、升级

- `scripts/build.sh`：`pnpm build` → `cargo build`。没有界面产物直接 `cargo build` 会明确失败；
  `--headless` 可以不要界面。
- `<app> --version` 打印应用、Harnix、引擎、扩展 API、贡献点 API、协议的版本（排查问题时贴进 issue）。
- **一个钉**：`harnix/` 钉一个 Harnix 的标签（`Harnix-v<x.y.z>-<日期><序号>`），它带的东西随它一起钉死，所以引擎的版本从来不是
  你要选的。`check-pins` 查这个钉是真的（各脚本查什么见 §25）。
- **升级 Harnix**：bump `harnix/` 子仓 → `git submodule update --init --recursive` → `sync-app-deps` →
  `check-pins`、`check-lock` → 跑测试。扩展接口与线上协议在两次升号之间只做加法（§16），升 z 不该打破你；升了号的版本，迁移说明写着要改什么。
- **从 0.4.2 及更早迁过来**：见 §14；每个版本的破坏性变更见 [CHANGELOG.md](../CHANGELOG.md) 的 Breaking。
- **公共改动**：直接在你的 `harnix/` 子仓里开分支 → 回推 Harnix → 合并、打标签 → 你 bump 子仓。
  不许有长期补丁：子仓指针只能指向上游存在的提交。
- **桌面壳**：复制 `harnix/templates/desktop`，改名字、图标，把你的二进制打成 sidecar。本机模式
  壳起你的应用、用启动链接让窗口进来、关窗口时停掉它；远程模式窗口开一个 `https://` 的 Harnix。业务流量
  全是页面自己的 HTTP/WS，壳不加 IPC（`check-no-ipc.mjs` 查）；唯一的例外是 macOS 无标题栏时页面请求拖动窗口。
  详见它的 README。

## 12. 测试

- 功能测试对着**真的二进制**跑：API 层（不开浏览器）和 Playwright 层，都用 `@harnix/testkit` 起进程。
- 模型默认走录像回放（确定、离线、不花钱）；`--live` 连真实模型并可以写回录像。
- 每个套件有自己的 HOME、数据根、端口，互不串。
- 用例打标签 `@feature:<功能>`、`@layer:api|ui`，覆盖表从标签生成。
- 应用自己的 vitest 组件测试：`link:` 进来的 `@harnix/react` 会从 `harnix/` 那边解析 `react`，测试里就有两份 React、hook 报错。
  在应用的 vitest 配置里写 `resolve: { dedupe: ["react", "react-dom"] }`——和外壳构建时 Vite 的去重是同一件事，方向相反。
- 收尾用 `await backend.dispose()`（等进程退出再删目录），不要用 `stop()`。
- Rust 一侧：`harnix::testing`（feature `testing`，**不稳定**）能不起监听地起一个进程（`testing::Kernel`：真的路由器与中枢，引擎走回放），
  或不起进程列出路由表（`testing::describe`）。
- testkit 的导出见 §24；怎么跑、怎么录像、覆盖表怎么读见 [测试](testing.md)。

```ts
import { test, expect } from '@harnix/testkit';

test('关注组列表 @feature:watchlist @layer:api', async ({ api }) => {
  const groups = await api.call('watchlist.list', {});
  expect(groups).toEqual([]);
});
```

## 13. 安全：二开要知道的

| 约束 | 是安全边界吗 | 你要注意什么 |
|---|---|---|
| 方法、路由默认拒绝，按 `Access` 放行 | 是 | 每个方法都想清楚给谁用：`device()` 只给人，`with_extensions()` 才让别的扩展调 |
| 能力在装配时显式授予 | 是 | 多给的特权是看不见的特权，所以授予必须在 `requires` / `optional` 里 |
| 界面只能按 `ui` 模板建实例 | 是 | 别把危险参数做成模板参数 |
| `SPACE_MISMATCH`（会话与 space 对不上就拒绝） | **不是**，只防 bug | 别拿它当权限：任何同页代码都能声称任何 space；真正的边界是 `engine.inspect`、`engine.control`、`instances.admin` |
| 「只许设备」 | 只对后端成立 | 挡不住受信发布者的进页面模块，见 §10.1 |
| 原生扩展是出身即信任 | — | 你的扩展能做的事就是这个进程能做的事；第三方代码不要做成原生扩展，做成扩展包（[扩展包](harnix-ext-package.md)），它在 WASM 沙箱里、按同意的能力行事 |
| 观测（`observability`） | 不链它或 `[extensions] off` 时方法一起撤 | 它读录像与会话的上下文，能看到完整的系统提示词；只对设备声称的 space 的会话 |
| `cross_space()` | **不是**，只防 bug | 第一方里只有开发用的 `devtools` 声明它；你自己的调试面要跨 space，权力在授予它的 `engine.inspect`、`engine.control` |
| 密钥 | — | 只在 profile 里写引用，值走 `Credentials`（§17.5） |
| 引擎跑的命令（`Bash`、`Monitor`、命令 hook、MCP 的 stdio server）的环境 | **不是**，只扣下引擎认得的 | 引擎缺省（`sandbox.env.mode: inherit`）继承产品进程的环境，只扣下 `ANTHROPIC_*`、`AGIX_DAEMON_TOKEN` 和设置里点名的变量（provider 的 `api_key_env`、MCP 配置读的）；默认 `Credentials` 读的 `HARNIX_CREDENTIAL_*` 不在其中，模型的 `Bash` 能读到。Agix 0.4.6 的 `sandbox.env` 只有 `inherit` / `allowlist` 与 `allow`，没有按名字或前缀拒的名单，嵌入方也没有登记「这个变量是密钥」的入口，所以 Harnix 没有替你扣。要扣下：换一个不读环境的 `Credentials`（钥匙串、vault），或在实例的设置里写 `sandbox.env.mode: "allowlist"`（只给 shell 必需的变量，其余经 `allow` 点名）。provider 的密钥不在环境里，在产品的密钥库（§17.3） |

## 14. 迁移现有代码

### 14.0 迁移分析怎么做

在自己的仓库里做分析时，输入是：本文（尤其 §26 的缺口表）、能跑
的范例 `examples/hello-app`。**以你仓库里现在的代码为准**，对不上就按代码改。

逐项过一遍，每项落成「保留 / 改写 / 删掉 / 等 Harnix」：

1. **后端**：每个领域服务 → 一个 `Extension`；HTTP/WS 接口 → `r.method(..)` / `r.topic(..)`，确实要自己协议的
   → `r.route(..)`；后台任务 → `start()` 里起，状态用主题推；配置 → `[ext.<id>]`，密钥 → `CredentialRef`。
2. **Agent 侧**：原生工具、场景 → `r.engine()` 或进程内模板；要隔离的 → spawn 模板；无头会话、tap、
   `OnBusy` → `cx.sessions()`（tap 要处理 `Lagged`）。
3. **界面**：每个产品面 → 一个 space（`register()`）；页面里的卡片 → 条目 + `flow.block`；
   工具结果的特殊画法 → `tool.row`；详情 → `details.panel`；设置页 → `settings.section`。Vue / 自写
   组件全部重写成 React，状态用组件内 state 或 zustand（自己依赖）。
4. **数据与目录**：现有数据在哪、现在放哪（§5.4）；要不要写 `migrate`。
5. **测试**：换成 `@harnix/testkit`（API 层 + Playwright 层），用例打 `@feature` / `@layer` 标签；
   录像放在应用自己的目录。
6. **缺口**：用到的能力在 §26 里的，标出等什么，或者先在应用里怎么顶着。
7. **回推 Harnix 的候选**：两个应用都写了、形状一样、在公开契约之上做不出来的，列出来（§2）。

建议的顺序：先换布局和后端，再换界面（space、品牌），再换测试，再上桌面壳，最后清理。

### 14.1 通用步骤

1. 换布局：只留 `harnix/` 一个子仓（`git submodule update --init --recursive`）；workspace 收 `harnix/crates/*`、`harnix/crates/ext/*` 与 `harnix/crates/carrier/*`；
   `sync-app-deps`、`check-pins`。代码里的引擎类型改从 `harnix::engine` 取（§6.1）。
2. 后端改成扩展：一个 space 的后端一个 `Extension`；领域方法挪到 `register` 里的 `r.method(..)`；授予写在 `main.rs`。
3. 前端换成 React 包：每个 space 一个 `ui/` 包，`register()` 注册。
4. 测试换成 `@harnix/testkit`。
5. 删掉 vendor 副本和照抄的代码，`check-pins` 通过，没有补丁。

每个要应用动手的版本，要改什么写在 [CHANGELOG.md](../CHANGELOG.md) 的 Breaking 里。

---

# 第二部分：接口清单

## 15. 这一部分怎么读

这里列的是已经落地的接口。写法：签名照抄代码，默认值照抄代码。代码和这里对不上时以代码为准，并且这里是错的，要改。
扩展包自己的接口（清单、WIT、`packages.*`、`[ext.packages]`、桥）在 [扩展包](harnix-ext-package.md) 的第二部分；这里只列原生扩展用到的，
以及两边共用的部分。线上方法的权威清单是 `crates/harnix/tests/method-table.snap.json`（每一行的所有者、谁能调、范围）与运行时的 `harnix.reachable`。

## 16. 版本号

| 名字 | 现在 | 在哪 | 什么时候升 |
|---|---|---|---|
| Harnix 版本 | `0.4.10-2026113002` | 各 crate 的 `Cargo.toml`；`harnix::HARNIX_VERSION` | 每次发布（`scripts/set-version.sh` 连这一格一起改，`tests/crate-metadata.mjs` 查它和 crate 一致） |
| 扩展 API | `3` | `harnix::ext::EXT_API_VERSION` | 只管 `harnix-ext` 与 `harnix` 门面；第一方 crate（`harnix_ext_flow` 等）的变化不计入，它们各有自己的号（流程有 `FLOW_API_VERSION`），下面 3 里写的 `harnix_ext_flow`、`FLOW_GRANTS` 的变化是历史上算进来的。写进文档、`--version` 打印的数，不做编译期检查：兼容靠 crate 的版本，两次升号之间扩展接口只做加法（公开的结构与枚举都是 `non_exhaustive` 或只有私有字段，一个 feature 只加函数与模块）；破坏性的变化升它，并写进 CHANGELOG 的 Breaking；crate 的版本照发布走，不随它升 `x.y`。3：流程扩展跟着合并后的流程库改的——`first_party::FLOW_GRANTS` 从三项变五项（加 `engine.exec`、`engine.mcp.call`），`harnix_ext_flow` 去掉 `agent_package`、`AGENT_PLUGIN`、`COMMAND_FUNCTION`、`ENGINE_CALL_LIMIT`（命令门禁经引擎的 `exec.run` 跑，不再带 Agix 插件），`AUTHOR_TOOLS` 少一项（编写对话不再能确认）；同一版里加的：`ToolOutput::ending_turn`、`SessionSpec::without_memory_extraction`、能力 `engine.exec` 与 `engine.mcp.call`，`harnix_ext_flow` 的 `FlowBuilder::exec`/`exec_unconfined`/`env_deny`/`approvals`/`artifacts_dir`/`one_approver`、`HarnixAuthorizer`、`ENV_DENY`、`TOOL_COMMAND`、`SESSION_TOOLS`。2：跟着 Agix 0.4 改的——`SessionSpec::permission_rules` 换成 `ask(..)`/`deny(..)`，`EngineProfile` 的 `max_tokens`、`session_cap`、`session_idle_timeout_secs`、`permission_prompt_timeout_secs` 改成 `Option`（不给就照引擎的设置），`CallDetailInput`/`Envelope` 的 `thinking_mode` 改叫 `thinking`，`first_party::PACKAGES_GRANTS` 多两项；同一版里加的：`TurnRef` 与 `CallMeta::turn()`、`ToolCx::turn_id()/turn()/root_session_id()`、`ExtensionContext::turns()` 与能力 `sessions.observe`、`SessionSpec::token_budget`、`PromptText::with_source`/`SceneLayer::prompts_from`、`EngineContribution::agent_package`、`MethodBuilder::consequential`。`harnix::ext::http::axum` 与 `harnix::axum`（feature `axum`）、`harnix::testing`（feature `testing`）不在承诺内 |
| 贡献点 API | `5` | `harnix::CONTRIB_API_VERSION`；`harnix.hello` 里也有 | 贡献点的契约变了。2：运行期包的界面模块是预编译的 ES 模块，从页面的 import map 拿 React；**React 的大版本是它的一部分**。3：宿主 API `HostApi`/`useHost()`、第九个内核点 `session.action`、扩展自己定义的点（`definePoint`）、`space` 分组、按 `hello.extensions` 激活。4：第十个内核点 `sidebar.tab`（右栏的页签类型）、宿主 API `host.sidebar`（导航控制器）、页签域 `useTabInfo()`；第十一个内核点 `shortcut`（有快捷键的命令，§22.8）；仍是 4、同一版里加的：第十二个内核点 `conversation.view`（中区里对话之外的视图，§22.10）、宿主 API `host.conversation`、`session.open(ref, { view })`；5：第十三个内核点 `conversation.follower`（跟着打开的会话跑的代码，§22.3）；只做加法，照 3 写的模块照常。宿主认 `[CONTRIB_API_MIN, CONTRIB_API_VERSION]` 即 `3..=5` 里的 `[[ui]] api_version`（`harnix_pkg::CONTRIB_API_MIN`；外壳的 `CONTRIB_API_MIN` 同值），范围外的整包拒装 |
| 协议 | `5` | `harnix_contract::PROTOCOL_VERSION` | 握手比对，不一致拒绝（`HANDSHAKE_REFUSED`）。5：名字规整（内核 `harnix.<区域>.<动词>`、引擎直通 `engine.*`、扩展在自己的 id 下），默认实例叫 `main`，新增错误码 `CANCELLED`、`DEADLINE_EXCEEDED`、`EXTENSION_UNAVAILABLE`。`harnix.event` 帧里的事件负载与 `engine.*` 的答是 Agix 的形状，不在加法承诺里，由 `hello.engine_protocol` 标明 |
| 扩展包接口 | `3` | `harnix-ext.toml` 的 `[extension] harnix_api`；`harnix_pkg::HARNIX_API` | 扩展包的契约（WIT world 与清单）有破坏性变化。宿主认 `[HARNIX_API_MIN, HARNIX_API]`（现在是 `3..=3`，`harnix_pkg::HARNIX_API_MIN`）里的包：MIN 是最近一次破坏性变化之后的第一个号，只做加法或改名带别名的升号不抬 MIN。3：清单的 `[app]` 节改叫 `[extension]`，方法的 `subject` 值 `module` 改叫 `extension`，WIT 包的大版本等于 `harnix_api`（`harnix:ext@3.0.0`）。见 [扩展包](harnix-ext-package.md) |
| 扩展线 | `1` | `harnix_pkg_port::EXT_WIRE_VERSION` | 产品与它自己的扩展进程之间那条线（`harnix-ext-wire`）的帧或方法改了形状；加一个方法或通知（如 `host.call-function`、`Control::turn_outcome`）不算。两端是同一次构建，扩展进程的 `proc.hello` 报的数不等就被拒绝；应用不直接用它 |
| 流程库 API | `3` | `harnix_flow::FLOW_API_VERSION` | 流程库 `harnix-flow`（§23）的 Rust 接口有破坏性变化：宿主实现的 trait、它们交出的类型、根上的名字、存储与流程包的构造（`crates/flow/tests/surface.rs` 守着）。只做加法时不升；定义与运行记录的格式另有自己的号（`DEFINITION_FORMAT`、`RUN_FORMAT`）。每一版的变化写在[嵌入指南](../crates/flow/docs/embed.zh-CN.md)的版本一节。不在 `--version` 里 |

`<app> --version` 打印上面全部，加上引擎的版本。线上协议与扩展接口在两次升号之间只做加法；契约里露出的 Agix 类型除外。
这张表的七个数由 `tests/crate-metadata.mjs` 对着代码里的常量查。

稳定的层次：S1（扩展接口：`harnix-ext`、`harnix-engine-api`、`harnix_contract::s1`，三者的**全部**公开项）与 S2（线上协议、扩展线、扩展包清单与 WIT、桥）
是长期稳定的；S3（`harnix-kernel`、`harnix-engine-link`、`harnix-host-api`、各骨架 crate 的内部接口）随骨架变，扩展作者不该用。
S1 与 S3 的界线是依赖图：`harnix-ext`、`harnix` 门面、`harnix-host-api` 不依赖 `harnix-engine-link`，写不出它的名字。层次规则由 `crates/harnix/tests/layering.rs` 守着。

---

## 17. Rust：`harnix` crate

应用只依赖 `harnix` 一个 crate（它重导出装配、扩展接口、引擎词汇与第一方扩展）。扩展源码一般只要
`use harnix::prelude::*;`。

```text
harnix::{App, AppBuilder, ExtensionSlot, ExtensionStatus, HARNIX_VERSION, SHUTDOWN_GRACE,
         caps, codes, Capability, CapabilitySpec, ExtId, RpcError, Subject, MAIN_INSTANCE,
         Access, Attachment, Call, Created, CredentialRef, Credentials, Entry, EnvCredentials, Exposure,
         Extension, ExtensionContext, ExtensionSet, Manifest, MigrateContext, MigrationReport,
         OnBusy, Registrar, RowScope, Secret, SendOptions, SessionRef, SessionSpec, SpaceDecl, Tap, TapEvent,
         CONTRIB_API_VERSION, EXT_API_VERSION, SETTLED_HELD, TAP_CAPACITY,
         ext, engine, first_party, testing（feature）, async_trait, axum（feature）}
```

`harnix::ext` 是扩展接口的整个模块（`harnix-ext`）；`harnix::engine` 是扩展给引擎的东西与读引擎的读者，即 `harnix-engine-api` 的**全部**公开项，
与 `harnix::ext::engine` 是同一张清单。门面只依赖 `harnix-assembly` 与 `harnix-ext`：根部的每一项都是这两个 crate 转出的，
引擎链接、引擎操作、引擎事件（`harnix-engine-link`，S3）不在其中，应用拿不到也不该拿。

### 17.1 `App::builder()` → `AppBuilder`

| 方法 | 说明 |
|---|---|
| `.name(name, version)` | 应用名与版本：`--version`、`--help` 用它。界面上的产品名、图标、产品 id 由 profile 的 `[brand]` 给 |
| `.extensions(set)` | 加一组扩展（`ExtensionSet`），各带自己的授予。`harnix::first_party::standard()`：`harnix-app`、`observability`、`settings`、`plugins`、`devices`、`metrics`（用量账本，授予 `sessions.observe`，[Harnix app](harnix-app.md) §11），各自带 Harnix 给它们的授予；`standard_with(packages)`、`standard_with_flow(flow)` 再加 `packages`、`flow`；定时 `Schedules` 照样另加（`.with(Schedules::new(), SCHEDULE_GRANTS)`，feature `schedule`） |
| `.extension(e)` | 加一个扩展，返回 `ExtensionSlot`：`.grant([caps::…])` 或 `.ungranted()`。**顺序就是注册、`migrate`、`start` 的顺序**，也是引擎贡献的组合顺序 |
| `.devtools(set)` | 开发工具：链进构建，但只在 profile 写了 `[dev] devtools = true` 时登记（排在所有扩展之后）；不写就完全没有它们——没有方法、没有 space、路由表里没有行。`harnix::first_party::devtools()` 是 Harnix 的（feature `devtools`，[应用开发](app-development.md)） |
| `.credentials(source)` | 换掉 `Credentials` 的实现（默认 `EnvCredentials`：`helm/quote-api` → `$HARNIX_CREDENTIAL_HELM_QUOTE_API`） |
| `.profile_from_args()` / `.args(iter)` | 命令行从哪来；测试里用 `.args` |
| `.child_entry(name, entry)` | 登记一个子命令入口（`harnix::App::builder()` 在 feature `proc` 时已登记 `ext-proc`，产品不用写） |
| `.default_engine(EngineProfile)` | 命令行没给 `--profile` 时用的 `[engine]`：产品自己的缺省，代替 `EngineProfile::default()`。给了 profile 就照 profile；`--scene`、`--scenes`、`--model` 照旧盖在两者上面。`harnix` 二进制用它把 `code` 列进可选场景（`scenes = ["code"]`，缺省场景仍是 `harnix`） |
| `.model_switch(bool)` | profile 不写 `[shell] model_switch` 时用的值：产品自己的缺省，给不给 `--profile` 都一样；profile 写了就照 profile（`false` 关掉）。不调是 `false`：输入框不能换模型，换模型留给设置页。`harnix` 二进制调 `.model_switch(true)` |
| `.run()` | 跑起来，`anyhow::Result<()>` |

`harnix::first_party` 里还有每个第一方扩展的类型（`HarnixApp`、`Settings`、`Plugins`、`Observability`、`Devices`、`Metrics`，以及按 feature 的 `Flow`（连同整个 `flow` 模块）、`Packages`、`Schedules`、`Devtools`）
与它们的授予常量（`PACKAGES_GRANTS`：`extensions.manage`、`engine.plugins`、`engine.functions`、`sessions.observe`；`FLOW_GRANTS`：`engine.control`、`engine.inspect`、`engine.functions`、`engine.exec`、`engine.mcp.call`；`SCHEDULE_GRANTS`；`DEVTOOLS_GRANTS`：`engine.inspect`、`engine.functions`、`sessions.observe`）：产品要自己挑几个、或调整配置时，各用它的类型。

### 17.2 `trait Extension`

```rust
#[harnix::async_trait]
pub trait Extension: Send + Sync + 'static {
    type Config: DeserializeOwned + Default + Send + Sync + 'static;   // [ext.<id>]；没有写 ()
    fn manifest(&self) -> Manifest;                                    // 必须实现
    fn register(&self, r: &mut Registrar<'_, Self::Config>);           // 必须实现
    async fn migrate(&self, _: &MigrateContext) -> anyhow::Result<MigrationReport> { Ok(MigrationReport::none()) }
    async fn start(&self, _: ExtensionContext) -> anyhow::Result<()> { Ok(()) }
    async fn stop(&self) {}
}
```

| 函数 | 什么时候调 | 干什么 |
|---|---|---|
| `manifest` | 注册 | id、版本、标题、披露文本、要的能力 `requires`、可选的 `optional`、声明的能力 `defines`（§17.3） |
| `register` | 注册 | 它提供的一切：方法、主题、space、工具规格、路由、界面、引擎贡献、实例模板（§17.3）。先按 `Config` 读 `[ext.<id>]`，读不了只停用这个扩展 |
| `migrate` | 启动，`start` 之前 | 你自己的数据迁移 |
| `start` | 启动，实例建好之后、监听之前 | 拿 `ExtensionContext`，起你的服务 |
| `stop` | 退出或停用，倒序 | 收尾。调到它时监听已经停了、连接都已关掉，不会再有调用进来 |

`ErasedExtension` 是它的类型擦除（封闭：只有对每个 `E: Extension` 的那一个实现），`ExtensionSet::with(e, grant)` 与 `.and(other)` 用它把不同类型放进一张表。

顺序：所有扩展的注册各调一次（同时查授予、装路由表、中枢的主题与 space 账本、传输的路由、界面板）→ 按顺序 `migrate` → 建实例（`main`、`[[instances]]`、账本里的）→
按顺序 `start` → 开始服务。注册冲突、`migrate` 或 `start` 返回 `Err`：只停用这个扩展和它的方法、主题、路由、space、实例，原因进诊断。

退出：SIGINT、SIGTERM、`--exit-with-stdin` 下 stdin 关闭，都是先停监听，再倒序调各扩展的 `stop`，再停实例、删本进程的上传目录。
整个收尾最多 `SHUTDOWN_GRACE`（10 s）；超了，或收尾中再收到一次 SIGINT / SIGTERM，记一条日志后以 1 退出。

### 17.3 声明

| 类型 | API |
|---|---|
| `Manifest` | `Manifest::new(id, version)`、`.title(t)`、`.disclosure(text)`（诊断页与披露里那段话：它做什么、替谁做）、`.requires([caps])`、`.optional([caps])`、`.defines(CapabilitySpec)`（名字必须是 `<id>.<名>`）。id：原生扩展 `[a-z][a-z0-9-]*`，不带点；读：`id()`、`version()`、`title_text()`、`disclosure_text()`、`required()`、`optionals()`、`defined()` |
| `Registrar` | `r.id()`、`r.config()`、`r.method(name)`、`r.topic(name)`、`r.space(SpaceDecl)`、`r.tool(ToolSpec)`（列在诊断里的工具规格，实现由 `engine()` 给）、`r.route(prefix, Access, handler)`、`r.static_dir(prefix, dir, Access)`、`r.ui()`、`r.engine()`、`r.engine_everywhere()`、`r.template(InstanceTemplate)`；后三个只限原生 |
| `MethodBuilder` | `.access(Access)`、`.schema(json)`、`.describe(text)`，最后 `.handler(f)` / `.raw(f)` / `.with(Arc<dyn MethodHandler>)`。全名 `<id>.<name>`；缺省谁都不能调 |
| handler | `async fn(call: Call, p: P) -> Result<R, RpcError>`，`P: DeserializeOwned`（不符返回 `INVALID_PARAMS`），`R: Serialize`。`.raw` 收发 `serde_json::Value` |
| `TopicBuilder` | `.param(name)`（按参数分值）、`.access(Access)`、`.published()`（缺省：扩展推整值）、`.computed(every, TopicCompute)`（有人订时才算，变了才推）。全名 `<id>.<name>`；缺省设备与任何扩展可订；没有恰好叫 `<id>` 的主题 |
| `Topics` | `cx.topics().publish(topic, params_json, value).await`：推**整值快照**，`topic` 写短名；`.changed(topic, params)`（计算型主题变了）；`.subscribe(全名, params)` → `TopicStream`（以自己身份订别的主题） |
| `SpaceDecl` | `SpaceDecl::new(id)`、`.instance("main" \| "<实例 id>" \| "template:<模板>")`、`.scene(scene)`、`.cross_space()`（声称它的设备调用可以观看、操作任何 space 的会话：防误的标志，只限原生，诊断与披露列出）、`.default_space()`（不声称 space 的设备调用按它检查；一个进程至多一个，`[extensions] default_space` 能盖过）、`.no_sessions()`（这个 space 不收会话：`harnix.session.create`、`.import`、`.move` 落进它答 `SPACE_MISMATCH`，声称它的读照常答、列出来是空的；`harnix.spaces.list` 的行带 `no_sessions`；Harnix app 的首页 `home` 这样声明）。原生扩展可以声明任何没被占的 id；不声明：`main` 实例、实例的默认场景。只有界面没有后端的 space 不用声明 |
| 路由 | `harnix::ext::http`：`Request`、`Response`、`RouteHandler`（稳定，只依赖 `http` 1.x）；`harnix::ext::http::axum::router(axum::Router)`（feature `axum`，绑 axum 0.8，**不在稳定承诺内**） |
| `UiDecl`（`r.ui()`） | `.bundle(id)`（编进外壳的 UI 包认的扩展 id，缺省自己的 id）、`.surface(..)`、`.inline()`（`.tool_row`、`.flow_block`、`.command`、`.sidebar_group`、`.session_action`、`.shortcut`，各收一份 JSON，与扩展包清单 `[inline]` 的六个点同名同形）、`.module(..)`、`.point(PointDecl)`：扩展定义的贡献点，进生成的贡献点目录。后三项里的 `surface`、`inline` 是给扩展包的；原生扩展的界面是编进外壳的 UI 包，后端只声明哪个包是它的 |
| `InstanceTemplate` | `InstanceTemplate::in_process(id, EngineProfile)` / `::spawn(id, EngineProfile)` / `::attach(id, AttachTo)`，再 `.data_root(pattern)`、`.param(name)`、`.ui()`、`.max(n)`、`.inherit_providers()`、`.reap_on_stop()`、`.contribute(\|e\| …)`。全名 `<扩展 id>.<模板 id>`。实例的 id 就是建它时给的 `name`，全进程唯一；名字和参数只能是字母、数字、`-`、`_`、`.`，不能以 `.` 开头。`data_root` 默认 `{name}`，可用 `{name}` 和声明过的参数，在 `~/.<product_id>/instances/` 下；建过的实例记在 `kernel/instances.json`。`.ui()`：界面能按它建（只填 `param` 放开的参数）。`.max(n)`：至多 n 台。`.inherit_providers()`：这个模板的实例也看得到 `main` 的 provider（设置页配的）——建实例时、以及每次 `settings.setProvider` 之后，Harnix 把它们（`providers` 列表与 `model.order`）并进实例数据根的 `settings.json`（0600）再让它 `engine.config.reload`；Harnix 写过哪些 id 记在 `.inherited-providers.json`，只动这些，实例自己配的同名 provider、自己写的 `model.order` 不覆盖。密钥不复制：provider 的密钥在产品的密钥库里（§17.3），每台实例都向它要。`.reap_on_stop()`（缺省关）：停下或重启时收掉会话留下的进程。引擎跑的每条命令各自成一个会话（`setsid`），连同它放到后台的进程，所以收它们的是引擎自己：两种载体都在实例的全局设置层打开引擎的 `sandbox.reap_on_close`，引擎正常停下时停掉它命令的进程组（进程内实例只有这一层）；spawn 的模板再给 daemon 带 `--reap`，引擎把这些进程组记在数据根的 `daemon/groups/harnix.json`，daemon 被 `kill -9` 或崩溃后再起来时，新引擎先停掉上一次留下的，再建会话。spawn 的 daemon 本身也自成一个会话：它退出、被杀、崩溃或看护重启时，Harnix 把还留在 daemon 会话里的进程（命令之外的那些）TERM、等 1.5 s、KILL。daemon 在自己的会话里收不到终端的 Ctrl-C，退出照旧跟着 stdin 关闭走；命令里再 `setsid` 出去、离开了记下的进程组的进程收不到；实例视图带 `reap: true`。`.contribute(\|e\| …)`：两种载体都有的原生贡献。进程内模板把它并在载体自己的贡献之后；spawn 模板的贡献留在产品进程里：它的工具、钩子与门经通往 daemon 的链路提供、在这里作答，场景层的会话建在 daemon 的基础场景上并带上该层追加的东西；attach 的 daemon 没有。场景层不是引擎自己的场景，不列进 `EngineProfile.scenes`：列了的会被滤掉，当缺省场景则被拒 |
| `TemplateCarrier` | `InProcess { engine }`（只有扩展的模板能带原生贡献）、`Spawn { engine, program: Option<PathBuf>, args }`（`None` = 本二进制的 `daemon` 子命令）、`Attach(AttachTo { socket \| tcp + token })` |
| `EngineContribution`（`r.engine()`） | `.scene(SceneLayer)`、`.provider(Arc<dyn ToolProvider>)`、`.prompt_gate(Arc<dyn PromptGate>)`、`.agent_package(AgentPackage)`（扩展自带的 Agix 插件：`AgentPackage::new(name).file(path, bytes)`，要有 `plugin.toml`；§6.3。`r.engine()` 上的只到 `main` 实例，模板的实例在 `InstanceTemplate::contribute(\|e\| { e.agent_package(..); })` 里给） |
| `engine::EngineProfile` | `scene = "harnix"`、`scenes = []`、`model = "claude-sonnet-4-6"`（没定义 provider 时引擎自带的 `anthropic` 用的模型）；`max_tokens`、`session_cap`、`session_idle_timeout_secs`、`permission_prompt_timeout_secs` 缺省不写：写了就在引擎的整个生命里压过每一层设置文件（引擎的 `cli` 层，设置页改不了它），不写就照设置（引擎的缺省分别是 32000、32、3600、300）；builder：`EngineProfile::new().scene(..).scenes(..).model(..)` |
| `engine::Tool` 等 | `Tool`、`ToolSpec::new(name, description, schema)`（`.doc`、`.source`、`.read_only`、`.concurrency_safe`、`.destructive`）、`ToolCx`（`session_id()`、`root_session_id()`（委派会话发的调用是它的根会话）、`turn_id()`（根会话这一轮的 id，引擎没说时 `None`）、`turn()`（`TurnRef`）、`project()`、`cwd()`、`depth()`、`chain()`、`cancel()`、`progress()`）、`ToolOutput`（`text`、`error`、`json`、`.with_structured(..)`；`.ending_turn(message)`：这一批工具答完这一轮就结束、不再调模型，`turn_complete` 的 `stop_reason` 是 `ended_by_tool`（照常算一轮正常结束），`message` 是给的话；只对模型在一轮里发起的调用有效，`RunCode` 里、宿主在轮外发起的调用照常答；调用之后的 hook 改判为拒绝时不结束，`error` 照样结束；扩展包的工具没有这一项）、`ToolError`、`Permission::{Allow, Ask, Deny}`、`ToolProvider`、`ToolHook`、`ToolCallFacts`、`HookDecision`、`SceneLayer`（`.prompts_from(source)`）、`SceneBase::{builtin, builtin_with, named}`、`PromptText::{cached, plain}`（`.with_source(..)`、`.source()`，§6.1）、`PromptGate`、`PromptFacts`、`PromptDecision`、`Delivery`、读者 `engine::readers::{Recordings, Transcripts}` |

### 17.4 `Access`、能力、`Trust`、`Subject`

**主体 `Subject`**：准入只发四种。

| 值 | 是谁 |
|---|---|
| `Kernel` | 本二进制：装配、内核行的内部调用 |
| `Device { id }` | 一台配对过的设备，或本机带令牌的页面：一个人 |
| `Extension { id }` | 一个扩展以自己的身份：原生经 `ExtensionContext`；扩展包的后端经 `host.call`；扩展进程经扩展线 |
| `Engine { instance }` | 一台实例的引擎，只在审计里出现（记它做的事，如扩展的引擎发得太多）；没有哪一行对它开，也没有引擎回头调本进程的 HTTP 端点 |

标签：`kernel`、`device:<id>`、`ext:<id>`、`engine:<instance>`。0.4.2 的 `Principal` 不存在了：`Principal::Device` → `Access::device()`。

**一行对谁开放 `Access`**（方法、主题、路由的每一行都有一个）：

| 构造 | 谁能调 |
|---|---|
| `Access::kernel()` | 只有内核，直到 `with_*` 再开 |
| `Access::device()` | 设备与内核；**不含扩展**。扩展要另写 `.with_extensions()` |
| `Access::extensions()` | 只有扩展（与内核） |
| `Access::only(id)` | 只有某一个扩展 |
| `Access::capability(cap)` | 只有内核与持有 cap 的扩展；设备永远不在里面 |
| `Access::refused(why)` | 只有内核，对别人说明理由 |
| `Access::hub_owned(why)` | 谁都不行、不能授予：绕过中枢的方法 |
| `.with_device()`、`.with_extensions()`、`.with_extension(id)`、`.requiring(cap)`、`.refusing(why)`、`.scoped(RowScope)` | 在上面的基础上加 |

`RowScope`：`Open`（与 space、会话无关）、`Space`（作用在一个 space 上）、`Session`（作用在一个会话上）；扩展包的调用按它收窄到自己的 space 与会话。

**两条要记住的**：

- `Access::device()` 是**只对设备（与内核）开**。人经界面做的决定——批准与拒绝、授予与撤销、设置、设备、包与安装、系统动作——都该是它：第一方扩展的行
  （`observability.*`、`settings.*`、`packages.*`……）、`harnix.session.setModel`、`harnix.bulk.upload`、示例 hello-app 的全部行。第一方扩展替设备做时用的是它自己的能力。
- **扩展也要调的行，明写 `Access::device().with_extensions()`**：中枢的会话行与主题、引擎直通、实例登记表、内核自述（`harnix.hello`、`harnix.ui`、`harnix.extensions`、
  `harnix.diagnostics`、`harnix.audit`、`harnix.reachable`）、扩展发布的主题（缺省）。`harnix.session.respond` 对扩展开（flow 按策略作答）；
  扩展包被收窄到自己的 space，所以包只能答自己 space 里会话的提示。`tests/live/api/method-table.spec.ts` 守着：批准、拒绝、授予、撤销、安装、卸载、配对这类不要能力的行不许列扩展。

**信任 `Trust`**：写在扩展的登记里，一处。`Origin`（原生，出身即信任：由每行的 `Access` 判，不另设白名单）；`Consent { calls, carrier }`（扩展包：只到同意记录里的 `calls` 与它自己的名字，
再按 `RowScope` 收窄；`carrier` 是 `PackageCarrier::{Wasm, Process}`）。`cx.grants().trust()` 读它。

**内核能力目录 `harnix::caps`**：

| 内核能力 | 意思 | 原生 | 扩展包 | 谁用 |
|---|---|---|---|---|
| `instances.admin` | 停、重启任何非内核拥有的实例；按任何模板建实例、列出全部模板 | ✔ | | —（应用自己的调试面） |
| `engine.inspect` | 读**任何**会话的内部：`inspectContext`、`tasks`、`taskOutput`、`goal`、`history`；引擎里模型建的定时 `engine.schedule.list` | ✔ | | observability（会话的上下文、后台任务的输出）、flow、settings（会话的 MCP 上下文，可选）、schedule（可选）、devtools |
| `engine.control` | 改任何会话的内部：`stopTask`、`messageTask`、`startAgent`（在一个会话下由宿主起一个子 Agent，花它的账、在它的权限下干活，每次都记进时间线）、`dropMessages`、`editMessage`、`compact`、`clear`、`setModel`、`setPermissionMode`、`rename`、`setGoal`、`updateGoal`；读、改项目的信任：`engine.project.status`、`engine.project.trust`；删引擎里模型建的定时 `engine.schedule.delete` | ✔ | | flow、harnix-app（项目信任，可选）、schedule（可选）、observability（替人停后台任务、改写或去掉人说的话：`stopTask`、`editMessage`、`dropMessages`，可选） |
| `engine.config.read` / `engine.config.write` | 读 / 写引擎设置与 provider；后者含 `engine.config.reload`、`harnix.instances.inheritProviders`、宿主服务 `ProviderKeyStore` 与 `SettingsTiers`（§17.8） | ✔ | | settings、packages（写，可选） |
| `engine.plugins` | Agix 插件的装、卸、启停、重读；往实例里放 skill | ✔ | | plugins、packages |
| `engine.functions` | 调 Agix 插件的函数（`engine.plugin.call` / `cancel`）：在一个会话的环境里跑、走它整条工具管线，算宿主的调用（会话要问的视同允许，deny 与 plan 照拦）；每次调用都记进时间线。列出函数（`engine.plugin.functions`）不要它 | ✔ | | packages、flow、devtools |
| `engine.exec` | 在引擎的沙箱里跑宿主自己的命令（`engine.exec.run` / `cancel`）：不经模型、不问权限、不进会话，与 `Bash` 同一套沙箱（缺省只读、断网、最小环境；可写的目录、联网、追加的拒读由调用方声明），时限至多 30 分钟；每次运行都记进时间线。只有产品自己在进程内起的引擎有它（引擎的自述 `capabilities` 里有 `host_exec`）；派生或连上的 daemon、扩展进程自己的引擎答没有这个方法 | ✔ | | flow（命令门禁、plan、`flow.exec`） |
| `sessions.observe` | 收到每个会话每一轮结束、每件任务完成时中枢的记录（`ExtensionContext::turns()`，§17.5）：工具名、次数、用量、耗时、模型与 provider、项目路径，**不含说了什么** | ✔ | | metrics、packages（告诉包自己 space 的一轮怎么结束）、devtools |
| `engine.export` | `engine.session.export`、`harnix.session.import` | ✔ | | harnix-app |
| `engine.mcp` | 引擎的 MCP 服务器与登录：`engine.mcp.addServer`、`updateServer`、`removeServer`、`setEnabled`（写 `tier` 指的那一层）、`reconnect`、`auth.start / complete / cancel / logout` | ✔ | | settings（可选） |
| `engine.mcp.call` | 以宿主的名义列出、调用引擎 MCP 服务器的工具（`engine.mcp.tools`、`callTool`、`cancel`）：不在任何一轮里、不进对话，走一个会话（给 `session_id`）或一对项目与场景的整条工具管线，会话要问的视同允许，deny 规则与 plan 模式照拦；每次调用都记进时间线。只在编进 MCP 模块的引擎上有（自述 `capabilities` 里有 `mcp_call`） | ✔ | | flow（`via: mcp` 的确认） |
| `recordings.read` · `transcripts.read` | 录像与用量的读者 · 转录的读者；都经引擎的协议读（`session.calls`、`call`、`callBlob`、`search`），每台实例各有一套，实例连不上读者返回 `Unavailable` | ✔ | | observability · harnix-app |
| `recordings.rerun` | `engine.session.rerunCall`：录像里的一次调用换掉或去掉系统块、删掉消息后重发给真实 provider，答新应答与差异；不写录像、不改会话、不计入会话的花费，花 provider 的钱，整段系统提示词都发出去。回放照旧是进程的决定，不因它放开 | ✔ | | devtools（只在 `[dev] devtools = true` 时有） |
| `process.observe` | 版本、运行时长、内存、线程、已连接的客户端；各扩展的日志 | ✔ | | observability（可选） |
| `devices.manage` | 配对码、列设备、撤销设备 | ✔ | | devices |
| `extensions.manage` | 拿 `harnix-host-api` 的 `HostServices`：运行期登记扩展、拉起扩展进程、收养扩展进程的引擎 | ✔ | | packages |
| `ui.page` | 进页面的 ES 模块 | ✔ | 只 `trusted` 发布者 | — |
| `events.all_tools` | 看到每个会话的每一次工具调用 | | ✔ | — |
| `feedback.read` | 订主题 `harnix.feedback`：收到人对回复的每一条反馈，评分、类别、备注原文，连同会话（§7.3） | ✔ | | —（缺省谁都没有） |
| `net:<主机>` · `env:<名字>` · `storage:<MB>` · `fs:data` · `fs:project` | 扩展包的资源能力 | | ✔ | — |

扩展自己声明的能力不在这张表里，列在 `harnix.extensions` 的那个扩展下：例如定时扩展的 `schedule.manage`（别的扩展要建、改、删定时、读投递记录，就要被授予它；设备不用，人管自己的定时，[Harnix app](harnix-app.md) §9）。

**跨 space 不是一项能力**：同页的代码能声称任何 space，所以「在一个 space 里看别的 space 的会话」只防误。它是 space 声明上的标志 `cross_space()`，只有原生扩展能声明；
真正的跨 space 读写权力在 `engine.inspect`、`engine.control`、`instances.admin`，它们才是安全边界。
把一个会话给另一个 space 看或用，是它拥有者的事，不是声称的事：`cx.sessions().expose`（§17.6），同样只防误。

### 17.5 运行期：`ExtensionContext`、`Call`

| `ExtensionContext` | 说明 |
|---|---|
| `id()` | 扩展 id |
| `grants()` | `GrantsView`：`has(&cap)`、`capabilities()`、`trust()` |
| `config::<T>()` | profile 的 `[ext.<id>]` 节 |
| `data_dir()` | 这个扩展自己的数据目录（`<状态目录>/ext/<id>/data/`，见 §20） |
| `projects_dir()` | 本产品的项目根：选项目的起点、新项目建在这里 |
| `product()` | `ProductNames`（`harnix::engine::ProductNames`）：`project_dir()` 项目数据目录的名字（`.harnix` 或 `.<product_id>`）、`data_dir_of(项目)`、`product_name()` 引擎自称的名字、`product_id()` 它的小写（§5.4、§18） |
| `credentials()` | `&dyn Credentials`：`.get(reference) -> Result<Secret, String>` |
| `topics()` | `Topics`（§17.3） |
| `call(method, params)` | 以 `ext:<id>` 的身份调任何方法（根调用），和设备走同一个准入点、同样审计。从扩展的工具里发的，算调这个工具的那一轮的（`CallMeta::turn()`，审计照它记）；扩展自己 spawn 的任务里发的，不属于哪一轮 |
| `turns()` | `sessions.observe`（只给原生扩展）：`TurnFeed`，从现在起中枢对每个会话每一轮结束、每件任务完成时做的记录。`recv().await` / `try_recv()` → `FeedItem::Record(Arc<SessionRecord>)`（`SessionRecord::Turn(TurnRecord)` 或 `::Task(TaskRecord)`；引擎在一轮结束后做的记忆提取也是一条 `Task`，`kind` 为 `memory`、`status` 是引擎的结局 `saved` / `empty` / `failed` / `abandoned`、`task_id` 为 `memory:<它跟着的那一轮>`，它的用量不在任何一轮里）或 `FeedItem::Dropped(n)`：读得慢、落后 `RECORDS_CAPACITY`（1024）条时丢最旧的没读的并说丢了几条，不拖住中枢；`dropped()` 是一共丢的。一轮的记录在它的 `harnix.turn_settled` 帧发出之前做好；记录只有名字、次数、用量（`usage` 是 `Tokens`：四项计数，线上的键仍是引擎的 `input_tokens` 等；引擎给的整个对象原样在 `usage_raw`）、时间——各步、工具（名字、耗时、出错与否；宿主工具的 `structured` 输出，超过 64 KiB 只记大小）、子 Agent 的步与工具（`delegate_steps` / `delegate_tools`，带 `agent_session_id`，不进 `steps`）、链路自己做的裁决（`decisions`：权限代答、工具钩子的拦与加话、门的拒收、`not_here`，各带谁做的、结果、调用号、耗时，不含入参）、压缩、换 provider、引擎的合计与 `usage_breakdown`、由谁发起、在哪个 space 与项目——**没有说了什么**；中枢没听全的一轮标 `partial`（各步可能不全，合计仍是引擎说的）。类型从 `harnix::ext`（即 `harnix_contract::s1`）取 |
| `sessions()` | `Sessions`，见 §17.6 |
| `instances()` | `Instances`：`create(template, name, params)`、`ensure(template, name, params)`（幂等，并发调同名也只建一台，`start` 里用）、`ensure_ready(template, name, params, timeout)`（同上，等到 `ready` 再返回；`down` 或超时报 `INSTANCE_UNAVAILABLE`）、`wait_ready(instance, timeout)`、`stop(instance)`（数据根留着） |
| `engine(instance)` | `Option<EngineView>`，一台实例的只读视图：`instance()`、`active_scenes()`、`model()`、`trust()`；要能力的：`recordings()`（`recordings.read`；`calls`、`call`、`turns`、`envelopes`、`usage`、`usage_by_day`）、`transcripts()`（`transcripts.read`；`search`，返回 `Result`，实例连不上是 `ReadError::Unavailable`）。每台实例都有读者：`main`、进程内的模板实例、spawn、attach 的实例与 `proc.<id>`。
录像按根会话存：整棵会话树（侧链、子 Agent）的调用在根会话的一份录像里，`calls` 的 `index` 是引擎给这次调用的编号（读者按编号找，不按列表下标；引擎跳过的号就是没有），行上有 `session_id` 与 `parent_session_id`。录像只覆盖最近一次运行（daemon 重启后第一次调用会把它重写），`calls`、`turns`、`envelopes`、`usage` 的结果带 `run`，读者见过上一次运行消失时标 `earlier_run`，用量不是跨运行的合计。`calls` 的列表只有每次调用的概况与工具调用的名字、字数，工具的输入与结果在 `call` 的详情里。`usage` 不叫醒休眠的模式 3 进程，给读过的旧数并标 `stale`，其余读者的调用会叫醒它。`usage_by_day(sessions, &DayWindow::new(since_ms, offset_minutes))` 把每个会话整棵树的调用按发出的那天（日界在东 `offset_minutes` 分钟）和模型加起来，`since_ms` 那天之前的不给，同样不叫醒；读者另记每个会话的这份合计，会话没再动就不重读录像。`Recordings` 的实现方不写它时，缺省答 `Unreadable` |
| `process()` | `process.observe`：版本、运行时长、内存、线程、已连接的客户端 |
| `bulk()` | 一次性上传凭据：`grant(max_bytes)`、`grant_named(name, max_bytes)`（文件名以清理过的 `name` 结尾，给按名字或后缀读它的，如 `plugins.upload`） |
| `ui()` | `UiPublisher`：运行期发布的界面条目（`plugins` 发 Agix 包的 `[[x-harnix-ui]]`） |
| `devices()` | `devices.manage`：`list`、`pair_begin`、`pair_complete`、`revoke` |
| `service::<S>()` | 一个有名字的宿主服务；`S` 只给名字（`NAME`）和交出来的类型（`Handle`），要什么能力由提供它的宿主按名字定、按授予查——请求方自己写的类型说了不算。现在的服务是 `harnix_host_api::HostServices`（`extensions.manage`，只有宿主组件用）、`ProviderKeyStore`（`engine.config.write`：产品保管的 provider 密钥）与过渡的 `SettingsTiers`（`engine.config.write`，只有 `settings` 用）（§17.8） |
| `listen()` / `listening().await` | 进程监听在哪：`Listen { addrs, url }`（`addrs` 是实际绑上的地址，`--port 0` 时是系统给的端口；`url` 是 `http(s)://<第一个地址>/`，不带令牌）。扩展的 `start` 在监听**之前**，所以 `start` 里 `listen()` 是 `None`；要写运行记录就 `tokio::spawn` 一个任务 `listening().await` |
| `provide(v)` / `provide_arc(arc)` / `state::<T>()` | 扩展状态，handler 里用 `call.state::<T>()` 拿 |

`ExtensionContext` 没有公开构造；调不属于自己的能力答 `REFUSED`，`data = {reason: "capability", capability}`。
**拿不到的**：中枢、`EngineLink`、路由表、授予表、数据根的路径、载体的管道。

`Call`（handler 拿到的那一次调用）：`subject()`、`device()`（是设备调的就给设备 id）、`on_behalf_of()`、`ext()`（`&ExtensionContext`）、`state::<T>()`、
`cancelled().await`、`deadline()`、`run(future)`（与取消、截止时间赛跑：`CANCELLED` / `DEADLINE_EXCEEDED`）、`call(method, params)`（以这个扩展的身份、作为子调用，
链、取消、截止时间都带过去）、`meta()`。`MigrateContext { id, data_dir, config }`；`MigrationReport::none()` / `::applied(steps)`。

### 17.6 会话：`cx.sessions()`

| 方法 | 说明 |
|---|---|
| `create(SessionSpec) -> SessionRef` | `SessionSpec::new()` 再 `.space(..)`、`.instance(..)`、`.scene(..)`、`.project_root(..)`、`.provider(..)`、`.model(..)`、`.effort(..)`（会话自己的推理强度，`low` … `max`）、`.permission_mode(..)`、`.ask(规则)`、`.deny(规则)`、`.output_schema(..)`、`.recording(..)`、`.token_budget(n)`（会话从建起至多花的 token：输入、写缓存与输出，引擎的 `session.token_budget`；花完了每一轮以 `stop_reason: "budget_exceeded"` 结束、不再调模型；只能比设置更窄）、`.without_memory_extraction()`（每轮结束后不从对话里提取记忆，引擎的 `memory.extract: false`：用完就关的会话不为提取多调一次模型；召回照旧；只能关，不能从这里打开）。推理强度、权限模式与规则是会话自己的一层设置（引擎的 `options.settings`），只能比设置更窄：更宽的模式被夹回，没有 allow——会话不能放开设置没放开的。规则是引擎的规则串：工具名（`Write`）、命名空间（`mcp__db`，下面所有工具）或带内容（`Bash(git push:*)`） |
| `open_or_create(SessionSpec) -> Created {session, existed}` | 同 `create`，并说会话是不是本来就有：`SessionSpec::session_id(..)` 给的 id（引擎自己的写法，BASE58 的 UUID）已经是一个会话时答它本身，`existed: true`；场景、项目或选项不同则拒（`SESSION_EXISTS`）。流程扩展用它让开运行的会话幂等 |
| `open(instance, session_id)` | 已有的会话（内存里的或只在磁盘上的） |
| `send(&s, text, OnBusy)` | `OnBusy::{Queue（默认）, Reject, Interrupt, Steer}` |
| `send_with(&s, text, SendOptions)` | `SendOptions::new().on_busy(..).attachment(..).reference(SessionRef)`；`Attachment::{file(path), text(path, content), image(media_type, base64)}`；`reference` 同输入框的 `@session`（那个会话的转录作为文本附件）；带附件的不 steer |
| `interrupt(&s)` / `close(&s)` | — |
| `move_to(&s, space)` | 把会话连同转录改归另一个 space（`harnix.session.move`）：给把一类会话从一个 space 挪到另一个的应用。已经在那里就不变；答 `{space, from, moved}`。设备调不了（会话归哪个 space 是应用定的）；没有那个 space、或它是 `cross_space()` 或 `no_sessions()` 的、或实例归别的 space，答 `SPACE_MISMATCH` |
| `expose(&s, space, Exposure)` / `unexpose(&s, space)` | 把会话展示到另一个 space（`harnix.session.expose {instance, session_id, to, interact?}` / `.unexpose {…, to}`），归属、实例、启动者不变：声称 `space` 的调用能**看**它（`harnix.session.attach / detach / tasks / outline / skills / hooks`、`harnix.topics.subscribe`、`engine.session.get / history / entries / resume`）；`Exposure::interactive()` 还能**说**（`harnix.session.send / respond / queue.remove / queue.edit / interrupt / rewind / feedback / entries.append`）；`Exposure::view()` 只看。`close / delete / fork / rename / setModel / setPrompt / move` 与没登记的新方法无论怎样展示都只能从它自己的 space 调（`SPACE_MISMATCH`，消息说明是展示的）。答 `{instance, session_id, space, to, exposed, interact, changed}`；再 `expose` 一次是改 `interact`。只有**建它的扩展**（create / fork / import 的主体）能调，别的扩展与设备答 `REFUSED`；`to` 要是这个应用有的 space（只有界面的也算），不能是它自己的、关掉的、`cross_space()` 的（`SPACE_MISMATCH`）。记在中枢账本，重启不丢，随会话删除；不写跨 space 审计。行里 `exposed_to: [{space, interact}]`；`harnix.sessions.list {space}` 与按 space 裁的 `harnix.instances.sessions` 里，展示来的行另带 `exposed_from` |
| `append_entry(&s, Entry::new(event, payload))` | 扩展条目：命名空间由中枢定为你的扩展 id；只给人看 |
| `entries(&s) -> Vec<Value>` | 本扩展写过的条目，最早的在前 |
| `tap(&s)` / `tap_with_capacity(&s, n)` | 帧流，默认容量 `TAP_CAPACITY = 512`。`tap.next()` → `TapEvent::Frame(json)` 或 `TapEvent::Lagged { last_seq }`；落后了 `tap.catch_up()`；`tap.last_seq()` 是读到的最后一帧的 `seq`。`tap.next_settled() -> Option<Value>`：跳过别的帧，只等下一个 `harnix.turn_settled` 的 params；满了时结算帧另存（最多 `SETTLED_HELD = 64`），落后也不丢。`tap.catch_up_settled()`：同 `catch_up`，另存的结算帧按位置放回 `next()` 读的队列。`outcome` 有 `stop_reason`、`usage`、`text`（回答文本，最多 64 KiB，超了 `text_truncated`）、`tool_calls`（`[{id, name, is_error?}]`），有才有的 `structured_output`、`message` |
| `in_space(space)` | 返回同样的句柄，经它的每个调用都声称那个 space（落在 create / open / send / send_with / interrupt / close / entries / append_entry；`move_to` 的 `space` 仍是目标）。用归 space 的实例时要它；`SessionRef` 不加字段：它是身份键 |

没有记录的会话（引擎自己建的，如子 Agent 的）归 space 的顺序：引擎报了父会话就随父会话的 space；否则是它所在实例的 space（实例归 space 时）；再否则是缺省 space。
`SessionRef::new(instance, session_id)`（字段 `instance`、`session_id` 公开，`#[non_exhaustive]`，不会再加字段）：会话的全名永远带实例。

### 17.7 错误：`RpcError`、`harnix::codes`

`RpcError::new(code, msg)`、`::with_data(code, msg, data)`、`::invalid_params`、`::not_found`（没有这个**方法**，-32601）、`::missing`（`NOT_FOUND`）、`::conflict`（`CONFLICT`）、`::refused`；
字段 `code`、`message`、`data` 公开，结构 `#[non_exhaustive]`：读字段、`RpcError { data: Some(d), .. }` 模式都行，构造只经构造函数。

| 码 | 名字 | 含义 |
|---|---|---|
| -32700 / -32600 / -32601 / -32602 / -32603 | JSON-RPC 标准 | 解析、请求、没有这个方法、参数、内部 |
| -31000 | `REFUSED` | 方法存在，这个主体不许调（和「没有这个方法」是两回事）。能力不够：`data = {reason: "capability", capability}`；白名单之外 `reason: "outside_calls"`；范围之外 `reason: "scope"` |
| -31001 | `HANDSHAKE_REFUSED` | 握手没谈拢：版本、贡献点 API、拓扑 |
| -31002 | `INSTANCE_NOT_FOUND` | 没有这台实例 |
| -31003 | `SPACE_MISMATCH` | 会话不属于调用方声称的 space。**防 bug，不是权限** |
| -31004 | `INSTANCE_UNAVAILABLE` | 实例在，但现在够不着（daemon 重启中、协议版本不符、扩展进程重起期间的 `proc.<id>`） |
| -31005 | `BUSY` | 这条单双向连接上已有 `limits.max_in_flight`（16）个请求没答，或排队与在途已满；这一个没执行，等一个答了再发。`data.limit` 写是哪个上限 |
| -31006 | `NOT_FOUND` | 方法在，问的那样东西不在：会话还没有录像、录像里没有第 n 次调用、没有这个工作区、没有这个流程运行、扩展发布了自己没声明的主题。实例不在仍是 `INSTANCE_NOT_FOUND` |
| -31007 | `CONFLICT` | 要动的东西已经变了，这次调用现在做不成：流程工作项的租约不是你的了、运行的版本已经往前走。重读再试 |
| -31008 | `CANCELLED` | 调用被取消 |
| -31009 | `DEADLINE_EXCEEDED` | 过了截止时间（扩展包后端超过 `timeout_ms` 也是它） |
| -31010 | `EXTENSION_UNAVAILABLE` | 扩展在、现在答不了：`data.failure` ∈ `starting`、`stopped`、`faulted`（被置于一旁）、`reentrant` |

分界：**实例**够不着是 `INSTANCE_UNAVAILABLE`；**扩展**的方法与工具够不着是 `EXTENSION_UNAVAILABLE`。引擎的错误码（`-32000` 段）原样透传（例如会话不存在是 -32000）。

### 17.8 宿主组件：`harnix-host-api`

`packages` 与两个载体是**宿主组件**：写成扩展的形状、经同一个登记口与授予进来，但要碰几样普通扩展不该看到的管道（运行期登记、拉起扩展进程、收养引擎）。
那几样在 `harnix-host-api`（S3），经 `cx.service::<HostServices>()` 拿，要 `extensions.manage`。**应用的扩展用不到它**；测试应用的 `fakehost` 经它演示。
接口（`HostApi`、`DynamicRegistrar`、`ExtensionHandle`、`Carrier`、`AdoptedEngine`……）写在 crate 自己的文档注释里（`crates/host-api/src/lib.rs`），
宿主对动态描述做的七项结构检查与为什么这样分见 [concept](concept_and_architecture.md) §4.4。`Carrier::turn_settled(id, record)` 把中枢对一个包自己 space 的一轮的记录交给它的载体，
载体经 `Control::turn_outcome` 告诉包的宿主，包的 `turn.settled` 由此带上 `outcome`（[扩展包](harnix-ext-package.md) §15）。S3 随骨架变，不在扩展接口的稳定承诺内。

同一个 crate 里还有一个**过渡**服务 `SettingsTiers`（`cx.service::<SettingsTiers>()`，要 `engine.config.write`，句柄 `dyn SettingsFiles`：
`global(instance)`、`scene(instance, scene)` 给出一台实例的引擎读的全局层与场景层 `settings.json` 在哪）。它是 Agix 设置目录的布局，只有第一方 `settings` 用，
只用来在设置页上标出各层的文件——读写都经引擎的协议（`engine.config.get`、`engine.config.set`、`engine.mcp.*`），协议能报出各层的路径之后连它一起删；所以在 S3，不在 S1。

**`ProviderKeyStore`**（`cx.service::<ProviderKeyStore>()`，要 `engine.config.write`，句柄 `dyn ProviderKeyring`：`set(provider, key)`、`present(provider)`）：
provider 的密钥不在引擎的设置里，由产品保管，产品跑的每台引擎在 provider 的环境变量没给时向它要；引擎建 provider 的客户端时才读，
所以这里写的密钥在下一次 `engine.config.reload` 生效。设置页的「模型」写它，读回来只有有没有，从来不给密钥本身。

### 17.9 日志：扩展日志

扩展照常用 `tracing` 写日志，不用自己标是谁的。本进程另记一份**扩展日志**：属于某个扩展的行，按扩展分开、有界地留最新的（每个扩展至多 500 行，全进程至多 4000 行，
超出时先丢全进程最旧的；一行的消息至多 2 KiB），和进程自己的日志分开过滤，`RUST_LOG` 不影响它。设置 → 诊断里的「扩展日志」读它（[Harnix app](harnix-app.md) §12.2）。

一行算谁的，按这个顺序认：

| 来源 | 怎么认 | `origin` |
|---|---|---|
| 扩展进程（模式 3）的 stderr | 载体读 stderr 的那一端把每行记成这个扩展的（字段 `extension`、`stream = "stderr"`），级别照子进程那行写的 | `process` |
| 宿主关于某个扩展的行 | 事件带 `extension` 字段（停用、迁移、扩展进程起来了……） | `host` |
| WASM 扩展包 | 它的 `host::log`，以及它的载体关于它的行（字段 `package`）；`debug`、`trace` 的也留 | `package` |
| 原生扩展 | 宿主在扩展被要求做的每件事外面开一个 span（`harnix_kernel::EXTENSION_SPAN`，即 `harnix.extension`，字段 `extension`）：应答一个方法、计算一个主题、订阅、`start`、`stop`。span 里 `info` 及以上的事件都是它的；一个扩展调另一个，被调的那个应答时写的是被调者的 | `call` |

**原生扩展自己 `tokio::spawn` 的任务不在那个 span 里**，它写的行不进扩展日志（进程日志里照有）。要它们也算进来，把当前 span 带过去：
`tokio::spawn(work.instrument(tracing::Span::current()))`，或在事件上写 `extension = %cx.id()`；这样带过去的行仍不属于哪一轮。

**一行带着它是在哪写的**：可选的四个键 `call_id`（这个扩展的方法的那次调用，本进程给的 id）、`session_id`、`turn_id`（调扩展的工具的那一轮：
会话与宿主给这一轮起的 id，录像与遥测也用它）、`tool_use_id`（模型的那次工具调用），各取写这一行时**最内层带它的 span** 的。
扩展的工具每次被调都在扩展的 span 里跑，带着这三样（`session_id` 是根会话：委派会话发的工具调用记的是它的根会话；引擎没说是哪一轮时没有 `turn_id`）；
一个扩展的工具调另一个扩展，那一行算另一个扩展的调用，仍在工具的会话与轮次里。没有的键不出现在行里。

读它：`harnix.extensions.log {extension?, session_id?, turn_id?, level?, after?, limit?}`（要 `process.observe`；`session_id`、`turn_id` 只留带这个会话、这一轮的行；设备经 `observability.extensions.log`，它只转这六个键，设备直接调内核这一行被拒）。`level` 是要的最低级别，`after` 是一行的 `seq`
（全进程递增），答 `after` 之后、合乎条件的最新 `limit` 行（缺省 500，至多 1000），旧的在前：`{lines: [{seq, at_ms, extension, level, origin, target, message, call_id?, session_id?, turn_id?, tool_use_id?}], last, extensions: [{extension, lines}], dropped}`。
`last` 是日志里最新一行的 `seq`，下一次读拿它当 `after`；`dropped` 是开机以来丢掉的行数。类型在 `harnix_contract::wire`（`ExtensionLog`）。

---

## 18. profile（TOML）

**Harnix 自己的每一节都是 `deny_unknown_fields`，且每一节有一个所有者**：写了不认识的键、没有所有者的节，进程拒绝启动并说哪一行。
`[ext.<id>]` 的内容由那个扩展的 `Config` 类型读（第一方扩展一律拒绝未知键；你的扩展自己定）；装配不认这个 id、又是扩展包 id 形状的节交给 `packages`，
它也没装就进诊断（包可能刚卸掉）。

**时间带单位**：秒的键以 `_secs` 结尾（`session_idle_timeout_secs`、`idle_secs`）。新加的键照这个写；已有的键与命令行开关不改名
（改名会让应用的配置失效），没写单位的在旁边注明。

```toml
[engine]                       # main 实例；字段同 EngineProfile（§17.3）；不写 profile 时是产品的 default_engine（§17.1）
scene = "harnix"
scenes = []
model = "claude-sonnet-4-6"
# 下面四个缺省不写，由设置决定；写了就固定下来，压过设置文件（设置页改不了）
# max_tokens = 32000
# session_cap = 32
# session_idle_timeout_secs = 3600   # 会话闲置多久从内存里放下（转录在盘上，再开即回）
# permission_prompt_timeout_secs = 300   # 权限询问等人多久

[transport]
topologies = ["single_duplex"]  # 缺省；还有 "split_streams"（在代理后面时加上）、"request_only"
host = "127.0.0.1"             # IP 字面量（不是主机名），启动时解析，不是地址就起不来；非回环要 TLS 和配对过的设备
port = 4080
launch_link = false            # true：令牌不进页面，浏览器凭一次性启动链接换 cookie；监听非回环时不看这一项，一律如此
extra_origins = []             # 回环之外允许的浏览器 Origin，例如 "https://192.168.1.20:4317"

[brand]
name = "Helm"                  # 页面标题、左栏产品名；不写是 Harnix
icon = "brand/helm.svg"        # 品牌图标（SVG），相对 profile 所在目录；服务在 /brand/icon.svg
product_id = "helm"            # 程序自己的目录 ~/.helm（§20），也是项目里的目录 .helm（§5.4）；小写字母、数字、`-`，字母开头；不写是 harnix
# project_dir = ".helm"        # 项目数据目录，不写是 .<product_id>（再不写是 .harnix）；`.` 开头、小写字母数字与 . _ -，不能是别的工具的（.git、.claude、.github…）
# product_name = "Helm"        # 引擎自称的名字（模型看到的、请求的 User-Agent、worktree 的分支前缀），不写是 name（再不写是 product_id、Harnix）；
                               # ASCII 字母开头、至多 32 个字母数字 - _，小写后不能是引擎在项目 state/ 里用的名字（memory、scratchpad、history…）。
                               # name 不合这条（有空格、中文）就必须写它，否则启动时报错，指明该写哪个键。它是引擎的 product；
                               # 引擎自己的名字（插件脚本里的全局名 agix）不归产品改，没有键

[shell]
model_switch = true            # 加 harnix.session.setModel，能在输入框换模型（只限调用方声称的 space 的会话）；false 不加。不写是产品的 .model_switch（§17.1），它不说是 false
new_session = true             # false：整个外壳不画「新会话」、⌘K 不归外壳（每个 space 都这样；space 自己的 newSession 照旧叠加）；只是界面
narrow_details = "over"        # ≤ 960 宽时打开的右栏：over（缺省）是从右边盖住中区的抽屉；beside 三栏并排（左栏收成 rail、右栏变窄），< 720 仍是抽屉

[ui]
dir = "…"                      # 从这个目录出界面（同 --ui-dir）；不写用编进二进制的
runtime_modules = true         # false：扩展包的界面——受信包的模块、其余包的面——一律不进页面、不服务；交易类产品要关

[extensions]
off = ["flow"]                 # 链进来、但关掉的扩展：注册（别人占不了它的名字），但不装、不迁移、不启动；方法连同授予一起撤，声称它的 space 的调用答 SPACE_MISMATCH
default_space = "sessions"     # 盖过扩展用 SpaceDecl::default_space() 声明的缺省 space；必须是某个启用的扩展声明的

[dev]                          # 只给开发用的 profile；发布用的不写
devtools = false               # true：登记产品链进来的开发工具（AppBuilder::devtools，§17.1）；false 就完全没有它们

[recordings]                   # 之前各代录像的保留（引擎重启后会话的录像从头重写，之前的一代先挪到 <录像根>/<会话>.runs/<起始毫秒>/）
keep_runs = 5                  # 每个会话至多保留几代之前的；超了从最旧的删起；缺省 5
max_mb = 2048                  # 录像目录（含当前代）的字节上限，单位 MiB；超了从所有会话里最旧的之前一代删起，不删当前代；缺省 2048

[diagnostics]
log_dir = "/var/log/harnix"    # 扩展日志也写进这个目录，一天一个文件，留最近 7 天；不写就只在内存里（Harnix app §12.2）

[ext.metrics]                  # 用量账本（Harnix app §7.4）；人在设置里的选择压过这里
enabled = true                 # 缺省开
retention_days = 90
prices = { "deepseek/deepseek-chat" = { input = 2.0, output = 8.0, cache_read = 0.2, cache_write = 0.0, currency = "CNY" } }   # 每百万 token 的单价；不内置价格表，没写的模型没有费用

[ext.plugins]                  # plugins 扩展
ui_modules = true              # false：Agix 包的 [[x-harnix-ui]] 模块一律不进页面

[ext.packages]                 # packages 宿主组件；没有 enabled：链进来就开，要关写 [extensions] off = ["packages"]
dev = false                    # true：未签名的包也能从文件装、能启动（开发应用用）
store = "https://…/index.json" # 商店目录（https:// 或本机 file://）；不写用内置的。目录里列什么都要验签才装
carrier = "wasm"               # wasm（模式 2，缺省）| process（模式 3）
# proc_program、sandbox、secrets."<id>"、trusted_publishers 见扩展包文档的 profile 一节
[ext.packages.trusted_publishers]   # 受信发布者：发布者 id → 签它的 ed25519 公钥（hex）；它签全的包不经商店副署也能装（trust = trusted）
# acme = ["<64 位 hex>"]

[ext."acme.notes"]             # 一个扩展包：按键盖过它清单的 [config]

[[instances]]                  # 固定实例
id = "ci"
carrier = "spawn"              # in_process | spawn | attach
data_root = "ci"               # 可选
program = "/path/to/daemon"    # 可选，spawn 用；默认本二进制的 daemon 子命令
args = []
[instances.engine]             # 同 [engine]
scene = "ci"
[instances.attach]             # attach 用
socket = "/run/agix/shared.sock"   # 或 tcp = "127.0.0.1:7878" + token = "<凭据名>"

[[instance_templates]]         # profile 里的模板只能 spawn 或 attach（没有原生贡献可给进程内的）
id = "sandbox"
carrier = "spawn"
data_root = "sandbox/{team}/{name}"   # 默认 "{name}"
params = ["team"]
ui = true                      # 界面可以按它建
max = 4
inherit_providers = true       # 可选：它的实例也看得到「设置 → 模型」里配的 provider（并进实例的全局层，设置页一改就推过去）
reap_on_stop = true            # 可选：停下或重启时收掉它的会话留下的进程
[instance_templates.engine]
scene = "general"

[ext.watchlist]                # 你的扩展自己的节，Extension::Config 读
db = "watchlist.sqlite"
quote_api_key = { credential = "helm/quote-api" }
```

要关掉一个第一方 space，不链它或写 `[extensions] off`；0.4.2 的 `[shell] spaces`、`[modules.*]`、`[apps.*]`、`[ui] runtime_modules`（改了意思）的写法都不存在了（迁移说明有对照）。

---

## 19. 命令行与环境变量

| 开关 | 说明 |
|---|---|
| `--profile <file>` | 上面的 profile；下面的开关只在给了的时候覆盖它 |
| `--port`、`--host` | 监听 |
| `--scene`、`--scenes a,b`、`--model` | `main` 实例的默认值 |
| `--ui-dir <dir>` / `--headless` | 换界面目录 / 不出界面（纯 RPC 节点） |
| `--replay-dir <dir>` | 模型调用改成录像回放（测试用；只有运维能开，客户端要不到）。扩展进程的沙箱此时只读放行这个目录 |
| `--replay-strict` | 和 `--replay-dir` 一起：请求与录下的不一样就让那次调用失败（缺省只报告）；回放的会话按录像那天定日期 |
| `--tls-cert`、`--tls-key` | 绑非回环必须 |
| `--engine-dir` | `main` 的引擎目录，默认状态目录下的 `engine/` |
| `--data-dir` | 项目目录（`ExtensionContext::projects_dir()`），默认 `$HARNIX_DATA_DIR`，再默认 `~/Documents` |
| `--launch-link` | 同 `[transport] launch_link` |
| `--exit-with-stdin`（隐藏） | stdin 关了就退出：桌面壳带走它的子进程 |
| `ui export <dir>` | 把编进去的界面写出来，给 CDN / 反代 |
| `dev profile [--profile <file>]` | 离线打印这个二进制会照着跑的 profile：每一节、它从哪来（文件、命令行、产品的缺省、没写）、它的值；像密钥的值印成 `<redacted>`。不起进程、只读那个文件；写在 `dev` 前面的旗标照算（[应用开发](app-development.md)） |
| `daemon …`（隐藏） | spawn 的实例跑的就是它，开关取自模板的 `[engine]`：`--session-idle-timeout <秒>`、`--permission-prompt-timeout <秒>`（profile 里是带 `_secs` 的同名键）、`--lock-wait <秒>`，名字里不带单位，值都是秒。Harnix 起它时带 `--instance <id>`：它在 `<数据根>/.daemon-<id>.lock` 上持独占锁（内容是 pid），先等同一台实例的旧 daemon 放手（最多 `--lock-wait` 秒，默认 10）再建引擎；等不到就非零退出，实例记为 `down`，理由「the data root is held by pid N」。`reap_on_stop` 的模板再带 `--reap`：引擎把会话命令的进程组记在数据根里，起来时先停掉上一次被杀时留下的。模板写了 `program` 的不带这几个参数、不拿锁 |
| `ext-proc …`（隐藏，feature `proc`） | 模式 3 的扩展进程：产品二进制自己以这个子命令重新执行；不读 profile、不拿状态目录的锁。用不到它——Harnix 拉起它 |

| 环境变量 | 说明 |
|---|---|
| `HARNIX_DATA_DIR` | 项目目录 |
| `HARNIX_STATE_DIR` | 程序自己的目录，单独挪（§20） |
| `HARNIX_CREDENTIAL_<名字>` | 默认的 `Credentials` 读这里；名字是引用转大写、非字母数字转 `_` |
| `HARNIX_UI_MODULES`、`HARNIX_UI_FIRST_PARTY`、`HARNIX_UI_OUT` | 界面构建：应用的界面入口（逗号分隔绝对路径）、编进来的第一方 UI 包（不设是全部，空串是一个也不要）、输出目录（§22.5） |
| `HARNIX_UI_DIST` | `cargo build` 时嵌进二进制的界面目录 |
| `HARNIX_DEV_REPIN` | 设成 `1`：流程扩展启动时把没结束的运行换钉成流程包里现在的定义（开发包用，§23） |

---

## 20. 目录

| 路径 | 是什么 |
|---|---|
| `~/.<product_id>/`（不配 `[brand]` 就是 `~/.harnix/`；`HARNIX_STATE_DIR` 可挪） | 程序自己的配置与状态。每一处有一个所有者，0.4.4 只读写下面这些位置 |
| 　`token`、`devices.json`、`harnix.lock` | 进程令牌、配对过的设备（与 `token` 一样只有属主可读；重启后仍在）、进程锁（进程活着就持有的独占锁，内容 `{"pid", "url"}`，`url` 在监听后写上：一个状态目录只能有一个进程，第二个启动时报「`<目录>` is in use by pid N (url)」并以非零退出） |
| 　`engine/` | `main` 的引擎根（`--engine-dir` 可挪）：设置分层、transcript、记忆、技能、录像。不读别的客户端的 `~/.agix` |
| 　`kernel/spaces.json` | 会话 ↔ space 的绑定、space 按模板建的实例、Harnix 起的会话（中枢读写） |
| 　`kernel/instances.json`、`instances/<data_root>/` | 实例账本、按模板建的实例的数据根 |
| 　`run/` | spawn 的 daemon 的私有套接字目录（0700） |
| 　`uploads/<pid>/` | 本进程的上传 |
| 　`ext/<id>/data/` | 原生扩展 `<id>` 的 `data_dir()`（例如 `ext/harnix-app/data/state.json`：工作区、归档、偏好） |
| 　`ext/flow/data/bundles/`、`ext/flow/data/packs/` | Harnix 二进制的流程包：每次启动写出的内置包（xforge）、存下的流程（可写层） |
| 　`ext/flow/data/worktrees/<运行>/` | 流程 worktree 任务的 worktree（分支 `harnix/flow/<运行>`），在项目之外，与引擎自己的 worktree（仓库根的 `.wkts/`）分开（§23） |
| 　`ext/<id>/install.json`、`ext/<id>/<version>/` | 扩展包的安装记录与**同意记录**（扩展进程看不见它）、解开并验过签的包（`packages` 拥有，见 [扩展包](harnix-ext-package.md)） |
| 　`ext/<id>/run/{data,kv,engine,work,home,tmp}` | 扩展包的数据、kv、（模式 3）它自己 Agix 的根、它的会话的项目目录、`HOME`、`TMPDIR`（载体拥有） |
| `~/Documents/` | 只放项目：选项目从这里开始，新建项目建在这里（`projects_dir`，`--data-dir` 能改）。Documents 里不放隐藏目录 |
| `<项目>/.harnix/`（带品牌的应用：`.<product_id>/`） | 项目数据目录：项目自己的数据与配置**一律**放这里（引擎的项目层也在这），不另开（§5.4） |
| `<项目>/harnix/`（带品牌的应用：`<product_id>/`；`FlowBuilder::artifacts_dir` 可改、可不要） | 流程包的制品目录：包的数据、基线与归档（`<包>/`，进版本库与否由项目定）、包的运行自己的目录（`runs/<运行>/`，它在里面干活；被 ignore）；第一个包的运行时才建，别的流程的任务不碰它。每个任务的过程目录在 `<项目>/.harnix/runs/<运行>/`（§23） |

扩展的数据（`cx.data_dir()`）随产品 id 走；同一台机器上装 Helm 和 IPDrun 不会抢令牌和账本。

**一刀切**：0.4.3 不读、不迁移、不识别 0.4.2 及更早的状态（`state.json`、`spaces.json`、`instances.json`、`modules/`、`apps/`……）。升级要删什么见本地的迁移说明。

---

## 21. 线上协议

### 21.1 端点

| 路径 | 用途 |
|---|---|
| `/handshake` | 握手：协议版本、贡献点 API、拓扑 |
| `/ws` | `single_duplex`：一条双向连接 |
| `/rpc`、`/events/session`、`/events/host`、`/respond` | `split_streams` / `request_only` |
| `/pair`、`/challenge` | 设备配对 |
| `/auth/link`、`/auth/{code}` | 启动链接 |
| `/ext/plugins/ui/<包>/<模块>` | Agix 包的界面模块文件（要凭据；`[ext.plugins] ui_modules = false` 时不服务） |
| `/ext/<包 id>/ui/…` | 扩展包的界面文件（公开：iframe 不带凭据） |
| `/brand/icon.svg` | `[brand] icon` |
| `/ext/<扩展 id>/…` | 扩展的自有路由与静态文件，同一个扩展的路由共用一种 `Access` |
| `/ext/settings/mcp/callback` | MCP 服务器 OAuth 登录的回跳（§22.9）：交给引擎完成登录，留下一页说明结果；不带凭据的答 401，由打开它的页面接手 |

握手拿到的 `credential`：`Authorization: Bearer …` 或 `?credential=`；回环上也认进程令牌和启动链接的
cookie。一帧最大 16 MiB（`MAX_FRAME_BYTES`），一次上传最大 32 MiB。

`split_streams` 的 `/rpc`、`/respond` 一个请求一个答，答的是 JSON-RPC 帧，和 `/ws` 上同一请求的答一样：`id` 是请求的
`id`（读不出时为 `null`），错误带 `code`、`message` 和 `data`。先认凭据、后读帧：凭据缺了或不认识（进程重启过、闲置太久、
设备被撤销）答 HTTP 401，正文是错误帧（`HANDSHAKE_REFUSED`，-31001），只读到 64 KiB 为止，读得出 `id` 就带上，读不出为
`null`。凭据认得，才读完整个帧：超过上限的帧（-32600，消息里写上限，不解析、`id` 为 `null`）、不是 JSON 的（-32700）、
没有 `method` 或方法名超过 256 字节的（-32600）答 HTTP 200 和错误帧。一个凭据同时最多 16 个在途请求（和 `/ws`
一条连接一样），再来的答 HTTP 429 和 `BUSY`。

未认证的请求（`/handshake`、`/pair`、握手之前的 `/ws` 帧）包体不超过 64 KiB。`/upload` 先核对授权（`token`）再读包体，
边读边写盘，超出授权的上限就删掉写了一半的文件；全进程同时最多读 8 个上传包体，再来的答 503。`/pair` 查 `Origin`
（浏览器的跨源页面答 403，不带 `Origin` 的命令行客户端放行），按来源 IP 限速（每分钟 5 次，猜错之后的间隔逐次加倍），
猜错只让这个来源等，不消耗配对窗口。`/ws` 每 30 秒发一次 Ping，90 秒没有任何来自客户端的消息就关掉连接。

### 21.2 方法

**权威清单是 `crates/harnix/tests/method-table.snap.json`**（每一行的所有者、谁能调、要什么能力、范围，由 LIVE 套件 `method-table.spec.ts` 对着运行中的进程比）与运行时的 `harnix.reachable`
（当前主体能调的）、`harnix.diagnostics`（全部，含 schema）。下表是分组索引，参数与答写在各方法注册时的说明里，不在这里重抄。

**命名**：内核的 `harnix.<区域>.<动词>`（单数区域是对一个东西的操作，复数是集合：`harnix.session.send`、`harnix.sessions.list`）；引擎直通 `engine.*`；
扩展在自己的 id 下（`observability.context`、`flow.start`、`example.showcase.notes.add`）。第一方扩展也只在自己的 id 下，没有「预留命名空间」这种特权。

| 组 | 方法 | 谁能调 |
|---|---|---|
| 握手与自述（装配） | `harnix.hello`（见下）、`harnix.reachable`、`harnix.diagnostics`、`harnix.audit`、`harnix.extensions`（每个扩展：id、信任、载体、版本、启用、授予、行数、停用理由）、`harnix.ui`（方法与主题同值：每个扩展的界面条目、Agix 包的界面模块、扩展包的面）、`harnix.bulk.upload`、`harnix.diagnostics.bundle`（一份诊断包的 JSON，[Harnix app](harnix-app.md) §12.3；记进时间线） | 设备、扩展（`bulk.upload`、`diagnostics.bundle` 只设备） |
| 展示（中枢） | `harnix.session.expose {instance?, session_id, to, interact?}`、`.unexpose {instance?, session_id, to}`：把会话展示到另一个 space、收回（§17.6）；`harnix.sessions.list {space}` 把展示来的会话也列出，带 `exposed_from` | 扩展（只有建它的那个） |
| 会话驱动（中枢） | `harnix.sessions.list {space? \| instance?}`、`harnix.session.attach`、`.detach`、`.send`、`.queue.remove`、`.queue.edit {session_id, item_id, message}`（改排队中一条的话，位置与附件不变；已开始或已撤回的答 REFUSED）、`.create`、`.interrupt`、`.close`、`.delete`、`.fork`、`.respond {instance?, session_id, prompt_id, prompt_type?, decision? | answer?, tool_use_id?}`（回答一个提问，先答者生效、后来的静默成功；权限与计划审阅（`prompt_type` 缺省或 `permission`）给 `decision`，模型的提问（`question`）给 `answer: {type: answer, text} | {type: decline, reason?}`，MCP server 的询问（`mcp_elicitation`）给 `answer: {type: accept, content?} | {type: decline} | {type: cancel}`，形状不合答 -32602；第一个被收下的回答由中枢写进会话的流（事件 `ask_answered {prompt_id, prompt_type, decision? | answer?, extension?}`，表单的 `content` 不带），类型 `RespondParams`、`AskReply`、`AskAnswered` 在 `harnix_contract::wire`；提问与询问只推给设备建的会话；flow 按策略作答）、`.tasks`、`.rename`（引擎的标题，标题只在引擎）、`.move {instance?, session_id, space}`、`.entries.append`、`.feedback {instance?, session_id, space?, turn_id, call_id?, rating, category?, note?}`（对一轮回答的反馈，只设备调，§7.3）、`.answerer {session_id, tool_use_id}`（回答该工具权限卡的设备 `device:<id>`，没有设备回答时是 `null`；读一次即忘，最多留最近 1024 条）、`.outline {instance?, session_id, space?}`（会话的各轮，见下）、`harnix.inbox {space?}`（等人处理的提问，同名主题的值，§21.3）、`harnix.topics.subscribe`、`.unsubscribe`、`harnix.spaces.list` | 设备、扩展（再按 `topic:<名>` 与范围判） |
| 回退（中枢） | `harnix.session.rewind {instance?, session_id, space?, to: "start" \| {turn} \| {before_turn} \| {tool_use}, scope?, dry_run?, fork_first?, force?, allow_partial?}`：文件、对话或两者回到之前一点，先 `dry_run` 看计划（[Harnix app](harnix-app.md) §5.1）；答 `RewindResult`。设备只对它声称的 space 的会话，不跨 space（同 `setModel`）；做完向每个观看者推 `harnix.session_resync` | 设备、`engine.control` |
| 导入（中枢） | `harnix.session.import {path, space?, project_root?}`：把一份会话数据包装成调用方声称的 space 里的新会话（引擎的 `engine.session.import`），`path` 是扩展核对过的文件；界面经 `harnix-app.sessions.importUpload` / `.import` 走它 | `engine.export` |
| 会话看得到的（中枢） | `harnix.session.skills {instance?, session_id, space?}`：会话看得到的 skill（`engine.commands.list` 里展开成提示词的那些），每个带来源层 `tier`（`space`：Harnix 按 space 给会话列的扩展包目录，带 `package`；`project`：项目的 `.agents/skills`；`plugin`：Agix 插件包，带 `plugin`；`user`：引擎的全局层或场景层，`user_tier` 说是哪一层（`global` / `scene`）；`builtin`）、`dir`（读它的目录；`user` 的是那一层的 skills 目录）、`withheld`（项目未受信时被扣下一部分：内联命令不跑、`allowed-tools` 不给）；另有 `dirs`（Harnix 列的目录、状态、被遮住的同名 skill）、`listed`（会话不在引擎内存里时为 `false`、`skills` 为空）、`trust`。`harnix.session.hooks {instance?, session_id, space?}`：会话的轮次跑的 hook，`source` 是 `global` / `scene` / `project`（设置三层的 `hooks`）或 `host`（本进程在连接上登记的，带 `providers`），每条只有 `event`、`kind`（`command` / `prompt` / `http` / `agent` / `host` / `other`）、`matcher`（`if` 或工具模式，至多 80 字）、`label`、`on_error`、`in_force`、`withheld`（项目未受信）、`replaced_by`（同一事件被高层的列表整个替换）——**不带命令、地址、请求头、提示词**；`unread` 列出读不到的层。类型在 `harnix_contract::wire`（`SessionSkills`、`SessionHooks`） | 设备 |
| 权限模式（中枢） | `harnix.session.setPermissionMode {instance?, session_id, mode, space?}`（`SessionPermissionModeParams`）：会话从此刻起的权限模式（`default`、`acceptEdits`、`plan`、`dontAsk`、`bypassPermissions`；程序专用的 `bubble` 引擎答 `INVALID_PARAMS`），正在跑的一轮后面的工具调用也照新模式判；按会话所在项目与场景的设置夹紧，同建会话时的 `options.settings.permissions.mode`。答 `PermissionModeSet {instance, session_id, mode, requested, clamped}`：`mode` 是会话此刻所在的模式，`clamped` 说设置把它夹窄了。切进 `plan` 等于从当前模式进入，模型的 `ExitPlanMode` 获准时回到那个模式。只作用于调用方声称的 space 的会话，会话属别的 space 答 `SPACE_MISMATCH`（同 `setModel`，展示出去的会话也只能从它自己的 space 改）。每个观看者都从引擎的事件听到变化（`permission_mode_changed {mode, source}`，`source` 为 `host` 或 `model`：模型自己 `EnterPlanMode` / `ExitPlanMode` 也推）；`harnix.instances.sessions` 的行与 attach 的 `session` 带中枢听到的 `permission_mode`（attach 时没听到过就向引擎读一次）。扩展改它用 `engine.session.setPermissionMode` | 设备 |
| 扩展日志（装配） | `harnix.extensions.log {extension?, session_id?, turn_id?, level?, after?, limit?}`（§17.9） | `process.observe` |
| `[shell] model_switch` 开着时（profile 写的，或产品的 `.model_switch`，§17.1） | `harnix.session.setModel {instance?, session_id, model?, provider?, effort?, thinking?, space?}`（`SessionModelParams`）：至少给一样，没给的不动；`effort`（`low` … `max`）、`thinking`（`auto` / `off` / `on`）是这个会话自己的推理强度与思考开关，给 `null` 回到设置的值。改推理强度或思考开关要重建会话：一轮在跑、或有后台任务时答 `SESSION_BUSY`（`data.reason` 是 `turn_running` 或 `background_tasks`）。只作用于调用方声称的 space 的会话，会话属别的 space 答 `SPACE_MISMATCH`；扩展改模型用 `engine.session.setModel`（要 `engine.control`） | 设备 |
| 实例（登记表） | `harnix.instances.list / templates / create / ensure / stop / restart / wait`。`create` / `ensure` 可带 `wait: "ready"`、`timeout_ms`（缺省 60000）：等这台变成 `ready` 再答，变成 `down` 立即以 `-31004` 报错（带理由），超时同样；`wait {instance, timeout_ms?}` 是对已有实例的同一种等。并发 `ensure` 同名同模板都拿到同一台。`templates` 只列调用方能建的 | 设备、扩展（`create` 只认 `ui` 模板；跨拥有者要 `instances.admin`） |
| 　 | `harnix.instances.inheritProviders`：把 `main` 的 provider 并进所有 `inherit_providers` 模板的实例并让变了的重读，答 `{reloaded: [id…]}` | `engine.config.write` |
| 引擎直通 | `engine.session.list / get / history / entries / resume`、`engine.scene.list / describe / activate`、`engine.commands.list`、`engine.mcp.status`、`engine.plugin.list`、`engine.daemon.status / ping / doctor` | 设备、扩展 |
| 　 | `engine.session.tasks / taskOutput / inspectContext / goal` | `engine.inspect` |
| 　 | `engine.session.stopTask / messageTask / startAgent / dropMessages / editMessage / compact / clear / setModel / setPermissionMode / rename / setGoal / updateGoal` | `engine.control` |
| 　 | `engine.session.rerunCall {session_id, index, generation?, edits?, provider?, model?}`（录像里的一次调用改了重发，答 `{…, response, diff}`；Agix 的 `session.rerunCall`） | `recordings.rerun`（设备永远不能） |
| 　 | `engine.plugin.functions`（引擎里各插件的 `[[function]]`） · `engine.plugin.call / cancel`（调一个，§6.3） | 设备、扩展 · `engine.functions`（设备永远不能） |
| 　 | `engine.mcp.tools {instance?, server?, scene?, project_root? \| session_id?}`（能调的 MCP 工具，按 server 列） · `engine.mcp.callTool {instance?, server, tool, arguments?, scene?, project_root? \| session_id?, timeout_ms?, run_id?}`（答 `{ok, is_error, content, text, structured?}` 或 `{ok: false, reached_server, error: {code, message}}`；`reached_server` 为真时不要盲目重调） · `engine.mcp.cancel {instance?, run_id}`；Agix 的同名方法，`run_id` 与 `engine.plugin.call` 的同一张表 | `engine.mcp.call`（设备永远不能） |
| 　 | `engine.exec.run {instance?, argv, cwd, profile?, writable?, network?, env?, deny_read?, stdin?, timeout_ms?, max_output_bytes?, allow_unconfined?, run_id?}`（宿主的命令在引擎的沙箱里跑，答 `{code, signal, stdout, stderr, truncated, timed_out, cancelled, ms, enforcement, unmet}`；Agix 的 `exec.run`，引擎的自述没有 `host_exec` 时答 -32601） · `engine.exec.cancel {instance?, run_id}` | `engine.exec`（设备永远不能） |
| 　 | `engine.project.status / trust`（项目信任；信任记在引擎的全局设置里，所以扩展的引擎上同它的设置一样拒绝） | `engine.control` |
| 　 | `engine.schedule.list` · `engine.schedule.delete`（引擎自己的定时：模型建的，按会话、按 UTC；经这里只能读、删，建不了） | `engine.inspect` · `engine.control` |
| 　 | `engine.session.export` · `engine.config.get / getProvider / explain`（`explain`：一个设置键的值从哪一层来、为什么） · `engine.config.set / setProvider / update / reload` · `engine.plugin.install / uninstall / enable / disable / reload` · `engine.mcp.addServer / updateServer / auth.start / auth.complete / auth.cancel / auth.logout` | `engine.export` · `engine.config.read` · `engine.config.write`（设备永远不能） · `engine.plugins` · `engine.mcp`（设备永远不能；扩展的引擎上同它的设置一样拒绝） |
| 　 | `engine.import.*` | 只有内核 |
| 　 | `engine.session.run_turn / subscribe / unsubscribe`、`engine.daemon.subscribeEvents / shutdown` | **中枢独占**：谁都不能、不能授予 |
| `harnix-app` | `harnix-app.workspaces.*`、`.prefs.set`、`.projects.create`、`.recentProjects`、`.listDirectory`、`.files {session_id | project_root, query?, limit?}`（只走会话的项目或这里的项目，见 [Harnix app](harnix-app.md) §6）、`.search`、`.sessions.archive`、`.sessions.importUpload {name}`（一次性上传凭据，答 `{token, url, max_bytes}`；页面把 zip 送到 `url`，走大负载旁路）、`.sessions.import {token, space?, project_root?}`（把上传的数据包装成新会话，答引擎的 `{root_session_id, id_map, sessions, warnings}` 加 `instance`、`space`；包里的项目这台机器上没有就装成无项目会话并在 `warnings` 里说）、`.sessions.export {instance?, session_id, space?, format: markdown \| archive \| bundle, recording?}`（答 `{format, file, content}`：markdown 是可读的对话；archive 是引擎打的 zip（`encoding: "base64"`，另带 `bytes`、`sessions`、`attachments`、`recording`、`warnings`）；bundle 是 Harnix 拼的 JSON；超过一帧时拒绝）、`harnix-app.describe`（项目目录等）、`.projects.status {project_root, instance?, scene?}`、`.projects.trust {project_root, trusted, instance?}`、`.sessions.projectStatus {instance?, session_id, space?}`（项目信任，答的形状见 [Harnix app](harnix-app.md) §3）；主题 `harnix-app.trust` | 设备 |
| `observability` | `observability.trace {run?, after_index?, from_turn?, to_turn?, last_turns?}`（答里的 `total`、`last_index`、`max_turn` 是整轮 run 的；界面在流式时只带 `after_index` 取增量；`run` 缺省是当前代，给 `.runs` 里的名字读之前的一代）、`.runs {instance?, session_id, space?}`（保留的各代录像，新的在前：`{runs: [{name, started_ms, calls, bytes}]}`）、`.trace.call {index}`（只读当前代；之前的代只留摘要行，不留整段请求）、`.turns {run?}`、`.usage {instance?, session_ids}`（一次至多 200 个会话）、`.usage.daily {instance?, session_ids, days?, tz_offset_min?}`（同上，按天按模型，缺省 30 天、至多 366 天，答 `{instance, days, since_ms, sessions: {<id>: {recording, days: [{day, model, calls, auxiliary, input_tokens, cache_read_tokens, cache_write_tokens, output_tokens, model_ms, errors}], run, stale?}}}`）、`.calls {instance?, session_id}`、`.context {instance?, session_id, space?}`（会话下一次调用要带的上下文，引擎的 `inspectContext` 另带 `measured`）、`.tasks.output {instance?, session_id, space?, task_id, tail_bytes?, from_byte?}`（后台任务的输出，引擎的 `taskOutput`）——这两个凭 `engine.inspect`、按会话判；`.tasks.stop {instance?, session_id, space?, task_id}`（引擎的 `stopTask`，答 `{stopped}`）、`.messages.edit {instance?, session_id, space?, at, text, total}`、`.messages.drop {instance?, session_id, space?, at: [..], total}`（引擎的 `editMessage`、`dropMessages`，`total` 必给，对不上引擎拒绝；之后中枢向观看者推 `harnix.session_resync`）——这三个凭 `engine.control`（可选）、按会话判，见 [Harnix app](harnix-app.md) §5.1、§6.1；`.process`（版本、运行时长、峰值内存、`threads`、已连接用户，凭 `process.observe`）、`.extensions.log {extension?, level?, after?, limit?}`（同 `harnix.extensions.log`，只转这四个键，凭 `process.observe`，§17.9） | 设备 |
| `settings`、`plugins`、`devices` | `settings.*`（`setProvider` 的返回多一个 `reloaded_instances`；MCP 服务器的 `settings.mcp.*` 见 §22.9）、`plugins.*`、`devices.*` | 设备（`settings.mcp.context` 按会话） |
| `metrics` | `metrics.usage {days?, tz_offset_min?, by?, by_sets?, filter?}`（`by_sets` 一次扫描出多张表，答在 `sets`；按天、模型、provider、场景、space、项目、发起方或会话分组，带 `usage_breakdown` 的拆分；`filter.session_ids` 至多 5000）、`.tools`（各工具的次数、失败、p50/p95）、`.status`、`.configure {enabled?, retention_days?, prices?}`（`prices` 按模型的单价，答案里的 `cost` 由它折算）、`.clear`（[Harnix app](harnix-app.md) §7.4、§10.3） | 设备 |
| `devtools`（只在 `[dev] devtools = true` 时有） | `devtools.frames`、`.unwatch`、`.watched`、`.functions`、`.call`、`.session`、`.rerun`、`.turns`，主题 `devtools.turns`（[应用开发](app-development.md)） | 设备 |
| `packages` | `packages.*`：列、启停、装、升、卸、清数据、同意、商店。参数与答见 [扩展包](harnix-ext-package.md) | 设备 |
| `flow` | `flow.*`（§23）；`flow.start`、`flow.get` 另对扩展 `schedule` 开（定时起任务、看上一次的运行还在不在） | 设备 |
| `schedule` | `schedule.list {space?, project?}`、`.get`、`.create`、`.update {id, revision, …}`（版本不对答 `CONFLICT`）、`.delete`、`.enable`、`.disable`、`.runNow`、`.history`、`.model.delete {instance, id}`；主题 `schedule.list`（[Harnix app](harnix-app.md) §9） | 设备、持 `schedule.manage` 的扩展 |
| 你的扩展 | `<id>.*` | 你声明的 |
| 扩展包 | `<扩展包 id>.*` | 清单 `[[method]]` 的 `subject` |

明确拒绝并说明原因的（不是「没有这个方法」）：引擎里交凭据、开端点的方法；中枢独占的方法；`engine.mcp.addServer`、`engine.mcp.auth.*` 等没授予的能力行。

**`harnix.hello`**（装配的行）：

```text
{ protocol_version, contrib_api_version, engine_protocol, limits,
  defaults: { instance: "main", space: <缺省 space> | null },
  engine: { model, active_scenes, scene, data_root, has_credentials, providers, features, status },   // main 实例；features：这个构建编进来的可选引擎 feature（"otel"）
  instances: [{ id, carrier, trust, status, version, protocol_version }],
  permission_prompt_timeout_secs, scenes, commands,
  shell: { brand: { name, icon, product_id, project_dir }, new_session, narrow_details, model_switch, user },
  extensions: [{ id, trust, carrier?, version, enabled }] }   // 外壳据此同步激活编译进来的 UI 包；harnix.ui 管之后的变化
```

### 21.3 主题

| 主题 | 参数 | 值 |
|---|---|---|
| `harnix.instances` | — | 实例树 |
| `harnix.instances.sessions` | `instance` | 一台实例的会话：每行带 `running`（有一轮在跑）、`queued`、`tasks`（还在跑的后台任务数——后台任务可以比起它的那一轮活得久）、`waiting`（在等人：`approval` 是权限询问，`answer` 是模型的提问或 MCP server 的询问，`plan` 是离开计划模式要人审阅计划，没有为 null）、`started_by`（`harnix` 是扩展或内核起的，`user` 是设备上的人起的）、`turn_started_ms`、`goal`（hub 最近听到的目标；没有目标为 null，hub 还没听到过就没有这个键） |
| `harnix.session.tasks` | `instance`、`session_id` | 一个会话的后台任务，和 `teams`：它的每个团队 hub 最近听到的 `team_progress`（`team, team_id, stage, stage_index, stage_count, status, members, failed`） |
| `harnix.sessions.status` | — | 各会话的运行状态 |
| `harnix.inbox` | — | 等人处理的：各会话正在等的每一个提问（权限、计划审阅、模型的提问、MCP server 的询问），`{items: [{instance, session_id, space, waiting, prompt, name, project_root, started_by, trust?}]}`；`prompt` 是引擎的原样（同 `attach` 的 `pending_prompts`）。也是同名方法（`{space?}`）。声称一个 space 时只有它的（跨 space 的 space 例外）；关掉的 space 的会话不列。类型 `harnix_contract::wire::{Inbox, InboxRow}` |
| `harnix.feedback` | — | 最近记下的一条反馈：`{instance, session_id, space, entry_id, feedback}`，每记一条推一次；只有持 `feedback.read` 的扩展能订（§7.3） |
| `harnix.spaces` | — | 同 `harnix.spaces.list` 的答；总在 |
| `harnix.ui` | — | 每个扩展的界面条目、Agix 包的界面模块、扩展包的面（也是同名方法） |
| `observability.process` | — | 同 `observability.process` 方法的答；有人订阅时每 5 秒重算一次推出 |
| `packages.list`、`packages.progress` | — | 扩展包的快照、工具调用的进度；见 [扩展包](harnix-ext-package.md) |
| `flow.*` | — | §23 |
| `schedule.list` | — | 全部定时与上次读到的模型建的定时，同 `schedule.list {}` 的答；设备与持 `schedule.manage` 的扩展能订 |
| `<id>.<主题>` | 你声明的 | 你推的整值快照 |

扩展包撤下时，它的主题的每个订阅者按订阅的参数组各收到一次 `harnix.topic_ended { topic, params, reason }`，之后不再推；
再订答 `-32601`，等它重新登记。

通知不改名：`harnix.event`、`harnix.host_event`、`harnix.topic`、`harnix.topic_ended`、`harnix.turn_settled`、`harnix.session_resync`。
会话事件不是主题：`harnix.session.attach` 之后经 `harnix.event` 帧来，带 `seq`，断线按 `seq` 追赶。
条目以 `harnix.event { event: { kind: "extension_entry", entry } }` 推给正在看的人。

**`harnix.session.outline`**：一个会话的各轮，一轮一行，旧的在前，轮次导航与轨迹都按它分轮。从引擎的历史读出来，谁能读这个会话的
`engine.session.history` 谁就能调它（设备、扩展，声称的 space 照样核对）。

```text
{ instance, session_id, total,          // total：读的时候历史里有几条消息，seq 的坐标
  turns: [{ turn_id,                    // 这一轮的 id，和实时帧的 turn_id 相同；写下轮 id 之前的老日志为 null
            seq,                        // 开这一轮的那条人的话在历史里的位置：engine.session.history 的 offset
            at,                         // 那条话的时间（ISO 8601，引擎写的）；日志没写为 null
            prompt,                     // 人的话，合成一行，截到约一行（PROMPT_CHARS = 100 个字符，截了以 … 结尾）
            reply,                      // 这一轮最后一段文字回复，合成一行，截到约三行（REPLY_CHARS = 300）；还没说话为空
            marks? }] }                 // [{kind, label}]：这一轮上还发生了什么（流程的站开始：kind "station"）；中枢不写，没有就不出现
```

开一轮的是人打的话或跑的命令（`origin` 为 `user`、`command`）；运行中送进来的话（`steer`）、注入的上下文、工具结果不开新的一轮，
同一轮 id 的第二条人的话也不开；没有 `origin` 的老日志按文字认。中枢为最近问过的 64 个会话留着上次的结果，下次从留下的最后一轮读起
（那一轮可能长了）；那一轮开头的消息不在原处（压缩、改过消息）就从头再读。所以客户端可以每收到这个会话的 `harnix.turn_settled` 就再读一次。
正在跑的那一轮通常还不在历史里：界面把它从自己画着的对话里补上（`@harnix/core` 的 `mergeTurns`）。

一轮结束时中枢发 `harnix.turn_settled { instance, session_id, turn_id, result | error, outcome? }`。`outcome` 是这一轮
`turn_complete` 的要点：`stop_reason`、`usage`，有才有的 `usage_breakdown`（引擎拆的三份：这一轮自己的调用 `own`、旁路调用 `side`、子 Agent 的 `delegates`）、`structured_output`、`message`（例如 hook 截停的理由）；中枢没看到
`turn_complete` 时没有这个字段。回答的全文不在里面，读 `engine.session.history`。

---

## 22. 前端

### 22.1 包

| 包 | 用不用 |
|---|---|
| `@harnix/react` | 用：`Registry`、`useHost()`、`ChatPanel` 与对话部件、i18n（`t`、`useT`、`setLocale`）、`Glyph`、`markdown`、样式 `@harnix/react/styles.css`（只用令牌） |
| `@harnix/core` | 少用：`/client`（连接）、`/state`（会话状态机）、`/protocol`（从 Rust 生成的协议类型：`harnix.hello`、帧与行、`observability.*` 与 `packages.list` 的答，见 [testing.md](testing.md) §10；引擎的形状手写在 `engine.ts`）；**唯一认识 Agix 事件形状的解析层** |
| `@harnix/shell` | 不 import；它是外壳核心 |
| `@harnix/{harnix-app,settings,plugins,devices,packages,observability,flow,schedule}` | 第一方 UI 包，各是一个第一方扩展的界面；不 import，构建编进外壳 |
| `@harnix/ext-sdk`、`@harnix/ext-kit` | iframe 一侧：桥与令牌、基础部件；扩展包的界面用（[扩展包](harnix-ext-package.md)） |
| `@harnix/testkit` | 测试用（§24） |

React 19（现在 `19.3.1`）。界面包写成 `peerDependencies: { react: "^19" }`，依赖 `@harnix/react: workspace:*`。

自己建 `HarnixClient` 时：`refreshToken`（浏览器里传 `tokenFromPage()`，外壳就是这么传的）让已打开的页面在服务同端口重启、换了令牌后自己接上；
连续 10 次重连失败又取不到新令牌时状态是 `closed`、说明是 `TOKEN_STALE`。会话控制器 `send(text, attachments, { onBusy: "steer" })` 与
`ChatPanel` 的 `onBusy` 让一轮在跑时的消息在下一步送进这一轮（缺省仍排队）。

### 22.2 入口

```ts
export const extension = "watchlist";     // 可选：它是哪个后端扩展的界面
export function register(r: Registry, host: HostApi): Dispose | void
```

`r.register(point, contribution, owner)`：`owner` 写扩展 id。形状不对（缺必需的函数）或 `id` 重复：
这一条被拒，记进诊断页，别的照常。贡献渲染出错只影响这一条。

- **激活是同步的**：`hello.extensions` 带着启用的扩展，外壳在握手之后、首屏之前就对每个 `extension` 启用了的包调 `register`。之后 `harnix.ui` 推来变化：
  新启用的包补调 `register`，被停用的扩展的注册按 owner 整批撤下、外壳重画（`register` 可以返回一个 `Dispose`，批次撤下时调）；重连时 `hello` 再来一次，照同样的规则比对。
  不写 `extension` 的入口（应用自己的）总是调。
- **扩展定义的贡献点**：`r.definePoint(name, spec)`，名字必须是 `<自己的扩展 id>.<名>`；别的包 `r.register(name, c, owner)`；注册进还没定义的点先挂着，
  全部注册完还没人定义就丢掉并记进诊断。定义者用 `r.list(name)` / `useContributions(name)` 读；后端在 `UiDecl.points` 里声明同一个点，进生成的目录。
  `spec.accepts` 是定义者给扩展包留的口子：写 `{ surface: true }`，包的清单就能用 `[[surface]] point = "<这个点的全名>"` 往里放一个面，外壳代包
  注册一条 `{ id, title(), order?, wide?, render(context) }`（`render` 画包的 iframe，`context` 里过得了 JSON 的部分给框架当 `params`）；
  所以这样的点读它的贡献时只许用这四样。没写 `accepts` 的点，包的声明被拒、进诊断——包不能往一个没邀请它的点里放东西，
  不论定义者先后。模块里的 `registry` 没有 `definePoint`（包不定义点，服务端也拒）。
- **接不上就自己来**：`r.register(point, c, owner, { orElse: () => … })`——点在全部注册结束时还没定义就调 `orElse`。

### 22.3 十三个贡献点

内核贡献点 **13 个**，形状与每个点的字段见 [贡献点](contribution_points.md)（点的清单由代码生成）：

| 点 | 什么 |
|---|---|
| `space` | 一个 space：三栏各自的定制（`sidebar`、`center`、`conversation`、`details`）与可选的 `store`（值变了不用记得 `redraw()`） |
| `home.card` | 新对话的输入框下面的卡片 |
| `tool.row` | 一次工具调用在对话里的一行 |
| `details.panel` | 右栏的详情，由 `host.reveal(item)` 打开 |
| `flow.block` | 对话流里的块，先于内建的匹配；条目 `{ kind: "custom", type: "entry", data: { id, ns, event, payload, at } }` 用它认领 |
| `sidebar.group` | 左栏的分组 |
| `command` | `/` 与 `@` 的候选；`/` 候选带 `submit(args, ctx)` 时，输入框里发出的 `/<名> <参数>` 交给它（名字最长的那条接），不发给会话；答 `false` 时字留在输入框里。名字里可以带空格（`flow <流程>`）：打了空格之后菜单仍列接得上的候选 |
| `settings.section` | 设置里的一节；`covers: ["models"]`：外壳要人去配模型时打开它；`within: "diagnostics"`：不是导航里单独的一节，而是外壳内建的「诊断」里、外壳自己的内容之后的一块，标题是它的 `label()` |
| `session.action` | 对一个会话、它里面一次工具调用、或人的一条话的动作：外壳在标题栏、会话菜单、工具行上问它；`at: ["arg"]` 的是工具行上的参数——第一个认领这次调用的把参数变成链接（文件工具的路径打开预览）。工具的 `target` 带调用的 `input`。`at: ["message"]` 的进人的一条话下面的消息菜单，`target` 是 `{kind: "message", session, space, turnId, text}`（外壳自己的「回到这里」在这里，[Harnix app](harnix-app.md) §5.1）。可选的 `disabled(target)` 答一句话时，这一项画成灰的、悬停说这句话 |
| `sidebar.tab` | 右栏的一种页签类型：按 `patterns` 认领 `harnix-resource://` 地址，或按 `kind` 打开的页；§22.7 |
| `shortcut` | 一条有快捷键的命令：按平台的缺省键、生效的地方、动作；设置的「快捷键」列出它、可改键；§22.8 |
| `conversation.view` | 中区里对话之外的另一种视图（轨迹……）：有会话打开、有注册方时顶上出现「对话 \| …」的切换；§22.10 |
| `conversation.follower` | 跟着打开的会话跑的一段代码：`follow(handle) => () => void`，`handle = {instance, sessionId, insert(type, data), subscribe(fn), isLoading()}`；外壳在会话打开时调每一个、关闭或换掉时调它们返回的收尾；`insert` 往流里放一个 `custom` 块（由 `flow.block` 画），会话还在读历史时答 `false`。只给编进外壳的 UI 包与运行期模块，iframe 面不开放。观测包用它把请求信封读进流里 |

`settings.section` 可以不给 `render`，只声明字段，外壳按声明画表单（类型对应控件、「恢复缺省」、有风险的值先确认、
值在读取之后被别处改过时提示「保留我的修改并复核」）：

```ts
r.register("settings.section", {
  id: "prefs", label: () => t("myext.prefs"),
  fields: [                                  // FieldDecl[]，见 @harnix/react 的 fields.tsx
    { key: "wrap", type: "toggle", label: "myext.wrap", default: false },
    { key: "size", type: "number", label: "myext.size", min: 10, max: 24, default: 14 },
  ],
  store,                                     // 可选：FieldStore {load(), save(changes, revision?)}；缺省存在这个浏览器（harnix.pref.<owner>.<key>）
}, owner);
```

`type` 是 `toggle`、`select`（`options`，`optionLabels` 给选项的文案键）、`number`（`min`、`max`）、
`text`（`suggestions`：可选的候选，不在其中的也收）、`secret`（只写不读）、`list`、
`list` 带 `check: "tool"`（每项是一条权限规则：`Name` 或 `Name(内容)`）、`json`（只显示，不写；`writable` 为空）；
`additive: true` 的字段各层并联生效（`permissions.allow`、`allow_exact`、`ask`、`deny`）：表单改的是所选那层自己的行；
`risk: {values?, message}` 让这些值先确认。引擎设置的字段由后端 `settings` 扩展的字段表声明，`settings.describe` 发给界面
（模型名的 `suggestions`、路由的 `routes` 按这一对 (项目, 场景) 已配置的 provider 填；`FieldForm` 的 `listModels` 另把 provider 的端点上有的模型并进候选，
设置页给的是 `settings.listModels {provider?}`，即引擎的 `engine.config.listModels`，问不到就只有已配置的、照样能手填），
`settings.write {tier, changes, revision?, dry_run?}` 整份校验，经引擎的 `engine.config.set` 写进那一层（引擎拿那一层的目录锁、按它的加载器逐键检查，
全有或全无；拒掉的键在 `data.errors` 里逐个标出），按那一层的版本号拒绝过期的写入（`CONFLICT`），路由到没配置的 provider 也拒绝；
那一层被别的进程握着（引擎的 `-32026`）、项目目录不在（`-32010`）时设置页直说。
provider 的 `api_key` 到界面只有 `***` 加末 4 位；有没有能用的密钥照引擎的 `credential_present` 显示为「已检测到」或「缺失」。
provider 的 `models` 每项是模型 id，或 `{id, max_output?, context_window?, …}`（引擎按它定这个模型每次调用的 `max_tokens` 上限与上下文窗口）。

扩展定义的点（第一方）：`harnix-app.project.items`、`harnix-app.project.panels`、
`harnix-app.session.badge`（[Harnix app](harnix-app.md) §3.2）、`harnix-app.inbox`（同上 §3.3）、`harnix-app.home.panels`（同上 §10），`flow.task.badge`、`flow.start.action`（同上 §3.2、§9.1；`@harnix/flow` 定义，
定时的界面往里放下一次时间与「定时运行这个流程…」），`observability.usage.section`（同上 §10.3），不算进「13 个」。
`space` 的分组（0.4.2 的 25 个平铺成员按画在哪分四组）：

```ts
interface SpaceContribution {
  id: string; icon: string; title(): string; order?: number; place?: "top" | "bottom"; group?: string; within?: string;
  landing?: boolean;                       // 新开的页面（新标签页、重开应用，不是刷新）落在这里；有几个时取 order 最小、进得去的那个
  sessions?: string;                       // 列哪个后端 space 的会话
  accept?(selection: unknown): void;       // host.navigate.open 交来的选择
  sidebar?: { render?(): ReactNode; search?(q, submit?): void; listSession?(s): boolean; badge?(): Badge; disabled?(): string | null };
  center?: { mode?: "chat" | "minimized" | "hidden"; overview?(): ReactNode; secondary?(): Secondary | null; emptyConversation?(s): ReactNode };
  conversation?: { readOnly?(s); pinned?(s); composerNotice?(s); ids?(); composer?: { steer?: boolean };
                   hideCommands?: string[]; mention?: { first?: "contributed" | "files" }; headerActions?(s);
                   newSession?: boolean; newSessionDefaults?(); placeholder?(); subtitle?(); suggestions?(); notice?() };
  details?: { tabs?: DetailTab[] | (() => DetailTab[]); tab?(): string | undefined; initial?: "open" | "closed"; width?: number; reenter?(): void };
  store?: { subscribe(fn: () => void): () => void; getSnapshot(): unknown };
}
```

每个可选函数外壳每次画时读，抛错只丢那一样、诊断页记一条。

### 22.4 `HostApi`（`useHost()`）

0.4.2 的 `NestHost`/`useNest()` 改名 `HostApi`/`useHost()`，保留它的全部成员，加了几样：

| 成员 | 说明 |
|---|---|
| `call<T>(method, params?)` | 只放行 `harnix.reachable` 里的 |
| `subscribe(topic, params \| undefined, fn)` | 返回取消函数。按 `(topic, 键排序后的 params)` 计数：同一页共用一份订阅，最后一个退订才发 `harnix.topics.unsubscribe`，后来者先拿到已有的值，重连后自动重订 |
| `session.current() / context() / list() / open(ref) / create(spec?)` | 都是前台 space 的；`create` 自动绑定前台 space |
| `session.open(ref, { switchSpace: true })` | 去会话所属的 space（按中枢账本）打开，先把它带到前台；返回的 promise 在打开后落定，没有这个会话就 reject |
| `session.open(ref, { view })` | 打开时就用这个视图画它（`conversation.view` 的 id，或 `CONVERSATION_VIEW`）；可以和 `switchSpace`、`reveal` 一起给 |
| `conversation.current() / show(view) / onChange(fn)` | 中区现在用哪个视图画打开的会话（§22.10）：`CONVERSATION_VIEW` 是对话；`show` 换视图并记在这个会话名下；没有注册的 id 退回对话 |
| `session.open(ref, { switchSpace?, reveal: key })` / `session.reveal(key)` | 打开后等转录追上（有上限），在对话里找 `[data-reveal="<key>"]`，没有就找 id 是 `key` 的块，滚到中间、`data-revealed` 闪 2.4 秒；返回 `Promise<boolean>` |
| `session.onChange(fn)` | 前台 space 的当前会话变了，同一个值不重复；`useCurrentSession()` 是它的 hook |
| `session.isOpen(ref)` / `session.menu(ref, anchor)` | 这个页面有没有开着这个会话 / 外壳的会话菜单（自己的项加每个 `session.action` at `menu`） |
| `spaces.switch(id) / current()` | 把 space 带到前台，新 space 画出来之后落定；没有这个 space 时 reject；它的 `disabled()` 此刻给了字符串时不切、照常落定 |
| `details.open(tab?) / close() / isOpen() / tab() / onTab(fn)` | 右栏开合与选中页签（`tab` 是前台 space 的页签 id、一个 `scope: "space"` 页签类型的 `kind`，或 `"details"`）。语义同 0.4.4：它说的是页签栏里 space 那一侧 |
| `sidebar.openResource(address, { params?, kind?, revealIfOpened?, replaceTab? }) / openTab(kind, { params?, … }) / close(tabId) / active() / isExpanded() / toggleExpanded(open?)` | 右栏作为会话的停靠面（§22.7）：进右栏的每条路都走它。`openResource`/`openTab` 答页签 id，同一内容已开着就聚焦它，打开时展开右栏；没人认领的地址、没有的 `kind`、没有打开的会话都抛错 |
| `redraw()` | 让外壳重读前台 space 的函数（`tabs()`、`badge()`…），不动注册表版本 |
| `settings.open(section?)` | 打开设置面板的一节；给的是放进诊断的区块（`within: "diagnostics"`，如 `packages.runtime`）时打开诊断；没有这一节时打开第一节 |
| `instances.list() / sessions(instance) / tasks(instance, sessionId) / create(template, name, params?) / stop(instance)` | 答的是协议里对应方法的结果，类型取自 `@harnix/core` 的 `Methods` |
| `composer.insert(text, { session? })` | 不给 `session`：插进页上的输入框。给了：那个会话的输入框在页上就插进去，不在就替它存着，它挂上时放进去 |
| `modal.isOpen() / onChange(fn)` | 外壳自己的模态层开着没有；模态层是一个栈。开着时 Esc 只关最上面一个；对话框下面的页面是 inert 的 |
| `shell.badge(n)` / `shell.context(c \| null)` / `shell.notice(text, tone?)` | 页面标题前缀 `(n) ` / 左栏品牌下面一行应用的上下文 / 外壳横幅里的一行 |
| `events.onTurnSettled(fn)` / `events.onSessionEvent(ref, fn)` / `events.onHostEvent(fn)` | 一轮结束 / 这个页面 attach 着的会话的事件（`raw` 是 Agix 的形状、不稳定；`parsed` 是 `@harnix/core` 解析过的视图；`trust: "extension"` 的会话内容按不受信渲染）/ 宿主事件 |
| `navigate.open({ space, session?, selection? })` | 跨 space 导航：把 space 带到前台，把 `selection` 交给它的 `accept` |
| `dialogs.confirm / prompt / open / menu` | 外壳自己的层（焦点、Esc、inert）；扩展不自己造 |
| `extensions.list() / onChange(fn)` | 诊断与「关于」用；不拿它决定接不接到别人的点上（那由点有没有定义决定） |
| `defaults` | `hello.defaults`：`{ instance, space }`，外壳与扩展不写死 `"main"`、`"sessions"` |
| `ext(id).fetch(path, init?) / socket(path)` | 扩展自己的链接（`/ext/<id>/…`） |
| `reveal(item)` | 右栏打开详情 |
| `t(key, …)` | 文案 |

拿不到 Harnix 自己的连接。

### 22.4.1 外观：令牌覆盖与语言包

| 调用 | 说明 |
|---|---|
| `r.tokens({ "--accent": "#2f6fb3", … }, owner)` | 只许覆盖主题已有的令牌名（`:root` 上声明过的）；新名字、`url(` 之类的值被拒并记进诊断。后注册的赢 |
| `r.strings("zh-CN" \| "en", { "<owner>.key": "…" }, owner)` | 语言包；key 必须以 `<owner>.` 开头，别的被拒。之后 `host.t("<owner>.key")` |
| `r.icons({ name: "<path …/>" }, owner)` | 应用自己的图标，全名 `<owner>.<name>`（space 的 `icon` 写全名）。内容是 SVG 内部（不含 `<svg>`，外框由外壳加），画在 24 的网格、1.7 的描边上；只收 `path`、`circle`、`rect`、`line`、`polyline`、`polygon`、`ellipse`、`g` 与几何、描边属性；带脚本、`on*`、链接、样式、`url(` 的整个拒收、记进诊断 |

三者都不是贡献点。编进来的模块和运行期 v2 包都能用；运行期包拿到的注册表把 `owner` 钉成包名。页面标题、左栏产品名与图标来自 profile 的 `[brand]`。

### 22.4.2 外壳的框架

一个 space 就是三栏：左栏中段是它的 `sidebar`，中区默认是对话（`center`），右栏是它的 `details`。不随
space 变的只有：顶部的标识、新建对话、搜索；底部的头像（就是设置入口，外圈颜色表示连接状态；点开是
设置、主题、语言、关于、连接详情）。两边的栏都能拖宽度。外壳核心只留每个产品都要的：外框、space 切换、三栏与窄屏抽屉、对话区、设置面板的框
（通用、连接、诊断、关于）、扩展包界面的运行时；它不认识任何第一方 UI 包。内建的 space——Harnix app 的首页（落地处）、会话（按时间）、项目（树，
一次展开一个），以及流程（入口在底部）——都是各自扩展的用例（[Harnix app](harnix-app.md)）。

### 22.5 构建

```sh
HARNIX_UI_MODULES=<各 space 的 ui/src/index.tsx，逗号分隔绝对路径> HARNIX_UI_OUT=<目录> \
  pnpm --dir harnix --filter @harnix/shell build
HARNIX_UI_DIST=<同一目录> cargo build --release -p <app>
```

`HARNIX_UI_FIRST_PARTY` 选编进来哪几个第一方 UI 包（不设是全部，空串是一个也不要）；应用自己的入口经 `HARNIX_UI_MODULES`，排在它们之后。
外壳的 Vite 配置把 `react`、`react-dom`、`@harnix/react`、`@harnix/core` 去重到外壳那一份，所以应用的
界面入口在 Harnix 的 pnpm workspace 之外也能解析到它们；**别的第三方依赖**要在应用自己的
`node_modules` 里。完整的例子是 `examples/hello-app/scripts/build.sh`。

规矩：颜色只用令牌、文案只用 key（`tests/style-lint.mjs` 与 i18n 的测试会拦）；CSP `script-src 'self'; style-src 'self'`（外加页面那段
import map 的 hash，§22.6）：没有 `eval`、远程 import、CDN、内联脚本与样式；交互元素带 `data-testid`、状态用 `data-state`，测试照这个找元素。

### 22.6 Agix 插件（运行期包）的界面模块

```toml
[[x-harnix-ui]]
point = "tool.row"
module = "rows.js"     # 包的 ui/ 下
api_version = 5
```

- 模块是**预编译好的 ES 模块**，不带 React：`import { jsx } from "react/jsx-runtime"`、
  `import { useHost } from "@harnix/react"`。页面的内联 import map 把 `react`、`react-dom`、
  `react-dom/client`、`react/jsx-runtime`、`@harnix/react` 指到外壳自己用的那几份，页面上只有一个 React。
- 导出 `register(registry, host)`；`registry.register(point, c)`、`registry.tokens(t)`、
  `registry.strings(locale, d)`，`owner` 一律是包名。给包的 `registry` 没有 `definePoint`：包往别人定义的点里注册，不自己定义点。
- import map 是页面里唯一的内联脚本，服务端出页面时按它的 `sha256` 写进 CSP；没有 `unsafe-inline`、
  `unsafe-eval`。
- `api_version` 不等于贡献点 API（§16，现在 5；没写按 v1 算）：这一条报「这一条不生效」并写明原因，包的其余部分照常。
- `[ext.plugins] ui_modules = false`：一条都不提供、不服务。
- 运行期包仍然**不能**新增 space。范例：`tests/fixtures/packages/demo-rows-v2/`。

### 22.7 右栏：停靠面、页签类型与导航控制器

右栏是**每个会话一个停靠面**：会话里打开的页签（文件预览、用量、流程进度、后台任务的输出……）记在这个会话名下，切会话就换一份，
刷新后还在。本版只有一格；布局是一棵树（`SurfaceState.layout`），分栏、浮窗、全屏以后往里加节点，存的东西不变。
space 的 `details.tabs`、`host.reveal(item)` 打开的详情、`scope: "space"` 的页签类型是同一条页签栏的另一侧——**space 那一侧**，
语义与 0.4.4 相同（`host.details.*` 管的就是它）；哪一侧在前面由最后一次操作决定：开或点会话页签，会话那一侧在前；
选 space 页签或 `reveal`，space 那一侧在前；space 那一侧什么都没有时直接显示会话那一侧。

**页签类型**是内核点 `sidebar.tab` 的一条注册：

```ts
r.register("sidebar.tab", {
  id: "observability.usage",          // 这份实现在全部注册里的身份：<owner>.<kind> 是自然的取法
  kind: "usage",                      // openTab(kind) 打开的名字；一个 kind 至多一份 extension 加一份 builtin/fallback，extension 生效，撤掉后 builtin 恢复
  scope: "session",                   // 缺省；"space" 的类型在每个 space 的页签栏里常驻一格、不可关，id 就是它的 kind
  priority: "extension",              // 缺省；外壳自己的写 "builtin"，谁都该胜过它的通用查看器写 "fallback"
  patterns: ["harnix-resource://file/**", "*.md"],   // 资源类才给：含 ":" 的匹配整个地址，不含的匹配地址路径的任意深度、忽略大小写
  canOpen: (address) => true,         // 否决一次命中
  title: (address) => "…",            // 页签上的字，每次画时读；资源页签给地址
  guide: [{ id: "usage", title: () => "用量", description: () => "…", icon: "context", order: 20 }],  // 引导页上的入口卡
  multiple: false,                    // true：每次 openTab 都开一个新页签（终端、输出流）
  keepMounted: false,                 // true：正文在切页签、切会话、收起时保留（终端的回滚、树的展开）
  pinned: false,                      // true：常驻——每个会话的页签栏末尾都有它、不可关、不进引导页（上下文页签）
  render: () => <UsageTab />,         // 正文，用 useTabInfo() 知道自己是哪一页
}, owner);
```

**资源地址** `harnix-resource://<类型>/<路径>`（`resourceAddress("file", "src/a.ts")`）。谁打开它：`patterns` 命中的类型先按优先级档
（extension、builtin、fallback）排，再按命中模式的长度，再按注册顺序；`canOpen` 剔除候选；`kind` 指定时跳过认领、只问它的 `canOpen`。
页类（引导、用量、文件树）不给 `patterns`，按 `kind` 打开。

**导航控制器** `host.sidebar`：

| 调用 | 说明 |
|---|---|
| `openResource(address, { params?, kind?, revealIfOpened?, replaceTab? })` | 认领的类型打开它；答页签 id。同一 `(kind, address)` 已开着就聚焦它、递交新的 `params`、`revision` 加一；`revealIfOpened: false` 另开一个。右栏随之展开 |
| `openTab(kind, { params?, revealIfOpened?, replaceTab? })` | 按 kind 打开一页；`multiple` 的类型每次都是新页签。`scope: "space"` 的类型：选中它那一格（等于 `details.open(kind)`） |
| `close(tabId)` | 关一个页签；先跑它的关闭处理器，处理器抛错则留着 |
| `active()` | 打开的会话在前面的页签 `{ id, kind, address }`，没有就 null |
| `isExpanded()` / `toggleExpanded(open?)` | 右栏开合，等于 `details.isOpen()` / `open()`、`close()` |

没人认领的地址、没有的 `kind`、要开会话页签却没有打开的会话：抛错——那是接线错误，不是用户错误。`replaceTab` 给当前页签的 id，
新页签就落在它的位置、它关掉（引导页就是这么让位的）。

**页签域**：正文里 `const { tab } = useTabInfo()`：

| 字段 | 说明 |
|---|---|
| `tab.id`、`tab.kind`、`tab.address` | 这一页是谁；页类的 `address` 是 null |
| `tab.session` | 它在哪个会话的停靠面里（`{instance, sessionId}`）：讲「这个会话」的页读它；`scope: "space"` 的类型是 null |
| `tab.visible` | 正文在前面（没被别的页签挡着、不是后台会话的、右栏开着） |
| `tab.navigation.params`、`tab.navigation.revision` | 最后一次导航交来的参数，和导航的次数（第一次打开是 1）：带行号跳转的预览页看它变 |
| `tab.signal` | 页签关掉、会话被删时 abort |
| `tab.actions.close()`、`openResource(…)`、`openTab(…)` | 作用于**自己的会话**的控制器 |
| `tab.actions.onClose(handler)` | 关闭或被替换之前同步调；抛错则这一页留着。收起右栏、切会话、刷新都不调 |

**引导页**是外壳的 builtin（`kind: "guide"`）：会话的停靠面还空着、右栏打开、space 那一侧也空着时自动开它；恰好只有一个 `guide` 入口时
直接开那一页。页签栏上的「＋」也开它。扩展可以注册自己的 `kind: "guide"` 顶替它。

**常驻的页签**（`pinned: true`）：会话的停靠面第一次画出时由外壳打开，不抢前台；排在人打开的页签之后、在页签栏末尾，没有关闭键；
引导页不列它的入口，引导页照旧给一个还什么都没有的停靠面开。只给每个会话都该一眼看到的页（上下文）。

**存储**：浏览器本地 `harnix.sidebar.v1.<instance>/<session>`，读出时校验（版本、格里的页签都在、选中项在格里、计数器不回头），不合法就只清这一份；
存不进去就只留在内存。`params`、`revision`、`signal`、关闭处理器不存。会话被删，它那一份随之删掉。

本版的页签由各自的 UI 包注册：`@harnix/observability` 的上下文、用量，`@harnix/harnix-app` 的文件、预览、改动（[Harnix app](harnix-app.md) §6），`@harnix/flow` 的流程，`@harnix/observability` 的输出（`kind: "output"`，`multiple` 且 `keepMounted`，地址 `harnix-resource://output/<实例>/<会话>/<任务>`，由 Bash、Monitor 工具行的 `session.action`「查看输出」打开）；上下文页签 `pinned`，在每个会话的页签栏末尾常驻。
外壳只有引导页。

**扩展包的 iframe 也能注册页签类型，也能开页签。** 清单里 `[[surface]] point = "sidebar.tab"`（`id` 就是它的 `kind` 的后半：`<扩展 id>.<id>`）由外壳代注册
一个页面型的类型，页签体是包的框架，`params` 是 `{ address, params, session }`；它带一条引导页入口（`title`、`icon`、`order`），人从引导页打开它。
框架经桥（`harnix-ui-bridge@3`）的 `sidebar.openResource(address, { params?, revealIfOpened?, kind? })` 与 `sidebar.openTab(kind, { params?, revealIfOpened? })`
走 `host.sidebar`：`openResource` 开认领这个 `harnix-resource://` 地址的类型（`kind` 只许是包自己的页签），`openTab` 的 `kind` 只许是包自己的 `sidebar.tab` 面，
或它自己的 space 在前台时那个 space 的页签 id（选中它）；别的 `kind` 被拒并记进诊断。桥的这两个请求取代了 0.4.x 的 `details.open` / `details.show`，没有别名。
`conversation.view` 面同理：中区里对话旁的一种视图，`params` 是会话，只在包自己的 space 在前台时出现。

### 22.8 快捷键：`shortcut`

一个键是一条**命令**的：内核点 `shortcut` 的一条注册。外壳一个监听器按键找命令、跑它；设置的「快捷键」一节列出全部命令，人可以改键
（存在这个浏览器里，`harnix.shortcuts.<命令 id>`）。不要自己往 `window` 上挂 `keydown` 做快捷键：那样设置里列不出、改不了，也查不到冲突。

```ts
r.register("shortcut", {
  id: "observability.usage.open",       // 命令名，全页唯一：<owner>.<做什么>；人改的键记在它名下
  title: () => host.t("observability.openUsage"),   // 设置里列出的名字，每次画时读
  keys: "Mod+Shift+U",                  // 缺省键；或 { mac: "Ctrl+Alt+U", other: "Alt+U" }，某个平台写 null 就是那里没有；不写就是没有键，等人去设
  scope: "global",                      // 缺省；"composer"：焦点在输入框里才生效；"sidebar"：焦点在右栏里才生效
  enabled: () => true,                  // 此刻 false：这个键留给页面，像没有这条命令（抛错算 false）
  run: (ctx) => host.sidebar.openTab("usage"),     // ctx：{ space, session, scope }；抛错或 reject 进外壳的横幅
}, owner);
```

**键的写法**：修饰键加一个键，用 `+` 连：`Mod`（Mac 上是 ⌘，别处是 Ctrl）、`Ctrl`、`Alt`（⌥）、`Shift`、`Meta`（⌘）；键是字母、数字、
`/ \ , . ; ' [ ] - =`、反引号、`Enter`、`Space`、`Tab`、`Backspace`、`Delete`、`ArrowUp`…（`Up` 也行）、`Home`、`End`、`PageUp`、`PageDown`、`F1`–`F24`，
也可以直接写 `KeyboardEvent.code`（`KeyK`、`Slash`）。按物理键比对（`code`），所以 ⌥K 在 Mac 上也是 K。写错的整条被拒、记进诊断；`id` 重复的后来者被拒。

**哪条命令跑**：一个键按下时，焦点所在处（输入框、右栏）的命令先于全局的，同一处的按注册顺序取第一条；`enabled()` 为 false 的不算。
对话框开着时都不跑；焦点在文字框里时，不带 Ctrl、⌘、⌥ 的键（功能键除外）是打字，不跑。Esc 归层（对话框、菜单、抽屉），不能做命令的键。

**冲突**：两条命令同键、又在同一处生效（全局的处处生效；输入框与右栏互不相交）就是冲突：设置里两行都标出来，按注册顺序跑第一条。
人录键时撞上别的命令，提示「已被『…』占用」、不改。人录的键还要带 Ctrl、⌘ 或 ⌥（功能键除外），复制、粘贴、剪切、全选、撤销、重做与
浏览器自己的窗口、标签键（`Mod+W`、`Mod+T`、`Mod+N`…）不收。

**工具函数**（`@harnix/react`）：`parseKeys(text, platform)`、`writeKeys(chord)`、`keyLabel(chord, platform)`（`⌘K` / `Ctrl+K`，提示里显示键用它）、
`chordOf(event)`、`shortcutPlatform()`、`shortcutConflicts(bindings)`、`pickShortcut(bindings, chord, scopes)`。

外壳自己的命令：`shell.session.new`（`Mod+K`）、`shell.sidebar.toggle`（`Mod+\`）、`shell.composer.focus`（`Mod+/`）、
`shell.details.toggle`、`shell.settings.open`（后两个缺省没有键）；还有对话的轮次导航 `chat.turn.previous`（`Alt+ArrowUp`，⌥↑）、
`chat.turn.next`（`Alt+ArrowDown`，⌥↓）：`@harnix/react` 的 `registerTurnShortcuts(registry, owner)`，外壳和它自己的命令一起注册，
不用外壳的页面自己调。它们是全局的，读着对话、焦点不在输入框里时也能用；焦点在有字的文字框里时让给文字框（Mac 上 ⌥↑ / ⌥↓ 是按段移光标），
空的输入框不算。作用在焦点所在的那个对话的轮次轨上，焦点不在任何对话里时是最后打开的那个。扩展包的页面（iframe）里按下的全局键交给外壳：外壳在环境的 `keys` 里说它们现在是哪些
（[扩展包](harnix-ext-package.md)）。

**扩展包不跑代码也能声明一条。** 清单的 `[[inline.shortcut]]`（`id`、`title`、`keys`、可选的 `scope`，再加 `method` 或 `surface` 二选一）由外壳代注册成一条
`shortcut`：`method` 是包自己的、设备可调的方法，按键时以 `{ space, session }` 调它；`surface` 是 `modal:<id>` 或 `sidebar.tab:<id>`，打开包自己的面。
键的写法与这里一样，装包时就查：要 Ctrl、Alt、Meta 或是功能键，不占 Escape 与复制粘贴一类。同理 `[[inline.session_action]]`（`id`、`title`、`icon?`、`method`、
`at`：`header`/`menu`、`confirm?`）注册成只对会话出现的 `session.action`，点它以 `{ instance, session_id, space }` 调包的方法（[贡献点](contribution_points.md)）。


### 22.9 MCP 服务器：`settings.mcp.*`

后端 `settings` 扩展替设备管引擎的 MCP 服务器。设备自己没有能力；扩展持 `engine.mcp`（可选，标准装配授予），
直接调 `engine.mcp.addServer / updateServer / removeServer / setEnabled / reconnect / auth.*` 的设备照旧被拒。答的形状由 `harnix_ext_settings::wire` 生成，
在 `@harnix/core` 里（`McpList`、`McpServer`、`McpAuthStarted`、`McpAuthDone`、`McpContext`……）。

| 方法 | 参数 | 做什么 |
|---|---|---|
| `settings.mcp.list` | `{scene?, project_root?}` | 这一对 (项目, 场景) 有的每一层（全局、场景、项目）的服务器，连停用的；带引擎说的这一对的状态（`engine.mcp.status {scene, project_root}`），`loaded` 说这一对连过没有（没连过的不会因此启动，状态是 `not_started` 等），`scene`、`project_root` 说是哪一对 |
| `settings.mcp.add` / `.update` | `{tier, name, config, scene?, project_root?}` | 加一个 / 改一个已有的。`config`：`{transport: stdio \| http \| sse, command?, args?, env?, url?, headers?}`；`env`、`headers` 的每个值是 `{var}`（引擎的环境变量）、`{secret}`（新给的值）或 `{keep: true}`（保留已写的）之一 |
| `settings.mcp.remove` | `{tier, name, …}` | 从这一层删掉，连同它的值与开关（`engine.mcp.removeServer`） |
| `settings.mcp.enable` | `{tier, name, enabled, …}` | 在这一层写它的开关 `mcp_enabled.<name>`（`engine.mcp.setEnabled`）：关着的留在文件里，引擎不启动它，状态是 `disabled`；未受信项目只能关 |
| `settings.mcp.reconnect` | `{name, …}` | 引擎按这一对现在的设置重连这一个服务器，别的不动（`engine.mcp.reconnect`）；这一对还没连过时引擎拒绝 |
| `settings.mcp.authorize` | `{name, origin?, scopes?, …}` | 发起 OAuth 登录（`engine.mcp.auth.start`），答 `{flow_id, authorize_url, redirect, callback?, expires_in}` |
| `settings.mcp.authComplete` | `{callback_url}` | 把浏览器回到的地址交给引擎（`engine.mcp.auth.complete`）；同一次登录第二次交，答第一次的结果 |
| `settings.mcp.authCancel` / `.logout` | `{flow_id}` / `{name, …}` | 放弃一次登录 / 退出登录（引擎能吊销就吊销令牌） |
| `settings.mcp.context` | `{instance?, session_id, space?}`，按会话判 | 会话下一次调模型时带的 MCP 部分，见下；要 `engine.inspect`（可选，标准装配授予） |

**写在哪一层**：哪一层都经引擎写，`tier` 是 `global`、`scene` 或 `project`：引擎在那一层目录的锁下写，`env`、`headers` 进那一层的
`settings.local.json`（0600，不提交），其余进 `settings.json`；写完只对这一个服务器对账。项目层另有引擎的两条：拒绝没受信的项目（`-32022`）、
按它的 MCP 策略拒绝（`-32020`）。一层的服务器经 `engine.config.get {tier, include_secrets}` 读，值留在扩展里，给页面的照下面遮住。

**校验**：名字是字母、数字、`-`、`_`，字母或数字开头，至多 64 个字符，不含 `__`（工具名是 `mcp__<名字>__<工具>`）；stdio 要命令，
http、sse 要 `http(s)` 的 URL，两边的键不混用；环境变量名是 `[A-Za-z_][A-Za-z0-9_]*`，请求头名是 token、值里不能有换行。
`{var: NAME}` 写成 `${NAME}`；`{secret}` 里的 `$` 写成 `$$`，引擎不展开它。项目层的服务器读不到引擎的环境，所以那里 `{var}` 被拒。
加一个已有的名字、改一个没有的，都拒绝（`INVALID_PARAMS`，写明哪一项）。

**读回来**：值只到 `{kind: "env", var}` 或 `{kind: "secret", masked}`（`***` 加末 4 位，短于 12 个字符的只有 `***`）；`oauth` 块只有
`grant`、`client_id`、`issuer`、`scopes`。两层有同名的，低的那条带 `overridden_by`，状态只给引擎在用的那条。要 `private_key_jwt` 的带
`unsupported: ["private_key_jwt"]`：Harnix 的引擎不编 `mcp-oauth-jwt`。

**登录**：页面先开一个窗口（浏览器只在点击里让开），调 `authorize` 时带上自己的 `location.origin`。这个源是 `https`、或回环地址上的
`http` 时，引擎以 `external` 发起，回跳到扩展的路由 `/ext/settings/mcp/callback`；路由按回调的 `state` 找到这次登录、交给引擎，
留下一页（`data-harnix-mcp-auth="done" | "failed"`，不跑脚本，`Cache-Control: no-store`）。窗口能被准入（启动链接的 cookie）时路由就完成了；
带设备凭据的页面准入不了这个窗口（答 401），页面读到窗口回到了本源，把地址交给 `authComplete`。两条路谁先到谁交，后到的拿到同一个结果。
别的源（局域网上的明文 `http`）引擎不接受，退到引擎自己在 `127.0.0.1` 上的回环端口：只有引擎那台机器上的浏览器回得去。

**会话的 MCP 上下文**（右栏「上下文」页签用）：

```text
settings.mcp.context → {
  servers: [{
    name,                                   // 服务器
    tools: [{name, tokens, schema_bytes}],  // 这一次请求里模型看得到的工具（mcp__<服务器>__<工具>）；等 ToolSearch 加载的延迟工具不在内
    instructions?,                          // 服务器自己给的指令，就是模型在它的 `## <服务器>` 标题下读到的那段
    status?: McpStatus,                     // 引擎说的状态（同 settings.mcp.list）
  }],                                       // 按名字排；请求里有工具或指令的，和引擎列出的，都在
  instructions_tokens?,                     // 指令块（mcp.instructions）的估算
}
```

读自 `engine.session.inspectContext`（会话正在跑一轮时引擎答 `SESSION_BUSY`；同一个会话的几次上下文请求由 hub 一次一个地交给引擎，彼此不会因对方而被拒），先以设备的身份 `engine.session.get` 一次，看它能不能看这个会话。

### 22.10 中区的视图：`conversation.view`

中区把打开的会话画成对话；一个会话还可以有别的画法——**轨迹**（它记录下来的每一次模型调用，按轮列成一张表）就是一种。
这样的画法是内核点 `conversation.view` 的一条注册：有会话打开、至少有一条适用的注册时，中区顶上出现「对话 | 轨迹 | …」的切换；
对话是缺省；每个会话各记自己的选择（浏览器本地 `harnix.view`，会话删了就忘）。选了别的视图时对话仍在页上、只是不画：会话仍 attach 着，
输入框仍绑着，流式照常跟。

```ts
r.register("conversation.view", {
  id: "observability.trajectory",     // 全页唯一；也是 host.conversation.show() 和 session.open(ref, { view }) 用的名字
  title: () => t("trajectory.title"), // 切换上的字，每次画时读
  order: 10,                          // 在切换里的位置；缺省 100
  match: (session) => true,           // 可选：适不适用于这个会话；抛错算不适用
  render: (session) => <Trajectory session={session} />,   // 中区的正文；session 是 { instance, sessionId }
}, owner);
```

宿主 API：`host.conversation.current()` 答现在的视图（`CONVERSATION_VIEW` 是对话），`show(id)` 换视图，`onChange(fn)` 在换了、或换了会话时告诉；
`host.session.open(ref, { switchSpace: true, view })` 到会话所属的 space 打开它、直接用这个视图画。

**轨迹**（`@harnix/observability`，`id: "observability.trajectory"`）：按轮分组的一张表——这一轮人说的话（`harnix.session.outline`）、
每次模型调用（模型、进出 token、用时、首字、速度、停止原因、回答的开头）与它要的工具调用（名字、输入的开头、结果出没出错）、
子 Agent 的调用、这一轮旁边的调用（压缩、记忆、标题）；轮、调用、子 Agent 都能折叠，搜索能找到折起来的；只看失败、只看工具、跳到失败处；
上方一条时间概览（真实的开始时间与总时长，每条按首字分成等待与解码两段，一轮的调用之间是工具的时间，子 Agent 另一条道；拖选一段只列这段里活动的调用，
滚轮缩放，「重置」）；选中一条在旁边开检查器（输入、输出、与上一次对比、复制 JSON、在对话里定位）；每一轮的行上有 `observability.turns` 的汇总
（首字、模型与工具时间、进出、缓存命中、速度、上下文增量或累计）；长历史先列最近 50 轮，「更早的 N 轮」往前；只画看得见的行；
流式时跟着末尾，往上滚了就不跟；任务的站的边界来自 outline 的 `marks`；对这一轮的反馈（§7.3）标在它最后一次调用上。
读的都是设备自己够得着的方法：`observability.trace / trace.call / turns`（按会话判，声称前台 space）、`harnix.session.outline`、`engine.session.entries`。

---

## 23. 流程：`harnix-flow`、`harnix-ext-flow`、`@harnix/flow`

可选的第一方扩展：产品自己列进去才有（`harnix::first_party::standard_with_flow(Flow::builder()….build())`，授予 `FLOW_GRANTS`：`engine.control`、`engine.inspect`、`engine.functions`、`engine.exec`、`engine.mcp.call`）；
Harnix 自己的二进制注册了它（`crates/cli/src/main.rs`），打开命令（`.command_gates(true)`），并开箱带流程库随带的包 xforge
（feature `harnix/flow-bundles`，即 `harnix-ext-flow/bundles`；`harnix_flow::builtin::write`）：每次启动写到扩展数据目录的 `bundles/`，
作为最底下的一层，可写层、插件、项目里同名的包盖过它们（[Harnix app](harnix-app.md) §11）。应用要同样带上，开这个 feature，在 `packs_with` 里照做。
对象与写法（站、执行者、出口条件、规则、策略与权限、门禁、钩子……）见流程指南 `crates/flow/docs/guide.zh-CN.md`
（流程 space 右栏的「参考」就是它，`flow.guide {lang}` 也给它）。

流程本身是一个库，`harnix-flow`（`crates/flow`）：定义、运行记录、内核、存储、流程包、试运行，不链 Harnix 的任何 crate，也不链 Agix，
整个目录可以拷进别的 workspace。派工器（`harnix_flow::runner::Runner`：开会话、发 skill、收交付、按权限答审批、门禁、钩子、
worktree、过程目录）也在库里，只通过 trait `SessionHost` 认识会话。`harnix-ext-flow` 是它在 Harnix 里的宿主，把它整个转出
（`harnix_ext_flow::Engine` 就是 `harnix_flow::Engine`），用中枢实现 `SessionHost`（`crates/ext/flow/src/module/host.rs`），
再把 `flow.*` 方法、主题、场景、授权接上。宿主要实现的 trait、`SessionHost` 的契约、版本号（`FLOW_API_VERSION`，§16）与格式号、
依赖表、怎么拷走、每一版的迁移，见嵌入指南 [`crates/flow/docs/embed.zh-CN.md`](../crates/flow/docs/embed.zh-CN.md)。

| 构建器 | 意思 |
|---|---|
| `.packs(impl Packs)` / `.packs_arc(Arc<dyn Packs>)` / `.packs_with(\|data_dir\| …)` | 流程包：`MemPacks`（代码里给）、`DirPacks`（目录分层，`with_builtin` + `with_writable`）；`packs_with` 在启动时从扩展的数据目录建。项目自带的流程包（`<项目>/.harnix/flows/`，`ProjectPacks`）由扩展自己叠在上面，只给这个项目的任务，项目受信才读，应用不用配 |
| `.store(impl RunStore)` / `.store_with(…)` | 运行存在哪；缺省扩展数据目录下 `runs/` 的 `FileStore` |
| `.scene(SceneBase)` / `.project_scene(SceneBase)` | 给流程用的 scene 底，包装成 `flow-<id>`（带 `flow_submit`、`flow_state`、`flow_propose`、`flow_command`：交付、读自己的状态、建议回退或取消、跑包的命令）；`project_scene` 的会话要项目，没有项目的运行给它建工作目录。一个都不给时用内置的 `harnix`、`code`、`mini`（`flow-harnix`、`flow-code`、`flow-mini`） |
| `.author_scene(SceneBase)` | 流程的对话（`flow-author`）包装的 scene，加上库的编写工具（`harnix_flow::author`）；缺省 `harnix` |
| `.main_scene(id)` | 运行主会话缺省的 scene（缺省第一个；不给 scene 时是 `harnix`）。流程定义里 `main: {scene: flow-code}`、站点的 `scene:` 可各自另选 |
| `.template(InstanceTemplate)` | 站可以放上去的模板（`flow.<id>`） |
| `.ensure_ms(ms)` | 站的模板实例等它 ready 的上限，缺省 60000，至少 1000 |
| `.programs(impl Programs)` / `.tools(impl Tools)` / `.gates(impl Gates)` | 应用的程序（`kind: program`）、只读工具（`tool` 门禁）、检查（`host` 门禁与脚本门禁的 `function:`，名字也要进目录）。目录没列、只有插件带来的（`[x-harnix-flows.gates]`、`.steps`，见下）经插件的函数；目录列了的总是应用的 |
| `.approvals(Arc<dyn Approvals>)` | `via: mcp` 的确认怎么到外部审批系统（建单、查单）；缺省经引擎的 `mcp.callTool`（`engine.mcp.callTool`，能力 `engine.mcp.call`），用引擎配好的 MCP 服务器，算宿主的调用、不在哪一轮里，走运行主会话那一对项目与场景的工具管线。扩展自己不连 MCP 服务器 |
| `.lease_ms(ms)` / `.tick_ms(ms)` | 扩展自己执行工作项时持的租约（干活时续），缺省 600000、至少 1000；多久找一次过期的租约，缺省 1000、至少 50 |
| `.command_gates(bool)` | 让项目与包定义的进程跑（缺省关）：`command` 门禁、`plan` 的 run、包脚本的 `flow.exec`。每个都经引擎的 `exec.run`（`engine.exec.run`，`HarnixExec`）在引擎的沙箱里跑：不经模型、不问权限、不进会话；档位由库定（缺省只读、断网，门禁声明了 `writable`、`network` 才放开），环境是引擎的最小环境加请求点名的变量，至多 30 分钟（门禁的 `timeout_seconds` 库许到 3600，经引擎的照 1800 跑，结论里多一条 warning 说要了多少、给了多少：`HarnixExec` 的 `Exec::max_timeout`）。项目没受信时一个都不跑 |
| `.exec(Arc<dyn Exec>)` / `.exec_unconfined(bool)` | 换掉起进程的地方（应用自己的隔离、测试）；沙箱在这台机器上兜不住时（Linux 没有 `bwrap`）照样在沙箱外跑，缺省拒绝 |
| `.env_deny(…)` / `.env_deny_replace(…)` | 不论门禁、包点名什么，都不给进程的变量；缺省 `ENV_DENY`（`*_KEY`、`*_TOKEN`、`*_SECRET`、`*_PASSWORD`、`AWS_*`、`GH_*`、`ANTHROPIC_*`、`CLAUDE_*`、`HARNIX_CREDENTIAL_*` 等），不分大小写。`env_deny` 在缺省上追加，`env_deny_replace` 整份替换。`*` 结尾是前缀，`*` 开头是后缀，两头都有是子串；门禁与包自己的 `env` 前缀至少 3 个字符 |
| `.artifacts_dir(Option<…>)` | 项目里的制品目录：包的运行自己的目录（`<目录>/runs/<run>/`，包的运行在里面干活）与包的数据（`<目录>/<包>/`）放这里，第一个包的运行时才建；缺省产品 id（`harnix/`），`None` 不要（包的运行像别的运行一样在输出目录里干活）。过程目录不在这里，总在 `<项目>/.harnix/runs/<运行>/`。运行的提交以 `<产品名> run` 开头 |
| `.hook_transport(Arc<dyn HookTransport>)` | 钩子的 webhook 怎么发出：缺省 `HarnixWebhooks`；应用自己的出网策略（只许哪些主机、代理、自己的队列，或者干脆不发）就是这里给的一个 transport |
| `.guarded_tools(…)` | 受限工具：没有权限说话时由流程的执行语义 `guard` 定（`auto`，缺省：在项目里放行；`strict`：拒绝），缺省引擎的 shell、文件编辑、notebook、解释器 |
| `.authorizer(impl Authorizer)` | 谁能做什么（确认、认领、交付、编辑流程……，以及 `flow-author` 的工具读流程、读运行、试运行），`who` 交给它解释。缺省 `HarnixAuthorizer`：确认、强制放行、放行只许人做，全是 `via: mcp` 的站只由审批系统定，`who` 不核对 |
| `.one_approver(bool)` | 一人审批（缺省开，库的 `Engine::with_one_approver`）：用户确认一次就过 `confirm` 出口，`min`、`distinct`、`reject`、`not`、`separate` 不计；`binds`、`timeout` 照算。人的决定都记成 `Actor::person("user")`。关了就照出口计票，给分得清人的应用（配上自己的 `.authorizer`）；多人审批另走 `via: mcp` |
| `.space(id)` | 流程会话所在的 space，缺省 `flow` |
| `.recording(…)` / `.main_recording(…)` / `.conversation_recording(…)` | 回放时工作项的会话、主会话、流程会话用哪份录像（只在 `--replay-dir` 下有意义） |

**flow 没有 Agent 部分。** `harnix-ext-flow` 是 B 与 C（`@harnix/flow` 的界面）两个部分：进程经引擎的 `exec.run` 跑，不要插件；
`/flow` 要回调 `flow.start`，是 Agix 调 Harnix，留在前端；规则与协议层是按运行钉住的动态文本，留在协议层；子 Agent 站用用户写的
`agent_type`，不另加；写流程的指南已有 `flow_guide` 工具，做成 skill 会进实例的每个会话。清单要 `engine.control`、`engine.inspect`、
`engine.functions`、`engine.exec`（进程）与 `engine.mcp.call`（`via: mcp` 的确认调审批系统的 MCP 工具）。

**Agix 插件带的流程包。** 插件在自己的 `plugin.toml` 里写引擎不读的 `x-` 段：

```toml
[x-harnix-flows]
dir = "flows"        # 相对插件根目录；下面是通常的流程包布局（flows/、skills/、rules/、policies/ …，同 DirPacks 读的）
governed = true      # 或流程名的列表；缺省 false：受管的流程项目里同名的盖不住、不能另存覆盖、运行不能强制放行

[x-harnix-flows.gates]   # 检查：名字 → 插件自己的函数（调用名），门禁的 function: 与 host 门禁按名字找到它
lint  = "acme.lint"
tests = { function = "acme.tests", runs_commands = true, timeout = "8m" }
[x-harnix-flows.steps]   # 程序步骤（kind: program）
publish = { function = "acme.publish", timeout = "5m" }
```

`gates`、`steps` 可以不带 `dir`（只给检查、不给流程）。每次判一道门、做一步都是引擎的 `plugin.call`（`engine.plugin.call`，能力 `engine.functions`），
不带会话，在运行干活的目录里，算宿主的调用：会话要问的视同允许，deny 规则照拦，会去问人的调用直接失败并说为什么。门禁只读地调（`writes: false`：
经文件工具的写与改动东西的命令都失败），写了 `runs_commands = true` 的（要跑测试的）除外；步骤可写（只写函数声明的）。`timeout` 写 `90s`、`5m`、`1h`，
光写数是分钟，缺省 2 分钟、至多 10 分钟（引擎给宿主调用的上限）。门禁像命令门禁那样被限制：调用带 `network: false`（清单里没有要网络的写法）与 `deny_read`（子运行读不到父与兄弟运行的 worktree，同命令门禁的那一份），
写则只受函数自己声明的与引擎的权限规则约束；`runs_commands` 是插件明说要写，装插件本身就是信任它。步骤是插件自己的活（发布要联网），不断网。名字先找应用的：应用的目录（`Catalog`）列了它就是应用的 `Gates` / `Programs`；
只有插件列了的是插件的（两个插件都列了，取插件名排在前的，另一个记一行日志）；都没有的交给应用给的那个。流程按两边合起来的目录校验。

流程扩展启动时问引擎 `engine.plugin.list`（不需要另外的授权），对每个启用的插件从它的 `root` 读这一段，用
`DirPacks::with_plugin(插件名, root/dir)` 挂上；扩展自己的 Agix 插件（`source: "host"`）在同一个列表里，一并覆盖。
`dir` 是绝对路径或经 `..` 出了插件根目录的，拒绝并记一行日志。引擎在安装、卸载、启用、停用时不发通知，所以重新读取发生在
启动时、每次流程方法被调用时（5 秒内不重复问）和后台每 30 秒一次；插件停用或卸载后下一次读取就把它的流程摘掉
（已在跑的运行照库的规则钉着定义继续）。这些流程的来源是 `Origin::Plugin`，流程空间里显示「插件：<名>」。

运行在哪干活（引用 `${workspace}`）：带 `project_root` 的运行是项目任务，在项目里干活，`workspace: worktree` 的在项目之外的 worktree（扩展数据目录下 `worktrees/<运行>`，分支 `harnix/flow/<运行>`；扩展把这些作为 `ProjectLayout` 交给库，见库的[嵌入指南](../crates/flow/docs/embed.zh-CN.md) §2）；
交付物在它的输出目录（`${output_dir}`），过程目录在 `<项目>/.harnix/runs/<运行>/`（`.harnix/.gitignore` 挡 `runs/`；流程指南「执行与运行」一节）。
项目里有制品目录（`.artifacts_dir`，缺省产品 id，即 `<项目>/harnix/`）时，包的运行在其中有自己的目录 `runs/<运行>/` 并在里面干活（它的
`${output_dir}`），`runs/` 由制品目录自己的 `.gitignore` 挡在版本库外，包的数据与归档在 `<项目>/harnix/<包>/`；别的流程的运行不碰制品目录。
运行的提交以 `<产品名> run` 开头（`Harnix run`，带品牌的应用是它的名字）。不带项目的运行，主会话的 scene 需要项目时，
扩展给它建工作目录（扩展数据目录下 `workspaces/<run>`），不往里写任何东西。`start` 的 `shown_in` 让扩展把主会话展示到那个 space（`cx.sessions().expose`，可对话，§17.6）：项目 space 的「新任务」传它列会话的 space，
任务就在项目 space 里打开；扩展不认识任何 space 的名字，展示失败只记日志，运行照跑。记录与 `flow.runs` 的行带 `shown_in`；记录的 `session_keys` 是会话键 → `{id, opened_with}`（会话、开它时用的场景、模型、推理强度、放哪），按键共享的工作项开得不一样就不进那个会话。
会话站和流程的 `main` 可以写 `effort`，扩展照它开会话（`SessionSpec::effort`）。任务的工具碰项目的 `.harnix/` 算碰项目之外（只有 `paths` 指到它里面的 `allow` 放开），其中引擎沙箱让会话写的 `state/scratchpad/`、`state/memory/` 除外（`ProjectLayout::agent_dirs`）；编写会话的 `flow_create` 是扩展自己的工具，不受这条限制。
`start` 的 `from_session {instance?, session_id, space}` 是发起它的对话（`/flow`，[Harnix app](harnix-app.md) §3.2）：扩展声称那个 space、往对话里写一条条目
`task_started {run, flow, flow_title, title, subject, project_root}`，界面把它画成链到任务的卡；对话本身不变成任务，写不进去只记日志，运行照跑。子 Agent 站的子 Agent 由扩展自己在运行的主会话下起（`engine.session.startAgent`，要 `engine.control`；库这边是 `SessionHost::start_agent`、`Engine::with_host_agents`）：不占主会话的一轮，同一站的几个并排跑，用 `StructuredOutput` 照站的契约交付，按 `tag` 找回（[Harnix app](harnix-app.md) §11）。没写 `agent_type` 的子 Agent 站用引擎不带类型的子 Agent：跑在主会话的 scene 上、用它的工具。流程与站的 `token_budget` 由内核软执行，站的预算另交给引擎：任务会话的 `SessionSpec::token_budget`，子 Agent 站的是 `session.startAgent` 的 `token_budget`（任务还剩多少）。钩子是流程包里的文件（`hooks/`），没有 `Hooks` trait；库不带 HTTP 客户端，投递经宿主的 transport：扩展缺省用自己的 `HarnixWebhooks`（本进程发 HTTP，走环境的代理，本机地址不走），应用用 `.hook_transport(…)` 换掉它。
流程的会话（主会话、任务自己的）开时带 `SessionSpec::without_memory_extraction()`：用完就关，不为提取记忆多调模型；按固定键接回的会话开法变了（`options_differ`）就另开。
被收下的 `flow_submit` 以 `ToolOutput::ending_turn` 结束这一轮（`ended_by_tool`），拒收的不结束。运行的 `deny_read`（子运行读不到兄弟运行的 worktree）
成为会话与子 Agent 的读 deny 规则。运行记录目录（扩展数据目录的 `runs/`）对会话与子 Agent 的写工具（`Write`、`Edit`、`MultiEdit`、`NotebookEdit`）同样是 deny：
模型不能经写工具改一条记录里「人确认过」的痕迹；运行的过程目录与它的包的数据目录（只由包的命令与归档写）也一样（库的 `OpenSpec::deny_write`、`AgentSpec::deny_write`），
运行器在引擎来问这些写时也拒，不看权限怎么写。引擎沙箱里的 Bash 不按路径判写入，这一层由引擎的沙箱管，扩展管不到。子 Agent 站的 `writes` 解出的 glob（连同运行目录）作为 `session.startAgent` 的 `writes` 交给引擎，由引擎拦文件工具的写（`[]` 是一律拒，不再去掉写工具）；
运行器在引擎来问时仍按白名单判，因为它另管运行目录里 `_run/` 的例外，也管会话站。

**谁来决定。** 确认、驳回、强制放行、放行搁置的站只能由人做：库拒绝不是人的 actor，缺省的 `HarnixAuthorizer` 用 Harnix 的话说清（对话被告知请用户在流程 space 里做），
`via: mcp` 的站只由审批系统定。人经设备调方法做的决定一律记成 `Actor::person("user")`（`harnix_ext_flow::person()`、`USER`）：一个进程服务一个人
（[概念与架构](concept_and_architecture.md) §6.3），不记本机账户也不记设备，是哪台设备调的在审计里。缺省一人审批（`.one_approver(true)`），`flow.def` 与运行视图带 `one_approver`。

**`flow-author` 的工具**（`AUTHOR_TOOLS`，21 个）：读、校验、写流程与件、试运行、`flow_gate_try`、启动与操作运行（`flow_cancel`、`pause`、`resume`、`retry`、`rework`、`flow_switch`）、
`flow_guide {topic?}`（库的指南加 Harnix 的说明）。没有确认、强制放行、放行的工具。模型发起的 `flow_start`，以及试跑 `command` 或 `script` 门禁的 `flow_gate_try`，要用户批准（`Permission::Ask`）；其余的写入只校验、不询问。Harnix 另加两条限制：在一个运行里干活的会话（它的主会话、任务的会话）
只能看——它用 `flow_submit` 交活，不改任何流程与运行，包括它自己的；有没结束的运行的流程不能改、不能删，等它们结束。

**开发用的换钉**：环境变量 `HARNIX_DEV_REPIN=1`（`DEV_REPIN`）时，扩展启动时把每个没结束的运行换钉成它的流程在流程包里现在的样子（`Engine::repin`），
留着设置与各站的记录；换不了的（走过的站没了）照旧跑。只写日志，没有方法、没有给模型的工具。给对着一条长运行改包的开发者用。

方法 `flow.*`（设备调用）：读——`defs {project?}`、`def`、`list {project?}`（一个项目的任务）、`get`、`history`、`catalog`、`schema`、`validate`、
`parts {kind}`、`part`、`hooks`、`guide {lang?, topic?}`、`sessions {run}`（`list` 另收 `ended_before`、`deleting`）；写流程与件——`save`、`delete`、`part.save`、`part.delete`；
运行——`start {flow, subject, inputs?, title?, project_root?, workspace?, output_dir?, trigger?, shown_in?, from_session?, pace?, reason?}`（`flow` 可以是包名：取包的 `start` 选中的流程，答里的 `routed` 说是哪条、为什么；输入定不了时什么都不起，答 `{run: null, triage}`——分诊 skill 与候选流程，之后带判过的输入和 `reason` 再起；`pace: step` 每站进站都搁置）、`cancel`、`pause`、`resume`、`confirm`（答这一轮每个确认出口的 `votes` 与 `voters`）、`force`、`rework`、`retry`（不带 `task` 是重跑这一站没过的门禁）、`release`、`proposal`、`proposal.accept` / `proposal.dismiss {run, id}`、`switch {run, to, reason, inputs?}`（第一站还没过时换到同一个包的另一条流程）、`goto {run, station, reason?}`（按站的现状放行、重试、重跑门禁或退回，答 `did` 与 `text`）、`rerun {run}`（照原样再跑一个已结束的运行）、`gate_try`（像运行那样判一道门禁一次，不留记录）、`runOf {instance?, session_id}`（哪个运行的主会话，答 `{run}`，不是就 `null`）、`run.delete {run}`（删一个已结束的运行和它留下的，交付物不删，[Harnix app](harnix-app.md) §11）；包——`bundles {project?}`（包与它的流程、命令、起法、步调、设置、进程的网络与环境、要求与本应用不满足的、来源、受管；有不满足的包标 `readable: false`，按它的流程或包名起都被拒，写明哪一项不够）、`command {command, bundle?, args?, run?, project_root?}`（以用户的名义跑包的命令）、`doctor {project_root, bundle?}`（项目为包准备得怎样，只读）、`archive.list {project_root?, flow?}`、`archive.verify {dir}`（对着记录与运行的账本核对归档，不改；记录里摘要对应的文件不在归档里的，列在 `unchecked`，不算对不上）；项目与 worktree——`workspace_info {project_root}`（能不能在 worktree 里跑，答 `{git, reason?, branch?}`）、`worktree.merge` / `keep` / `discard {run}`（运行结束后它的分支怎么处理）；外部工作项——`claim`、
`heartbeat`、`submit`、`fail`；对话——`session {flow?}`、`focus`；试运行——`dry_run.start` / `step` / `run` / `list`。
错误码按类：没有这个运行、站、工作项或流程答 `NOT_FOUND`；不合运行的状态或契约答 `INVALID_PARAMS`；租约不是你的、
版本已经往前走答 `CONFLICT`；`data.flow` 是内核自己的类别。`heartbeat` 只续租约：不进运行的历史，也不重发 `flow.runs`。
主题：`flow.runs`、`flow.run {run}`、`flow.defs`、`flow.focus {instance, session_id}`、`flow.dry_runs`。每个方法的参数与返回写在它注册时的说明里（`harnix.reachable` 列出）。

界面：`@harnix/flow` 注册自己的 `flow` space（流程 space，`place: "bottom"`，入口在左栏底部）：左栏是通用会话、流程与选中流程的运行，中区是选中项的对话，
二级栏是它的详情，右栏是流程、运行、参考；另外是项目里的任务（`harnix-app.project.items`）、首页的最近任务（`harnix-app.home.panels`）、用量汇总的按流程（`observability.usage.section`），
点没人定义时悄悄不出现。自己编外壳、改过 space 或扩展 id 的应用调 `registerFlowSpace(registry, { space, module, host })`。
界面怎么走见 [Harnix app](harnix-app.md) §11。

## 24. 测试：`@harnix/testkit`

| 导出 | 说明 |
|---|---|
| `startHarnix(opts) → Backend` | 起一个进程，自己的 HOME、数据根、端口。`opts.bin` 写应用二进制的绝对路径；`profile`（追加的 TOML）、`env`、`args`、`topologies`、`replay`、`replayStrict`、`seed`、`uiDir`、`scratch`、`fixedScratch` |
| `Backend` | `url`、`port`、`token`、`scratch`、`state`（`$HOME/.<product_id>`）、`project`、`pid`、`log()`、`stop()`（已弃用：发 SIGTERM、立刻删目录，不等退出）、`dispose()`（等进程退出——15 s 后 SIGKILL——再删目录；收尾用它，夹具与 `defineSuite` 已用它）、`halt(signal?)`、`restart()` |
| `connect(backend, { topology? }) → TestClient` | 缺省说这次运行的拓扑（`HARNIX_TOPOLOGY`，没设是 `single_duplex`）。`call`、`refused`（期望被拒，返回错误）、`waitFor(pred, { timeout, describe })`、`events`、`eventsOfKind`、`text`、`close` |
| `runTurn(api, session, message, { decision?, timeout? })` | 一轮：发 `message`，用 `decision`（缺省 `permit`）回答它引起的每个权限询问（子 Agent 的也算），等它结算；答 `{ settled, asks }`。缺省等 90 s |
| `provideModel(...)` | 扩展的引擎只从设置页的 provider 拿模型；要真模型的套件用它在起来之后配一个；多个 provider 用 `provideModels`（见 [测试](testing.md)） |
| `dropSessions(api)` | 后端上每个实例、每个 space 的会话都停下、删掉。给共用一个后端的测试。从不抛错 |
| `alive(pid)` / `gone(pid, within?)` | 进程还在不在；等它在 `within`（缺省 3 s）内退出 |
| `STRICT_ROOT`、`LaunchOptions.fixedScratch` | 请求要和录下的逐字节一样时（`--replay-strict`），后端在固定的目录里跑：提示词里有项目、记忆、草稿的路径。`fixedScratch` 先清空这个目录；`record-fixture.mjs` 在 `<STRICT_ROOT>/<录像>` 里录 |
| `record(name, { message, scene?, backend?, play?, into? })` | 对真模型录一份录像（要 `.env`）：后端在 `<STRICT_ROOT>/<name>` 里起，所有权限提问一律允许，轮结束后停掉后端、把录像拷到 `RECORDINGS/<name>`，子 Agent 的会话并进同一份；`backend(base)` 换二进制、profile、预置设置，`play(api)` 换成自己的玩法（先装包、自己回答提问、等后台任务）。答 `{ dir, sessions, text, toolUses }` |
| `recordingsCheck(dir?)` | 录像文件自身的形状：每个目录有读得出的 `calls.jsonl`、第一行是 `recording` 头、每行是 JSON；答问题列表，空即无问题。哪些名字被用例回放归 `tests/recordings.mjs` 查 |
| `test`、`expect` | Playwright Test，带 `api` 夹具 |
| `inconclusive(reason)` | 环境不满足时标成「没结论」而不是通过 |
| `--carrier` | 选扩展包的载体（`wasm` / `process`），对扩展包的套件跑两遍；见 [测试](testing.md) |

用例打标签 `@feature:<功能>`、`@layer:api|ui`，覆盖表从标签生成。`replay: true` 读的是 Harnix 自己的
`tests/live/fixtures/recordings`；应用要用自己的录像，`args: ["--replay-dir", <目录>]`。

---

## 25. 应用仓库用的脚本

| 脚本 | 什么时候跑 |
|---|---|
| `harnix/scripts/sync-app-deps.mjs <app> [--check]` | 升 Harnix 之后：重写应用根 `Cargo.toml` 里带标记的依赖块；`--check` 只比对 |
| `harnix/scripts/check-pins.mjs <app> [--release]` | 构建前：`harnix/` 指向的提交在上游存在；它带的东西检出的正是它钉的那一版（忘了 `--recursive` 时它会说） |
| `harnix/scripts/check-lock.mjs <app>` | 构建后：应用的锁文件里 Harnix 的依赖是否和 Harnix 的一致 |
| `harnix/scripts/set-version.sh` | 不是给应用的：Harnix 自己发布用 |

仓库地址：`https://github.com/harnixai/Harnix.git`（GitHub 上已从 `openatta/Harnix` 迁到组织 `harnixai`，旧地址会转）。问题与需求都提到
这里的 issue（§2.1）。

---

## 26. 迁移时要知道的缺口

| 缺口 | 影响 | 什么时候补 |
|---|---|---|
| 没有 MCP 服务端、角色令牌 | 外部 Agent 要连：扩展 `start()` 里自己起监听 | 0.4.4 之后 |
| 批准原语 | 不进 Harnix：照 §10.1 用条目 + 主题 + 只许设备的方法自己做 | 不做 |
| `harnix.session.respond` 没有单独的能力 | 现状是对扩展开（flow 按策略作答），扩展包被收窄到自己的 space | 0.4.4 之后再议（如加 `sessions.answer`，只授 flow） |
| Agix 插件新增 space | Agix 插件的 `[[x-harnix-ui]]` 只能贡献内核点里除 `space` 之外的 | 不做：要自己的 space 的第三方代码写成扩展包（[扩展包](harnix-ext-package.md)） |
| 子 Agent 的进度 | 后台任务页能读 Shell / 监视器边跑边出的输出、子 Agent 的回答，但看不到子 Agent 正在第几步；要看过程走它的侧链会话 | 引擎，有需要再提 Harnix issue |
| 应用自己的 pnpm workspace 怎么摆 | 外部应用靠 Vite 去重解析 `react`、`@harnix/react`；类型检查与别的依赖要应用自己装（见迁移说明） | 消费者落地时定 |
| 桌面壳在 Windows 上没有干净的停止 | 关窗口 5 秒后直接结束子进程，扩展的 `stop` 不跑 | 有需要再做 |

## 27. 轻量客户端：`harnix-client`

应用自己的命令行、集成测试、桌面壳连自己起的那个进程用它，不链服务端（只依赖 `harnix-contract`、`serde_json`；同步、明文 HTTP，本机与局域网）：

| 调用 | 说明 |
|---|---|
| `Client::connect(url, token) -> Client` | split_streams 握手（进程令牌换凭据），版本取本 crate 编进来的 `PROTOCOL_VERSION` / `CONTRIB_API_VERSION` |
| `client.call(method, params)` / `call_within(…, wait)` | 一次 `/rpc`；缺省等 60 秒（`with_timeout` 改） |
| `client.events(Face::Session \| Face::Host, idle) -> EventStream` | SSE；`next()` 给 `StreamItem::Frame(json)` 或等满 `idle` 给 `Idle`；流断了报错 |
| `launch_link(url, token) -> String` | `POST /auth/link`，完整地址 |
| `ClientError { kind, code, message, data }` | `kind`：`Transport`、`Handshake`、`Unauthenticated`（凭据失效，重连）、`Rpc` |
| feature `tokio` | `AsyncClient`（同样的调用放在 `spawn_blocking` 里）、`launch_link_async` |

## 28. 桌面壳：`templates/desktop`

Tauri 2，两种模式：

- **本机**：壳起应用（`--host 127.0.0.1 --port <空闲> --launch-link --exit-with-stdin`），读
  `~/.<product_id>/token`，`POST /auth/link` 换一条一次性链接给窗口；关窗口时 SIGINT 停应用，壳被强杀时
  应用读到 stdin 断开自己退出。
- **远程**：窗口开一个配置好的 `https://` Harnix，配对走网页自己的流程。

壳替自己做的事（通知、角标、原生对话框）经 `harnix-client` 当子进程的客户端：`Started::client()`。

业务流量全是页面自己的 HTTP/WS：没有 command、没有 invoke handler、没有全局 Tauri 对象，
`check-no-ipc.mjs` 在 offline 层查。`--smoke` 不开窗口走一遍起、准入、停。详见它的 README。
