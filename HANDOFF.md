# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态；做过什么看 `ROADMAP.md`「做完的」、`docs/decisions/` 和 git。

## 现在（2026-12-03）

- **在做 2.0.0**（Peck 并进 Pith、引擎合成 agent-engine；站主定的全在 `docs/decisions/0053`，第 2–10 期的开发方案在 `0055`，分期表在 `ROADMAP.md`）。**第 2 期（项目和初始化）做完、提交了**；第 3 期（交接）没开始，等你说「进入下一期」。正式版还是 **1.3.5**（2.0.0 第 4 期做完才装）。
- **引擎**：钉 agent-engine 的 tag **`v1.0.1`**（`src-tauri/Cargo.toml`、`crates/concept-engine/Cargo.toml` 都是 `git = "https://github.com/elenskye/agent-engine", tag = "v1.0.1"`）；装着的 `engine` 是 1.0.1。Pomelo 也钉了同一个 tag、1.3.0 正式版已装（它的 `HANDOFF.md`）。
- **路径**：仓库在 `~/Documents/Forge/pith`；`Studio/` 是 Agent 的常用工作区（正式版的项目默认放这里），`Sandbox/` 放测试材料，API Key 在 `~/Documents/Sandbox/personal-api-key/`（每家一个文件）。脚本找旁边的仓库都用相对路径。
- **你 12-03 说的已办**：两条「Peck API」钥匙串条目你删了；`~/.claude/settings.json` 第 64 行的信任说明改成 `…/Documents/Forge/pomelo`（改前备份在会话临时目录，JSON 核过）。

## 第 2 期留下的样子

做法在 `docs/architecture.md`「项目」、表在 `docs/schema.md`（0020）、站主能做什么在 `docs/requirements.md`。接手要知道的：

- **`src-tauri/src/project/`**：`store`（两张表、对话属于哪个项目）、`roots`（文件夹的规矩）、`init`（模板 → 骨架）、`context`（项目层提示、环境、`/init` 的指示）、`commands`（十个 `project_*`）。`chat_start` 多了 `project`、`command`，`chat_send` 多了 `command`；对话和摘要带 `project`（项目 uid）。
- **模板**：`src-tauri/defaults/init/{code,work,research}/`，`build.rs` 编进 App；加一种类型 = 加一个文件夹（`kind.json` + `CLAUDE.md`、`HANDOFF.md`、`ROADMAP.md`，别的文件照抄）。
- **工具 `project_init`**（基础插件，排在 `kb_search` 前面）只在还没有项目的对话里给；项目里的对话系统提示多第三块（项目名、文件夹、主文件夹的 `CLAUDE.md`），每句前面的那一行多环境（git、暂存箱、文件夹不在了）。
- **界面**：设置第二页「项目」（`settings/ProjectSettings.tsx`）；对话历史有项目时按项目分组；输入框 `/` 单子多「命令 › /init」，项目里的对话有项目的小标签、没有 `/init`；文件夹不在了的项目在左栏、设置、小标签上是划掉的虚字。`?mock` 里三个项目（一个写了骨架、一个只挂上、一个文件夹不在了），`/init` 也能走一遍（`dev/mockProject.ts`、`mockChat.ts`）。
- **我定的**（`0055` 没写死的地方）：
  - 模板用 `build.rs` 编进来，不加依赖；`kind.json` 多一个 `order` 定类型的先后。
  - 「项目」放在设置第二页（角色后面），不放最后。
  - 开发版和测试的默认位置是 `<数据目录>/Studio`（开发版即 `~/Pith Dev/Studio`）；数据目录里只有 `Studio/<x>` 能当项目文件夹，`~/Pith`、`~/Pith Dev` 本身也拒。
  - `.pith/project.json` 的 `uid` 对得上一个项目：认回来（换主文件夹、名字不变）；记录删了、文件夹又挂回来：沿用原来的 `uid`、记成「写过骨架」。
  - `/init` 是 `chat_start` / `chat_send` 的 `command` 参数，在这一句前面加一段固定的指示，动手的是工具；设置里新建不经模型、用模板的默认回答。
  - 左栏的项目按最近一段对话排，没有对话的项目也列一个组头；一共最多 60 段对话。设置里新建不选文件夹就是「默认位置/短名」。

## 第 1 期留下的样子

细节在 `0053`（计划）、`0054`（审核和补修）、`docs/architecture.md`「引擎」。接手要知道的：

