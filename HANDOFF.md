# HANDOFF — 交接记录

> 每轮开发结束更新（`CLAUDE.md` 规则 1）。只写当前状态：做过什么看 `ROADMAP.md`「做完的」和 git，留下的规矩在 `docs/decisions/`，现在怎么做的在 `docs/architecture.md`。

## 现在（2026-12-12）

- **3.0.0 在做（一轮做完、六步各一笔，简报 `docs/brief-3.x.md`）**。进度：
  - **第 1 步「删功能」做完**（12-12，五笔 `8a6a6dc`…`d336d1f`）：概念研究（留文本层和读书的页）、深度调研、联网搜索（留取网址、快照、`[W]`）、子代理和后台的活、多角色（只留 Picky）、项目里直接写文件 / 跑命令 / 沙箱 / 截图预览 / 交接 / 收件箱 / Code 类项目、命令行 `pith`。相对改钉那一笔净减约 3.8 万行（310 个文件）。表还没删（第 2 步）。
  - 现在给模型的自带工具 30 个：basic 8（`calculate`、`ask_user`、`deliver`、`update_plan`、`conversation_read`、`load_skill`、`chat_preset`、`project_init`）、kb 5、library 8、web 2（`web_fetch`、`web_find`）、project 7（`list_directory`、`read_file`、`find_files`、`search_text`、`propose_skill`、`read_notebook`、`undo_round`）；引擎工具另算。项目里改文件只剩一条路：引擎工具交回新文件，Pith 写回并拍快照（Word 开着的那份照旧先给看）。
  - 读书的页不靠概念研究了：文献库附件上「打开书」、知识库「打开书」、⌘K 新的一组「书」。本机模型状态挪到 设置 › 知识库与检索，PDF 页数上限挪到 设置 › 文献库。设置 › 角色 只剩 Picky 的说明和预设；模型预设只剩入库、排版两格。
  - 下面几条里讲到这些已删功能的（2.0.5 的报告导出、已知问题里的深度调研、请角色、沙箱等）是旧状态，收尾那一步统一清。
  - **第 2 步「删表和清库」做完**（12-12）：migration `0033_reset.sql`。删 13 张表（概念研究 8 张、`concept_aligned`、`reports`、`report_versions`、`chat_tasks`、`project_tasks`）；文献库、知识库、对话、文本层、项目、导入的记录全部清空，角色只留 Picky；留 `settings`（按对话记的编号账 `chat_numbers:*` 除外）、`prompts`、`signatures`。新库 50 张表。
    - 升级前的备份记成 `before-v33`（跨过第 33 版的升级都记这个名字），永不自动删，界面上叫「升级到第 33 版前」。**反悔的办法：装回 2.x，再恢复这份备份**；在 3.0.0 里恢复它，升上来照样被清空。
    - `pdf-text.db` 版本 2（旧的识别结果整个清掉）；`search.db` 启动时对不上就重建。数据目录里的旧文件一个不动：启动时每天一次的附件清理停了，不在库里的项目的快照不再清。
    - 整库导出格式版本 2；3.0.0 以前的导出拒绝恢复。冻结样本 `fixtures/library-v32.json`。
  - **第 3 步「Studio」前半段做完**（12-12）：Studio 的位置和骨架、文献原件进 `Library/`、整库导出和恢复、禁区。
    - 位置：设置键 `studio.home`；正式版（发布构建且数据目录是 `~/Pith`）默认 `~/Documents/Studio`，别的一律 `<数据目录>/Studio`（开发版 `~/Pith Dev/Studio/`）；**非正式版就算设置里写着正式的 Studio 也不解析过去**（`studio.rs`，有测试）。启动时只补骨架里缺的文件夹。设置 › 通用有一行 Studio（路径、访达、换）；换位置只换指向、不搬文件（在 Finder 里整个挪过去，后台扫描认回来）。旧设置 `project.home` 退役，项目默认位置固定 `<Studio>/Projects`。
    - 原件：`Library/<条目号>/<作者 年份 题名>.<扩展名>`（`originals.rs`）；`attachments` 加 `path`（相对 Studio）、`auto_name` 两列（`0034_studio_library.sql`）。改题名跟着改名（站主自己改过名的不动）；Finder 里改名、挪动按大小和 SHA-256 认回来，找不到标缺失、回来了恢复；同内容挂两条各一份（APFS 克隆）；永久删除进系统废纸篓（调试构建和测试进 `<数据目录>/Trash/`）；写入后只读。旧的 `<数据目录>/attachments/` 不读不删；「备份还用到的文件不删」那套拿掉了（恢复旧备份后已删的原件显示缺失，从废纸篓拿回来就认）。
    - 整库导出（格式版本 2）：`library.json` + `files/<相对 Studio 的路径>` + `files.json` + `skills/`；恢复时 Studio 里没有的放回去、一样的跳过、不同的不覆盖并报「N 个同名文件没覆盖」。
    - Studio 的 `Library/`、`Sources/`、`LLM/`、`CLI/` 不能当项目、不能当入库来源；Studio 本身和包着它的文件夹（如 `~/Documents`）也不能当项目。
    - 已知小问题：阅读器另存副本、知识库转进文献库时外层事务失败会留一个没人认的文件（只有文献入库会撤掉放好的文件）。
  - **第 3 步后半段做完**（12-12）：
    - `Sources/`（`sources.rs`）：取回的网页存 `Sources/Web/<主机名>/<标题>.html`，图在同名 `.assets/`；种进知识库的本机文件抄到 `Sources/Files/`（整个文件夹种的保持里面的结构）；同内容不存第二份，写入后只读，挪了按内容认回来（启动时也扫一遍）。抽出来的文字是缓存，在 `<数据目录>/cache/text/`。
    - `Skills/`：你的技能在 `Studio/Skills/<名字>/SKILL.md`，不分类别；设置里存、建、删之前拍快照（`snapshots/studio`，命令 `skills_undo`；界面上的撤销入口第 5 步接）。`propose_skill` 照旧写项目里的 `skills/`（走项目的快照）。
    - 项目认回来：启动时看 `Studio/*/.pith/project.json` 和 `Studio/Projects/*/.pith/project.json` 两层，库里没有的挂回来（清库以后项目靠它回来）。
    - `Chats/Pith/`（`chat/export.rs`）：每回答完、换支、改标题后在后台写 `<日期> <标题> <uid 后 6 位>.md`（头部 YAML，`## 你` / `## Pith` 交替，`[n]` 保留，文末出处）；删对话不删文件。
    - 快照放宽：`undo::before_write(数据目录, studio, 文件夹)`，Studio 下除了 `Library/`、`Sources/`、`LLM/`、`CLI/`、`Chats/Pith/` 和根以外的文件夹都能拍；3.1.0 的 `Notes/` 直接调。
    - 库：`0035_studio_sources.sql` 加 `web_pages.path/size`、`web_images.path/size`、`kb_files.copy_path`、`kb_images.path/size`、`conversations.path`。整库导出格式版本 3：`library.json` + `files/`（`Library/` 和 `Sources/` 里库里记着的）+ `files.json` + `skills/`；没有 `data/` 了；格式 1、2 都拒收。
    - 数据目录现在只剩：库和两个派生库、`backups/`、`exports/`、`snapshots/`、`cache/text/`、`chat-images/`（对话里贴的图）、`agent/usage.jsonl`、`Trash/`（只在非正式版，代替系统废纸篓）。
  - **第 4 步「本机服务」做完**（12-13，`local/`）：位置 `<Studio>/LLM`（`PITH_LLM_DIR` 能覆盖），只认第 3 版清单；启动后在后台起向量（8081）和重排（8082），先看 `/health`，已起好的直接用；退出、闲置都不停，没有任何代码调 `stop`。端口上跑着清单里同一类的哪一项就用哪一项（柚儿园换过模型也照用，不在清单里的才报错、退回按词）；没人起时起第一项（`llmctl.sh start <键> --by pith`）。向量的签名是「键/维数」（如 `qwen3-embedding-0.6b/1024`），模型或维数变了旧向量重算。重排：分数是余弦，门槛 0.05（和柚儿园一样，依据 `LLM/INSTALLATION.md` 的实测），每批条数和长度上限照清单。开发版的 Studio 里 `LLM/` 是空的，所以开发版默认关；要接真服务设 `PITH_LLM_DIR` 加 `PITH_LOCAL_MODELS=real`。换了 Studio 位置要重开 Pith 才指过去。候选池 `POOL` 还是 64（分 3 批送重排），没照清单的 25 降。
  - **第 5 步「命令行工具」做完**（12-13，`cli_tools.rs`、`src/settings/CliSettings.tsx`）：设置多了「命令行工具」一页（API 接口后面），gcloud、Codex 各一行：装没装的圆点、版本、位置（点了开访达）、登录圆点、一个按钮（没装「安装」、装了「更新」，进行中是细进度条）；页尾开关「加进命令路径」。
    - 布局：`CLI/gcloud/google-cloud-sdk/`、`CLI/codex/`（`npm install --prefix`）、`CLI/bin/` 里是相对软链接。版本只读文件（`VERSION`、`package.json`），登录只看文件在不在（`~/.config/gcloud/application_default_credentials.json`、`~/.codex/auth.json`），**不运行 `codex`**。
    - 安装：gcloud 下官方不带版本号的最新包（`dl.google.com/…/google-cloud-cli-darwin-arm.tar.gz`）解开，没跑官方的 `install.sh`；已装的跑 `gcloud components update --quiet`。Codex 用登录 shell 的 PATH 找 `npm` 装 `@openai/codex@latest`。先装到 `CLI/.pith-*-new/`，成了才换进去，失败不留半截。只在点按钮时联网。
    - 命令路径：开关默认开（设置键 `cli.path`）。**正式版**在 `~/.zshenv` 里维护一段 `# >>> Pith CLI >>>` … `# <<< Pith CLI <<<` 的块，把 `<Studio>/CLI/bin` 放到 PATH 前面；别的内容不动，关掉就删这段。开发版、测试、换了数据目录的包不写。**正式版第一次打开 3.0.0 就会写这一段**。
    - `find_gcloud` 先找 `<Studio>/CLI/bin/gcloud`；仓库根 `gcloud/` 只在调试构建里认。
    - 技能的撤销入口：设置 › 插件，刚存、建、删过你的技能，页签那一行右边出现「撤销」。
  - 还没做：第 6 步收尾（文档在改、界面排查、真窗口、装正式版）。
