# 架构

> 代码怎么分、工程上的细节、各模块的流程。产品架构（四个入口、知识库、对话 Agent）在 `decisions/0030`，界面和存储 `0031`，控件和文献库 `0032`；总的工程约定在 `CLAUDE.md` 规则 5，表在 `docs/schema.md`，测试在 `docs/testing.md`。

## 目录

```
pith/
├── src/                 前端（React 19 + TypeScript + Tailwind v4），见下表
├── src-tauri/           Rust 后端：src/（见下表）、migrations/（顺序编号，用过永不改）、
│                        defaults/（编进 App 的：项目模板 init/、交接单模板和八条规矩 handoff/、十个自带插件 plugins/、`pith` 的用法 skills/pith/）、
│                        word/（Word 一侧的源文件：宏、选项卡、图标、AppleScript、桥接脚本）、
│                        fixtures/（冻结的样本库 library-vN.json，升级测试用，`decisions/0013`；排版的合成夹具；`web/` 合成的网页和录制的接口回复）
├── crates/              zotero-import（Zotero 只读读取、审计、合成夹具）、docx-engine（Word 文档：排版器、独立校验器、引文、VBA 工程和模板）、
│                        research-engine（研究用的纯逻辑：模型 / 搜索 / 下载的接口、认数、文字折叠、十进制、可信度名单、与格式无关的文档 `Doc`、合成夹具）、concept-engine（概念研究的纯逻辑）；都不碰数据库和网络，模块表在各自的 README
├── skills/              概念研究的内置技能（七个 SKILL.md，编进 App）
├── poc/word-addin/      早期的引文验证（独立 pnpm 包，保留）
├── scripts/             见下
├── local/、gcloud/      本机私有（真实论文、样例、证书；Vertex 用的 Google Cloud SDK），不进 Git
└── docs/
```

根目录是 Cargo 工作区（`src-tauri` 和 `crates/` 下四个），编译输出在根 `target/`。

| `src/` | 放什么 |
| --- | --- |
| `main.tsx`、`index.css`、`fonts.css`、`styles/` | 入口（`?mock` 装上假后端；`?window=picker`、`?window=preview` 是另两个窗口）；样式先引 `vendor/pith/pith.css`，再把 shadcn 命名的变量指到 pith 的 `--color-*`（对照在 `vendor/pith/DESIGN.md` 第 9 节）；随 App 打包的 Lato、Newsreader；外框和几屏的版面 |
| `app/` | 外框：顶栏加一屏、对话历史（按项目分组）、⌘K、几屏之间跳（`nav`）、换配色的水面（`water`，`0033`） |
| `chat/` | 对话：首页、输入框（`/` `@` `#`）、一段对话、回答（状态行、编号和页边注、交付卡、任务板、撤销、重答和 ‹ 2 / 3 ›、压缩线）、ASK 卡（`AskPanel`）、后台命令（`Background`）、换预设（`PresetPicker`）、用量和上下文小环（`Usage`）、系统通知（`notify`） |
| `kb/`、`library/` | 知识库（两栏、卡片墙、右边的面板、「种进来」）；文献库（范围和集合、标签树、表格（`window.ts` 只画看得见的行）、详情、入库的行） |
| `reader/`、`preview/` | 阅读器（单独打包，第一次阅读时加载）；预览窗的页面 |
| `settings/` | 设置十三页：枝桠加各页（`Handbook` Agent 说明书、`Plugins` 插件（`PluginFlow` + `flowLayout.ts` 流程图，`pluginTarget.ts` 从别处跳进来打开某一张）、`ApiSettings` API 接口、`PresetSettings` 和 `SlotLine` 模型预设、`UsageSettings` 用量与费用、`ProjectSettings`……） |
| `report/` | 深度调研的报告页（`ReportPage`）、图（`chart.ts`，报告页和 HTML 导出共用）、HTML 导出 |
| `concept/`、`format/` | 两个旧流程放在对话里的那一页 |
| `cite/`、`picker/` | 引文排版（citeproc-js；官方 CSL 文件的来源见 `cite/SOURCES.md`）；Word 插入引文时的置顶搜索窗 |
| `import/`、`metadata/` | 导入的四步；联网补全的界面 |
| `shared/` | `ipc.ts`（唯一的 invoke 入口）、`ui.tsx`、`controls.tsx`（下拉框、弹出列表、弹出层的定位；不用系统的 `<select>`）、`marks.tsx`（内联同步来的图形）、`masonry.ts`、`theme.ts`、`plainInputs.ts` |
| `vendor/` | `pith/`：视觉方案的已发版本（不手改，`CLAUDE.md` 规则 9）；`engine-pdf-web/`：阅读器套件（见「规则」） |
| `dev/` | `?mock` 的假后端，打包时剔除：`mockIpc`、`mockChat`、`mockModel`、`mockReport`（报告页）、两个旧流程的 mock（数据由各自的引擎生成）、`perfProbe` |

| `src-tauri/src/` | 管什么 |
| --- | --- |
| `lib.rs`、`paths.rs`、`db.rs`、`common.rs` | `AppState`（启动：建目录 → 打开 → 升级 → 当天自动备份 → 清没人用的附件文件）、`run()` 里注册命令（命令写在各模块的 `commands.rs`）；状态和后台线程在 `manage_backend`（`run()` 和验收驱动共用）；命令里的 `AppHandle`、`App`、`WebviewWindow` 用 `crate::` 的别名（App 里是 Wry，测试里是 Tauri 的模拟运行时，`docs/testing.md`）；数据目录（正式、开发、`PITH_DATA_DIR`）；打开（WAL、外键）、migration、数据库比 App 新就拒绝；`Tx`（SAVEPOINT 嵌套）、ULID |
| `gateway/` | 模型网关：线协议 `anthropic` / `openai` / `chat` / `gemini`，`catalog`、`presets`、`http`、`vertex`、`port`（旧流程经它发，`port_for` 造一个）、`keys`（密钥在不在、取密钥只这一处，DeepSeek、Tavily 两把的 `KeyState`）、`meter`（网关的记账；搜索单价 `prices`）、`port_meter`（走 `research_engine::ports` 的那几家的记账，和发 HTTP 的小工具）、`images`、`mock`；`commands`（IPC，挑预设、造模型：`pick`、`build`、`default_model`、`usable`） |
| `harness/` | Agent 循环：`mod`（一轮一轮、停的条件、防打转）、`prompt`（提示分层）、`tools/`（`table` 全部固定工具按插件分组、`env` 工具碰外面的 `Env`、`run` 一批调用怎么跑、`mod` 组工具箱）、`crew`（五种子代理、`delegate`、`ask_role`）、`perms`（写工具的档、花钱门槛）、`gate`（插件的「先问」）、`role`（角色的数据）、`ask`（ASK 卡）、`calc`、`plan`（任务清单）、`clear`（一回之内收起较早的工具结果）、`bind`（前文变了的思考块不再发）、`brain`（模拟模型） |
| `chat/` | 对话和角色：`store`（含一支对话 `Tree`）、`run`（一回回答：开始、接着答、收尾）、`live`（在答的状态 `LiveView`、占位 `Runs` / `Claim`、退出时存半截）、`body`（给模型看的对话、存下的回答）、`env`（`ChatEnv`、闸门 `ChatGate`）、`evidence`（证据账）、`numbers`（引用编号整段对话连着编）、`compact`（压缩）、`refs`（`@` 旧对话）、`guest`（请别的角色说一条）、`tasks`（后台的活）、`changes/`（写工具在 App 里怎么做、怎么撤）、`perms`（权限表）、`handbook`（说明书、插件开关、技能）、`commands` |
| `kb/` | 知识库：`store`，进来的几条路 `files` / `folders` / `pdf` / `images` / `tables` / `to_library`，`passages`（段落块）、`index`、`retrieve`、`read`、`cite`、`align` |
| `web/`、`net.rs`、`fixtures/` | 联网底座：对话的联网工具（`mod`、`store`）、各家自带的搜索（`native`、`gemini`、`claude` 里的 Claude 网页搜索和抓取）、`tavily`、本机下载 `download`、取正文 `content`、按内容存的快照 `snapshot`；engine-web 的设置（`web::plant_kit` 给种网址拼工具包）、共用账本；`fixtures` 是模拟模式的合成网页和文件（测试的本地假服务器在 `fixtures::server`） |
| `project/` | 项目（「项目」到「后台命令…」几节） |
| `engines.rs`、`plugins.rs`、`prompts.rs`、`preview.rs`、`window.rs` | 引擎工具；插件和技能；提示词库；预览窗；关窗口不退出 |
| `cli/`、`bin/pith.rs` | 命令行 `pith` |
| `pdf/` | 接 engine-pdf 的一处：`store`（`pdf-text.db`）、`index`（后台读）、`tools`、`mathpix` |
| `library.rs`、`edit.rs`（`edit/undo`）、`fields.rs`、`dedup.rs`、`search.rs`、`text.rs` | 文献库：只读查询、写操作和 ⌘Z、字段规则、去重、搜索索引（FTS5 + 中文二元组）、标题规范化和日期、DOI 的解析 |
| `reader.rs`、`reader/` | 阅读：标注、阅读位置；查找、导出、另存成新附件、签名 |
| `store.rs`、`protocol.rs` | 附件文件库（按 SHA-256 存一份，写入后只读）；`rl-file://` 协议 |
| `import/`、`metadata/` | 导入（Zotero 副本、BibTeX / RIS / CSL-JSON）；联网补全 |
| `backup.rs`、`transfer.rs`（`transfer/stores`） | 快照备份和清理规则；整库导出、恢复 |
| `word/`、`agent/` | Word 集成（本机服务、宏协议、搜索窗、排版桥、模板安装）；排版 Agent，另有全 App 共用的 `usage`（用量账本、月上限）和 `secret`（密钥） |
| `report/` | 深度调研的报告：`store`（两张表）、`check`（`report_write` 的核对）、`render`（报告页、Markdown、知识库的块）、`refs`、`schema`、`commands`、`docx`（报告和概念研究导出成 Word） |
| `concept/` | 概念研究在 App 这一侧的接口和存库 |
| `local/`、`snapshot.rs` | 本机的向量和重排模型；换配色用的网页截图（只在 macOS） |

`scripts/`：`install-app.sh`（打包、签名、装进「应用程序」）、`install-cli.sh`（装 `pith`）、`app-icon.sh`、`clean-build.sh`、`pdfium.sh`（克隆 PDFium 静态库）、`engine-web.sh`（核对、编译阅读器套件）、`cloud-setup.sh`（云端开发环境的 Setup script，不在任何流程里）、`cite-render.ts`（Node 里排版）、`word-icons.mjs` / `.swift`、`word-pdf.sh` 和 `pdf-pages.swift`（Word 导出 PDF、逐页渲染，验收用）、`pdf-check.mjs`（PDF 兼容性自检）、`webkit-perf.swift`（量帧）。

## 规则

总则（只有 Rust 读写 SQLite、`Tx::begin`、`search.db` 是派生的、数据目录、`pnpm check`）在 `CLAUDE.md` 规则 4、5，三种版本怎么跑在 `README.md`；这里只写多出来的。

- 命令返回 `Result<T, String>`，错误是给用户看的中文；数据库打不开时 App 照常启动，界面显示原因。
- `search.db` 以 `search` 名 ATTACH 到主连接；版本不对就清空重建，启动时比对文档集合，不一致就重建。
- 附件按 SHA-256 存放，界面通过自定义协议 `rl-file://localhost/<附件 id>` 取文件，不暴露绝对路径；只给 PDF 与图片（`decisions/0011`）。对话里取回的网页的图走 `rl-file://localhost/web-image/<图的 id>`，只给下载好了的。
- pdf.js 资源（字体编码表、替代字体、wasm、PDF 自带标注的图标）由 `vite.config.ts` 的 `pdfjsAssets` 在开发时直接给、打包时复制到 `dist/pdfjs/`。
- pdf.js 视图里一律 `box-sizing: content-box`（`reader.css`；Tailwind 基础样式是 border-box，会让画布比文字层小一圈，高亮错位）；App 自己的 `.page`（几屏的版面）会套到 PDF.js 的 `.page` 上，`reader.css` 里还原。
- 阅读器套件（`@elenskye/engine-pdf-web`）是 Pith 自己存的一份（`decisions/0053`）：源码在 `src/vendor/engine-pdf-web/source/`，改了跑 `scripts/engine-web.sh --build` 编译、换掉旁边的 `dist/`、重写 `SHA256SUMS`；`package.json` 用 `link:` 指这里，`pnpm dev`、`check`、`app:*` 先核对一遍没被单独改过。`vite.config.ts` 的 `dedupe` 让 pdfjs-dist 只用 Pith 这一份。
- 主窗口关掉 Tauri 的 `dragDropEnabled`：开着时 Tauri 把网页里所有拖动都接走，HTML5 拖放（整理页面拖着换位置）收不到。以后要「把文件拖进窗口」就在网页里接 HTML5 的 `drop`。
- 正式版用固定的自签名证书签名：系统把每次更新认成同一个 App，钥匙串里的密钥更新后还能读（新版第一次读时系统问一次登录密码，点「始终允许」）。
- 退出时把 WAL 日志并回 `library.db` / `search.db`（`AppState::close`），退出后的 `library.db` 单独拷走也是完整的。
- 文本框一律关掉 macOS 的自动更正 / 自动大写 / 拼写检查 / 写作建议 / 自动填充（`index.html` + `shared/plainInputs.ts`），作者名、标题、DOI 原样保存。不用 `<datalist>`（macOS 上和输入框一样窄），标签提示用 `TagInput`。
- 只影响显示的界面偏好（标签栏开合、「含子集合」）用 `useStoredState` 记在 WebView 的 localStorage，不进数据库、不进导出。
- 弹出层一套定位（`shared/controls.tsx` 的 `useAnchoredPop`）：贴着按钮或右键的那一点，放不下翻过去，按内容定宽、收在窗口里，高出来的自己滚；下拉框、菜单、右键菜单、输入框的 `/@#` 单子、选模型、用量都用它。藏着东西的外框（`.screen`、`.lib`、设置的枝桠）用 `overflow: clip`，焦点落进藏着的面板也不会把整屏挪走。

## 命令

- 命令清单以 `src/shared/ipc.ts` 为准（前端唯一的 invoke 入口），Rust 一侧写在各模块的 `commands.rs`（文献库的增删改和 ⌘Z 在 `edit/commands.rs`），在 `lib.rs` 的 `run()` 注册，两边一一对应。命名 `模块_动作`：文献库 `items_*` / `attachments_*` / `tags_*` / `collections_*` / `trash_*` / `library_undo` / `library_redo`，导入 `import_*`，阅读 `reader_*` / `annotations_*` / `signatures_*` / `pdf_*`，联网补全 `metadata_*`，文献入库 `intake_*` / `watch_*`，备份与导出 `backups_*` / `export_*`，Word `word_*` / `cite_*` / `picker_*`，排版 Agent `agent_*` / `format_*`，报告 `report_*`（可信度名单 `research_trust*`），概念研究 `concept_*`，对话、角色、知识库 `chat_*` / `role_*` / `kb_*`，说明书、技能、插件 `agent_handbook` / `skill_*` / `plugin_*`，模型和用量 `model_*` / `usage_*`，项目 `project_*`，提示词 `prompt_*`，预览窗 `preview_*`，另有 `notes_*`、`duplicates_*`、`search_*`、`local_*`、App 自己的 `app_*`。
- 数据库命令都是 `#[tauri::command(async)]`，在线程池里跑；会改内容的命令在提交后更新搜索索引。
- 旧流程里要花钱的都是两段：`*_prepare` 先算出要发什么、多少钱（不联网），用户确认后再调发送的命令（如 `format_plan_run`、`concept_run_execute`）。
- 列表里的行用 `targets`：`{ kind: item | attachment | note | collection, id }`。选择文件夹 / 文件用 `@tauri-apps/plugin-dialog`（`ipc.ts` 的 `pickFolder` / `pickFile`）。

## 对话、角色、知识库（`decisions/0031`）

