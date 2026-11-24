# 界面贡献点

Harnix 的界面由十三个具名的贡献点拼起来（贡献点 API 现在是 5：v3 在 0.4.2 的八个之上加了 `session.action`，v4 加了 `sidebar.tab`、`shortcut` 与 `conversation.view`，v5 加了 `conversation.follower`），外加第一方扩展自己定义、
别的 UI 包往里注册的点（如 `harnix-app.project.items`、`observability.usage.section`，见第二张表，不算进十三个）。

**这是一个扩展的前端部分（C）的契约。** 一个扩展至多有三个部分（Agent、后端、前端，见[术语](glossary.md)）；工作台里能看到的那一部分就落在这些点上：
原生扩展写编进外壳的 UI 包，直接往点上注册；扩展包的面与行内点由外壳照清单替它注册（见文末，商店的包不直接注册）；受信发布者的包与 Agix 插件的 `[[x-harnix-ui]]`
带来的预编译 ES 模块与页面同级，直接注册（后者产品可以用 `[ext.plugins] ui_modules = false` 整个关掉，见[概念与架构](concept_and_architecture.md)）。
Agent 部分（脚本、manifest、能力门控、沙箱、披露）是 Agix 的事，不在这里；它也调不到这些点：方向只有 Harnix → Agix。
这些点同时让界面不是一堆 switch：工具行、流块、详情面板、侧栏分组、命令、设置节，每一样都是一次具名注册，外壳问注册表而不是自己认识每一种情况。
换一整套界面因此是换一批注册，不是改一堆分支。

## 这张表怎么读

**频率是约束，不是花边。** 一个会话触发一次的点养得起很多东西；每个流式分片触发一次的点
什么都养不起。所以这里没有一个点跟着流式增量走——一轮十几次谁都养得起，一轮几千次谁都
养不起。

**十三个，再加一个是一个需要论证的决定。** 一个没人用的点不是接缝，只是这张表里的一行，所以每个点
都要有人在用：第一方 UI 包（`@harnix/harnix-app`、`@harnix/flow`、`@harnix/settings` 等）注册 `space`（会话、项目、流程）、`sidebar.group`、`command`、`settings.section`、`session.action`、`sidebar.tab`，
以及 `home.card` 的首次运行三步（`@harnix/settings` 的模型，`@harnix/harnix-app` 的项目、场景与权限；见 [Harnix app](harnix-app.md) §4.1），
外壳自己注册 `tool.row`、`flow.block`、`details.panel`，`sidebar.tab` 的引导页，以及 `shortcut` 里外壳自己的命令（新会话、收起左栏、聚焦输入框……）。`home.card` 由外壳在新对话的输入框下读，`examples/hello-app` 也注册了一张；
没有 `title`、`render()` 什么都没画的卡不占位（做完的一步就是这样收起的）。
第九个 `session.action` 的理由：0.4.2 的外壳里写死了三样只属于某个扩展的东西——标题栏的「在系统里打开」、工具行的「在系统里看」、
会话菜单里的归档与导出——它们是同一种东西，没有现成的点能承载。
第十个 `sidebar.tab` 的理由：右栏是每个会话一个停靠面，在里面打开的页（文件预览、用量、流程进度、输出流）是同一种东西——认领一个地址、或按名字打开的页签类型；
`details.tabs` 是 space 的、不是会话的，承载不了它。`details.*` 全部保留，适配成同一条页签栏里 space 那一侧（[Harnix 扩展](harnix-ext.md) §22.7）。
第十一个 `shortcut` 的理由：外壳的三个键是一个监听器里写死的三个分支，别的包要加键只能再挂一个监听器，设置里也列不出谁占了哪个键；
一条带按平台缺省键、生效地方和动作的命令是同一种东西。`command` 是输入框里 `/`、`@` 的补全候选，按的是文字不是键，承载不了它（[Harnix 扩展](harnix-ext.md) §22.8）。
第十二个 `conversation.view` 的理由：中间区把一个会话画成对话，而轨迹（这个会话的调用按轮列成一张表）是同一个会话的另一种画法——它占对话的位置，不在对话旁边；
`space` 的 `center` 是整个 space 的、不是一个会话的，右栏的页签在对话旁边，都承载不了它。外壳在中间区顶上画「对话 | …」的切换，每个会话各记自己的选择，
`@harnix/observability` 注册「轨迹」（[Harnix 扩展](harnix-ext.md) §22.10）。
第十三个 `conversation.follower` 的理由：请求信封（模型每次收到的系统块、工具目录与调用配置）要在会话打开时读、每轮结束再读，把变了的往对话流里插一行；
这件事原来由外壳核心直接调 `observability.calls`，外壳因此认得一个扩展。它不是 `flow.block`（那是画一个已有的块）、不是 `session.action`（没有人去点），
是「跟着打开的会话跑、关闭时收尾」的一段代码，外壳在每个会话打开时问注册表要全部的跟随者，给它读写会话的柄（`instance`、`sessionId`、`insert`、`subscribe`、`isLoading`）。
只给编进外壳的 UI 包与运行期模块，iframe 面没有它（它能往流里写块）。`@harnix/observability` 注册信封的跟随者。

