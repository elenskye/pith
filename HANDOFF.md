# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态；做过什么看 `ROADMAP.md`「做完的」、`docs/decisions/` 和 git。

## 现在（2026-12-03）

- **在做 2.0.0**：站主定的在 `docs/decisions/0053`，第 2–10 期的开发方案在 `0055`，分期表和验收清单在 `ROADMAP.md`。**第 3 期（交接）做完、提交了**；第 4 期（知识库只读层和暂存箱，装正式版）没开始，等你说「进入下一期」。正式版还是 **1.3.5**。
- **引擎**：钉 agent-engine 的 tag **`v1.0.1`**（`src-tauri/Cargo.toml`、`crates/concept-engine/Cargo.toml`）；装着的 `engine` 是 1.0.1。Pomelo 钉同一个 tag，1.3.0 正式版已装。
- **路径**：仓库在 `~/Documents/Forge/pith`；`~/Documents/Studio/` 是正式版项目的默认位置（开发、测试不碰，用 `<数据目录>/Studio`）；测试材料在 `~/Documents/Sandbox/`，API Key 在 `~/Documents/Sandbox/personal-api-key/`。

## 2.0.0 已经有的（接手先读）

做法在 `docs/architecture.md`「项目」「引擎」，表在 `docs/schema.md`（0020、0021），站主能做什么在 `docs/requirements.md`。

- **项目**（第 2 期，`src-tauri/src/project/`）：`store`、`roots`（文件夹的规矩）、`init`（模板 → 骨架；空文件夹才写，有东西的只挂上）、`context`（项目层提示、环境、斜杠命令的指示）、`commands`（`project_*`）。模板在 `src-tauri/defaults/init/<类型>/`，加一种类型 = 加一个文件夹。界面：设置第二页「项目」、左栏按项目分组、输入框的项目小标签。
- **交接**（第 3 期）：
  - `read.rs`：项目里的对话有「项目」插件的 `list_directory`、`read_file`、`find_files`、`search_text`；路径先走到真身，走不出项目的文件夹（`..`、绝对路径、软链接都拒）。`Files` 记下这一回读过的文件（大小、SHA-256）。
  - `handoff.rs`：`handoff_write` 写 `tasks/<三位编号>-<短名>/TASK.md`（模板 `defaults/handoff/TASK.md`）、换 `HANDOFF.md`（这一回读过、没变才换）；`takeover_read` 读报告、Git、交接单，`REPORT.md` 种进知识库。
  - 八条规矩只有一份 `defaults/handoff/RULES.md`：三种模板的 `CLAUDE.md` 用 `{{rules}}`，挂上项目的交接单直接写进去。
  - 引擎工具的 `file` 在项目里能写项目内的路径；`FILE-n` 只认这段对话勾的库和项目引用的库（勾的是空 = 全部）。
  - 界面：`/` 单子「命令」里有 `/handoff 交出去`、`/takeover 接回来`（`/init` 只在项目外）；回答下面的交接单卡（`Reply.tsx` 的 `TaskCard`）；新命令 `project_reveal`。`?mock` 里两条都能走一遍。