- **存**：`chat::store`，表见 `docs/schema.md`。消息的 body 是 JSON：你说的 `{text, role, sent}`（`sent` 是发给模型的样子）；Pith 的 `{steps, paragraphs, cites, ask, delivery, model, costUsd, tokens, ending, note, transcript}`，项目里还有 `task`、`skill`、`undo`、`board`（见「项目」「项目工具」「编码角色、『工』和『审』」），前端照它画状态行、正文（`[n]` 是编号）、页边注、问题卡、交付卡和怎么结束的；`sent`、`transcript` 只给模型看，`chat_get` 不给前端。以前的两种问题卡（带 `mock: true` 的演示回答、一句问话加选项的）照 ASK 卡「问过的」那一行画（`chat/cards/AskedLine.tsx` 的 `legacyAsked`），不进给模型看的对话。
- **角色**：内置五个在 `chat::store::BUILTIN`（默认的 uid 是 `pith`，名字叫 Picky；角色的数据 `Role` 在 `harness::role`，`chat::store` 转出），改过的用同一个 uid 存一份，删掉就是改回默认；新建的 uid 是 ULID。头像见「Picky、请别的角色说一条、头像」。
- **技能进对话**：`conversations.skill` + `ref_uid` 连到那次运行（concept：研究 uid；format：`规范 id:排版 id`）。点名了技能的对话先只存你说的那句，技能跑起来以后 `chat_link`。以前的研究没有对话：`chat_list` 把每次研究也列出来（`uid` 是空的），接着问时 `chat_open_ref` 才建对话。
- **知识库**（`crate::kb`，`0038`）：一份材料能进几个库（`kb_members`），同一来源 `(source_kind, source_ref)` 全库一份，再种进别的库只是多一个库、再种进同一个库只是照料；`kb_materials.kb_id` 是「家」。`kb_candidates` 列出能种的：解析好的书（`concept_text`）、做完的研究的卡片（`concept_card`，`研究 uid#卡片 key`）。`kb_material_add` 不给库时种进第一个，没有就建「随手存」；种好、改了正文就切段落块、后台补向量。`kb_material_delete(uid, kb)` 从一个库里拿掉，哪个库都没有了才删。
- **回答**（`decisions/0037`）：`chat_start` / `chat_send` 存下站主这一句、在后台线程开始一回（`chat::run::start`），马上返回（`running: true`）；界面每 0.2 秒 `chat_live` 看状态行和正文到哪了，`chat_stop` 停；跑完存成一条消息、`chat_live` 变 null，界面刷新这段对话和用量。同一段对话同时只答一句。
- **界面**：外框的状态在 `app/nav.tsx`（哪一屏、哪段对话、设置哪一页、文献库要看的）；配色和明暗在 `shared/theme.ts`（localStorage，跟随系统时听系统的变化）；图形只从 `shared/marks.tsx` 取（内联同步来的 SVG，类名留给 `bundle.css` 的动效零件）。

## 模型网关（`decisions/0036`、`0051`）

```
对话（Agent 循环）─ Request（系统几块、工具、对话、上限、effort）─▶ meter::send：按最坏情况查月上限
   ─▶ Model::send：HttpModel（四家编码 → POST 流式 → 读流线程 → 每家的流解析 → Reply）或 MockModel（脚本 / 脑子）
   ─▶ 记一行账（回报的模型 × 价格表，含缓存读写；对话 uid）─▶ Reply（中立的消息、停的原因、用量）
```

- 预设制（`decisions/0051`）：模型是站主在设置里填的（`model.defs`，第一次读时填好推荐的），预设 = 模型 + 想不想、想多深 + 说明（`model.presets`），「用在哪」八格各选一个预设（`model.slots`，`presets::Slot::ALL`；旧设置里的「对话」「编码」和事实调查的两格读进来跳过）。推荐的格子改过默认的，只改站主没动过的那一格、改一次（记一个设置键，如「读」从 Ember 改成 Haiku 的 `model.slots.subagent_haiku`），站主改回去不再动。对话里答话的模型照「Agent 说明书、预设怎么挑」那一节挑；别处只认预设：`gateway::commands::pick(app, state, Slot)`（那一格的接口没填密钥退回「日常」）、`picks(app, state, preset)`（主模型 + 子代理那几格，格子的接口没填密钥退回主模型）；造模型也在 `gateway::commands`（`build`、`default_model`：开发版、测试是模拟的；`usable`：这个接口能不能用），入库、知识库、后台的活都调它；旧流程（概念研究、排版）经 `gateway::port` 发。模型登记成 `&'static ModelSpec`（同样的内容不再造一份），推荐的总能按 id 找到。人民币价按 `model.cny_per_usd` 折美元记账。Vertex 的项目、区域在 `model.vertex.*`，令牌由 gcloud 换。
- 十个接口：Anthropic（Messages）、OpenAI 和 Meta（Responses，`openai.rs`）、Gemini 和 Vertex（`gemini.rs`）、DeepSeek / 阿里云（北京）/ 阶跃（中国站）/ Kimi（中国站）/ OpenRouter（Chat Completions 的方言，`chat.rs`）。每家思考的写法、放回、缓存命中的字段见 `0051` 的表。
- 输出上限（`decisions/0048`）：流式请求（对话、子代理、旧流程）照模型填的最大输出发（`catalog::stream_max_output`，输入长时让出位置、不超过上下文），不流式的小调用各写各的。OpenRouter 报了 `usage.cost` 就照它记账。一回最多几轮在设置 `chat.rounds`（默认 40，5–200）。
- 私有数据（思考签名、密文、Gemini 的 thought signature、Anthropic 回退的块）只回放给同一来源；换了模型就丢掉。
- **思考块绑着前文**（`decisions/0069`）：Claude 5 系的思考签名记着它前面的全部内容，前文改了再发回去就是「bound to a different conversation」。三处兜住：`harness/bind.rs` 每次发之前和上一次发的比，从第一处不一样起拿掉后面 Anthropic 的思考块、以后一直拿掉（`clear`、`images::cap` 改前文都走这里）；清单复述附过的位置都记着、以后照样附（发出去的前文只往后长）；开着思考时请求带 `thinking.block_binding.prefix_mismatch_behavior: drop_block` 和 beta 头 `thinking-binding-controls-2026-08-01`（一回开头的旧对话系统提示变了，由 API 丢掉），关着思考（`disabled`、`between_tools`）带不了，就不发这一问以前的思考块。
- 开发版、测试、`?mock` 用模拟模型（不联网、不花钱，账本记「模拟」）；正式版或 `PITH_REAL_MODEL=1` 用真接口。模拟模型每条路怎么走见 `testing.md`「模拟模型走哪条路」。
- 密钥：正式版在钥匙串里合成一个条目（`agent/secret.rs` 的 `vault`），其余在内存或文件；在「设置 › API 接口」填。在不在、取哪一把只在 `gateway::keys`（`present` / `load`，只拿着状态的调用方用 `present_in` / `load_from`）。服务回的报错先遮密钥再截短（`gateway::short`）。
- 月上限：查只有 `agent::usage::fits` 一处（对话的 `Ledger::check` / `reserve`、旧流程的 `Meter::check`、估价都调它），算上已花的和这一刻别的调用占着的。

## Agent 循环（`decisions/0037`）

```
站主一句 ─▶ chat::run：拼出给模型看的对话（sent + transcript，只往后追加）、提示分层（App 规矩 + 插件 | 角色）、选预设（这段对话换过的 → 主角色的 → 「日常」，子代理用各自那一格，`0068`）
   ─▶ harness::run：调模型（gateway::meter::send，流式）─▶ 有工具调用？─ 只读的并行跑（计算、查文献库、子代理）、交付卡按顺序、ASK 卡最后过闸门等站主 ─▶ 结果接回去 ─▶ 下一轮
   ─▶ 停（写完 / 问了 / 轮数 / 打转 / 月上限 / 拒答 / 截断 / 停 / 出错）─▶ Outcome（正文、状态行、问题卡、交付卡、transcript、花费）─▶ 存成一条消息
```

- 事件攒在 `chat::live::Runs`（每段对话一份 `LiveView`），界面轮询；子代理的步骤带 `sub`；正在写的正文里的段落编号已经换成 [n]。
- 工具接口 `harness::tools::Env`：App 里是 `chat::env::ChatEnv`（不碰 Tauri，真实验收也用它）：文献库 `library::items_list`、`item_get`；知识库 `kb::retrieve`、`kb::read`（范围是这段对话勾的库）；联网 `web`（第一次用到才造、才读密钥）。测试里是假的。
- 跑完：回答里的 `[P123]`、`[W12]` 查库换成这段对话的号（`chat::numbers`，见下一节；范围 `[P12–P15]` 换成 `[a]–[b]`）、页边注存进 body 的 `cites`（`kb::cite`）；交付卡的正文换好编号、附出处。
- 回答是哪些字（`harness::answer_text`）：最后一次查、读、算以后模型写的，跟着交付卡、问题卡写的也算（有的模型把回答和交付卡写在同一轮）；跟着只读工具写的「我查一下」清掉。

## 证据账、上下文压缩、重答（`decisions/0061`、`0063`）

- **一支对话**（`chat::store::Tree`）：消息记前一条（`parent_id`；0 是开头，NULL 是老消息、接在位置上的前一条后面），`conversations.leaf_id` 是正在看的那一支的末尾。`get()`、`history()` 只走这一支；新消息接在 leaf 后面。
- **重答**（`chat_retry(uid, position, text?)`）：在站主那句同一个前一条下面加一版（`variant` 递增，可改字），从它答一回。这一版是最近一回改了文件、还能撤销的，自动「撤销这一回」（撤不了就不撤，照样重答；站主 12-04 定）：`run::retry_in` 在一个事务里加好新的一版、存进已经做完的任务卡，成了才撤文件。`chat_variant` 只换看哪一版（换到那一版下面最新的末尾），不动文件；正在答时不换，换之前等着的卡收掉（记成没回答）。答卡时卡停的那条不在看着的这一支上，收卡、回 `CARD_GONE`。
- **引用编号整段对话连着编**（`chat::numbers`）：
  - 一支对话一张「原文编号 → 号」的表，按这一支第一次被引的先后，从存下的 `cites[].handle`、`cites[].n` 拼；重答的另一支沿着自己的祖先算。
  - 回答、请来的角色、任务卡存的时候照表给号写死，新的接着往下编；正在写的（`LiveView.turn`，查过库里没有的不给号）和存下的一样。摘要给人看的那一份（`for_ui`）、浮出栏的资料用同一张表的号；交付卡存进知识库的正文、调查报告各自从 1 编。
  - 站主写的 `[3]` 在表里的，`sent` 末尾附「（站主说的 [3] 是 [P123]。）」（`alias_note`）；模型回答里光秃秃的 `[3]` 只在站主这一回写过时当成那一段，别的原样留着：站主那句已经被主角色答过的（自己接着答的一回）不算；`[` 前面紧挨着字母、数字、`_`、`]` 的（`a[1]`）不算，中文后面的照认；行内代码、代码块里的不算（`cite::code_spans`）。
  - 老对话第一次 `chat_get`、或第一次往里写带编号的消息之前（`numbers::numbered`、`Turn::load`、`tasks::post`：先补再取号，免得新消息和重排后的老消息撞号），`numbers::backfill` 照新规矩重排：核对能原样还原出存下的正文才改，网页的编号还要那一块在库里、页和页边注的 `webPage` 一样、原文一样；核不上的整条不动、号照样占着。设置里 `chat_numbers:<uid>` 记一笔，只做一次。
- **证据账**（`chat::evidence`）：回答存下时（`body::save_reply`）从 body 的 `transcript` 扫：工具结果里带 `[P…]`、`[W…]` 的记编号；没编号的读原文工具（`read_file`、`engine` 里不出新文件的）记资料、位置、原话前 200 字；模型写过的编号标 `cited`。同一个对话同一笔只记一次。老对话第一次 `chat_get` 时补。没放进 `Env`：存下时扫和补账走同一个函数，子代理报告带回来的编号也在 `transcript` 里。
- **什么算读过**（`evidence::delivered`，证据账、`report::seen_in`、清掉的旧结果三处共用）：只有工具真交回了那一段原文，那一段的编号才算。子代理（`delegate`）交回的报告里的编号全算，但报告只留它这一回真读到的（`crew::report_of`，派「读」时程序放进任务的整章也算），前台和后台一样；别的工具只认每行开头的编号（`kb::cite::leading`）。正文里本来就带的 `[P..]`、`[W..]`、`[C..]`（知识库里种的报告块、网页上的字）交回前换成全角（`cite::defang`：`kb_search`、`kb_read`、`web_fetch`、`web_find`、`conversation_read`）。技能、「审」、请来的角色、报告工具交回的不算。
- **看着的这一支**：表里的账是所有支的；右侧浮出栏、「审」的草稿、报告、`@` 旧对话只认看着的这一支（`evidence::on_branch`：把这一支存下的 `transcript` 现扫一遍，重答丢掉的那一支读的不算）。
- **压缩**（`chat::compact`）：估算和发送、记账用同一个 `Request::input_estimate`；每回开答前估一次，到模型上下文（`ModelSpec.context`）的 80% 先压，或站主在小环里点「压缩」。留最后两回（压不下就一回），较早的交给这段对话的模型写四段摘要（目标、定了什么、查到什么、还没做的），钱记在这段对话上（`purpose = compact`）。发给模型的整块 = 摘要（不在账上的编号去掉）+ 站主原话 + ASK 的回答 + 证据账；存进 `chat_summaries`（`text`、`block`）后不再变（缓存稳）。`history()` 从最后一份摘要后面接着拼。不盖等着的 ASK 卡；只在这一支上算；原消息一条不改，界面照样能翻。站主点「压缩」先占「在回答」的位置（占不到回一句），点停停得下。
- **不反复压**：自动压缩用 `compact::due`：到窗口八成，并且没压过、或对话（只算消息）比上次压完的 `tokens_after` 又涨了窗口的 15%（`REGROW`）才压；压完仍在门槛上的那一回状态行写「压过仍长」，下一回起不再压。站主点「压缩」不受影响。
- **小环**（`chat_context(uid?, preset?, role?)`）：系统、工具、摘要、对话四块占窗口多少；窗口和看不看得了图照现在挑的预设（换了预设当下就变，首页照挑的预设和角色），系统和工具照最近一回回答存下的 `context`，没答过的现估（`run::fixed_estimate`），对话照这一支的消息估。小环、压缩前后的数和自动压缩都用 `compact::sendable_history`（和真发的一样：页图只算看得了图的模型真带的最近 16 张，看不了图的一张不算）。

## 任务清单、`@` 旧对话、一回之内收起旧结果（`decisions/0061`、`0064`）

- **任务清单**（`harness/plan.rs`，工具 `update_plan`，基础插件）：每次交回整份（1–20 项、每项 80 字、最多一项 `in_progress`）；结果只回一句「记下了：几项，做完几项」。`ToolOut.plan` → `Event::Plan` → `LiveView.plan` → `Outcome.plan` → body 的 `plan`（`[{content, status}]`）；前端 `chat/Status.tsx` 的 `Plan`，画在状态行上面。不进证据账，不算「查」（`answer_text` 不清跟着它写的字）；压缩时 `compact::render` 把最近一份清单里没做完的交给写摘要的，不原样留。前台的子代理没有；后台的长活有（见「长活的清单」）。
- **`@` 旧对话**（`chat/refs.rs`，工具 `conversation_read(uid)`，基础插件，只读）：输入框 `@` 两组（角色、以前的：对话和调查报告（`report_list`），最近改过的在前，最多 30 条，当前这段不列），点名的存进你那句 body 的 `refs`（`[{kind = chat / research, uid, title}]`；research 的 uid 是报告的），发给模型的那一份开头一句「引用了……（uid: …）」；重答照原来的 `refs`。工具只认这一支上点名过的（`refs::named`），别的、自己这段都拒；交回站主说过的、最后的回答（`harness::answer_text` 从 `transcript` 取，编号还是 `[P…]`）、交付卡、那段看着的那一支的证据账（`evidence::on_branch` + `evidence::ledger_text`；只读，不补账）；调查报告种进过知识库的给块，没种的给最新一版的 `report::render::markdown_raw`（报告里内嵌的编号都换成全角，不算读过）；最多 24000 字。删了的回一句；前端小标签虚线框、点不了。子代理没有。
- **一回之内收起**（`harness/clear.rs`，站主 12-05 定）：台阶 = 价格台阶（`ModelSpec.price.above`）和窗口一半取小的；每次调模型前估一次（减去系统和工具），过了台阶的九成，水位往前挪到台阶的一半（`advance`），水位只往前走；水位前的工具结果换成一行（哪个工具、原来多少字、带过的编号），只改要发的那一份，`transcript` 原样。最近 3 次调工具的、`ask_user`、`delegate`、`load_skill`、`update_plan`、出错的、1200 字以下的不收。收了状态行一格「腾了地方：收起 N 份较早读过的原文」。子代理同一个循环，照收。

## Picky、请别的角色说一条、头像（`decisions/0061`、`0065`）