- **3.x 的计划排好了**（12-12，只动文档、没改代码）：站主给了两份简报，Pith 改做中枢，分 3.0.0–3.4.0 五版，引擎跟着出 1.3.0–1.5.0。
  - 简报收在 `docs/brief-3.x.md`（开头写着 12-12 用 ASK 定的四条：3.0.0 不分 Phase；升级时只留设置和密钥、其余清空；联网搜索和命令行 `pith` 都在 3.0.0 去掉）；分期在 `ROADMAP.md`「接下来」；引擎的在 `../agent-engine/docs/plans/1.3-1.5.md` 和它的 `ROADMAP.md`。`README.md` 文档分工加了一行。
  - 盘点的数（两个 Haiku 子代理查的，没逐条复核）：3.0.0 整块删约 2.3 万行（Rust 约 1.9 万、前端约 0.4 万），约 90 个文件跟着改；`concept/` 没有一个文件能整删（文本层和概念研究混在 `commands.rs`、`store.rs`）；`web/claude.rs` 的 `base64_decode` 被 `project/notebook.rs`、`report/` 用，`concept/responses.rs` 被 `web/native.rs` 用，删之前先搬；`project/undo.rs`、`sweep.rs`、`git.rs`、`workers.rs` 的「笔」要留给 Studio 的快照。
  - 现状里和简报对不上的：本机向量和重排现在实际没在用（`local/mod.rs` 默认指 `~/Documents/LLM`，那里已经没有；清单要第 2 版，`~/Documents/Studio/LLM` 是第 3 版）；`~/Documents/Studio` 里已有站主的 `boc-rpa/`、`intern-report/`、`shuyu-homework/` 和 `LLM/`，建文件夹时不动它们；没有菜单栏图标、没有文件监听的依赖（盯文件夹是 20 秒轮询）。
