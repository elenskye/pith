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
| `chat/` | 对话：输入框（`/` `@` `#`）、回答、ASK 卡、改库卡、浮出栏 |
| `kb/`、`library/` | 知识库；文献库（含入库的行） |
| `reader/` | 阅读器（单独打包，第一次阅读才加载） |
| `concept/` | 读书的页（`Book.tsx`、`Reader.tsx`）和解析成文本的弹窗 |
| `format/` | 排版 Agent 的页（设置 › 旧流程） |
| `settings/` | 设置各页、说明书、插件库、权限表、命令行工具页（`CliSettings.tsx`） |
| `cite/`、`picker/` | 引文排版（citeproc-js，CSL 来源见 `cite/SOURCES.md`）；Word 插入引文的搜索窗 |
| `import/`、`metadata/` | 导入；联网补全的界面 |
| `shared/` | `ipc.ts`（唯一的 invoke 入口）、`controls.tsx`（下拉、弹层定位）、`marks.tsx`（图形）、`theme.ts` |
| `vendor/` | `pith/` 视觉方案已发版本，不手改；`engine-pdf-web/` 阅读器套件，Pith 自己存的一份 |
| `dev/` | `?mock` 的假后端，打包时剔除 |

## 后端 `src-tauri/src/`

| 模块 | 管什么 |
| --- | --- |
| `lib.rs`、`paths.rs`、`db.rs`、`common.rs` | `AppState` 和启动顺序、命令注册、数据目录、`Tx`、ULID。`AppHandle`、`App`、`WebviewWindow` 用 `crate::` 的别名（正式是 Wry，测试是模拟运行时） |
| `studio.rs`、`originals.rs`、`sources.rs`、`store.rs` | Studio 的位置和骨架；文献原件（`Library/`）；网页和本机文件的原件（`Sources/`）；扩展名等小工具 |
| `gateway/` | 模型网关：四种线协议、预设、价格、密钥、记账、`port`（排版用）、`mock` |
| `harness/` | Agent 循环、固定工具（`tools/table.rs`）、权限（`perms`）、ASK 卡、计算、`brain`（模拟模型） |
| `chat/` | 对话：存、一回回答、实时状态、证据账、引用编号、压缩、`changes/`（写工具怎么做怎么撤）、写成 Markdown（`export`）、说明书 |
| `kb/` | 知识库：材料、段落块、检索、引用、对齐、种进来的各条路 |
| `local/` | 本机服务：向量、重排 |
| `web/`、`net.rs` | 联网：取回、找、快照；下载 |
| `pdf/` | 接 engine-pdf 的唯一一处：后台读字、Mathpix、给模型的工具 |
| `project/` | 项目、只读工具、引擎交回的文件写回、快照撤销（项目和 Studio）、项目技能 |
| `engines.rs`、`plugins.rs`、`prompts.rs` | 装好的 `engine` 命令的工具；插件和技能；提示词库 |
| `library.rs`、`edit.rs`、`edit/`、`fields.rs`、`dedup.rs`、`search.rs`、`text.rs` | 文献库查询、写操作和 ⌘Z、字段规则、去重、搜索索引 |
| `reader.rs`、`reader/`、`protocol.rs` | 标注和阅读位置；`rl-file://` 协议 |
| `import/`、`metadata/` | 导入、文献入库队列（`import/intake/`）、盯文件夹、联网补全 |
| `backup.rs`、`transfer.rs`、`transfer/` | 快照备份；整库导出、恢复 |
| `concept/` | 文本层的 App 一侧：存取、重新解析、命令（名字沿用 `concept`） |
| `word/`、`agent/` | Word 集成；排版 Agent，另有全 App 共用的 `usage`（用量账本、月上限）和 `secret`（钥匙串） |
| `cli_tools.rs` | 命令行工具页：`Studio/CLI/` 里的 gcloud、Codex |
| `snapshot.rs`、`window.rs`、`autostart.rs`、`fixtures/` | 换配色的网页截图；关窗口不退出和菜单栏图标；开机自启；模拟模式的合成网页 |

## 通用规矩