- **Picky**：默认角色（uid `pith`）的名字、一句话、提示词换了；`roles_list` 把还是旧名字、旧一句话、旧提示词的那一份（改过别的，比如只换了预设）升成新的，站主改过名字或提示词的不动。
- **`ask_role(role, question)`**（`harness/crew.rs` 的 `guest`，基础插件，只读）：`Env::guest(role)` 交回 `Guest{role, model, effort, context, asker}`；App 里 `ChatEnv::guest` 用 `chat::guest::find`（名字或 uid，这一回在答的那个拒）、`guest::context`（看着的这一支写成文字：摘要、站主原话、各角色最后答的，最多 3 万字，从后往前留；查不到的作者写「（已删的角色）」）、`make_guest`（它自己角色的预设，不看这段对话换过的）。跑一个子循环：`Scoped{Crewed::Read}`、`Toolbox::subagent()`（没有 `ask_role`、`delegate`、搜索、项目写工具）、系统提示 `prompt::guest_system`、`purpose = chat_guest`，花的钱进 `ToolOut.cost_usd`。一回最多 `MAX_GUESTS = 2` 次（`run_all` 数，第 3 次直接回错误）。答完 `ToolOut.guest` → `Event::Guest`（`LiveView.guests`，界面先画出来）→ `Outcome.guests` → `guest::save`：各存成它自己的一条（body `{guest: true, askedBy, steps, paragraphs, cites, model, ending, said, transcript}`），排在这一回的回答前面（停在 ASK 卡上时 `ChatGate.guests_saved` 记已经存了几条）。
- **名单**：有 `ask_role` 的回合，系统提示末尾附 `prompt::roster`（从 `roles` 表取、去掉这一回在答的）；提示词里不写死角色。谁请的照 `guest::asker`（没点名是这段对话的主角色，主角色删了照 Picky）。
- **下一回**：`history()`、`compact::render`、`refs` 的「最后的回答」、重答都跳过被请的那条（它的原话在请它那一回的 `transcript` 里）。
- **追问**：被请的那条总是带名字和头像，主角色的不写（`chat/Status.tsx` 的 `Who`，按这段对话的主角色认）；点头像 → `nav.compose({role})`，输入框出它的小标签，发一句就收（已有的 `@角色`）。
- **头像**：印章来自方案 `pith` 1.6.2（一笔画 + 一颗强调色圆点）（`src/vendor/pith/marks/avatars/`），`shared/marks.tsx` 的 `Avatar`（角色：`roles.avatar` 的键，空就画字）、`CrewAvatar`（五种子代理：查 `look`、搜 `seek`、读 `read`、审 `check`、工 `work`）、`ROLE_AVATARS`（设置里能挑的 13 枚）。内置角色没设就用默认的那枚；`role_save` 只收小写字母、数字、`-`，32 字以内，别的存空。

## 子代理五种、后台的活、浮出栏（`decisions/0061`、`0066`）

- **五种**（`harness/crew.rs`）：`delegate(kind)` 的 `find`（查）、`search`（搜）、`read`（读）、`review`（审）、`work`（工）。工具：查 `FIND_TOOLS`（计算、知识库、文献库）、搜 `SEARCH_TOOLS`（计算、联网搜、取回、页内找），都不带引擎工具（`Toolbox.bare`）；读是通用的子代理那一份；审、工见「编码角色、「工」和「审」」。模型：查、搜用预设「查和搜」（`Slot::Find`，键 `find`），读用「读」（键 `subagent`，默认快读 · Haiku）。工具箱之外 `Scoped{Crewed}` 再拦一道：只有「搜」能联网搜、能让付费服务代取。
- **「审」核草稿**：给 `draft` 时不要求在项目里；`Env::evidence()` 取这段对话的账，`evidence::quotes` 把原话附进去（每段 600 字、整份 3 万字），规矩换成核草稿（`DRAFT_MARK`）。
- **「搜」花钱**：Tavily 要先问的（超门槛、算不出价，`web::asks_first`）在子代理里不搜，交回 `OVER_THRESHOLD` 那一句；主对话里出 `AskCard::spend`，站主点头只放行这一次调用（`web::search_approved` 现造一个放行的 Tavily；`web::search` 永远不放行，子代理只走它）。
- **后台**（`chat/tasks.rs`）：`background=true`（只给查、搜、读）→ `Env::background` → `tasks::spawn`：在 `Tasks` 登记表里占位（同一段对话最多 4 件）、一件一个线程，马上交回一句。`run_in_app` 造 `ChatEnv`（没闸门、不能请角色、不能再派、不碰项目），`execute` 只跑：`run_crew` 最多 24 轮，purpose `chat_task`，算在这段对话上。做完走「收尾」，最后系统通知（窗口不在前台才发）+ 事件 `pith:task-done {conversation, task}`。
- **收尾**（`tasks::finish`，不碰 Tauri）：先落 `chat_tasks`（自己一个事务，存卡出错不连带丢掉），再 `Runs::claim` 占「在回答」的位置，占到了才存任务卡（`tasks::deliver_in`；`author = "task"`，报告里的编号进证据账、标引过）：要接一回就把占位交给调用方 `run::launch`，不接就让出来、再看一次占着的这一会儿别的做完没占到的。占不到（主角色正在答、或停在 ASK 卡上）→ 先不存，`run::Leave` 收尾时 `tasks::settle` 存卡，要接就 `Runs::hand_over` 把位置原地换给下一回（中间没有「不在答」的空档）；最后才发通知、emit。线程收尾靠 drop guard（`tasks::Seat`），panic 也让出位置。
- **接回哪一支**：派活时记下那一刻看着的那一支的最后一条（`chat_tasks.origin_id`，0031）。做完时那一条不在看着的这一支上（站主换了一版、重答过），卡接到那一条往下最新的一条后面（`store::add_message_on`），`leaf_id` 不动；判断要不要自己接一回只看这一支上派的活。旧数据（没有 `origin_id`）照旧接在看着的这一支后面。最早一件做完以后站主没说过话、最后一条不是站主的、上一回不是站主点停的、并且有做成的 → 自己接一回；**自己接的那一回不能再派后台的活**。删对话停掉的只落库，不出卡、不通知。
- **「在回答」先占后用**：`Runs::claim`（同一把锁里查和占）、`release`（只让自己占的）、`run::launch`（起线程，`auto` 标自己接的）。`chat_send`、`chat_retry`、`chat_answer` 先占位再存站主这一句（占不到报「上一句还在回答」，这句不存）；收掉 ASK 卡以后先 `post_ready` 把已经做完的卡存进来（不接），站主这一句的那一回就看得到报告（`chat_answer` 例外：卡不能插在等着的工具调用和结果中间，等那一回收尾再存）。
- **任务卡在历史里**：`history()` 当站主那一侧（`tasks::history_text`，用 `said` 原文）；body 也存 `transcript`（delegate 调用和结果两段），压缩的 `known`、`evidence::backfill` 认得报告里的编号；`save_half` 认它；`for_ui` 去掉 `said`、`transcript`；卡上的几句（`summary_of`）去掉编号；`guest` 的 context 按任务卡写；`refs` 的「最后的回答」跳过它。
- **停和退出**：`chat_task_stop` 停一件；主对话的「停」不停后台；删对话连带停；`quit_all` 停下的标 `unfinished`、只落库；启动（`AppState::init`）和恢复备份之后把还标着 `running` 的改成 `unfinished`，没出过卡的（连同退出那一刻刚做完的）各存一张卡（「没做完」的样式；模型看到「没做成：关 Pith 时还没做完。」），不接一回、不重跑；退出前问的计数、`drain` 都算上后台的活。
- **长活的清单**（`crew::run_crew_with(…, long=true)`，只给后台的活）：多 `update_plan` 和 `prompt::LONG_RULES`（先列三到七项，做一项勾一项）；`Limits.recite` 打开时每一轮发请求前把当前清单（`plan::recite`）附在最后一条站主那一侧消息的末尾，只在发出去的那一份里，不存。前台子代理、主对话不复述。
- **大批阅读**：主对话的规矩（`APP_RULES` 里 delegate 那一条）写明要读很多篇、整章、整本、几个网页时派子代理，长的放后台，主对话的上下文留给和站主说话。
- **IPC**：`chat_tasks(uid)`（`TaskView`：`uid`、`kind`、`title`、`status`，`step` 是最近一步的字）、`chat_task_stop(task)`、`chat_sources(uid)`（账里 `cited` 的按 `Cite.src` 分组）。
- **前端**：`chat/SidePanel.tsx`（浮出栏、小圆点、浮层）、`chat/cards/BgTaskCard.tsx`（任务卡，壳是 `.pith-deliver`）、`chat/side.ts`（纯函数：轮询判断、分组、跳转、编号）。浮出栏在旁注那一栏（宽 270），ResizeObserver 量正文右边剩多宽，够才出；旁注开着（`Sidenote` 的 `useNoteOpen`）整栏淡出、`inert`，换成输入框旁的小圆点；有在跑的活或这一回在答时每 1 秒取 `chat_tasks`（兜底）；`chat/notify.ts` 的 `useTaskDone` 听 `pith:task-done`：开着的那段立刻刷新对话、任务、资料、用量（接的那一回开始轮询 `chat_live`），不开着的刷新左栏；窗口不在前台时记下那段，窗口重新获得焦点时打开它。资料点了照旁注的顺序跳：阅读器 → 知识库那一段 → 网页 → 文献库。
- **模拟**：`harness/brain.rs` 认「后台读 / 去读 / 后台查 / 去查 / 去搜 / 后台搜」，一句里有几样派几件；`?mock` 里说「去搜一下这三个问题、读完这五篇」走一遍（`src/dev/mockChat.ts`）。

## 一句话整理库、工具权限（`decisions/0061`、`0067`）

- **写工具**（`harness/tools/table.rs`）：文献库 `library_update` / `library_tag` / `library_collect` / `library_merge` / `library_trash`，知识库 `kb_add`（网址：这段对话取回过的用快照，没有照 `web_fetch` 的默认取；`path` 只认项目里的文件）/ `kb_place` / `kb_stage`（`materials` 可以几份），基础 `concept_start`（整章）/ `chat_preset`，调查 `report_write`（只有种进知识库那一步归权限管，见「报告进知识库」）。开调查就是读进技能 `research:survey`，没有写工具。清单每项多 `writes`（library、kb、research、chat、project）和 `undo`（library、kb、chat、round、none）。
- **一处查**（`harness/perms.rs`）：档存在设置 `agent.permissions`（工具名 → never / ask / auto），没存的照默认：能撤的 auto，不能撤的 ask；不能撤的写成 auto 也照 ask。`Toolbox::with_perms` 把 never 的拿掉；`run_one` 把权限管的写工具全交给 `perms::call`：`Env::change_plan` 算计划、在回滚的 Tx 里试写（不过 → 「没改：原因」交回模型，不出卡）→ ask 出 `kind=change` 的 ASK 卡（不计入 `MAX_ASKS`），答了 `settle` 只做勾了的、用卡上存的计划；auto 直接 `execute`。`execute` 先过花钱门槛，再 `Env::change_apply` → `chat::changes::apply`。有测试扫源码守着这几个入口只在一处。
- **花钱门槛**（`perms::Spend`，只这一处；和 agent-engine「花钱的规矩」一样，站主 12-06 定）：一次预计超过 $0.5、算不出要花多少，或这一类活最近 24 小时已花的加上这一次超过 $5（`agent::usage::Ledger::day_total`，按用途取；账读不出当算不出），先问；会超这个月的上限也问。和档无关。用它的：开概念研究、入库读第一页。
- **做**（`chat/changes/`）：`mod.rs` 是三个分派（`plan`、`apply`、`undo`）和 `Doer`（带这一回的取消标志：`library_complete` 算提议时每条之前查，点停就交回已经算出的）；每个领域一个文件，各管算计划、照做、撤销：`library`、`kb`、`preset`、`report`、`concept`。文献库整张卡在一个 session 里做完，经 `edit::commands::undoable_kept` 压进 ⌘Z 算一步，那一行存 step id 和 changeset（hex）；`chat_change_undo` 用 `edit/undo.rs::revert` + `edit::commands::revert_step` 撤指定的一步（不必是栈顶，冲突整步不做、报短错，已经 ⌘Z 撤过的当已撤，重做那一摞清掉以后也认得出，App 重开也能撤）。知识库撤销 = 从那个库移出（原来在暂存箱的放回去；哪个库都没有了放回暂存箱；这一步新种的那份删掉，原网页、原文件不动），阶段改回（冲突不撤）。换预设 = 换回（之后又换过不撤；原来的预设删了就换回跟着角色）；换的是这段对话的 `conversations.preset`（卡上写「这段对话」），换成主角色自己的那个就存成跟着角色。确认时核对「原来的」：卡出来以后又改过的那几项跳过（条目进了回收站、集合或它上面哪一层删了、项目里的文件换成了指向别处的链接，也跳过）、全都改过整步拒绝。知识库一批在一个事务里（取网页、读文件、写文件库先在事务外做好），要么全做、要么全不做；`kb_add` 试写只核对、不取网页、不落盘。合并的那一行存全部文档的 refs，App 重开后撤也更新 search.db。⌘Z 撤过再点那一行：从重做那一摞拿掉，⌘⇧Z 不会放回来。退出时没答完的一回，改动行（`LiveView.kept`，带怎么撤，不给界面）照样存进 body。开概念研究走原来的 prepare / run，先报价，确认时再报一次：新的要问而卡上的不用、新的会超月上限而卡上的不会、比卡上贵出 $0.5 或算不出，就不开，交回一句让模型重新提；开了在后台跑，不能撤。
- **报告进知识库**：`report_write` 写报告不归权限管（`perms::partial`：设成「不给」也不从工具箱拿掉），种进知识库（第一次）和之后每版换正文那一步归：`perms::plant_report` 照档，不给 = 报告照写、不种；先问 = 改库卡（一项都没勾回一句）；直接 = 种，回答里留一行，撤销 = 那份材料移出知识库，报告不删（`changes/report.rs`）。知识库里那份材料站主手改过的（正文和哪一版种进去的都对不上），新一版不盖，那一行写「没换」。
- **回答里**：body 和 `LiveView` 的 `changes`（`id`、`tool`、`summary` 整句、`undoable`、`undone`；`for_ui` 去掉内部的 `undo`）；这一回还在答时不能撤。停在改库卡上的一回存进库，接着开的那一回照存下的卡做、并进那一行。
- **子代理**（五种、后台的活、被请的角色）没有写工具。
- **IPC**：`agent_permissions`（每行带插件的中文名 `pluginTitle`；关掉的插件那组不列）、`agent_permission_set`（不能撤的设 auto、项目的 `fixed` 行报错）、`chat_change_undo`。
- **前端**：`chat/ChangePanel.tsx`（改库卡，代替 AskPanel；只认鼠标；三项以上有总勾；全不勾按钮变「不要」）、`chat/change.ts`（`diffParts`：「、」连着的几样逐样比，加的加粗、去的删除线）、`chat/cards/ChangeRow.tsx`（改动行，撤了刷新全部查询、变灰）、`settings/PermSettings.tsx` + `perm.ts`（设置 › Agent：按插件分组，三颗圆点「不给 / 先问 / 直接」）。问过的改库卡在回答里是一行淡字「加标签 · 3 条 → 2 / 3」。
- **模拟**：`harness/brain.rs` 认「打上『x』…集合」，调 `library_tag` + `library_collect`；`?mock` 同一句话默认直接做，调成「先问」出卡。

## Agent 说明书、预设怎么挑（`decisions/0061`、`0068`）

