# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态；做过什么看 `ROADMAP.md`「做完的」、`docs/decisions/` 和 git。

## 现在（2026-12-03）

- **在做 2.0.0**（Peck 并进 Pith、引擎合成 agent-engine；站主定的全在 `docs/decisions/0053`，第 2–10 期的开发方案在 `0055`，分期表在 `ROADMAP.md`）。**第 1 期（清场、接 agent-engine）和它的审核补修都做完、提交了**；第 2 期（项目和初始化）没开始，等你说「进入下一期」。正式版还是 **1.3.5**（2.0.0 第 4 期做完才装）。
- **引擎**：agent-engine **1.0.1**（`v1.0.1` 打在本机，等你推）；装着的 `engine` 是 1.0.1。Pith 钉的**还是本机路径**（`src-tauri/Cargo.toml`、`crates/concept-engine/Cargo.toml` 里 `path = "…/agent-engine/…"`），你推了以后换成钉 tag，见「下一轮」第 1 条。
- **路径**：仓库在 `~/Documents/Forge/pith`（以前 `~/Documents/GitHub/`）；`Studio/` 是 Agent 的常用工作区，`Sandbox/` 放测试材料，API Key 在 `~/Documents/Sandbox/personal-api-key/`（每家一个文件）。脚本找旁边的仓库都用相对路径。

## 第 1 期留下的样子

细节在 `0053`（计划）、`0054`（审核和补修）、`docs/architecture.md`「引擎」。接手要知道的：