**谁注册、什么时候撤。** 第一方 UI 包是编进外壳的，外壳按 `harnix.hello` 里启用的扩展激活它们：一个包只在它对应的扩展启用时才调自己的
`register`，扩展被 `[extensions] off` 关掉，或被停用，它名下注册的点一起撤掉。点的注册带 owner（扩展 id），诊断按 owner 列。
后端扩展不直接注册贡献点：它在 `UiDecl` 里声明界面的那一半（编进外壳的 UI 包认哪个扩展 id、扩展包的面与行内点、它定义的点），画是前端的事
（后端一侧见 [Harnix 扩展](harnix-ext.md)）。

令牌覆盖（`r.tokens`）与语言包（`r.strings`）不是贡献点：它们改的是主题和词典本身，不在任何时机被「问」。

**外壳必须真的去问。** 一个没人问的点，等于只存在于目录里，产品照旧自己直接画——这件事
真的发生过一次，七个点里的五个，而所有测试都是绿的。`ui/packages/shell/test/points.test.ts` 现在盯着它（外壳读了每个点），`ui/packages/react/test/contrib.test.ts` 盯着点的清单与这张表一致。

<!-- BEGIN GENERATED TABLE — see harnix_ext::catalog::render_markdown -->

| 贡献点 | 类型 | 贡献什么 | 求值时机 | 频率 |
|---|---|---|---|---|
| `space` | 注册 | 一个 space:左栏入口与条目、右栏页签、中区模式、新会话的默认值 | 界面启动时 | 每进程(10⁰ 量级) |
| `home.card` | 呈现 | 新对话输入框下面的一张卡 | 新对话的空白页打开时 | 每次交互(10⁰–10¹ 量级) |
| `tool.row` | 呈现 | 一次工具调用在流里的那一行:图标、标题、摘要 | 该工具块状态变化时 | 每次块状态变化(10¹ 量级) |
| `details.panel` | 呈现 | 详情栏里的一页 | 选中项变化时 | 每次交互(10⁰–10¹ 量级) |
| `flow.block` | 呈现 | 流里的一种新块 | 该块状态变化时 | 每次块状态变化(10¹ 量级) |
| `sidebar.group` | 注册 | 会话列表的分组与排序 | 会话集合变化时 | 每次交互(10⁰–10¹ 量级) |
| `command` | 注册 | 一条 `/` 命令或 `@` 引用的补全候选（`trigger` 选哪个菜单；带 `submit` 的 `/` 候选收下发出的 `/<名> <参数>`） | 命令面板打开时 | 每次交互(10⁰–10¹ 量级) |
| `settings.section` | 呈现 | 设置面板里的一节；给了 `within: "diagnostics"` 的是诊断那一节里的一块 | 设置页打开时 | 每次交互(10⁰–10¹ 量级) |
| `session.action` | 注册 | 对一个会话、它里面一次工具调用或人的一条消息的动作（`at`：标题栏、会话菜单、工具行、工具行的参数、消息的菜单） | 标题栏、会话菜单、工具行、人的消息画出时 | 每次交互(10⁰–10¹ 量级) |
| `sidebar.tab` | 注册 | 右栏的一种页签类型：按 `patterns` 认领 `harnix-resource://` 地址，或按 `kind` 打开的页；`guide` 进引导页 | 右栏打开一个地址或一种页时 | 每次交互(10⁰–10¹ 量级) |
| `shortcut` | 注册 | 一条有快捷键的命令：按平台的缺省键、生效的地方（全局、输入框、右栏）、要跑的动作；设置的「快捷键」列出它、可改键 | 按下一个键时；设置的「快捷键」打开时 | 每次交互(10⁰–10¹ 量级) |
| `conversation.view` | 呈现 | 中间区里对话之外的另一种视图（轨迹……）：有会话打开、有注册方时，中间区顶部出现「对话 | …」的切换；每个会话各记自己的选择 | 有会话打开的中间区画出时，以及切换时 | 每次交互(10⁰–10¹ 量级) |
| `conversation.follower` | 注册 | 跟着打开的会话跑的一段代码：拿到会话的读写柄（往流里插一行、订阅状态），会话关闭或换掉时收尾；只给编进外壳的 UI 包与运行期模块 | 一个会话打开时；它关闭或换掉时收尾 | 每会话(10⁰ 量级) |
<!-- END GENERATED TABLE -->

