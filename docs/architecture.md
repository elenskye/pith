# 架构

> 哪块在哪、几块怎么接、代码里看不出的规矩。工程总约定见 `CLAUDE.md` 规则 5，表见 `schema.md`，怎么测见 `testing.md`，站主能做什么见 `requirements.md`。

## 目录

- 根目录是 Cargo 工作区：`src-tauri` 加 `crates/` 下四个，输出在根 `target/`。
- `src/`：前端（React 19 + TypeScript + Tailwind v4）。
- `src-tauri/`：Rust 后端。`src/` 代码，`migrations/` 顺序编号 SQL，`defaults/` 编进 App 的文件，`word/` Word 一侧源文件，`fixtures/` 冻结的样本库和合成夹具，`vendor/pdfium/` PDFium 静态库（不进 Git）。
- `crates/`：`zotero-import`（只读读 Zotero 副本）、`pith-word`（Word 插件这一侧：引文、VBA 工程和模板；包和 XML 树用 engine-word）、`research-engine`（模型、搜索、下载的接口，认数、可信度名单等纯逻辑）、`concept-engine`（概念研究纯逻辑）。都不碰数据库和网络，模块表在各自 README。
- `skills/`：概念研究的七个内置技能（编进 App）。
- `poc/word-addin/`：早期引文验证，独立 pnpm 包，`pnpm check` 会跑它。
- `scripts/`：`install-app.sh`、`install-cli.sh`、`pdfium.sh`、`engine-web.sh`、`clean-build.sh`、`app-icon.sh`、`cite-render.ts`、`word-icons.*`、`word-pdf.sh`、`pdf-pages.swift`、`pdf-check.mjs`、`webkit-perf.swift`、`cloud-setup.sh`（不在任何流程里）。
- `local/`、`gcloud/`：本机私有，不进 Git。

## 前端 `src/`

| 目录 | 管什么 |
| --- | --- |
| `main.tsx`、`styles/` | 入口。`?mock` 装假后端；`?window=picker`、`?window=preview` 是另两个窗口。样式先引 `vendor/pith/pith.css` 再把 shadcn 变量指过去 |
| `app/` | 外框：顶栏、对话历史、⌘K、`nav.tsx`（哪一屏、哪段对话） |
| `chat/` | 对话：输入框（`/` `@` `#`）、回答、ASK 卡、改库卡、任务板、后台命令、浮出栏 |
| `kb/`、`library/` | 知识库；文献库（含入库的行） |
| `reader/`、`preview/` | 阅读器（单独打包，第一次阅读才加载）；预览窗 |
| `settings/` | 设置各页、说明书、插件库、权限表 |
| `report/` | 深度调研报告页、图（`chart.ts`，报告页和 HTML 导出共用） |
| `concept/`、`format/` | 概念研究、排版两个旧流程的页 |
| `cite/`、`picker/` | 引文排版（citeproc-js，CSL 来源见 `cite/SOURCES.md`）；Word 插入引文的搜索窗 |
| `import/`、`metadata/` | 导入；联网补全的界面 |
| `shared/` | `ipc.ts`（唯一的 invoke 入口）、`controls.tsx`（下拉、弹层定位）、`marks.tsx`（图形）、`theme.ts` |
| `vendor/` | `pith/` 视觉方案已发版本，不手改；`engine-pdf-web/` 阅读器套件，Pith 自己存的一份 |
| `dev/` | `?mock` 的假后端，打包时剔除 |

## 后端 `src-tauri/src/`