- **2.0.5**（agent-engine 的会话改的补丁，规则 10）：给 agent-engine 1.2.0 的 Word 新工具备好接线，规则 4 换成新做法，调研报告导出 Word 换成 engine-word、带图。**正式版和命令行 `pith` 12-10 装成 2.0.5**（钉 agent-engine `v1.2.0`；装完没开过正式数据）。
  - 接线：`word_compare` 的 `old`、`new`，`word_image` 每项的 `src`，`word_create` 的 `doc` 里图片的 `src` 都当项目里的文件解析、进允许读的（哪些参数是文件只在 `engines.rs` 的 `file_slots`）；`word_pages` 只给看得了图的模型；`word_edit`、`word_comment`、`word_compare` 写进文件的作者默认 Pith；十二个新工具各一句状态行（`harness/tools/run.rs` 的 `engine_step`，引擎改名的 `kind`/`in` 两个都认）；Word 插件说明、`mockHandbook` 补上。
  - 规则 4：只有 Word 正开着的那份（同目录有 `~$` 锁文件）改之前给看：Word 写工具先 `check_only`，逐段对照做成改动卡（`chat/opened.rs`，在 `ChatEnv::engine` 里等，和改库卡同一个 `ChangePanel`，Word 的卡照字比、对比占整行）；勾了才真写，点的时候 Word 还开着卡换成「先关 Word」，关了再点才写；卡出来以后文件被存过就重新预览。真写照旧拍快照，回答下面「撤销这一回」；挂进来的文件夹也拍（测试里核过）。问不了站主的（后台的活）不写。
  - 逐项勾：照引擎 `items` 的 `op`、`index` 对回请求里的哪一项（`word_edit` 是 `edits`、`word_revise` 是 `accept` / `reject`、别的是 `ops`），没勾的项从请求里拿掉再写；引擎标「几项共有」（`shared`）的一起去，跟着变的段（`follow`）单独去勾不算。整次一项的工具（排版、清稿、照模板填这类）、`word_revise` 的 `all`、没列全的（`items_more`）整张要或不要（`AskCard::whole`）。
  - 排版换成 engine-word（agent-engine 1.2.0 第 16 期）：排版 Agent 的排版、核对、只检查、报告，知识库和抓取读 Word，都用编进来的 engine-word；Pith 自己的 docx-engine 删了，引文、宏、模板挪进 `crates/pith-word`（包和 XML 树用引擎的，写进去的字先去掉 XML 不允许的控制字符）。新旧两份对 39 份输入（合成样本 × 三套规范、两份真实论文副本 × 人工计划、9 份排版 Agent 存档）排出来逐字节一样，报告、核对、只检查也一样；存档按 App 的路重排（`real_agent_reapply`）前后 18 个文件逐字节一样。排版 Agent 只迁移，引擎新补的目录、公式编号、四线表、合计线、表注、脚注分隔线、全文字数都没开。站主看得见的变化只有三处：「只检查」里参考文献条数按引擎修过的数（表格、文本框里用参考文献样式的段落不算；这次的真实存档数字没变）；规范、锚点出错的提示从「排版规范有误：」变成「排版设置有误：」；Word 文件坏了时提示不再带解析器的原话。
  - 报告导出 Word：前端把每张图（报告页同一个 `chartSvg`，当前配色的亮色、白底、四边留白）画成 3 倍的 PNG，随 `report_export` 的 `figures` 交给 Rust；`report/word.rs` 把报告换成 engine-word 的中性文档交 `create::docx`：图是居中的图片、图题在下、原来的数据表跟在下面。概念研究导出 Word 也走它。旧的 `report/docx.rs` 删了。和以前的差别：表格里的字和正文一样大（以前小一号）、表格内横线和外框同色（以前更浅）、表格后不再多一个空段、标红的原因和〔标签〕不再小一号；指不到表格行的编号只加粗（以前是断的跳转）。
