# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态；做过什么看 `ROADMAP.md`「做完的」、`docs/decisions/` 和 git。

## 现在（2026-12-03）

- **在做 2.0.0**：站主定的在 `docs/decisions/0053`，第 2–10 期的开发方案在 `0055`，分期表和验收清单在 `ROADMAP.md`。**第 4 期（知识库只读层和暂存箱）做完、提交了，正式版装上了**（App 和 `~/.local/bin/pith`，2.0.0 第 4 期的样子）；第 5 期（技能格式和 ASK 卡）没开始，等你说「进入下一期」。
- **引擎**：钉 agent-engine 的 tag **`v1.0.1`**（`src-tauri/Cargo.toml`、`crates/concept-engine/Cargo.toml`）；装着的 `engine` 是 1.0.1。Pomelo 钉同一个 tag，1.3.0 正式版已装。
- **路径**：仓库在 `~/Documents/Forge/pith`；`~/Documents/Studio/` 是正式版项目的默认位置（开发、测试不碰，用 `<数据目录>/Studio`）；测试材料在 `~/Documents/Sandbox/`，API Key 在 `~/Documents/Sandbox/personal-api-key/`。

## 2.0.0 已经有的（接手先读）

做法在 `docs/architecture.md`「项目」「命令行 `pith`」「引擎」，表在 `docs/schema.md`（0020–0022），站主能做什么在 `docs/requirements.md`。

- **项目**（第 2 期，`src-tauri/src/project/`）：`store`、`roots`（文件夹的规矩）、`init`（模板 → 骨架；空文件夹才写，有东西的只挂上）、`context`（项目层提示、环境、斜杠命令的指示）、`commands`（`project_*`）。模板在 `src-tauri/defaults/init/<类型>/`，加一种类型 = 加一个文件夹。界面：设置第二页「项目」、左栏按项目分组、输入框的项目小标签。
- **交接**（第 3 期）：
  - `read.rs`：项目里的对话有「项目」插件的 `list_directory`、`read_file`、`find_files`、`search_text`；路径先走到真身，走不出项目的文件夹（`..`、绝对路径、软链接都拒）。`Files` 记下这一回读过的文件（大小、SHA-256）。
  - `handoff.rs`：`handoff_write` 写 `tasks/<三位编号>-<短名>/TASK.md`（模板 `defaults/handoff/TASK.md`）、换 `HANDOFF.md`（这一回读过、没变才换）；`takeover_read` 读报告、Git、交接单，`REPORT.md` 种进知识库。
  - 八条规矩只有一份 `defaults/handoff/RULES.md`：三种模板的 `CLAUDE.md` 用 `{{rules}}`，挂上项目的交接单直接写进去。
  - 引擎工具的 `file` 在项目里能写项目内的路径；`FILE-n` 只认这段对话勾的库和项目引用的库（勾的是空 = 全部）。
  - 界面：`/` 单子「命令」里有 `/handoff 交出去`、`/takeover 接回来`（`/init` 只在项目外）；回答下面的交接单卡（`Reply.tsx` 的 `TaskCard`）；新命令 `project_reveal`。`?mock` 里两条都能走一遍。
- **知识库只读层和暂存箱**（第 4 期）：
  - `passages` 重建成 AUTOINCREMENT（migration `0022`），段落编号永不重用；`kb_images.passage_id` 先存再写回。
  - 命令行 `pith`（`src-tauri/src/cli/`，Cargo 里的 bin 叫 `pith-cli`）：只读打开库、只看项目引用的库、本机向量服务开着才按意思找。`kb list/find/read/file`、`lib cite`、`inbox add`、`skill`；`--json`。用法只有一份 `src-tauri/defaults/skills/pith/SKILL.md`：骨架里写 `skills/pith/SKILL.md`，以前起的项目下次 `/handoff` 补上，挂上的项目写进交接单。
  - 暂存箱 `project/inbox.rs`：`inbox_list`、`inbox_plant` 两个项目工具、`/organize`、输入框上的小标记（`project_inbox`）；种了的连来源挪到 `inbox/organized/<日期>/`。
  - 知识库面板里 `[P123]` 能点（`kb_passage_where`，`src/kb/refs.ts` 切字）。
  - 顺手修的第 3 期漏洞：`/takeover` 种 `REPORT.md` 时没存那一份（`kb file`、`FILE-n` 读不到），补上了。