| 模块 | 管什么 |
| --- | --- |
| `lib.rs`、`paths.rs`、`db.rs`、`common.rs` | `AppState` 和启动顺序、命令注册、数据目录、`Tx`、ULID。`AppHandle`、`App`、`WebviewWindow` 用 `crate::` 的别名（正式是 Wry，测试是模拟运行时） |
| `gateway/` | 模型网关：四种线协议、预设、价格、密钥、记账、`port`（旧流程用）、`mock` |
| `harness/` | Agent 循环、固定工具（`tools/table.rs`）、子代理（`crew`）、权限（`perms`）、ASK 卡、`brain`（模拟模型） |
| `chat/` | 对话：存、一回回答、实时状态、证据账、引用编号、压缩、后台的活、`changes/`（写工具怎么做怎么撤）、说明书 |
| `kb/` | 知识库：材料、段落块、检索、引用、对齐、种进来的各条路 |
| `web/`、`net.rs` | 联网：搜索、取回、快照、下载 |
| `pdf/` | 接 engine-pdf 的唯一一处：后台读字、Mathpix、给模型的工具 |
| `project/` | 项目、文件工具、沙箱、快照撤销、后台命令、交接、项目技能 |
| `engines.rs`、`plugins.rs`、`prompts.rs` | 装好的 `engine` 命令的工具；插件和技能；提示词库 |
| `library.rs`、`edit.rs`、`edit/`、`fields.rs`、`dedup.rs`、`search.rs`、`text.rs` | 文献库查询、写操作和 ⌘Z、字段规则、去重、搜索索引 |
| `reader.rs`、`reader/`、`store.rs`、`protocol.rs` | 标注和阅读位置；附件文件库；`rl-file://` 协议 |
| `import/`、`metadata/` | 导入、文献入库队列（`import/intake/`）、盯文件夹、联网补全 |
| `backup.rs`、`transfer.rs`、`transfer/` | 快照备份；整库导出、恢复 |
| `word/`、`agent/` | Word 集成；排版 Agent，另有全 App 共用的 `usage`（用量账本、月上限）和 `secret`（钥匙串） |
| `report/`、`concept/` | 深度调研报告；概念研究的 App 一侧 |
| `cli/`、`bin/pith.rs` | 命令行 `pith` |
| `local/`、`snapshot.rs`、`window.rs`、`preview.rs`、`fixtures/` | 本机向量和重排模型；换配色的网页截图；关窗口不退出；预览窗；模拟模式的合成网页 |

## 通用规矩

- 命令返回 `Result<T, String>`，错误是给用户看的中文。命令清单以 `shared/ipc.ts` 为准，Rust 一侧在各模块 `commands.rs`，两边一一对应。
- 数据库命令是 `#[tauri::command(async)]`；改内容的命令提交后更新搜索索引。
- 数据库打不开 App 照常启动，界面显示原因。退出时 `AppState::close` 把 WAL 并回主库，退出后的 `library.db` 单独拷走也完整。
- `search.db`（派生）以 `search` 名 ATTACH 到主连接；版本不对清空重建，启动时比对文档集合。
- `pdf-text.db` 以 `pdftext` 名 ATTACH：存每份 PDF 每页的字（识别贵，所以不和 `search.db` 合）。不进备份和导出；表变了把 `pdf/store.rs` 的 `VERSION` 加 1，打开时整个重读，不写 migration。
- 附件按 SHA-256 存、写入后只读。界面只经 `rl-file://localhost/<id>` 取，不暴露路径；只给 PDF 和图。网页的图、知识库的图是 `web-image/`、`kb-image/` 子路径。
- 旧流程里花钱的都是两段：`*_prepare` 先算要发什么、多少钱（不联网），确认后再调执行的命令。
- 只影响显示的偏好（标签栏开合等）用 `useStoredState` 存 WebView 的 localStorage，不进库不进导出。
- 弹层定位只用 `shared/controls.tsx` 的 `useAnchoredPop`；不用系统 `<select>`、`<datalist>`。藏着东西的外框用 `overflow: clip`，否则焦点落进藏着的面板会把整屏挪走。
- 文本框一律关 macOS 自动更正、大写、拼写、自动填充（`shared/plainInputs.ts`），作者名、DOI 原样存。
- 主窗口关掉 Tauri 的 `dragDropEnabled`：开着时网页里的 HTML5 拖放收不到。要「拖文件进窗口」就在网页里接 `drop`。
- 正式版用固定自签名证书签名：系统认成同一个 App，钥匙串里的密钥更新后还能读（第一次读问一次密码，点「始终允许」）。
- pdf.js 视图里一律 `content-box`（`reader.css`），否则画布比文字层小一圈、高亮错位；App 的 `.page` 会套到 PDF.js 的 `.page` 上，`reader.css` 里还原。pdf.js 资源由 `vite.config.ts` 的 `pdfjsAssets` 提供，`dedupe` 让 pdfjs-dist 只用 Pith 这一份。
- 阅读器套件改源码后跑 `scripts/engine-web.sh --build` 换掉 `dist/`、重写 `SHA256SUMS`；`dev`、`check`、`app:*` 先核对没被单独改过。
- 本机模型（`local/`）：用站主 `~/Documents/LLM` 里的向量（8081）和重排（8082）服务，只读那边的清单、只经它的 `scripts/llmctl.sh` 启停，用到才起、闲置 15 分钟停，只停自己起的。模式 `Real`、`Mock`、`Off`（`PITH_LOCAL_MODELS`，位置可用 `PITH_LLM_DIR` 改）。

