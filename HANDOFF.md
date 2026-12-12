# HANDOFF — 交接记录

> 每轮开发结束更新（`CLAUDE.md` 规则 1）。只写当前状态：做过什么看 `ROADMAP.md`「做完的」和 git，留下的规矩在 `docs/decisions/`，现在怎么做的在 `docs/architecture.md`。

## 现在（2026-12-13）

- **3.0.0 做完了，正式版装成 3.0.0**（「搬家和瘦身」，不分 Phase 一轮做完；钉 agent-engine `v1.2.1`，装着的 `engine` 也是 1.2.1）。装完没开过正式数据：第一次打开会做的事见「等你」第 2 条。
- **删掉的**（约 3.8 万行）：深度调研、概念研究（文本层和读书的页留下）、联网搜索（取网址、快照、`[W]` 留下）、子代理和后台的活、多角色（只留 Picky）、项目里直接写文件 / 跑命令 / 沙箱 / 截图预览 / 交接 / 收件箱 / Code 类项目、命令行 `pith`。
  - 给模型的自带工具 30 个：basic 8、kb 5、library 8、web 2（`web_fetch`、`web_find`）、project 7（都是只读，加 `propose_skill`、`undo_round`）；引擎工具另算。项目里改文件只剩一条路：引擎工具交回新文件，Pith 写回并拍快照（Word 开着的那份照旧先给看）。
  - 读书的页的入口：文献库附件上「打开书」、知识库「打开书」、⌘K 的「书」。本机模型状态在 设置 › 知识库与检索，PDF 页数上限在 设置 › 文献库。设置 › 角色只剩 Picky；模型预设的格子只剩入库、排版。
- **升级清库**（`0033_reset.sql`）：先备份成 `before-v33`（界面上叫「升级到第 33 版前」，永不自动删），删 13 张表，文献库、知识库、对话、文本层、项目、导入记录清空，留 `settings`（`chat_numbers:*` 除外）、`prompts`、`signatures`、Picky。数据目录里的旧文件一个不动。**反悔的办法：装回 2.x，再恢复那份备份**（在 3.0.0 里恢复，升上来照样被清）。新库 50 张表，migration 到 `0035`。
- **Studio**（`studio.rs`、`originals.rs`、`sources.rs`、`chat/export.rs`；规矩在 `docs/decisions/data.md`）：
  - 位置：正式版默认 `~/Documents/Studio`，别的一律 `<数据目录>/Studio`；非正式版就算设置里写着正式的也不解析过去。启动时只补骨架里缺的文件夹。设置 › 数据有一行 Studio（路径、访达、换）；换位置只换指向、不搬文件。
  - 原件 `Library/<条目号>/<作者 年份 题名>.<扩展名>`：改题名跟着改名（站主自己改过名的不动），Finder 里改名、挪动按大小和 SHA-256 认回来；永久删除进系统废纸篓（非正式版进 `<数据目录>/Trash/`）。
  - 取回的网页进 `Sources/Web/<主机名>/`，种进知识库的本机文件抄到 `Sources/Files/`；技能在 `Skills/<名字>/SKILL.md`（存、建、删之前拍快照，设置 › 插件里「撤销」）；新项目进 `Projects/`，启动时靠 `.pith/project.json` 认回来；每回答完写一份 Markdown 到 `Chats/Pith/`。
  - 整库导出格式版本 3，旧格式拒收。`Library/`、`Sources/`、`LLM/`、`CLI/`、Studio 本身和包着它的文件夹不能当项目、不能当入库来源。
- **本机服务**（`local/`）：`<Studio>/LLM`，清单第 3 版；启动后在后台起向量（8081）和重排（8082），已起好的直接用，退出、闲置都不停。端口上跑着清单里同一类的哪一项就用哪一项。
- **命令行工具**（`cli_tools.rs`，设置 › 命令行工具）：gcloud、Codex 装在 `Studio/CLI/`，版本和登录只读文件，不运行 `codex`；开关「加进命令路径」默认开，**正式版在 `~/.zshenv` 里维护一段 `# >>> Pith CLI >>>` 的块**。
- **Studio 根目录的 `CLAUDE.md`**（12-13 站主让写的，`AGENTS.md` 是软链接，在正式 Studio 里）：给各家 Agent 的六条规矩，内容记在 `docs/decisions/data.md`「两个根」。同一天站主定：`Projects/` 不建索引；开发会话可以直接编辑正式 Studio（`CLAUDE.md` 规则 4 改了，开发版和测试照旧不碰）。
- **3.1.0 之后的计划**在 `ROADMAP.md`「接下来」：每版分 Phase，Opus 会话一期一个，每版最后一期「审核和收尾」交 Fable 会话（`CLAUDE.md` 规则 3）；「3.0.0 留给后面的」列了哪件事在哪一期接。引擎那边同一套（`../agent-engine/ROADMAP.md`）。