- 命令返回 `Result<T, String>`，错误是给用户看的中文。命令清单以 `shared/ipc.ts` 为准，Rust 一侧在各模块 `commands.rs`，两边一一对应。
- 数据库命令是 `#[tauri::command(async)]`；改内容的命令提交后更新搜索索引。
- 数据库打不开 App 照常启动，界面显示原因。退出时 `AppState::close` 把 WAL 并回主库，退出后的 `library.db` 单独拷走也完整。
- `search.db`（派生）以 `search` 名 ATTACH 到主连接；版本不对清空重建，启动时比对文档集合。
- `pdf-text.db` 以 `pdftext` 名 ATTACH：存每份 PDF 每页的字（识别贵，所以不和 `search.db` 合）。不进备份和导出；表变了把 `pdf/store.rs` 的 `VERSION` 加 1，打开时整个重读，不写 migration。
- 界面只经 `rl-file://localhost/<附件 id>` 取文件，不暴露路径；只给 PDF 和图。网页的图、知识库的图是 `web-image/`、`kb-image/` 子路径，知识库的本机文件是 `kb-file/`。
- 程序自己花钱的（排版的 `format_*_prepare`、转书的 `concept_text_prepare`）都是两段：先算要发什么、多少钱（不联网），确认后再调执行的命令。
- 只影响显示的偏好（标签栏开合等）用 `useStoredState` 存 WebView 的 localStorage，不进库不进导出。
- 弹层定位只用 `shared/controls.tsx` 的 `useAnchoredPop`；不用系统 `<select>`、`<datalist>`。藏着东西的外框用 `overflow: clip`，否则焦点落进藏着的面板会把整屏挪走。
- 文本框一律关 macOS 自动更正、大写、拼写、自动填充（`shared/plainInputs.ts`），作者名、DOI 原样存。
- 主窗口关掉 Tauri 的 `dragDropEnabled`：开着时网页里的 HTML5 拖放收不到。要「拖文件进窗口」就在网页里接 `drop`。
- 正式版用固定自签名证书签名：系统认成同一个 App，钥匙串里的密钥更新后还能读（第一次读问一次密码，点「始终允许」）。
- pdf.js 视图里一律 `content-box`（`reader.css`），否则画布比文字层小一圈、高亮错位；App 的 `.page` 会套到 PDF.js 的 `.page` 上，`reader.css` 里还原。pdf.js 资源由 `vite.config.ts` 的 `pdfjsAssets` 提供，`dedupe` 让 pdfjs-dist 只用 Pith 这一份。
- 阅读器套件改源码后跑 `scripts/engine-web.sh --build` 换掉 `dist/`、重写 `SHA256SUMS`；`dev`、`check`、`app:*` 先核对没被单独改过。
- 关窗口不退出（`window.rs`）：⌘Q 和菜单栏的「退出 Pith」才退，有回答在跑时先问；退出时先停回答（没写完的存成「停了」）。菜单栏图标（`icons/tray.png`，从 `pith.svg` 用 `scripts/tray-icon.swift` 渲染的模板图）只在非开发版建，开发版设 `PITH_TRAY=1` 才建；有它时主窗口藏起来、又没别的可见窗口，程序坞图标跟着藏（`Accessory`），窗口拿回来时切回 `Regular`。主窗口在 `tauri.conf.json` 里默认不显示，setup 末尾才 `show`，带 `--hidden` 且有菜单栏图标时不开窗口。
- 开机自启（`autostart.rs`）：开 = 写 LaunchAgent `<identifier>.autostart.plist`（启动参数 `--hidden`、`AssociatedBundleIdentifiers` 让登录项里显示成 Pith），关 = 删掉；开关的真值看文件在不在。正式版写 `~/Library/LaunchAgents/`，启动时 App 挪过位置就重写路径；开发版和测试目录写 `<数据目录>/LaunchAgents/`（launchd 不读）。命令 `autostart_status`、`autostart_set`。

## Studio 和原件