## 视觉和引擎怎么接

- 视觉：`src/vendor/pith/` 是 Atelier 方案 `pith` 的已发版本（`VERSION`、`SHA256SUMS`），不手改；图形只从 `shared/marks.tsx` 取。同步照 `CLAUDE.md` 规则 9。
- 程序自己调的引擎（阅读器查找和导出、入库读 PDF、抓取取正文、知识库读文件和表格、概念研究的 Mathpix、报告和概念研究导出 Word、排版 Agent 的排版和核对）编译进来：`src-tauri/Cargo.toml` 里 `engine-*` 钉同一个 agent-engine tag，`crates/concept-engine` 也钉它。用的包：engine-core、engine-pdf（`pdfium`、`fake`，测试加 `samples`）、engine-web（`render`）、engine-txt、engine-excel、engine-word（不开 feature，测试加 `samples`：报告导出用 `neutral` + `create`（`report/word.rs`）；排版 Agent 用 `spec`、`plan`、`format`、`verify`、`checks`、`report`、`structure`（`agent/`）；知识库、抓取读 Word 用 `package` + `outline`；`crates/pith-word` 用 `package`、`xml`）。
- **现在钉 `v1.2.0`**（2.0.5）：三处写同一个 tag（`src-tauri/Cargo.toml`、`crates/concept-engine/Cargo.toml`、`crates/pith-word/Cargo.toml`）。要改引擎、tag 还没推时，在根 `Cargo.toml` 加 `[patch."https://github.com/elenskye/agent-engine"]` 指 `../agent-engine`，装正式版前拿掉。
- 模型用的工具走装好的 `engine` 命令（`engines.rs`）：第一次用到时读 `engine tools`，挑出不改文件、不出新文件的；出新文件的只在项目里的主对话给；网页引擎不给（联网插件自己的 `web_*` 存快照）；花钱的只给 `pdf_mathpix`（只在正式版）。和固定工具重名的让给固定的。重装 `engine` 后重开 Pith 就有新工具。
- 调用经 `engine call … --context -`：交 App 名、允许读的文件（模型写的 `PDF-12`、`FILE-3`、项目里的路径由 `engines::resolve` 换成真路径；哪些参数是文件只在 `engines::file_slots`：模板、对比的两份、要放进去的图片也算）、密钥、账本、覆盖（`word_edit`、`word_comment`、`word_compare` 写进文件的作者是 Pith）。附件放每次调用自己的临时夹，结果里的真路径换回编号。只出页图的（`pdf_render`、`excel_pages`、`word_pages`）只给看得了图的模型。
- Word 正开着的那份（同目录有 `~$` 锁文件）：Word 的写工具先 `check_only` 预览，逐段对照做成改动卡（`chat/opened.rs`，在 `ChatEnv::engine` 里等），站主勾了、Word 里关了这份才真写，照旧拍快照能「撤销这一回」。
- `engine` 没装、比 `MIN_VERSION` 旧、清单读不出：对话里没有引擎工具，提示和结果里也不提（`engines::has`）。
- 测试里 `Toolbox::main()` 用编进来的清单（`engines::built_in_manifest`），不看装没装。
- 花钱的账本是 agent-engine 的共用账本，Pith 只读自己名字的行（`agent::usage::Ledger::all`）计入用量和月上限，不另记。

