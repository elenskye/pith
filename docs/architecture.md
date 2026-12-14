# 架构

> 哪块在哪、几块怎么接、代码里看不出的规矩。工程总约定见 `CLAUDE.md` 规则 5，表和数据放哪见 `schema.md`，怎么测见 `testing.md`，站主能做什么见 `requirements.md`，为什么这样选见 `decisions/`。

## 目录

- 根目录是 Cargo 工作区：`src-tauri` 加 `crates/` 下四个，输出在根 `target/`。
- `src/`：前端（React 19 + TypeScript + Tailwind v4）。
- `src-tauri/`：Rust 后端。`src/` 代码，`migrations/` 顺序编号 SQL，`defaults/` 编进 App 的文件（自带插件和它们的技能、项目模板），`word/` Word 一侧源文件，`fixtures/` 冻结的样本库和合成夹具，`vendor/pdfium/` PDFium 静态库（不进 Git）。
- `crates/`：`zotero-import`（只读读 Zotero 副本）、`pith-word`（Word 插件这一侧：引文、VBA 工程和模板；包和 XML 树用 engine-word）、`research-engine`（按量计费接口的出错、精确小数、文字折叠、合成夹具）、`concept-engine`（文本层：书解析成章、段落号、页码，中英对齐）。都不碰数据库和网络，模块表在各自 README。
- `poc/word-addin/`：早期引文验证，独立 pnpm 包，`pnpm check` 会跑它。
- `scripts/`：`install-app.sh`、`pdfium.sh`、`engine-web.sh`、`clean-build.sh`、`app-icon.sh`、`cite-render.ts`、`word-icons.*`、`word-pdf.sh`、`pdf-pages.swift`、`pdf-check.mjs`、`webkit-perf.swift`、`cloud-setup.sh`（不在任何流程里）。
- `local/`：本机私有，不进 Git。

## 前端 `src/`