第一方扩展定义的点：定义者的 UI 包 `definePoint`，后端在 `UiDecl` 里声明同一个点；别的包往里注册，没人定义时注册丢掉、
进诊断，给了 `orElse` 的改调它（`@harnix/flow` 没有项目 space 时它的「任务」条目悄悄不注册）。
这些点默认只给编进外壳的 UI 包与受信模块用代码注册；扩展包要在清单里往里放一个面，得定义者在 `definePoint` 时明说
`accepts: { surface: true }`——那样点上的每条贡献就必须是 `{id, title(), order?, wide?, render(context)}` 的形状，外壳代包注册一条
`render` 画它的 iframe（`context` 里能过 JSON 的部分作为框架的 `params`，函数不过去；这样的框架按内容定高）。没说的点，包的声明被拒、进诊断。
目前只有 `harnix-app.home.panels` 这样做了；`harnix-app.project.items` 没有：一个条目要 `rows(root)`、`subscribe`、`open` 三样代码，
清单里没有一种行内形状能承载它，硬拿 `accepts.inline` 凑一个等于新开一个只有它用的行内点。`accepts` 将来可以再加行内的一项，现在不留没人用的空位。
`harnix-app` 的点的形状见 [Harnix app](harnix-app.md) §3.2、§3.3；`flow` 的两个点（任务行的标记、另一种起法）见同一篇 §3.2、§9.1。

<!-- BEGIN GENERATED EXTENSION TABLE — see harnix_ext::catalog::render_extension_markdown -->