## 模型网关

- 路径：Agent 循环 → `gateway::meter::send`（按最坏情况查月上限）→ `Model::send`（`HttpModel` 或模拟）→ 记一行账。
- 月上限只有 `agent::usage::fits` 一处查，对话、旧流程、估价都调它。
- 模型是站主在设置里填的；预设 = 模型 + 想多深 + 说明；「用在哪」若干格各选一个预设（`model.slots`）。
- **预设怎么挑只有一处**（`gateway::presets::choose`）：这段对话换过的 → 主角色的 → 「日常」。子代理用各自那一格；那格接口没密钥退回主模型。
- 私有数据（思考签名、密文）只回放给同一来源（同一家、同一个模型），换了就丢；Anthropic 只看是不是同一家，换 Claude 模型照发。
- **思考块绑着前文**：Claude 5 系的签名记着前面全部内容，前文变了再发就报错。`harness/bind.rs` 每次发之前和上一次比，从第一处不同起拿掉后面 Anthropic 的思考块。任何改发出去前文的地方（`clear`、`images::cap`）都走它。
- 开发版、测试、`?mock` 用模拟模型（不联网、账本记「模拟」）；正式版或 `PITH_REAL_MODEL=1` 用真接口。
- 密钥只经 `gateway::keys` 取；服务回的报错先遮密钥再截短。正式版密钥在钥匙串（`agent/secret.rs`）。人民币计价的接口按 `model.cny_per_usd` 折美元记账。

## Agent 循环和对话

- 一回回答在后台线程跑（`chat::run`），马上返回；界面轮询 `chat_live`，`chat_stop` 停。同一段对话同时只答一句：`Runs::claim` 先占位再存站主那句，占不到就不存。
- 工具接口是 `harness::tools::Env`：App 里是 `chat::env::ChatEnv`（不碰 Tauri，真实验收也用它），测试里是假的。
- 发给模型的对话只往后追加（`sent` + `transcript`）；`sent`、`transcript` 不给前端。
- 同一批工具：只读的并行，交付卡按顺序，ASK 卡最后过闸门等站主。
- **一支对话**：消息有 `parent_id`，`conversations.leaf_id` 是看着的那一支的末尾；`history()` 只走这一支。重答在站主那句下加一版；那一回改了文件且能撤销的，自动先撤销。
- **引用编号整段对话连着编**（`chat::numbers`）：模型写 `[P123]`（知识库）、`[W12]`（网页）、`[C1]`（计算），存的时候照这一支的表换成 `[n]` 写死。老对话第一次读时 `numbers::backfill` 重排，核对不上的整条不动。交付卡进知识库的正文、报告各自从 1 编。
- **证据账**（`chat::evidence`）：存回答时扫 `transcript`，记「真读到过」的编号和原话。只有工具真交回那一段原文才算（`evidence::delivered`）；正文里本来带的编号交回前换成全角（`kb::cite::defang`）。右栏、「审」、报告、`@` 旧对话只认看着的这一支（`evidence::on_branch`）。
- **压缩**（`chat::compact`）：到模型上下文 80% 先压，留最后两回，较早的交给这段对话的模型写摘要，存进 `chat_summaries` 后不再变（缓存稳）；原消息不改。反复压由 `compact::due` 控制。
- **一回之内收起旧结果**（`harness/clear.rs`）：只改要发的那份，`transcript` 原样。
- **被请的角色**（`ask_role`）和**子代理**：没有写工具、不能再派、不碰项目；一回最多请两次。子代理五种：查、搜、读、审、工（`harness/crew.rs`）。
- **后台的活**（`chat/tasks.rs`）：只给查、搜、读；做完要先 `Runs::claim` 才能存任务卡并接一回，占不到由当前回收尾时 `settle`；自己接的那一回不能再派后台的活。App 退出、恢复备份时还标着在跑的改成没做完，不重跑。
- **ASK 卡**（`harness/ask.rs`）：参数照 Claude Code 的 AskUserQuestion。先把这一回存下再等站主；卡有随机号，答的时候核对，对不上回 `CARD_GONE`。回答线程收尾靠 drop guard，panic 也不把对话卡死。