- **预设怎么挑**（`gateway::presets::choose`，唯一的一处）：这段对话换过的（`conversations.preset`）→ 主角色的（`roles.model`）→「日常」（`presets::DAILY`，认不得用第一个认得的）；空的、删掉的跳过。`Setup::main_preset` 建在它上面。一回里答话的是主角色（`run::speaker` 带「是主角色」的标记，主角色删了退回 Picky 也算）才看对话换过的；`@` 点名的、`ask_role` 请来的用它自己角色的预设。子代理照旧用「查和搜 / 读 / 审 / 工」那几格。`Conversation.presetEffective` 和真用的是同一个函数算的。一回里的自动压缩、联网搜索挑接口、`/organize`、`/init`、后台的活跟着这一回实际用的预设；站主点「压缩」用主角色的；导入文献库那一格没密钥退回「日常」。
- **角色**：`role_save` 预设必填（空的、认不出的报错）；`roles_list` 没设的填「日常」；有角色在用的预设删不掉（`delete_preset`）。改角色的预设，`preset IS NULL` 的对话自然跟着变。
- **对话**：`chat_start(…, preset)`（首页发第一句前换过的；换成角色自己的就不传）；`chat_set_preset(uid, preset | null)`（正在答时也能换，下一回起生效；`null` = 跟回角色）。主角色只在 `store::create` 写一次，`chat_send` 的 `role` 只是这一句的 `@`；有扫源码的测试守着。项目不再有预设（`projects.preset` 不读不写）。
- **说明书**（`chat/handbook.rs`，`agent_handbook`）：数据都从真的清单取：插件（`plugins`：名字、中文名、图标、必带不必带、开没开、「自己决定用」开没开（`auto`）、斜杠命令、它的工具（每个带 `effect`：`read` 只读、`write` 会写（固定工具照 `TOOLS` 的 `writes`，引擎的照清单）、`paid` 花钱（`handbook::PAID`：`web_search`、`delegate`、`ask_role`、`concept_start`，引擎的按次计费的））、带的技能、流程图 `flow`；顺序照 `plugins::builtin()`）、角色（`roles_list` + 它实际拿到的工具箱，照权限和关掉的插件，设成 Never 的不列；带印章的键 `mark`）、五种子代理（`Crewed::toolbox`、`prompt::crew_system`、那一格的预设）、七站（`LOOP`：每站写工具名、子代理 kind、角色 uid 或 App 的一块；清单里没有的跳过，「读」展开装好的 engine 的 `*_read`）、技能（自带的、站主 `skills/chat/` 的、各项目的，项目的文件夹在库锁外面扫；每张带 `icon`、`auto`）。
- **插件开关**：设置 `agent.plugins.off`（关掉的插件名的 JSON 数组；必带的 `basic`、`kb`、`project` 和不认识的读的时候丢掉，都开着时删掉这个键）；`plugin_set(name, enabled)` 交回整份说明书，下一句生效（工具箱每一回现组）。关掉的对模型来说不存在：主对话在 `with_perms` 之后 `Toolbox::without_plugins`，五种子代理、被请的角色、后台的活经 `Env::plugins_off()` 一样拿掉；它的技能不进名录、`load_skill` 读不到（这一回中途关的也是）、斜杠命令回一句短错；「先问」跟着没有；权限表不列那组。旧对话里它留下的卡、报告照常显示、点得开。
- **自己决定用**：设置 `agent.skills.manual`（关掉的技能调用名的 JSON 数组；不认得的自带技能读的时候丢掉，全开时删掉这个键）。`plugin_auto(name, auto)` 管带技能的插件的全部技能（没技能的插件报错），`skill_auto(name, auto)` 管站主的一个技能；都交回整份说明书，下一句生效（`chat::run` 组系统提示时 `plugins::listed` 现筛）。关了的不进系统提示的名录，`/命令`、`/名字`、`load_skill` 照常；工具不受影响。删站主的技能（`skill_delete`，整个文件夹，软链接只删链接；不进废纸篓，界面先问）一起拿掉它这一条：先拿掉设置再删文件，删不掉把设置放回去。
- **技能**：`skill_copy(name)` 把自带的复制成站主的（去掉插件前缀，重名加 `-2`…）；`skill_save(origin, name, body, project?, create?, icon?)`：`icon` 只给站主的，写进 `---` 头的 `icon:` 一行（`handbook::set_icon`：通用的十六枚之一，空的拿掉，别的头和正文照旧；没有头的补一个，没有头又是拿掉就不动文件）；只换图标走 `skill_icon(name, icon)`（只调 `set_icon`，不碰正文，交回整本说明书）；自带的报错；站主的有就换正文，`create: true` 新建（`handbook::create_user`：名字整理成小写、空格和 `_` 换成 `-` 再照项目技能的规矩校验，同名的报错、不盖；文件头自动写 `name` 和 `description`（正文第一段），和「复制一份」的一样）；空正文、只有 `---` 头的拒；项目的只改已有那份（经 `project::skills::write_in`：不出主文件夹、不写软链接、查密钥、拿项目的笔）；只给正文时原来的 `---` 头照留，名字改不了。
- **前端**：
  - 说明书 `settings/Handbook.tsx` + `handbookMap.ts`：一层 SVG 画七站的圈和连线，上面一层按钮按百分比定位；角色一排在上、子代理一排在下；点一个右边出它的卡（窄时在图下），悬停亮出连着的。角色卡就地改提示词和预设（`role_save`），子代理卡只看；卡里点一个工具（`settings/tools.tsx` 的 `ToolRow`、七站卡里的工具）跳到设置 › 插件、打开它的插件；最下面是权限表（`PermSettings`）。
  - 设置 › 插件 `settings/Plugins.tsx`：两个页签（`.seg`）带个数；卡片墙（`.pl-card` + `.pith-lift` `.pith-ink`，关着的变淡，「你的」、项目名是右上角的小标签），技能墙最后一张「＋」。点一张开小窗（方案的 Dialog 类，Esc 只关最上面那层）：插件的是大图标、名字、`/命令` → 流程图 → 带的技能（点了换到那张技能的小窗）→ 工具和 `Effect` 记号 → 调查的可信度名单 → 「启用」「自己用」两个 `Switch`（启用关着时「自己用」不可点）；技能的是全文 + 「复制一份」（自带的，旁边一枚它的插件，点了回插件小窗）或就地改（你的、项目的），你的多挑图标（`.pl-pick`，点一下就存）、「自己用」、删（确认一次）。
  - 别处跳进来经 `pluginTarget.ts`（`openPlugins(nav, { tab, open })`）：输入框 `/` 单子最下面一行「插件库…」、说明书的工具；⌘K 照 `SET_PAGES` 有「插件」。输入框的 `/` 单子不列关掉的插件的命令和技能。
  - 图标：插件 `marks/plugins/<名字>`，技能 `shared/marks.tsx` 的 `skillMark`（挑了的 `symbols/<icon>`、自带的用它插件的、没挑的 `symbols/list`），`/` 单子里的技能也用它。
  - `chat/preset.ts`：输入框显示哪个预设（对话里是 `presetEffective`；首页是所选角色的，换过的随 `chat_start` 传）；换过、而且换成的就是在用的那个时，预设名左边一颗小点，点了跟回角色。
  - 设置 › 旧流程只剩概念研究、排版的旧设置块。

## 项目（`decisions/0053`、`0055`）

- `project/`：`inbox`（暂存箱）、`store`（`projects`、`project_folders`、对话属于哪个项目，migration 0020）、`roots`（路径一律先规范化：展开 `~`、存在的那一截解开软链接、拒 `.` `..`；不能是 `/`、家目录和它的上层、数据目录（只有 `<数据目录>/Studio/<x>` 能用）、`~/Zotero`、`~/Pith`、`~/Pith Dev`（这三处是一份名单 `roots::off_limits`，沙箱、文献入库也从它取；解软链接比路径只有 `roots::real`）、`~/Library`（iCloud、`CloudStorage` 里的除外）、家目录下的点文件夹和它们里面、`~/Documents` / `~/Desktop` / `~/Downloads` 本身，不能和别的项目的主文件夹、挂的文件夹互相套着）、`init`（模板 → 骨架）、`context`（提示）、`commands`（`project_*`）、`git`（跑 git 的一个入口：限时 10 秒、不跑钩子和 fsmonitor、不写锁、不弹提示；接回、每句的环境、`git init`、提交的身份都走它）。软链接指到项目外的不读（`project::real_inside`：接回、系统提示的 `CLAUDE.md`、暂存箱的来源；种进来的 Markdown 里的图真身也要在项目里）。
- **模板是文件**：`src-tauri/defaults/init/<类型>/`，`build.rs` 编进 App（`$OUT_DIR/init_templates.rs`，不加依赖）。一种类型 = 一个文件夹，带 `kind.json`（名字、一句话、`order`、用不用 Git、要问的几句和默认回答）和 `CLAUDE.md`、`HANDOFF.md`、`ROADMAP.md`（缺一个不算一种），文件夹里别的文件照样抄进骨架。占位符 `{{name}}`、`{{slug}}`、`{{date}}`、`{{rules}}`（`defaults/handoff/RULES.md`，八条规矩只写这一份）和问的几句的键。
- **`init::create` 的顺序**：选的文件夹里 `.pith/project.json` 的 `uid`（只认 26 位 Crockford，`common::is_uid`）对得上一个项目：那个项目的文件夹不在了（`missing`）→ 认回来（换它的主文件夹）；还在 → 这份是副本，当新项目（发新 uid、改写 marker）；照规矩查；文件夹不存在或是空的（只有 `.DS_Store` 也算）才写骨架（模板文件、`docs/decisions/`、`skills/`（带 `skills/pith/SKILL.md`，就是 `pith skill` 打出的那一份）、`scripts/`、`tasks/`、`inbox/`、`AGENTS.md` → `CLAUDE.md`、`.claude/skills` 和 `.agents/skills` → `../skills`、`.pith/project.json`；Git 类 `git init -b main`，不提交），有东西的只记一行、一个文件不加。模型不能硬让它写。
- **提示分层**：系统提示第三块是项目层（名字、类型、文件夹和读写、主文件夹的 `CLAUDE.md`（没有读 `AGENTS.md`，最多 32 KB）），同一个项目的对话一样，打缓存断点。每句话前面的那一行加环境（主文件夹、git 分支和有没有没提交的、暂存箱有几份、文件夹不在了），不进系统提示。
- **斜杠命令**：`chat_start` / `chat_send` 的 `command`（`init`、`handoff`、`takeover`、`organize`）在这一句前面加一段固定的指示（`context::command_note`），动手的是工具。`project_init`（基础插件，排在知识库前面；只在这段对话还没有项目时给；跑完这段对话属于新项目）：先 `init::target` 看落在哪，不是「默认位置下新建的空文件夹」就先出 `AskCard::confirm`（设置页那条路不出卡，规矩照查）。不在项目里用 `/handoff`、`/takeover`：指示说不在项目里、提议 `/init`。模拟模型怎么走见 `testing.md`「模拟模型走哪条路」。
- **「项目」插件**：只在项目里的对话给（`Toolbox::for_chat(true)`，排在固定工具最后、引擎工具前面；子代理没有）。`Env::project(名字, 参数)`，App 里 `ChatEnv` 带着这段对话的项目和 `read::Files`（项目文件夹的真身 + 这一回读过的文件：大小、SHA-256）。
  - `read`：`list_directory`、`read_file`（带行号、2000 行 / 50 KB 一页，二进制指给引擎工具，大于 8 MB 边读边数）、`find_files`（glob，新改的在前）、`search_text`（ripgrep 的库，默认照原样比）。路径一律先 `canonicalize`，必须在项目的文件夹里：`..`、绝对路径、软链接走出去的都拒；唯一例外是这段对话落盘的命令输出（`Files::with_spill`，`chat/run.rs` 建 `Files` 时带上 `runs/<对话>/`），只读；遍历守 `.gitignore`、不进 `.git`、不跟软链接。
  - `handoff::write`（`handoff_write`）：编号 = 库里和 `tasks/` 下的最大 + 1；写 `tasks/<三位编号>-<短名>/TASK.md`（`defaults/handoff/TASK.md`：目标、用哪些文件、要交回什么、怎样算做完、约束五项，加「拿不准的时候」「做完以后」，没有对话摘要）；`HANDOFF.md` 有的话必须这一回读过、没变，临时文件 + 改名原子地换；挂上的项目没有就不建，八条规矩写进交接单。记 `base_commit`（只读的 git，`GIT_OPTIONAL_LOCKS=0`）。
  - `handoff::take`（`takeover_read`）：交接单原文、`REPORT.md`、`HANDOFF.md`、`base..HEAD` 的提交和 `--stat`、没提交的（没有 Git：交出去以后改过的文件），交接单文件夹里别的文件列成产出。`REPORT.md` 走 `kb::files::plant` 种进项目引用的第一个还在的库，没有就进暂存箱（删了就重建，`kb::store::inbox_ensure`）；按路径认，再接一次是更新同一份。
  - 交接单里给外面 Agent 的 `pith` 用法：写过骨架的项目一句话指到 `skills/pith/SKILL.md`（没有就在这次交接补上，`handoff::add_skill`）；挂上的项目几条常用的写进交接单，加「跑 `pith skill` 看全部用法」。
  - `inbox`（`inbox_list`、`inbox_plant`）：`inbox/` 第一层的文件，不算藏起来的、`organized/`、写来源的同名 `.md`（`报告.pdf.md` 或 `报告.md`；`pith inbox add` 写「来源：」「备注：」两行，别人写的第一行当来源）。列的时候按 SHA-256 看是不是已经在知识库里（`kb_files`、文献库附件种成的材料）。种：`kb::files::read` → 存一份 → `kb::files::plant`（EPUB 先做「导入前」备份），连来源挪到 `inbox/organized/<日期>/`，`kb_files.path` 跟着改；库按名字认，空的和「暂存箱」进暂存箱库。进哪个库模型定。输入框上的小标记读 `project_inbox`：这一回走了一步、后台的活做完、撤销、接回时当下刷新，外面放进 `inbox/` 的靠 20 秒一次的兜底。
  - 回答的 body 多一个 `task`（交出去：编号、标题、文件夹；接回来：报告种进了哪、产出），前端画成回答下面的卡（复制路径、在访达里显示 `project_reveal`，产出「种进来」走 `kb_plant_files`）。
  - 引擎工具：`engines::resolve` 收一个 `Scope`：项目里的对话 `file` 能写项目里的路径（同样走 `Files::resolve`）；`FILE-n` 只认这段对话勾的库和项目引用的库里的材料（勾的是空 = 全部）。
- **提议交接**：项目开着「提议交接」时系统提示的项目层多一句：很久、很重的活先用 ASK 卡提议交给外面的 Agent（改文件、跑命令 Pith 自己做）。
- 默认位置：设置项 `project.home`；空的时候正式版（数据目录是 `~/Pith`）是 `~/Documents/Studio`，开发版和测试是 `<数据目录>/Studio`，所以开发、测试不会写进 `~/Documents/Studio`。

## 项目工具（`decisions/0055`、`0056`）

- **八个工具**（「项目」插件，只在项目里的主对话；`project/act.rs` 按名字调，App 的 `ChatEnv` 和测试用同一份）：`read_notebook`（`notebook`：单元格带编号，输出去掉 ANSI，图给能看图的模型、存进 `chat-images`）、`write_file`、`write_patch`（`write`）、`apply_patch`（`v4a`，V4A 格式，解析改写自 Peck）、`bash_run`（`shell`）、`undo_round`，加上 `bash_background`、`page_screenshot`（见「后台命令、截本机网页、预览窗、提示词库」）。`Toolbox::for_chat(..).v4a(provider == Openai)` 把 `write_patch` 换成 `apply_patch`。`ACTIONS` 和引擎里出新文件的工具算「做事」（`gathers`）。
- **写**（`write.rs`）：`Files::resolve_write`：不许 `..`，最深的已有一截 `canonicalize`，必须在能改的文件夹里、不在 `.git` 里、不是目录。换掉已有文件要这一回 `read_file` / `read_notebook` 记过、没变；最多 4 MB。改几处先在内存里全做完（照原样找不到再宽松地比：行尾空白、缩进、引号；还找不到交回最像的几行），`commit` 一批临时文件 + 改名，中途失败把已改的换回去。每次写之前 `before_change()` 拍快照。
- **跑**（`shell.rs`、`sandbox.rs`、`risk.rs`、`spill.rs`）：`risk::assess` 先看：改历史、在沙箱外起进程的拒（推送、强制的 `checkout` / `switch`、动工作区的 `restore`、`launchctl`、`at`、`crontab`）；删项目、`.git`、快照不拍的文件，删除目标里有变量、通配、命令替换的，清空（`: > x`）不拍的文件、把不拍的挪出项目的弹 `AskCard::confirm`；出了沙箱以后删项目外的也问（`assess_with(.., outside)`）。同一条命令这一回被拒过不再弹（`Recorder::refused`）。`sandbox::run`：`sandbox-exec` + 现写的 SBPL（`Fences`：能改的、只读的、别的项目和它们的沙箱 HOME、数据目录、各能改文件夹根上和已有嵌套仓库的 `.git`），读不到的凭据名单 `SECRETS`（`~/.ssh`、`~/.aws`、各家 Coding CLI 的配置（`~/.claude`、`~/.codex`、`~/.gemini`、`~/.grok`、`~/.cursor`……）、shell 的历史、引擎账本……，连钥匙串、ssh-agent；用 `PITH_API_KEY_FILE` 给密钥时那个文件的真身和链接也读不到，`Fences::with_key_file`），起不了的 `ESCAPES` 里还有 Coding CLI（规则 4：按程序名认 `claude`、`codex`、`gemini`、`grok`、`muse`、`aider`、`cursor-agent`、`copilot`、`opencode`，带后缀的也算；软链接的真身按装的位置认：Claude Code 自己装的、npm 包、Homebrew cask，连读都不让；出了沙箱也起不了；换个名字拷到别处的拦不住），出了沙箱也写不了的 `GUARDED`（shell 的 rc、`~/.gitconfig`、`~/.local/bin/{engine,pith}`、`LaunchAgents`、`Pith.app`）；`setsid` 起进程组，到时或点停杀整组，`cwd` 是主文件夹；环境来自登录 shell（`warm`，App 启动时在后台读一次）去掉像密钥的，HOME 换成 `$TMPDIR/pith-sandbox/<uid>/home`；推送地址经 `pushInsteadOf` 换成不存在的、不弹凭据提示（黑名单，不是保证）。三种 `Mode`：`Project`、`Commit`、`Outside`（不挡项目外，硬边界照旧）。**提交不经 shell**：`risk::commit_plan` 只认朴素的 `git add` / `git commit`（选项白名单，带管道、变量、`git -c` 的照普通命令跑），`shell::run_plan` 逐条直接起 git（`Mode::Commit`，能写 `.git` 但 `config`、`hooks`、`info` 除外；不跑钩子、不起 fsmonitor，说明经 stdin）。被挡只认 stderr 里沙箱自己的拒绝（`Ran::denied`）；不是 `.git` 的弹三项的卡，「本次会话允许」记在 `shell::OUTSIDE`（内存，按对话 uid）。「像不像密钥」只在 `project/secrets.rs`（环境、落盘的输出、后台命令的日志、存技能、网关的报错共用）；截头尾只在 `spill::head` / `tail`。输出先 `redact` 再 `shape`：超过 16 KB 整份写 `数据目录/runs/<对话 uid>/`，上下文留头尾和路径；`read_file` 读得回这段对话自己的 `runs/`（见「项目」的 `read`）。
- **快照和撤销**（`undo.rs`）：`Shadow` 是一个能改的文件夹的 bare 影子仓库（`数据目录/snapshots/<项目 uid>/<路径的 sha256 前 8 位>`），`tree()` = `add -A` + `write-tree`（排除 `CACHE_DIRS`（`node_modules`、`.venv`、`target`……；`dist/`、`build/` 只在项目的 `.gitignore` 忽略时）、`materials/`、`inbox/`、`.git`，守每层 `.gitignore`；嵌套仓库不拍、写进 `info/exclude`，在工具结果里说（`take_notes`）），每次拍用 `refs/pith/*` 钉住；`info/attributes` 关掉换行和过滤转换、`GIT_LITERAL_PATHSPECS=1`，撤销回来逐字节一样。什么算不拍只有 `undo::ignored` 一处。`changes(a, b)` = `diff --name-status`；拍「之前」时记一份当时不拍的路径（`Pre`，影子仓库的 `pre/<时刻>.json`），「之后」里落在上面的不算新建。`restore` = `restore --source <tree> --worktree -- 路径`，新建的**不删**：从不拍的地方挪来的挪回原处，别的挪进 `snapshots/<项目>/trash/<回>/`，结果里写挪到了哪。写工具覆盖不拍的文件时结果里说撤销不回来。`Recorder::ensure` 第一次要改之前拍「之前」，`finish` 拍「之后」、交回 `Round{project, folders, files}`，存进回答 body 的 `undo`（停在 ASK 卡上的那一回用 `resume` 接着记）。`undo(data, round, force)`：先比现在的和「之后」，有变化又不 `force` 交回 `Conflict(文件)`。git 用不了（`available()`）就不拍，`project_setup` 的 `snapshots` 是 false。
- **清理**（`sweep.rs`）：只增不减的几样超过 30 天自动删：`snapshots/<项目>/trash/<回>/`（看里面最新的修改时间）、影子仓库的 `pre/*.json`（修改时间）、`refs/pith/*`（名字里的时刻；删了再 `gc --prune`，一小时内写的对象留着）、`runs/` 里的文件和删空的旧文件夹、库里已经没有的项目的整份 `snapshots/<项目>/`（里面最新的也超过 30 天）。App 启动后在后台线程跑一次，开着每 24 小时再跑；拿不到项目的笔（有一回在改文件、在撤销）就跳过那个项目。只删这两个文件夹里面的，软链接只删链接。快照清掉的那一回撤销交回「这一回超过 30 天，快照已经清掉，撤销不了。」（`undo::expired`），一个文件都不动。
- **撤销的两条路**：回答下面的 `UndoRow`（`project_undo(conversation, position, force)`，这段对话在跑时不做；冲突先列出来「照样撤销 / 不撤销」；做完 `chat::store::mark_undone` 写 `undo.undone`）；模型的 `undo_round`：取这段对话最近一回没撤销过的（`chat::store::last_round`），先 `ensure`（撤销本身也是这一回的改动），冲突弹卡。
- **引擎里出新文件的工具**（`engines.rs`）：清单里 `effects.writes = new_bytes` 的标成 `Tool.writes`，只在 `Toolbox.project` 时给；Pith 给它们加 `save_as`。状态行（`harness/tools/run.rs` 的 `engine_step`）：改的写「改了 x」，没有 `file` 的写「建了 名字」，只列出（`excel_chart` 只给 `file`）、`check_only` 的照「看了」「预览了」写。调完把附件读成 `Said.outputs`，`ChatEnv::engine` 交给 `write::place`：`save_as` → 那里；原文件在能改的文件夹里、只出一份、后缀一样 → 换掉；别的 → 主文件夹，重名加「 (2)」。`Confirm::Always` 先弹 `AskCard::confirm`，允许了带 `yes`。
- **提示**：基本规矩一句「项目文件夹里的文件可以直接改（都能撤销这一回）；项目外的不直接改，先给站主看」（`harness/prompt.rs`）；项目层说怎么读、改、跑、撤销（`context.rs`）。

