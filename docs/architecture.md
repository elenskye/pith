# 架构

> 哪块在哪、几块怎么接、代码里看不出的规矩。工程总约定见 `CLAUDE.md` 规则 5，表和数据放哪见 `schema.md`，怎么测见 `testing.md`，站主能做什么见 `requirements.md`，为什么这样选见 `decisions/`。细节以各模块开头的注释为准。

## 目录

- 根目录是 Cargo 工作区：`src-tauri` 加 `crates/` 下四个（模块表在各自 README），输出在根 `target/`。
- `src/`：前端（React 19 + TypeScript + Tailwind v4）。`src-tauri/`：Rust 后端，`migrations/` 顺序编号 SQL，`defaults/` 编进 App 的项目模板，`word/` Word 一侧源文件，`fixtures/` 冻结的样本库和合成夹具，`vendor/pdfium/` PDFium 静态库（不进 Git）。
- `local/`：本机私有，不进 Git。

## 前端 `src/`

| 目录 | 管什么 |
| --- | --- |
| `main.tsx`、`styles/` | 入口。`?mock` 装假后端；`?window=picker` 是 Word 插入引文的搜索窗。样式先引 `vendor/pith/pith.css` 再把 shadcn 变量指过去 |
| `app/` | 外框：顶栏、侧栏、对话历史（含项目的小浮层）、⌘K、`nav.tsx`（哪一屏、设置的页）、`flush.ts`（退出前要存的登记处） |
| `chat/` | 对话：输入框（`/` `@`）、回答、状态行、ASK 卡、改库卡、页边注 |
| `aside/` | 导图 AI 小窗和阅读器 AI 侧栏共用的零件 |
| `mai/` | 脉页和对话页右栏的局部脉（Canvas 2D） |
| `tmap/` | 思维导图页：编辑器包一层 simple-mind-map（库在 `vendor/simple-mind-map/`）、格式栏、挂原文、AI 小窗、XMind 转换、存盘和冲突稿 |
| `source/`、`library/` | 原文面板（`nav.openSource` 打开）；文献库和入库的行 |
| `reader/` | PDF 阅读器（单独打包，第一次阅读才加载） |
| `concept/` | 读书的页和解析成文本的弹窗 |
| `settings/` | 设置各页 |
| `cite/`、`picker/` | 引文排版（citeproc-js，CSL 来源见 `cite/SOURCES.md`）；Word 插入引文的搜索窗 |
| `import/`、`metadata/` | 导入；联网补全的界面 |
| `shared/` | `ipc.ts`（唯一的 invoke 入口）、`controls.tsx`（下拉、弹层定位）、`marks.tsx`（图形）、`theme.ts` |
| `vendor/` | `pith/` 视觉方案已发版本，不手改；`engine-pdf-web/` 阅读器套件，Pith 自己存的一份；`simple-mind-map/` 导图库，当自己的代码改，改了什么在它的 `PITH.md` |
| `dev/` | `?mock` 的假后端，打包时剔除 |

## 后端 `src-tauri/src/`

| 模块 | 管什么 |
| --- | --- |
| `lib.rs`、`paths.rs`、`db.rs`、`common.rs` | `AppState` 和启动顺序、命令注册、数据目录、`Tx`、ULID。`AppHandle`、`App`、`WebviewWindow` 用 `crate::` 的别名（正式是 Wry，测试是模拟运行时） |
| `studio.rs`、`originals.rs`、`sources.rs` | Studio 的位置和骨架；文献原件（`Library/`）；网页和本机文件的原件（`Sources/`） |
| `notes/`、`studio_watch.rs`、`studio_index.rs` | Studio 写入（笔记、对话摘要、技能、导图都走它）、日志和撤回；文件监听；Studio 索引 |
| `graph.rs`、`activate.rs` | 脉；激活 |
| `maps/` | 思维导图：存取、`.xmind`、挂原文、AI 小窗、给 Agent 读改 |
| `aside.rs` | 导图小窗和阅读器侧栏共用的内存房间 |
| `gateway/` | 模型网关：四种线协议、预设、价格、密钥、记账、`mock` |
| `harness/` | Agent 循环、固定工具、权限、ASK 卡、计算、子代理、对峙 Hook、`brain`（模拟模型） |
| `chat/` | 对话：存、一回回答、实时状态、证据账、引用编号、压缩、写工具怎么做怎么撤、写成 Markdown |
| `kb/`、`local/` | 原文层；本机服务（向量、重排） |
| `web/`、`net.rs` | 联网：搜索、取回、找、快照；下载 |
| `pdf/` | 接 engine-pdf 的唯一一处：后台读字、Mathpix、给模型的工具 |
| `project/` | 项目、只读工具、引擎交回的文件写回、快照撤销（项目和 Studio） |
| `engines.rs`、`engine_tools.rs` | 对话接 `engine` 命令；引擎工具的开关与用量 |
| `pith_tools/` | Pith 工具清单与分发，本机和云端 MCP |
| `skills.rs`、`prompts.rs` | Studio 技能；提示词库 |
| `library.rs`、`edit/`、`fields.rs`、`dedup.rs`、`search.rs` | 文献库查询、写操作和 ⌘Z、字段规则、去重、搜索索引 |
| `reader.rs`、`reader/`、`protocol.rs` | 标注和阅读位置、阅读器 AI 侧栏；`rl-file://` 协议 |
| `import/`、`metadata/` | 导入、文献入库队列、盯文件夹、联网补全 |
| `backup.rs`、`transfer/` | 快照备份；整库导出、恢复 |
| `decks/` | 演示文稿的受控层：内置母版、草稿、闸门、读回、交稿、记录和恢复 |
| `concept/`、`reports/`、`word/`、`format/` | 文本层（书）；报告；Word 集成；学校规范排版 |
| `agent/` | 全 App 共用的用量账本、月上限（`usage`）和钥匙串（`secret`） |
| `cli_tools.rs`、`window.rs`、`autostart.rs`、`snapshot.rs` | 命令行工具；窗口、菜单栏和退出；开机自启；换配色的网页截图 |