### 这一轮自己定的

- Studio 本身和包着它的文件夹（如 `~/Documents`）不能当项目；换 Studio 位置不搬文件；恢复旧备份后已删的原件显示缺失（从废纸篓拿回来就认）。
- `propose_skill` 照旧写项目里的 `skills/`（走项目的快照），不写 `Studio/Skills/`。
- gcloud 只下官方最新包解开，没跑它的 `install.sh`；Codex 用登录 shell 的 `npm` 装。命令路径写 `~/.zshenv`（简报只说「加进命令路径」）。
- 重排的门槛 0.05（余弦分，和柚儿园同数）；检索候选池还是 64 条。
- 引擎取网页的提示里叫模型「先用 web_search」的几句，Pith 交给模型前换掉（`web/mod.rs` 的 `no_search`）。
- 对话文件名和「取于」的日期用本地日期（库里记的是 UTC）。
- `docs/decisions/research.md` 删了，还成立的并进 `kb-chat.md`、`library.md`；`docs/requirements.md`、`docs/architecture.md` 照现在的功能重写。

## 测试

- `pnpm check`（2026-12-13，最后几处修正之后）：全过（Rust 全工作区 742 过、0 失败、36 忽略；前端 84 个；Word 插件 29 个）。`cargo clippy --workspace --all-targets -- -D warnings` 0 警告。
- 升级：第 20、32 版的合成库照正式版那样打开（`old_libraries_are_reset_keeping_settings`），各旧版本逐个升到最新，冻结样本到 v34。
- 本机服务真跑（`PITH_LOCAL_MODELS=real PITH_LLM_DIR=~/Documents/Studio/LLM`，服务是柚儿园起着的）：`real_embedding` 1024 维、近义 0.70 对无关 0.30；`real_rerank` 分数正常。启停四种先后没真跑（验收清单）。
- `?mock`（Browser 面板）：设置十四页、首页对话、文献库、知识库、⌘K 的「书」、读书页中英对照都看过；修了知识库设置页一处间距。
- **正式版真窗口、测试数据目录**（整屏控制；`PITH_DATA_DIR` 指 `local/acceptance-2.0.3/data` 的副本，第 32 版、11 条文献、5 段对话；只用 Anthropic，花了约 $0.07）：
  - 升级：备份里多了「升级到第 33 版前」，库到第 35 版，文献、对话清空，设置键只少了 `chat_numbers:*`、`project.home`、`model.slots.subagent_haiku`，旧的 11 份原件还在 `attachments/`；Studio 十一个文件夹建在数据目录里；家目录的 `~/.zshenv` 没被动。
  - ⌘V 贴一份 PDF 入库：`Library/1/<题名>.pdf`；手工改名后点开，阅读器照常，库里的路径跟着变。
  - 真对话三句：查文献库、取 `https://example.com`（快照进 `Sources/Web/example.com/`、带 `[1]`、右栏出处）；`Chats/Pith/` 里各一份 Markdown，文末有出处。
  - **真窗口抓到两个问题，都修了**：回答里方括号后面跟汉字（「[条目 1]」）时按字节切到字中间、这一回报内部错误（`chat/calcs.rs`，2.0.0 就有，`?mock` 和单测看不出）；对话文件名和「取于」的日期是 UTC 的（半夜写成前一天）。
- 没测的：gcloud、Codex 真装和真写 `~/.zshenv`（只在假的执行器和临时家目录上测过）；正式数据上的第一次打开；永久删除进系统废纸篓；Word 相关的没重新在真窗口走。

## 等你