- 所有模块只从 `studio.rs` 取 Studio 下的位置，不自己拼；库里记的路径一律相对 Studio（`Studio::rel`、`abs`）。启动时、换位置时只补骨架里缺的文件夹（十一个，`Chats/` 下五家），别的东西一律不动。启动时、整库恢复后还删旧设置、把 Studio 里的项目认回来（`project::init::adopt`）。
- 换位置（`studio_home_set`）只换指向，后台把记着的原件在新位置上过一遍；本机服务的位置要重开 Pith 才跟过去。
- **文献原件**（`originals.rs`）：取附件的文件一律经 `originals::file`（文献库、`rl-file://`、阅读器、知识库……），放文件一律经 `stage` + `place`（先写到同一个文件夹的临时名、设只读、再改名）。改题名后 `sync` 改名、把并掉的条目的原件挪进留下的那条；启动后 `scan` 后台把全部附件过一遍（先 `stat`，不在的才按大小和 SHA-256 在 `Library/` 里找，找、算哈希不占库锁）。永久删除经 `Trash`：正式版 NSFileManager 放进系统废纸篓，别的放 `<数据目录>/Trash/`。
- **Sources**（`sources.rs`）：网页（`Sources/Web/<主机名>/`）和种进知识库的本机文件（`Sources/Files/`）的原件，规矩和 `Library/` 一样（只读、按内容认回来、同内容不存第二份）；抽出来的正文是缓存（`web::snapshot`，`cache/text/`）。
- **对话写成 Markdown**（`chat/export.rs`）：存好回答、换支、改标题以后 `export::start` 在后台写，不挡回答，写不成只记日志。
- **笔记**（`notes/`，3.1.0）：`save` / `update`（Markdown 入口和结构化入口走同一条路）先校验（`markdown.rs`：小标题、长度、`confidence`、模型编号表），在 `WRITING` 锁里分配编号、拍 `Notes/` 的快照、经 `.pith/.notes-<日志号>/` 暂存后一次换进去（失败换回），记日志，当场建进索引并算相似笔记。日志 `notes/log.rs`：`<Studio>/.pith/log.jsonl`，命令 `notes_log`、`notes_log_undo`。双链解析 `wiki_links`、小标题中英对应 `section_key` 给 3.2.0 连线用。
- **盯 Studio**（`studio_watch.rs`，3.1.0）：一个后台线程用 `notify`（macOS FSEvents）递归盯 Studio 根，外加入库「盯着的文件夹」（非递归）；事件按类攒 1.25 秒：`Notes/`、`Chats/`、`Skills/` → 建索引和记日志；`Library/` → `originals::scan`；`Sources/` → `sources::scan`；盯着的文件夹 → 叫醒入库线程（`nudge_scan`；没放稳的 6 秒后再看，十分钟兜底扫一遍，原来的 20 秒轮询拿掉了）。`Projects/` 和 `.` 开头的、`LLM/`、`CLI/` 这些不管。Studio 换位置、整库恢复时换成盯新的根。Pith 自己刚写的（路径 + 内容哈希，30 秒内）不记成外面写的。
- **Pith 的工具**（`pith_tools/`，3.1.0）：一份清单给两个 MCP 口和（3.4.0 起）Pith 自己的 Agent 共用。清单在 `pith_tools/specs/<名字>.json`，格式就是 agent-engine 的 `ToolSpec`（`engine_core::tool`），调用前 `prepare_args` 校验参数、补默认值；`check_all` 和清单里的例子都在测试里跑。入口 `call(名字, 参数, Ctx)`，`Ctx` 带 `AppState` 和客户端（原名 + `Family`）。十一件：存笔记、存技能、存对话、搜（笔记、对话、技能、原文）、读一个点、读原文（`kb::read::read_with_pages`，带物理页码）、搜文献库、拿题录（`word/csl.rs` 的 CSL-JSON，或一行一条的简版）、合并两篇笔记、标取代、列没整理的对话。都不调模型（测试读源码守着）；写的几件一回一个快照、一条日志，要能撤：拍不成快照就不写。
- **本机 MCP**（`pith_tools/mcp.rs`、`access.rs`）：同一个可执行文件带 `--mcp` 起（`main.rs` 在 Tauri 之前分开），标准输入输出、按行的 JSON-RPC，自己写的，没用 MCP 库；协议版本认 2024-11-05 到 2025-11-25。GUI 启动、换 Studio 时写 `<Studio>/CLI/bin/pith-mcp`（一行 `exec <本程序> --mcp`）。MCP 模式只打开库（版本不对就每个请求都答「先打开一次 Pith。」），不升级、不备份、不起后台线程。`initialize` 的 `clientInfo.name` 按名字认家（`Family::from_client_name`），开关、次数、见过的客户端在 `tool_access`、`tool_calls`、`tool_clients`；没有行时不花钱的开、花钱的关；每 5 秒看开关变没变，变了发 `tools/list_changed`。和开着的 Pith 一起写：库靠 WAL + `busy_timeout`，Studio 靠 `<Studio>/.pith/write.lock`（`flock`，和进程内的 `notes::WRITING` 一起，`notes::WriteGuard`）；Pith 的监听看到 60 秒内日志里已记过（路径 + 内容哈希）的改动只建索引不再记日志。
- **引擎工具的开关和转出**（`engine_tools.rs`、`pith_tools/engine.rs`，3.1.0）：设置 › 引擎工具经 `engine callers` / `usage` 读写开关、读 30 天次数和 24 小时花费；改了就清掉对话的清单缓存（`engines::refresh`）。底照 `engines::ledger_of`（真调共用、模拟用数据目录）。MCP 按家缓存引擎清单，`callers.json` 的修改时间变了才重读；列工具 = 那家开着的 Pith 工具 + 引擎给那家的；调用时文件参数要绝对路径（云端再 `canonicalize` 限在 Studio 里），页图作 MCP 的 image 内容，出的新文件独占新建在 `save_as` 或 `Studio/Projects/Pith 引擎/`；Mathpix 用 Pith 的密钥、先报价查月上限。
- **云端 MCP**（`pith_tools/remote/`，3.1.0）：
  - **HTTP**（`http.rs`，`tiny_http`）：只听 127.0.0.1，正式版 8775、开发版和 `PITH_DATA_DIR` 8776、试用口 `--mcp-http` 8777（和 Pomelo 的 8765–8767 错开）。每个请求先查 `Host`（设置的域名，或本机加这个端口）和 `Origin`（有就得同一个主机），不对 403；元数据地址由查过的 Host 拼，不信 `X-Forwarded-*`。`/mcp` 要 Bearer 令牌，没有 401 带 `WWW-Authenticate`；POST 答 JSON（不开 SSE），只有通知 202，GET 405，DELETE 结束会话。`initialize` 给这个授权建会话（`Mcp-Session-Id`，最多 32 个），别的授权的 404。JSON-RPC 走本机 MCP 同一个 `mcp::request()`（家取自授权、来路 `Origin::Cloud`），所以两个口的工具清单逐项一致（测试守着）。一个请求一个短线程，最多 8 个，多了 503。
  - **登录**（`oauth.rs`，最小的 OAuth 2.1，没有密码）：发现（RFC 9728、8414）、动态登记（只收公开客户端）、PKCE S256、刷新。只在站主点「连接」后的 120 秒里收登记（最多 3 次）和一次授权，窗口外一律拒、不留东西；浏览器的等待页和 Pith 里的允许卡显示同一个 4 位配对码，等 5 分钟；code 只回给发起的那个浏览器（`/authorize` 种的 cookie）。回调只认 claude.ai、claude.com、chatgpt.com、agent.meta.ai（https、无端口、无用户名、无 `#`）。码 5 分钟一次；访问令牌 1 小时、只在内存存哈希；刷新令牌用一次换一次，前一个再被用整个授权作废；授权 30 天没用或满 90 天到期；登录路径一分钟合计 30 次。登记和授权（刷新令牌只存当前和前一个的 SHA-256）存在设置 `mcp.remote.auth`，按递增票号写，旧快照盖不掉「断开」。
  - **起停和隧道**（`mod.rs`）：设置 `mcp.remote.on`（没有 = 开）、`mcp.remote.host`（默认 `mcp-pith.elenskye.com`，只收子域名）。App 启动时起、退出时停，缩进菜单栏照跑；`--mcp` 模式不起。命名隧道只在正式版、正式数据目录：Homebrew 的 `cloudflared`，没有 `pith` 隧道才建，`route dns` 不加 `--overwrite-dns`（已有记录指的就是这条隧道才当成功），`tunnel run --url`；断了 5 秒起翻倍到 300 秒重试；上次留下的按 `<数据目录>/mcp-tunnel.pid` 核对命令行后停掉。开发版、临时数据目录只起本机 HTTP。
  - **试用口** `pith --mcp-http [addr]`：只在设了 `PITH_DATA_DIR`（不能是 `~/Pith`）时能用，登录自动允许、多认 `http://127.0.0.1:<端口>` 的回调（归「其他」），stderr 每个请求一行（不打数据和头的值）。给本机脚本走 OAuth 用。