## 工具权限

- 写文献库、知识库、换预设等的工具归 `harness/perms.rs` 一处管：档存在设置 `agent.permissions`（never / ask / auto）；没存的能撤的 auto、不能撤的 ask，不能撤的写成 auto 也照 ask。不要在别处另开写入口，有测试扫源码守着。
- ask 先在回滚的事务里试写，不过就交回「没改：原因」不出卡；做的实现在 `chat/changes/`，每个领域一个文件管计划、做、撤。
- **花钱门槛只在 `perms::Spend`**：和 agent-engine 的规矩一致（一次超 $0.5 或算不出、这一类 24 小时合计超 $5 就问；会超月上限也问），和档无关。
- 子代理没有写工具；`report_write` 不归权限管，只有种进知识库那一步归。
- 插件关掉（设置 `agent.plugins.off`）对模型就是不存在：工具、技能名录、斜杠命令、权限表都没有，子代理和后台也一样；必带的 `basic`、`kb`、`project` 关不掉。

## 插件、技能

- 插件是文件夹 `src-tauri/defaults/plugins/<名>/.claude-plugin/plugin.json`（Claude Code 格式加一节 `pith`），`plugins.rs` 编进 App。`TOOLS` 里每个工具的 `plugin` 指它。流程图 `pith.flow` 由 `plugins::flow_problems` 核对，改了技能忘了改图测试会挂。
- 技能三处：自带（`插件:技能`）、站主的 `数据目录/skills/<类别>/`（类别见 `plugins::CLASSES`：对话用 `chat`、概念研究用 `concept`，格式各读各的）、项目里的 `skills/`、`.claude/skills/`、`.agents/skills/`。同名项目的盖过站主的。启动时 `sort_skills` 把旧的平铺技能分进类别。
- 站主的技能进整库导出；每天的备份只备数据库。

## 项目、沙箱

- **路径一律先规范化**（`project/roots.rs`）：拒 `/`、家目录、数据目录、`~/Zotero`、`~/Pith`、`~/Pith Dev`、`~/Library`、点文件夹等；禁区名单只有 `roots::off_limits` 一份，沙箱和文献入库也从它取；解软链接只用 `roots::real`。软链接指到项目外的不读。
- 项目模板是文件（`defaults/init/<类型>/`，`build.rs` 编进 App）。`init::create` 只往空文件夹或新文件夹写骨架，有东西的一个文件不加。默认位置设置 `project.home`；开发版、测试落在数据目录下，不写进 `~/Documents/Studio`。
- 「项目」插件只在项目里的主对话给。读写都先 `canonicalize`、必须在项目文件夹里；换掉已有文件要这一回读过且没变。同一项目同一时刻只一段对话能改文件（`project/workers.rs`，拿不到就排队）。
- **跑命令**（`project/sandbox.rs`、`risk.rs`、`shell.rs`）：`risk::assess` 先判，再进 `sandbox-exec`（现写 SBPL）。凭据名单 `SECRETS`、起不了的 `ESCAPES`（含各家 Coding CLI，规则 4）、写不了的 `GUARDED`。提交不经 shell，由 `risk::commit_plan` 认朴素的 `git add` / `git commit` 直接起 git。「像不像密钥」只在 `project/secrets.rs`；长输出落 `数据目录/runs/`。
- **快照和撤销**（`project/undo.rs`）：每个能改的文件夹一个 bare 影子仓库在 `数据目录/snapshots/`；什么算不拍只有 `undo::ignored` 一处；撤销不删新建的文件，只挪回或挪进 `trash/`。超过 30 天由 `sweep.rs` 清掉，撤不了会明说。
- 截本机网页（`project/page.rs`）和预览窗（`preview.rs`）都装 WebKit 内容规则：先挡一切，只放本机地址；地址一律过 `page::local_url`。
- 命令行 `pith`（`cli/`）：给外面的 Agent 只读查站主的知识库。库只读打开、不联网、不花钱、不带密钥；范围只是项目引用的库。用法只有一份 `defaults/skills/pith/SKILL.md`。
- 关窗口不退出（`window.rs`）：⌘Q 才退；退出时先停回答（没写完的存成「停了」），再停后台命令。