1. **推送**：agent-engine `main`（一笔文档）、Pith `main`（`git log origin/main..main`）。先后随意，Pith 钉的 `v1.2.1` 已经在 GitHub 上。
2. **第一次打开正式版 3.0.0**：问一次钥匙串的登录密码；自动备份后文献库、知识库、对话清空（设置、密钥、预设留着）；在 `~/Documents/Studio` 里补齐十一个文件夹（你原有的不动）；往 `~/.zshenv` 写命令路径那一段（不要就在 设置 › 命令行工具 关掉开关）；起本机的向量和重排服务。之后到 设置 › Word 与引文 点一次「更新」，重新导入 Zotero 副本。
3. **验收清单**：`ROADMAP.md`「用户验收清单」，前四行是 3.0.0 新的（升级、Studio、本机服务四种先后、命令行工具真装）。
4. **旧的 `~/.local/bin/pith`**（2.0.5 的命令行，这个功能 3.0.0 删了）还在你机器上，我没动；不要了删掉这一个文件。
5. **3.1.0 开工前要的**（`ROADMAP.md` 3.1.0「开工前」）：ChatGPT、Claude、Gemini 的官方导出包各一份放 `~/Documents/Sandbox/`（第 8 期前）。
6. **留下的测试数据**：`local/acceptance-*`（约 1.3 GB）、`local/realwin-2.0.3/`、`local/tmp/phase16/`、`~/Documents/Sandbox/pith-acceptance/`，都不进 Git，不要就删。
7. **以前留下、还没做的**：废纸篓里 `personal-engine-studio-2026-12-02`、`peck-cleanup-2026-12-02`、四个 Peck 残留文件夹、`personal-cli-studio-2026-12-03`（含 4 笔没推的提交）看一眼再清空；钥匙串里的「Peck API」；`~/.codex/config.toml` 里 26 处 Peck 项目的信任记录；GitHub 上的旧引擎仓库。

## 已知的、没做的

- **Studio**：阅读器另存副本、知识库转进文献库时，外层事务失败会留一个没人认的文件；换了 Studio 位置要重开 Pith，本机服务才指过去；外面挪了文件靠启动时和用到时扫一遍认回来（不是即时）。
- **界面小事**：找不到本机模型时，设置 › 知识库与检索 里同一句提示出现两次；知识库记录的种类里还列着概念卡、调查报告、WonderLab 作品（建不出来了）；`.pl-card` 这些还没换成 Design System 的 `pith-tile`（四个组件待批）；本机转的 PDF 分段粗。
- **引擎工具的说明没瘦**：每次请求的工具说明很长（没重新量）；等引擎 1.3.0 的工具开关。
- **Word**：排版 Agent 没开引擎新补的几样（去留 3.3.0 第 1 期问）；Word 开着的改动卡只在这一回里等，卡换成「先关 Word」时勾的状态回到全勾，锁文件只认 `~$`，没在真 Word 上走过。
- **引用编号**：紧挨在英文字母、数字后面的 `[3]`（`GDP[3]`）不当引用；表格文件变了重种，旧回答指着旧块的页边注显示「原文不在了」；表格超过 2 万行只种前面的。
- **文献入库**：网址只认里面的 DOI、arXiv 号，不取网页；不读 XMP；补全默认直接改（能撤）；用「先写新文件再替换」存标注的软件，盯着的文件夹会再收一次；入库只收 PDF。
- **对话**：对话里只能读给过的网址，不能搜（3.4.0 来）；最近 3 次工具结果本身就过台阶的收不下去；跨支时「撤销这一回」只认这一支最近的一回；`@` 读回来最多 24000 字。
- **权限**：`kb_add` 只认网址和项目里的文件；在文献库 ⌘Z 撤了以后对话里那一行要点一下才变灰；有角色在用的预设删不掉。
- **项目**：超过 30 天的撤销不了；`.gitignore` 忽略着的文件不进快照。
- **钱和模型**：记账写不进时回答被丢掉；Meta、阶跃、Kimi 没在真接口上跑过；Qwen4-Max 缓存读价、Kimi 最大输出、DeepSeek 闲时半价先按保守的填；Gemini 4 的 long decode 没接。
- **读文件和知识库**：本机 PDF 不存读到哪；EPUB 只认 `<img>`，网上的图种的时候不下载；网页文献页和本机 PDF 是同一篇、都没有 DOI 时是两条。

## 下一轮

1. 等站主说开工：**3.1.0 第 1 期「常驻」**，由 Opus 会话做。先读 `CLAUDE.md`、本文件、`ROADMAP.md`「3.1.0 起怎么做」「3.0.0 留给后面的」和 3.1.0 那张表的第 1 行、简报第三节。
2. 开工照规则 7 把版本号改成 3.1.0（三处）；每期做完停下，不装正式版。