- **Studio 索引**（`studio_index.rs`，派生数据在 `search.db`：`studio_files`、`studio_fts`、`studio_vecs`）：收 `Notes/**/*.md`、`Chats/**/*.md`、`Skills/**/SKILL.md`；按词和 `search.rs` 同一个 tokenizer；只给笔记的 `claim`、`answers` 各存一个本机向量，服务没起时先只建按词的、30 秒后补。整条路不拿模型网关（测试读源码守着）。找相似：向量余弦 ≥ 0.75 取前 5，向量用不了退回按词取前 3。命令 `studio_search`（⌘K 的笔记、对话、技能）、`studio_open_file`（默认程序打开）。
- **快照**：项目的照旧；Studio 的走 `project::undo::before_write` / `StudioWrite::finish` / `undo_last`（`decisions/project.md`「Studio 的快照」）。设置里存、建、删技能之前拍，`skills_undo` 撤。

## 视觉和引擎怎么接

- 视觉：`src/vendor/pith/` 是 Atelier 方案 `pith` 的已发版本（`VERSION`、`SHA256SUMS`），不手改；图形只从 `shared/marks.tsx` 取。同步照 `CLAUDE.md` 规则 9。
- 程序自己调的引擎（阅读器查找和导出、入库读 PDF、抓取取正文、知识库读文件和表格、文本层读 EPUB 和 Mathpix、排版 Agent 的排版和核对）编译进来：`src-tauri/Cargo.toml` 里 `engine-*` 钉同一个 agent-engine tag，`crates/concept-engine`、`crates/pith-word` 也钉它。用的包：engine-core、engine-pdf（`pdfium`、`fake`，测试加 `samples`）、engine-web（`render`）、engine-txt、engine-excel、engine-word（不开 feature，测试加 `samples`：排版 Agent 用 `spec`、`plan`、`format`、`verify`、`checks`、`structure`（`agent/`）；知识库、抓取读 Word 用 `package` + `outline`；`crates/pith-word` 用 `package`、`xml`）。
- **开发中用本机 agent-engine 1.3.0**：根 `Cargo.toml` 用 `[patch."https://github.com/elenskye/agent-engine"]` 指向 `../agent-engine`。装正式版前拿掉覆盖，三处依赖改钉同一个已推的 tag。
- 模型用的工具走装好的 `engine` 命令（`engines.rs`）：第一次用到时读 `engine tools`，挑出不改文件、不出新文件的；出新文件的只在项目里的主对话给；给不给看引擎里 Pith 那列的开关（默认网页引擎全关），再套 Pith 自己那层（`engines::app_allows`：和「联网」插件同名的 `web_fetch`、`web_find` 不给；花钱的只给 `pdf_mathpix`，只在正式版）。开关改了清掉缓存，下一句话就是新的。重装 `engine` 后重开 Pith 就有新工具。
- 调用经 `engine call … --context -`：交 App 名、允许读的文件（模型写的 `PDF-12`、`FILE-3`、项目里的路径由 `engines::resolve` 换成真路径；哪些参数是文件只在 `engines::file_slots`：模板、对比的两份、要放进去的图片也算）、密钥、账本、覆盖（`word_edit`、`word_comment`、`word_compare` 写进文件的作者是 Pith）。附件放每次调用自己的临时夹，结果里的真路径换回编号。只出页图的（`pdf_render`、`excel_pages`、`word_pages`）只给看得了图的模型。
- Word 正开着的那份（同目录有 `~$` 锁文件）：Word 的写工具先 `check_only` 预览，逐段对照做成改动卡（`chat/opened.rs`，在 `ChatEnv::engine` 里等），站主勾了、Word 里关了这份才真写，照旧拍快照能「撤销这一回」。
- `engine` 最低版本（`MIN_VERSION`）是 1.3.0，读清单和调用都交 `caller: "pith"` 和同一账本设置。`engine` 没装、太旧或清单读不出时，对话、提示和结果里都没有引擎工具（`engines::has`）。
- 测试里 `Toolbox::main()` 用编进来的清单（`engines::built_in_manifest`），不看装没装。
- 花钱的账本是 agent-engine 的共用账本（也是引擎开关文件、调用日志的底），Pith 只读自己名字的行（`agent::usage::Ledger::all`）计入用量和月上限，不另记；模拟时交 `off`（开关用默认值），`cargo test` 放在数据目录里。