## 编码角色、「工」和「审」（`decisions/0055`、`0057`）

- **角色和预设**：`chat::store::BUILTIN` 第五个 `coding`（「编码」）；前端 `Composer` 的 `baseRole` 在 Code 类项目里是 `coding`。`gateway::presets::Slot` 加 `Coding`、`Worker`、`Review`；主模型照「Agent 说明书、预设怎么挑」挑（项目没有预设，没有「编码」那一格）；`Setup::picks` 一次挑好主、子代理、工、审（没填密钥的格子退回主模型）。
- **派**（`harness/crew.rs` 的 `delegate`）：`kind` = `read` / `work` / `review`。`work` 的 `paths` 经 `Env::work_areas` 换成真路径（`Files::writable_area`），同一批里重叠的在 `run_all` 里拒，同一批里有「工」时「审」排在后一波；三种子代理的 Env 都包一层 `Scoped`（取网页只走本机（`WebAsk.local`）、不能搜；「审」只放读的五个项目工具），「工」的项目工具走 `Env::project_scoped(…, only)`：`ChatEnv` 用 `Files::with_only` 收窄（`resolve_write` 拒范围外的；`shell::fences` 把项目改成只读、只放开 `only`；「工」不弹出沙箱的卡、不放开提交）。`review` 的任务后面接 `Env::round_diff()`（`undo::Recorder::diff`）。模型：`Env::crew()` 交回「工」「审」的模型和想多深。工具箱 `Toolbox::worker` / `reviewer`（`crew_with`：子代理那一份去掉 `web_search`，加 `WORKER_PROJECT` 的八个或前五个只读的）；系统提示 `prompt::crew_system`。
- **任务板**：`Event::Board(BoardItem)` → `LiveView.board`（同一格原地换）→ `Outcome.board` → `body.board`；前端 `chat/Status.tsx` 的 `Board`。
- **提醒**（`harness::run`）：工具箱能写文件、轮数上限 ≥ `NUDGE_MIN_ROUNDS`（10）的一回：过半还没改过（`ACTIONS` 成功或派过 `work`）提醒一次；离上限 `WRAP_ROUNDS`（2）轮提醒一次收尾。接在那一批最后一个结果后面。
- **同一个项目排队**（`project/workers.rs`）：进程里一张表「项目 → 拿着笔的对话、标题、拿了几次」。`ChatEnv::hold` 在第一次改文件（`act` 里除了 `act::READS`（`read_notebook`、`page_screenshot`），和出新文件的引擎工具）时 `take`，拿不到在状态行写「等「…」改完这个项目的文件」，点停交回错；`ChatEnv.pen` 随这一回结束放下（表的锁中毒也放）。界面上点的「撤销这一回」（`project_undo`）、「存技能」（`chat_skill_save`）用 `try_take`，拿不到直接提示（`workers::busy`），不等。
- **关窗口不退出**（`window.rs`）：`WindowEvent::CloseRequested` 主窗口 `prevent_close` + `hide`；`RunEvent::Reopen` 显示；自己的菜单（默认菜单换掉「退出」），⌘Q → `window::quit`（`Runs::count` > 0 用对话框问）；`ExitRequested { code: None }` 挡掉；`RunEvent::Exit` 先 `window::drain`：先停回答（`Runs::stop_all`，最多等 4 秒；没写完的 `Runs::abandon` 存成一条「停了」，`save_half`），最后停后台命令（`background::stop_all`）。对话历史用 `chat_running` 每 1.5 秒取在跑的。

## 后台命令、截本机网页、预览窗、提示词库（`decisions/0055`、`0058`）

- **后台命令**（`project/background.rs`，工具 `bash_background`：start / read / stop / list）：进程里一张表，一条命令一个线程跑 `sandbox::run_with`（和 `bash_run` 同一套沙箱、环境、进程组）。模型起的这一回结束停（`chat/run.rs` 在 `harness::run` 之后 `stop_owned(对话)`），一段对话最多 `PER_ROUND`（4）个；`keep` 的跨回合，一个项目最多 `KEPT_PER_PROJECT`（4）个；`project_remove` 停它留着的（`stop_project`），退出时 `drain` 最后 `stop_all`。按对话认（`seen_by`）：别的对话这一回起的读不到、停不了，留着的同项目都看得到。日志一行一行过 `secrets::redact` 再落盘，封顶 64 MB（`LOG_LIMIT`）。表有变化经 `on_change` 发 `pith:background`（项目 uid）；命令 `project_background`、`project_background_stop`；前端 `chat/Background.tsx` 画在项目对话顶上。
- **截本机网页**（`project/page.rs` + `page.js`，工具 `page_screenshot`，只读、要能看图的模型）：`osascript -l JavaScript` 开屏幕外的 WKWebView；`page::RULES`（WebKit 内容规则：先挡一切，再按主机逐条放开 localhost、127.0.0.1、[::1] 的 http(s) / ws(s)（主机后面只能跟端口再跟 `/`），和 data、blob、about）开页面前装上；`page::local_url` 认地址：自己拆主机和端口（`host_port`，`127.0.0.1:1@evil.com` 这类 userinfo 写法、反斜杠都拒），开发版拒 Pith 自己的页面（1430 端口）；预览窗、交付卡的 `url` 也过它。图经 `gateway::images::save` 存、随工具结果交给模型。
- **预览窗**（`preview.rs`，窗口 `preview`，权限 `capabilities/preview.json` 只有 `core:default`）：`preview_open` 建或换地址（`pith:preview`）；页面 `index.html?window=preview&u=`（`preview/Preview.tsx`）先调 `preview_guard`（`with_webview` 拿到 WKWebView，编 `preview::rules()` = `RULES` 加 `tauri:`、`ipc:`、`asset:`，装到 `userContentController`），装好才放 iframe；`preview_browser` 用 `/usr/bin/open` 开本机地址。交付卡 `kind = page` 带 `url`（`Delivery.url`）。
- **提示词库**（`prompts.rs`，表 `prompts`）：`prompt_list`、`prompt_save`、`prompt_update`、`prompt_delete`。前端 `Composer` 的 `/` 单子（命令后面一组、最后「存成提示词」）、`app/Palette.tsx`（一组「提示词」，名字和正文都搜；`PromptEdit` 改名、改、删）；⌘K 选了经 `pith:compose`（`{text}`）填进输入框。

## 命令行 `pith`（`decisions/0055`）

- 外面的 Agent（Claude Code……）在项目文件夹里查站主的知识库。代码在 `src-tauri/src/cli/`（`run(参数, Ctx)` 交回退出码和字，测试直接调），入口 `src/bin/pith.rs`；Cargo 里叫 `pith-cli`（App 的可执行文件已经叫 `pith`，`autobins = false`、`default-run = "pith"`），`scripts/install-cli.sh` 装成 `~/.local/bin/pith`：`pnpm app:install` 装完 App 跟着装正式版，`pnpm cli:install` 装调试版（读 `~/Pith Dev`）。数据目录照 `paths.rs`。
- **只读**：主库 `SQLITE_OPEN_READ_ONLY` + `mode=ro` + `query_only`，`search.db` 也 `mode=ro` 挂上；`search.db` 还没有知识库的索引（`kb_fts`、`kb_vecs`）就在内存里临时建一份。库的版本和命令对不上就停（旧库叫开一次新 Pith，新库叫重装）。WAL 的 `-shm` 是 SQLite 读的时候要的，别的文件一个不碰（测试比修改时间和摘要）。不带密钥、不联网、不花钱：本机模型 `LocalModels::passive()`，服务开着才用，不替它启动。
- **认项目**：从当前文件夹往上找 `.pith/project.json`；找不到拿真路径对每个项目的主文件夹和挂的文件夹（最长的那个）。不在项目里：一句话、退出码 2；用法错 64。**范围**只是项目引用的、还在的库：`find`（`kb::retrieve::search`，空范围不查）、`read`（`P` 和 `M` 都先查在不在范围里）、`file`、`cite`、对照译文都一样；空的什么都查不到、说去「设置 › 项目」勾。
- `kb file`：种进来的本机文件和文献库的 PDF 用 `cp -c` 克隆进 `materials/M<号>-<原名>`（克隆完去掉只读），一样的再拿一次是同一份；没有原件的写 `M<号>-<标题>.md`（每段带 `[P123]`）。只交回相对路径。`lib cite`：`word::csl::items_csl`；`--format text` 是简单的一行（作者. 年. 题名. 出处.），排版引擎在前端，命令行用不了。
- 用法只有一份：`src-tauri/defaults/skills/pith/SKILL.md`（编进 `cli::SKILL`）。

## 技能和 ASK 卡（`decisions/0047`、`0055`）

- **插件是文件夹**：`src-tauri/defaults/plugins/<名字>/.claude-plugin/plugin.json`（照 Claude Code 的格式，多一节 `pith`：中文名、图标（`icon` 就是插件名，方案 `pith` 的 `marks/plugins/<名字>`，测试核对得上）、必带不必带、哪些工具或哪个引擎、斜杠命令、「先问」、流程图 `flow`），技能在 `skills/<名字>/SKILL.md`，`plugins.rs` 编进 App（`include_str!`）。十个：`basic`、`kb`、`library`、`web`、`project`、`pdf`、`files`、`word`、`excel`、`research`（深度调研，见那一节）。`TOOLS` 里每个工具的 `plugin` 就是这些英文名，引擎的分组经 `plugins::of_engine`；给模型看的是中文名。必带的三个（`basic`、`kb`、`project`）以外能关（见「Agent 说明书、预设怎么挑」的「插件开关」）。
- **流程图**（`pith.flow`，`plugins::FlowNode`）：手写节点，三种：`{"step": "小标题", "skill"?: "技能"}`（指这个插件某个 `SKILL.md` 里的一个小标题，`skill` 不写是第一个技能）、`{"branch": "字", "yes": [...], "no": [...]}`（两支，走完在后面汇合）、`{"back": "小标题"}`（只能在一支的最后，回到图里那一步，这一支不汇合）。`plugins::flow_problems` 核：首尾是步骤、`back` 指的在图里、每个步骤的小标题在技能里真有（改了技能忘了改图测试挂）。现在只有「调查」有：问 拆 找 读 写 审 →「要改」是就回到写、否就留（照 `survey/SKILL.md`：写出第一版再派「审」，改了出下一版）。前端 `flowLayout.ts` 摆（从左往右，「否」接着走、「是」抬到上面一道，回头的弧拱回那一步的头顶），`PluginFlow.tsx` 画 SVG，线照顺序一段段长出来，减弱动态效果时直接画好；点一步展开技能里那一节（`sectionOf`）。
- **技能**：三处——自带插件的（名字 `插件:技能`，现在有 `project:write-skill`、`research:survey`）、站主的 `数据目录/skills/chat/<名字>/SKILL.md`、项目里的 `skills/`、`.claude/skills/`、`.agents/skills/`（`project/skills.rs`）。读的时候：一份最多 64 KB、一处最多 200 个；软链接指到同一份只算一次；项目的真实路径不在主文件夹里的不认；站主和项目的技能名不许带 `:`（`插件:名字` 只给自带的）。名录（名字 + 一句话，顺序固定，最多 100 个、16 KB）进系统提示：自带和站主的在第一块（工具箱有 `load_skill` 才放），项目的单列一段、接在项目层后面，标明是项目里的文件（一句话最多 200 字）；`load_skill` 读全文（子代理没有）。站主在输入框打 `/名字`，这一句前面加上那份技能（`chat::body::you_body`）。同名的项目的盖过站主的（名录里只出项目那一份）。站主的技能（全部类别）进整库导出、恢复时不覆盖已有的，旧导出平铺的照下一条的规则分进类别；每天的备份只备数据库，不含它们。
- **站主的技能按类别分文件夹**（`plugins::CLASSES`）：`数据目录/skills/chat/` 对话用（格式宽，只取 `name`、`description`、`title`、`icon`（通用的十六枚之一，`plugins::SYMBOLS`，认不得的当没写）），`skills/concept/` 概念研究（格式严：`name` 等于文件夹名，要 `title`、`version`、`entries`、`steps`；设置 › 概念研究的「在访达里显示」开这里）。各读各的，互不列对方的；以后的学术研究、WonderLab 各加一类。启动时（开库之后）`plugins::sort_skills` 把平铺在 `skills/<名字>/` 的旧技能分进去：概念研究读得出来的、或开头写了 `steps` 的进 `concept`，别的进 `chat`；整个文件夹 `rename`（软链接搬链接本身），目标已有的留在原处，跑几次都一样。
- **提议写技能**：`propose_skill`（项目插件，只在项目里）整理名字（小写、`-`）和正文、查像不像密钥（改写自 Peck 的 `skill_propose.rs`），只交回一张卡（`body.skill`）。站主点「存」（`chat_skill_save`）才写 `skills/<名字>/SKILL.md`（三处里已经有同名的就换那一份），写前再查一遍密钥、不跟着软链接写到外面。项目里还没有、站主的 `skills/chat/` 里已经有的名字，提的时候不出卡、存的时候不写，交回「和你自己的技能「x」同名，换个名字。」（`project::skills::clash`）。
- **ASK 卡**（`harness/ask.rs`）：`ask_user` 的参数照 Claude Code 的 AskUserQuestion（`questions[1–4]`：`question`、`header` ≤ 12 字、`multiSelect`、`options[2–4]` 带 `label`、`description`、可选 `preview`），旧的 `question + options` 照样认。一批工具照模型写的顺序跑（碰到会改东西的，先把前面攒的只读批跑完），ASK 卡一张张过闸门 `Env::ask(Gate)` → `Answered`（结果是「站主回答了：〈页签〉问题 → 答案」，同一回接着写）/ `Interrupted`（点停、退出：`waiting`，停在这次调用上，不把结果接回去）/ `Retired`（站主直接发了新消息：结果是「没回答」，同一批后面的卡记「没给站主」）/ `Unavailable`（测试、命令行）。一回（站主上一句以来）最多 5 次，问的不算打转。子代理没有 `ask_user`。
- **App 里的闸门**（`chat::env::ChatGate`）：先把这一回存成一条消息、卡片和这一批的结果存进 `chat_asks`，`LiveView.ask` 亮出卡片，每 80 毫秒看一次回答和停；等着时不发请求。答了（`chat_answer`）：正在等就把回答交给它；App 重开过、点过停的从库里的卡接着开一回（`resume_of`：历史 + 这一批的结果），写完并进同一条消息（`resumed`）。`chat_send` 先 `retire`：等着的卡记成没回答、补进 transcript；确认卡被收起时这一回跟着停。每张卡发出时 `stamp()` 一个随机号（`AskCard.id`），`chat_answer(uid, answer, card)` 和等着的或存着的那张核对（同一把锁里），对不上回「这张卡已经收起来了」（`CARD_GONE`）。卡存不下按 `Unavailable` 交回模型，不挂出去等。回答线程收尾靠 drop guard（`Leave`）加 `catch_unwind`，panic 也不把这段对话卡死。
- 用到 ASK 卡的：`/init`（一张卡问完名字、短名、类型、位置和这种类型要问的几句）、提议交接、引擎花钱前问（`AskCard::spend`，只有「允许 / 不要」，只在等着的这一回里问，不存进库；答「允许」带 `yes` 再调一次）。
- **界面**：`AskPanel` 替掉输入框（几题的有页签、最后一个「核对」；一题的没有「核对」：单选点了就交，多选在选项下提交；数字键、↑↓ ←→ ↵；「其他」、预览和记一句、「跳过，直接说」）；问过的在回答里留一行淡字（`AskedLine`），旧的问题卡照旧画。卡片出来、跑了一分钟以上的回答写完而窗口不在前面时，发系统通知（`tauri-plugin-notification`），点了回到那段对话。