## 知识库、PDF、联网

- 检索：`kb::passages::sync` 切块 → `search.kb_fts`（按词）+ 后台补向量（`kb::index`）→ `kb::retrieve`（向量 40 块 + 按词 24 块，译本映射回原著，本机重排）。向量和重排只决定给谁看哪些段落，原文引用照旧确定性核对。本机模型不可用时退回按词，并告诉模型。
- 向量是派生数据，存 `search.db`，按模型 key 分开存，段落变了重算。
- 一份材料能进几个库（`kb_members`），同一来源 `(source_kind, source_ref)` 全库一份；再种一次是更新同一份，块按编号（`anchor`）对回，没改的块 id 不变、引用不断。
- 本机文件、网址、文件夹、图、表格的读入走各自的引擎，入口在 `kb/files.rs`、`folders.rs`、`images.rs`、`tables.rs`。图片材料的识别走 engine-pdf 的本机 OCR。
- 本机 PDF 只看不标注，模型用 `FILE-n` 读；文献库 PDF 用 `PDF-n`（附件号），只放行库里的。块不跨页，记物理页码。
- 页码一律物理页码（从 1 起），页标签另给。
- PDF 后台读字（`pdf::index`）逐页存、可续；扫描页本机识别。文字层碎成一两字一行的，开着 `pdfium` 用 PDFium 整行，仍碎当扫描页。
- 页图给能看图的模型（`gateway::images`）：存成文件，对话只记 SHA-256；一次请求最多带最近 16 张；看不了图的模型没有这些参数。
- 联网只在 Rust 里：做法以 `web/mod.rs` 开头为准。只取这段对话里出现过的网址，守 robots.txt，不取本机和内网；本机取不到才让 Tavily、Claude 抓。搜索优先用模型所在接口自带的，其次「联网搜索」那一格，再次 Tavily。
- 搜索花钱：Tavily 要先问的在子代理里不搜、交回 `OVER_THRESHOLD`；主对话出花钱卡，点头只放行这一次。
- 联网补全：只发标识和题名；没打开时 Rust 拒绝联网；后台一次一条，读库、联网、写库分开拿锁。

## 文献库、入库、备份

- 文献库 ⌘Z（`edit/undo.rs`）：改数据的命令走 `edit/commands.rs` 的 `undoable`，在 SQLite session 里跑，changeset 压进 `AppState.history`（最多 100 步，只在本次打开期间）。任何冲突整步不做并清空这一摞；放完查外键，多出悬空行也整步回滚。不记 `settings`、`field_sources`、`reader_states` 等；永久删除、导入、整库恢复不可撤。
- 字段来源高低：站主 > 查到的 = 导入的 > 模型 > PDF 属性；站主改过或清空过的谁都不换（`field_sources`、`edit::By`）。
- 文献入库（`import/intake/`）：队列加后台线程，每步写回状态，重开能接着做。命令只写队列；线程每步拿一次库锁，联网和读模型在锁外。一次打开第一次写库前备一份 `before-intake`。
- 不收的地方（`intake::forbidden`）：`roots::off_limits` 和当前数据目录，挪了地方的按里面的标志认。这些地方不让收也不让盯。
- 导入：先预览不写库；导入时先 `before-import` 备份，一个事务写入并核对，失败回滚并删掉新复制的文件。
- 恢复：来源在锁外先升到最新版本并核对；锁里停联网补全、库代号加一、清撤销记录和入库运行状态、做「恢复前」备份、整库复制、重建索引。主库打不开时原文件挪进备份目录再恢复，失败挪回。
- 整库导出带原件（`transfer/stores.rs`）：`kb/files`、`web`、`research/sources`、`concept/sources`、`chat-images` 抄进导出的 `data/`，`files.json` 记 SHA-256；恢复只认这五个文件夹里面的路径。不跟着导出的：`search.db`、`pdf-text.db`、`snapshots/`、`runs/`、`backups/`、引擎账本、钥匙串。

