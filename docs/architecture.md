# 架构

> 哪块在哪、几块怎么接、代码里看不出的规矩。工程总约定见 `CLAUDE.md` 规则 5，表和数据放哪见 `schema.md`，怎么测见 `testing.md`，站主能做什么见 `requirements.md`，为什么这样选见 `decisions/`。

## 目录

- 根目录是 Cargo 工作区：`src-tauri` 加 `crates/` 下四个，输出在根 `target/`。
- `src/`：前端（React 19 + TypeScript + Tailwind v4）。
- `src-tauri/`：Rust 后端。`src/` 代码，`migrations/` 顺序编号 SQL，`defaults/` 编进 App 的项目模板，`word/` Word 一侧源文件，`fixtures/` 冻结的样本库和合成夹具，`vendor/pdfium/` PDFium 静态库（不进 Git）。
- `crates/`：`zotero-import`（只读读 Zotero 副本）、`pith-word`（Word 插件这一侧：引文、VBA 工程和模板；包和 XML 树用 engine-word）、`research-engine`（按量计费接口的出错、精确小数、文字折叠、合成夹具）、`concept-engine`（文本层：书解析成章、段落号、页码，中英对齐）。都不碰数据库和网络，模块表在各自 README。
- `poc/word-addin/`：早期引文验证，独立 pnpm 包，`pnpm check` 会跑它。
- `scripts/`：`install-app.sh`、`pdfium.sh`、`engine-web.sh`、`clean-build.sh`、`app-icon.sh`、`cite-render.ts`、`word-icons.*`、`word-pdf.sh`、`pdf-pages.swift`、`pdf-check.mjs`、`webkit-perf.swift`、`cloud-setup.sh`（不在任何流程里）。
- `local/`：本机私有，不进 Git。

## 前端 `src/`