## 模型网关

- 路径：Agent 循环 → `gateway::meter::send`（按最坏情况查月上限）→ `Model::send`（`HttpModel` 或模拟）→ 记一行账。
- 月上限只有 `agent::usage::fits` 一处查，对话、排版、估价都调它。
- 模型是站主在设置里填的；预设 = 模型 + 想多深 + 说明；「用在哪」两格（入库、排版）各选一个预设（`model.slots`）。
- **预设怎么挑只有一处**（`gateway::presets::choose`）：这段对话换过的 → Picky 的 → 「日常」。
- 私有数据（思考签名、密文）只回放给同一来源（同一家、同一个模型），换了就丢；Anthropic 只看是不是同一家，换 Claude 模型照发。
- **思考块绑着前文**：Claude 5 系的签名记着前面全部内容，前文变了再发就报错。`harness/bind.rs` 每次发之前和上一次比，从第一处不同起拿掉后面 Anthropic 的思考块。任何改发出去前文的地方（`clear`、`images::cap`）都走它。
- 开发版、测试、`?mock` 用模拟模型（不联网、账本记「模拟」）；正式版或 `PITH_REAL_MODEL=1` 用真接口。
- 密钥只经 `gateway::keys` 取；服务回的报错先遮密钥再截短。正式版密钥在钥匙串（`agent/secret.rs`）。人民币计价的接口按 `model.cny_per_usd` 折美元记账。