- **引擎**：钉 agent-engine `v1.2.0`（12-10 站主推了 tag；三处 `Cargo.toml`，根上的 `[patch]` 拿掉了）。装着的 `engine` 也是 1.2.0。
- **路径**：仓库 `~/Documents/Forge/pith`；`~/Documents/Studio/` 是正式版项目的默认位置；测试材料和 API Key 在 `~/Documents/Sandbox/`。

## 测试

- **3.0.0 第 5 步以后**（2026-12-13）：子代理跑的五条命令全过（Rust 739 过、36 忽略，clippy 0 警告，前端 84）。安装、更新、写 `.zshenv` 只在假的执行器和临时家目录上测过，没联网、没真装。
- **3.0.0 第 4 步以后**（2026-12-13）：子代理跑的五条命令全过（Rust 731 过、36 忽略，clippy 0 警告，前端 84）。启停只在假的 `llmctl.sh` 和假的 `/health` 上测过，真服务没碰（留到正式版验收）。
- **3.0.0 第 3 步后半段以后**（2026-12-12）：子代理跑的五条命令全过（Rust 727 过、36 忽略，clippy 0 警告，前端 84）。
- **3.0.0 第 3 步前半段以后**（2026-12-12）：子代理跑的五条命令全过（Rust 725 过、36 忽略，clippy 0 警告，前端 84）；另 `cargo check --release -p pith --lib` 过（系统废纸篓那段只在发布构建里编）。Word 插件的 29 个没重跑。
- **3.0.0 第 2 步清库以后**（2026-12-12）：子代理跑的五条命令全过（Rust 713 过、36 忽略，clippy 0 警告，前端 84）；之后主会话在 0033 里加了清 `chat_numbers:*`，重跑 `cargo test -p pith --lib` 和 clippy 过。新测试 `old_libraries_are_reset_keeping_settings`（第 20、32 版的合成库照正式版那样打开：备份在且是旧数据、留的逐行一样、别的清空、旧文件一个不少、之后照常入库建库开对话）。
- **3.0.0 第 1 步删完功能以后**（2026-12-12）：`pnpm check` 全过（Rust 全工作区 710 个过、36 个默认忽略；前端 84 个；Word 插件 29 个）；`cargo clippy --workspace --all-targets -- -D warnings` 0 警告（子代理每个删除任务做完各跑过）。没起 dev server、没在 `?mock` 和真窗口里看界面（留到收尾那一步）。
- **改钉 `v1.2.0` 以后**（2026-12-10）：`pnpm check` 和 clippy 重跑全过（数字同下一条，`ENGINE_BIN` 指装好的 1.2.0 的 `engine`）；正式版打包、签名、装好，没打开过。
- **第 16 期排版换成 engine-word**（2026-12-10）：`pnpm check` 全过（Rust 全工作区 933 个过、43 个默认忽略；前端 112 个、Word 插件 29 个；docx-engine 的 45 个排版测试随旧代码删了，engine-word 里有原样搬去的）。`cargo clippy --workspace --all-targets -- -D warnings` 0 警告。迁前、迁后各跑一遍 `real_agent_reapply`（9 份存档、两份论文副本，驱动脚本 `local/tmp/phase16/reapply.sh before|after`），18 个输出逐字节一样。并排比（临时测试，已删；结果在 `local/tmp/phase16/side-by-side.txt`）39 份输入字节、报告、核对、只检查全一样。引文的真实论文测试 `real_thesis_zotero` 迁前迁后各跑一遍，两份论文、两种样式的输出除了每次导入新生成的文献编号以外一样，核对都过。
- `pnpm check` 全过（2026-12-09 夜重跑，引擎经 `[patch]` 是本机 agent-engine 收尾时的 main，`ENGINE_BIN` 指那时现编的 `engine`；下面的数字是报告导出换引擎那一次的）：Rust 全工作区（各测试二进制合计）1320 个过、47 个默认忽略；前端类型检查、112 个前端测试、Word 插件 29 个。报告导出的读回核对：`report::word::tests`、`report::tests::the_view_numbers_handles_and_sorts_sources_by_tier`（用 engine-word 读回标题层级、表格数、图片数和图题、图下面是表、出处条数）。前端转 PNG 在 `?mock` 里跑过（两张图 1920 像素宽、不是空白、白底亮色）；从报告页「⋯ › Word」点一遍那步浏览器卡住没点成，代码路径是同一个函数。`cargo clippy --workspace --all-targets -- -D warnings` 0 警告。和别的大编译同时跑时，`pdf::tests::chat_tools_read_library_pdfs` 会少拿到页图（装着的 `engine` 本机识别超时）；单独跑就过。
- 2.0.4、2.0.5 的新接线只有单元测试跟着 `pnpm check` 跑：12-10 起装着的 `engine` 是 1.2.0，`pnpm check` 里这些会真调引擎。`project::tests::a_document_open_in_word_is_shown_before_it_is_written`（锁文件、预览成卡、只交勾了的、挂进来的文件夹能撤、`word_compare` 的路径）用 agent-engine 主目录现编的 `engine`（收尾时的 main）真跑过，只勾一段时只写那一段：`ENGINE_BIN=../agent-engine/target/debug/engine cargo test --lib -- a_document_open_in_word`；装着 1.1.1 时它自己跳过。
- `?mock`：项目对话里说「润色」，出 Word 开着的改动卡，点确认变「先关 Word」，再点写好、回答下有撤销（浏览器里点过）。
- migration 到 `0032_drop_research.sql`；冻结和升级的测试见 `docs/testing.md`「升级流程」。
- **正式版真窗口、测试数据目录**（2.0.3 那一轮；整屏控制，`PITH_DATA_DIR` 指 `local/acceptance-2.0.3` 的副本，没花钱）：
  - 右键：空白处不出菜单，输入框里出剪切、粘贴那份。
  - 重新解析弹窗：英文《国富论》副本种进去再点「重新解析…」，内容比窗口长，底下「重新解析」整颗在；窗口缩到最矮也在（截图 `local/realwin-2.0.3/`）。
  - 设置 › 插件：十个图标是 1.9.0 的，联网、调查的悬停在走。
  - 调研报告导出：Markdown、Word、HTML 各导一份，文件在 `~/Documents/Sandbox/pith-acceptance/验收-2.0.3-续/导出/`；Markdown 217 行带 59 条出处，Word 12 个标题、3 张表，HTML 两张图、没有脚本。Markdown 和 Word 里图是表格。
  - 文献入库：⌘V 贴一份 PDF、⌘V 贴一个 DOI、拖一份 PDF、盯着的文件夹里放一份（约 28 秒收走），四条都入库并联网补全成对的题名、作者、年份；贴 EPUB 给一行红点（入库只收 PDF）。PDF 是合成的（只有题名和 DOI 两三行字）。
