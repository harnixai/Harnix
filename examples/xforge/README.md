# 演示项目：用 xforge 做规格驱动的变更

一个很小的 Python 库（`src/textkit`），带规格基线、接口基线、单测与几条黑盒测试，给 **xforge** 流程包做演示。
xforge 是随流程库带的内置包（`crates/flow/packs/xforge/`，约定与每一站的细节见它的 `README.md`）：
提案与规格、接口增量，设计与工作包，按工作包实施，验证，归档并进基线；按风险选 quick、solid、major 三条路径之一。

这个项目把 xforge 用得到的都备齐了：治理文件、原则、验证脚本、verify 菜单（含两路开发要的 `blackbox`）、两条基线。
你自己的项目什么都不备也能用 xforge 的 quick（包的 `README.md` §0），要什么再照这里补。

## 准备

```sh
cp -R examples/xforge /tmp/xforge-demo && cd /tmp/xforge-demo
git init -q -b main && git add -A && git commit -qm base
```

在 Harnix 里打开 `/tmp/xforge-demo` 这个项目，并**信任**它：流程只在受信的项目里起进程（命令门禁跑测试、xreport 跑 git）。

xforge 要在流程里看得到：

- Harnix app 缺省把 xforge 与 xreport 作为内置包挂上（流程库的 feature `bundles`），流程 space 的流程列表里就有 `xforge/quick`、
  `xforge/solid`、`xforge/major` 与 `xreport`，什么都不用做。
- 你的应用没挂上，或者你想改这个包：把它拷进项目自己的流程包目录，项目里的这份就是这个项目用的 xforge（盖过内置的）——

  ```sh
  mkdir -p .harnix/flows && cp -R <Harnix 仓库>/crates/flow/packs/xforge .harnix/flows/
  ```

只想给某一站补几句做法，不必拷整个包：写 `.harnix/flows/xforge/skills/<站>/local.md`（目录里不放 `bundle.yaml`），
它接在那一站的 skill 后面。

三条线的模型在 `.harnix/governance/xforge.yaml` 的 `lines` 里：开发线 `build`、测试线 `tests`、检视线 `review`。
这里写的是 `claude-sonnet-5-5` 与 `deepseek-chat`，**换成你在 Harnix 里配了的模型**；不写的线用缺省模型。检视线该与开发线不同
（同一个模型检视自己写的不是另一双眼睛），相同也照跑，solid、major 的第一站记一条告警。

下面「你确认」「你批」的都是你：在 Harnix 里确认的人就是用户，一次确认就过那道确认，驳回一次就驳回。包里确认出口写的
`who: owner` 和治理文件的 `review.separate`（作者能不能批）是给按人计票的宿主的，Harnix 不核对是谁、也不数票。要多人审批，
确认出口写 `via: mcp`，在外部审批系统里批。

## 走一遍 quick：给 textkit 加一个小函数

在对话里说：「用 xforge 做一个变更：给 textkit 加 `truncate(text, n)`，把文本截到 n 个字符，标题 truncate，风险 low」。
主 Agent 用 `flow_start {flow: "xforge", inputs: {title: "truncate", risk: "low"}}` 起运行；没说风险时它先照包的分诊 skill
读代码判风险与影响面，再选路。也可以在流程 space 里直接起 `xforge/quick`，输入 `title` 与 `risk: low`。

| 站 | 谁做 | 你要做的 |
|---|---|---|
| 提案 | 开发线：写 `proposal.md`，用包的命令写规格增量（`xspec`）、接口增量（`xarch`），顺手划工作包（`xpkg plan`） | 增量里有破坏兼容的接口改动时批「批准破坏性改动」；动到的比启动时声明的多时批「影响面扩大」。都没有就不问你 |
| 实施 | 每个工作包一个任务，只能改它声明的路径 | 不用做；交付时门禁跑包登记的验证与 `.harnix/governance/verify.sh` |
| 验证 | 开发线写 `verification.md`：每条需求的结论与测试 | 看验证记录与改动，**验收**（确认这一站）或驳回 |
| 归档 | 包的命令把增量并进基线：`harnix/xforge/specs/`、`harnix/xforge/interfaces/` | 不用做；这次变更的制品归档进 `harnix/xforge/archive/<日期序号>-truncate/` |