| 贡献点 | 定义者 | 类型 | 贡献什么 | 求值时机 | 频率 |
|---|---|---|---|---|---|
| `harnix-app.project.items` | `harnix-app` | 注册 | 项目树里会话之外的一种条目（`{id, title(), rows(root), subscribe(fn), render(row), open(row), menu?(row), create?, projectMenu?(context)}`）：流程的任务 | 项目 space 的树画出时、条目的 `subscribe` 说变了时 | 每次交互(10⁰–10¹ 量级) |
| `harnix-app.project.panels` | `harnix-app` | 呈现 | 项目概况页的一个区块（`{id, title(), order?, render(context)}`） | 项目的概况页画出时 | 每次交互(10⁰–10¹ 量级) |
| `harnix-app.home.panels` | `harnix-app` | 呈现 | 首页的一个区块（`{id, title(), order?, wide?, render(context)}`）：全局统计、待我处理、最近会话、最近任务、定时、用量；扩展包也可以在清单里 `[[surface]] point = "harnix-app.home.panels"` 放一个面（`accepts: { surface: true }`） | 首页画出时 | 每次交互(10⁰–10¹ 量级) |
| `harnix-app.inbox` | `harnix-app` | 注册 | 待我处理的一个来源（`{id, items(), subscribe(fn), open(item)}`）：中枢的提问、流程的确认、hold、外部工作项 | 来源的 `subscribe` 说变了时、点一项时 | 每次交互(10⁰–10¹ 量级) |
| `harnix-app.session.badge` | `harnix-app` | 呈现 | 左栏会话行上的一个标记（`{id, render(session)}`）：定时的时钟 | 会话行画出时 | 每次交互(10⁰–10¹ 量级) |
| `flow.task.badge` | `flow` | 呈现 | 任务行上的一个标记（`{id, render(run)}`）：定时的下一次时间 | 任务行画出时 | 每次交互(10⁰–10¹ 量级) |
| `flow.start.action` | `flow` | 注册 | 新任务对话框和流程详情里「现在启动」之外的另一种起法（`{id, label(), icon?, run(draft)}`）：定时运行 | 新任务对话框、流程详情画出时 | 每次交互(10⁰–10¹ 量级) |
| `observability.usage.section` | `observability` | 呈现 | 用量汇总里的一个区块（`{id, title(), order?, render(context)}`，`context` 是 `{since, days}`）：流程按流程的用量 | 用量汇总画出时 | 每次交互(10⁰–10¹ 量级) |
<!-- END GENERATED EXTENSION TABLE -->

上面两张表由 `harnix_ext::catalog` 生成，这份文件一旦和它对不上，
`crates/harnix/tests/catalog_doc.rs` 就会失败。要改改 catalog，别改表。

---

## 认领的顺序

`tool.row`、`details.panel`、`flow.block` 三个点靠 `match(subject)` 认领。**后注册的先被
问到**，所以一个更具体的注册能盖掉一个更一般的。

由此得出一条不能忘的规则：**兜底必须最先注册。** `flow.block` 里那个"什么都认"的 note
排在第一位，于是它最后一个被问到；它要是排在最后，就会把 user、assistant、tool 全吞掉。
一个未知种类的块画成 note，而不是画成空白——空白让看到的人没有任何办法弄清发生了什么。

## 失败的注册只让它自己消失

`match()` 或 `render()` 抛异常，只有这一份贡献消失，别的什么都不受影响。连续失败若干次的
注册被置于一旁。**而且这些都记下来了**，设置面板的诊断一节能问出来：哪个点、谁、什么原因。
一个悄悄不出现的界面部件，是这里唯一真正难查的失败方式。

## 宿主 API

每个注册拿到的是一份小而可枚举的 API：挂载点、按可达方法过滤过的 RPC 客户端、store 订阅、
设计令牌、`t()`、图标集、信封读取。

**拿不到连接。** 所以同一份代码在任何传输拓扑下都一样跑——这不是巧合，是
"语义写死、拓扑可选"（[概念与架构](concept_and_architecture.md)）在界面这一侧的体现。

两条硬规矩：**只用令牌，不写死颜色**（写死颜色的部件在另一种主题下不可读）；**只用 key，
不写死文案**（写死文案让整个界面在切换语言后变成两种语言）。`tests/style-lint.mjs` 与
`ui/packages/react/test/i18n.test.ts` 检查词典这一半（两本键相同、占位符相同、不留空），`tests/style-lint.mjs` 检查令牌这一半。