## 深度调研

- 插件 `research`：技能 `research:survey` 写方法，工具 `report_write` / `report_read` / `source_rank`。读进技能后要先问够三题（`harness/gate.rs`）才放行联网和派子代理。
- 报告（`crate::report`）：一段对话一份，每改一次多一版。`doc` 存原编号，`ledger` 存引到的原话，报告离开对话也能核。来源等级由程序照站主的可信度名单填，不收模型写的。
- **写入前核对**（`report::check`）：每个编号都得在这一支读过的账里；图上每个数必须在原文里。计算结果小数至少两位、至少三位有效数字。Rust 的 `check::number_text` 和前端 `numOf` 的「什么算数」必须一致。
- 报告页和三种导出都经 `render::view` 把编号换成 `[n]`。
- **导出 Word**：前端用报告页同一个 `chartSvg` 把每张图画成 SVG（当前配色的亮色、白底、去掉悬停小签、四边留白），画到 canvas 上转成 3 倍的 PNG（`report/figurePng.ts`），随 `report_export` 交给 Rust；`report/word.rs` 把 `render::document` 换成 engine-word 的中性文档交 `create::docx`：图是居中的图片、图题在下、数据表跟在下面。没交图的（测试、没有前端的调用）只写图题和表。概念研究导出也走它（没有图）。

## 旧流程（还没改成插件）

- 共用：模型经 `gateway::port` 发各自那一格的预设；先估价、确认后再发；模型输出只当数据，结构由 JSON Schema 和 Rust 反序列化定死，逐项核对才用。
- **Word 引文**：Word 里的宏（`src-tauri/word/`）只读写 Word → AppleScript → `pith-bridge.sh`（读 `service.json`，Pith 没开就启动）→ 本机服务 `127.0.0.1:<随机端口>` + 令牌（`word/service.rs`）→ `word::bridge` 刷新计划 → 前端 citeproc-js 排版 → 回到宏。Word 外直接改 .docx 副本，写完用独立解析器核对。文档里的数据：引文控件 `pith:cite:<ID>`、书目控件 `pith:bibliography`、数据部件 `urn:pith:citations:v1`。
- **排版 Agent**：只有两次模型调用（提炼要求、出计划），排版、校验、统计都是确定性的；校验器用另一套解析器。模型拒答直接报错让用户重试，不换模型。
- **概念研究**：文本（EPUB 或 PDF）解析 → 译本按章对齐 → 技能的步骤只有模型、查文献库、网页检索三种，所以发送前算得出每步发什么、最多花多少 → 每步输出核对后才进研究。重新解析（`concept/reparse.rs`）就地换文本、不存第二份，先做「导入前」备份、一个事务内重对锚点，中途出错整个回滚。
- 原文句逐字核对，找不到锚点的标「没挂上原文」。向量和重排只决定看哪些段落。

## 踩过的坑

- 项目里换掉已有文件，要这一回读过且没变，否则写工具拒绝（挡「覆盖没读过的文件」）。
- 沙箱里 `~/.ssh`、各家 Coding CLI 配置、引擎账本都读不到：加新的凭据位置要进 `sandbox.rs` 的 `SECRETS`，而不是靠模型自觉。
- `convertFileSrc` 会把斜杠编成 `%2F`，自定义协议先解码再认（`protocol::locate_any`）。
- `VACUUM INTO` 不能在事务里跑：「导入前」备份要在事务外做。
- 资源约束：M3 Pro / 18 GB，不常驻大模型或重型服务；PDF 文本提取按需、可取消。