## 通用规矩

- 命令返回 `Result<T, String>`，错误是给用户看的中文。前端调用都在 `shared/ipc.ts`，Rust 一侧以 `lib.rs` 的 `generate_handler!` 为准，两边一一对应；新命令同步 `src/dev/mockIpc.ts`。
- 数据库命令是 `#[tauri::command(async)]`；改内容的命令提交后更新搜索索引。`Tx` 用保存点，离开作用域时没提交就回滚。
- 数据库打不开 App 照常启动，界面显示原因。退出时 `AppState::close` 把 WAL 并回主库。
- 界面只经 `rl-file://localhost/<附件 id>` 取文件，不暴露路径；只给 PDF 和图（另有 `web-image/`、`kb-image/`、`kb-file/`、`map-image/` 子路径）。`convertFileSrc` 会把斜杠编成 `%2F`，协议里先解码再认。
- 程序自己花钱的（转书的 `concept_text_prepare`）分两段：先算要发什么、多少钱（不联网），确认后再调执行的命令。
- 只影响显示的偏好用 `useStoredState` 存 WebView 的 localStorage，不进库不进导出。
- 弹层定位只用 `shared/controls.tsx` 的 `useAnchoredPop`；不用系统 `<select>`、`<datalist>`。藏着东西的外框用 `overflow: clip`，否则焦点落进藏着的面板会把整屏挪走。设置里的长列表放进共用的 `ScrollList`（自己的滚动条，约六行半高）。
- 文本框一律关 macOS 自动更正、大写、拼写、自动填充（`shared/plainInputs.ts`），作者名、DOI 原样存。
- 主窗口关掉 Tauri 的 `dragDropEnabled`（开着时网页里的 HTML5 拖放收不到），拖文件进窗口在网页里接 `drop`。
- 正式版用固定自签名证书签名：系统认成同一个 App，钥匙串里的密钥更新后还能读。
- pdf.js 视图里一律 `content-box`（`reader.css`），否则画布比文字层小一圈、高亮错位；App 的 `.page` 会套到 PDF.js 的 `.page` 上，`reader.css` 里还原。`vite.config.ts` 的 `dedupe` 让 pdfjs-dist 只用 Pith 这一份。
- 阅读器套件改源码后跑 `scripts/engine-web.sh --build` 换掉 `dist/`、重写 `SHA256SUMS`；`dev`、`check`、`app:*` 先核对没被单独改过。
- `VACUUM INTO` 不能在事务里跑：「导入前」备份要在事务外做。
- `ureq` 的连接一律显式指 native-tls（Pith 只编进了它，默认的 rustls 碰到 https 会 panic）。

## 窗口和开机自启

- 无可见窗口时切到 `Accessory`（藏程序坞图标），重新显示时切回 `Regular`；带 `--hidden` 启动保持隐藏。
- 退出存盘（`window.rs`）：主窗口已加载才发 `app:flush`，最多等 2 秒回执。第一次收到失败就留下、唤回窗口；再退出一次有回执或超时都退。窗口不在、未加载就直接退。前端要在退出前存的，经 `app/flush.ts` 的 `onFlush` 登记。
- 开机自启用 LaunchAgent（启动参数 `--hidden`）。正式版写 `~/Library/LaunchAgents/`，其他构建写数据目录里的 `LaunchAgents/`。

## Studio 和原件