## 引擎（agent-engine，`decisions/0053`）

- 所有引擎在一个公开仓库 `../agent-engine`（MIT，一个版本号、一个 tag）。**程序自己调的**（阅读器的查找和导出、入库读 PDF、抓取和取正文、知识库读文字文件、下载到的表格取正文、知识库切表格、概念研究的 Mathpix）照旧编译进来：`src-tauri/Cargo.toml` 钉 `engine-core`、`engine-pdf`（`pdfium`、`fake`；测试另开 `samples`）、`engine-web`（`render`）、`engine-txt`、`engine-excel`，都是同一个 tag（现在 `v1.1.1`；`crates/concept-engine` 的 `engine-txt` 也钉它）。取回的表格取正文：`web/content.rs` 交给 `engine_excel::Book::text`（XLSX、XLS、CSV、TSV；格子是显示的样子）；种进知识库的表格见「网址和本机文件进知识库」的「表格」。
- **模型用的工具**走装好的 `engine` 命令（`~/.local/bin/engine`，`agent-engine/scripts/install.sh`）：`engines.rs` 第一次用到时跑 `engine version`、`engine tools` 读清单（读成了这次启动就用这一份；没读成不记死，过 10 秒再试），挑出**不改文件、不出新文件**的（`effects.writes = none`；出新文件的见「项目工具」：1.1.0 起有 `excel_edit`、`excel_create`、`excel_format`、`excel_sheet`、`excel_chart`，和 `pdf_*`、`word_*` 的写工具一样只在项目里的主对话给）；网页引擎不给（「联网」插件自己的 `web_*` 存快照、编段落号）；花钱的只给 Pith 会算钱的 `pdf_mathpix`（过月上限），只在正式版给，引擎以后出的别的花钱工具先不给。和固定工具重名的让给固定的。清单里 Pith 读不懂的工具、和清单对不上的覆盖，只丢那一个。按引擎分组成插件（PDF、文件、Word、表格），排在固定的工具后面，顺序照清单。重装 `engine` 出了新工具，重开 Pith 就有，Pith 不用改。
- **调用**：`engine call <工具> @参数 --json --context -`（`engine-core::runtime`），context 交 App 名、允许读的文件（模型写的 `PDF-12`、`FILE-3` 由 `engines::resolve` 换成真路径，只放这几个）、Mathpix 的密钥（只在 `pdf_mathpix` 时）、账本（正式版共用的、开发版不记、测试在数据目录）、Pith 的覆盖（说明里怎么写 file、`pdf_read` 的默认和上限）。附件放在每次调用自己的临时文件夹：页图存成 `chat-images/` 里的文件，文字附件接在结果后面；结果里的真路径换回编号。停止按钮先 SIGTERM，几秒后强行结束；一次调用最长 10 分钟。问版本、读清单 15 秒没回应就放弃。
- `engine` 没装、比 `MIN_VERSION` 旧、清单读不出：对话里没有引擎工具，系统提示和工具结果里也不提它们（`engines::has`）；装好以后下一句话就有；「设置 › API 接口」最下面一行 engine 的圆点和版本，没装时给安装命令。
- `kb_search` 命中 PDF 的段落自动附的页图是程序自己画的（`pdf::tools::page_image`，不走命令）。
- 测试：`Toolbox::main()` 在测试里用编进来的 engine-pdf、engine-txt 的清单（`engines::built_in_manifest`），不看装没装；真调引擎的几个要装好的 `engine`（`testing.md`「一条命令」）。

## 知识库检索（`decisions/0038`）

```
种进来 / 改正文 / 重新解析书 ─▶ kb::passages::sync：切段落块（书一段一块：段落号、页码、章；同一位置留原来的 id）─▶ search.kb_fts（按词）
   └▶ kb::index::start（后台）：缺向量的块 → 本机向量模型（书以前算过的直接抄）→ search.kb_vecs ─▶ 原著和译本都齐了：kb::align 用相似度重新对齐
kb_search（工具）─▶ kb::retrieve：问题的向量 → 最像的 40 块 + 按词 24 块 → 译本那边映射回原著、并成一条 → 本机重排 → 前几段（带 [P123]、出处、对照）
kb_read（工具）─▶ kb::read：上下文 / 整章（主对话约 9000 token，再长交给 delegate 的 chapter，子代理拿到整章原文）/ 目录 / 对照译文
回答 ─▶ kb::cite：[P123] → [1]、页边注（原文、段落号、页码、对照、知识库里这一段、文献库）
```

- 范围：这段对话勾的知识库，没勾是全部。本机模型用不了或者还没有向量时只按词，重排用不了按向量排，都给模型一句说明。
- 启动时（和整库恢复后）`kb::on_startup`：家补进 `kb_members`、第一次（`kb.v11`）并重复、书迁进「暂存箱」（放进别的库就从暂存箱拿出来，`0041`）、没切块的切一遍，按词索引对上主库。
- 面板读原文：`kb_read` 命令给一章的块、读到的那一段、对照（块 id → 对面的文字）。设置 › 知识库与检索：`kb_index_status` / `kb_index_start`。

## 网址和本机文件进知识库（`decisions/0044`）

```
种进来 › 本机文件…（kb_plant_files）─▶ kb::files::read（锁外面）：按扩展名认格式 ─▶ engine-txt（txt、Markdown、RTF、字幕）/ engine-web 取正文（存下的 .html）/ docx-engine（Word；.doc 先 textutil 转 .docx）/ engine-excel（表格，kb::tables）
   ─▶ 单元 → engine-txt 切块（标题单独一块，正文每块 ≤ 600 字）、网页一段一块；每块记引擎的编号（anchor）和 Pith 写法的位置（loc）
   ─▶ 存一份（数据目录/kb/files/，按 SHA-256、只读）─▶ kb::files::plant（锁里、一个事务）：kb_files + 材料（source_kind = file）+ passages::write
种进来 › 网址…（kb_plant_url）─▶ web::fetch（engine-web，脚本页渲染，本机没取到让 Tavily、Claude 取）─▶ web_pages ─▶ kb::store::plant_web（网页快照材料）
```

- **再种一次**：同一条路径（文件改过了）更新同一份材料；同样的内容（哪条路径都一样）就是那一份，放进这个库；同一个网址（种过的、对话里存过的）重抓、同一份材料指向新的一版。块按编号对回（`passages::write`：块都有 `anchor` 时按它对，不然按位置），没改的块 id 不变、引用照旧对得上。
- **表格**（2.0.3，`kb::tables`）：CSV、TSV、XLSX / XLSM、XLS、XLSB、ODS 交 engine-excel（`Book::outline` + `Book::read` 每次 1000 行流式读，编码、分隔符、格子显示的样子都是引擎的）。每张有内容的表一个标题块（表名；CSV 没有），下面每块是连着的几行写成 Markdown 表格：第一列「行」是物理行号（隐藏的行标「隐藏」），表头每格「列字母 列名」（引擎猜的表头行；没有就只写列字母），表头上面的大标题行单独一块；一块最多 40 行、格子的字约 900，一行再长也整行一块、格子不截，这一块全空的列不写；合并范围里每格写左上角的字；图表页、空表跳过。位置 `表名 · 第 2–41 行`（CSV 只写行），编号 `表名!起始行`（再种按它对回）。一份最多 20000 行、1000 块，超了收前面的，副标题写「前 N / M 行」（`kb_files.meta.kept`、`rows`）。格子里的换行压成空格、`|` 换成「｜」。知识库面板里整块是 Markdown 表格的画成表格（`.reply-table`）。
- **以前的材料照旧**：`kb_materials.chunking` 是 0 的（早先种的笔记、回答、报告）照旧按空行切；新种的、改了正文的（`chunking = 1`）用 engine-txt 当 Markdown 切。本机文件的块只由种进来写，启动时的补切、改标题都不碰。
- **引用和面板**：`retrieve::locator` 先写 `loc`；页边注「知识库里这一段」到面板那一段、「打开原文件」（`kb_open_file`：原来的路径还在开原来的，不在了开存进来的那一份）、存下的网页有原网址时「打开网页」（`Material.url`）。
- **给模型的「文件」「Word」两组**：走 `engine` 命令（见「引擎」）。文件写 `FILE-3`（`kb_files.id`），`kb_search`、`kb_read` 列材料时写着；只放行知识库里引擎读得了的格式（`Format::engine`：文字、EPUB、Word、PDF、表格（`excel_*`；CSV 存进来的那一份表名是摘要，模型读时 `sheet` 不写）；存下的网页用 `kb_read`）。子代理也有。
- 存下的网页认出原来的网址靠 engine-web 的 `Article::page_url`（`saved from url`、`canonical`、`og:url`）；网页记 `listing`，对话里取回列表页时告诉模型没合并下一页。
- **书和图**：EPUB 先解析成书（`concept::commands::parse_epub` → `save_text_in`；再种一次 `concept::reparse::apply_in`；「导入前」备份在 `folders::plant_one` 里、事务外面做，`VACUUM INTO` 不能在事务里跑），材料是全文、来源是那份书，块从书来。图片是第十一种材料「图片」（`kb::images`：`usable` 认格式、HEIC 用 sips 转 JPEG，`ocr` 拼成一页 PDF 交 engine-pdf 识别），识别出的字按行切块。材料里的图记在 `kb_images`（EPUB 的插图按字对上那一段，Markdown 里插的本机图按块的编号），种网址时整页的图下好（`web::fetch_images_up_to`，最多 24 张）。界面按编号取（`rl-file://localhost/kb-image/<id>`；`convertFileSrc` 会把斜杠编成 `%2F`，协议先解码再认，`protocol::locate_any`），面板读原文和页边注都显示；`kb_search` 交回命中的块后面的图（`KbFound.pictures`），能看图的模型和 PDF 页图合起来最多 8 张（`chat::env::PAGE_IMAGES`）。
- **概念研究读 EPUB**：concept-engine 的 `epub_engine` 把 engine-txt 读出的单元拼回 `epub::Book`，`text.rs` 照旧。

## 文件夹、本机 PDF、导入文献库（`decisions/0044`）

```
种进来 › 文件夹…（kb_folder_scan）─▶ kb::folders::scan：走一遍（跳过隐藏、.git、node_modules、软件包、替身、不认得、太大、空的，写明为什么），
   按路径和种进来时记的大小、修改时间分「新的 / 改过的 / 没改的」，记过的路径原文件不在了的列出来（不读内容、不改库）
清单里「种进」（kb_folder_plant）─▶ kb::folders::plant_all：「导入前」备份、记下文件夹（kb_folders）─▶ 一份一份 plant_one（= 种本机文件）
   每份报一次进度（kb-folder-progress 事件），kb_folder_stop 种完手上这一份就停 ─▶ mark_missing（kb_files.missing_at）
本机 PDF ─▶ kb::files（存一份，材料「全文」，0 块）─▶ pdf::index 后台读（kb_files 里的 PDF 先读；扫描页本机识别，识别的行存 pdftext.ocr_lines）
   ─▶ kb::pdf::on_pdf_ready：按页切块（没有附件号），一大半页是识别的改「扫描件」
卡片多选 / 面板「导入文献库」（kb_to_library）─▶ kb::to_library：本机 PDF（同内容的附件 / 同 DOI 的条目 / DOI + 自动补全 / 模型读第一页 / PDF 属性）
   → 条目 + 附件 → 材料换成那个附件；网页文献页（引擎的 paper）→ 条目，有 PDF 网址取回、种进知识库
```

- **同一份怎么认**：路径记的是真实路径（`canonicalize`，`/var` 和 `/private/var` 这类）。同样的内容在另一条路径记一行指回那一份（`meta.alias`），再导文件夹时认得出是「没改」。和文献库里某份 PDF 内容一样：种的就是那个附件的材料（`kb_files.attachment_id` 记着）。
- **本机 PDF 只看**：阅读器用 `kb_file_reader`（只读的 `ReaderDoc`）、`rl-file://localhost/kb-file/<id>`、`kb_file_find`、`kb_file_pdf_annotations`，不存阅读位置、不能标注和整理；引用点开 `readFile(文件, 页, 段落)`（`useRead`）。模型用 `FILE-3` 读（`pdf_read` 这一组认，`retrieve::pdf_at_of` 在检索结果里写「FILE-3 物理第 5 页」）。
- **扫描页亮段**：扫描页的块是整块识别出的字（两栏交错、页眉夹着），按整句查找对不上，所以拿这一页识别出的行（存下的，没有就现识别一次存下），去掉空白以后落在这一块里的行亮框。短行另有条件（四个字以下的要挨着算上的行，16 字以下的要前后两行里有算上的行），块的开头、结尾各取八个字认从一行中间开始、结束的行（`kb::pdf::ocr_hits`）。
- **不碰 Tauri 的入口**（验收直接调）：`kb::commands::plant_url_with`（种网址）、`to_library_with`（导入文献库，模型和取 PDF 的工具包由调用的人交进来）；命令只包一层（发事件、排补全、叫醒后台）。
- **导入文献库**：条目 `source = kb`；信息「从哪来」交回界面（模型读第一页花的钱也交回、记进用量）。有 DOI、打开了自动补全的排进联网补全队列（`enqueue_lookups`）。
- 引擎在文字层不全的页后面提示用 `pdf_ocr`：Pith 也给模型这个工具（本机识别、免费，子代理也有）。碎成一两个字一行的文字层（Notion 导出的 PDF）：开着 `pdfium` 时取字换成 PDFium 的整行；PDFium 也碎时当扫描页（`NoText(Fragmented)`），照扫描页识别。

## PDF（engine-pdf，`decisions/0042`）