- **引擎**（第 1 期，`src-tauri/src/engines.rs`）：对话里的引擎工具运行时读 `engine tools`、调 `engine call`，重装 `engine` 不用改 Pith；程序自己调的（阅读器、入库、抓取）照旧编进来。阅读器套件是 Pith 自己的一份（`src/vendor/engine-pdf-web/`）。
- **两张架构图**（云端，私有）：[agent-engine](https://claude.ai/artifact/XhuK2RpQ5fzCxeYzWjVtf5)、[Pith 2.0.0 完全体](https://claude.ai/artifact/ViJ2Y5V68JRkYhrjoZiC5M)；源文件 `docs/diagrams/`。

### 第 4 期我定的（`0055` 没写死的地方）

- 你答的：项目没勾库 `pith kb find` 什么都查不到、说去设置里勾；`/organize` 这一期不补题录；`kb file` 没有原件给带编号的整份 `.md`；做完就装。
- `pith` 的数据目录照 `paths.rs`：正式版读 `~/Pith`，`pnpm cli:install` 装的调试版读 `~/Pith Dev`（再 `pnpm app:install` 换回正式版）。退出码：不在项目里 2，用法错 64，别的错 1。
- 范围：项目引用的、还在的库；对照译文也只给范围里的。`--kb` 按库名（也认 uid）。`search.db` 还没有知识库索引时在内存里临时建（只读不能写回）。
- `inbox add`：只收 Pith 认得的格式、要写 `--source`；一样的内容不再放；同名不同内容改名「x (2).md」；项目引用的库里已经有的不放、说在哪；只在没引用的库里有的照常放（不说那个库）。写来源的 `.md` 是「来源：」「备注：」「放进来：」三行（UTC）。
- `kb file`：克隆名 `M12-<原文件名>`，克隆完去掉只读；内容一样的再拿一次是同一份，不一样的加「-2」。`lib cite --format text` 是简单的一行（作者. 年. 题名. 出处. DOI），正经的格式要前端的排版器。
- `/organize`：库按名字认，空的或「暂存箱」进暂存箱库（删了重建）；已经在库里的内容照样种（只多放进一个库）；收不了的格式留在 `inbox/`。挪进 `organized/` 的日期用 UTC。
- 输入框的小标记：lucide 的 `Inbox` 图标顶着（方案 `pith` 里还没有这一个，见「等你」），5 秒取一次数。

## 测试

- `pnpm check` 全过（2026-12-03 第 4 期收尾）：Pith 主包 Rust 462 个过、38 个默认忽略（第 3 期 455 个）；前端类型检查、31 + 29 个前端测试。
- 第 4 期新的测试：
  - `cli/tests.rs`（临时数据目录，Pith 的连接一直开着）：项目里、项目外（退出码 2）、挂上的项目、没勾库的项目；`list`、`find`、`read`（段和材料）、`file`（克隆、路径不露、再拿一次同一份）、`cite`、`inbox add`（去重、改名、库里已有的说在哪）；没引用的库四条命令都拿不到；只有向量在、服务开着才按意思找；每条命令跑完数据目录逐个文件比摘要（`-wal`、`-shm` 除外）。
  - `transfer/tests.rs`：v21 样本库（`fixtures/library-v21.json`，0022 之前冻结的）升到 22，段落编号、内容、图的 `passage_id` 原样；表是 AUTOINCREMENT、STRICT，索引在、临时表没留下；旧的 `kb::cite` 前后一样、`kb_passage_where` 认得；删掉最新的材料再加，新编号比旧的最大值大。
  - `project/tests.rs`：骨架有 `skills/pith/SKILL.md`；`/handoff` 给以前的项目补上、不重写；挂上项目的交接单有 `pith` 用法和「跑 `pith skill` 看全部用法」；模拟模型走完 `/organize`（列、按库名种、拿不准的进暂存箱、收不了的留着、挪进 `organized/<日期>/`、`kb_files.path` 跟着改、一样的内容只一份）。`inbox.rs` 的单元测试：来源 `.md` 不算一份。
  - 前端 `src/kb/refs.test.ts`：`[P123]`、`[P1, P2]` 切出来，别的方括号不动。
- `?mock` 里看过：项目里输入框上的暂存箱标记（3），点了填 `/organize`；回答种了 3 份（两份进《国富论》、一份进暂存箱），标记消失。`[P]` 点开走的是单元测试和代码，浏览器预览窗被藏起来没点成。
- **审核清单自查**（`0055` 第 4 期）：
  - `pith` 跑任何命令以后数据目录里没有文件被改：库用 `?mode=ro` 只读打开、再加 `query_only`；`search.db` 也只读挂，缺知识库索引时在内存里建；测试每条命令前后比全部文件的摘要（`-wal`、`-shm` 除外）；过。
  - 项目没引用的库 `find`、`read`、`file`、`cite` 都拿不到：范围只取项目引用的、还在的库，测试对私人库四条命令都试；过。
  - 外面的 Agent 拿不到花钱的路：`pith` 里没有密钥、不联网，本机模型用 `passive()`——没开着不启动，只在 `127.0.0.1` 上已经开着时用；没有调付费接口的代码路径；过。
  - 编号重建有升级测试，旧引用还点得开：上面的 v21 → v22 测试（`cites` 前后一样、`passage_where` 认得）；过。
  - 正式版装上、`~/.local/bin/pith` 是这一版：见下一条。
- 正式版：`pnpm app:install` 装了 App 和 `~/.local/bin/pith`；`pith --version` 是 2.0.0，和 `target/release/pith-cli` 的摘要一样；在 `/tmp` 跑 `pith kb list` 说「Pith 的库还是旧版的：先开一次新版 Pith，让它升级。」（`~/Pith` 还是 21 版，开一次正式版升到 22 后就能用；我没开，不碰正式数据）。
- 没做的：没在 Tauri 开发版窗口里点一遍（只在 `?mock` 和测试里）；没在真的 Claude Code 里用 `pith`（你验收时试，`ROADMAP.md` 写了怎么试）。

## 等你

1. **开一次正式版 Pith**（升到 22 版，启动时先备份），之后 `pith` 才能读 `~/Pith`。
2. **推送**：Pith `main`（这一期的 `v2.0.0: phase 4, kb read-only cli and inbox`、`v2.0.0: phase 4, handoff`）。agent-engine 这一期没改。
3. **新图标**：输入框上暂存箱的小标记先用 lucide 的 `Inbox` 顶着；要在 Atelier 的方案 `pith` 里画一个，画好我换上（待定）。
4. **废纸篓**看一眼再清空：`personal-engine-studio-2026-12-02`（11 GB）、`peck-cleanup-2026-12-02`（14 GB）、12-02 挪进去的四个 Peck 残留文件夹。
5. `~/.codex/config.toml` 里 26 处 Peck 项目的信任记录（没动，是 Codex 自己的配置）。
6. `ROADMAP.md`「用户验收清单」：2.0.0-4 四条（正式版上试）、2.0.0-3 三条、2.0.0-2 三条、2.0.0-1 两条、1.3.5 两条，以前的照旧。
7. GitHub 上的旧引擎仓库验收完你来删。

## 已知的、没做的

- **2.0.0 留到后面几期的**：项目的「预设」存着、界面没摆（第 7 期）；挂的文件夹「能改」只是记着、项目里还不能改文件（第 6 期）；`/organize` 不补题录（要调模型，留到有花钱卡的那一期）；`pdf/tools.rs` 里只剩测试在用的 `parse_file_id` 和 `library_pdf` 的负数分支、阅读器套件 `source/tests/` 没人跑（第 9 期收口）。
- **`pith`**：只读打开的库，Pith 正在写的那一下读到的是写之前的；向量服务没开着就只按词找（不替它启动）；`lib cite --format text` 是简单的一行，正经的格式要 App 里的排版器。
- **整库导出不含**知识库的本机文件和图（`数据目录/kb/files/`）、网页快照、调查和概念研究的来源文件：换电脑恢复以后「打开原文件」开原来的路径，`txt_*` 读不了、图不显示；`pith kb file` 也拿不到。
- **钱和账**：引擎账本坏行会被跳过（Tavily、Mathpix 的钱可能少算）；记账写不进时回答被丢掉；点停时连接要等下一行才断（按时长补估）；Tavily 的钱不进「这段对话花了多少」，月合计里有。
- **模型和接口**：Gemini 4 的 long decode 没接（`0048`）、挂着不回时要点停；Meta、阶跃、Kimi 没在真接口上跑过；Qwen4-Max 缓存读价先填 ¥0.5、Kimi 最大输出先填 256K、DeepSeek 闲时半价照高峰记、思考算在 `max_tokens` 里。
- **小事**：在对话里删调查、概念研究的那一次，对话还指着它；⌘K 的搜索结果只在导入后刷新；`pith` 方案的 `DESIGN.md` 还写设置「八页」（下次在 Atelier 改）；「出现过的网址」App 重开就忘；网页文献页和本机 PDF 是同一篇、都没有 DOI 时文献库里是两条（「可能重复」会列）；文献库表格没虚拟滚动。
- **读文件和知识库**：本机 PDF 不存读到哪、导入以后原文件改了文献库里那份不换；块的第一段改了那一块换新编号；EPUB 只认 `<img>`、网上的图种的时候不下载（整页最多 24 张）；跨页选字遇到知网页眉页脚高亮会带上夹在中间的几行；本机识别对差的扫描件错字多。
- **引擎下一版**：知网 ⑩ 以上的圈码脚注；`selectionBox().client` 交回最后一行的位置。

## 下一轮

1. **你说「进入下一期」**：2.0.0 第 5 期（技能格式和 ASK 卡）。照 `0055` 第 5 期做，开工前把标 **ASK** 的问你。