- **正式版真窗口、站主的正式数据**（上一轮）：走了什么见 `ROADMAP.md`「用户验收清单」开头；全用 Haiku，花了 $0.26（上限 $10）。做法和坑在 `docs/decisions/acceptance.md`。
- **没在真窗口看的**：这一轮后两处修的（摘要的上标、知识库里报告的 `#`）只有单元测试和类型检查；重装后正式数据没再开过（要站主输一次钥匙串）。

## 等你

0. **看一眼 `ROADMAP.md`「接下来」的分期**，没问题说「开工」；**推 agent-engine 的 `main` 和 `v1.2.1`**（3.0.0 装正式版要用）。
1. **推送**（Atelier 先推）：Atelier `main` 上新的两笔（画布，没有新 tag）；Pith `main` 上没推的那几笔（`git log origin/main..main`）。
2. **验收清单**：`ROADMAP.md`「用户验收清单」剩下的都要你本人。
3. **钥匙串和 Word 桥接**：正式版 12-10 又重装过（2.0.5），下次打开会再问一次登录密码；到 设置 › Word 与引文 点一次「更新」。
4. **上一轮验收在正式数据里留下的**：三条验收文献在文献库回收站里（没清空，不要了点「清空」）；英文《国富论》重新解析的结果、联网抓过的网页快照、用量账本里的 $0.26、当天的几份自动备份留着。
5. **留下的测试数据**：`local/acceptance-*`（约 1.3 GB）、`local/realwin-2.0.3/`、`local/tmp/phase16/`（第 16 期迁排版前后的对照、并排比的结果）、`~/Documents/Sandbox/pith-acceptance/`（这一轮多了 `验收-2.0.3-续/`：三份导出、三份合成 PDF），都不进 Git，不要就删。
6. **以前留下、还没做的**：废纸篓里 `personal-engine-studio-2026-12-02`、`peck-cleanup-2026-12-02`、四个 Peck 残留文件夹、`personal-cli-studio-2026-12-03`（含 4 笔没推的提交）看一眼再清空；钥匙串里的「Peck API」；`~/.codex/config.toml` 里 26 处 Peck 项目的信任记录；GitHub 上的旧引擎仓库。