- `studio.rs` 统一解析 Studio 位置，启动、恢复和换位置时补骨架、认回项目；启动和换位置时供应和核对内置技能与模板。换位置时供应内置文件在主库锁之外，最后通知监听刷新。
- 文献原件经 `originals` 读写，网页和本机文件的原件走 `sources.rs`。命名、去重与找回规则见[数据决定](decisions/data.md#原件)。
- **Studio 写入一律经 `notes::commit_files`**（笔记、对话摘要、设置与 Agent 的技能、导图、报告章节）：拿写锁（进程内 `notes::WRITING` 加跨进程 `flock`）、拍快照（`require_undo` 的写拍不成就不写）、原地替换用同目录临时文件一次 `rename`（正本没有不在的一刻）、失败换回旧版、记日志、更新索引。写到一半崩溃留下的暂存，一天以后在下次写那个目录和启动时清，认不出原位的不动。日志撤回前查每一级文件夹没换成软链接。
- `studio_watch.rs` 递归监听 Studio 根，Studio 之外的入库文件夹单独监听。`Notes/`、`Chats/`、`Skills/`、`Reports/`、`Maps/`、`Decks/` 交索引（`Decks/` 按稿归并，写索引前先 `decks::recover`），`Library/` 交原件扫描；`Sources/` 先认回挪过、改过名的原件，再只同步动过的路径进原文层；认回失败这批留着重试（指数退避，最长 5 分钟），不往下同步。原文同步完发 `source-layer-synced`。节流、补扫见[文件监听](decisions/data.md#盯-studio-和入库文件夹)。
- `studio_index.rs` 收 `Notes/`、`Chats/` 的 Markdown、`SKILL.md`、`Reports/**/*.md`、`Maps/<名>/content.json`，和 `Decks/<名>/` 的两份 `.md` 加最新一版 .pptx（只记名字和时间，不读内容）。按词找（`pith_search`、⌘K）找笔记、对话、技能、报告、演示，报告和演示归并到点；导图只供脉和激活。向量只给笔记的 `claim`、`answers`，服务没就绪时先建词索引、稍后补向量。只改了大小写的旧拼法当已经不在。
- 外部改动才另记日志：同进程 30 秒内自己的写入、跨进程日志最近 60 秒同路径同内容的去重。`Chats/Pith/` 的导出不计外部改动。

## 脉

- `graph.rs` 每次现算、不存，读 Studio 索引（`studio_files`、`studio_links`）、原文层和 `item_openalex`。回收站里的条目、永久删掉附件留下的材料不上脉。点的 key：笔记、对话是相对 Studio 的路径；报告、导图是 `Reports/<名>`、`Maps/<名>`；顶层单个 JSON 导图的 key 保留文件路径供系统打开，题名和激活读取参数取文件名去掉扩展名；文献库的原文按条目 `item:<uid>`，`Sources/` 的 `source:<材料 uid>`。
- 线：双链认笔记编号、文件名、带路径的写法（文件名重了笔记优先）；`[P]`、`[W]` 编号经段落找到材料再找到点；对话头部 `notes`；论文间引用（两头都在脉上才连，不为库外论文造点）。
- 大小的编辑次数：笔记取头部 `edits`；报告、导图数 `.pith/log.jsonl` 里碰过那个文件夹的记录（导图同一小时算一次）；原文、对话是 1。
- 脉页：力照 d3-force（Barnes–Hut 四叉树、网格碰撞），冷了就停帧；远中近三层的样子照方案 `DESIGN.md`「脉的图」。`graph_get`、`graph_local` 用 react-query 缓存（键 `["graph", …]`），`studio-changed`、`library-changed`、`source-layer-synced`、对话答完时作废。量帧见 `testing.md`「性能探针」。

## 激活

- `activate.rs`：一句话进来，四路候选（笔记向量、Studio 词索引、原文段落向量、原文段落按词）各取至多 12 个，按名次融合（RRF，k = 60）取前 16 个送本机重排（低于 0.05 丢掉），默认交回 8 个点。
- 整次一个绝对截止（`activate::BUDGET`，4 秒）：只探测已开着的本机服务，向量来不及就用按词结果，重排来不及就留融合顺序，被占的库锁到点不等、SQLite 查询到点打断；对话里来不及就放弃并记日志，MCP 报 `locked`。冲突稿不进结果、不当邻居。
- 排序三档：正常、`as_of` 过期（年补到年底、年月补到月底，早于今天往前 12 个月算过期）、被 `supersedes` 的。沿取代关系补齐后继；被推翻的等至少一篇取代者留下才收，互相取代的整圈放得下才一起收。前 3 个点各带最多 2 个邻居（共不超过 5 个）。
- `<脉>` 整块不超过 1500 token（`agent::usage::estimate_tokens`），按完整条目取舍。
- Pith 对话：站主每句发出前激活一次（续写的一回、`/init` 不做），包在 `<脉>…</脉>` 里放在那句前面、写进存下的 `sent`；界面看的 `text`、系统提示不动。重答时字、命令、引用都没变就沿用原来的 `body`。

## 思维导图

- 正本和字段见[数据结构](schema.md#导图正本)，为什么见[导图决定](decisions/map.md)。
- 路径：读写前从 Studio 根逐段查不是软链接，打开时 `O_NOFOLLOW` 再比 dev / ino。名字共用 `unique_name`（撞名加「 2」），只改大小写算改名。
- 存：经 `notes::commit_files`。界面存盘拍不成快照照样存；Agent 写拍不成就报错不写。每次存带上次读到的戳，对不上不写；存前过结构校验。改名、删除先打开日志再动文件。
- 图片：`map_image_put` 收 png、jpg、jpeg、gif、webp，20 MiB 封顶；`map-image/` 的 svg 响应带 `Content-Security-Policy: sandbox`，地址不对、软链接一律 404。
- 导入（`package.rs`）：不收出包路径、隐藏文件、`__MACOSX`、重名、只差大小写、软链接条目；单文件 200 MiB、合计 1 GiB、两万个条目、建树 200 层封顶；在 `Maps/.import-<UID>.pith-map.tmp` 里解包校验，成了一次 `rename` 放进去。复制（冲突稿用）同一套，暂存叫 `.duplicate-*`。没清掉的暂存在下次导入和启动时清。
- 导出：`.xmind` 把文件夹装回去，`manifest.json` 只补多出的图、别的字节不动；`.mm`、OPML、Markdown 只导当前画布。
- Agent 读改（`maps/agent.rs`）：`pith_map_read` 交回 `rev`；按导图名先读文件夹正本，没有时也能读取顶层单个含画布数组的 JSON；写入仍使用文件夹正本。`pith_map_edit` 改已有的图必须带 `rev`，在写锁里核对，对不上交回 `stale`；`pith_map_patch` 的 `rev` 可选。Markdown 合并认主题编号（id 开头 6 位起）：没写编号的行是新主题，没出现的编号连子主题删掉，认不得的字段、样式、位置原样带着；字面转义见 `maps/markdown.rs` 开头。`pith_map_edit` 的 `sources` 只收和界面「挂原文」同一份候选。改动单的值查白名单、整单 500 条 / 1 MiB 封顶，不设画布的布局选项。
- 布局选项在 vendor 的 `layouts/Pith.js` 排，平衡分界和放下避让的几何在 `tmap/layout.ts`；关自动平衡时按屏上左右重排一级分支，存成 `unbalanced` 加 `right-number`，和开关并进同一步撤销。
- 导图页有导图库和编辑器两个视图，共用 `useMapDocument`。回库先提交文字、flush，销毁编辑器、清掉 `pith.map.last`、重新 `maps_list`；进页优先 `pith.map.request`，再读上次打开的记录。
- `maps_list` 交回画布标题列表；手动顺序存设置表的 `maps.order`（图名 JSON 数组），`maps_order_set` 存顺序并滤掉不存在的名字，改名同步更新。新图按改动时间倒序排在手动顺序之前。Agent 的列表接口照旧。
- 前端存盘：停手 3 秒存，换图、回库、离开、失焦、隐藏、关窗口、导出、退出前先提交正在改的字再存；写和查在一把锁里排队；撤销栈 100 步。窗口回前台或收到 `studio-changed` 时查戳，字段小窗开着就推后。
- 冲突：戳不符时本地没改就重读，改了就用复制建「<原名> 冲突稿」（带隐藏标记 `.pith-conflict.json`，不进索引、不进激活、导出不带，改名时去掉；存时从原图补缺的图），再换磁盘版。显式存盘遇到冲突回 `false`，依赖它的切图、导出、删除停下。
- 换图、切画布、离页一开始就作废编辑信号，迟到的回写丢掉；离页先提交文字、定住快照再销毁编辑器。
- **AI 小窗**（`maps/ai.rs`）：每次开窗以随机 `session` 绑定导图和画布（和阅读器侧栏共用 `aside::Rooms`，同时只开一间，关房错误码 `AI_SESSION_CLOSED`）。发话后台跑 `harness::run_main`（用途 `map_ai`，无对峙 Hook），界面轮询。清对话先叫停、等已在写的落盘再清。工具箱 `Toolbox::for_map` 只给 Pith 这一家开着的导图四件、读原文、联网（`pith_web_search`、`pith_web_fetch`、`pith_web_find` 常驻，`ASIDE_WEB_TOOLS` 四件经 `load_tools` 按需）、笔记只读、读技能和 `calculate`，写工具只给 Auto；两件写工具带本回读出的 `rev` 进写锁复核，写图前去掉画布上本来没有的 `W..` 编号。联网都不存快照、不编 `[W..]`（`Web::in_memory`：取读的正文只留在房间里，一份最多 12000 字、不续读；能取的网址看这一间里出现过的，`aside::seen_texts`），过门槛交回工具错误、状态行「要确认 · 到首页」。
- AI 改图算撤销栈里的一步：后端在写锁内登记写成功的正本戳，前端按戳归进这一回，命中的版本走 `MapEditor.adopt`；本地也改过时先另存冲突稿。「看全」和 `reveal` 让开格式栏和 AI 小窗。

## Pith 工具与 MCP

- 两个 MCP 口共用 `pith_tools::mcp::request`。清单正本是 `pith_tools/specs/`（按 agent-engine 的 `ToolSpec` 校验参数、补默认值），现在 44 件；Pith 工具自身不调语言模型。对话直接调 Rust，和 MCP 共用清单与实现。
- 默认开关（`access.rs`）：Pith 自己那一列都开（写工具另按权限档），默认 38 件，`pith_save_chat` 关；外部各家免费的开，六件计费联网工具和 `OPT_IN` 七件（`pith_map_patch`、六件改文献库）关，默认 26 件。设置页按 `GROUPS` 六类分组。
- `pith_search`、`pith_activate` 不含 `Projects/`。`pith_read` 超过 8 MB 的退回、让用 `txt_read` 分段读。`pith_read_source` 按物理页码或段落位置，限长时交回 `next_passage` 接着读。
- 本机 MCP：同一个可执行文件加 `--mcp`，标准输入输出逐行 JSON-RPC。GUI 启动、换 Studio 时写 `Studio/CLI/bin/pith-mcp` 启动脚本（带非空的 `PITH_DATA_DIR`）。工具进程只打开现有库，缺库或待升级时请先开 App；不升级数据库。每 5 秒看工具列表变了就发 `notifications/tools/list_changed`。
- 引擎工具另由 `pith_tools/engine.rs` 调 `engine`，按家缓存清单，`callers.json` 或 `engine` 二进制变了就清缓存。外部 MCP 保持全量清单、Pith 自有工具照旧长版，引擎工具 `inputSchema` 过 `slim_params`，共用路径与另存说明写在 MCP `initialize` 的 `instructions` 里。调用与路径规则见[引擎工具转出](decisions/agent.md#引擎工具的开关和转出)。

### 云端 MCP

- `http.rs` 用 `tiny_http` 只听回环地址，正式版端口 8775，开发版和另指数据目录的包用 8776。校验 `Host`、`Origin`；`/mcp` 验 Bearer 令牌，最多同时 8 个请求，不发工具列表变更通知。
- `oauth.rs`：动态登记、PKCE S256、刷新。点「连接」后 120 秒内最多 3 次登记和一次授权（界面的倒计时取后端交回的 `Pair.seconds`，不另写）；限流两只桶（登记和授权共每分钟 30 次，换令牌和刷新另 30 次）。配对码等 5 分钟，授权码 5 分钟，访问令牌 1 小时，刷新令牌用一次换一次（重用上一枚作废授权），授权 30 天未用或满 90 天到期。授权存 `mcp.remote.auth`。
- `remote/mod.rs` 随 App 起停 HTTP；正式版用 `cloudflared` 命名隧道 `pith`（域名 `mcp-pith.elenskye.com`），DNS 冲突不覆盖，断开按 5–300 秒退避重试。独立入口测法见[测试](testing.md#mcp-和-studio)。

## 引擎

- 程序自己调用的引擎编译进 App（包与 feature 见 [THIRD_PARTY.md](../THIRD_PARTY.md#引擎agent-engine)）。`src-tauri`、`crates/concept-engine`、`crates/pith-word` 钉同一个 agent-engine tag；开发中改引擎时在根 `Cargo.toml` 加 `[patch]` 指本机（`CLAUDE.md` 规则 10）。
- 模型用的工具走 `engines.rs` 的 `engine` 子进程（最低 1.6.0，低于它不用，报「太旧」），`engine call … --context -` 交 App、调用方、允许读的文件、密钥、账本底和覆盖项。对话的 `PDF-12`、`FILE-3` 和项目路径经 `engines::resolve` 换成真实路径；临时附件的路径在交回模型前换成编号；只出页图的工具只给能看图的模型。导出给模型时过 `overrides::slim_params`，文件编号与写回规矩改在 `harness/prompt.rs` 写一次。
- 出新文件的工具只给项目主对话。对话和 MCP 的 Pith 家不给引擎的 `web_search`、`web_papers`、`web_fetch`、`web_find`、`web_paper`、`web_citations`、`web_paper_pdf`、`web_crawl`、`web_map`（由 `pith_web_*` 代替，`engines::PITH_OWNED`）。付费放行见[引擎决定](decisions/engine.md)。
- `engine_tools.rs` 经 `engine callers` 读写开关、经 `engine usage` 读次数和花费，改开关后清对话的清单缓存。整组开关一格一格改，中途 `engine` 报错就把这一轮改过的倒序改回去、交回原来那条错（`switch_all`）。
- 真调走共用引擎账本，Pith 在月上限里汇入自己的账；模拟时账本底设为数据目录。

## 模型网关

- 九家接口（`gateway::Provider`），四种线协议：Anthropic Messages、OpenAI Responses（OpenAI、Meta）、Chat Completions（DeepSeek、阿里云、阶跃、Kimi、OpenRouter）、Gemini。
- Agent 循环经 `gateway::meter::send` 按最坏情况查月上限，再调 `Model::send`。用量按 `gateway::catalog` 的价目记账，OpenRouter 回报实际费用时用回报值；人民币计价的按 `model.cny_per_usd` 折美元。
- 月上限只有 `agent::usage::fits` 一处查：对话（含子代理）、导图小窗、阅读器侧栏、联网、入库的付费搜索和模型、引擎按次计费的工具、估价都调它，到了就不发（花钱卡也不放行）。账本是 `agent/usage.jsonl` 加引擎共用账本里 Pith 自己的 Mathpix 行（联网已在 Pith 账中记过）。
- 占额（`Ledger::reserve_as`）：正在路上的占额记在 `agent/usage-held.jsonl`，读写都在 `agent/usage.lock` 的排他文件锁里，App 和本机 MCP 合起来算；等确认、联网都在锁外。`Hold` 结束、出错、取消时放掉；收回已退出进程和占了 6 小时以上的；拿不到锁（5 秒）、读写不了或文件损坏时付费调用先停。联网花钱卡同意后在锁里复核占额，过期了按当下重新占。
- 账本写不进：这一笔留在进程里（回答底部标「$x 没记上账」），同一本账之后的付费调用先停，能写了先补记再放行。
- 预设 = 模型 + 思考档 + 说明。「用在哪」（`model.slots`）给对话、导入文献库、子代理三档、导图、阅读各选一个；「导图」「阅读」空着或没密钥时退回「对话」。删掉正在用的预设不拦，格子清空照没设时退回。`presets::choose` 依次取这段对话换过的、「对话」格、「日常」、清单第一份。
- 私有数据（思考签名、密文）只回放给同一来源；Anthropic 只看是不是同一家。**思考块绑着前文**：Claude 5 系的签名记着前面全部内容，任何改发出去前文的地方（`clear`、`images::cap`）都走 `harness/bind.rs`，从第一处不同起拿掉后面 Anthropic 的思考块。
- 开发版、测试、`?mock` 用模拟模型（不联网、账本记「模拟」）；正式版或 `PITH_REAL_MODEL=1` 用真接口。密钥只经 `gateway::keys` 取，正式版在钥匙串；服务回的报错先遮密钥再截短。

## Agent 循环和对话

- 一回回答在后台线程跑（`chat::run`），界面轮询 `chat_live`，`chat_stop` 停。同一段对话同时只答一句（`Runs::claim` 先占位再存站主那句）。工具接口是 `harness::tools::Env`：App 里是 `chat::env::ChatEnv`（不碰 Tauri，真实验收也用它）。
- 对话自留十四件：`load_tools`、`ask_user`、`update_plan`、`calculate`、`conversation_read`、`chat_preset`、`project_init`、`delegate`，项目里加 `list_directory`、`read_file`、`find_files`、`search_text`、`read_notebook`、`undo_round`（项目对话省去 `project_init`；普通对话里这条回答有能撤的 Studio 改动时，`chat::run::preload_undo` 预带 `undo_round`，走 `project::act::undo_round`）。首页对话与子代理采用核心常驻（固定工具 + 11 件 Pith 短版 + 4 件引擎读工具）+ `load_tools` 按需加载（加载状态进 `Toolbox`，每轮重建清单并在加载前核对上下文预算，跨回从窗口内 `transcript` 恢复）。
- 发给模型的对话只往后追加（`sent` + `transcript`，不给前端）。同一批工具照请求发出时的工具箱判断：只读的并行，会改东西的照模型写的顺序，ASK 卡最后过闸门；批结束后按模型顺序追加加载项。
- **一支对话**：消息有 `parent_id`，`conversations.leaf_id` 是看着的那一支的末尾。重答在站主那句下加一版；那一回改了文件且能撤的，先自动撤。
- **引用编号整段对话连着编**（`chat::numbers`）：模型写 `[P123]`、`[W12]`、`[C1]`，存的时候照这一支的表换成 `[n]` 写死；方括号里逗号、顿号、分号、斜线都认作分隔（`kb::cite::SEPS`）。模型自己写的光秃秃的 `[2]` 存成 `\[2]`（`cite::escape_bare`）。
- **证据账**（`chat::evidence`）：存回答时扫 `transcript`，只有工具真交回那一段原文才算；auditor 反方意见里引的也算。右栏、`@` 旧对话只认看着的这一支。
- **压缩**（`chat::compact`）：到上下文 80% 先压，留最后两回；摘要存进 `chat_summaries` 后不再变。**一回之内**（`harness/clear.rs`）只收起较早的工具结果，单份超过价格台阶 1/4 的截到该长度并标「截了」。
- **ASK 卡**（`harness/ask.rs`）：先存这一回再等站主；卡有随机号，对不上回 `CARD_GONE`。回答线程收尾靠 drop guard。
- **状态行**（`src/chat/Status.tsx`）：首页、导图小窗、阅读器侧栏共用；连着同名的几格并成一格标次数。

**子代理**（`harness/delegate.rs`）：按角色选预设，缺预设或密钥退回当前对话的。还没有任何工具结果时报 `Auth` / `Busy` / `BadRequest` 或模型建不起来，换当前对话的模型重试一次；月上限、断网不重试。子代理继承核心常驻工具并自带按权限过滤后的 `load_tools`，`delegate` 可经 `tools` 预带允许范围内的按需工具（换模型重试时重算，不在允许范围内的忽略并注明），系统提示一并带入文件编号与项目写回规矩。同批最多四个并行，主工具的写入按原顺序单独执行。子代理用同一个 `harness::run_into`（不带对峙 Hook），交回摘要、产出、读到的原文编号和用量。

**阅读器 AI 侧栏**（`reader/ai.rs`）：和导图小窗共用房间。每句后附 `<reading>` JSON 块（选中的字、书从可见首段到章末或 PDF 当前物理页，各有字数上限）。`ReaderEnv` 包一层 `ChatEnv`，笔记只读，`pith_read_source` 不限哪份原文；工具箱 `Toolbox::for_reader` 不给写工具。用途 `reader_ai`；联网和导图小窗同一套（常驻三件、按需四件，都只在房间的内存里）。

**对话附件**（`chat/attach.rs`）：消息 `refs` 里 `kind: "file"` 的一种，记路径、名字、编号 `ATT-n`；`Fence`（`project::fence`）按真路径判能不能附，`engines::resolve` 每次读都重判，确认卡回来以后再判一次。图片发送时读一次、缩好存 `chat-images`（`gateway/images.rs`，按 SHA-256 存，读时拒链接）。`ATT-n` 只读（`chat::env::attachment_kept`）。规矩见[对话附件](decisions/kb-chat.md#对话附件)。

**对峙 Hook**（`harness/confront.rs`）：只在首页对话的主循环，开关是设置键 `agent.confront`（没写算开）。
- 开着时系统提示多一条：回复是结论时第一行只写 `[结论]`（全角也认），写结论前先派 auditor。记号由流式输出、`answer_text`、导出去掉（开关关着也去），`transcript` 留原样。
- 退回：一轮没有工具调用、标了结论、有 `delegate`、这一回还没有成功交回的 auditor，就往对话追加 `confront::NUDGE` 接着循环；一回最多退回两次。注定白退的直接放行（最后一轮、auditor 没跑成），记进 `unconfronted`。auditor 一回最多成功两次，再派直接回「已经对峙两轮了」。
- 反方意见收进回答 body 的 `rebuttals`，实时那份经 `Event::Rebuttal` 发；接着开的一回照存下的对话重算（`confront::rebuttals_in`、`tally`）。导出写在那条回答后面。

## 工具权限

- 设置 › 工具 › Pith 工具的第一列是 Pith：只读项用开关；写工具取 Never、Ask、Auto（`harness/perms.rs`）。外部各列用开关，存 `tool_access`。
- 对话权限存于 `agent.permissions`：Never 从工具箱移除；能撤的默认 Auto（含 `pith_report_typeset`），不能撤的默认 Ask。旧工具名读成新名，保存时清掉退役键。卡出来以后站主把工具改成 Never 或关掉，再点同意也不执行（`perms::settle`，确认时现读权限）。文献库 ⌘Z 撤掉的改库行在对话里自己显示为已撤。
- 子代理、导图小窗的写工具筛到 Auto；要站主确认的交回主模型（小窗、侧栏请站主到首页对话做）。
- 花钱的确认由 `perms::Spend` 判定：一次超过 $3、算不出、同类 24 小时累计（连在途的）超过 $20 先问。月上限不问、直接不调。MCP 代调另走[引擎的报价和放行规则](decisions/engine.md)。

## 技能

- 唯一名录是 `Studio/Skills/<名字>/SKILL.md`。关掉「自己用」后仍可用 `/技能名` 点名。重答旧对话里已经没有的 `/名字` 时给模型一句这个命令没了（排版的指去 `/pith-format`），不静默丢掉（`chat::body` 的 `gone_command`）。
- 自带技能两种：`pith-thesis`、`pith-survey` 带三套原生报告模板（毕业论文、事实调研、英文报告），由 `reports/templates.rs` 核对、恢复成内置的、只读（0444）；其余（`pith-curate`、`pith-scripts`、`pith-format`、`pith-maps`、`pith-review`、`pith-ppt`）由 `chat::handbook::seed_skills` 每个 Studio 种一次（内容哈希记在 `skills_seeded`），站主没改过的启动和换 Studio 时跟着内置换新版，改过、删掉的不动。`pith-ppt` 的偏好文件种一次，内置母版每次核对恢复为只读。种入和原生恢复是内置资源的供应和维护，受 Studio 写锁保护，不作为站主或 Agent 的技能改动记入撤回日志：原生模板必须与程序内置版本一致，种入状态由 `skills_seeded` 管理。

- 站主新建、改正文、换图标、删除和 Agent 保存技能在 `chat::handbook` 经同一入口调用 `notes::commit_files`，须拍成快照才写；同一次改动记一条 `kind: skill` 的 Studio 日志。删除技能时附属文件同回拍快照，拍不成则保留整份技能；排版规范和演示稿偏好等专用目录里的材料保留。设置技能墙的「撤销」从日志取最近未撤回且有快照的 `SKILL.md` 改动记录，经 `notes_log_undo` 撤回；数据撤回也经此命令，后来又改过的交回原因，不强制覆盖。

## 项目和快照

- **路径一律先规范化**（`project/roots.rs`）：禁区名单只有 `roots::off_limits` 一份（文献入库也从它取），解软链接只用 `roots::real`；软链接指到项目外的不读。
- 项目模板是文件（`defaults/init/<类型>/`，`build.rs` 编进 App）；`init::create` 只往空文件夹或新文件夹写骨架。项目的改名、换主文件夹、挂文件夹在前端 `app/ProjectPop.tsx`。
- 项目文件工具只在项目主对话给，读都先 `canonicalize`、必须在项目里。改文件只有引擎工具交回新文件这一条路（`project/write.rs`）：一批全写或全不写，新建目标以不覆盖的硬链接提交（盘不支持硬链接时退回独占新建）；同一项目同一时刻只一段对话能改（`project/workers.rs` 的「笔」）。
- Office 文件是否开着由 `chat::opened::open_in_office` 统一判断：原文件名和同目录 `~$` 锁文件名先归一成 NFC，再比结尾和字数（最多少前两个字），避免文件系统用分解形式存重音、假名和韩文时漏认。
- **快照和撤销**（`project/undo.rs`）：每个能改的文件夹一个 bare 影子仓库在 `数据目录/snapshots/`，Studio 的在 `snapshots/studio/`；什么不拍只有 `undo::ignored` 一处；撤销不删新建的文件，只挪进 `trash/`；超过 30 天由 `sweep.rs` 清。

## 命令行工具

- `cli_tools.rs` 管 `Studio/CLI/`：`codex/`（`npm install --prefix`）、`bin/` 里指向它的相对软链接（Studio 整个挪走照样指得对）。版本、登录状态只看文件，不运行工具、不读凭据内容。
- 安装、更新在后台线程里做，进度经 `cli-changed` 事件给界面；先装进临时文件夹，成了再换进去，失败不留半截。执行器（`Runner`）可替换，测试里是假的。

## 原文、PDF、联网

- 原文层只有一层（`kb::layer::home`），全自动进来：文献库 PDF 入库时建材料，后台读完字再切块；解析好的书是 `full` 材料；`Sources/` 下能读的文件和存下的网页由 `kb::layer::sync`（启动和换 Studio 时全量）和 `sync_paths`（监听到的路径）同步，跳过隐藏文件、`.assets/`、软链接。
- 本机文件原地读，不复制。修改时间只存到秒：监听到的修改都重读，启动补扫按大小和秒级修改时间跳过没变的。文件没了标 `missing_at`，材料和编号留着。
- 认回（`sources::relocate`）：名字每一层和磁盘目录项一字不差、大小对才算在原位，修改时间变了还要内容哈希对上；一批在一个 `Tx` 里更新，每次更新必须命中一行，否则整批回滚、交监听器重扫。
- 抽出的图只写在 `Sources/**/<名>.assets/` 里，每一层查不是软链接；换图先写新图，提交后只清没人引用的旧图（`kb::images::Swap`）。
- 检索：`kb::retrieve` 向量 16 块 + 按词 12 块轮流进候选池，一批 25 块送本机重排；译本映射回原著。向量和重排只决定给谁看哪些段落，引用照旧确定性核对；本机服务不可用时退回按词并告诉模型。向量按「模型键/维数」存 `search.db`，后台补（`kb::index::start`）。
- 同一来源 `(source_kind, source_ref)` 只有一份；重读按编号（`anchor`）对回，没改的块 id 不变。
- 本机 PDF 用 `FILE-n`，文献库 PDF 用 `PDF-n`（附件号）。块不跨页，页码一律物理页码（从 1 起），页标签另给。
- 阅读器打开文献库附件走 `reader_get`（附件号），打开本机 PDF 走 `kb_file_reader`（`kb_files.id`），都交回上次阅读状态。界面共用滚动、缩放的延时保存和关闭时保存；本机 PDF 存时带打开时的内容 SHA-256，Rust 共用状态校验并清理旧记录。
- PDF 后台读字（`pdf::index`）逐页存、可续，扫描页本机识别。同一路径换了内容：读前、读后各核一次 SHA-256，对不上记「暂缺」、不切块；旧段落切自哪份内容记在 `kb_files.meta.cut`，对不上不开文件。暂缺的一小时后再排，`Sources/` 里的文件回来马上再排。
- 页图给能看图的模型（`gateway::images`）：存成文件，对话只记 SHA-256；一次请求最多带最近 16 张。
- 联网只在 Rust 里，做法以 `web/mod.rs` 开头为准。`pith_web_search` 调 engine-web 的 `web_search`（中文 DeepSeek、后备千帆，别的 Parallel）和 `web_papers`（OpenAlex），首页和 MCP 的结果存快照进 `Sources/Web/search/`、进原文层、每条一个 `[W..]`；网址记入 `SeenUrls` 供 `pith_web_fetch` 取（只取这一支出现过的，守 robots.txt，不取本机和内网；真接口用 `via: "auto"`，本机取不到时换付费后备）。Pith 调 `web_search` 一律 `depth: fast`；论文的时限按出版年份。三件 OpenAlex 工具取题录、引用关系和缓存 PDF，条目沿用搜索快照，PDF 原件按页切块；Tavily 只用于爬站及列网址，爬站存引擎返回的 Markdown 快照（可能截短），列网址只登记 SeenUrls。按次付费的过月上限和 `perms::Spend`，记入 Pith 用量账（`chat_web`）并同步写引擎账本，钱进这一回的 `Outcome.cost_usd`。
- 联网补全：只发标识和题名；没打开时 Rust 拒绝联网；读库、联网、写库分开拿锁。填了 OpenAlex 密钥时有 DOI 的条目另经 engine-web 免费取单篇，存 `item_openalex`；启动、填密钥、打开补全时后台把缺记录的排进队列补旧，不在后台花钱。

## 本机服务

- `local/`：向量（`127.0.0.1:8081`，`/v1/embeddings`）和重排（`127.0.0.1:8082`，`/v1/rerank`），端口是 `llmctl.sh` 定的。位置 `<Studio>/LLM`（`PITH_LLM_DIR` 覆盖），只读清单 `config/models.json` 第 3 版。
- 启动后在后台起（不挡启动）：先看 `/health`，再用 `/v1/models` 认端口上跑的是清单里哪一项；没人起时 `llmctl.sh start <第一项> --by pith`，最多等 45 秒。退出、闲置都不停。换 Studio 时先经 `llmctl.sh stop <类名>` 关停这一份 Pith 启动的旧服务，已被别的 App 起好的照常共用；按新位置重新探测并在后台起服务。调用者共用当前的模型句柄，旧句柄停止启动和发请求。显式指定的 `PITH_LLM_DIR` 仍优先。
- 三种模式：`Real`、`Mock`（测试和 `PITH_LOCAL_MODELS=mock`）、`Off`（找不到文件夹、清单不对或 `PITH_LOCAL_MODELS=off`）。开发版的 Studio 里 `LLM/` 是空的，所以默认关。

## 文献库、入库、备份

- 文献库 ⌘Z（`edit/undo.rs`）：改数据的命令在 `BEGIN IMMEDIATE` 写事务和 SQLite session 里跑，changeset 压进 `AppState.history`（最多 100 步，只在本次打开期间）。本机 MCP 改库时在同一个写事务里记进 `library_steps`；App 压步、撤销、重做都先在同一个写事务里按 `id` 收进内存栈。冲突只丢冲突的这一步（这一步改过的列和记下的对不上才算；只有 `updated_at` 对不上照放，放完把这几行的修改时间记成现在）；放完查外键；读写失败整笔回滚。不记 `settings`、`field_sources`、`reader_states`、`library_steps` 等；永久删除、导入、整库恢复不可撤。
- 字段来源高低：站主 > 查到的 = 导入的 > 模型 > PDF 属性；站主改过或清空过的谁都不换（`field_sources`、`edit::By`）。
- 文献入库（`import/intake/`，细节在 `mod.rs` 开头）：后台队列，每步写回状态、重开可续，联网和调模型在库锁外，一次打开首次写库前备 `before-intake`。六步：recognize → dedup → lookup（免费）→ search（还缺才做：OpenAlex 按题名，再付费联网搜、只给 PDF）→ model（还缺才调，查到的编号和来源的值不让改）→ write。付费的两步调前在月上限里占额，过门槛这一行停在「要你看」；后台只读内存里已有的密钥，钥匙串没读完时这一行先等。
- 不收的地方（`intake::forbidden`）：`roots::off_limits`、当前数据目录、Studio 的 `SEALED`。
- 导入：先预览不写库；导入时先 `before-import` 备份，一个事务写入并核对，失败回滚并撤掉这次放进 `Library/` 的文件。
- 恢复：来源在锁外先升到最新并核对；锁里停联网补全、清撤销记录和入库状态、做「恢复前」备份、整库复制、重建索引，导出里的原件放回 Studio（不覆盖不同的）。保留项见[整库导出和恢复](decisions/data.md#整库导出和恢复)。

## 报告

- `reports/mod.rs` 的 `typeset`：读大纲，各章过检查（`layout.rs`），有问题整个退回；照模板交 engine-word 生成正文（`PithLang=en` 用英文目录、参考文献和生成提示），毕业论文的封面和声明由 `pith_word::report::front` 拼在前面，页眉页脚的域先算好（`fields`）；格式备注（`style_notes.rs`）套进模板副本或排完改那一段，再用引擎核对保真。
- 版号、留底、指纹、读回、撤销排版的规矩见[报告决定](decisions/report.md)；记录文件的字段见[数据结构](schema.md#报告的文件)。排版、读回在 `.pith/reports.lock` 上排队；撤销排版用不等待的 `try_take` 拿报告锁，避免与写章互锁。

## 演示文稿

- 对话里的 `ppt_*` 经 `engines::resolve` 认 `Decks/` 的引用；写工具解析出的真身在 `Decks/` 里，或 `ppt_create` 带 `deck`，就进 `decks::draft::write`：拿稿锁、过闸门、备好输入、调引擎、落修订、记日志都在里面。入口不认识对话（`ChatEnv`），别的调用方只要给一个「怎么调引擎」的闭包：对话从 `chat/env.rs` 进，本机和云端 MCP 从 `pith_tools/engine.rs` 进，交回的文字里私有路径换回引用，`.pith/` 一律不让读。
- 普通对话给的写工具是 `decks::WRITES` 四件，没有 `save_as`；读回要单独调的判断两边共用 `decks::after_readback`。
- `DeckState`（`decks/mod.rs`）握着稿锁和稿目录的 fd，落盘前核对目录身份和盘上的 `record.json`；改名后的旧引用由 `record::check_draft_name` 先退回一次。读日志时 `decks::follow_renames` 把改名前的条目换算到新名。
- `gate.rs` 是唯一的判断，`record.rs` 管记录、`pending` 的提交和恢复，`publish.rs` 交稿和撤稿，`readback.rs` 在进程里调引擎的读回。规矩见[演示文稿的决定](decisions/deck.md)，文件见[数据结构](schema.md#演示文稿的文件)。
- 锁序：稿锁 → Studio 写锁。`log_undo` 先拿稿锁（等一秒）再拿写锁；盯盘先 `recover`（拿不到稿锁就留给正在写的那个）再拿写锁更新索引；提交以后的索引在稿锁里补一次写锁。
- `search.db` 的 Studio 内容版本旧了，App 由盯盘扫一遍，本机 MCP 进程没有盯盘线程，打开时自己扫。`record::load` 真的补完了交稿或改名，就当场同步索引，不等盯盘；索引没写成只记一行，不挡着稿子。

## Word

- **Word 引文**：Word 里的宏（`src-tauri/word/`）→ AppleScript → `pith-bridge.sh`（读 `service.json`，Pith 没开就启动）→ 本机服务 `127.0.0.1:<随机端口>` + 令牌（`word/service.rs`）→ `word::bridge` 刷新计划 → 前端 citeproc-js 排版 → 回到宏。Word 外直接改 .docx 副本，写完用独立解析器核对。文档里的数据：引文控件 `pith:cite:<ID>`、书目控件 `pith:bibliography`、数据部件 `urn:pith:citations:v1`。
- **学校规范排版**在 `format/`：对话和 MCP 都调 `pith_format_spec`、`pith_format_plan`、`pith_format_apply`；排版、统计由程序完成，校验器用另一套解析器，模型交的参数逐项核对后再用。

## 文本层（书）

- 文本（EPUB 或 PDF）解析 → 译本按章对齐 → 存进 `concept_*` 表；PDF 走 Mathpix（先算页数和费用，确认后再转）或本机取字。重新解析就地换文本、不存第二份，先做「导入前」备份、一个事务内重对锚点。
- 书在原文层是 `concept_text` 材料，段落和文本表共用 `seq`。`kb_passage_where` 给材料和原文块号，书另带文本 uid、章下标和段序号；译本带第一段对齐的原著位置。原文面板「读书」、导图小方块都经这条路径；阅读器每次跳转都在章加载后居中落段。删书后已存的原文块继续由原文面板提供。

## 资源

- M3 Pro / 18 GB：菜单栏常驻时不开本机语言模型、不起别的重型服务（`CLAUDE.md` 规则 4）；PDF 文本提取按需、可取消。