- **清场**：Peck.app、它的数据、四家 CLI、残留的缓存都进了废纸篓（没清空）；`../personal-cli-studio` 只剩 `peck/` 源码，第 9 期整个删（删之前给你看清单）。gcloud 在本仓库根 `gcloud/`（不进 Git），`~/.zshrc` 第 66 行的 PATH 指这里。
- **对话里的引擎工具是运行时读的**（`src-tauri/src/engines.rs`）：第一次要用时读 `engine tools`，调用时起 `engine call`；重装 `engine`、重开 Pith 就有新工具。只给不改文件的；整个 `web` 引擎不给（联网插件自己管快照）；花钱的只给 `pdf_mathpix`（先报价、按月上限拦）；模型写 `PDF-12`、`FILE-3`，Pith 换成真实路径、只让引擎读这几份。清单没读成不记死（10 秒后再试），一次调用最长 10 分钟；`engine` 不在时系统提示不提它的工具。
- **程序自己调的**（阅读器、入库、抓取、页图）照旧编进 App：engine-core、engine-pdf（pdfium、fake）、engine-web（render）、engine-txt；`Cargo.lock` 里引擎各只有一份。
- **阅读器套件是 Pith 自己的一份**：`src/vendor/engine-pdf-web/`（源码在 `source/`），`scripts/engine-web.sh` 核对 `SHA256SUMS`，改了源码跑 `--build`。
- **设置 › API 接口 › 其他**最后一行「engine」：圆点、版本 · 工具数。
- **两张架构图**（云端，私有）：[agent-engine](https://claude.ai/artifact/XhuK2RpQ5fzCxeYzWjVtf5)、[Pith 2.0.0 完全体](https://claude.ai/artifact/ViJ2Y5V68JRkYhrjoZiC5M)；源文件 `docs/diagrams/`（要改直接改 HTML）。

## 测试

- `pnpm check` 全过（2026-12-03，装着的 `engine` 1.0.1）：Rust 639 个过、43 个默认忽略（Pith 主包 428 个过）；前端类型检查、30 + 29 个前端测试。
- 对话工具的测试真经装好的 `engine` 调（读页、找字、Mathpix 按月上限拦、只能读这次的文件）；没装、或装着的比编进来的旧就不过，不再悄悄跳过。
- 没做的：没用真模型跑一遍带引擎工具的对话（留到第 10 期真实验收）。

## 等你

1. **推送**，按这个顺序：agent-engine（`main` 和 `v1.0.1`）→ Pith `main` → Pomelo `main` → Atelier（`main` 和 `v1.0.4`）。网站 `AGENTS.md` 改了一行路径、没提交，你在 Pomelo 里提交。
2. **钥匙串**：两条「Peck API」自己删（「钥匙串访问」里搜 Peck）。想顺手清 Pith 的旧条目：搜 Pith，删 `api-keys` 以外的；不删也不碍事。
3. **废纸篓**看一眼再清空：`personal-engine-studio-2026-12-02`（11 GB；它的决策记录和问卷抄在 agent-engine 的 `local/history/`）、`peck-cleanup-2026-12-02`（14 GB）、12-02 挪进去的四个 Peck 残留文件夹。
4. **机器上别的工具里的旧路径**（没动，是那些工具自己的配置）：`~/.claude/settings.json` 第 64 行的信任说明还写 `…/Documents/GitHub/pomelo`；`~/.codex/config.toml` 里 26 处 Peck 项目的信任记录。
5. **看一遍没有说明文字的界面**（1.3.5）：哪里删多了直接说，照 `0052` 改。
6. `ROADMAP.md`「用户验收清单」：2.0.0-1 两条，以前的照旧。
7. GitHub 上的旧引擎仓库验收完你来删。

## 已知的、没做的

- **第 1 期审核记下没修的**（`0054`「没修、记下的」）：`pdf/tools.rs` 里只剩测试在用的 `parse_file_id` 和 `library_pdf` 的负数分支；`engines::resolve` 认任何文献库 PDF、任何知识库的文件，不限这段对话勾的库（第 2、4 期做项目和只读层时收紧）；阅读器套件 `source/tests/` 没人跑。
- **1.3.5 审查没修的**：整库导出不含知识库的本机文件、网页快照、调查和概念研究的来源文件（下面原来就记着）；点停时连接要等下一行才断（费用按时长补估了）。段落块的编号（`passages` 没有 AUTOINCREMENT）删了最新的材料后会被下一份重用，存着的引用会指到新字上（要重建表，放 2.0 前）。
- 审查里记下没改的小事：在对话里删调查、概念研究的那一次，对话还指着它；⌘K 的搜索结果只在导入后刷新；引擎账本坏行会被跳过（Tavily、Mathpix 的钱可能少算）；记账写不进时回答被丢掉。

- **Gemini 4 的 long decode 没接**（输出到 1,048,576 要换成 Interactions API，`0048`）；Vertex 上的价没另核，照 Google 的。
- **1.3.4**：Meta、阶跃、Kimi 没在真接口上跑过；Qwen4-Max 的缓存读价官网只在控制台里写，先按「九成五折扣」填了 ¥0.5，你在控制台看到准的数改一下；Kimi 的最大输出先填 256K（官方能到 1M）；阿里云的显式缓存没用；DeepSeek 闲时半价照高峰记。网关读流没有「多久没字就断」的超时：Gemini 挂着不回时要点停。
- 方案 `pith` 的 `DESIGN.md` 还写设置「八页」（现在十页），下次在 Atelier 改、发版再同步。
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

1. **你推了 agent-engine 以后**：两处 `Cargo.toml` 的 `path = "…/agent-engine/…"` 换成 `git = "https://github.com/elenskye/agent-engine", tag = "v1.0.1"`，`cargo update`，`pnpm check`，提交一笔（`v2.0.0: pin agent-engine v1.0.1`）。Pomelo 同样换钉，然后照它的规矩做升级测试、装 1.3.0（它的 `HANDOFF.md`）。
2. **你说「进入下一期」**：2.0.0 第 2 期（项目和初始化）。第 2–10 期照 `docs/decisions/0055` 做（先读它的「一、给实施会话的规矩」和「三、跨期的结构」）；站主 12-03 定：由另一个会话（Opus）实施，全部做完由审核会话照 `0055`「六、审核」审。