quick 直接在项目里改（`workspace: project`）。哪一站没过、你看了觉得要重做：把它**打回**到这一站或它建议的那一站，写明理由。

## 走一遍 solid：两路开发

风险 medium 走 solid：「用 xforge 做：给 textkit 加 `truncate(text, n)`……风险 medium」。solid 在运行自己的 worktree 里跑，
不动你的分支，结束后由你决定合不合。

1. **核对三条线**：不调模型，写出三条线各用什么模型。verify 菜单没有 `blackbox` 一项就停在这里（这个项目有）。
2. **提案**：同 quick，但不划工作包。
3. **封存**：命令把规格侧（提案、两份增量）的每个文件记下摘要。你确认「**规格侧定了**」：之后两路照它各干各的。
4. **分两路**：两个子运行从同一个提交出发、各在自己的 worktree 里、互相看不到。开发线照规格设计、实现；测试线只照规格的
   WHEN / THEN 与接口签名，在 `tests_blackbox/` 写黑盒测试。检视线检视两路的设计：逐条记发现，开发线修好或说明不同意，
   检视线再核实；两轮没结清就停下等你。
5. **合起来**：两路合回运行的分支，门禁照 verify 菜单的 `blackbox` 用黑盒测试跑实现。没过的，会话记成发现、写明它认为错在实现、
   测试还是规格，并建议打回到哪。你确认「**两路对上了**」，或者打回：打回 `fork` 只选 `build`（或 `tests`）就只重做那一路，
   整站打回两路都重做；错在规格侧就打回提案。
6. **验证**、**验收**（你确认）、**归档**，同 quick。
7. 运行结束后**合并运行的 worktree**进你的分支（或保留分支、丢弃）。

major 在 solid 之上多一站**澄清**：开发线把会改变范围的问题记进台账，问题只有人能答——你运行一条包命令
`xledger set questions <编号> answered "<回答>"`。Harnix 的入口是流程 space 运行页上的包命令（`flow.command`，记成用户）：
命令按调用的是谁判，模型调的不算人答。答完让这一站的门禁重判，再确认「范围定了」。major 还检视规格侧与验证记录。

## 提交历史报告：xreport

另一个内置包：这个项目的 git 历史在一段时间里的报告（约定见 `crates/flow/packs/xreport/README.md`）。提交过几次之后在流程 space
里起 `xreport`（输入可写 `since`、`until`、`days`），或在对话里说「出一份近一个月的提交报告」。统计与定稿不用模型，分析由模型照统计写，
你确认「报告定稿」。名字照 git（`.mailmap` 合过）；邮箱缺省不记、提交说明缺省给模型看，在 `.harnix/governance/xreport.yaml` 里改
（`privacy: {emails: true}`、`privacy: {subjects: false}`）。

## 目录

```
.harnix/                    项目目录（Harnix 的；进 git 的是下面这些）
  governance/xforge.yaml    开哪几条基线、检视点、三条线的模型、工作包能选的 verify 菜单（以及按人计票的宿主里确认要不要职责分离）；运行启动时钉住
  governance/constitution.yaml  项目原则：设计站逐条对照、检视站逐条答
  governance/verify.sh      项目的验证：实施站、验证站的门禁跑它
harnix/                     制品目录（Harnix 缺省叫 harnix/；应用另配了，下面就在那个目录里）
  xforge/specs/textkit.md   规格基线（进 git，只有归档写）
  xforge/interfaces/textkit.yaml  接口基线（进 git，只有归档写）
  xforge/archive/           每次变更的归档（进 git）
  xreport/archive/          每份提交报告的归档（进 git）
  runs/<运行>/              运行中的目录（不进 git）
src/  tests/                被改的代码与单测
tests_blackbox/             黑盒测试（verify 菜单的 blackbox；两路开发的测试线写在这里）
```

这个项目与流程库测试用的样例项目（`crates/flow/tests/fixtures/xforge-textkit/`，那里项目目录叫 `.proj`、制品目录叫 `xforge`）
是同一份，`tests/xforge-example.mjs` 查两边一致：改一边就改另一边。