- **引擎**（第 1 期，`src-tauri/src/engines.rs`）：对话里的引擎工具运行时读 `engine tools`、调 `engine call`，重装 `engine` 不用改 Pith；程序自己调的（阅读器、入库、抓取）照旧编进来。阅读器套件是 Pith 自己的一份（`src/vendor/engine-pdf-web/`）。
- **两张架构图**（云端，私有）：[agent-engine](https://claude.ai/artifact/XhuK2RpQ5fzCxeYzWjVtf5)、[Pith 2.0.0 完全体](https://claude.ai/artifact/ViJ2Y5V68JRkYhrjoZiC5M)；源文件 `docs/diagrams/`。

### 第 3 期我定的（`0055` 没写死的地方）

- 「这一回读过」= 这一次回答里 `read_file` 读过；`handoff_write` 刚写过的也算读过（同一回能接着再交一张）。`HANDOFF.md` 是指到项目外的软链接：拒；`handoff` 抄了 `read_file` 的行号：拒。
- 编号取库里记的和 `tasks/` 下已有文件夹（`007-…`）的最大值加一；短名从标题猜，猜不出（中文标题）用 `task`。
- 写过骨架的项目 `HANDOFF.md` 被删了：交接时给了新全文就建；挂上的项目没有就不建（交接单里写「不用建」）。
- 接回：没有 `REPORT.md` 不算接回（下次 `/takeover` 还是这张）；报告进项目引用的第一个还在的库，没有就进暂存箱，暂存箱删了就重建（`kb::store::inbox_ensure`）。产出只认交接单文件夹里 `TASK.md`、`REPORT.md` 以外的文件，「种进来」进报告那个库。没有 Git 的项目列交出去以后改过的文件（按秒，最多 50 个）。
- 子代理没有项目工具；`/handoff`、`/takeover` 在项目外也在 `/` 单子里（选了 Pith 说不在项目里、提议 `/init`）。
- 「提议交接」开着：系统提示要求改文件、跑命令、很久的活先出问题卡提议交出去；关着：说清楚怎么做、等站主说交接。第 6 期有了改文件的工具后改成只提议重活。
- 交接单里给外面 Agent 的 `pith` 用法留了位置（`handoff.rs` 的 `extra`），第 4 期补。

## 测试

- `pnpm check` 全过（2026-12-03 第 3 期收尾）：Pith 主包 Rust 455 个过、38 个默认忽略（第 2 期 442 个）；前端类型检查、30 + 29 个前端测试。
- 第 3 期新的测试：
  - `project/read.rs`：项目外的绝对路径、`..`、跟着软链接出去的文件和文件夹、`/etc/hosts`、`~/.zshrc`，读、列、找、搜都拒；遍历碰不到软链接后面的字；分页、二进制、守 `.gitignore`；搜字的三种模式、正则、上下文、翻页（照 Peck 的两个测试改写）。
  - `project/tests.rs`：
    - 八条规矩在三种模板里；交接单编号接着排（含手建的 `007-…`）；没读过、读过以后变了、新的一回都拒，被拒时一个文件没写。
    - 挂上的项目整棵树只多 `tasks/…`，有 `HANDOFF.md` 才更新。
    - 有 Git 的项目接回（提交、`--stat`、没提交的、产出、报告种进暂存箱，再接两次是「same」「updated」、库里只有一份）；没 Git 的项目列改过的文件、进项目引用的库。
    - 引擎路径只认项目里的；`FILE-n` 按勾的库收紧；「项目」工具只在项目里、排在固定工具后面、子代理没有；提议交接那一句跟着开关。
    - 模拟模型走完 `/handoff` → 写报告 → `/takeover`。
  - 升级测试：v20 的样本库（`fixtures/library-v20.json`，0021 之前冻结的）升到 21；整库导出、恢复的样本库带一张交接单。
- `?mock` 里看过：项目里 `/` 单子有 `/handoff`、`/takeover`、没有 `/init`；交出去的卡（001、标题、路径、复制路径、在访达里显示）；接回来的卡（报告进了哪个库、两个产出，「种进来」后变「知识库里」）。
- **审核清单自查**（`0055` 第 3 期）：
  - `TASK.md` 五项齐全、没有对话摘要：交接单只由五项参数拼成，测试逐节核对、断言没有「对话」二字；过。八条规矩在三种模板和挂上项目的交接单里：测试逐条核对，过。
  - Pith 没有启动任何 CLI、没读 CLI 的会话记录：`project/`、`harness/`、`chat/` 里只起 `git`（`rev-parse`、`log`、`diff --stat`、`status --porcelain`，都带 `GIT_OPTIONAL_LOCKS=0`）；全仓库没有读 `.claude/projects`、`.codex` 的代码；过。
  - 只读工具读不出项目外的一个字节：上面的测试（软链接、`..`、绝对路径、`~`），引擎路径同样测了；过。
  - 挂上的项目只多 `tasks/` 下的东西（和已有 `HANDOFF.md` 的更新）：测试比整棵树，过。
  - 开发和测试没写 `~/Documents/Studio/`：收尾时看过，今天没有改动。
- 没做的：没在 Tauri 开发版窗口里点一遍（只在 `?mock` 和测试里）；没用真模型跑 `/handoff`、`/takeover`，也没真交给 Claude Code（第 10 期真实验收）。

## 等你

1. **推送**：Pith `main`（`v2.0.0: pin agent-engine v1.0.1`、`v2.0.0: phase 2, projects and init`、`v2.0.0: handoff`，和这一期的两笔）；agent-engine `main`（`v1.0.1: handoff`，只改交接）。Pomelo、网站都推过了。
2. **废纸篓**看一眼再清空：`personal-engine-studio-2026-12-02`（11 GB）、`peck-cleanup-2026-12-02`（14 GB）、12-02 挪进去的四个 Peck 残留文件夹。
3. `~/.codex/config.toml` 里 26 处 Peck 项目的信任记录（没动，是 Codex 自己的配置）。
4. `ROADMAP.md`「用户验收清单」：2.0.0-3 三条、2.0.0-2 三条（第 4 期装了正式版再看）、2.0.0-1 两条、1.3.5 两条，以前的照旧。
5. GitHub 上的旧引擎仓库验收完你来删。

## 已知的、没做的

- **2.0.0 留到后面几期的**：段落块的编号会被重用（`passages` 没有 AUTOINCREMENT），第 4 期先修；项目的「预设」存着、界面没摆（第 7 期）；挂的文件夹「能改」只是记着、项目里还不能改文件（第 6 期）；`pdf/tools.rs` 里只剩测试在用的 `parse_file_id` 和 `library_pdf` 的负数分支、阅读器套件 `source/tests/` 没人跑（第 9 期收口）。
- **整库导出不含**知识库的本机文件和图（`数据目录/kb/files/`）、网页快照、调查和概念研究的来源文件：换电脑恢复以后「打开原文件」开原来的路径，`txt_*` 读不了、图不显示。
- **钱和账**：引擎账本坏行会被跳过（Tavily、Mathpix 的钱可能少算）；记账写不进时回答被丢掉；点停时连接要等下一行才断（按时长补估）；Tavily 的钱不进「这段对话花了多少」，月合计里有。
- **模型和接口**：Gemini 4 的 long decode 没接（`0048`）、挂着不回时要点停；Meta、阶跃、Kimi 没在真接口上跑过；Qwen4-Max 缓存读价先填 ¥0.5、Kimi 最大输出先填 256K、DeepSeek 闲时半价照高峰记、思考算在 `max_tokens` 里。
- **小事**：在对话里删调查、概念研究的那一次，对话还指着它；⌘K 的搜索结果只在导入后刷新；`pith` 方案的 `DESIGN.md` 还写设置「八页」（下次在 Atelier 改）；「出现过的网址」App 重开就忘；网页文献页和本机 PDF 是同一篇、都没有 DOI 时文献库里是两条（「可能重复」会列）；文献库表格没虚拟滚动。
- **读文件和知识库**：本机 PDF 不存读到哪、导入以后原文件改了文献库里那份不换；块的第一段改了那一块换新编号；EPUB 只认 `<img>`、网上的图种的时候不下载（整页最多 24 张）；跨页选字遇到知网页眉页脚高亮会带上夹在中间的几行；本机识别对差的扫描件错字多。
- **引擎下一版**：知网 ⑩ 以上的圈码脚注；`selectionBox().client` 交回最后一行的位置。

## 下一轮

1. **你说「进入下一期」**：2.0.0 第 4 期（知识库只读层和暂存箱，装正式版）。照 `0055` 做：先修段落块编号（migration 0022），再做 `pith` 命令（`src-tauri/src/bin/pith.rs`）、`inbox/`、`/organize`，交接单的 `pith` 用法补进 `handoff.rs` 留的位置；做完装正式版。