| 目录 | 管什么 |
| --- | --- |
| `main.tsx`、`styles/` | 入口。`?mock` 装假后端；`?window=picker` 是 Word 插入引文的搜索窗。样式先引 `vendor/pith/pith.css` 再把 shadcn 变量指过去 |
| `app/` | 外框：顶栏、侧栏、对话历史、⌘K、`nav.tsx`（哪一屏、哪段对话、设置各页的名字和顺序 `SET_PAGES`） |
| `chat/` | 对话：输入框（`/` `@`）、回答、ASK 卡、改库卡、浮出栏、页边注 |
| `mai/` | 脉页（`MaiScreen.tsx`、画布 `GraphView.ts` / `paint.ts`、力 `sim.ts` + `quadtree.ts`）和对话页右栏的局部脉（`LocalMai.tsx`） |
| `tmap/` | 思维导图页：`MapScreen.tsx`（换图、右键）、`MapFormat.tsx`（格式栏）、`editor.ts`（包一层 simple-mind-map，库在 `vendor/simple-mind-map/`）、`xmind.ts`（XMind `content.json` 来回转）、`source.ts` + `save.ts`（读存和存盘时机） |
| `source/`、`library/` | 原文面板（`SourcePanel.tsx`，`nav.openSource(material, passage?)` 打开）、引用和 Markdown 表格的小工具；文献库（含入库的行） |
| `reader/` | 阅读器（单独打包，第一次阅读才加载） |
| `concept/` | 读书的页（`Book.tsx`、`Reader.tsx`）和解析成文本的弹窗 |
| `format/` | 学校规范排版，挂在对话里的 `FormatHost` 上，入口见 [Word](#word) |
| `settings/` | 设置各页、说明书、插件库、权限表。工具开关在 `EngineToolsPage.tsx` 和 `PithToolsPage.tsx` |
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
| `maps/` | 思维导图的存取（`mod.rs`：列表、读、建、存（带戳防覆盖）、改名、删（进回收站）、收图片）；`package.rs` `.xmind` 导入导出；`xmind8.rs` XMind 8 老图转成 `content.json`；`outline.rs` 导出 `.mm`、OPML、Markdown；第 8 期：`sources.rs` 挂原文（候选、只在挂的几本里找、编号归哪本），`agent.rs` 给 Agent 读改（`markdown.rs` 画布 ↔ 带编号的 Markdown 合并、`patch.rs` 改动单、`tree.rs` 找主题、`ojson.rs` 保序 JSON） |
| `gateway/` | 模型网关：四种线协议、预设、价格、密钥、记账、`port`（排版用）、`mock` |
| `harness/` | Agent 循环、固定工具（`tools/table.rs`）、权限（`perms`）、ASK 卡、计算、`brain`（模拟模型） |
| `chat/` | 对话：存、一回回答、实时状态、证据账、引用编号、压缩、`changes/`（写工具怎么做怎么撤）、写成 Markdown（`export`）、说明书 |
| `kb/` | 原文层：材料、段落块、检索、引用、对齐；`layer.rs` 自动收文献库 PDF、书和 `Sources/` |
| `local/` | 本机服务：向量、重排 |
| `web/`、`net.rs` | 联网：取回、找、快照；下载 |
| `pdf/` | 接 engine-pdf 的唯一一处：后台读字、Mathpix、给模型的工具 |
| `project/` | 项目、只读工具、引擎交回的文件写回、快照撤销（项目和 Studio）、项目技能 |
| `engines.rs`、`engine_tools.rs` | 对话接 `engine` 命令；引擎工具设置页的开关与用量 |
| `pith_tools/` | Pith 工具清单与分发，`mcp.rs` 本机入口、`remote/` 云端入口、`access.rs` 开关与次数、`engine.rs` 转出引擎工具 |
| `plugins.rs`、`prompts.rs` | 插件和技能；提示词库 |
| `library.rs`、`edit.rs`、`edit/`、`fields.rs`、`dedup.rs`、`search.rs`、`text.rs` | 文献库查询、写操作和 ⌘Z、字段规则、去重、搜索索引 |
| `reader.rs`、`reader/`、`protocol.rs` | 标注和阅读位置；`rl-file://` 协议 |
| `import/`、`metadata/` | 导入、文献入库队列（`import/intake/`）、盯文件夹、联网补全 |
| `backup.rs`、`transfer.rs`、`transfer/` | 快照备份；整库导出、恢复 |
| `concept/` | 文本层的 App 一侧：存取、重新解析、命令（名字沿用 `concept`） |
| `word/`、`agent/` | Word 集成；排版 Agent，另有全 App 共用的 `usage`（用量账本、月上限）和 `secret`（钥匙串） |
| `cli_tools.rs` | 命令行工具页：`Studio/CLI/` 里的 gcloud、Codex |
| `window.rs`、`autostart.rs` | 窗口、菜单栏和退出；开机自启 |
| `snapshot.rs`、`fixtures/` | 换配色的网页截图；模拟模式的合成网页 |

## 通用规矩

- 命令返回 `Result<T, String>`，错误是给用户看的中文。命令清单以 `shared/ipc.ts` 为准，Rust 一侧在各模块 `commands.rs`，两边一一对应。
- 数据库命令是 `#[tauri::command(async)]`；改内容的命令提交后更新搜索索引。
- 数据库打不开 App 照常启动，界面显示原因。退出时 `AppState::close` 把 WAL 并回主库，退出后的 `library.db` 单独拷走也完整。
- 索引和 PDF 文字库的挂载名与重建规则见[数据结构](schema.md#数据目录)。
- 界面只经 `rl-file://localhost/<附件 id>` 取文件，不暴露路径；只给 PDF 和图。网页的图、原文层的图是 `web-image/`、`kb-image/` 子路径，原文层的本机 PDF 是 `kb-file/`。
- 程序自己花钱的（排版的 `format_*_prepare`、转书的 `concept_text_prepare`）都是两段：先算要发什么、多少钱（不联网），确认后再调执行的命令。
- 只影响显示的偏好（标签栏开合等）用 `useStoredState` 存 WebView 的 localStorage，不进库不进导出。
- 弹层定位只用 `shared/controls.tsx` 的 `useAnchoredPop`；不用系统 `<select>`、`<datalist>`。藏着东西的外框用 `overflow: clip`，否则焦点落进藏着的面板会把整屏挪走。
- 文本框一律关 macOS 自动更正、大写、拼写、自动填充（`shared/plainInputs.ts`），作者名、DOI 原样存。
- 主窗口关掉 Tauri 的 `dragDropEnabled`：开着时网页里的 HTML5 拖放收不到。要「拖文件进窗口」就在网页里接 `drop`。
- 正式版用固定自签名证书签名：系统认成同一个 App，钥匙串里的密钥更新后还能读（第一次读问一次密码，点「始终允许」）。
- pdf.js 视图里一律 `content-box`（`reader.css`），否则画布比文字层小一圈、高亮错位；App 的 `.page` 会套到 PDF.js 的 `.page` 上，`reader.css` 里还原。pdf.js 资源由 `vite.config.ts` 的 `pdfjsAssets` 提供，`dedupe` 让 pdfjs-dist 只用 Pith 这一份。
- 阅读器套件改源码后跑 `scripts/engine-web.sh --build` 换掉 `dist/`、重写 `SHA256SUMS`；`dev`、`check`、`app:*` 先核对没被单独改过。
## 窗口和开机自启

- `window.rs` 在 setup 末尾显示主窗口。带 `--hidden` 且建成菜单栏图标时保持隐藏。无可见窗口时切到 `Accessory`，重新显示时切回 `Regular`。
- `autostart.rs` 用 LaunchAgent 的 `<identifier>.autostart.plist` 表示开关，入口是 `autostart_status` 和 `autostart_set`。正式版写 `~/Library/LaunchAgents/`，其他构建写数据目录里的 `LaunchAgents/`。启动参数为 `--hidden`，App 挪过位置后刷新可执行文件路径。

## Studio 和原件

- `studio.rs` 统一解析 Studio 位置，启动和换位置时补骨架。外部对话的 `AGY/`、`Other/` 按需创建。启动和恢复后由 `project::init::adopt` 认回项目。
- 文献原件经 `originals::file` 读取，写入经 `stage` 和 `place`。网页和本机文件的原件走 `sources.rs`。命名、去重与找回规则见[数据决定](decisions/data.md#原件)。
- `notes::commit_files` 统一提交笔记、对话摘要和 MCP 技能写入。拿 `notes::WriteGuard` 后拍快照、经 `.pith/.write-<日志号>/` 暂存并换入，失败换回。提交后记日志、更新索引。写锁用进程内的 `notes::WRITING` 和跨进程的 `flock`，磁盘位置见[数据结构](schema.md#studio)。
- `studio_watch.rs` 用 `notify` 递归监听 Studio 根，Studio 之外的入库文件夹单独监听一层。事件把 `Notes/`、`Chats/`、`Skills/`、`Reports/`、`Maps/` 交给索引，`Library/` 交原件扫描；`Sources/` 先原件扫描（`sources::scan` 认回挪过的），再 `kb::layer::sync_paths` 只同步动过的路径；入库文件夹叫醒队列。节流、补扫和锁竞争见[文件监听](decisions/data.md#盯-studio-和入库文件夹)。
- `studio_index.rs` 收 `Notes/`、`Chats/` 的 Markdown、`SKILL.md`、`Reports/**/*.md` 和 `Maps/`（`.md` 都收；`.json` 只收顶层的和 `content.json`，只取 `title`、`text`、`content`、`labels` 的字，主题挂的原文编号 `pith.refs` 写成 `[P12]`，题名是导图的名字），每份记下线的原样写法（`studio_links`）。按词找（`pith_search`、`studio_search`）只找笔记、对话、技能，报告和导图只给脉。词索引沿用 `search.rs` 的分词，向量只给笔记的 `claim`、`answers`，服务未就绪时先建词索引，30 秒后再补向量。查相似笔记取余弦相似度至少 0.75 的前 5 篇，向量不可用时按词取前 3 篇。
- 监听发现外部改动才另记日志。同进程以 30 秒内的写入记录去重，跨进程以日志最近 60 秒的路径与内容哈希去重。`Chats/Pith/` 的导出由 `chat/export.rs` 在后台写，不计外部改动。

## 脉

- `graph.rs`（命令 `graph_get`）每次现算、不存，读 `search.studio_files`、`search.studio_links` 和原文层。点的 key：笔记、对话是相对 Studio 的路径；报告、导图是 `Reports/<名>`、`Maps/<名>`（顶层一项）；原文属于文献库条目的按条目 `item:<uid>`，`Sources/` 的网页、文件 `source:<材料 uid>`。技能不是点。每个点带 `created`（建立时间：笔记、对话取 `studio_files.created`，报告、导图取文件夹里最早的一份，原文取进原文层的时间），给按时间重放。`graph_local { uid }` 给对话页右栏：中间是这段对话（还没写进 `Chats/Pith/` 就照对话现拼），亮着的是它引过的原文（看着的这一支回答里的 `cites`）加上脉上和它直接连着的点，灰的是每个亮点最大的两个邻居、一共最多十个。
- 线：`link` 双链认笔记编号、文件名（不带 `.md`）、带路径的写法，文件名重了笔记优先；`cite` 把 `[P]`、`[W]` 编号经段落、网页块找到材料再找到点（正文、头部 `sources`、导图 JSON 里的字）；`wrote` 是对话头部 `notes` 写出的笔记。
- 大小 = 编辑次数 + 被几个点连过来（同一个点只算一次）。编辑次数：笔记取头部 `edits`（至少 1）；报告、导图数 `.pith/log.jsonl` 里碰过那个文件夹的记录（撤回不算，至少 1；导图编辑器自动存盘，同一张图同一个小时里的存算一次）；原文、对话是 1。

### 脉页

- Canvas 2D，`GraphView` 管模拟、镜头、手势、焦点和动画，`paint.ts` 只画。点按半径排前 30% 近、中间 40% 中、其余远，三层的透明度、虚化、大小照方案 `DESIGN.md`「脉的图」；虚化的点用离屏小图（按层、颜色、半径档缓存）贴，名字测宽后缓存成小图。
- 力照 d3-force：斥力 Barnes–Hut 四叉树（θ = 0.9），碰撞用网格，velocity Verlet。第一次打开预热分帧（每帧约 8 毫秒），冷下来后看全一次；冷了就停帧，只有交互、动画时才画。缩放 0.25–4，图大到 0.25 也装不下时下限放宽到刚好看全。
- 名字：近层的、放大后中层的；按亮着的、悬停的、点大小依次占位，和已画的名字撞上就不画（几千个点时才用得上）。
- 量帧：开发版 `?mock&graph=3000&perf`，页角出帧数，`window.__maiPerf.frames` 有每帧的模拟、绘制毫秒。3000 点 6199 线（无头 Chrome，2× 屏）：拖画布每帧约 2.5 毫秒，拖一个点约 6.7 毫秒，都是 60 帧；6000 点拖点约 14 毫秒。
- 数据：`graph_get` 和 `graph_local` 用 react-query 缓存（键 `["graph", …]`），`studio-changed`、`library-changed`、对话答完时作废。

### 激活

- `activate.rs`：一句话进来，四路候选——笔记向量、Studio 词索引（笔记、对话、报告、导图）、原文段落向量、原文段落按词——各取 12 条，按名次融合（RRF，k = 60）取前 16 条，送本机重排一批（低于 0.05 的丢掉）；向量或重排用不了就退回按词，`mode`、`reranked` 照实报。
- 排序分三档：正常的；`as_of` 早于今天往前 12 个月的（标「截至 …，可能已经过时」）；被别的笔记 `supersedes` 的排最后、标「已被 … 推翻」，推翻它的那篇没进结果也补进来（标 `via: supersedes`）。
- 前 3 个点各带脉上连着的最多 2 个（共不超过 5 个，标 `via: neighbor`、`of`）；原文邻居给它的第一段 `P` 编号。
- Pith 对话：站主每一句发出前（`chat::body::activate_last`，接着写的一回不做）激活一次，结果包在 `<脉>…</脉>` 里放在那句前面，写进存下的 `sent`；界面看的 `text`、系统提示都不动，缓存照旧命中。只做一次（body 记 `activated`），Pith 自己的命令（`/init`）不做；什么都没找到、出错了不放。
- MCP：`pith_activate`（免费、只读，默认对各家开）。真服务下 61 篇笔记约 0.24 秒（`real_activation_time`）。

## Pith 工具与 MCP

- 两个 MCP 口共用 `pith_tools::mcp::request`。Pith 的十七件工具定义在 `pith_tools/specs/`，按 agent-engine 的 `ToolSpec` 校验参数和补默认值。Pith 工具自身不调语言模型。写工具的快照规则见[项目决定](decisions/project.md#studio-的快照)。
- 清单为存笔记 `pith_save_note`、存技能 `pith_save_skill`、读技能 `pith_skills`、存对话 `pith_save_chat`、激活脉 `pith_activate`、搜 `pith_search`、读一个点 `pith_read`、读原文 `pith_read_source`、搜文献库 `pith_library_search`、取题录 `pith_citation`、合并笔记 `pith_merge_notes`、标取代 `pith_supersede`、列未整理对话 `pith_unsorted_chats`，导图的读 `pith_map_read`、改 Markdown `pith_map_edit`、改动单 `pith_map_patch`、在挂的原文里找 `pith_map_search`（3.2.0 第 8 期；改动单对外部各家默认关，`access.rs` 的 `OPT_IN`）。
- `pith_read_source` 给物理页码或段落位置。`passage` 配 `scope=chapter` 从该段读到章末，限长时返回 `next_passage`，用它作下一次的 `passage`。
- 本机 MCP 用同一个可执行文件加 `--mcp`，标准输入输出逐行传 JSON-RPC。GUI 启动、换 Studio 时写 `pith-mcp` 启动脚本，非空的 `PITH_DATA_DIR` 一并写入。工具进程只打开现有库，缺库或待升级时请先开 App。每 5 秒看工具列表是否变化，变了发 `notifications/tools/list_changed`。
- 引擎工具另由 `pith_tools/engine.rs` 调 `engine`。按家缓存可用清单，开关文件修改时间变化时清掉缓存。引擎的页图按 MCP 的 image 内容返回。调用与路径规则见[引擎工具转出](decisions/agent.md#引擎工具的开关和转出)。

### 云端 MCP

- `http.rs` 用 `tiny_http` 只监听回环地址，正式版端口 8775，开发版和另指数据目录的包用 8776。校验 `Host` 和 `Origin` 后才拼 OAuth 元数据地址。`/mcp` 验 Bearer 令牌，`initialize` 建归该授权的会话。POST 答 JSON，只含通知时回 202，DELETE 结束会话。最多同时处理 8 个请求。云端不发工具列表变更通知。
- `oauth.rs` 提供 OAuth 发现、公开客户端的动态登记、PKCE S256 和刷新。点「连接」后 120 秒内允许最多 3 次登记和发起一次授权。配对码等待 5 分钟，授权码有效 5 分钟，只回给发起的浏览器。访问令牌有效 1 小时，刷新令牌用一次换一次，重用上一枚会作废授权，授权 30 天未用或满 90 天到期。授权存放位置见[设置键](schema.md#设置键)。
- `remote/mod.rs` 随 App 起停 HTTP。正式版开启时使用 `cloudflared` 的命名隧道 `pith`，默认域名 `mcp-pith.elenskye.com`。DNS 冲突不覆盖，隧道断开按 5 至 300 秒退避重试。遗留进程先核对命令行，再按 PID 文件关掉。独立入口测法见[测试](testing.md#mcp-和-studio)。

## 视觉

- `src/vendor/pith/` 是 Atelier 方案 `pith` 的已发版本，按 `CLAUDE.md` 规则 9 同步。图形从 `shared/marks.tsx` 取。

## 引擎

- 程序自己调用的引擎编译进 App。包与 feature 见 [THIRD_PARTY.md](../THIRD_PARTY.md#引擎agent-engine)。`src-tauri`、`crates/concept-engine`、`crates/pith-word` 钉同一个 agent-engine tag；开发中要改引擎时在根 `Cargo.toml` 加 `[patch]` 指本机（`CLAUDE.md` 规则 10）。
- 模型用的工具走 `engines.rs` 的 `engine` 子进程，最低版本 1.3.0。出新文件的工具只给项目主对话。对话再排除 Pith 自己已有的 `web_fetch`、`web_find`，付费放行规则见[引擎决定](decisions/engine.md)。
- `engine_tools.rs` 经 `engine callers` 读写开关，经 `engine usage` 读 30 天次数和 24 小时花费，改开关后清除对话的清单缓存。
- 调用走 `engine call … --context -`，交 App、调用方、允许读的文件、密钥、账本底和工具覆盖项。对话的 `PDF-12`、`FILE-3` 和项目路径经 `engines::resolve` 换成真实路径，文件参数由 `engines::file_slots` 决定。临时附件的路径在交回模型前换成编号，只出页图的工具只给能看图的模型。
- 真调走共用引擎账本，Pith 在月上限里汇入自己的账。模拟时 `engines::ledger_of` 把账本底设为数据目录，开关和调用日志随它走。`cargo test` 真调时用测试数据目录下的 `engine-ledger/`。对话单测的 `Toolbox::main()` 用编进来的清单。

## 模型网关

- Agent 循环经 `gateway::meter::send` 按最坏情况查月上限，再调用 `Model::send`（`HttpModel` 或模拟）。用量按 `gateway::catalog` 的价目记账，OpenRouter 回报实际费用时用回报值。
- 月上限只有 `agent::usage::fits` 一处查，对话、排版、估价都调它。
- 模型是站主在设置里填的；预设 = 模型 + 想多深 + 说明。「用在哪」三格（对话、导入文献库、Word 排版）各选一个预设（`model.slots`）。
- `gateway::presets::choose` 依次取这段对话换过的预设、「对话」格（`Slot::Chat`）、「日常」、清单上第一份。空的和已删的预设跳过，清单为空时用内置推荐。
- 私有数据（思考签名、密文）只回放给同一来源（同一家、同一个模型），换了就丢；Anthropic 只看是不是同一家，换 Claude 模型照发。
- **思考块绑着前文**：Claude 5 系的签名记着前面全部内容，前文变了再发就报错。`harness/bind.rs` 每次发之前和上一次比，从第一处不同起拿掉后面 Anthropic 的思考块。任何改发出去前文的地方（`clear`、`images::cap`）都走它。
- 开发版、测试、`?mock` 用模拟模型（不联网、账本记「模拟」）；正式版或 `PITH_REAL_MODEL=1` 用真接口。
- 密钥只经 `gateway::keys` 取；服务回的报错先遮密钥再截短。正式版密钥在钥匙串（`agent/secret.rs`）。人民币计价的接口按 `model.cny_per_usd` 折美元记账。

## Agent 循环和对话

- 一回回答在后台线程跑（`chat::run`），马上返回；界面轮询 `chat_live`，`chat_stop` 停。同一段对话同时只答一句：`Runs::claim` 先占位再存站主那句，占不到就不存。
- 工具接口是 `harness::tools::Env`：App 里是 `chat::env::ChatEnv`（不碰 Tauri，真实验收也用它），测试里是假的。
- 自带工具 26 个，按插件分：basic 7（`calculate`、`ask_user`、`update_plan`、`conversation_read`、`load_skill`、`chat_preset`、`project_init`）、kb（「原文」）2（`kb_search`、`kb_read`）、library 8、web 2（`web_fetch`、`web_find`）、project 7（`list_directory`、`read_file`、`find_files`、`search_text`、`propose_skill`、`read_notebook`、`undo_round`）；引擎工具另算。清单以 `harness/tools/table.rs` 为准。
- 发给模型的对话只往后追加（`sent` + `transcript`）；`sent`、`transcript` 不给前端。
- 同一批工具：只读的并行，会改东西的照模型写的顺序，ASK 卡最后过闸门等站主。
- **一支对话**：消息有 `parent_id`，`conversations.leaf_id` 是看着的那一支的末尾；`history()` 只走这一支。重答在站主那句下加一版；那一回改了文件且能撤销的，自动先撤销。
- **引用编号整段对话连着编**（`chat::numbers`）：模型写 `[P123]`（原文）、`[W12]`（网页）、`[C1]`（计算），存的时候照这一支的表换成 `[n]` 写死。老对话第一次读时 `numbers::backfill` 重排，核对不上的整条不动。页边注的「原文」点开原文面板（`kb_passage_where` 找到材料）。
- **证据账**（`chat::evidence`）：存回答时扫 `transcript`，记「真读到过」的编号和原话。只有工具真交回那一段原文才算（`evidence::delivered`）；正文里本来带的编号交回前换成全角（`kb::cite::defang`）。右栏、`@` 旧对话只认看着的这一支（`evidence::on_branch`）。
- **压缩**（`chat::compact`）：到模型上下文 80% 先压，留最后两回，较早的交给这段对话的模型写摘要，存进 `chat_summaries` 后不再变（缓存稳）；原消息不改。反复压由 `compact::due` 控制。
- **一回之内收起旧结果**（`harness/clear.rs`）：只改要发的那份，`transcript` 原样。
- **ASK 卡**（`harness/ask.rs`）：参数照 Claude Code 的 AskUserQuestion。先把这一回存下再等站主；卡有随机号，答的时候核对，对不上回 `CARD_GONE`。回答线程收尾靠 drop guard，panic 也不把对话卡死。

## 工具权限

- 写文献库、换预设等的工具归 `harness/perms.rs` 一处管。档存在设置 `agent.permissions`（never / ask / auto），下次保存时清掉工具清单里已退役的键。没存的能撤的 auto、不能撤的 ask，不能撤的写成 auto 也照 ask。不要在别处另开写入口，有测试扫源码守着。
- ask 先在回滚的事务里试写，不过就交回「没改：原因」不出卡；做的实现在 `chat/changes/`，每个领域一个文件管计划、做、撤。
- 单独花钱的活要不要先问只由 `perms::Spend` 判定：一次超过 $3、算不出，或这一类 24 小时合计超过 $20，会超月上限也问（站主 2026-12-14 定，和 agent-engine 同一套数）。MCP 代调另走[引擎的报价和放行规则](decisions/engine.md)。
- 插件关掉（设置 `agent.plugins.off`）对模型就是不存在：工具、技能名录、斜杠命令、权限表都没有；必带的 `basic`、`kb`、`project` 关不掉。

## 插件、技能

- 插件清单在 `src-tauri/defaults/plugins/<名>/.claude-plugin/plugin.json`（Claude Code 格式加一节 `pith`），由 `plugins.rs` 编进 App。自带九个插件（basic、excel、files、kb、library、pdf、project、web、word），`TOOLS` 里每个工具的 `plugin` 指向所属插件。
- 技能三处：自带（`插件:技能`）、站主的（Studio 的 `Skills/<名字>/SKILL.md`，平铺）、项目里的 `skills/`、`.claude/skills/`、`.agents/skills/`。同名项目的盖过站主的。

## 项目和快照

- **路径一律先规范化**（`project/roots.rs`）：拒 `/`、家目录、数据目录、`~/Zotero`、`~/Pith`、`~/Pith Dev`、`~/Library`、点文件夹等，Studio 里照 Studio 的规矩（`SEALED` 那几个、Studio 本身、`Projects/` 本身不行）；禁区名单只有 `roots::off_limits` 一份，文献入库也从它取；解软链接只用 `roots::real`。软链接指到项目外的不读。
- 项目模板是文件（`defaults/init/<类型>/`，`build.rs` 编进 App）。`init::create` 只往空文件夹或新文件夹写骨架，有东西的一个文件不加。默认位置 `<Studio>/Projects`。
- 「项目」插件只在项目里的主对话给。读都先 `canonicalize`、必须在项目文件夹里。改文件只有引擎工具交回新文件这一条路（`project/write.rs` 的 `resolve_write`、`place`、`commit`）：只写能改的文件夹、不写 `.git`、一批全写或全不写；同一项目同一时刻只一段对话能改（`project/workers.rs` 的「笔」，拿不到就排队）。
- **快照和撤销**（`project/undo.rs`）：每个能改的文件夹一个 bare 影子仓库在 `数据目录/snapshots/`；什么算不拍只有 `undo::ignored` 一处；撤销不删新建的文件，只挪回或挪进 `trash/`。超过 30 天由 `sweep.rs` 清掉，撤不了会明说。Studio 的快照同一套，放 `snapshots/studio/`。

## 命令行工具

- `cli_tools.rs` 管 `Studio/CLI/`：`gcloud/google-cloud-sdk/`（官方包解开的样子）、`codex/`（`npm install --prefix`）、`bin/` 里指向两者的相对软链接（Studio 整个挪走照样指得对）。命令 `cli_status`、`cli_install`、`cli_path_set`、`cli_reveal`；开关存设置 `cli.path`。
- 版本、登录状态只看文件，不运行工具、不读凭据内容（`decisions/project.md`）。
- 安装、更新在后台线程里做（出 panic 也收尾成失败），进度经 `cli-changed` 事件给界面；下载的连接要显式指 native-tls（Pith 只编进了它，ureq 默认的 rustls 碰到 https 会 panic）；先装进临时文件夹，成了再换进 `CLI/<工具>/`，失败不留半截。找 `npm` 起一次登录的交互 shell 拿绝对路径（站主的 `npm` 是 nvm 装的，图形界面的 PATH 里没有）。执行器（`Runner`）可替换，测试里全是假的、不联网。
- 命令路径：正式版在 `~/.zshenv` 里维护带头尾标记的一段，把 `<Studio>/CLI/bin` 加到 `PATH` 前面。
- Vertex 找 gcloud（`gateway/vertex.rs` 的 `find_gcloud`）先找 `<Studio>/CLI/bin/gcloud`。

## 原文、PDF、联网

- 原文层只有一层（`kb::layer::home`），界面上没有页面，全自动进来：文献库 PDF 入库时 `kb::pdf::ensure` 建材料，后台读完字（`pdf::index` 调 `kb::pdf::on_pdf_ready`）再切块；解析好的书（`concept_texts`）是 `full` 材料；Studio `Sources/` 下能读的文件和存下的网页由 `kb::layer::sync`（启动和换 Studio 时全量）和 `sync_paths`（监听到的路径）同步，跳过隐藏文件、`.assets/`、软链接；对话里取回的网页存下就进（`kb::store::plant_web`）。
- 本机文件原地读，不复制（`kb_files.path` 绝对、`copy_path` 相对 Studio）。改过的文件同一份材料重读；文件没了标 `missing_at`，材料和编号留着。
- 检索：`kb::passages::sync` 切块 → `search.kb_fts`（按词）+ 后台补向量（`kb::index`）→ `kb::retrieve`（向量 40 块 + 按词 24 块，候选池 64，译本映射回原著，本机重排）。向量和重排只决定给谁看哪些段落，原文引用照旧确定性核对。本机服务不可用时退回按词，并告诉模型。
- 向量是派生数据，存 `search.db`，按「模型键/维数」分开存，段落变了重算；后台补（`kb::index::start`），不在启动时一次建完。
- 同一来源 `(source_kind, source_ref)` 只有一份；重读是更新同一份，块按编号（`anchor`）对回，没改的块 id 不变、引用不断。
- 本机文件、图、表格的读入走各自的引擎，入口在 `kb/files.rs`、`images.rs`、`tables.rs`；文件里抽出的图存进同名 `.assets/`。图片材料的识别走 engine-pdf 的本机 OCR。
- 本机 PDF 只看不标注，模型用 `FILE-n` 读；文献库 PDF 用 `PDF-n`（附件号），只放行库里的。块不跨页，记物理页码。
- 页码一律物理页码（从 1 起），页标签另给。
- PDF 后台读字（`pdf::index`）逐页存、可续；扫描页本机识别。文字层碎成一两字一行的，开着 `pdfium` 用 PDFium 整行，仍碎当扫描页。
- 页图给能看图的模型（`gateway::images`）：存成文件，对话只记 SHA-256；一次请求最多带最近 16 张；看不了图的模型没有这些参数。
- 联网只在 Rust 里：做法以 `web/mod.rs` 开头为准。只取这段对话里出现过的网址，engine-web 本机取（守 robots.txt，不取本机和内网），取不到照实说；不能搜。取回的页存进 `Sources/Web/`，段落进原文层。
- 联网补全：只发标识和题名；没打开时 Rust 拒绝联网；后台一次一条，读库、联网、写库分开拿锁。

## 本机服务

- `local/`：向量（`127.0.0.1:8081`，`/v1/embeddings`）和重排（`127.0.0.1:8082`，`/v1/rerank`），端口是 `llmctl.sh` 定的。位置 `<Studio>/LLM`（`PITH_LLM_DIR` 覆盖），只读清单 `config/models.json` 第 3 版（每类全部项：`key`、`id`、`name`、`context`，向量另有 `dimension`、`query`、`task`，重排另有 `candidates`、`documentTokens`、`queryTokens`）。
- 启动后在后台起（`warm`，不挡启动）：先看 `/health`，再用 `/v1/models` 认端口上跑的是清单里哪一项，就用那一项；没人起时 `llmctl.sh start <第一项> --by pith`，最多等 45 秒。用到时（`ensure`）没在跑也照这样起。退出、闲置都不停，没有代码调 `stop`。
- 向量的签名 `vec_tag` = `键/维数`；重排门槛 `rerank::FLOOR` = 0.05，每批照清单的 `candidates`、长度上限。
- 三种模式：`Real`、`Mock`（测试和 `PITH_LOCAL_MODELS=mock`，按字散列，不起进程）、`Off`（找不到文件夹、清单不对或 `PITH_LOCAL_MODELS=off`）。开发版的 Studio 里 `LLM/` 是空的，所以默认关。

## 文献库、入库、备份

- 文献库 ⌘Z（`edit/undo.rs`）：改数据的命令走 `edit/commands.rs` 的 `undoable`，在 SQLite session 里跑，changeset 压进 `AppState.history`（最多 100 步，只在本次打开期间）。任何冲突整步不做并清空这一摞；放完查外键，多出悬空行也整步回滚。不记 `settings`、`field_sources`、`reader_states` 等；永久删除、导入、整库恢复不可撤。
- 字段来源高低：站主 > 查到的 = 导入的 > 模型 > PDF 属性；站主改过或清空过的谁都不换（`field_sources`、`edit::By`）。
- 文献入库（`import/intake/`）由后台线程跑队列，每步写回状态，重开可续。联网和读模型在库锁外。一次打开首次写库前备 `before-intake`。App 外壳 `App.tsx` 监听 `intake-changed`、`library-changed`，在任何一屏都更新入库和文献列表的查询缓存。
- 不收的地方（`intake::forbidden`）：`roots::off_limits`、当前数据目录、Studio 的 `SEALED` 那几个，挪了地方的数据目录按里面的标志认。这些地方不让收也不让盯。
- 导入：先预览不写库；导入时先 `before-import` 备份，一个事务写入并核对，失败回滚并撤掉这次放进 `Library/` 的文件。
- 升级和备份保留见[数据决定](decisions/data.md#migration-和设置键)。
- 恢复：来源在锁外先升到最新版本并核对；锁里停联网补全、库代号加一、清撤销记录和入库运行状态、做「恢复前」备份、整库复制、重建索引，导出里的原件放回 Studio（不覆盖不同的）。主库打不开时原文件挪进备份目录再恢复，失败挪回。
- 导出目录、恢复的保留项见[整库导出和恢复](decisions/data.md#整库导出和恢复)。

## Word

- **Word 引文**：Word 里的宏（`src-tauri/word/`）只读写 Word → AppleScript → `pith-bridge.sh`（读 `service.json`，Pith 没开就启动）→ 本机服务 `127.0.0.1:<随机端口>` + 令牌（`word/service.rs`）→ `word::bridge` 刷新计划 → 前端 citeproc-js 排版 → 回到宏。Word 外直接改 .docx 副本，写完用独立解析器核对。文档里的数据：引文控件 `pith:cite:<ID>`、书目控件 `pith:bibliography`、数据部件 `urn:pith:citations:v1`。
- **学校规范排版**从对话框的 `/` 菜单选「排版」（`/format`），也能从对话历史打开已有排版记录。提炼要求和生成文档计划各调用一次模型，经 `gateway::port` 使用「Word 排版」格，先估价、确认后再发。排版、校验、统计由程序完成，校验器用另一套解析器。模型输出只当数据，由 JSON Schema 和 Rust 反序列化限定结构，逐项核对才用。拒答直接报错让用户重试，不换模型。
- `agent_status` 返回 `mock`、`hasKey`、`budgetUsd`、`monthSpentUsd`。

## 文本层（书）

- 文本（EPUB 或 PDF）解析 → 译本按章对齐 → 存进 `concept_*` 表；PDF 走 Mathpix（先算页数和费用，确认后再转）或本机取字。重新解析（`concept/reparse.rs`）就地换文本、不存第二份，先做「导入前」备份、一个事务内重对锚点，中途出错整个回滚。
- 读书的页（`src/concept/Book.tsx`、`Reader.tsx`）从文献库附件、原文面板和 ⌘K 的「书」进；原文层里的书是 `concept_text` 材料，块带段落号和页码。

## 踩过的坑

- `convertFileSrc` 会把斜杠编成 `%2F`，自定义协议先解码再认（`protocol::locate_any`）。
- `VACUUM INTO` 不能在事务里跑：「导入前」备份要在事务外做。
- 资源约束：M3 Pro / 18 GB，菜单栏常驻时不开本机语言模型、不起别的重型服务（`CLAUDE.md` 规则 4）；PDF 文本提取按需、可取消。