## Agent 循环和对话

- 一回回答在后台线程跑（`chat::run`），马上返回；界面轮询 `chat_live`，`chat_stop` 停。同一段对话同时只答一句：`Runs::claim` 先占位再存站主那句，占不到就不存。
- 工具接口是 `harness::tools::Env`：App 里是 `chat::env::ChatEnv`（不碰 Tauri，真实验收也用它），测试里是假的。
- 自带工具 30 个，按插件分：basic 8（`calculate`、`ask_user`、`deliver`、`update_plan`、`conversation_read`、`load_skill`、`chat_preset`、`project_init`）、kb 5、library 8、web 2（`web_fetch`、`web_find`）、project 7（`list_directory`、`read_file`、`find_files`、`search_text`、`propose_skill`、`read_notebook`、`undo_round`）；引擎工具另算。清单以 `harness/tools/table.rs` 为准。
- 发给模型的对话只往后追加（`sent` + `transcript`）；`sent`、`transcript` 不给前端。
- 同一批工具：只读的并行，交付卡按顺序，ASK 卡最后过闸门等站主。
- **一支对话**：消息有 `parent_id`，`conversations.leaf_id` 是看着的那一支的末尾；`history()` 只走这一支。重答在站主那句下加一版；那一回改了文件且能撤销的，自动先撤销。
- **引用编号整段对话连着编**（`chat::numbers`）：模型写 `[P123]`（知识库）、`[W12]`（网页）、`[C1]`（计算），存的时候照这一支的表换成 `[n]` 写死。老对话第一次读时 `numbers::backfill` 重排，核对不上的整条不动。交付卡进知识库的正文从 1 编。
- **证据账**（`chat::evidence`）：存回答时扫 `transcript`，记「真读到过」的编号和原话。只有工具真交回那一段原文才算（`evidence::delivered`）；正文里本来带的编号交回前换成全角（`kb::cite::defang`）。右栏、`@` 旧对话只认看着的这一支（`evidence::on_branch`）。
- **压缩**（`chat::compact`）：到模型上下文 80% 先压，留最后两回，较早的交给这段对话的模型写摘要，存进 `chat_summaries` 后不再变（缓存稳）；原消息不改。反复压由 `compact::due` 控制。
- **一回之内收起旧结果**（`harness/clear.rs`）：只改要发的那份，`transcript` 原样。
- **ASK 卡**（`harness/ask.rs`）：参数照 Claude Code 的 AskUserQuestion。先把这一回存下再等站主；卡有随机号，答的时候核对，对不上回 `CARD_GONE`。回答线程收尾靠 drop guard，panic 也不把对话卡死。

## 工具权限

- 写文献库、知识库、换预设等的工具归 `harness/perms.rs` 一处管：档存在设置 `agent.permissions`（never / ask / auto）；没存的能撤的 auto、不能撤的 ask，不能撤的写成 auto 也照 ask。不要在别处另开写入口，有测试扫源码守着。
- ask 先在回滚的事务里试写，不过就交回「没改：原因」不出卡；做的实现在 `chat/changes/`，每个领域一个文件管计划、做、撤。
- **花钱门槛只在 `perms::Spend`**：和 agent-engine 的规矩一致（一次超 $0.5 或算不出、这一类 24 小时合计超 $5 就问；会超月上限也问），和档无关。
- 插件关掉（设置 `agent.plugins.off`）对模型就是不存在：工具、技能名录、斜杠命令、权限表都没有；必带的 `basic`、`kb`、`project` 关不掉。