- **一处接线**：`src-tauri/src/pdf/`。`pdf::pages` 读整份（先取每页文字层，再把没字的页按顺序在本机 Vision 识别，有上限、能停）；`pdf::fetched_text` 给下载、取回的 PDF（最多现场识别 40 页扫描页，页和页之间放换页符 `\f`）；`pdf::mathpix` 是 Mathpix（报价、上传、等、下载、删副本、记账都在引擎）。页码一律是物理页码（从 1 起），页标签另给。引擎的 `Document` 不跨线程。
- **谁用**：`web::content`（对话的 `web_fetch`、概念研究的「查文献库」都经它）；联网取回的 PDF 按换页符分页切块，`web_blocks.page` 记页码，给模型看时换页说「（第 3 页）」，页边注写「第 3 页」；概念研究解析 PDF（Mathpix 或本机）。
- **PDFium**：engine-pdf 开 `pdfium`（补连字、中文框），静态库由 `scripts/pdfium.sh` 从 agent-engine 的 `local/pdf/pdfium/` APFS 克隆到 `src-tauri/vendor/pdfium/`（不进 Git），`.cargo/config.toml` 的 `PDFIUM_STATIC_LIB_PATH` 指过去；`pnpm check`、`app:dev`、`app:build`、`app:install` 先跑它。
- **文献库的 PDF 都能搜**：`pdf::store` 把每份 PDF 每页的字按文件的 SHA-256 存在 `数据目录/pdf-text.db`（以 `pdftext` 名 ATTACH 到主连接；派生但识别贵：不进备份、和 `search.db` 分开，表变了改 `VERSION` 整个重读；表见 `schema.md`）。`pdf::index` 起一条后台线程（`pith-pdf-index`），一份一份、一页一页读文献库里不在回收站的 PDF（文字页直接取，扫描页本机识别），读一页存一页，关了 App 再开从下一页接着读；没得读就每分钟看一次。暂停记在设置 `pdf.index.paused`。按词的索引 `search.pdf_fts(body)`（rowid = `pdftext.pages.id`，分词同文献库），`search.db` 重建了就从 `pdf-text.db` 重建它。
- **文献库搜索**：`library::items_list` 把 PDF 里命中的页并进来（`ListRow.pdf_hit`：附件、物理页、页标签、那一页里的一句、一共几页），只在 PDF 里命中的排在标题、作者命中的后面；列表行下面一行「第 47 页 · …」点开阅读器到那一页（`Reader` 的 `page`、`ReadContext(id, page)`）。设置 › 知识库与检索「文献库的 PDF」看读到哪、暂停（`pdf_index_status`、`pdf_index_pause`）。
- **对话里的 PDF 工具**（走 `engine` 命令，见「引擎」）：给模型 `pdf_info`、`pdf_read`、`pdf_render`、`pdf_find`、`pdf_outline`、`pdf_annotations`、`pdf_mathpix_quote`、`pdf_mathpix`（插件组「PDF」；说明和参数从引擎的清单来，按工具名覆盖：`pdf_read` 默认不附页图、要时一次最多 8 张（`engines::MAX_IMAGES`）、默认本机识别；别的都关掉）。文件写 `PDF-12`（附件号），只放行文献库里的 PDF；`library_search` 列出每条的 PDF 编号和 PDF 里命中的页，`library_item` 列出 PDF。Mathpix 先查月上限，引擎说要问的用 ASK 卡问（`AskCard::spend`，见「技能和 ASK 卡」）；密钥真要识别时才读。子代理有只读的几个，没有 `pdf_mathpix`。概念研究「查文献库」读后台已经存下的字（含扫描页）。
- **PDF 进知识库**：`kb::pdf`。文献库的 PDF「种进知识库」是一份材料（`source_kind = attachment`、`source_ref` = 附件 id；一大半页是本机识别的算「扫描件」，别的是「全文」）：文献库详情里附件旁边「种进知识库」、右键集合或选中的文献「种进知识库…」（集合是种的时候有的 PDF，一次性的）、知识库「种进来」的「文献库的 PDF」一组（`kb_plant_pdfs`、`kb_candidates`）。块从 `pdf-text.db` 切：PDF 的字一行一行，先按短行认段、行接起来（西文行尾连字符去掉），再照别的材料并短拆长，**块不跨页**，记附件、物理页码（`passages.pdf_page`）、页标签（`page`）。章是 PDF 目录（`pdftext.outlines`，后台读时存）的第一层，没有目录 40 页以内一整份、再长每 20 页一章。后台还没读完的先种着（0 块），种进来的后台先读，读完了切块、补向量（`kb::pdf::on_pdf_ready`）。引用 `[P123]` 的页边注带附件和物理页码，「在阅读器里打开」跳到那一页；`kb_passage_marks` 在那一页上用引擎的 `find` 找这一段的字（整段，找不到就开头、结尾各一句）交回框，阅读器亮出来。`kb_search` 给模型的每段写「PDF-12 物理第 5 页」。
- **页图给能看图的模型**：`gateway::images`。工具结果（`Part::ToolResult.images`）带页图，图存成文件（`数据目录/chat-images/<sha256>.jpg`，对话里只记 SHA-256，下一回 `hydrate` 读回来、没了就换成一句说明）；一次请求最多带最近的 16 张；看不了图的模型（DeepSeek，`ModelSpec::vision`）没有 `pdf_render`、`pdf_read` 没有图的参数，对话里有图也去掉。三家的编码：Anthropic 的 `tool_result.content` 是几块（文字、说明、图），OpenAI 的 `function_call_output.output` 是几项（`input_text`、`input_image`），Gemini 在 `functionResponse` 后面跟说明和 `inlineData`。什么时候给图：模型要时（`pdf_render` 一页，`pdf_read` 加 `images` 一次最多 8 张），加上 `kb_search` 命中文献库 PDF 的段落自动附那几页（一次最多 8 张，`chat::env::PAGE_IMAGES`）。
- **阅读器**（`src/reader/`，用阅读器套件）：`EditorViewer` 看 PDF，`AppMarks` 把库里的标注画在页上；画标注的工具画完交回草稿（不写文件），Pith 存进库再交回去画（`marks.ts` 两边换）。七种标注：高亮、下划线、删除线、便签、文本框、手绘、形状；PDF 文件自带的标注由 PDF.js 自己画，列表里只读。查找走 `reader_find`（engine-pdf 的 `find`；新的一次停掉上一次）。引用点开（`read(附件, 页, 段落)`）用 `kb_passage_marks` 的框亮出来。「导出带标注的 PDF」（`annotations_export`）：库里的标注换成引擎的 `Plan.add`、`edit::apply` 另存到站主选的地方；原文件不动，有密码的要先去掉密码。
- **整理页面、表单、签名、密码**（阅读器「⋯」里）：改出来的另存成**同一条文献下的新附件**（`reader_save_copy`，`reader::copy`），原附件和它的标注不动；库里的标注复制一份跟着页走（`page_map`：删掉的页上的不带，复制的页每份都带），标签、独立附件的集合也带上，新附件后台读字。有表单的调了页序引擎要先烧平，Rust 自动烧平、提示站主。签名存在 `signatures` 表里能再用。设密码另存到站主选的地方（`reader_lock_export`，不进文献库）。有密码的 PDF 打开时问密码，只在这次打开时记在内存里、每次调用交给 Rust（`Zeroizing`）；有密码的只能「去掉密码」另存一份，整理、签名、导出等先去掉密码。
- **Mathpix 的钱**：月上限照 Pith（`Meter::check`），要不要问照引擎（概念研究的确认框每次都问，更严）。引擎记进共用账本 `~/Library/Application Support/engine-pdf/mathpix-ledger.jsonl`（App 名：正式版「Pith」，开发版、测试、指定了数据目录的「Pith（测试）」；`cargo test` 记在数据目录的 `engine-ledger/`）；`agent::usage::Ledger::all` 把 Pith 自己名字的行读进来（用途「PDF 识别」），用量圈、月上限照算，Pith 不另记。概念研究的模拟模式用引擎的 `FakeTransport::echo()`；对话里的 `pdf_mathpix` 只在正式版给（开发版、测试没有）。

## 联网（`decisions/0004`、`0012`、`0039`、`0044`）

```
web_search（工具）─▶ 这一回模型所在接口自带的搜索（另一次便宜的调用）/「联网搜索」那一格的预设 / Tavily / 借别的接口 ─▶ 标题、网站、网址、摘要
web_fetch、web_find（工具）─▶ engine-web 本机取（没取到：Tavily、Claude 网页抓取）─▶ 快照（数据目录/web/）─▶ web_pages + web_blocks ─▶ 带 [W12] 的正文，约 6000 token 一次
回答 ─▶ kb::cite：[W12] 和 [P123] 一起编号；页边注「打开网页」「存进知识库」（kb_save_web：web 材料，块就是那一页的块）
```

- 只在 Rust 里联网，界面不直接发请求。做法以 `web/mod.rs` 开头为准。
- **搜**（`0051`）：对话的模型所在的接口有自带搜索就用它（Claude、OpenAI、Google（API Key 和 Vertex）、Meta 和阿里云的 Responses 网页搜索、阶跃、Kimi、OpenRouter 的 web 插件），发搜索的是这个接口上最便宜的预设；没有自带的（DeepSeek）用「联网搜索」那一格的预设；再不行用 Tavily（engine-web）；都没有就借别的接口的，并说一声。搜到的网址记进这段对话「出现过的网址」。
- **取回、找**：engine-web 的 `web_fetch`、`web_find`。只取这段对话里出现过的网址（站主说过的、搜到的、读过的网页里的），守 robots.txt；只认 http(s)、不取本机和内网、跳转自己跟、每一跳都查、同一站点间隔 1.5 秒（`net.rs`）；App 一份 15 分钟的缓存；脚本页在本机用 WebKit 渲染；分了几页的文章合成一篇。本机没取到：有 Tavily 的密钥先让 Tavily 取，再让 Claude 抓（`0023`）。Pith 存快照、每段的编号和位置、文中的图；文中的图模型读到那几段时才下载（一次最多 `IMAGES_PER_READ` 张）。
- **账**：自带搜索、Claude 网页抓取记 `chat_web`，带对话 uid；Tavily 记在 engine-web 的共用账本。发之前按最坏情况查月上限。开发版、测试、`?mock` 用模拟的搜索和合成的网页。
- **联网补全**（`metadata::net`：DOI 走 doi.org、ISBN 走 Open Library、arXiv 号走 arXiv 的 Atom 接口；没有标识时按题名搜 Crossref（入库、补全））：发出去的只有标识和题名，联系邮箱只放在发往 doi.org、Crossref 的请求里。没打开时 Rust 拒绝联网。导入完成、改了 DOI / ISBN 后，命令层把文献放进 `AppState.lookups` 队列，后台线程一次一条地查：读库（拿锁）→ 联网（不拿锁）→ 写库（拿锁）并更新搜索索引。
- 别的：模型都经网关（见「模型网关」）；Mathpix 上传前确认页数和费用、用完删除；本机模型只连 `127.0.0.1:8081` / `8082`，不出这台电脑。

## 本机模型与语义检索

- **本机模型**（`src-tauri/src/local/`）：用户的 `~/Documents/LLM`（和柚儿园共用）里的向量模型（8081，`/v1/embeddings`）和重排模型（8082，`/v1/rerank`）。Pith 只读清单 `config/models.json`（每类用第一个）、只经 `scripts/llmctl.sh` 启停，不改那个文件夹。用到时才启动（`ensure`：先看 `/health`，没开就 `start <key> --by pith`，最多等 45 秒）；只停自己启动的（`status` 里有 `By: pith`）：闲置 15 分钟停，退出 Pith 时停。只连 `127.0.0.1`，不走代理，不花钱。三种模式：`Real`、`Mock`（测试和 `PITH_LOCAL_MODELS=mock`：按字散列的 256 维向量）、`Off`（找不到文件夹或 `PITH_LOCAL_MODELS=off`）。`PITH_LLM_DIR` 可以另指位置。`AppState.local` 拿着它。
- **全书对齐**（`concept-engine/src/align.rs`）：章内动态规划的单调对齐（1-1、1-2、2-1、1-3、3-1、落空），代价看长度比、两边都有的数字和拉丁字母词；原著和译本在知识库里的段落块都有向量时加上相似度重新对齐（`kb::align`，记下模型；真书上的比较在 `0038`），没有向量时只用长度和锚点。每章记怎么对上的（`exact` / `fitted` / `none`）和置信度，低的在页面上标「对齐存疑」。存 `concept_aligned_pairs`（主键三列，能存一对多）。页码不一直往下带：离上一个页码标记超过约两页的字当没有页码（`STALE_PAGE`，`0040`）。解析的规则变了，已存的文本要「重新解析」才用上（知识库里那份跟着重抄）。
- **向量是派生数据**：`search.concept_vecs(para_id, model, sig, vec)`，在 `search.db`。按模型的 key 分开存；`sig` 是段落文字的散列，段落换了就重新算。归一化的 f32 小端连起来存，检索时整本书扫一遍算点积（一本书几千段，几十毫秒）。
- **建索引**在后台线程（`concept::semantic`，命令 `concept_index_start`，事件 `concept-index`），一批 16 段，读库和写库各拿一次锁、联本机服务时不拿锁（两本书九千多段约 6 分钟）。
- **「问这本书」**（`concept_ask_search`）：检索同「知识库检索」（向量 + 按词 → 重排、退路也一样），特有的：只给正文段（旁注、注释算到它挂的正文段，编者的导读不要）；中文问题、有对齐的中译时重排比的是中译。「追踪概念」只按词（要的就是这个词出现在哪）。
- **反方读长文**（`concept-engine/src/excerpt.rs`）：来源超过 1.2 万字时切成约 900 字的块，按和目标卡片、检索词的字面重合取前 40 块，本机重排模型按意思再排（`Shelf::relevance`），开头一块总带上，装满 1.2 万字，按原文顺序排回去，中间写「……（中间略）……」。发给模型的是片段，核对引文照旧用全文。
- 向量和重排只决定「给人和模型看哪些段落」，原文引用照旧由确定的逐字核对把关。

## 恢复的流程（`decisions/0013`）

1. 准备（不占锁）：来源（备份 / 导出）→ 临时库 → 检查、核对 → 升到最新版本。
2. 替换（在锁里）：停下联网补全、库「代号」加一、清空文献库的撤销记录、清空入库的运行状态（`Runtime::reset`）→「恢复前」备份 → 导出里的附件放进文件库 → backup API 整库复制进主库 → 重建搜索索引；盯着的文件夹从恢复的时刻起算（`watch::on_restore`，恢复前就在文件夹里的不再收），后台的活还标着在跑的改成没做完。从导出恢复的，之后放回站主的技能和 `data/` 里的原件（见「文献库撤销、整库导出的原件」）。
3. 主库打不开时：原文件挪进备份目录（「恢复前」），在新建的库上恢复，失败就挪回去。

## 文献库撤销、整库导出的原件（`decisions/0059`）

- **⌘Z / ⌘⇧Z**（`edit/undo.rs`，参考 Pomelo）：文献库里改数据的命令（`items_create` / `items_update` / `items_set_field` / `items_merge`、`attachments_rename`、`tags_*`、`collections_*` 里改的、`trash_move` / `trash_restore`）走 `edit/commands.rs` 的 `undoable`：在 SQLite session 里跑（rusqlite 的 `session` feature），changeset（连外键级联的）和动过的搜索文档压进 `AppState.history`，最多 100 步；净改动为空的不算一步。撤销放反面、重做再放一次，都关掉外键动作、任何冲突整步不做并清空这一摞（别处改过同一行：联网补全、永久删除、对话里改的）；放完前后各数一次 `foreign_key_check`，多出悬空行（没记下的写入挂在撤掉的行下面）也整步回滚、当冲突；放完照记下的文档更新 `search.db`。不记 `settings`、`metadata_lookups`、`reader_states`、`field_sources`、`import_queue`、`library_watch`（撤掉条目时先清掉挂在它下面的来源、队列里的条目号置空，再数悬空行）。永久删除、清空回收站、导入、加附件不记；整库恢复清空。只在这次打开期间。
- 前端 `LibraryScreen` 的 `useUndoKeys`：焦点在输入框、开着弹窗或 ⌘K 时不管（输入框照旧撤字）；撤了刷新全部查询，状态行写「撤销 · 加标签」。
- **整库导出带原件**（`transfer/stores.rs`）：数据目录里的 `kb/files`（知识库的本机文件和图）、`web`（网页快照）、`research/sources`、`concept/sources`（概念研究下载的原件和来源快照）、`chat-images`（对话里的图）原样抄进导出的 `data/`，`data/files.json` 记每份的 SHA-256 和大小；导出自检重算一遍，不对就删掉这次导出。恢复时放回数据目录：已经有的不换、哈希不对的不放、清单里的路径只认这五个文件夹里面（至少多一层，导出是外来的）；一份放不回去不中断，记进 `RestoreReport.data_files_bad`（前端 `dataFilesBad`，「N 个文件没放回」）。以前没有 `data/` 的导出照样恢复。
- **不跟着导出的**：`search.db`、`pdf-text.db`（派生，恢复后重建、后台重读）；`snapshots/`（项目的「撤销这一回」，只对这台机器上的项目文件夹有意义）；`runs/`（命令的长输出）；`backups/`、`exports/`；引擎账本（`engine-*` 的花销记录，在 `~/Library/Application Support`）；钥匙串里的密钥；项目文件夹本身（站主自己的文件夹，不在数据目录里）。

## 文献入库（`decisions/0070`）

```
拖进来 / ⌘V / 「入库文件…」（intake_add、intake_upload）、盯着的文件夹（每 20 秒）─▶ import_queue 一行一份
后台线程 pith-intake（import::intake，一次一步，每步写回 step / found / status）：
  recognize（PDF：大小、SHA-256、属性、前两页的字；文件名和属性里的 DOI / arXiv / ISBN 直接认，前两页字里的只当候选 found.pageIds）─▶ dedup（同一份文件跳过；标识撞上已有条目 → 补那一条、挂 PDF）
  ─▶ lookup（metadata.enabled 开着才查：arXiv → DOI；只有可信的题名时 Crossref 认 DOI；ISBN；候选的标识逐个单独查，查到的题名在前两页上才认）
  ─▶ model（题名、作者、年份还缺：「导入文献库」那一格的模型读第一页；过花钱的门槛进 needs_you）
  ─▶ write（题名 + 年份撞上已有的进 needs_you；建条目或补已有的、挂 PDF、标签）─▶ done
每步发 intake-changed；库里的条目变了再发 library-changed，叫醒 PDF 后台读字
```