- **清场**：Peck.app、它的数据、四家 CLI、残留的缓存都进了废纸篓（没清空）；`../personal-cli-studio` 只剩 `peck/` 源码，第 9 期整个删（删之前给你看清单）。gcloud 在本仓库根 `gcloud/`（不进 Git），`~/.zshrc` 第 66 行的 PATH 指这里。
- **对话里的引擎工具是运行时读的**（`src-tauri/src/engines.rs`）：第一次要用时读 `engine tools`，调用时起 `engine call`；重装 `engine`、重开 Pith 就有新工具。只给不改文件的；整个 `web` 引擎不给（联网插件自己管快照）；花钱的只给 `pdf_mathpix`（先报价、按月上限拦）；模型写 `PDF-12`、`FILE-3`，Pith 换成真实路径、只让引擎读这几份。清单没读成不记死（10 秒后再试），一次调用最长 10 分钟；`engine` 不在时系统提示不提它的工具。
- **程序自己调的**（阅读器、入库、抓取、页图）照旧编进 App：engine-core、engine-pdf（pdfium、fake）、engine-web（render）、engine-txt；`Cargo.lock` 里引擎各只有一份。
- **阅读器套件是 Pith 自己的一份**：`src/vendor/engine-pdf-web/`（源码在 `source/`），`scripts/engine-web.sh` 核对 `SHA256SUMS`，改了源码跑 `--build`。
- **设置 › API 接口 › 其他**最后一行「engine」：圆点、版本 · 工具数。
- **两张架构图**（云端，私有）：[agent-engine](https://claude.ai/artifact/XhuK2RpQ5fzCxeYzWjVtf5)、[Pith 2.0.0 完全体](https://claude.ai/artifact/ViJ2Y5V68JRkYhrjoZiC5M)；源文件 `docs/diagrams/`（要改直接改 HTML）。

## 测试

- `pnpm check` 全过（2026-12-03 第 2 期收尾）：Pith 主包 Rust 442 个过、38 个默认忽略（第 1 期 428 个）；前端类型检查、30 + 29 个前端测试。
- 新的测试（`src-tauri/src/project/`）：三种类型在空文件夹各建一次、骨架逐个文件核对（软链接指对、只有 Code 有 `.git`、没有 `README.md`、占位符换完）；有东西的文件夹建前建后整棵树一样（含 `.pith/`）；只有 `.DS_Store` 算空；套着、家目录、数据目录、`~/Zotero`、`/`、挂的文件夹都拒，被拒的一个文件没写；`.pith` 认回挪了地方的文件夹；删项目对话和文件夹都在；第四种类型只加一个文件夹；项目层提示和环境；`/init` 用开发版的模拟模型走完整一遍（问题卡 → 回答 → `project_init` → 骨架在默认位置、对话属于它；项目里没有这个工具）。
- 升级测试：v19 的样本库（`fixtures/library-v19.json`，0020 之前用当时的代码冻结的）升到 20；整库导出、恢复的样本库带上一个项目、挂的文件夹、属于它的对话。
- `?mock` 里看过：左栏按项目分组和「没有项目的」、组头「＋」开新对话（小标签、没有 `/init`）、`/init` 问题卡 → 起项目、设置 › 项目（新建、挂文件夹、只读 / 能改、套着的提示、移除）。
- **审核清单自查**（`0055` 第 2 期）：
  - 有东西的文件夹里没有多出任何文件（含 `.pith/`）：测试比整棵树（含藏起来的），过。
  - 骨架和 `0053` 那一行逐项一致；没有 `README.md`；只有 Code 类有 `.git`：测试逐项列出，过（多出的 `.claude/`、`.agents/` 是放两条 `skills` 软链接的文件夹，`.gitignore` 只在 Code 类）。
  - 加一种类型只加文件夹：测试里复制三种、加一个临时的 `design`（带 `docs/brief.md`），读出四种、建出来对；另在 `defaults/init/` 真放了一个 `design`（`kind.json` + 三个文件）编一次：编进来的读出 code、work、research、design 四种，删掉再编回到三种。
  - 开发版和测试没有在 `~/Documents/Studio/` 里写过东西：默认位置在数据目录下，`/init` 的测试断言了；收尾时看过 `~/Documents/Studio`，今天没有改动。
  - 界面没有说明文字；新建一步做完：设置里一个表单（文件夹、名字、短名、类型）点「建好」；提示只有结果一句（「骨架摆好了」「挂上了，一个文件没加」）和移除确认。
- 没做的：没在 Tauri 开发版窗口里点一遍（只在 `?mock` 和测试里）；没用真模型跑 `/init`（第 10 期真实验收）。

## 等你

1. **推送**（先后不要紧，tag 都已推）：Pith `main`（`v2.0.0: pin agent-engine v1.0.1`、`v2.0.0: phase 2, projects and init`、`v2.0.0: handoff`）、Pomelo `main`（`v1.3.0: pin agent-engine v1.0.1`、`v1.3.0: handoff`）、agent-engine `main`（`v1.0.1: handoff`，只改交接）。网站 `AGENTS.md` 改了一行路径、没提交，你在 Pomelo 里提交。
2. **废纸篓**看一眼再清空：`personal-engine-studio-2026-12-02`（11 GB；它的决策记录和问卷抄在 agent-engine 的 `local/history/`）、`peck-cleanup-2026-12-02`（14 GB）、12-02 挪进去的四个 Peck 残留文件夹。
3. `~/.codex/config.toml` 里 26 处 Peck 项目的信任记录（没动，是 Codex 自己的配置）。
4. **看一遍没有说明文字的界面**（1.3.5）：哪里删多了直接说，照 `0052` 改。
5. `ROADMAP.md`「用户验收清单」：2.0.0-2 三条（第 4 期装了正式版再看）、2.0.0-1 两条，以前的照旧。
6. GitHub 上的旧引擎仓库验收完你来删。

## 已知的、没做的

- **第 1 期审核记下没修的**（`0054`「没修、记下的」）：`pdf/tools.rs` 里只剩测试在用的 `parse_file_id` 和 `library_pdf` 的负数分支；`engines::resolve` 认任何文献库 PDF、任何知识库的文件，不限这段对话勾的库（第 2 期没动，第 4 期做只读层时收紧）；阅读器套件 `source/tests/` 没人跑。
- **第 2 期没做的**：项目的「预设」（`projects.preset`）存着、界面没摆（第 5 期以后用到再摆）；「提议交接」开关存着，第 3 期才有人读；挂的文件夹「能改」现在只是记着（第 6 期项目工具才真的写）。项目里的对话还没有读写文件的工具，系统提示里写明了。
- **1.3.5 审查没修的**：整库导出不含知识库的本机文件、网页快照、调查和概念研究的来源文件（下面原来就记着）；点停时连接要等下一行才断（费用按时长补估了）。段落块的编号（`passages` 没有 AUTOINCREMENT）删了最新的材料后会被下一份重用，存着的引用会指到新字上（要重建表，放 2.0 前）。
- 审查里记下没改的小事：在对话里删调查、概念研究的那一次，对话还指着它；⌘K 的搜索结果只在导入后刷新；引擎账本坏行会被跳过（Tavily、Mathpix 的钱可能少算）；记账写不进时回答被丢掉。

- **Gemini 4 的 long decode 没接**（输出到 1,048,576 要换成 Interactions API，`0048`）；Vertex 上的价没另核，照 Google 的。
- **1.3.4**：Meta、阶跃、Kimi 没在真接口上跑过；Qwen4-Max 的缓存读价官网只在控制台里写，先按「九成五折扣」填了 ¥0.5，你在控制台看到准的数改一下；Kimi 的最大输出先填 256K（官方能到 1M）；阿里云的显式缓存没用；DeepSeek 闲时半价照高峰记。网关读流没有「多久没字就断」的超时：Gemini 挂着不回时要点停。
- 方案 `pith` 的 `DESIGN.md` 还写设置「八页」（现在十一页），下次在 Atelier 改、发版再同步。
- DeepSeek 的文档没写思考算不算在 `max_tokens` 里，照以前的认法算在里面。
- **引擎下一版**：知网 ⑩ 以上的圈码脚注（「瑏瑤」）；`selectionBox().client` 交回最后一行的位置。
- 存进知识库的本机文件和图（`数据目录/kb/files/`）不进整库导出：换电脑恢复以后「打开原文件」开原来的路径，`txt_*` 读不了、图不显示。
- 本机 PDF 在阅读器里不存读到哪；导入文献库以后原文件又改了，文献库里那份不换。
- 文件夹里每本 EPUB 各做一份「导入前」备份（只留最近 3 份）；「改过没有」按大小和修改时间看；一次最多 5000 份、16 层。
- 网上的图（Markdown 里写网址的、存下的网页里的）种的时候不下载；种网址时整页最多 24 张；EPUB 只认 `<img>`。
- 网页文献页和本机 PDF 是同一篇、都没有 DOI 时，文献库里是两条（「可能重复」会列）。PubMed 这类挡脚本的站拿不到文献信息。
- 块的第一段改了、在开头插了一段：那一块换新编号，以前引用它的编号点不开。
- Tavily 的钱记在引擎账本里：「这段对话花了多少」里没有（每次约 $0.008），月合计里有。
- 「出现过的网址」进程里记着：App 重开以后，以前搜到、没取回过的网址要再搜一次。
- 事实调查、概念研究照旧不渲染脚本页（取正文要和旧结果逐字一样）。
- 本机识别对差的扫描件错字多（系统 Vision 的上限），要准的页用 Mathpix；Gemini 3.8 Flash 不稳（挂着不回、503）。
- 跨页选字时文字顺序和看到的不一样的页（知网页眉页脚），高亮会带上夹在中间的几行。
- 不在 1.3.0：文献库表格没虚拟滚动；子代理只有「读」一种。

## 下一轮

1. **你说「进入下一期」**：2.0.0 第 3 期（交接：`/handoff`、`/takeover`）。照 `docs/decisions/0055` 做（先读它的「一、给实施会话的规矩」和「三、跨期的结构」）；站主 12-03 定：由另一个会话（Opus）实施，全部做完由审核会话照 `0055`「六、审核」审。