## 插件、技能

- 插件是文件夹 `src-tauri/defaults/plugins/<名>/.claude-plugin/plugin.json`（Claude Code 格式加一节 `pith`），`plugins.rs` 编进 App；自带九个：basic、excel、files、kb、library、pdf、project、web、word。`TOOLS` 里每个工具的 `plugin` 指它。流程图 `pith.flow` 由 `plugins::flow_problems` 核对，改了技能忘了改图测试会挂。
- 技能三处：自带（`插件:技能`）、站主的（Studio 的 `Skills/<名字>/SKILL.md`，平铺）、项目里的 `skills/`、`.claude/skills/`、`.agents/skills/`。同名项目的盖过站主的。
- 站主的技能进整库导出（`skills/`）；每天的备份只备数据库。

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

## 知识库、PDF、联网

- 检索：`kb::passages::sync` 切块 → `search.kb_fts`（按词）+ 后台补向量（`kb::index`）→ `kb::retrieve`（向量 40 块 + 按词 24 块，候选池 64，译本映射回原著，本机重排）。向量和重排只决定给谁看哪些段落，原文引用照旧确定性核对。本机服务不可用时退回按词，并告诉模型。
- 向量是派生数据，存 `search.db`，按「模型键/维数」分开存，段落变了重算。
- 一份材料能进几个库（`kb_members`），同一来源 `(source_kind, source_ref)` 全库一份；再种一次是更新同一份，块按编号（`anchor`）对回，没改的块 id 不变、引用不断。
- 本机文件、网址、文件夹、图、表格的读入走各自的引擎，入口在 `kb/files.rs`、`folders.rs`、`images.rs`、`tables.rs`；种进来的本机文件抄一份进 `Sources/Files/`。图片材料的识别走 engine-pdf 的本机 OCR。
- 本机 PDF 只看不标注，模型用 `FILE-n` 读；文献库 PDF 用 `PDF-n`（附件号），只放行库里的。块不跨页，记物理页码。
- 页码一律物理页码（从 1 起），页标签另给。
- PDF 后台读字（`pdf::index`）逐页存、可续；扫描页本机识别。文字层碎成一两字一行的，开着 `pdfium` 用 PDFium 整行，仍碎当扫描页。
- 页图给能看图的模型（`gateway::images`）：存成文件，对话只记 SHA-256；一次请求最多带最近 16 张；看不了图的模型没有这些参数。
- 联网只在 Rust 里：做法以 `web/mod.rs` 开头为准。只取这段对话里出现过的网址，engine-web 本机取（守 robots.txt，不取本机和内网），取不到照实说；不能搜。取回的页存进 `Sources/Web/`，段落存进库。
- 联网补全：只发标识和题名；没打开时 Rust 拒绝联网；后台一次一条，读库、联网、写库分开拿锁。

## 本机服务

- `local/`：向量（`127.0.0.1:8081`，`/v1/embeddings`）和重排（`127.0.0.1:8082`，`/v1/rerank`），端口是 `llmctl.sh` 定的。位置 `<Studio>/LLM`（`PITH_LLM_DIR` 覆盖），只读清单 `config/models.json` 第 3 版（每类全部项：`key`、`id`、`name`、`context`，向量另有 `dimension`、`query`、`task`，重排另有 `candidates`、`documentTokens`、`queryTokens`）。
- 启动后在后台起（`warm`，不挡启动）：先看 `/health`，再用 `/v1/models` 认端口上跑的是清单里哪一项，就用那一项；没人起时 `llmctl.sh start <第一项> --by pith`，最多等 45 秒。用到时（`ensure`）没在跑也照这样起。退出、闲置都不停，没有代码调 `stop`。
- 向量的签名 `vec_tag` = `键/维数`；重排门槛 `rerank::FLOOR` = 0.05，每批照清单的 `candidates`、长度上限。
- 三种模式：`Real`、`Mock`（测试和 `PITH_LOCAL_MODELS=mock`，按字散列，不起进程）、`Off`（找不到文件夹、清单不对或 `PITH_LOCAL_MODELS=off`）。开发版的 Studio 里 `LLM/` 是空的，所以默认关。