- **代码**：`import/intake/`：`mod.rs`（队列、五步、列表、重试、收起）、`run.rs`（后台线程、`http_for`、启动时清暂存）、`card.rs`（「要你看」的卡和回答）、`merge.rs`（字段来源的先后、并进已有条目）。
- **不挡界面**：命令只写队列、叫醒线程；线程每步拿一次库锁、联网和读模型在锁外，拖进来的文件（暂存、往下走、读 bib）也在锁外读完再进队列；PDF 在锁外先复制进文件库，锁里只写行；整库恢复后（`epoch` 变了）这一步不写。一次打开第一次写库前备一份 `before-intake`（另开连接 `VACUUM INTO`，不拿库锁；自己留 3 份，不挤掉「导入前」的）。关 App 时 `Runtime::stop`，重开从存着的 `step` 接着来；拖进来暂存的（`数据目录/intake/`）启动时清掉没人用的。读一个文件崩了（`catch_unwind`）那一行记失败；同一行开始认了 3 次都没认完的记失败。
- **字段从哪来**（`field_sources`、`edit::By`）：每个字段只收比现在来源高或一样高的（站主 > 查到的 = 导入的 > 模型 > PDF 属性），站主改的（界面上的 `items_update`、`items_set_field`）谁都不换，站主清空的也留一行 `user`（值空），谁都不再填；换类型记 `itemType` 的来源；并进已有条目时站主在那一条上清空过的不补，补进来的字段带着来源；第一次从 BibTeX / RIS 建的，记录里有的照记录、查到的只补没有的；回头补的（断网后）只填空的，条目在那之前被删了就不再建。对话里 `library_update` 改的记 `model`（`detail = agent`）。
- **断网**：查不成的先往下走、用手里有的入库（`completing`、`next_try` 按 1、5、15、60 分钟退避），到时回头查、只填空的，回头补完还缺题名、作者、年份的去 model 那一步；连着失败 10 次（别的错 3 次）算了。「写」不等 `next_try`。
- **要你看**：重复（卡上每条已有的一项，勾了并进、不勾另起一条）、花钱（一项「读第一页」带报价）用改库卡的样子（`ChangePanel`）；认不出题名是普通问题卡（写一个题名，或「就用文件名」）。要并进的条目已经不在（回收站、删了），重比一遍：还撞上的再问，没有就另起一条。
- **盯文件夹**（`import/watch.rs`）：不加监听依赖、不起常驻进程，开着时后台线程轮询第一层；只收 `.pdf`，跳过隐藏的、下到一半的、加进来以前就有的；大小和修改时间连着两次一样、修改时间过了 5 秒才收；同一个文件收过不再收（路径加建立时间 `found.born` 认；取不到建立时间的按路径、大小、修改时间；后来存了标注、大小变了也不收；失败的除外；删了再放一份同名的新文件照收）。只读，不改名、不挪、不删。
- **不收的地方**（`intake::forbidden`，软链接解开再判）：`roots::off_limits`（`~/Zotero`、`~/Pith`、`~/Pith Dev`）和现在的数据目录；挪了地方的按里面的东西认（往上哪一层有 `zotero.sqlite` 的是 Zotero，有 `library.db` 加 `attachments/` 的是 Pith）。拖进来的文件夹往下走每一层都过一遍；前端 `src/library/intake.ts` 的 `dataDirOf` 照同样的标志整棵跳过（另认 Zotero 附件的全文索引文件、Pith 文件库里 64 位 sha 名字的文件）。这些地方不让收、不让盯。
- **补全**（工具 `library_complete`，`import/complete.rs` 算提议、`chat::changes` 出卡和做）：缺的核心字段联网查来补，和第一页对不上的题名、年份换成查到的（查到的那个在第一页上才换），刊名缩写换全称，作者名照规矩改写法（全大写、两半都像人名的「姓, 名」一栏、分开写的单个字母补点）；题名只来自文件（文件名、贴的标识、PDF 属性）时换成查到的；站主改过的不提；不调模型。每项带来源（`lookup:<哪家>`、`pdf`、`rule`），做了照它记 `field_sources`（`rule` 记 `import`）。不给条目号是最近入库的那一批；没有能补的时候交回查了哪几条、各查没查到（`complete::nothing_to_add`；点了停的说「停了，查了前 N 条」，没联网又没有 PDF 的照实说）。一次补全里断了网就不再联网；对话里点停在两条之间停。

## 导入的流程（`decisions/0009`）

1. 预览：读来源、数数量、列缺失文件与可能重复，不写库。
2. 导入：`before-import` 备份 → 附件复制进文件库（记下新写的文件）→ 一个事务写入 → 写入核对（来源 ↔ 库，逐类逐条）→ 写 `import_runs` → 提交。
3. 任一步失败：事务回滚，删掉这次新复制的文件，界面显示原因；导入前备份保留。

## Word 引文（`decisions/0006`–`0008`、`0015`–`0017`）

从这里到「概念研究」（「深度调研」除外）是 2.0.0 以前的流程，还没改成插件和技能。共用的：模型经网关发各自那一格的预设（`gateway::port`），只有正式版用真接口和钥匙串；要花钱的先估价、站主确认后再发，和对话查同一个月上限、记同一本账（`agent::usage`，`数据目录/agent/usage.jsonl`）；模型的输出只是数据，结构由 JSON Schema 和 Rust 的反序列化定死，内容逐项核对后才用。

```
Word「Pith」选项卡 ─▶ Pith.dotm 里的宏（VBA，只读写 Word；Add/Edit Citation 时 Pith 弹置顶搜索窗，请求一直等到选完）
   ─AppleScriptTask─▶ Pith.scpt ─▶ Pith-bridge.sh（读 service.json；Pith 没开就后台启动）
   ─curl + 令牌─▶ 本机服务 127.0.0.1:<随机端口>（word::service）
   ─▶ word::bridge：刷新计划（docx_engine::cite::plan）+ 文献库 CSL（word::csl）
   ─cite-render 事件─▶ WebView 里的 citeproc-js（src/cite）─cite_render_done─▶ 回到 Rust
   ─按行文本─▶ 宏照着改引文控件、书目控件、数据部件
```

- Word 外：`docx_engine::cite::docx::refresh` 直接改 .docx 副本，写完用 `cite::check`（roxmltree）独立核对；服务的 `/v1/docx/refresh`、`/v1/docx/verify` 调它。
- Zotero 引文：Word 里 Convert Zotero（宏收集域代码 → Pith 给每处新 ID 与数据 → 宏把域换成控件）；Word 外 `cite::convert`（设置页、服务的 `/v1/docx/convert-zotero`）。两条路共用 `cite::zotero` 的解析与按条目 key 对应。
- 样式：内置的在前端打包；导入的 .csl 在 `数据目录/styles/`，ID 是 CSL `<id>`；Word 里 Style 菜单（dynamicMenu）每次打开问 Pith 要清单。
- 文档里的数据：引文控件 `pith:cite:<ID>`、书目控件 `pith:bibliography`、数据部件 `urn:pith:citations:v1`（0-B 旧名照读、刷新时换新）。
- 模板与 VBA 工程由 `src-tauri/word/` 的源文件生成（`docx_engine::vba`、`template`），设置 › Word 安装。

### 排版 Agent（`decisions/0008`、`0018`、`0019`、`0021`）

```
规范 / 模板 / 附件 ─extract::load_docs─▶ 文字 ─format_extract_prepare（估费用，不联网）─▶ 确认框
   ─format_extract_run─▶「Word 排版」那一格的预设（结构化输出）─▶ 要求清单 ─Rust 核对摘录、换算数值─▶ format/<id>/ruleset.json
用户逐条确认（开关、改值）─extract::assemble─▶ 规范 Spec（每个值记着来自哪条要求；没规定的不进规范）+ 排版程序的默认做法
论文 .docx ─outline::read─▶ 结构摘要 ─planner::render（结构和片段 / 全文）─format_plan_prepare─▶ 确认框
   ─format_plan_run─▶ 同一格的预设 ─▶ 计划草稿 ─Rust 核对样式名 / 正则 / 分节，outline::preview 算命中─▶ 用户确认
format_apply ─▶ 排版器改副本 ─▶ 校验器（另一套解析器）─▶ checks 统计只检查项 ─▶「原名（Pith 排版）.docx」+ 报告
```

- 联网只有两次模型调用（提炼要求、出计划），只在 Rust 里（`Slot::Format`，`gateway::port::FormatPort`）。模型拒答时直接报错让用户重试，不换模型；论文默认按「结构和片段」发送，设置里可换成「全文」（`agent_send_mode_set`）。排版、校验、统计都是确定性的。
- 结构类排版（`0019`）：规范的 `structure`（页眉、页码、奇数页起、三线表、脚注编号、标题紧跟）由要求清单的设置合成；计划的 `layout`（各部分从哪段开始、单面 / 双面、不排三线表的表格）由模型提出、Rust 核对、用户在计划页确认。排版器在格式排完后调 `structure::apply`；`verify::verify_all` 放行的结构改动由校验器自己从规范和计划推出。
- 细则（`0021`）：已经另起一页的段落不再加段前分页；表格里参考文献样式的段落按表格文字排；自带磅值缩进的样式和段落写明 0 字符；规范没定参考文献对齐时保持原对齐。校验器各有一项独立核对。

## 深度调研（`decisions/0069`）

```
/research <问题>（或模型自己 load_skill）─▶ 读进技能 research:survey ─▶ 先问三题（ASK 卡，`harness/gate.rs`）─▶ 拆、找（delegate find / search）、读、算（calculate）
   ─▶ report_write new（`report::check` 核每个编号、图上每个数）─▶ 报告（reports / report_versions）─▶ 种进知识库（照权限）、回答下面出报告卡
   ─▶ delegate review report ─▶ report_write edit（下一版，旧版本留着）─▶ 报告页 / 导出 Markdown、Word、HTML
```

- 插件 `research`（`defaults/plugins/research/`）：技能 `research:survey` 写方法；工具 `report_write`、`report_read`、`source_rank`；写报告不归权限管（和 `deliver` 一样是这段对话的产物），种进知识库那一步归（见「一句话整理库」的「报告进知识库」）。插件关掉时三个工具、技能、`/research` 都没有，旧报告照常打开。`/research` 由 `plugins::by_command` 换成读进这个技能。
- 先问：插件的 `ask_first` 是通用的关（`harness/gate.rs`）：读进技能以后，`web_search`、`web_fetch`、`web_find`、`delegate` 的 find / search / read（不写种类的算 read）在问过之前直接交回错误。问过 = 读进技能以后这一支上站主答过的题数（几张卡加起来）够三题，或站主点了跳过、问不了站主（`Unavailable`、问满 `MAX_ASKS`，结果以 `ask::ON_YOUR_OWN` 结尾），或这段对话已经有报告。被关拦下的同一个调用原样再调，照常算打转。
- 报告（`crate::report`）：一段对话最多一份，每改一次多一版。`doc` 存原编号（`[P12]`、`[W3]`、`[C1]`），`ledger` 是这一版引到的原话，报告离开对话也能核；看的时候换成 `[n]` 和旁注。来源的等级和理由由程序照站主的可信度名单填（设置 `research.settings` 的 `trust`，`research_engine::trust`；中国政府官方统计和简体中文媒体 `cn_media` 默认「低」），不收模型写的。
- 核对（`report::check`，写进去之前）：每个编号都得在这段对话看着的这一支读过的账里（「什么算读过」见「证据账」），同一批里先跑完的只读调用也算（`run_all` 把 `done_before` 交给它）；编号逐个写，范围写法报错；图上每个数在原文里（对照表里写成数的格子也核；什么算数，Rust 的 `check::number_text` 和前端 `numOf` 同一个规矩：负号、千分位、小数、`%`）；单位是年、月、日的只在像日期时才排除，负数和原文前几个字里的「下降、减少……」配得上。`report_read` 只读这段对话的报告（`@` 点名的走 `conversation_read`）；计算编号 `[C..]` 只看这一支。算出的数小数至少两位、至少三位有效数字（去掉末尾的 0），不抹成 0（Rust 的 `refs::calc_value` 和前端图的 `fmt` 一样）。删对话在一个事务里，报告留着，`report_versions.message_id` 指着被删消息的置空。
- 报告页（`src/report/`，`nav` 一屏 `report:<uid>`）：短答、块、页边的旁注、来源按等级排、没查到的；图由 `chart.ts` 画成 SVG（只用图表色变量），HTML 导出用同一个函数；Markdown、Word 里图写成数据表。
- 编号换成 `[n]` 时（`render::view`，报告页和三种导出都走它）：正文只写了 `[C7]`、前面没写那个数的，补上算出的数（`refs::inline_calcs`）；来源只写了编号的，题目和网址取那段原文的。

## 概念研究（`decisions/0024`、`0025`）

```
文献库里一本书的 EPUB 附件 ─concept_text_prepare─▶ 解析（目录分单元 → 逐块认角色 → 段落号 → 页码）─▶ 结构预览 ─concept_text_save─▶ 存（导入前备份）
   译本：连上原著，按章对齐（段数相同的一段对一段；不同的用章内单调对齐，允许一对多、多对一和落空）；段落进 search.db
   PDF：concept_text_prepare 算页数和费用 ─concept_pdf_convert─▶ engine-pdf 的 Mathpix（lines.json → 段落，页码 = 物理页码；用完 DELETE，账在引擎的共用账本）或本机取文字（扫描页本机识别）
入口（一章 / 划选的段落 / 问题 → 本地检索勾选 / 概念 → 中英检索词勾选 / 已有卡片）+ 技能 ─concept_run_prepare（不联网）─▶ 确认框（每步发什么、最坏费用）
   ─concept_run_execute（后台，事件 concept-progress / concept-done）─▶ 按技能的步骤：模型 / 查文献库 / 网页检索（`web::download` 的下载器）
   ─▶ 每步的输出核对后才进研究（核不上的拦下）─▶ 卡片 + 关系 ─▶ 关系图、导出 Markdown / HTML / Word、Word 搜索窗里的「卡片里的原文」
```

- 分层：`crates/concept-engine` 不碰数据库和网络，接口沿用 `research_engine::ports`；App 一侧实现模型、Mathpix、文献库、快照并存库。打开一次研究就从存下的文本重新审计一遍（`audit`），有问题页面顶上标红。
- **技能**：`SKILL.md`（YAML 小子集：名字、标题、入口、产出、步骤）；内置的在仓库 `skills/` 编进 App，用户的在 `数据目录/skills/`，同名覆盖内置的（这个文件夹和对话的技能共用，见「技能和 ASK 卡」）。步骤只有模型、查文献库、网页检索三种，不让模型自己反复调工具，所以发送前算得出每步发什么、最多花多少。
- **文本**：角色不看 class 名，先按目录文字分单元、再逐块认（规则在 concept-engine 的 README）。引用名全书唯一：`I.i.3`、`I.i.3 旁注`、`I.i 注 1`、`Intro.5`、PDF 只有段 `5`；锚到译本的写 `译:I.i 注 1`。页码来源依次是 EPUB 3 page-list、ncx pageList、`page-map.xml`、正文里的分页锚点。
- **重新解析**（`concept_text_reparse`，`concept/reparse.rs` + 引擎的 `reanchor`）：不存第二份，就地换掉这份文本的单元和段落（uid、id、译本关联都不变）。先做「导入前」备份，然后一个事务里：换文本和段落检索 → 重新对齐 → 受影响的研究逐句重找锚点、存回、重新审计；中途出错整个回滚。找不到的去掉锚点、标「没挂上原文」，留着原来的段落号（下次重新解析时引文全书只有一处就重新挂上）。
- **四类句子与核对**：原文（只能挂原著正文段，文字就是引文，逐字核对）、他人（有来源，或挂译本的旁注 / 注释 / 导读）、解释（挂的段落要存在、带的引文要核得上，否则去掉锚点、标「没挂上原文」）、推演（前提按原文核对）。原文句的中译在对齐的中文段落里核对。一句不剩的卡片不要，关系两头都要在。
- **模型**：「概念研究」那一格的预设（`Slot::Concept`）；网页检索用模型那家自带的搜索，关掉就用 Tavily。账本用途记 `concept`。
- **Word**：搜索窗把原文放进引文数据的 `pithQuote`（原样存进文档的数据部件）；有页码的写 `110 (I.i.3)`（label page），没有的写 `I.i.3`（label paragraph）。桥接回复里多一行 `Q`，宏在新插入的引文前面加上「“原文”」（编辑已有引文时不加）。
- **快照**：下载器（`web::download`）把原件存进 `数据目录/research/sources/`，评论来源的正文再抄一份进 `数据目录/concept/sources/`，核对、审计都读后者。

## 资源约束

M3 Pro / 18 GB：不常驻解析服务或大模型；PDF 文本提取按需、可取消。本机的向量和重排服务各占约 1.6 GB，用到时才启动、闲置 15 分钟停。