## 扩展包落在哪些点上

扩展包（[扩展包](harnix-ext-package.md)）不加新的贡献点：外壳照它的清单，替它往这些点上注册，注册的 owner 是扩展的 id。两种载体（同进程、独立进程）
的包落在同一批点上，界面一侧没有区别。

**面**（`[[surface]] point`，画在隔离的 iframe 里；iframe 的沙箱、CSP 与面的生命周期见 [扩展包](harnix-ext-package.md)）：

| 面 | 落在哪个贡献点上 |
|---|---|
| 清单写 `space` | `space`：它的入口与中区（`overview`；`center = "chat"` 时中区是对话） |
| 清单写 `space.sidebar` | 那个 `space` 的 `sidebar()` |
| 清单写 `space.tab` | 那个 `space` 的 `tabs` 里的一页 |
| 清单写 `space.secondary` | 那个 `space` 的 `secondary()` |
| 清单写 `details.panel` | `details.panel`，只认它自己 `kinds` 的项 |
| 清单写 `settings.section` | `settings.section` |
| 清单写 `home.card` | `home.card`（自动高度） |
| 清单写 `sidebar.tab`（要 `id`，是页签的 `kind`：`<扩展 id>.<id>`） | `sidebar.tab`：右栏的一种页签类型，页签体是包的框架，`params` 是 `{address, params, session}`；它的 `guide` 条目让人在引导页里打开，框架里 `sidebar.openTab(kind)` 也能打开 |
| 清单写 `conversation.view` | `conversation.view`：中间区对话旁的一种视图，`params` 是会话；只在包自己的 space 在前台时给出（框架碰不到别的 space 的会话），所以清单里要有 `point = "space"` 的面 |
| 清单写另一个扩展定义的点的全名（如 `harnix-app.home.panels`，要 `id`） | 那个点，只在定义者 `accepts: { surface: true }` 时（见上）；框架按内容定高，`order`、`wide` 照给 |
| 清单写 `modal` | 不是贡献点：外壳的对话框，页面经桥的 `openModal` 打开 |

**行内点**（`[inline]`，外壳用自己的组件照声明画，不跑包的代码）：

| 行内点 | 落在哪个贡献点上 |
|---|---|
| 清单写 `tool_row` | `tool.row`：它的某个工具那一行 |
| 清单写 `flow_block` | `flow.block`：它写的某种扩展条目画成卡片，按钮调它的方法 |
| 清单写 `command` | `command`：候选来自它的后端方法 `complete` |
| 清单写 `sidebar_group` | `sidebar.group`：只分组它自己 space 的会话列表 |
| 清单写 `session_action` | `session.action`：标题栏（`header`）或会话菜单（`menu`，缺省）里的一项，只对会话（不对工具行、消息）出现，点它调包自己的一个方法，参数 `{instance, session_id, space}`；`confirm` 让外壳先问 |
| 清单写 `shortcut` | `shortcut`：一个键（`keys` 一个写法或按 `mac`/`other`，要 Ctrl/Alt/Meta 或功能键，不占复制粘贴一类，装包时就查）加标题，调包自己的一个方法（参数 `{space, session}`），或打开它自己的 `modal:<id>` / `sidebar.tab:<id>` 面；设置的「快捷键」里照常列出、可改键 |

受信发布者的扩展包另可以带进页面的 `[[ui]]` 模块，和 Agix 插件的界面模块一样直接注册。

## 装 Agix 插件

Agix 插件是引擎的，不出现在这份目录里。Harnix 在这件事上只做一件
Agix 有意不做的事：**收文件**——`engine.plugin.install` 自己去取 URL，没有上传通道，而一个人
的包在自己笔记本上、后端在另一台机器上时就没有路可走。`plugins.upload` /
`plugins.install`（`plugins` 扩展的方法） 就是那条路，别的全部转手给引擎，包括它装完之后回的那份披露。