## 已知的、没做的

- **引擎工具的说明没瘦**：agent-engine 1.2.0 没出短说明，Excel、Word 的工具还多了（每次请求的工具说明比 2.9 万 token 更长，没重新量）；要瘦得引擎那边出短说明，或 Pith 按组延后给。
- **Word 排版**：排版 Agent 没开引擎新补的几样（见 `docs/decisions/engine.md`），放到 2.1.0「排版旧流程改成插件」；`pith_word::xml` 去控制字符那几行，引擎 1.2.0 的转义已经也去，留着不改结果，可以删。
- **Word 开着的改动卡**：只在这一回里等（点停、关 App 当「不要」）；卡换成「先关 Word」时勾的状态回到全勾；锁文件只认 `~$`，Word 崩了留下的锁文件也算开着（删掉锁文件就好）；没在真窗口、真 Word 上走过。
- **界面小事**：`.pl-card` 这些还没换成 Design System 的 `pith-tile`（四个组件待批）；本机转的 PDF 分段粗（16 页的一章只分出 6 段，页面上有提示）。
- **引用编号**：请来的角色边写边占号，写到一半停了的号空着；紧挨在英文字母、数字后面的 `[3]`（`GDP[3]`）不当引用；表格文件变了重种，旧回答指着旧块的页边注显示「原文不在了」；表格超过 2 万行只种前面的。
- **文献入库**：网址只认里面的 DOI、arXiv 号，不取网页；不读 XMP；补全默认直接改（能撤）；用「先写新文件再替换」存标注的软件，盯着的文件夹会再收一次；入库只收 PDF。
- **深度调研**：图四种、不能交互；导出的 Markdown 里图是表格（Word 里是图片加表格）；「没查到」几条写不写成列表由模型定。
- **压缩、重答、清单、`@`**：最近 3 次工具结果本身就过台阶的收不下去；跨支时「撤销这一回」只认这一支最近的一回；`@` 只认对话和调研报告，读回来最多 24000 字；收起以后模型要原文得再调一次工具。
- **请角色、子代理、后台**：被请的看不到请它之前的工具结果，那条不能单独重答；重答比任务卡更早的那句，新的一支看不到旧支上的卡；点系统通知靠「窗口重新获得焦点时打开最近做完的那段」；花钱卡放行后真去 Tavily 没测；「工」「审」同一批重叠的直接拒，「审」不跑测试。
- **权限和整理库**：`kb_add` 只认网址和项目里的文件；`concept_start` 只支持整章；`inbox_plant`、`takeover_read` 种进知识库那部分「撤销这一回」撤不了（权限表上标了）；在文献库 ⌘Z 撤了以后对话里那一行要点一下才变灰；文献库 ⌘Z 只在这一屏、这次打开期间。
- **预设**：有角色在用的预设删不掉；`@` 点名那一回触发的自动压缩用被点名角色的模型。
- **项目和沙箱**：只在 macOS；要登录的私有仓库、私有包装不了、推不出去（设计如此）；Coding CLI 换个名字拷到别处拦不住；检查到写之间目录被换成软链接、`setsid` 双 fork 逃出进程组、截本机网页不看取消、从程序坞「退出」和关机时不问，这四件留着；超过 30 天的撤销不了，`.gitignore` 忽略着的文件不进快照；后台命令的整份日志前端没地方看，Pith 被强杀时留着的 dev server 没人收；正式版里预览窗的 iframe 开 `http://localhost` 会不会被当混合内容挡掉没看。
- **钱和模型**：Tavily 的钱不进「这段对话花了多少」（月合计里有）；记账写不进时回答被丢掉；Meta、阶跃、Kimi 没在真接口上跑过；Qwen4-Max 缓存读价、Kimi 最大输出、DeepSeek 闲时半价先按保守的填；Gemini 4 的 long decode 没接。
- **读文件和知识库**：本机 PDF 不存读到哪，原文件改了文献库里那份不换；EPUB 只认 `<img>`，网上的图种的时候不下载；网页文献页和本机 PDF 是同一篇、都没有 DOI 时是两条；站主的技能不在每天的备份里，只在整库导出里；删站主的技能是永久删（先问）。
- **结构**：反向依赖还留四处（`report` → `chat::evidence` 等）；`zotero-import::reader` 的 `check_schema`、`read_from_connection` 仍是 `pub`。

## 下一轮

1. 等站主说开工做 **3.0.0**（不分 Phase，照 `ROADMAP.md` 的六步，一步一笔提交）。开工先读 `docs/brief-3.x.md` 开头和第〇、一、四、十二节。
2. 3.0.0 钉 agent-engine `v1.2.1`：tag 还没推，先用 `[patch]` 指本机路径做，装正式版前要站主推了再换回钉 tag。
3. 下面「用户验收清单」里已删功能的行，3.0.0 收尾时去掉。