| 目录 | 管什么 |
| --- | --- |
| `main.tsx`、`styles/` | 入口。`?mock` 装假后端；`?window=picker` 是 Word 插入引文的搜索窗。样式先引 `vendor/pith/pith.css` 再把 shadcn 变量指过去 |
| `app/` | 外框：顶栏、侧栏、对话历史、⌘K、`nav.tsx`（哪一屏、哪段对话、设置各页的名字和顺序 `SET_PAGES`；`openMap` 进导图页开某张）、`flush.ts`（退出前要存的登记处，见[窗口](#窗口和开机自启)） |
| `chat/` | 对话：输入框（`/` `@`）、回答（状态行连着同名格并格带次数、反方多模型分轮标模型名）、ASK 卡、改库卡、浮出栏、页边注；页头阶段标记（`pith-row`）悬停演生长动效 |
| `aside/` | 一次性的 AI 侧栏与小窗共用零件：`AsideChat.tsx`（对话记录、输入框、轮询）、`ReaderAi.tsx`（阅读器 AI 侧栏）、`refs.ts`（引用解析、选中字与可见段计算） |
| `mai/` | 脉页（`MaiScreen.tsx`、画布 `GraphView.ts` / `paint.ts`、力 `sim.ts` + `quadtree.ts`）和对话页右栏的局部脉（`LocalMai.tsx`） |
| `tmap/` | 思维导图页：`MapScreen.tsx`（换图、右键、导入清单）、`MapFormat.tsx`（格式栏）、`MapSources.tsx`（挂原文弹窗）、`MapAi.tsx` + `ai.ts`（AI 小窗、初始化面板，见[导图 AI 小窗](#思维导图)）；`editor.ts`（`MapEditor`：会话、选中、改树、提交文字、撤销栈，包一层 simple-mind-map，库在 `vendor/simple-mind-map/`），拆出的 `renderTree.ts`（主题色、布局参数、渲染树、编号签、重排动画）、`annotations.ts`（概要、外框、联系线）、`camera.ts`（看全、缩放、坐标、镜头动画）、`gestures.ts`（指针、滚轮、键盘、拖放和放下避让）；`layout.ts`（自动平衡分界、放下避让的纯几何）、`ops.ts`（不碰画布的小规矩）、`refs.ts`（拉入段落的首句）；`xmind.ts`（XMind `content.json` 来回转）、`source.ts` + `save.ts`（读存、存盘时机、冲突稿） |
| `source/`、`library/` | 原文面板（`SourcePanel.tsx`，`nav.openSource(material, passage?)` 打开）、引用和 Markdown 表格的小工具；文献库（含入库的行） |
| `reader/` | PDF 阅读器（单独打包，第一次阅读才加载；接了 `aside/ReaderAi`） |
| `concept/` | 读书的页（`Book.tsx`、`Reader.tsx`）和解析成文本的弹窗 |
| `settings/` | 设置各页、说明书、技能墙。工具开关在 `EngineToolsPage.tsx` 和 `PithToolsPage.tsx` |
| `cite/`、`picker/` | 引文排版（citeproc-js，CSL 来源见 `cite/SOURCES.md`）；Word 插入引文的搜索窗 |
| `import/`、`metadata/` | 导入；联网补全的界面 |
| `shared/` | `ipc.ts`（唯一的 invoke 入口）、`controls.tsx`（下拉、弹层定位）、`marks.tsx`（图形）、`theme.ts` |
| `vendor/` | `pith/` 视觉方案已发版本，不手改；`engine-pdf-web/` 阅读器套件，Pith 自己存的一份；`simple-mind-map/` 导图库，当自己的代码改，改了什么在它的 `PITH.md` |
| `dev/` | `?mock` 的假后端，打包时剔除 |

## 后端 `src-tauri/src/`

| 模块 | 管什么 |
| --- | --- |
| `lib.rs`、`paths.rs`、`db.rs`、`common.rs` | `AppState` 和启动顺序、命令注册、数据目录、`Tx`、ULID。`AppHandle`、`App`、`WebviewWindow` 用 `crate::` 的别名（正式是 Wry，测试是模拟运行时） |
| `studio.rs`、`originals.rs`、`sources.rs`、`store.rs` | Studio 的位置和骨架；文献原件（`Library/`）；网页和本机文件的原件（`Sources/`）；扩展名等小工具 |
| `notes/` | 笔记的校验、编号、批量写入、日志和撤回 |
| `studio_watch.rs`、`studio_index.rs` | Studio 文件监听、原件扫描调度、Markdown 的词索引、笔记向量和线的原样写法 |
| `graph.rs` | 脉：现算点和线（`graph_get`）、一段对话的局部脉（`graph_local`） |
| `activate.rs` | 激活：一句话找脉上相关的点（Pith 对话和 `pith_activate` 共用），见[激活](#激活) |
| `aside.rs` | 导图小窗与阅读器 AI 侧栏共用的内存房间（`Rooms`，同时只开一间）、回合执行、数据块与确认改到首页 |
| `maps/` | 思维导图，见[思维导图](#思维导图)：`mod.rs` 存取（列表、读、建、存、改名、删、收图片、路径检查）；`package.rs` `.xmind` 导入导出；`xmind8.rs` XMind 8 老图转成 `content.json`；`outline.rs` 导出 `.mm`、OPML、Markdown；`sources.rs` 挂原文（候选、只在挂的几本里找、编号归哪本）；`ai.rs` AI 小窗；`agent.rs` 给 Agent 读改（`markdown.rs` 画布 ↔ 带编号的 Markdown 合并、`patch.rs` 改动单、`tree.rs` 找主题和结构校验、`ojson.rs` 保序 JSON） |
| `gateway/` | 模型网关：四种线协议、预设、价格、密钥、记账、`mock` |
| `harness/` | Agent 循环、固定工具（`tools/table.rs`）、权限（`perms`）、ASK 卡、计算、子代理（`delegate.rs`）、对峙 Hook（`confront.rs`）、`brain`（模拟模型） |
| `chat/` | 对话：存、一回回答、实时状态、证据账、引用编号、压缩、`changes/`（写工具怎么做怎么撤）、写成 Markdown（`export`）、说明书 |
| `kb/` | 原文层：材料、段落块、检索、引用、对齐；`layer.rs` 自动收文献库 PDF、书和 `Sources/` |
| `local/` | 本机服务：向量、重排 |
| `web/`、`net.rs` | 联网：搜索（`search.rs`）、取回、找、快照；下载 |
| `pdf/` | 接 engine-pdf 的唯一一处：后台读字、Mathpix、给模型的工具 |
| `project/` | 项目、只读工具、引擎交回的文件写回、快照撤销（项目和 Studio） |
| `engines.rs`、`engine_tools.rs` | 对话接 `engine` 命令；引擎工具设置页的开关与用量 |
| `pith_tools/` | Pith 工具清单与分发，`mcp.rs` 本机入口、`remote/` 云端入口、`access.rs` 开关与次数、`engine.rs` 转出引擎工具 |
| `plugins.rs`、`prompts.rs` | Studio 技能；提示词库 |
| `library.rs`、`edit.rs`、`edit/`、`fields.rs`、`dedup.rs`、`search.rs`、`text.rs` | 文献库查询、写操作和 ⌘Z、字段规则、去重、搜索索引 |
| `reader.rs`、`reader/`、`protocol.rs` | 标注和阅读位置、阅读器 AI 侧栏（`reader/ai.rs`）；`rl-file://` 协议 |
| `import/`、`metadata/` | 导入、文献入库队列（`import/intake/`）、盯文件夹、联网补全 |
| `backup.rs`、`transfer.rs`、`transfer/` | 快照备份；整库导出、恢复 |
| `concept/` | 文本层的 App 一侧：存取、重新解析、命令（名字沿用 `concept`） |
| `reports/` | 报告：章节和大纲（`layout.rs`）、引用编号（`cite.rs`）、模板（`templates.rs`）、留底和记录（`record.rs`）、读回（`readback.rs`）、格式备注（`style_notes.rs`），见[报告](#报告) |
| `word/`、`format/`、`agent/` | Word 集成；学校规范排版（提炼规范、出计划、应用）；`agent/` 只剩全 App 共用的 `usage`（用量账本、月上限）和 `secret`（钥匙串） |
| `cli_tools.rs` | 命令行工具页：`Studio/CLI/` 里的 gcloud、Codex |
| `window.rs`、`autostart.rs` | 窗口、菜单栏和退出；开机自启 |
| `snapshot.rs`、`fixtures/` | 换配色的网页截图；模拟模式的合成网页 |

## 通用规矩

- 命令返回 `Result<T, String>`，错误是给用户看的中文。前端调用都在 `shared/ipc.ts`；Rust 一侧注册以 `lib.rs` 的 `generate_handler!` 为准（多数在各模块的 `commands.rs`，脉在 `graph.rs`，导图在 `maps/mod.rs`、`maps/sources.rs`，退出存盘的回执在 `window.rs`），两边一一对应。
- 数据库命令是 `#[tauri::command(async)]`；改内容的命令提交后更新搜索索引。
- `Tx` 用保存点，`RELEASE` 成功才标记已提交。离开作用域时仍未提交（含 `RELEASE` 报错），最外层执行 `ROLLBACK`，嵌套层回滚并释放自己的保存点。
- 数据库打不开 App 照常启动，界面显示原因。退出时 `AppState::close` 把 WAL 并回主库，退出后的 `library.db` 单独拷走也完整。
- 索引和 PDF 文字库的挂载名与重建规则见[数据结构](schema.md#数据目录)。
- 界面只经 `rl-file://localhost/<附件 id>` 取文件，不暴露路径；只给 PDF 和图。网页的图、原文层的图是 `web-image/`、`kb-image/` 子路径，原文层的本机 PDF 是 `kb-file/`，导图的图是 `map-image/<导图名>/<resources 下的相对路径>`（见[思维导图](#思维导图)）。
- 程序自己花钱的（转书的 `concept_text_prepare`）是两段：先算要发什么、多少钱（不联网），确认后再调执行的命令。
- 只影响显示的偏好（标签栏开合等）用 `useStoredState` 存 WebView 的 localStorage，不进库不进导出。
- 弹层定位只用 `shared/controls.tsx` 的 `useAnchoredPop`；不用系统 `<select>`、`<datalist>`。藏着东西的外框用 `overflow: clip`，否则焦点落进藏着的面板会把整屏挪走。
- 文本框一律关 macOS 自动更正、大写、拼写、自动填充（`shared/plainInputs.ts`），作者名、DOI 原样存。
- 主窗口关掉 Tauri 的 `dragDropEnabled`：开着时网页里的 HTML5 拖放收不到。要「拖文件进窗口」就在网页里接 `drop`。
- 正式版用固定自签名证书签名：系统认成同一个 App，钥匙串里的密钥更新后还能读（第一次读问一次密码，点「始终允许」）。
- pdf.js 视图里一律 `content-box`（`reader.css`），否则画布比文字层小一圈、高亮错位；App 的 `.page` 会套到 PDF.js 的 `.page` 上，`reader.css` 里还原。pdf.js 资源由 `vite.config.ts` 的 `pdfjsAssets` 提供，`dedupe` 让 pdfjs-dist 只用 Pith 这一份。
- 阅读器套件改源码后跑 `scripts/engine-web.sh --build` 换掉 `dist/`、重写 `SHA256SUMS`；`dev`、`check`、`app:*` 先核对没被单独改过。
## 窗口和开机自启

- `window.rs` 在 setup 末尾显示主窗口。带 `--hidden` 且建成菜单栏图标时保持隐藏。无可见窗口时切到 `Accessory`，重新显示时切回 `Regular`。
- 退出存盘（`window.rs`）：⌘Q 和菜单栏共用 `Flush` 的就绪、等待、退出三态。主窗口已加载才发 `app:flush`，另开线程等 `app_flushed(ok)` 最多 2 秒，只收当前等待中主窗口的第一份回执，重复请求共用首个等待。首次收到 `false` 则回到就绪、记下失败并唤回窗口。再次请求仍发事件，有回执或超时都进入退出态。窗口不在、未加载或发事件失败就直接退出。
- 前端各屏经 `app/flush.ts` 的 `onFlush` 登记，`App.tsx` 收到事件后并行跑完全部存盘函数，有任何一个抛错或回 `false` 则回执 `false`。导图分别登记「提交正在改的字 + 立即存盘」和补存待存稿。
- `autostart.rs` 用 LaunchAgent 的 `<identifier>.autostart.plist` 表示开关，入口是 `autostart_status` 和 `autostart_set`。正式版写 `~/Library/LaunchAgents/`，其他构建写数据目录里的 `LaunchAgents/`。启动参数为 `--hidden`，App 挪过位置后刷新可执行文件路径。

## Studio 和原件

- `studio.rs` 统一解析 Studio 位置，启动和换位置时补骨架。外部对话的 `AGY/`、`Other/` 按需创建。启动和恢复后由 `project::init::adopt` 认回项目。
- 文献原件经 `originals::file` 读取，写入经 `stage` 和 `place`。网页和本机文件的原件走 `sources.rs`。命名、去重与找回规则见[数据决定](decisions/data.md#原件)。
- `notes::commit_files` 统一提交笔记、对话摘要和 MCP 技能写入。拿 `notes::WriteGuard` 后拍快照（`require_undo` 的写拍不成就不写），旧版复制进 `.pith/.write-<日志号>/` 并先记 `origins.json`（`old-N` 对应原位）；原地改的新内容写在同目录的隐藏临时文件里、一次 `rename` 盖上去（正本没有不在的一刻），新建、改名的经暂存换入；失败用暂存的旧版换回。提交后记日志、更新索引。写到一半崩溃留下的暂存（`.pith/.write-*`、同目录的 `.write-*.pith-write.tmp`）放了一天以上的，下次往那个目录写时、启动时清（`notes::clear_stale_writes`）：先核对原件，认得原位、父目录是实际目录、原位空着且日志未记成才用硬链接无覆盖放回，认不出或不能确认的保留不动。写锁用进程内的 `notes::WRITING` 和跨进程的 `flock`，磁盘位置见[数据结构](schema.md#studio)。日志撤回（`notes::log_undo`）前逐级查这一回每个文件所在的文件夹，哪一级换成了软链接就不撤。
- `studio_watch.rs` 用 `notify` 递归监听 Studio 根，Studio 之外的入库文件夹单独监听一层。事件按 `studio_index::TREES`（`Notes/`、`Chats/`、`Skills/`、`Reports/`、`Maps/`）交给索引，`Library/` 交原件扫描；`Sources/` 先 `sources::relocate` 认回挪过、改过名（含只改大小写）的原件，认回的新位置并进这一批，再 `kb::layer::sync_paths` 只同步动过的路径（大小写对不上的路径当不存在；`Sources/Web/search/` 下查不到网页记录的孤儿快照跳过、文件留着）；认回没扫完这一批留着重试，不往下同步：第 n 次失败后隔 1.25 秒 × 2^(n−1)、最长 5 分钟，等的时候新事件只并进这一批、不提前，成功一次或换了 Studio 归零（`studio_watch::sources_retry`）；每领一份前看停止。原文同步成功发 `source-layer-synced`：叫醒 PDF 读字和向量后台，前端让 `["graph"]` 缓存作废；入库文件夹叫醒队列。节流、补扫和锁竞争见[文件监听](decisions/data.md#盯-studio-和入库文件夹)。
- `studio_index.rs` 收 `Notes/`、`Chats/` 的 Markdown、`SKILL.md`、`Reports/**/*.md` 和 `Maps/<名>/content.json`（`Maps/` 下的 `.md`、包里别的文件不收，顶层单个 `Maps/<名>.json` 作兼容入口照收；只取 `title`、`text`、`content`、`labels` 的字，原文编号只从真主题的 `pith.refs` 读（`maps::sources::topic_refs`）、写成 `[P12]`，题名是导图的名字），每份记下线的原样写法（`studio_links`）。按词找（`pith_search`、`studio_search`）只找笔记、对话、技能；报告和导图供脉和激活用。词索引沿用 `search.rs` 的分词，向量只给笔记的 `claim`、`answers`，服务未就绪时先建词索引，30 秒后再补向量。增量扫描收一个范围前先逐段核对大小写（`studio_index::exact_case`）：只改了大小写的旧拼法当已经不在、旧行删掉（只差 Unicode 归一的不算）。查相似笔记取余弦相似度至少 0.75 的前 5 篇，向量不可用时按词取前 3 篇；没有编号的笔记交回路径（`Notes/…md`），合并的 `drop` 也认这个路径。
- 监听发现外部改动才另记日志。同进程以 30 秒内的写入记录去重，跨进程以日志最近 60 秒的路径与内容哈希去重。`Chats/Pith/` 的导出由 `chat/export.rs` 在后台写，不计外部改动。

## 脉

- `graph.rs`（命令 `graph_get`）每次现算、不存，读 `search.studio_files`、`search.studio_links`、原文层和 `item_openalex`。回收站里的条目和永久删掉附件留下的 `attachment_gone` 材料不出现在脉上，条目从回收站恢复后回来。点的 key：笔记、对话是相对 Studio 的路径；报告、导图是 `Reports/<名>`、`Maps/<名>`（顶层一项）；原文属于文献库条目的按条目 `item:<uid>`，`Sources/` 的网页、文件 `source:<材料 uid>`。技能不是点。每个点带 `created`（建立时间：笔记、对话取 `studio_files.created`，报告、导图取文件夹里最早的一份，原文取进原文层的时间），给按时间重放。`graph_local { uid }` 给对话页右栏：中间是这段对话（还没写进 `Chats/Pith/` 就照对话现拼），亮着的是它引过的原文（看着的这一支回答里的 `cites`）加上脉上和它直接连着的点，灰的是每个亮点最大的两个邻居、一共最多十个。
- 线：`link` 双链认笔记编号、文件名（不带 `.md`）、带路径的写法，文件名重了笔记优先；`cite` 把 `[P]`、`[W]` 编号经段落、网页块找到材料再找到点（正文、头部 `sources`、导图 JSON 里的字）；`wrote` 是对话头部 `notes` 写出的笔记；`paper` 是论文间引用（文献库条目经 OpenAlex 记下的 `referenced_works`，两头都在脉上时连 A → B，不为库外论文造点，画法同 `cite`）。
- 大小 = 编辑次数 + 被几个点连过来（同一个点只算一次）。编辑次数：笔记取头部 `edits`（至少 1）；报告、导图数 `.pith/log.jsonl` 里碰过那个文件夹的记录（撤回不算，至少 1；导图编辑器自动存盘，同一张图同一个小时里的存算一次）；原文、对话是 1。

### 脉页

- Canvas 2D，`GraphView` 管模拟、镜头、手势、焦点和动画，`paint.ts` 只画。点按半径排前 30% 近、中间 40% 中、其余远，三层的透明度、虚化、大小照方案 `DESIGN.md`「脉的图」；虚化的点用离屏小图（按层、颜色、半径档缓存）贴，名字测宽后缓存成小图。
- 力照 d3-force：斥力 Barnes–Hut 四叉树（θ = 0.9），碰撞用网格，velocity Verlet。第一次打开预热分帧（每帧约 8 毫秒），冷下来后看全一次；冷了就停帧，只有交互、动画时才画。缩放 0.25–4，图大到 0.25 也装不下时下限放宽到刚好看全。
- 名字：近层的、放大后中层的；按亮着的、悬停的、点大小依次占位，和已画的名字撞上就不画（几千个点时才用得上）。
- 量帧：开发版 `?mock&graph=3000&perf`，页角出帧数，`window.__maiPerf.frames` 有每帧的模拟、绘制毫秒。3000 点 6199 线（无头 Chrome，2× 屏）：拖画布每帧约 2.5 毫秒，拖一个点约 6.7 毫秒，都是 60 帧；6000 点拖点约 14 毫秒。
- 数据：`graph_get` 和 `graph_local` 用 react-query 缓存（键 `["graph", …]`），`studio-changed`、`library-changed`、`source-layer-synced`、对话答完时作废。`graph::log` 在库锁外先读日志，再进锁现算（`build_with`、`local_with`）；邻接表一次建好（`Graph::links`），旧对话里写坏的编号跳过。刷新按点的 key 恢复点亮并设为已完成；画布尺寸为 0 或页面藏起时停帧、放掉拖拽，回来时只给藏起那一刻已开始、未结束的点亮、重放和镜头动画补时。
- 看全：`GraphView.fit` 读间距变量算出的 `scroll-padding` 作基准，再按实际矩形让开右侧调节栏和底栏。窄窗调节栏在底部浮起，镜头不扣右侧栏宽。手动缩放、平移后取消待做的自动看全。
- 卡片：对话和导图标题共用 `latestOnly`，切页或卸载时取消，查询回来先查请求是否有效。导图文件夹经 `nav.openMap` 先写 `pith.map.last` 再进入导图页，`Maps/` 顶层单个 `.json` 的兼容点交给系统打开；报告点的标题经 `reports_open_latest` 用系统默认程序打开最新一版 Word。

### 激活

- `activate.rs`：一句话进来，四路候选——笔记向量、Studio 词索引（笔记、对话、报告、导图；先整句取最多 24 条文件命中，不够再按词补（`studio_index::query_kinds_loose`），整句的排前面；同一张导图、同一份报告合并后至多 12 个点）、原文段落向量、原文段落按词——各取至多 12 个，按名次融合（RRF，k = 60）取前 16 个送本机重排（低于 0.05 的丢掉），默认交回 8 个点。`mode`、`reranked` 照实报。
- 时间：先取按词结果。本机服务探测、向量各批及超长重试、重排各批、可选的脉图查询、取 Studio 位置（`activate::studio_until`）和激活内的应用库锁共用一个绝对截止时间（`activate::BUDGET`，4 秒）。`LocalModels::ready_until` 只探测已开着的服务，两次探测合计最多 2 秒。每条 HTTP 请求按当时的余量设超时；向量来不及就用按词结果，重排来不及就留融合顺序。到点停止等被占用的应用库锁，按词查询仍可立即拿空闲锁；还在跑的 SQLite 查询到点打断（`activate::bounded` 用 `interrupt`，按词那步至少给 1 秒），这一步算来不及；取 Studio 到点时，对话里放弃并记日志，MCP 的 `pith_activate` 报 `locked`；只有同步读文件仍可跑完。冲突稿（带 `.pith-conflict.json` 的导图）不进按词结果，也不当邻居。
- 排序分三档：正常的、`as_of` 过期的（标「截至 …，可能已经过时」）、被别的笔记 `supersedes` 的（标「已被 … 推翻」）。沿每条取代关系补齐所有后继，遇到已经收过的就跳过；补来的也按自身档位排，标 `via: supersedes`。日期格式见[数据结构](schema.md#约定)，年补到年底、年月补到月底，早于今天往前 12 个月算过期（2 月 29 日往前一年取 2 月 28 日）。
- 截到上限（`limit` 取 1–20）：先按顺序收前两档；被推翻的等至少一篇取代者已经留下才收。收到没有进展时找放得下的取代环，整圈留下再接着收。
- 交回的点怎么读：笔记给编号，对话给路径，报告给命中那一章的路径，导图给导图名，原文给 `P` 编号。MCP 版末行提示笔记、对话、报告用 `pith_read`，导图用 `pith_map_read`（`map` 填导图名），原文编号用 `pith_read_source`。
- 前 3 个点各带脉上连着的最多 2 个（共不超过 5 个，标 `via: neighbor`、`of`）：原文邻居给第一段 `P` 编号，报告邻居给它在索引里的第一章，导图邻居给导图名；截掉的点不由邻居加回来；被推翻的邻居只有推翻它的那篇在结果里才带，带上也标「已被 … 推翻」。
- `<脉>` 整块用对话的估法（`agent::usage::estimate_tokens`）不超过 1500 token，按完整条目取舍，放不下的邻居整条不要；题名截到 80 字、位置截到 60 字、推翻名单最多列 3 篇。
- Pith 对话：站主每一句发出前（`chat::body::activate_last`，接着写的一回不做）激活一次，结果包在 `<脉>…</脉>` 里放在那句前面，写进存下的 `sent`；界面看的 `text`、系统提示都不动，缓存照旧命中。只做一次（body 记 `activated`，写回在一个 `Tx` 里），Pith 自己的命令（`/init`）不做；什么都没找到、出错了不放；激活完已经点了停止就什么都不写。重答（`retry_in`）时字、命令、引用都没变就沿用原消息的 `body`（连 `sent`、`activated`），改了字才重新拼、重新激活。
- MCP：`pith_activate`（免费、只读，默认对各家开）。真服务（向量、重排都开着）下 61 篇笔记约 0.47–0.62 秒（`real_activation_time`）。

## 思维导图

- 正本和字段见[数据结构](schema.md#导图正本)，为什么这样做见[导图决定](decisions/map.md)，vendor 里改过什么见 `src/vendor/simple-mind-map/PITH.md`。
- 命令：`maps_list`、`map_read`、`map_create`、`map_duplicate`、`map_save`、`map_rename`、`map_delete`、`map_image_put`、`map_import`、`map_export`（`maps/mod.rs`，复制整包资源、导入导出的活在 `package.rs`），`map_source_candidates`、`map_source_search`、`map_refs`、`map_source_where`（`maps/sources.rs`），`map_ai_open`、`map_ai_send`、`map_ai_live`、`map_ai_stop`、`map_ai_clear`（`maps/ai.rs`）。
- 路径：读写前从 Studio 根逐段查 `Maps`、导图文件夹、`resources`、目标文件都不是软链接（`studio_index::current`），打开时 `O_NOFOLLOW` 再比 dev / ino；取图交回已打开的那个文件。
- 存：经 `notes::commit_files`，拿 Studio 写锁、拍快照、写日志；原地替换（旧版先复制进暂存，新内容写同目录的隐藏临时文件，一次 `rename` 盖上去，正本没有不在的一刻）。界面存盘拍不成快照照样存，这条日志撤不了；Agent 写（`pith_map_edit`、`pith_map_patch`）拍不成快照就报错不写。每次存带上次读到的戳（文件签名），对不上不写；存之前过结构校验，不过就退回一句原因。改名、删除先打开日志再动文件，日志写不成时报「已改名 / 已移到废纸篓，日志没写成」。
- 名字：先去控制字符再裁空白；撞名加「 2」（太长先截）；新建、Agent 新建、复制、导入共用 `unique_name`。只改大小写算改名；旧拼法还能打开时重扫 `Maps/`，索引按实际目录项更新。
- 图片：`map_image_put` 收 png、jpg、jpeg、gif、webp，20 MiB 封顶（读之前先看长度），拿写锁。`rl-file://localhost/map-image/<导图名>/<文件>`：前端 `mapImageUrl` 只经 `convertFileSrc` 编码一次，`protocol.rs` 解一次；`<文件>` 是 `resources/` 下的相对路径，可带子文件夹；svg 也给，响应带 `Content-Security-Policy: sandbox`；地址不对、文件不在、软链接一律 404。
- 导入（`package.rs`）：按原始条目名查，不收出包的路径（`..`、绝对路径）、隐藏文件、`__MACOSX`（不分大小写）、重名、只差大小写、父目录大小写不一、软链接条目；单个文件 200 MiB、合计 1 GiB、两万个条目封顶，流式写进暂存；XML、Markdown 建树 200 层封顶。整包在 `Maps/.import-<26 位 UID>.pith-map.tmp` 里解包、转换、校验。没导完、没复制完留下的 `.import-*`、`.duplicate-*` 暂存在下次导入时、启动时（写锁空着才清，`studio::on_startup`）清掉（`package::clear_stages`），只清符合这个命名的实际目录，UID 过 `common::is_uid`。XMind 8：不同目录下同名的图各起唯一名字（`pic.png`、`pic 2.png`），缺的图计进「没带过来的」，元素按 XMind、XHTML、XLink、SVG 的命名空间认。
- 复制（`map_duplicate`）：校验传入的正本，在 `Maps/.duplicate-<26 位 UID>.pith-map.tmp` 里写正本、按相对路径复制原图的 `resources/`。资源沿用导入的大小和条目上限，逐层检查实际目录、文件，遇软链接或复制失败就清理暂存。复制与导入共用 `publish`，一次 `rename` 放入 `Maps/<名>/`，记 `create` 日志并更新索引，日志写失败就移回暂存。拍不成快照也能建图，拍成后可撤回整张图。
- 导出：`.xmind` 把文件夹装回去；`manifest.json` 用 `ojson` 找到顶层 `file-entries` 补多出的图（没有这个键就在顶层加，别的字节不动），Pith 里新建的图新写 `metadata.json`、`manifest.json`。先写进排他创建、带 uid 的同目录临时文件，成了再 `rename`，失败只清这次的。`.mm`、OPML、Markdown 只导当前那张画布（序号越界报错）：字、备注、链接、标记、标签，画得出来的概要主题当作被概括范围所在父主题的子项排在后面；联系线、外框、样式、图不出。
- Agent（`agent.rs`）：`pith_map_read` 交回 `rev`，由实际导图路径、正本戳、画布下标和 id 签出（正文第一行写明改的时候放进参数 `rev`）。卷能打开的大小写、Unicode 归一别名都按实际目录项取路径。`pith_map_edit` 改已有的图必须带，在写锁里核对，对不上交回 `stale`；`pith_map_patch` 的 `rev` 可选，带了就核对；`create` 不用带，收 `palette`（`ink` / `branches`）写进画布的 `pith.palette`。`pith_map_edit` 的 `sources`（3.4.0 第 6 期）给这张画布挂原文：只收 `sources::candidates` 里有的 key（和界面「挂原文」同一份），有空白、非字符串或不认得的 key 就整份退回；追加在已挂的后面、不重复，新建时挂在第一张画布；`pith_map_search` 不带 `q` 或 `map` 可列能挂的原文（可按题名筛选，100 本一页，给了 `map` 就标挂没挂）。Markdown 合并认主题编号（id 开头 6 位起、撞了加长）：没写编号的行是新主题，没出现的编号连子主题删掉，行首行尾的空白不算改动；不认得的字段、样式、位置、图片、标记原样带着；写锁里读正本、合并、整份写回，日志记是哪家客户端，没变不写。Markdown 的字面转义：`\`、`[`、`<`、`^` 处处转义，行首的 `#`、`-`、`>` 转义，换行写 `<br>`；新主题可以自起 `^名字`，同一份稿里的概要、外框、联系线引用它；富文本标题字没变就不动 `attributedTitle`。改动单的值查白名单（尺寸收数或「数字 + px / pt」，线宽可为 0、字号要大于 0；数字字重转成字符串再查；类名、结构名查枚举，收真图里有的 `handdrawn-*`），标题、备注、标签、联系线标题 4000 字封顶，整单 500 条、1 MiB。挪、删附着主题时，概要、外框的范围缩到剩下还在的主题，一个都不剩才删（连同指向被删概要的联系线）。改动单不设画布的布局选项。
- 导图 AI 小窗（`maps/ai.rs`，3.4.0 第 6 期；小窗共用零件在 `aside.rs`：房间 `Rooms`、回合 `spawn`、数据块 `data_block`、确认改到首页 `confirm_elsewhere`；为什么见[导图决定](decisions/map.md#导图里的-ai)）：
  - 每次开窗以随机 `session` 调 `map_ai_open`，绑定导图和画布（和阅读器侧栏共用 `aside::Rooms`，同时只开一间，关房错误码 `AI_SESSION_CLOSED`）。所有小窗命令带该标识。发话只认打开的这一间且一次只答一句。`map_ai_clear` 先叫停这一间，再拿 `notes::WRITING` 等已在写的落盘并记完戳，最后清 `history`、`shown` 和 `live` 并交回全部戳。⌘Q 或菜单退出时和首页共用收尾时限，等模型与搜索用量记账。红点关闭只隐藏窗口。
  - `map_ai_send` 记下就返回，后台线程跑 `run_turn` → `harness::run_main`（用途 `map_ai`，无对峙 Hook），界面每 300 毫秒轮询 `map_ai_live`，`map_ai_stop` 置停止标记。初始化校验四种类型，把书名、导图名、画布名和范围放进转义过的 JSON 数据块，界面气泡只显示种类和范围（`init_shown`）。点评这一回不给写工具。
  - 模型用设置里的「导图」，空着或不能用就退回「对话」。`MapEnv` 给共享工具传入本回范围。两件写工具按实际目录项和画布 id 校验，带本回读出的 `rev` 进写锁复核身份、版本和取消状态，写图前去掉画布上本来没有的 `W..` 编号（画布上已有的照留）。`pith_map_search` 在小窗里只认眼前这张画布、`q` 必填（不列全库）。读原文只收这张画布挂的材料，对照译文也查归属。搜索、读取 Studio 内容限 `Notes/`，技能经 `pith_skills`。
  - 联网搜索同批串行过月上限、付费门槛和记账，按 `map_ai` 记。过门槛时交回工具错误，状态行提示「要确认 · 到首页」。搜索结果不存快照、不进原文层，只在这一窗按 `1.`、`2.` 顺着编号，不编 `[W..]`（要留出处写网址进备注）。
  - 工具箱 `Toolbox::for_map`：`calculate` 加 `MAP_TOOLS`（导图四件、`pith_read_source`、`pith_web_search`、`pith_search`、`pith_read`、`pith_skills`）里 Pith 这一家开着的；没有引擎工具和对话自留的其他工具，`delegated` 为真（写工具只给 Auto，`calculate` 不编号，问不了站主）。
  - 系统提示（`ai::system`）给画布位置、工具清单和规矩，另一块用站主在设置 › Agent「怎么做事」写的那段。书名和初始化范围只进初始化数据块，范围用来选材。
  - 前端（`MapAi.tsx`、`ai.ts`，对话页共用 `src/aside/`）：⌘J 或 AI 按钮开合。位置大小和固定开关记在 `localStorage`。发之前提交正在改的字并存盘，回来核对会话和编辑器。小窗轮询、`studio-changed`、回到前台都可触发查戳。镜头「看全」和 `reveal`（`camera.ts`）让开格式栏和 AI 小窗（`.m-ai`，取旁边剩下最大的一块，剩不到三分之一不让）。
  - 撤销一步：后端在写锁内把写成功的正本戳登记进 `live.writes`，回合结束也带回；前端读到磁盘版后按戳归入唯一回合，只有命中的版本走 `MapEditor.adopt`。同回连续写算一步，字段面板推迟重读时保留待接收的戳。外部版本走 `load`；本地也改过时先另存冲突稿。
- 前端存盘（`save.ts`、`source.ts`）：停手 3 秒存（正在原位改字时先不带没提交的字），换图、离开、失焦、隐藏、关窗口、导出、退出前先提交再存；写和查在一把锁里排队；撤销栈 100 步。窗口回到前台或收到 `studio-changed` 时查戳，字段小窗开着就推后，已经发出的读取回来也先不换图，关窗后补查。打开和安静重读用和快照一样的序列化作基线，版本戳取后端的值。
- 冲突：戳不符时本地无改动就重读，有改动就用 `map_duplicate` 建「<原名> 冲突稿」（原名截到 76 字，资源地址沿用），等待期间再改用 `map_save` 更新同一份正本，然后换磁盘版并报冲突稿的名字。冲突稿文件夹里放隐藏标记 `.pith-conflict.json`（`{"from": 原图名}`，`maps::CONFLICT_MARK`，不进索引、导出 `.xmind` 不带）：冲突稿不进激活（脉页、导图列表照常有它）；存冲突稿时先从原图的 `resources/` 补正本里引用、自己没有的图（只补平铺的图片文件、20 MiB 以内，补不上只记日志，`maps::fill_images`）；改名就去掉标记，当成留下的正常导图。老的冲突稿没有标记。显式存盘在排队前记下冲突状态和次数，排队时已有或遇到冲突就回 `false`，依赖存盘的切图、导出、删除等停下，闲时存盘继续。
- 换图：目标正本解析、画布转换成功后才换会话，重读也先转换再换底稿、树和历史。画布按 `sheet.id` 找，找不到退回下标（上次位置在 `localStorage` 的 `pith.map.last`）。切图、切画布或离页一开始就作废编辑信号，选图、粘贴、挂原文等迟到的回写和错误随之丢弃，取消切换后另开信号。离页先提交文字、停存盘定时器、定住快照，再解绑并销毁；快照出错仍清理、存盘回失败，未存稿留待再进导图页或退出前补存。
- 渲染：`renderTree.ts` 经 `inkOn` 按底色选默认字色，默认对比达到 4.5 就沿用，否则从默认字色、纸色和墨色里取反差最大的一种，显式字色优先。`insertImage` 设 `revealNext`，渲染后按主题新尺寸和可见区域平移镜头。「挂原文」加号沿用 `--tm-mark-size`。
- 布局选项：`xmind.ts` 读写，排版在 vendor 的 `layouts/Pith.js`（`opt.pith.align`、`opt.pith.balance`），平衡分界和放下避让在 `layout.ts`。自动平衡保持组内顺序，按各枝高度找两边高度差最小的分界，逆时针的前一段在左。关平衡时按屏上的左右把一级分支重排为右组、左组，各组顺序照旧，存成 `org.xmind.ui.map.unbalanced` 加 `right-number`；再开按新顺序用标准 `org.xmind.ui.map`。重排和开关并进同一步撤销。
- 排版与避让：思维导图左右分别计算对齐列宽，跳过手动定位的主题及其子树，子树从该主题排起。量平衡用的枝高和避让外框时跳过独立定位的后代及其子树。组织结构图竖排到概要范围末端时，按概要渲染边界和概要主题高度给后续兄弟留位。分支自由布局开、主题层叠关时，放下的一枝压到别的主题（同枝兄弟、父主题、别的枝和其中独立定位的后代、游离主题、中心主题；`layout.ts` 的 `avoidObstacles`），就沿垂直于拖动的方向推到最近的空处，只挪刚放下的这一枝（420 毫秒重排动效，减弱动效直接到位），并进同一步撤销；打开已有重叠的图不挪。子主题上单独设的结构原样带着，先不画。

- 原文小方块由 `refSources` 按材料所属原文点分组，保留每组在主题 `pith.refs` 里最先出现的编号。指针抬起时，拖动仍走编辑手势，单击把编号交给[书阅读器和原文面板](#文本层书)。离页存盘销毁编辑器时另在内存记下当前画布的平移和缩放，回到同一画布时恢复。

## Pith 工具与 MCP

- 两个 MCP 口共用 `pith_tools::mcp::request`。Pith 工具定义在 `pith_tools/specs/`（这里是清单正本），按 agent-engine 的 `ToolSpec` 校验参数和补默认值。Pith 工具自身不调语言模型。写工具的快照规则见[项目决定](decisions/project.md#studio-的快照)，导图的见[思维导图](#思维导图)。
- 共享清单共 34 件，含 Studio、原文、导图、报告、学校规范排版、文献库的八件和联网的三件。清单正本为 `src-tauri/src/pith_tools/specs/`。
- 外部各家默认给 26 件。`pith_web_fetch`、`pith_web_find` 开，计费的 `pith_web_search`、六件文献库写工具及 `pith_map_patch` 关。各家还可使用获准的引擎工具。
- Pith 对话和 MCP 共用清单与工具实现。对话直接调用 Rust，默认给 33 件共享工具，`pith_save_chat` 默认关。读取权限和开关后再组清单；对话按需附页图、记证据账、确认写入和计费。Pith 对话和 MCP 的 Pith 家按同一规则筛引擎工具，项目对话再加出新文件的引擎工具。
- `pith_search` 和 `pith_activate` 的检索范围不含 `Projects/`。
- `pith_read` 读笔记、对话、报告和 `Projects/` 里的文本文件，超过 8 MB 的退回、让用 `txt_read` 分段读（每页都整份读、还占着写锁）。
- `pith_read_source` 给物理页码或段落位置。`passage` 配 `scope=chapter` 从该段读到章末，限长时返回 `next_passage`，用它作下一次的 `passage`。整份给全文的短材料（多于一章、总长在整份的上限内）按章读完一章时，`next_passage` 指到下一章第一段（`kb::read::whole_next`）。
- 本机 MCP 用同一个可执行文件加 `--mcp`，标准输入输出逐行传 JSON-RPC。GUI 启动、换 Studio 时写 `pith-mcp` 启动脚本（先写临时文件再改名，脚本被换成软链接时换掉的是链接本身），非空的 `PITH_DATA_DIR` 一并写入。工具进程只打开现有库，缺库或待升级时请先开 App。每 5 秒看工具列表是否变化，变了发 `notifications/tools/list_changed`。
- 引擎工具另由 `pith_tools/engine.rs` 调 `engine`。按家缓存可用清单，开关文件 `callers.json` 的内容、`engine` 二进制的路径、大小、inode、修改时间任一变了就清掉缓存（`Stamp`）。引擎的页图按 MCP 的 image 内容返回。调用与路径规则见[引擎工具转出](decisions/agent.md#引擎工具的开关和转出)。

### 云端 MCP

- `http.rs` 用 `tiny_http` 只监听回环地址，正式版端口 8775，开发版和另指数据目录的包用 8776。校验 `Host` 和 `Origin` 后才拼 OAuth 元数据地址。`/mcp` 验 Bearer 令牌，`initialize` 建归该授权的会话。POST 答 JSON，只含通知时回 202，DELETE 结束会话。最多同时处理 8 个请求。云端不发工具列表变更通知。
- `oauth.rs` 提供 OAuth 发现、公开客户端的动态登记、PKCE S256 和刷新。点「连接」后 120 秒内允许最多 3 次登记和发起一次授权；限流分两只桶，登记和发起授权每分钟共 30 次，换令牌、刷新另算 30 次。界面上「连接」的倒计时取后端交回的 `Pair.seconds`（就是这 120 秒），不另写。配对码等待 5 分钟，授权码有效 5 分钟，只回给发起的浏览器。访问令牌有效 1 小时，刷新令牌用一次换一次，重用上一枚会作废授权，授权 30 天未用或满 90 天到期。授权存放位置见[设置键](schema.md#设置键)。
- `remote/mod.rs` 随 App 起停 HTTP。正式版开启时使用 `cloudflared` 的命名隧道 `pith`，默认域名 `mcp-pith.elenskye.com`。DNS 冲突不覆盖，隧道断开按 5 至 300 秒退避重试。遗留进程先核对命令行，再按 PID 文件关掉。独立入口测法见[测试](testing.md#mcp-和-studio)。

## 视觉

- `src/vendor/pith/` 是 Atelier 方案 `pith` 的已发版本，按 `CLAUDE.md` 规则 9 同步。图形从 `shared/marks.tsx` 取。

## 引擎

- 程序自己调用的引擎编译进 App。包与 feature 见 [THIRD_PARTY.md](../THIRD_PARTY.md#引擎agent-engine)。`src-tauri`、`crates/concept-engine`、`crates/pith-word` 钉同一个 agent-engine tag；开发中要改引擎时在根 `Cargo.toml` 加 `[patch]` 指本机（`CLAUDE.md` 规则 10）。
- 模型用的工具走 `engines.rs` 的 `engine` 子进程，最低版本 1.3.0。出新文件的工具只给项目主对话。对话和 MCP 的 Pith 家不给引擎的 `web_search`、`web_papers`、`web_fetch`、`web_find`（由 `pith_web_*` 代替，`engines::PITH_OWNED`），付费放行规则见[引擎决定](decisions/engine.md)。
- `engine_tools.rs` 经 `engine callers` 读写开关，经 `engine usage` 读 30 天次数和 24 小时花费，改开关后清除对话的清单缓存。整组开关一格一格改，中途 `engine` 报错就把这一轮改过的倒序改回去、交回原来那条错（`switch_all`），界面随即重读。
- 调用走 `engine call … --context -`，交 App、调用方、允许读的文件、密钥、账本底和工具覆盖项。对话的 `PDF-12`、`FILE-3` 和项目路径经 `engines::resolve` 换成真实路径，文件参数由 `engines::file_slots` 决定。临时附件的路径在交回模型前换成编号，只出页图的工具只给能看图的模型。
- 真调走共用引擎账本，Pith 在月上限里汇入自己的账。模拟时 `engines::ledger_of` 把账本底设为数据目录，开关和调用日志随它走。`cargo test` 真调时用测试数据目录下的 `engine-ledger/`。对话单测的 `Toolbox::main()` 用编进来的清单。

## 模型网关

- Agent 循环经 `gateway::meter::send` 按最坏情况查月上限，再调用 `Model::send`（`HttpModel` 或模拟）。用量按 `gateway::catalog` 的价目记账，OpenRouter 回报实际费用时用回报值。
- 月上限只有 `agent::usage::fits` 一处查，对话（含子代理）、导图小窗、阅读器侧栏、联网搜索和付费取页后备、智能导入的付费搜索和模型那一步、引擎按次计费的工具、估价都调它，到了就不发（花钱卡也不放行）；回答以「月上限」结束、后面跟原因。账本是 `agent/usage.jsonl` 加引擎共用账本里 Pith 自己的 Mathpix 行；引擎账本里 Tavily 那份 3.4.0 起不读（各 App 共用，Pith 不用 Tavily 了）。
- 占额（`Ledger::reserve_as`）：正在路上的占额记在 `agent/usage-held.jsonl`，读已花、读各进程在途、判月上限（已花 + 在途 + 这一次最坏）、算同一用途最近 24 小时已花加在途（给 `perms::Spend` 判门槛）和占额都在 `agent/usage.lock` 的排他文件锁里（同进程线程先过进程内互斥锁）；等确认、联网都在锁外。占的额由 `Hold` 在结束、出错、取消时放掉；放回拿不到锁就记进进程内待补放清单，下次拿锁写回成功后再清。拿锁时收回已退出进程（`kill(pid, 0)`）和占了 6 小时以上的记录；拿不到锁（等 5 秒）、读不了写不进或文件损坏时付费调用先停（损坏文件在锁里留可读行重建）。联网花钱卡同意后在锁里复核这笔占额是否仍在，已过期则按当下报价、月份和预算重新占（报价上涨则要求重新确认）。
- 账本写不进：这一笔留在进程里（回答照样留下，底部标「$x 没记上账」），同一本账之后的付费调用先停（报「用量账本写不进……付费调用先停」），能写了先补记再放行。没记上的只在内存里，App 退出就丢（引擎自己记的共用账本里还有一份）。
- 预设包含模型、思考档和说明。「用在哪」给对话、导入文献库、子代理的简单、重活、审查、导图（3.4.0 第 6 期）和阅读（3.4.0 第 8 期）各选一个预设（`model.slots`）。升级时给缺的子代理格补推荐值；「导图」和「阅读」不推荐、空着，空着或模型没密钥时退回「对话」格（`Setup::map_pick`、`Setup::reader_pick`）。删掉正在用的预设不拦截：占用的格子清空并照没设时退回（推荐还在用推荐，否则对话、导入退回日常或首个，导图、阅读、子代理清空，运行时跟对话）。
- `gateway::presets::choose` 依次取这段对话换过的预设、「对话」格（`Slot::Chat`）、「日常」、清单上第一份。空的和已删的预设跳过，清单为空时用内置推荐。
- 私有数据（思考签名、密文）只回放给同一来源（同一家、同一个模型），换了就丢；Anthropic 只看是不是同一家，换 Claude 模型照发。
- **思考块绑着前文**：Claude 5 系的签名记着前面全部内容，前文变了再发就报错。`harness/bind.rs` 每次发之前和上一次比，从第一处不同起拿掉后面 Anthropic 的思考块。任何改发出去前文的地方（`clear`、`images::cap`）都走它。
- 开发版、测试、`?mock` 用模拟模型（不联网、账本记「模拟」）；正式版或 `PITH_REAL_MODEL=1` 用真接口。
- 密钥只经 `gateway::keys` 取；服务回的报错先遮密钥再截短。正式版密钥在钥匙串（`agent/secret.rs`）。人民币计价的接口按 `model.cny_per_usd` 折美元记账。

## Agent 循环和对话

- 一回回答在后台线程跑（`chat::run`），马上返回；界面轮询 `chat_live`，`chat_stop` 停。同一段对话同时只答一句：`Runs::claim` 先占位再存站主那句，占不到就不存。
- 工具接口是 `harness::tools::Env`：App 里是 `chat::env::ChatEnv`（不碰 Tauri，真实验收也用它），测试里是假的。
- 对话自留十三件。通用七件是 `ask_user`、`update_plan`、`calculate`、`conversation_read`、`chat_preset`、`project_init`、`delegate`。项目六件是 `list_directory`、`read_file`、`find_files`、`search_text`、`read_notebook`、`undo_round`。项目对话省去 `project_init`。
- 发给模型的对话只往后追加（`sent` + `transcript`）；`sent`、`transcript` 不给前端。Markdown 导出写当前分支，头部 `model` 取最后一条回答记下的 `apiModel`（服务报的模型编号；老回答只有显示名的，模型清单能唯一对上才补），`notes` 收这一支主模型和子代理存成的笔记编号，只留 Studio 里还在的。
- 同一批工具：只读的并行，会改东西的照模型写的顺序，ASK 卡最后过闸门等站主。
- **一支对话**：消息有 `parent_id`，`conversations.leaf_id` 是看着的那一支的末尾；`history()` 只走这一支。重答在站主那句下加一版；那一回改了文件且能撤销的，自动先撤销。
- **引用编号整段对话连着编**（`chat::numbers`）：模型写 `[P123]`（原文）、`[W12]`（网页）、`[C1]`（计算），方括号里逗号、顿号、分号、斜线（`[P12/P13]`）都认作分隔（`kb::cite::SEPS`），存的时候照这一支的表换成 `[n]` 写死。老对话第一次读时 `numbers::backfill` 重排，核对不上的整条不动。页边注的「原文」点开原文面板（`kb_passage_where` 找到材料）。
- **证据账**（`chat::evidence`）：存回答时扫 `transcript`，记「真读到过」的编号和原话；`cited_in` 也扫 auditor 反方意见里引的编号（worker 摘要不算）。只有工具真交回那一段原文才算（`evidence::delivered`）；正文里本来带的编号交回前换成全角（`kb::cite::defang`）。右栏、`@` 旧对话只认看着的这一支（`evidence::on_branch`）。
- **压缩**（`chat::compact`）：到模型上下文 80% 先压，留最后两回，较早的交给这段对话的模型写摘要，存进 `chat_summaries` 后不再变（缓存稳）；原消息不改。反复压由 `compact::due` 控制。
- **一回之内收起旧结果**（`harness/clear.rs`）：只改要发的那份，`transcript` 原样。兜底 `clear::cap`：单份工具结果超过价格台阶 1/4（最近几次也算）就截到该长度并标「截了」，截法确定、前缀不变。
- **ASK 卡**（`harness/ask.rs`）：参数照 Claude Code 的 AskUserQuestion。先把这一回存下再等站主；卡有随机号，答的时候核对，对不上回 `CARD_GONE`。回答线程收尾靠 drop guard，panic 也不把对话卡死。
- **状态行**（`src/chat/Status.tsx`）：首页、导图小窗和阅读器侧栏共用；连着同名（同图标、同字）的几格并成一格并标次数，隔着子代理组的不并，子代理组内同样并。

**子代理**。对话自留工具 `delegate` 按角色选预设，缺预设或密钥时退回当前对话的预设。子代理模型建不起来，或在任何工具结果产生以前报 `Auth` / `Busy` / `BadRequest` 时，换当前对话的模型重试一次（状态行标「退回对话 · <模型>」，费用、token 与步骤合并）；已有工具结果时不再换模型重跑，原样交回保留已落盘的改动和产出；月上限（`Budget`）和断网（`Network`）不重试。子代理用同一个 `harness::run_into`（不带对峙 Hook）、`ChatEnv`、月上限、取消标志和轮数设置。子代理到了月上限交回「结束：未完成：<原因>」，主循环接着发也停在月上限。同批最多四个并行，主工具的写入按原顺序单独执行。子代理从任务和固定底座开始，交回摘要、实际产出、读到的原文编号和用量。主对话存交回结果，用量计入本回答和对话账，状态行按子代理分组。

**导图小窗与阅读器 AI 侧栏**（`aside.rs`、`maps/ai.rs`、`reader/ai.rs`）。两者共用 `aside::Rooms`（不进库、不写 `Chats/Pith/`、不进脉，同时只开一间，关房码 `AI_SESSION_CLOSED`），都跑 `harness::run_main`（不带对峙 Hook），付费搜索过门槛交回 `map_search_confirmation`、状态行标「要确认 · 到首页」。导图小窗见[思维导图](#思维导图)「导图 AI 小窗」。阅读器 AI 侧栏命令为 `reader_ai_open`、`reader_ai_send`、`reader_ai_live`、`reader_ai_stop`、`reader_ai_clear`（`reader/ai.rs`）：
- 每句后附 `<reading>` JSON 块（`reading_block`：`source`、`at`、`selection` 最多 2000 字、`passages` 书从可见首段到章末、PDF 当前物理页最多 6000 字、`more`；书的首页给最多 80 章目录）。
- `ReaderEnv` 包一层 `ChatEnv`，笔记只读（`pith_search` 强制 `kinds: ["note"]` 且拒空词，`pith_read` 只认笔记编号或 `Notes/` 路径），`pith_read_source` 不限哪份原文。
- 工具箱 `Toolbox::for_reader`：`calculate` 加 `READER_TOOLS`（`pith_read_source`、`pith_search`、`pith_read`、`pith_web_search`、`pith_web_fetch`、`pith_web_find`、`pith_skills`）里 Pith 开着的，再按非写工具兜底，`delegated: true`。模型取「阅读」格，退回「对话」时状态行首格标「阅读 · 退回对话」。用途 `reader_ai`（模型与联网搜索都记此项，`pith_web_search` 走内存序号不存快照，`pith_web_fetch` 照工具原样存 `Sources/Web/`）。
- 前端在 `src/aside/`，接在读书页（`ChatScreen.tsx` 的 `BookThread`，可见段发话时现算）和 PDF 阅读器（`reader/Reader.tsx`，带物理页）；宽度记 `localStorage`（`pith.reader.ai.width`）；引眼前这份原文的编号就地跳转点亮，引别的原文在阅读器上浮出原文面板（`source.over`）。

**对峙 Hook**（`harness/confront.rs`，3.4.0 第 4 期；为什么见[决定](decisions/agent.md#对峙-hook)）。只在首页对话的主循环（`harness::run_main`，`chat::run` 照设置键 `agent.confront` 传开关，没写算开，`agent::confront_in` 一处读、`agent_confront_set` 写）。
- 开关开着时系统提示多一条（`prompt::system_chat`）：回复是结论时第一行只写 `[结论]`（全角 `【结论】` 也认），写结论前先派 auditor，一回最多两轮。
- 记号：流式输出由 `confront::Head` 攒住开头几个字，是记号就去掉（连同后面的换行）；`harness::answer_text`、导出（`chat/export.rs`）也去掉；开关关着时开头的 `[结论]` 照样去掉（中途开关不乱、导出和重算一致）；`transcript` 里留原样。
- 退回：一轮没有工具调用、标了结论、工具箱里有 `delegate`、这一回还没有成功交回的 auditor：发 `Event::Reset`、状态行加「退回：先对峙」（`cite`），往对话追加一条程序的话（`confront::NUDGE`，user 消息），接着循环。一回最多退回两次。注定白退的不退、直接放行：这一轮或下一轮是最后一轮（不许调工具）、这一回派的 auditor 没跑成（结束为 `Error` 或 `Budget`，含鉴权、额度、断网、月上限；开关开着时在它的结果后接 `confront::failed`「不用再派」那句，续答由 `confront::tally` 从存下的对话恢复，不再退回）。没对峙就放行的（退回满了、上面两种）`Outcome::unconfronted` 记一笔（存进 body，接着开的一回和停下那一回的并起来，界面不显示）。退回之前写的不算回答：`answer_text` 连「一段都没有就取最后一条有字的」那一步也只看最后一次退回以后的，退回以后没写出新回答就停了（月上限、停、出错、停在 ASK 卡上先存），正文是空的。
- 两轮：一回里 auditor 成功交回（「结束」是做完、到轮数上限、打转收尾）最多两次，再派的那次 `delegate` 不跑、回「这一回已经对峙两轮了」（worker、member 照旧）。「这一回」从站主最后那句话算起，程序退回的那条不算站主的话；ASK 卡答了接着开的一回从存下的对话里数（`confront::tally`）。
- 反方意见：每次 auditor 成功交回，摘要（开头的 `[结论]` 去掉）、模型（接口名和在模型清单里的显示名）、第几轮收进 `Outcome::rebuttals`，存进回答 body 的 `rebuttals`（编号和正文一起换成 `[n]`，`body::cite_text`；旧回答没有这一项）。实时那份：`delegate::run` 交回时就经 sink 发 `Event::Rebuttal`（`chat_live` 的 `rebuttals`），不等同一批别的工具；主循环用 `confront::Release` 接住、轮数照派的先后接着这一回已有的编（同一批里先派的 auditor 还没交回，后派的先交回也等它），和存下的、照对话重算的一样。接着开的一回：实时那份和存下的都照停下那一回的对话加上补上的那一批结果重算（`confront::rebuttals_in`；和 ASK 卡同一批的 auditor 结果在补上的那一批里）。界面在正文下面单独一块「反方 · auditor · 模型」（几轮模型不同时块头不写模型名，每轮上方各自标模型名），几轮时每轮前标数字；最新那条回答的块尾「再来一轮」发一句「再和 auditor 对峙一轮」（新的一回）。导出写在那条回答后面（`### 反方 · auditor · 模型`；正文空、只有反方的回答照样写）。
- 开关关着：不加那一条、不退回、不限 auditor 次数；反方块照样显示，开头的 `[结论]` 照样去掉。

## 工具权限

- 设置 › Pith 工具的第一列是 Pith。只读项用开关；写工具在 `harness/perms.rs` 取 Never、Ask、Auto，底部「对话」组含换预设和起项目。外部各列用开关，按家保存在 `tool_access`。
- 对话权限存于 `agent.permissions`。Never 从工具箱移除，Ask 按确认的内容执行，能撤的默认 Auto（含 `pith_report_typeset`），不能撤的默认 Ask。已有的旧工具名读成新名，保存时清掉退役键。能撤的 Studio 写入用对应的日志记录撤销，文献库和预设沿用各自的撤销；交给界面时，已在文献库用 ⌘Z 撤掉的改库行自动显示为已撤（`chat::perms::show_undone_steps`），⌘⇧Z 重做后恢复。排版等工具的只读动作直接执行。卡出来以后站主把这件工具改成 Never 或关掉，再点同意也不执行（`perms::settle` 作废这张卡）：确认时现读当前权限设置（文献库、换预设在写事务内复核），项目写回卡与 Word 逐段卡改用当前引擎清单复核（Word 提交前再核一次）。
- 子代理、导图小窗的写工具由 `harness/perms.rs` 筛到 Auto（阅读器侧栏不给写工具）。项目内的文件写入沿用快照和项目的笔，遇到要站主确认的操作交回主模型（导图小窗和阅读器侧栏请站主到首页对话里做）。
- 花钱的确认由 `perms::Spend` 判定：一次超过 $3、算不出费用、同类 24 小时累计（连正在路上的，见[模型网关](#模型网关)的占额）超过 $20 时先问。月上限不问、直接不调（占额那一步就挡下）。MCP 代调另走[引擎的报价和放行规则](decisions/engine.md)。

## 技能

- 唯一名录是 `Studio/Skills/<名字>/SKILL.md`。设置 › 技能提供新建、改、删、撤销和「自己用」。关掉「自己用」后仍可用 `/技能名` 点名，旧对话的命令原样保留。编辑旧对话里用过已经没有的 `/名字`（3.4.0 以前的 `/format:*`、退役的项目技能）重答时，给模型一句这个命令没了（排版的指去 `/pith-format`），不静默丢掉（`chat::body` 的 `gone_command`）。
- 内置技能两种：`pith-thesis`、`pith-survey` 带原生报告模板，由 `reports/templates.rs` 在启动、列模板、排版前核对，和内置的不一样就恢复成内置的、设成只读（0444）；其余（`pith-curate`、`pith-scripts`、`pith-format`、`pith-maps`、`pith-review`）由 `chat::handbook::seed_skills` 逐个 Studio 种一次（按内容 SHA-256 记在设置键 `skills_seeded`），站主没改过（等于种入时或以前任一版内置内容）的启动时跟着内置换新版（3.3.0 只读 `pith-format` 先放开写权限再换），改过或删掉的不动。学校排版的三步在 `pith-format`，删这个技能时保留同目录的 `规范/`。新项目模板只建项目骨架。

## 项目和快照

- **路径一律先规范化**（`project/roots.rs`）：拒 `/`、家目录、数据目录、`~/Zotero`、`~/Pith`、`~/Pith Dev`、`~/Library`、点文件夹等，Studio 里照 Studio 的规矩（`SEALED` 那几个、Studio 本身、`Projects/` 本身不行）；禁区名单只有 `roots::off_limits` 一份，文献入库也从它取；解软链接只用 `roots::real`。软链接指到项目外的不读。
- 项目模板是文件（`defaults/init/<类型>/`，`build.rs` 编进 App）。`init::create` 只往空文件夹或新文件夹写骨架，有东西的一个文件不加。默认位置 `<Studio>/Projects`。
- 项目文件工具只在项目里的主对话给。读都先 `canonicalize`、必须在项目文件夹里。改文件只有引擎工具交回新文件这一条路（`project/write.rs` 的 `resolve_write`、`place`、`commit`）：只写能改的文件夹、不写 `.git`、一批全写或全不写；确认前记下已有目标，确认后再核原先空着的目标路径，发现已有文件就整批不写，新建目标以不覆盖的硬链接提交；同一项目同一时刻只一段对话能改（`project/workers.rs` 的「笔」，拿不到就排队）。
- **快照和撤销**（`project/undo.rs`）：每个能改的文件夹一个 bare 影子仓库在 `数据目录/snapshots/`；什么算不拍只有 `undo::ignored` 一处，是否被快照盖住按实际拍下的「之前」快照核对（`Pre::covers`）；撤销不删新建的文件，只挪回或挪进 `trash/`。超过 30 天由 `sweep.rs` 清掉，撤不了会明说。Studio 的快照同一套，放 `snapshots/studio/`。`undo_round`（`project/act.rs`、`chat::store::last_step`）找最近一条还有未撤改动的回答，先撤项目文件那一回，再倒序撤同一回答里 Pith 工具写进 Studio 的改动；日志已轮转掉的标 `undoable: false`，整回只剩过期日志时继续撤更早的一回。

## 命令行工具

- `cli_tools.rs` 管 `Studio/CLI/`：`gcloud/google-cloud-sdk/`（官方包解开的样子）、`codex/`（`npm install --prefix`）、`bin/` 里指向两者的相对软链接（Studio 整个挪走照样指得对）。命令 `cli_status`、`cli_install`、`cli_path_set`、`cli_reveal`；开关存设置 `cli.path`。
- 版本、登录状态只看文件，不运行工具、不读凭据内容（`decisions/project.md`）。
- 安装、更新在后台线程里做（出 panic 也收尾成失败），进度经 `cli-changed` 事件给界面；下载的连接要显式指 native-tls（Pith 只编进了它，ureq 默认的 rustls 碰到 https 会 panic）；先装进临时文件夹，成了再换进 `CLI/<工具>/`，失败不留半截。找 `npm` 起一次登录的交互 shell 拿绝对路径（站主的 `npm` 是 nvm 装的，图形界面的 PATH 里没有）。执行器（`Runner`）可替换，测试里全是假的、不联网。
- 命令路径：正式版在 `~/.zshenv` 里维护带头尾标记的一段，把 `<Studio>/CLI/bin` 加到 `PATH` 前面。
- Vertex 找 gcloud（`gateway/vertex.rs` 的 `find_gcloud`）先找 `<Studio>/CLI/bin/gcloud`。

## 原文、PDF、联网

- 原文层只有一层（`kb::layer::home`），界面上没有页面，全自动进来：文献库 PDF 入库时 `kb::pdf::ensure` 建材料，后台读完字（`pdf::index` 调 `kb::pdf::on_pdf_ready`）再切块；解析好的书（`concept_texts`）是 `full` 材料；Studio `Sources/` 下能读的文件和存下的网页由 `kb::layer::sync`（启动和换 Studio 时全量）和 `sync_paths`（监听到的路径）同步，跳过隐藏文件、`.assets/`、软链接；对话里取回的网页存下就进（`kb::store::plant_web`）。
- 本机文件原地读，不复制（`kb_files.path` 绝对、`copy_path` 相对 Studio）。改过的文件同一份材料重读：监听到的修改都会重读；启动补扫按大小和秒级修改时间跳过没变的（修改时间只存到秒，`kb/layer.rs`）。文件没了标 `missing_at`，材料和编号留着。`SourcePanel` 收到 `source-layer-synced` 就刷新当前材料的 `source`、`kbFile` 查询，任一报缺失即按缺失显示。
- 认回（`sources::relocate`）：批量扫描只进实际的 `Sources/` 目录，查原位和找候选都逐层绕开软链接。名字每一层和磁盘上的目录项一字不差、大小对才算在原位；修改时间和记下的不同还要内容哈希对上，否则先按内容找原来那份挪去了哪。一批在一个 `Tx` 里按原路径和 SHA 更新，`kb_files.path` 跟着改。每次更新必须命中一行，否则整批回滚，交监听器重扫。`files::at_path` 先认 `copy_path`。
- 抽出的图：写、删都只在 `Sources/**/<名>.assets/` 里，每一层都查不是软链接（建文件夹前后各查一遍）。换图先写新图，事务里换引用并检查原件表还有哪些旧路径被引用，提交后只清没有引用的旧图（`kb::images::Swap`）。提交失败先回滚，再清这一轮写的新图；一份存不进只记日志，不挡整次同步。
- 检索：`kb::passages::sync` 切块 → `search.kb_fts`（按词）+ 后台补向量（`kb::index`）→ `kb::retrieve`（向量 16 块 + 按词 12 块轮流放进候选池，池子 25 块一批送本机重排；译本映射回原著，限了范围（`search_in`）时对面那本不在范围里就不换过去、也不带它的对照）。向量和重排只决定给谁看哪些段落，原文引用照旧确定性核对。本机服务不可用时退回按词，并告诉模型。
- 向量是派生数据，存 `search.db`，按「模型键/维数」分开存，段落变了重算；后台补（`kb::index::start`），不在启动时一次建完。
- 同一来源 `(source_kind, source_ref)` 只有一份；重读是更新同一份，块按编号（`anchor`）对回，没改的块 id 不变、引用不断。
- 本机文件、图、表格的读入走各自的引擎，入口在 `kb/files.rs`、`images.rs`、`tables.rs`；文件里抽出的图存进同名 `.assets/`。图片材料的识别走 engine-pdf 的本机 OCR。
- 本机 PDF 只看不标注，模型用 `FILE-n` 读；文献库 PDF 用 `PDF-n`（附件号），只放行库里的。块不跨页，记物理页码。
- 页码一律物理页码（从 1 起），页标签另给。
- PDF 后台读字（`pdf::index`）逐页存、可续；扫描页本机识别。文字层碎成一两字一行的，开着 `pdfium` 用 PDFium 整行，仍碎当扫描页。
- 同一路径换了内容：读之前、读完各核对一次 SHA-256，对不上就记「暂缺」，读完才发现的把这个 SHA 的页、目录、OCR、`pdf_fts` 删掉（`store::forget`），不标读完、不切块。旧段落切自哪份内容记在 `kb_files.meta.cut`，和现在的 SHA 不一样就不开文件，报「这份 PDF 换了内容，新的还没读完。」。
- 暂缺（状态 `missing`）：读的时候文件不在或不是这份内容，一小时后再排；`Sources/` 里的文件回来（同步看到它没变或刚认回）马上再排（`store::missing_back`）。本机 PDF 读完字没切成块的，下次 `layer::sync` 开头补切，写事务里先核对材料仍指向同一份 PDF SHA，再写段落和切块记录。
- 文献库 PDF 失去附件时只清 `attachment_id`，段落、物理页码留着（`kb::pdf::detach_attachment`）。
- 页图给能看图的模型（`gateway::images`）：存成文件，对话只记 SHA-256；一次请求最多带最近 16 张；看不了图的模型没有这些参数。
- 联网只在 Rust 里：做法以 `web/mod.rs` 开头为准。`pith_web_search` 调 engine-web 的 `web_search`（中文自动走 DeepSeek、后备百度千帆，别的走 Parallel）和 `web_papers`（OpenAlex 论文），首页和 MCP 的结果存快照进 `Sources/Web/search/` 并进原文层，每条一个 `[W..]` 编号，结果里的网址记入 `SeenUrls` 供 `pith_web_fetch` 取全文；导图小窗和阅读器侧栏的搜索不存快照、不编 `[W..]`，只在这一窗按序号参考。对话里的 `pith_web_fetch` 只取这一支出现过的网址（守 robots.txt，不取本机和内网），真接口模式下走 `via: "auto"`，本机取不到时自动换 Parallel Extract / DeepSeek Fetch；模拟模式只走本机与合成接口。按次付费调用在真接口模式下过 Pith 月上限和 `perms::Spend`，`usage` 与 `extra_usage` 记入 Pith 用量账（`chat_web`）并同步写引擎共用账本；密钥给 `parallel`、`qianfan`、`openalex`、`deepseek`，不给 Tavily。取回的页存进 `Sources/Web/`，段落进原文层。
- 联网的钱：月上限到了不调（卡也不放行）；每次调用记了账的钱（失败的也算）放在 `ToolOut.cost_usd`，并进这一回的 `Outcome.cost_usd` 和 `delegate` 交回的用量，回答底部的用量连它；账本写不进照[模型网关](#模型网关)那条。论文的时限（天、周、月、年）一律按出版年份：从「今天往前 1 / 7 / 31 / 366 天」那天所在的年份起算（年初搜最近一月也带上去年的）。Pith 调 `web_search` 一律 `depth: fast`。
- 联网补全：只发标识和题名；没打开时 Rust 拒绝联网；后台一次一条，读库、联网、写库分开拿锁。打开补全且填了 OpenAlex 密钥时，有 DOI 的条目查完 doi.org 后再经 `engine-web` 的 `openalex::Client` 免费按 DOI 取单篇（带联系邮箱 `mailto`，调用记入引擎账本），补空字段、冲突进待确认并存下 `item_openalex`（OpenAlex 编号与参考文献）；App 启动、填密钥和打开补全时在后台把已有 DOI 缺记录的条目排进队列补旧，不在后台花钱。

## 本机服务

- `local/`：向量（`127.0.0.1:8081`，`/v1/embeddings`）和重排（`127.0.0.1:8082`，`/v1/rerank`），端口是 `llmctl.sh` 定的。位置 `<Studio>/LLM`（`PITH_LLM_DIR` 覆盖），只读清单 `config/models.json` 第 3 版（每类全部项：`key`、`id`、`name`、`context`，向量另有 `dimension`、`query`、`task`，重排另有 `candidates`、`documentTokens`、`queryTokens`）。
- 启动后在后台起（`warm`，不挡启动）：先看 `/health`，再用 `/v1/models` 认端口上跑的是清单里哪一项，就用那一项；没人起时 `llmctl.sh start <第一项> --by pith`，最多等 45 秒。用到时（`ensure`）没在跑也照这样起。退出、闲置都不停，没有代码调 `stop`。
- 向量的签名 `vec_tag` = `键/维数`；重排门槛 `rerank::FLOOR` = 0.05，每批照清单的 `candidates`、长度上限。
- 三种模式：`Real`、`Mock`（测试和 `PITH_LOCAL_MODELS=mock`，按字散列，不起进程）、`Off`（找不到文件夹、清单不对或 `PITH_LOCAL_MODELS=off`）。开发版的 Studio 里 `LLM/` 是空的，所以默认关。

## 文献库、入库、备份

- 文献库 ⌘Z（`edit/undo.rs`）：改数据的命令走 `edit/commands.rs` 的 `undoable`，在 `BEGIN IMMEDIATE` 写事务和 SQLite session 里跑，changeset 压进 `AppState.history`（最多 100 步，只在本次打开期间）。本机 MCP（`open_for_tools`，`AppState.apart` 为真）改库时在同一个写事务里记进 `library_steps`（最多 100 行，超过 7 天 App 启动时清）；App 压步、撤销、重做（`step_back`）都在同一个写事务里按 `id` 收取并删掉 `library_steps` 再应用撤销/重做，提交后才更新内存栈（提示带调用方家族名如「Claude · 改条目」，认不出的写「MCP」）。数据冲突只丢弃冲突的这一步，保留栈里其余步；放完查外键，多出悬空行也回滚；数据库读写或提交失败则整笔回滚，原栈和 `library_steps` 都保留。按号撤销（`revert_step`）也在写事务里保护，只撤指定步、把后来 MCP 的步留给 ⌘Z 收。不记 `settings`、`field_sources`、`reader_states`、`library_steps` 等；永久删除、导入、整库恢复不可撤（恢复时 `library_steps` 一起清空）。
- 字段来源高低：站主 > 查到的 = 导入的 > 模型 > PDF 属性；站主改过或清空过的谁都不换（`field_sources`、`edit::By`）。
- 文献入库（`import/intake/`）由后台线程跑队列，每步写回状态，重开可续。联网和读模型在库锁外。一次打开首次写库前备 `before-intake`。App 外壳 `App.tsx` 监听 `intake-changed`、`library-changed`，在任何一屏都更新入库和文献列表的查询缓存。
- 入库一行六步（细节在 `import/intake/mod.rs` 开头）：**recognize**（读原件：DOI、arXiv、ISBN，PDF 属性的题名作者，前两页的字）→ **dedup** → **lookup**（有编号查 doi.org / arXiv / Open Library，没编号有可信题名查 Crossref；有 DOI 加 OpenAlex 单篇；不花钱）→ **search**（还缺题名、作者、年份才做：先 OpenAlex 按题名搜，照 Crossref 按题名同一个标准认上的当查到的，只在第 1 页开头对得上的当候选给模型；认不上再付费联网搜 `web::search::plain_hits`（只给 PDF），结果存进这一行的 `found.web`）→ **model**（还缺才调：「导入文献库」那一格照查到的各层、搜到的结果、第一页补齐、规范，查到的编号和来源的值不让改）→ **write**（字段先后 `user` > `lookup` = `import` > `model` > `file`）。联网补全关着时 lookup、search 都跳过。
- 入库花钱的两步（search 的付费搜索、model）都只在真接口模式真花：调前按最坏情况在月上限里占额，这一次超过 $3 或最近 24 小时用途 `intake` 合计超过 $20 → 这一行停下「要你看」（花钱卡；search 那张连读第一页一起问），站主同意了接着做；花费记进 Pith 用量账，用途都是 `intake`（用量页「导入文献库」）。后台的搜索密钥只读内存里已有的（`run.rs` `CachedKeys`），不弹钥匙串框，钥匙串还没读完（`agent::secret::cache_ready`）时这一行先等着；对话那份联网工具和入库这份是两个 `web::Web`（入库的 `billed_as("intake")`、过门槛不弹卡 `web::Gate::Later`）。界面上在 search 的行圆点旁一个放大镜。
- 不收的地方（`intake::forbidden`）：`roots::off_limits`、当前数据目录、Studio 的 `SEALED` 那几个，挪了地方的数据目录按里面的标志认。这些地方不让收也不让盯。
- 导入：先预览不写库；导入时先 `before-import` 备份，一个事务写入并核对，失败回滚并撤掉这次放进 `Library/` 的文件。
- 升级和备份保留见[数据决定](decisions/data.md#migration-和设置键)。
- 恢复：来源在锁外先升到最新版本并核对；锁里停联网补全、库代号加一、清撤销记录（内存那一摞和 `library_steps`）和入库运行状态、做「恢复前」备份、整库复制、重建索引，导出里的原件放回 Studio（不覆盖不同的）。主库打不开时原文件挪进备份目录再恢复，失败挪回。
- 导出目录、恢复的保留项见[整库导出和恢复](decisions/data.md#整库导出和恢复)。

## 报告

- `reports/mod.rs` 的 `typeset`：读大纲（YAML 头、章节链接、`- 目录`），各章过一遍检查（`layout.rs`：引用、图片、标题层级、链接），有问题整个退回；照模板交 engine-word 生成正文，毕业论文的封面和声明由 `pith_word::report::front` 拼在前面，页眉页脚的域由 `fields` 先算好；格式备注（`style_notes.rs`）套进模板副本或排完改那一段，再用引擎核对保真。
- 版号取文件夹里的 `.docx`、`.pith/pristine/`、`record.json` 的记录与 `retired` 四处的最大号加一（站主删了或撤销过的版号都不复用），硬链接落地不覆盖（含 `sync_all`）；`.pith/pristine/` 存原样副本，`.pith/record.json` 记文件和内容指纹、模板、各章 Markdown 的哈希和段号范围（`record.rs`）。排版前按锁文件 → 文件指纹 → 内容指纹 → 读回过的指纹判定站主改没改过；最新一版没有自己留底、更低版本有时借最近低版的留底比对（首次认定时固定进 `pristine_from`）；最新一版文件哈希对不上且打不开按站主改过退回。
- 排版记一条 Studio 日志（`reports::log_typeset`，不拍快照），撤销（`reports::undo_typeset`）用不等待的 `try_take` 拿报告锁避免与写章互锁：Word 未开且与留底 SHA-256 一致才移进废纸篓并删留底和记录（仍被另存稿 `pristine_from` 引用的留底与章段记录保留），版号记入 `retired` 不再用。
- 读回（`readback.rs`）调引擎 `word_readback`，改动按段号范围标到章（第一章前面含大纲 YAML 2 字以上值的标 `大纲.md`）。原生模板由 `templates.rs` 在启动、列模板、排版前核对并恢复只读；派生模板的元数据在 `.dotx` 的自定义属性里。
- 给碰不到本机文件的 Agent：`pith_report_write` 一次写 `Reports/<名>/` 里的一份 Markdown，照笔记的写法加锁、原子写、记日志可撤。为什么这样做见[报告决定](decisions/report.md)。

## Word

- **Word 引文**：Word 里的宏（`src-tauri/word/`）只读写 Word → AppleScript → `pith-bridge.sh`（读 `service.json`，Pith 没开就启动）→ 本机服务 `127.0.0.1:<随机端口>` + 令牌（`word/service.rs`）→ `word::bridge` 刷新计划 → 前端 citeproc-js 排版 → 回到宏。Word 外直接改 .docx 副本，写完用独立解析器核对。文档里的数据：引文控件 `pith:cite:<ID>`、书目控件 `pith:bibliography`、数据部件 `urn:pith:citations:v1`。
- **学校规范排版**在 `format/`。对话和 MCP 都调用 `pith_format_spec`、`pith_format_plan`、`pith_format_apply`。排版、统计由程序完成，校验器用另一套解析器。模型交的参数逐项核对后再用。

## 文本层（书）

- 文本（EPUB 或 PDF）解析 → 译本按章对齐 → 存进 `concept_*` 表；PDF 走 Mathpix（先算页数和费用，确认后再转）或本机取字。重新解析（`concept/reparse.rs`）就地换文本、不存第二份，先做「导入前」备份、一个事务内重对锚点，中途出错整个回滚。
- 书阅读器（`src/concept/Book.tsx`、`Reader.tsx`）从文献库附件、⌘K 的「书」、原文面板「读书」和导图进。附件和 ⌘K 打开书的目录。导图格式栏「画布」里的书名由 `map_source_where` 找到原文，书打开第一个有正文的章。链接了原著的译本从原著首章并排打开指定版本。
- 书在原文层是 `concept_text` 材料，段落和文本表共用 `seq`。`kb_passage_where` 给材料和原文块号，书另带文本 uid、章下标和段序号。译本带第一段对齐的原著位置，附注沿所附正文找这个位置。译文有对齐时从原著那章加载指定译本，点亮引到的译文段或附注。译文无对齐时打开译本自己的章。原文面板「读书」和导图小方块都经这条路径。阅读器每次跳转都在章加载后居中落段，普通动效沿用原文面板的底色淡出。删书后 `kb_material` 的 `bookExists` 为假，已存的原文块继续由原文面板提供。

## 踩过的坑

- `convertFileSrc` 会把斜杠编成 `%2F`，自定义协议先解码再认（`protocol::locate_any`）。
- `VACUUM INTO` 不能在事务里跑：「导入前」备份要在事务外做。
- 资源约束：M3 Pro / 18 GB，菜单栏常驻时不开本机语言模型、不起别的重型服务（`CLAUDE.md` 规则 4）；PDF 文本提取按需、可取消。