## 文献库、入库、备份

- 文献库 ⌘Z（`edit/undo.rs`）：改数据的命令走 `edit/commands.rs` 的 `undoable`，在 SQLite session 里跑，changeset 压进 `AppState.history`（最多 100 步，只在本次打开期间）。任何冲突整步不做并清空这一摞；放完查外键，多出悬空行也整步回滚。不记 `settings`、`field_sources`、`reader_states` 等；永久删除、导入、整库恢复不可撤。
- 字段来源高低：站主 > 查到的 = 导入的 > 模型 > PDF 属性；站主改过或清空过的谁都不换（`field_sources`、`edit::By`）。
- 文献入库（`import/intake/`）：队列加后台线程，每步写回状态，重开能接着做；盯着的文件夹由 `studio_watch` 的文件事件叫醒扫描（`WATCH_FALLBACK` 十分钟兜底）。命令只写队列；线程每步拿一次库锁，联网和读模型在锁外。一次打开第一次写库前备一份 `before-intake`。
- 不收的地方（`intake::forbidden`）：`roots::off_limits`、当前数据目录、Studio 的 `SEALED` 那几个，挪了地方的数据目录按里面的标志认。这些地方不让收也不让盯。
- 导入：先预览不写库；导入时先 `before-import` 备份，一个事务写入并核对，失败回滚并撤掉这次放进 `Library/` 的文件。
- 升级：跨过第 33 版的升级前备份记 `before-v33`（`backup::reset_label`），永不自动删；`0033` 清库（`decisions/data.md`）。
- 恢复：来源在锁外先升到最新版本并核对；锁里停联网补全、库代号加一、清撤销记录和入库运行状态、做「恢复前」备份、整库复制、重建索引，导出里的原件放回 Studio（不覆盖不同的）。主库打不开时原文件挪进备份目录再恢复，失败挪回。
- 整库导出（`transfer.rs`，格式版本 3）：`library.json` + `files/`（库里记着的 `Library/`、`Sources/` 原件，照相对 Studio 的路径放）+ `files.json` + `skills/` + `README.txt`。不跟着导出的：`search.db`、`pdf-text.db`、`cache/`、`snapshots/`、`backups/`、引擎账本、钥匙串。

## Word

- **Word 引文**：Word 里的宏（`src-tauri/word/`）只读写 Word → AppleScript → `pith-bridge.sh`（读 `service.json`，Pith 没开就启动）→ 本机服务 `127.0.0.1:<随机端口>` + 令牌（`word/service.rs`）→ `word::bridge` 刷新计划 → 前端 citeproc-js 排版 → 回到宏。Word 外直接改 .docx 副本，写完用独立解析器核对。文档里的数据：引文控件 `pith:cite:<ID>`、书目控件 `pith:bibliography`、数据部件 `urn:pith:citations:v1`。
- **排版 Agent**（旧流程，设置 › 旧流程）：模型经 `gateway::port` 发「排版」那一格的预设；只有两次模型调用（提炼要求、出计划），先估价、确认后再发；排版、校验、统计都是确定性的，校验器用另一套解析器。模型输出只当数据，结构由 JSON Schema 和 Rust 反序列化定死，逐项核对才用；拒答直接报错让用户重试，不换模型。

## 文本层（书）

- 文本（EPUB 或 PDF）解析 → 译本按章对齐 → 存进 `concept_*` 表；PDF 走 Mathpix（先算页数和费用，确认后再转）或本机取字。重新解析（`concept/reparse.rs`）就地换文本、不存第二份，先做「导入前」备份、一个事务内重对锚点，中途出错整个回滚。
- 读书的页（`src/concept/Book.tsx`、`Reader.tsx`）从文献库附件、知识库的「打开书」和 ⌘K 的「书」进；知识库里的书是 `concept_text` 材料，块带段落号和页码。

## 踩过的坑

- `convertFileSrc` 会把斜杠编成 `%2F`，自定义协议先解码再认（`protocol::locate_any`）。
- `VACUUM INTO` 不能在事务里跑：「导入前」备份要在事务外做。
- 资源约束：M3 Pro / 18 GB，菜单栏常驻时不开本机语言模型、不起别的重型服务（`CLAUDE.md` 规则 4）；PDF 文本提取按需、可取消。
