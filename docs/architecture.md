# 架构

> 代码怎么分、工程上的规矩。产品架构（四个入口、知识库、对话 Agent）在 `decisions/0030`，1.0.2 的界面和存储在 `0031`，1.0.3 的控件和文献库在 `0032`；表结构在 `docs/schema.md`，测试在 `docs/testing.md`。

## 目录

```
pith/
├── src/                        前端（React 19 + TypeScript + Tailwind v4）
│   ├── main.tsx                入口；?mock 时装上浏览器内的假后端；?window=picker 是置顶搜索窗；关掉文本框的系统输入辅助（shared/plainInputs.ts）
│   ├── index.css、fonts.css    样式入口：先引 vendor/pith/pith.css，再把 shadcn 命名的变量指到 pith 的 --color-*（对照在 vendor/pith/DESIGN.md 第 9 节）；
│   │                           fonts.css 登记随 App 打包的 Lato、Newsreader（@fontsource）；明暗跟着系统写根上的 data-theme（shared/theme.ts）
│   ├── vendor/pith/            视觉方案 pith 的已发版本（Atelier 按 tag 同步：pith.css、bundle.css、tokens.ts、DESIGN.md、marks/、App 图标 PNG），
│   │                           带 VERSION、SHA256SUMS，不手改（CLAUDE.md 规则 9）；App 图标由 scripts/app-icon.sh（pnpm app:icon）缩到 macOS 网格再出 src-tauri/icons/
│   ├── styles/                 app.css：外框和几屏的版面（照 Explore R1，跟着窗口伸缩；设置页的块 .st-* 也在这里）；st-word、st-skills、st-import、skill-parts 是 1.2.0 第 6 期重画的设置旧块、导入页、技能页共用部件的补充（由用到的组件引入）。组件的样子（含下拉框、两层选框、勾选框这些控件）和动效零件在 vendor/pith/bundle.css
│   ├── app/                    外框（`0031`）：App（顶栏 + 一屏；⌘K、⌘\、⌘N、两指横滑：文献库里叫标签树、别处叫对话历史；阅读器占满窗口；存卡的种子、换配色的波纹）、nav（几屏之间跳、技能清单）、
│   │                           water（换配色的整页水面：原生截图 + WebGL 着色器，`0033`）、
│   │                           TopBar、History（对话历史的枝桠；有项目时按项目分组，组头「＋」在这个项目里开新对话）、Palette（⌘K）、branch（枝桠的画法，历史和设置共用）、SideNav（技能左边那一列）
│   ├── chat/                   对话：Home（问候、叶子、最近照料的五份材料；在项目里开新对话时带项目）、Composer（/ @ #；/init、项目的小标签）、ChatScreen（一段对话；技能放进对话：调查、概念、排版原来那一页）、
│   │                           Reply（状态行、轻量 Markdown、编号和页边注、问题卡、交付卡和「存进」；LiveReply 是正在回答的那一回）、
│   │                           Usage（输入框下面一行：模型名、本月用量的小圈和明细，1.1.0）
│   ├── kb/KnowledgePage.tsx    知识库：两栏（知识库 | 种类、搜索；生长阶段）、卡片墙（十一种记录各一种样子）、右边的面板（书读原文：一章一章、
│   │                           读到的那一段亮着、对照译文；在哪几个库、再放进一个库）、「种进来」
│   ├── library/                LibraryScreen（页头、两栏：范围 | 类型、搜索；集合；标签筛选；右边的面板）、Collections（集合一栏，子集合点开接在后面）、
│   │                           TagTree（标签树，两指往右滑）、ItemList（表格、排序、多选、右键菜单、「新建」）、ItemDetail（可编辑详情、批量面板、合并）、scope、labels
│   ├── settings/               SettingsScreen（枝桠 + 十一页；角色、知识库、外观是新的，导入 1.0.3 从文献库挪来，项目 2.0.0）、ProjectSettings（设置 › 项目）、SettingsPage（原来八页的内容块：数据目录与备份、Word、密钥、三个技能……）、
│   │                           Transfer、WordSettings、CiteSettings、ResearchSettings、ConceptSettings、AgentSettings；
│   │                           ModelSettings（模型与费用：本月用量、默认模型、各家密钥、Vertex，1.1.0 重画）
│   ├── shared/                 ipc.ts（带类型的 api 对象，唯一的 invoke 入口）、ui.tsx（弹窗、右键菜单、提示条、就地编辑、标签输入）、
│   │                           controls.tsx（下拉框 Select、弹出列表 Menu、退场 usePresence、横排滚轮 useWheelX；不用系统的 <select>）、
│   │                           marks.tsx（内联 vendor/pith/marks 的图形）、masonry.ts（知识库的瀑布流：绝对定位，宽变了卡片滑过去，不用 CSS 多栏）、theme.ts（配色和明暗，记在 localStorage；换的时候用 View Transitions 洇开）、plainInputs.ts
│   ├── picker/                 置顶搜索窗（v0.2 W2）：Word 里插入 / 编辑引文时选文献、填页码；v0.4 加「卡片里的原文」和页 / 段定位（conceptLocator）
│   ├── dev/                    `pnpm dev` → http://localhost:1430/?mock 的假后端，打包时剔除：mockIpc（文献库等）、mockChat（对话、知识库，内容照 R1）、mockModel（模型和用量）、
│   │                           mockResearch / mockConcept / mockAgent（三个技能，数据由各自的引擎生成）；perfProbe（?perf 量换配色的帧）
│   ├── concept/                概念研究（v0.4，放在对话里）：ConceptPage（书架 → 一本书 → 一章 → 研究）、ConceptSidebar（书的目录）、Reader（原文段落、中英并排、划选）、
│   │                           Entries（问这本书、追踪概念）、Confirm、RunView（卡片、关系图、导出）、ParseDialog（附件解析成文本）
│   ├── research/               事实调查（v0.3，放在对话里）：Confirm（两次确认框）、RunScreen（改计划、进度、停止 / 接着做）、Result（短答、点数字看原文、全过程、导出、重查对比）
│   ├── format/                 排版（v0.2，放在对话里）：FormatPage（规范 → 一次排版）、FormatSidebar、RulesetView、RunView、SendConfirm、parts（技能页共用的 Page、Notice 等）
│   ├── cite/                   引文排版（v0.2）：renderer（听 cite-render 事件、交回结果）、engine（citeproc-js；GB/T 页码在方括号外、前后缀）、
│   │                           runs（HTML → 带格式片段）、resources（内置样式打包、导入样式向 Rust 要）、styles.json（内置样式清单，Rust 也读）、
│   │                           csl/ 与 locales/（官方 CSL 文件，来源见 SOURCES.md）、*.test.ts（node --test）
│   ├── import/ImportPage.tsx   导入：选来源 → 预览 → 导入 → 报告；导入记录
│   ├── metadata/               联网补全的界面：首次说明与同意、后台进度与结果提示、按 DOI / ISBN 添加、详情里的待确认、设置
│   └── reader/                 阅读器（单独打包，第一次阅读时加载；1.2.0 第 4 期换成 engine-pdf 的 Web 套件）：Reader（工具栏、七种标注工具、
│                               浮动工具条、查找、目录和缩略图、导出带标注的 PDF、引用亮框）、marks（库里的标注 ↔ 引擎的 AppMark）、engine（资源、取文件）、
│                               AnnotationList、useRead
├── src-tauri/                  Rust 后端（唯一读写 SQLite 的地方）
│   ├── migrations/             0001_library … 0021_project_tasks；顺序编号，用过永不改
│   ├── defaults/init/          项目模板（2.0.0）：一种类型一个文件夹（kind.json + 骨架文件），build.rs 编进 App
│   ├── defaults/handoff/       交接单的模板 TASK.md、给外面 Agent 的八条规矩 RULES.md（2.0.0 第 3 期）
│   ├── word/                   Word 一侧的源文件：Pith.bas（宏，ASCII）、customUI.xml（选项卡）、images/（选项卡图标 PNG）、Pith.applescript、pith-bridge.sh
│   ├── fixtures/               冻结的样本库 library-vN.json（每个数据库版本一份，升级测试用，`decisions/0013`）；agent/（合成的示例规范与模拟模型的清单）；
│   │                           research/（虚构「示例市」的网页、统计表原件，录制的 Anthropic / DeepSeek / Tavily 回复）
│   └── src/
│       ├── lib.rs              AppState（启动：建目录 → 打开 → 升级 → 当天自动备份 → 清理没人用的附件文件；整库替换）、命令注册
│       ├── paths.rs            正式 ~/Pith/、开发 ~/Pith Dev/、PITH_DATA_DIR 覆盖
│       ├── db.rs               打开（WAL、外键）、migration、数据库比 App 新就拒绝
│       ├── backup.rs           VACUUM INTO 快照、daily / manual / before-*、清理规则；恢复用的检查、整库复制（backup API）；
│       │                       还有备份用到的附件文件不删（sweep_files）
│       ├── common.rs           Tx（SAVEPOINT 嵌套事务）、ULID uid
│       ├── gateway/            模型网关（1.1.0，`decisions/0036`；1.3.4 预设制、十个接口，`0051`）：mod（中立的消息和片段、Model 接口、十个接口）、
│       │                       catalog（站主填的模型、推荐的模型、价格、人民币折算）、presets（预设、用在哪）、
│       │                       anthropic / openai（含 Meta）/ chat（DeepSeek、阿里云、阶跃、Kimi、OpenRouter）/ gemini（线协议的编码和流）、
│       │                       http（地址、认证、重试、能停）、vertex（项目、gcloud ADC）、port（旧流程经网关发预设、要 JSON）、
│       │                       keys（几把密钥放哪）、meter（月上限、记账）、mock（模拟模型）、commands（`model_*`、`usage_summary`）
│       ├── chat/               对话、角色（1.0.2，`0031`）：store（对话、消息、角色；内置四个角色；对话历史并上以前的调查和研究）、
│       │                       run（一回回答：后台跑 Agent 循环、`chat_live` 给进度、跑完存成一条消息，回答里的段落编号换成 [n] 和页边注；
│       │                       给模型看的对话由存下的拼出来；工具环境 AppEnv：文献库、知识库）、commands（`chat_*`、`role_*`）
│       ├── kb/                 知识库（1.0.2 建表，1.1.0 第 3 期能检索，`0038`）：store（知识库、材料进几个库、能种进来的、1.1.0 的升级：并重复、书迁进来；网址种进来）、pdf（文献库的 PDF 种进来、按页切块、亮出一段的框，1.2.0 第 3 期）、
│       │                       files（本机文件种进来：存一份、引擎读、切块、给模型的 txt_*，1.3.0 第 3 期；本机 PDF，第 5 期）、
│       │                       folders（文件夹：先列清单再一份一份种、能停、再导只读改过的、标出不在了的，1.3.0 第 5 期）、
│       │                       to_library（本机 PDF、网页文献页导入文献库，1.3.0 第 5 期）、
│       │                       passages（段落块：书一段一块、别的按空行切；读一章、上下文、目录）、index（search.db 的按词索引和本机向量，后台补）、
│       │                       retrieve（按意思 + 按词 → 重排，带对照译文）、read（kb_read、面板、子代理读整章）、cite（[P123] → [n]、页边注）、
│       │                       align（向量齐了用相似度重新对齐）、commands（`kb_*`）
│       ├── web/                联网（1.1.0 第 4 期，`0039`；1.3.0 第 2 期取回和找交给 engine-web，`0044`）：mod（选哪家的搜索；`web_fetch`、`web_find` 调引擎的工具，
│       │                       一段对话一份「出现过的网址」、App 一份缓存、渲染、Claude 网页抓取当引擎的后备；存快照和分段，写成给模型看的 [W12]；
│       │                       读到的那几段旁边的图才下载）、store（web_pages、web_blocks（引擎的段落编号和位置）、web_images）、
│       │                       gemini（Gemini 的 Google 搜索）；搜索复用 research 的 ClaudeSearch、Tavily 和 concept 的 OpenAiSearch
│       ├── harness/            Agent 循环（1.1.0，`decisions/0037`）：mod（一轮一轮、停的条件、防打转、事件）、prompt（提示分层；项目里的对话多一层）、
│       │                       tools（按插件分组的工具：基础（含 project_init）、知识库、文献库、联网、项目；子代理）、calc（精确计算）、brain（开发版的模拟模型）
│       ├── project/            项目（2.0.0，`decisions/0055`）：store、roots（文件夹的规矩）、init（模板 → 骨架）、context（项目层提示、环境、斜杠命令）、
│       │                       read（读、列、找、搜）、handoff（交接单、接回来）、commands
│       ├── library.rs          文献库只读查询（概览、列表的范围 / 搜索 / 筛选 / 排序、四种详情、集合树、标签、附件打开位置）
│       ├── edit.rs             写操作：编辑、新建、标签、集合、批量、回收站、合并、添加附件；edit/undo（文献库 ⌘Z）
│       ├── fields.rs           条目字段规则：由字段推出常用列（导入与编辑共用）
│       ├── dedup.rs            去重提示与「不是重复」
│       ├── search.rs           搜索索引（search.db，FTS5 + 中文二元组）
│       ├── local/              本机的向量和重排模型（v0.5）：清单、llmctl.sh 启停、embed、rerank
│       ├── reader.rs           阅读：标注（合并矩形、排序键、摘录文字）、阅读位置
│       ├── net.rs              联网的底子（1.3.0，`0044`）：engine-web 的设置（User-Agent、整个 App 一份每站 1.5 s 的间隔）、模拟模式的合成网页（`Fixtures`）、
│       │                       停止标记交给引擎的 `Cancel`、引擎的错误换成给站主看的话、engine-web 的共用账本（Tavily）
│       ├── metadata/           联网补全：mod（设置、比较与合并、记录、撤销、待确认、后台队列、按标识新建）、
│       │                       net（doi.org / Open Library、节流与重试、换成 Zotero 字段）
│       ├── protocol.rs         rl-file:// 协议：按附件 id 给文件库里的 PDF / 图片
│       ├── snapshot.rs         app_snapshot：让 WKWebView 拍一张网页当前的样子，原始像素给换配色的水面（1.0.4，`decisions/0033`；只在 macOS）
│       ├── store.rs            附件文件库：按 SHA-256 存一份，写入后只读
│       ├── text.rs             标题规范化、语言判定、日期解析、DOI / ISBN、HTML → 纯文本
│       ├── import/             mod（写入工具、导入记录、核对）、zotero（Zotero 副本）、file（文件写入层）、
│       │                       formats/（bibtex / ris / csl_json 解析 → 统一 Record）
│       ├── transfer.rs         整库导出（通用表转储 + 摘要 + 自检）、从导出 / 备份准备恢复用的临时库（`decisions/0013`）；transfer/stores（数据目录里的原件跟着导出）
│       ├── word/               Word 集成（v0.2，`decisions/0016`、`0017`）：service（本机服务）、bridge（宏协议）、picker（置顶搜索窗）、
│                               render（排版桥）、csl（文献 → CSL-JSON、Zotero 条目 key → 文献库）、install（模板与脚本的安装）、
│                               styles（内置 + 导入的 .csl）
│       ├── agent/              排版 Agent（v0.2 W3，`decisions/0018`）：claude（调用 Anthropic Messages API、模拟模型）、usage（用量账本、月度预算）、
│                               secret（密钥：正式版钥匙串，其余内存或文件）、extract（提炼要求、出处核对、数值换算、合成规范）、
│       │                       planner（论文 → 给模型看的文字、文档计划的核对与预览）、apply（排版、校验、只检查项、报告）、store（成果存档）
│       ├── concept/            概念研究（v0.4，`decisions/0024`、`0025`）：commands（`concept_*` 命令、设置、组装接口、后台执行）、store（concept_* 表）、
│       │                       search（段落进 search.db）、responses（OpenAI Responses + 网页搜索）、library（文献库作反方来源、加入文献库）、keys
│       └── research/           事实调查（v0.3，`decisions/0020`、`0022`）：commands（`research_*` 命令、设置、组装接口、后台执行）、store（存进 research_* 表）、
│                               anthropic（流式、网页搜索、pause_turn；ClaudeSearch；ClaudeFetch：下载失败时的网页抓取）、openai（OpenAI 兼容，DeepSeek）、tavily（1.3.0 起走 engine-web 的 `web_search`，账记在引擎的共用账本）、meter（发送前按最坏情况查月上限、记账）、
│                               download（本机下载：抓取交给 engine-web，Pith 存快照；WithFallback：失败了改用 Claude 网页抓取）、content（认类型；网页交 engine-web 的 full 模式、文本和 CSV 的编码交 engine-txt、PDF 交 engine-pdf，XLSX / DOCX 自己读）、snapshot（快照文件）、
│                               docx（Word 导出）、library（加入文献库）、fixtures / testing（合成原件、本地假服务器）
├── crates/zotero-import/       Zotero 只读读取 + 审计 + 合成夹具（src-tauri 以 path 依赖引用）
├── crates/research-engine/     事实调查的纯逻辑（只依赖 serde）：流程、提示词与解析、核对、认数与精确十进制、计算、可信度、结论核对、
│                               重查对比、报告与渲染（Markdown / 单文件 HTML）、审计；合成夹具与模拟接口（README 有模块表）
├── crates/concept-engine/      概念研究的纯逻辑：EPUB 与 Mathpix 行 → 文本（角色、段落号、页码）、对齐、技能（SKILL.md）、流程、提示词与 Schema、
│                               核对与审计、关系图布局与 SVG、渲染；夹具与模拟接口（README 有模块表、角色规则和 SKILL.md 格式）
├── skills/                     内置技能（v0.4）：chapter、passage、ask、trace、critics、counterfactual、free，各一个 SKILL.md
├── crates/docx-engine/         Word 文档引擎（src-tauri 引用）：排版器 + 独立校验器 + 文档计划（0-C）、structure / verify_structure（结构类排版与它的独立核对，W4）、
│                               outline（结构摘要、表格清单、计划预览、要求文档转文字）、
│                               checks（只检查项的统计）、cite（引文写入与核对、Zotero 引文识别与转换、.csl 检查、Node 里排版）、
│                               vba（生成 vbaProject.bin）、template（生成 .dotm）
├── poc/
│   └── word-addin/             0-B：citeproc 引文引擎、Word 外直写、宏桥接、Office.js（保留待用）；独立 pnpm 包
├── scripts/                   webkit-perf.swift（WKWebView 小窗跑 ?perf 量帧，docs/testing.md）、install-app.sh（打包、签名、装进「应用程序」）、app-icon.sh（App 图标缩到 macOS 网格再出 src-tauri/icons/）、clean-build.sh（清编译缓存）、phase0-check.sh（Phase 0 端到端自检）、cite-render.ts（Node 里排版，测试与命令行用）、
│                               word-icons.mjs / .swift（生成 Word 选项卡图标）
├── local/                      本机私有（真实论文、样例、证书），gitignore
└── docs/
```

根目录是 Cargo 工作区（`src-tauri`、`crates/zotero-import`、`crates/docx-engine`、`crates/research-engine`、`crates/concept-engine`），编译输出在根 `target/`。

## 规则

- 只有 Rust 读写 SQLite；前端只经 `shared/ipc.ts` 调用，命令名 `模块_动作`（`items_list`、`backups_create`）。业务规则只写在 Rust。
- 命令返回 `Result<T, String>`，错误是给用户看的中文；数据库打不开时 App 照常启动，界面显示原因。
- 一次改多表用 `Tx::begin`；会改数据的导入类命令先做 `before-import` 备份。
- `search.db` 只存派生数据，以 `search` 名 ATTACH 到主连接；版本不对就清空重建，启动时比对文档集合，不一致就重建；不写 migration。
- 附件按 SHA-256 存放，界面通过自定义协议 `rl-file://localhost/<附件 id>` 取文件，不暴露绝对路径；只给 PDF 与图片（`decisions/0011`）。对话里取回的网页的图（1.3.0）走 `rl-file://localhost/web-image/<图的 id>`，只给下载好了的。
- pdf.js 资源（字体编码表、替代字体、wasm、PDF 自带标注的图标）由 `vite.config.ts` 的 `pdfjsAssets` 在开发时直接给、打包时复制到 `dist/pdfjs/`。
- pdf.js 视图里一律 `box-sizing: content-box`（`reader.css`；Tailwind 基础样式是 border-box，会让画布比文字层小一圈，高亮错位）；App 自己的 `.page`（几屏的版面）会套到 PDF.js 的 `.page` 上，`reader.css` 里还原（1.2.0 第 4 期查出来的：叠加层对不上字）。
- PDF 阅读器的 Web 套件（`@elenskye/engine-pdf-web`）2.0.0 起是 Pith 自己的（`decisions/0053`：阅读器套件各 App 自己存）：源码在 `src/vendor/engine-pdf-web/source/`（源自 engine-pdf v1.0.3 的 `web/`），改了跑 `scripts/engine-web.sh --build` 编译、换掉旁边的 `dist/`、重写 `SHA256SUMS`；`package.json` 用 `link:` 指这里，`pnpm dev`、`check`、`app:*` 先核对一遍没被单独改过。`vite.config.ts` 的 `dedupe` 让 pdfjs-dist 只用 Pith 这一份。
- 主窗口关掉 Tauri 的 `dragDropEnabled`（1.2.0 第 7 期）：开着时 Tauri 把网页里所有拖动都接走，HTML5 拖放（整理页面拖着换位置）收不到。Pith 不用「把文件拖进窗口」；以后要用就在网页里接 HTML5 的 `drop`。
- 开发用 `~/Pith Dev/`（调试构建自动选），测试用临时目录，正式 `~/Pith/` 开发期间不碰。
- 三种版本（照 Pomelo，`decisions/0018` 第 13 条）：开发版 `pnpm app:dev`；打包版 `pnpm app:build`（配 `PITH_DATA_DIR` 测试）；正式版 `pnpm app:install`，用固定的自签名证书「Pith Self-Signed」签名后搬进「应用程序」。证书建一次：钥匙串访问 › 证书助理 › 创建证书（自签名根证书、代码签名）；不必设成受信任。固定证书让系统把每次更新认成同一个 App，钥匙串里的密钥更新后还能读（新版第一次读时系统会问一次登录密码，点「始终允许」）。
- 编译输出 `target/` 只增不减：超过 20 GB 时 `pnpm check` / `app:dev` / `app:build` / `app:install` 自动清（`scripts/clean-build.sh`），下次从头编。
- 退出时把 WAL 日志并回 `library.db` / `search.db`（`AppState::close`），退出后的 `library.db` 单独拷走也是完整的。
- 文本框一律关掉 macOS 的自动更正 / 自动大写 / 拼写检查 / 写作建议 / 自动填充（`index.html` + `shared/plainInputs.ts`），作者名、标题、DOI 原样保存。不用 `<datalist>`（macOS 上和输入框一样窄），标签提示用 `TagInput`。
- 只影响显示的界面偏好（标签栏开合、「含子集合」）用 `useStoredState` 记在 WebView 的 localStorage，不进数据库、不进导出。

## 命令

- 命令清单以 `src/shared/ipc.ts` 为准（前端唯一的 invoke 入口），Rust 一侧在 `lib.rs` 注册。命名 `模块_动作`：文献库 `items_*` / `attachments_*` / `tags_*` / `collections_*` / `trash_*`，导入 `import_*`，阅读 `reader_*` / `annotations_*`，联网补全 `metadata_*`，备份与导出 `backups_*` / `export_*`，Word `word_*` / `cite_*` / `picker_*`，排版 Agent `agent_*` / `format_*`，事实调查 `research_*`，概念研究 `concept_*`，对话、角色、知识库 `chat_*` / `role_*` / `kb_*`。前端用到的和 `lib.rs` 注册的一一对应（1.0.2 清掉了没人调的）。
- 数据库命令都是 `#[tauri::command(async)]`，在线程池里跑；会改内容的命令在提交后更新搜索索引。
- 要花钱的都是两段：`*_prepare` 先算出要发什么、多少钱（不联网），用户确认后再调发送的命令（如 `format_plan_run`、`research_execute`）。
- 列表里的行用 `targets`：`{ kind: item | attachment | note | collection, id }`。选择文件夹 / 文件用 `@tauri-apps/plugin-dialog`（`ipc.ts` 的 `pickFolder` / `pickFile`）。

## 对话、角色、知识库（1.0.2，`decisions/0031`）

- **存**：`chat::store`，migration 0010 的五张表（`docs/schema.md`）。消息的 body 是 JSON：你说的 `{text, role, sent}`（`sent` 是发给模型的样子，1.1.0）；Pith 的 `{steps, paragraphs, cites, ask, delivery, model, costUsd, tokens, ending, note, transcript}`（2.0.0 起还有 `task`、`skill`、`undo`，见「项目」「项目工具」），前端照它画状态行、正文（`[n]` 是编号）、页边注、问题卡、交付卡和怎么结束的；`sent`、`transcript` 只给模型看，`chat_get` 不给前端。1.0.x 的演示回答带 `mock: true`、`ask` 是一句话；1.1.0–1.3.x 的旧问题卡 `ask` 是一句问话加选项。2.0.0 第 9 期起这两种都照 ASK 卡「问过的」那一行画（`Reply.tsx` 的 `legacyAsked`），不进给模型看的对话。
- **角色**：内置四个在 `chat::store::BUILTIN`，改过的用同一个 uid 存一份，删掉就是改回默认；新建的 uid 是 ULID。
- **技能进对话**：`conversations.skill` + `ref_uid` 连到那次运行（research：调查 uid；concept：研究 uid；format：`规范 id:排版 id`）。点名了技能的对话先只存你说的那句，技能跑起来以后 `chat_link`。以前的调查和研究没有对话：`chat_list` 把每个问题最新的那次调查、每次研究也列出来（`uid` 是空的），接着问时 `chat_open_ref` 才建对话。
- **知识库**（`crate::kb`，1.1.0 起，`0038`）：一份材料能进几个库（`kb_members`），同一来源 `(source_kind, source_ref)` 全库一份，再种进别的库只是多一个库、再种进同一个库只是照料；`kb_materials.kb_id` 是「家」。`kb_candidates` 列出能种的：解析好的书（`concept_text`）、做完的调查（`research_run`）、做完的研究的卡片（`concept_card`，`研究 uid#卡片 key`）。`kb_material_add` 不给库时种进第一个，没有就建「随手存」；种好、改了正文就切段落块、后台补向量。`kb_material_delete(uid, kb)` 从一个库里拿掉，哪个库都没有了才删。
- **回答**（1.1.0，`decisions/0037`）：`chat_start` / `chat_send` 存下站主这一句、在后台线程开始一回（`chat::run::start`），马上返回（`running: true`）；界面每 0.2 秒 `chat_live` 看状态行和正文到哪了，`chat_stop` 停；跑完存成一条消息、`chat_live` 变 null，界面刷新这段对话和用量。同一段对话同时只答一句。
- **界面**：外框的状态在 `app/nav.tsx`（哪一屏、哪段对话、设置哪一页、文献库要看的）；配色和明暗在 `shared/theme.ts`（localStorage，跟随系统时听系统的变化）；图形只从 `shared/marks.tsx` 取（内联同步来的 SVG，类名留给 `bundle.css` 的动效零件）。

## 模型网关（1.1.0，`decisions/0036`）

```
对话（第 2 期的 Agent 循环）─ Request（系统几块、工具、对话、上限、effort）─▶ meter::send：按最坏情况查月上限
   ─▶ Model::send：HttpModel（四家编码 → POST 流式 → 读流线程 → 每家的流解析 → Reply）或 MockModel（脚本 / 脑子）
   ─▶ 记一行账（回报的模型 × 价格表，含缓存读写；对话 uid）─▶ Reply（中立的消息、停的原因、用量）
```

- 预设制（1.3.4，`decisions/0051`）：模型是站主在设置里填的（`model.defs`，第一次读时填好推荐的），预设 = 模型 + 想不想、想多深 + 说明（`model.presets`），「用在哪」八格各选一个预设（`model.slots`）。别处只认预设：`gateway::commands::pick(app, state, Slot)`、`picks`（对话、子代理；角色可指定预设）；旧流程（事实调查、概念研究、排版）经 `gateway::port` 发。模型登记成 `&'static ModelSpec`（同样的内容不再造一份），推荐的总能按 id 找到。人民币价按 `model.cny_per_usd` 折美元记账。Vertex 的项目、区域在 `model.vertex.*`，令牌由 gcloud 换。
- 十个接口：Anthropic（Messages）、OpenAI 和 Meta（Responses，`openai.rs`）、Gemini 和 Vertex（`gemini.rs`）、DeepSeek / 阿里云（北京）/ 阶跃（中国站）/ Kimi（中国站）/ OpenRouter（Chat Completions 的方言，`chat.rs`）。每家思考的写法、放回、缓存命中的字段见 `0051` 的表。
- 输出上限（1.3.2，`decisions/0048`）：流式请求（对话、子代理、旧流程）照模型填的最大输出发（`catalog::stream_max_output`，输入长时让出位置、不超过上下文），不流式的小调用各写各的。OpenRouter 报了 `usage.cost` 就照它记账。一回最多几轮在设置 `chat.rounds`（默认 40，5–200）。
- 私有数据（思考签名、密文、Gemini 的 thought signature、Anthropic 回退的块）只回放给同一来源；换了模型就丢掉。
- 开发版、测试、`?mock` 用模拟模型（不联网、不花钱，账本记「模拟」）；正式版或 `PITH_REAL_MODEL=1` 用真接口。

## Agent 循环（1.1.0，`decisions/0037`）

```
站主一句 ─▶ chat::run：拼出给模型看的对话（sent + transcript，只往后追加）、提示分层（App 规矩 + 插件 | 角色）、选预设（「对话」那一格或角色指定的、「子代理」那一格的，`0051`）
   ─▶ harness::run：调模型（gateway::meter::send，流式）─▶ 有工具调用？─ 只读的并行跑（计算、查文献库、子代理）、交付卡按顺序、ASK 卡最后过闸门等站主 ─▶ 结果接回去 ─▶ 下一轮
   ─▶ 停（写完 / 问了 / 轮数 / 打转 / 月上限 / 拒答 / 截断 / 停 / 出错）─▶ Outcome（正文、状态行、问题卡、交付卡、transcript、花费）─▶ 存成一条消息
```

- 事件攒在 `chat::run::Runs`（每段对话一份 `LiveView`），界面轮询；子代理的步骤带 `sub`；正在写的正文里的段落编号已经换成 [n]。
- 工具接口 `harness::tools::Env`：App 里是 `chat::run::ChatEnv`（不碰 Tauri，真实验收也用它）：文献库 `library::items_list`、`item_get`；知识库 `kb::retrieve`、`kb::read`（范围是这段对话勾的库）；联网 `web`（第一次用到才造、才读密钥）。测试里是假的。
- 跑完：回答里的 `[P123]`、`[W12]` 查库换成 `[1]`（范围 `[P12–P15]` 换成 `[a]–[b]`）、页边注存进 body 的 `cites`（`kb::cite`）；交付卡的正文换好编号、附出处。
- 回答是哪些字（`harness::answer_text`）：最后一次查、读、算以后模型写的，跟着交付卡、问题卡写的也算（1.1.0 验收里 DeepSeek 把回答和交付卡写在同一轮）；跟着只读工具写的「我查一下」清掉。

## 网址和本机文件进知识库（1.3.0 第 3 期，`decisions/0044`）

```
种进来 › 本机文件…（kb_plant_files）─▶ kb::files::read（锁外面）：按扩展名认格式 ─▶ engine-txt（txt、Markdown、RTF、字幕）/ engine-web 取正文（存下的 .html）/ docx-engine（Word；.doc 先 textutil 转 .docx）
   ─▶ 单元 → engine-txt 切块（标题单独一块，正文每块 ≤ 600 字）、网页一段一块；每块记引擎的编号（anchor）和 Pith 写法的位置（loc）
   ─▶ 存一份（数据目录/kb/files/，按 SHA-256、只读）─▶ kb::files::plant（锁里、一个事务）：kb_files + 材料（source_kind = file）+ passages::write
种进来 › 网址…（kb_plant_url）─▶ web::fetch（engine-web，脚本页渲染，本机没取到让 Tavily、Claude 取）─▶ web_pages ─▶ kb::store::plant_web（网页快照材料）
```

- **再种一次**：同一条路径（文件改过了）更新同一份材料；同样的内容（哪条路径都一样）就是那一份，放进这个库；同一个网址（种过的、对话里存过的）重抓、同一份材料指向新的一版。块按编号对回（`passages::write`：块都有 `anchor` 时按它对，不然按位置），没改的块 id 不变、引用照旧对得上。
- **以前的材料照旧**：`kb_materials.chunking` 是 0 的（1.3.0 以前种的笔记、回答、报告）照旧按空行切；新种的、改了正文的（`chunking = 1`）用 engine-txt 当 Markdown 切。本机文件的块只由种进来写，启动时的补切、改标题都不碰。
- **引用和面板**：`retrieve::locator` 先写 `loc`；页边注「知识库里这一段」到面板那一段、「打开原文件」（`kb_open_file`：原来的路径还在开原来的，不在了开存进来的那一份）、存下的网页有原网址时「打开网页」（`Material.url`）。
- **给模型的「文件」「Word」两组**：2.0.0 起走 `engine` 命令（见「引擎」）。文件写 `FILE-3`（`kb_files.id`），`kb_search`、`kb_read` 列材料时写着；只放行知识库里引擎读得了的格式（`Format::engine`：文字、EPUB、Word、PDF；存下的网页用 `kb_read`）。子代理也有。
- 存下的网页认出原来的网址靠 engine-web 的 `Article::page_url`（`saved from url`、`canonical`、`og:url`）；网页记 `listing`，对话里取回列表页时告诉模型没合并下一页。
- **书和图（第 4 期）**：EPUB 先解析成书（`concept::commands::parse_epub` → `save_text_in`；再种一次 `concept::reparse::apply_in`；「导入前」备份在 `folders::plant_one` 里、事务外面做，`VACUUM INTO` 不能在事务里跑，第 6 期修），材料是全文、来源是那份书，块从书来。图片是第十一种材料「图片」（`kb::images`：`usable` 认格式、HEIC 用 sips 转 JPEG，`ocr` 拼成一页 PDF 交 engine-pdf 识别），识别出的字按行切块。材料里的图记在 `kb_images`（EPUB 的插图按字对上那一段，Markdown 里插的本机图按块的编号），种网址时整页的图下好（`web::fetch_images_up_to`，最多 24 张）。界面按编号取（`rl-file://localhost/kb-image/<id>`；`convertFileSrc` 会把斜杠编成 `%2F`，协议先解码再认，`protocol::locate_any`），面板读原文（`kb_read` 的 `images`、`picture`）和页边注（`Cite.images` 的 `kind`）都显示；`kb_search` 交回命中的块后面的图（`KbFound.pictures`），能看图的模型和 PDF 页图合起来最多 4 张。
- **概念研究读 EPUB**（第 4 期）：concept-engine 的 `epub_engine` 把 engine-txt 读出的单元拼回 `epub::Book`，`text.rs` 照旧；concept-engine 自己的读法和 `markup` 删了。

## 文件夹、本机 PDF、导入文献库（1.3.0 第 5 期，`decisions/0044`）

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
- **扫描页亮段**（1.3.0 第 5 期修，引擎不动）：块是整块识别出的字（两栏交错、页眉夹着），按整句查找对不上；扫描页（文字层读不出字）改成拿这一页识别出的行（存下的，没有就现识别一次存下），去掉空白以后在这一块里的行亮框；四个字以下的行要挨着算上的行，16 字以下的要前后两行里有算上的行（块常把页脚并进来，页首同样字的标题别单独亮，第 6 期），块的开头、结尾各取八个字认从一行中间开始、结束的行（`kb::pdf::ocr_hits`）。
- **不碰 Tauri 的入口**（第 7 期，验收直接调）：`kb::commands::plant_url_with`（种网址）、`to_library_with`（导入文献库，模型和取 PDF 的工具包由调用的人交进来）；命令只包一层（发事件、排补全、叫醒后台）。
- **导入文献库**：条目 `source = kb`；信息「从哪来」交回界面（模型读第一页花的钱也交回、记进用量）。有 DOI、打开了自动补全的排进联网补全队列（`enqueue_lookups`）。
- engine-pdf v1.0.1 的工具结果在文字层不全的页后面提示用 `pdf_ocr`：Pith 也给模型这个工具（本机识别、免费，子代理也有）。
- engine-pdf v1.0.2 认出碎成一两个字一行的文字层（Notion 导出的 PDF）：开着 `pdfium` 时取字换成 PDFium 的整行，后台读、种进知识库、`pdf_*` 工具拿到的都是整行（`Text`）；PDFium 也碎时当扫描页（`NoText(Fragmented)`），照扫描页识别。

## 知识库检索（1.1.0 第 3 期，`decisions/0038`）

```
种进来 / 改正文 / 重新解析书 ─▶ kb::passages::sync：切段落块（书一段一块：段落号、页码、章；同一位置留原来的 id）─▶ search.kb_fts（按词）
   └▶ kb::index::start（后台）：缺向量的块 → 本机向量模型（书以前算过的直接抄）→ search.kb_vecs ─▶ 原著和译本都齐了：kb::align 用相似度重新对齐
kb_search（工具）─▶ kb::retrieve：问题的向量 → 最像的 40 块 + 按词 24 块 → 译本那边映射回原著、并成一条 → 本机重排 → 前几段（带 [P123]、出处、对照）
kb_read（工具）─▶ kb::read：上下文 / 整章（主对话约 9000 token，再长交给 delegate 的 chapter，子代理拿到整章原文）/ 目录 / 对照译文
回答 ─▶ kb::cite：[P123] → [1]、页边注（原文、段落号、页码、对照、知识库里这一段、文献库）
```

- 范围：这段对话勾的知识库，没勾是全部。本机模型用不了或者还没有向量时只按词，重排用不了按向量排，都给模型一句说明。
- 启动时（和整库恢复后）`kb::on_startup`：家补进 `kb_members`、第一次（`kb.v11`）并重复、书迁进「暂存箱」（1.1.0 建的「书架」改名；放进别的库就从暂存箱拿出来，`0041`）、没切块的切一遍，按词索引对上主库。
- 面板读原文：`kb_read` 命令给一章的块、读到的那一段、对照（块 id → 对面的文字）。设置 › 知识库与检索：`kb_index_status` / `kb_index_start`。

## 联网（1.1.0 第 4 期，`decisions/0039`）

```
web_search（工具）─▶ web::kit：这一回模型那家自带的搜索（另一次便宜的调用）/ Tavily / 借别家的 ─▶ 标题、网站、网址、摘要
web_fetch（工具）─▶ 本机下载（失败：Claude 网页抓取）─▶ 快照（数据目录/web/）─▶ web_pages + web_blocks（切块同知识库）─▶ 带 [W12] 的正文，约 6000 token 一次
回答 ─▶ kb::cite：[W12] 和 [P123] 一起编号；页边注「打开网页」「存进知识库」（kb_save_web：web 材料，块就是那一页的块）
```

- 账本用途 `chat_web`（research 的 `Meter::for_chat`），带对话 uid；发之前按最坏情况查月上限。开发版、`?mock` 用模拟搜索和合成网页。

## 恢复的流程（`decisions/0013`）

1. 准备（不占锁）：来源（备份 / 导出）→ 临时库 → 检查、核对 → 升到最新版本。
2. 替换（在锁里）：停下联网补全、库「代号」加一、清空文献库的撤销记录 →「恢复前」备份 → 导出里的附件放进文件库 → backup API 整库复制进主库 → 重建搜索索引。从导出恢复的，之后放回站主的技能和 `data/` 里的原件（见「文献库撤销、整库导出的原件」）。
3. 主库打不开时：原文件挪进备份目录（「恢复前」），在新建的库上恢复，失败就挪回去。

## 文献库撤销、整库导出的原件（2.0.0 第 9 期，`decisions/0059`）

- **⌘Z / ⌘⇧Z**（`edit/undo.rs`，参考 Pomelo）：文献库里改数据的命令（`items_create` / `items_update` / `items_set_field` / `items_merge`、`attachments_rename`、`tags_*`、`collections_*` 里改的、`trash_move` / `trash_restore`）走 `lib.rs` 的 `undoable`：在 SQLite session 里跑（rusqlite 的 `session` feature），changeset（连外键级联的）和动过的搜索文档压进 `AppState.history`，最多 100 步。撤销放反面、重做再放一次，都关掉外键动作、任何冲突整步不做并清空这一摞（别处改过同一行：联网补全、永久删除、对话里改的）；放完照记下的文档更新 `search.db`。不记 `settings`、`metadata_lookups`、`reader_states`。永久删除、清空回收站、导入、加附件不记；整库恢复清空。只在这次打开期间。
- 前端 `LibraryScreen` 的 `useUndoKeys`：焦点在输入框、开着弹窗或 ⌘K 时不管（输入框照旧撤字）；撤了刷新全部查询，状态行写「撤销 · 加标签」。
- **整库导出带原件**（`transfer/stores.rs`）：数据目录里的 `kb/files`（知识库的本机文件和图）、`web`（网页快照）、`research/sources`、`concept/sources`（调查、概念研究的来源）、`chat-images`（对话里的图）原样抄进导出的 `data/`，`data/files.json` 记每份的 SHA-256 和大小；导出自检重算一遍，不对就删掉这次导出。恢复时放回数据目录：已经有的不换、哈希不对的不放、清单里的路径只认这五个文件夹（导出是外来的）。以前没有 `data/` 的导出照样恢复。
- **不跟着导出的**：`search.db`、`pdf-text.db`（派生，恢复后重建、后台重读）；`snapshots/`（项目的「撤销这一回」，只对这台机器上的项目文件夹有意义）；`runs/`（命令的长输出）；`backups/`、`exports/`；引擎账本（`engine-*` 的花销记录，在 `~/Library/Application Support`）；钥匙串里的密钥；项目文件夹本身（站主自己的文件夹，不在数据目录里）。

## 导入的流程（`decisions/0009`）

1. 预览：读来源、数数量、列缺失文件与可能重复，不写库。
2. 导入：`before-import` 备份 → 附件复制进文件库（记下新写的文件）→ 一个事务写入 → 写入核对（来源 ↔ 库，逐类逐条）→ 写 `import_runs` → 提交。
3. 任一步失败：事务回滚，删掉这次新复制的文件，界面显示原因；导入前备份保留。

## v0.2 Word Studio（`decisions/0006`–`0008`、`0015`、`0016`）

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

### 排版 Agent（W3，`decisions/0008`、`0018`）

```
规范 / 模板 / 附件 ─extract::load_docs─▶ 文字 ─format_extract_prepare（估费用，不联网）─▶ 确认框
   ─format_extract_run─▶ Claude Opus 5.5（结构化输出）─▶ 要求清单 ─Rust 核对摘录、换算数值─▶ format/<id>/ruleset.json
用户逐条确认（开关、改值）─extract::assemble─▶ 规范 Spec（每个值记着来自哪条要求；没规定的不进规范）+ 排版程序的默认做法
论文 .docx ─outline::read─▶ 结构摘要 ─planner::render（结构和片段 / 全文）─format_plan_prepare─▶ 确认框
   ─format_plan_run─▶ Claude ─▶ 计划草稿 ─Rust 核对样式名 / 正则 / 分节，outline::preview 算命中─▶ 用户确认
format_apply ─▶ 排版器改副本 ─▶ 校验器（另一套解析器）─▶ checks 统计只检查项 ─▶「原名（Pith 排版）.docx」+ 报告
```

- 联网只有两次模型调用，只在 Rust 里（`agent::claude`），只连 `api.anthropic.com`；每次发送前界面确认，费用记进 `agent/usage.jsonl`，超月度上限拒绝。
- 只有「应用程序」里用正式数据目录的 Pith 用真模型和钥匙串；开发版、测试、`PITH_DATA_DIR` 的打包版用模拟模型（`PITH_REAL_MODEL=1` + `PITH_API_KEY_FILE` 可显式改用真模型）。
- 模型的输出只是数据：结构由 JSON Schema 和 Rust 的反序列化定死，内容逐项核对后才用；排版、校验、统计都是确定性的。
- 结构类排版（W4，`decisions/0019`）：规范的 `structure`（页眉、页码、奇数页起、三线表、脚注编号、标题紧跟）由要求清单的设置合成；计划的 `layout`（各部分从哪段开始、单面 / 双面、不排三线表的表格）由模型提出、Rust 核对、用户在计划页确认。排版器在格式排完后调 `structure::apply`；`verify::verify_all` 放行的结构改动由校验器自己从规范和计划推出。
- W5（`decisions/0021`）：排完结构后，已经另起一页的段落不再加段前分页（`format::keep_single_page_breaks`）；表格里参考文献样式的段落按表格文字排；自带磅值缩进的样式和段落写明 0 字符，免得被正文的字符缩进盖掉（`format::keep_own_indents`）；规范没定参考文献对齐时保持原对齐。校验器各有一项独立核对（`verify::check_page_breaks`、`check_own_indents`）。
- 模型拒答时直接报错让用户重试，不换模型；论文默认按「结构和片段」发送，设置里可换成「全文」（`agent_send_mode_set`）。

## v0.3 事实调查（`decisions/0020`、`0022`）

```
问题 ─research_plan_prepare（估费用，不联网）─▶ 确认框 ─research_plan_run─▶ Opus 5.5（可带 Claude 网页搜索摸底）─▶ 计划（子问题、维度、注意事项）
用户删改子问题、加网址或文件 ─research_execute_prepare─▶ 确认框 ─research_execute（后台线程，事件 research-progress / research-done）─▶
   检索（执行模型的专用搜索：DeepSeek → Tavily；Anthropic → Claude 网页搜索）─▶ 本机下载 → 快照 + 正文
   ─▶ 摘证据（DeepSeek，JSON；记数据生产者）─▶ 核对（代码：摘录逐字、数值在摘录里、单位）─▶ 可信度排序（代码，按等级表）
   ─▶ 结论（Opus 5.5，用 {F3}/{C1} 占位，代码填数、核对模型自己写的数）─▶ 报告 ─▶ 导出 Markdown / HTML / Word、加入文献库、重查对比
```

- 分层：`crates/research-engine` 不碰数据库和网络，接口经 `ports` 的 trait 进来（模型、搜索、下载、存档、进度、取消）；App 这一侧（`src-tauri/src/research/`）实现真实接口并存库。`Run` 整份可序列化；每次保存在一个事务里整份换掉这次调查的行。
- 每步都存，可以取消；停下或出错后「接着做」从 `run.stage` 继续，搜过的不再搜、读过的不再读。启动时把异常退出时还在「进行中」的标成「已停止」。
- 核对两层：流程里核一次（核不上的不进结论）；`research_run_get` 每次对做完的调查从快照重新审计一遍（`audit`），有问题页面顶上标红。
- 数字只由代码写进结论；计算用精确十进制（`dec`），结果存字符串。中文数量词（「三成」）只标出、不核对。
- 带网页搜索的请求不加结构化输出：网页搜索的引用总是开着，而引用和 `output_config.format` 不能同时用（官方文档）；靠提示词 + 宽容解析。不带搜索的计划、结论用 JSON Schema。
- 费用：每次调用前按最坏情况（输入估计 ×1.1 + 输出写满 + 搜索用满）查月度上限（和排版 Agent 共用，默认 $30）；记账按接口返回的用量，缓存命中也按原价，宁多勿少；模拟接口记一行「模拟」不算钱。
- 下载：外来网址不下本机和内网；跳转自己跟、每一跳都检查；类型按内容判断；同一站点间隔 1.5 秒；User-Agent 只有 `Pith/版本`。
- 下载失败的后备（`decisions/0023`）：本机下载失败、网址是外网的 http(s)、设置开着并且有 Anthropic 密钥时，用 `web_fetch_20250910`（默认 Haiku 5.5）抓一次；拿到的文字或 PDF 照常存快照、取文字。费用按最坏情况查上限、记账，并记成「下载」那一步的一行；来源标 `fetched_via = claude_web_fetch`，报告写明。
- 快照：`数据目录/research/sources/<sha256 前两位>/<sha256>.<扩展名>` + `.txt`，只读、同内容一份，删调查后清理没人用的。
- 加入文献库：来源 → 网页 / 报告条目，原件作附件（附件 SHA-256 去重），同一网址已有的连上不重建；先做「导入前」备份。
- Word 导出不改文档引擎：`research/docx.rs` 用 `docx_engine::package::Package` 拼最小的 .docx（标题、表格、列表、外链、书签与文档内跳转）。
- 密钥：Anthropic 和排版 Agent 共用一把（`agent.key_saved`）；DeepSeek、Tavily 各一个钥匙串条目（`deepseek-api-key`、`tavily-api-key`）。和排版 Agent 一样，只有正式版用钥匙串和真接口。三把密钥和月度上限都在「设置 › 密钥与费用」。
- 命令（`research_*`，20 个）：status / settings_set / key_set / key_clear；questions_list；plan_prepare → plan_run；run_get；plan_update / source_add / source_remove；execute_prepare → execute；cancel；rerun；export / reveal；add_to_library；run_delete / question_delete。

## v0.4 概念研究（`decisions/0024`、`0025`）

```
文献库里一本书的 EPUB 附件 ─concept_text_prepare─▶ 解析（目录分单元 → 逐块认角色 → 段落号 → 页码）─▶ 结构预览 ─concept_text_save─▶ 存（导入前备份）
   译本：连上原著，按章对齐（段数相同的一段对一段；不同的用章内单调对齐，允许一对多、多对一和落空，v0.5）；段落进 search.db
   PDF：concept_text_prepare 算页数和费用 ─concept_pdf_convert─▶ engine-pdf 的 Mathpix（lines.json → 段落，页码 = 物理页码；用完 DELETE，账在引擎的共用账本）或本机取文字（扫描页本机识别）
入口（一章 / 划选的段落 / 问题 → 本地检索勾选 / 概念 → 中英检索词勾选 / 已有卡片）+ 技能 ─concept_run_prepare（不联网）─▶ 确认框（每步发什么、最坏费用）
   ─concept_run_execute（后台，事件 concept-progress / concept-done）─▶ 按技能的步骤：模型 / 查文献库 / 网页检索（v0.3 的下载器）
   ─▶ 每步的输出核对后才进研究（核不上的拦下）─▶ 卡片 + 关系 ─▶ 关系图、导出 Markdown / HTML / Word、Word 搜索窗里的「卡片里的原文」
```

- 分层同 v0.3：`crates/concept-engine` 不碰数据库和网络，接口沿用 `research_engine::ports`；App 一侧实现 OpenAI Responses、Mathpix、文献库、快照并存库。打开一次研究就从存下的文本重新审计一遍（`audit`），有问题页面顶上标红。
- **技能**：`SKILL.md`（YAML 小子集：名字、标题、入口、产出、步骤）；内置的在仓库 `skills/` 编进 App，用户的在 `数据目录/skills/`，同名覆盖内置的。步骤只有模型、查文献库、网页检索三种，不让模型自己反复调工具，所以发送前算得出每步发什么、最多花多少。
- **文本**：XHTML 用自己写的容错读取（`markup`）；角色不看 class 名，先按目录文字分单元、再逐块认（规则在 concept-engine 的 README）。引用名全书唯一：`I.i.3`、`I.i.3 旁注`、`I.i 注 1`、`Intro.5`、PDF 只有段 `5`；锚到译本的写 `译:I.i 注 1`。页码来源依次是 EPUB 3 page-list、ncx pageList、`page-map.xml`、正文里的分页锚点。
- **重新解析**（`concept_text_reparse`，`concept/reparse.rs` + 引擎的 `reanchor`）：附件已经解析过时，解析对话框确认后不存第二份，就地换掉这份文本的单元和段落（uid、id、译本关联都不变）。先做「导入前」备份，然后一个事务里：换文本和段落检索 → 重新对齐（它是原著就对每份译本，是译本就对原著）→ 受影响的研究逐句重找锚点、存回、重新审计（这份文本上的研究；它是原著当前用的译本时，还有原著上的研究）；中途出错整个回滚。重找的规则：原来挂的那一段原样还在（折叠后文字相同）就跟着它走，否则按逐字引文找；两种都按「段落号相同的新段落 → 同一单元里离原位置最近的 → 全书离原位置最近的」的顺序；能挂的角色照核对的规则；找到后用 `verify::check` 在新文本里重算位置、页码、中译；找不到的去掉锚点、标「没挂上原文」，`note` 以「重新解析后」开头并留着原来的段落号（下次重新解析时引文全书只有一处就重新挂上）。原文、他人、推演前提没挂上原文算审计问题，解释句不算。挂来源的他人句不动；研究范围里的段落号跟着换。EPUB 重新解析默认沿用原来的段落号写法。
- **四类句子与核对**：原文（只能挂原著正文段，文字就是引文，逐字核对）、他人（有来源，或挂译本的旁注 / 注释 / 导读）、解释（挂的段落要存在、带的引文要核得上，否则去掉锚点、标「没挂上原文」）、推演（前提按原文核对）。折叠在 v0.3 的基础上再容忍弯直引号、撇号样式和拉丁字母大小写。原文句的中译在对齐的中文段落里核对。一句不剩的卡片不要，关系两头都要在。
- **模型**：默认 GPT-6.1 Sol，走 OpenAI Responses API（JSON Schema 严格模式、`reasoning.effort`、`store: false`、`max_output_tokens`）；可在设置里换 Opus 5.5（走 v0.3 的 `research/anthropic.rs`）。专用搜索是 Responses 的 `web_search`，关掉就用 Tavily。费用和排版、调查共用月上限，账本用途记 `concept`。
- **Word**：搜索窗把原文放进引文数据的 `pithQuote`（原样存进文档的数据部件）；有页码的写 `110 (I.i.3)`（label page），没有的写 `I.i.3`（label paragraph）。桥接回复里多一行 `Q`，宏在新插入的引文前面加上「“原文”」（编辑已有引文时不加）。
- **快照**：评论来源的正文在 `数据目录/concept/sources/`，和事实调查的分开，不会被调查的清理删掉。

## 本机模型与语义检索（2026-11-15 修 `0025` 的已知问题）

- **本机模型**（`src-tauri/src/local/`）：用户的 `~/Documents/LLM`（和柚儿园共用）里的向量模型（8081，`/v1/embeddings`）和重排模型（8082，`/v1/rerank`）。Pith 只读清单 `config/models.json`（每类用第一个）、只经 `scripts/llmctl.sh` 启停，不改那个文件夹。用到时才启动（`ensure`：先看 `/health`，没开就 `start <key> --by pith`，最多等 45 秒）；只停自己启动的（`status` 里有 `By: pith`）：闲置 15 分钟停，退出 Pith 时停。只连 `127.0.0.1`，不走代理，不花钱。三种模式：`Real`、`Mock`（测试和 `PITH_LOCAL_MODELS=mock`：按字散列的 256 维向量）、`Off`（找不到文件夹或 `PITH_LOCAL_MODELS=off`）。`PITH_LLM_DIR` 可以另指位置。`AppState.local` 拿着它。
- **全书对齐**（v0.5，`concept-engine/src/align.rs`，算法第 2 版）：章内动态规划的单调对齐（1-1、1-2、2-1、1-3、3-1、落空），代价看长度比、两边都有的数字和拉丁字母词，可选调用方给的语义相似度（`align_with` 的 `Similarity`）。1.1.0 第 3 期起 App 喂上了：原著和译本在知识库里的段落块都有向量时用相似度重新对齐（`kb::align`，记下模型；真书上的比较在 `0038`）；没有向量时只用长度和锚点。每章记怎么对上的（`exact` / `fitted` / `none`）和置信度，低的在页面上标「对齐存疑」。存 `concept_aligned_pairs`（migration 0009，主键三列，能存一对多）；`concept_alignments.algorithm` 旧的读书时重算。解析器同时修了归类（编者导读、书名页、脚注小目录、挂错层的篇）并把数据表格整张算一段（`concept-text-2`）；1.1.0 验收后页码不再一直往下带：离上一个页码标记超过约两页的字就当没有页码（`STALE_PAGE`，`concept-text-3`，`0040`）。已存的文本要「重新解析」才用上新的规则（知识库里那份跟着重抄）。
- **向量是派生数据**：`search.concept_vecs(para_id, model, sig, vec)`，在 `search.db`，不写 migration。按模型的 key 分开存；`sig` 是段落文字的散列，段落换了（重新解析）就当作没有，重新算。归一化的 f32 小端连起来存，检索时整本书扫一遍算点积（一本书几千段，几十毫秒）。以后的内部知识库量大了再换存法。
- **建索引**在后台线程（`concept::semantic`，命令 `concept_index_start`，事件 `concept-index`），一批 16 段，读库和写库各拿一次锁、联本机服务时不拿锁。真实的两本《国富论》9265 段约 6 分钟。
- **「问这本书」**（`concept_ask_search`）：问题的向量 → 原著里最像的 40 段 + 译本里最像的 24 段（按对齐映射回原著）+ 按词检索的命中 → 重排模型打分 → 按相关度给前几段，只给正文段（旁注、注释算到它挂的正文段，编者的导读不要）。中文问题、有对齐的中译时重排比的是中译。退路：本机模型用不了、或索引还一段都没有 → 按词检索并说明原因；重排用不了 → 按向量相似度排。「追踪概念」仍按词（要的就是这个词出现在哪）。
- **反方读长文**（`concept-engine/src/excerpt.rs`）：来源超过 1.2 万字时不再只发开头，而是切成约 900 字的块，按和目标卡片、检索词的字面重合取前 40 块，本机重排模型（`Shelf::relevance`，App 一侧 `DbShelf` 实现）按意思再排，开头一块总带上，装满 1.2 万字，按原文顺序排回去，中间写「……（中间略）……」；余量接着开头往下装。发给模型的是片段，核对引文照旧用全文。费用上限不变（每条来源仍最多 1.2 万字）。
- 向量和重排只决定「给人和模型看哪些段落」，原文引用照旧由确定的逐字核对把关。

## 联网（`decisions/0004`、`0012`）

- v0.1 唯一的联网功能是联网补全；只在 Rust 里联网（`metadata::net`），界面不直接发请求。没打开时 Rust 拒绝联网。v0.2 W3 多了排版 Agent 调用 Claude（`agent::claude`，见上；每次发送前确认、有月度上限）。
- v0.3 事实调查（见上）：连 `api.anthropic.com`、`api.deepseek.com`（地址可改）、`api.tavily.com`，以及检索到的网页（本机下载，只取单页）。每次发送模型和搜索前界面确认、查月度上限。
- v0.4 概念研究（见上）：连 `api.openai.com`（或选 Opus 时的 `api.anthropic.com`）、`api.mathpix.com`（上传前确认页数和费用，用完删除），网页检索同 v0.3。
- 本机模型（见上）：只连 `127.0.0.1:8081` / `8082`，不出这台电脑。
- 1.0.2 的对话不联网（回答是模拟的）；1.1.0 起对话调模型（网关，`0036`），知识库检索只连本机的向量和重排服务；第 4 期起模型能用 `web_search`、`web_fetch`（`0039`）：搜索跟着这一回的模型用它自带的（Claude 网页搜索、OpenAI 网页搜索、Gemini 的 Google 搜索），DeepSeek 用 Tavily，都没有就借别家的；取回用 v0.3 的本机下载器（不下本机和内网），失败了用 Claude 网页抓取。快照在 `数据目录/web/`。
- 导入完成、改了 DOI / ISBN 后，命令层把文献放进 `AppState.lookups` 队列，后台线程一次一条地查：读库（拿锁）→ 联网（不拿锁）→ 写库（拿锁）并更新搜索索引。

## 资源约束

M3 Pro / 18 GB：不常驻解析服务或大模型；PDF 文本提取按需、可取消。本机的向量和重排服务各占约 1.6 GB，用到时才启动、闲置 15 分钟停。

## 项目（2.0.0 第 2–4 期，`decisions/0053`、`0055`）

- `project/`：`inbox`（暂存箱，第 4 期）、`store`（`projects`、`project_folders`、对话属于哪个项目，migration 0020）、`roots`（路径一律先规范化：展开 `~`、存在的那一截解开软链接、拒 `.` `..`；不能是 `/`、家目录和它的上层、数据目录（只有 `<数据目录>/Studio/<x>` 能用）、`~/Zotero`、`~/Pith`、`~/Pith Dev`，不能和别的项目的主文件夹、挂的文件夹互相套着）、`init`（模板 → 骨架）、`context`（提示）、`commands`（`project_*`）。
- **模板是文件**：`src-tauri/defaults/init/<类型>/`，`build.rs` 编进 App（`$OUT_DIR/init_templates.rs`，不加依赖）。一种类型 = 一个文件夹，带 `kind.json`（名字、一句话、`order`、用不用 Git、要问的几句和默认回答）和 `CLAUDE.md`、`HANDOFF.md`、`ROADMAP.md`（缺一个不算一种），文件夹里别的文件照样抄进骨架。占位符 `{{name}}`、`{{slug}}`、`{{date}}`、`{{rules}}`（`defaults/handoff/RULES.md`，八条规矩只写这一份）和问的几句的键。
- **`init::create` 的顺序**：选的文件夹里 `.pith/project.json` 的 `uid` 对得上一个项目 → 认回来（换它的主文件夹）；照规矩查；文件夹不存在或是空的（只有 `.DS_Store` 也算）才写骨架（模板文件、`docs/decisions/`、`skills/`（带 `skills/pith/SKILL.md`，就是 `pith skill` 打出的那一份）、`scripts/`、`tasks/`、`inbox/`、`AGENTS.md` → `CLAUDE.md`、`.claude/skills` 和 `.agents/skills` → `../skills`、`.pith/project.json`；Git 类 `git init -b main`，不提交），有东西的只记一行、一个文件不加。模型不能硬让它写。
- **提示分层**：系统提示第三块是项目层（名字、类型、文件夹和读写、主文件夹的 `CLAUDE.md`（没有读 `AGENTS.md`，最多 32 KB）），同一个项目的对话一样，打缓存断点。每句话前面的那一行加环境（主文件夹、git 分支和有没有没提交的、暂存箱有几份、文件夹不在了），不进系统提示。
- **斜杠命令**：`chat_start` / `chat_send` 的 `command`（`init`、`handoff`、`takeover`、`organize`）在这一句前面加一段固定的指示（`context::command_note`），动手的是工具。`project_init`（基础插件，排在知识库前面；只在这段对话还没有项目时给；跑完这段对话属于新项目）。不在项目里用 `/handoff`、`/takeover`：指示说不在项目里、提议 `/init`。开发版的模拟模型三条都照样走一遍。
- **「项目」插件**（第 3 期）：只在项目里的对话给（`Toolbox::for_chat(true)`，排在固定工具最后、引擎工具前面；子代理没有）。`Env::project(名字, 参数)`，App 里 `ChatEnv` 带着这段对话的项目和 `read::Files`（项目文件夹的真身 + 这一回读过的文件：大小、SHA-256）。
  - `read`：`list_directory`、`read_file`（带行号、2000 行 / 50 KB 一页，二进制指给引擎工具，大于 8 MB 边读边数）、`find_files`（glob，新改的在前）、`search_text`（ripgrep 的库，默认照原样比）。路径一律先 `canonicalize`，必须在项目的文件夹里：`..`、绝对路径、软链接走出去的都拒；遍历守 `.gitignore`、不进 `.git`、不跟软链接。
  - `handoff::write`（`handoff_write`）：编号 = 库里和 `tasks/` 下的最大 + 1；写 `tasks/<三位编号>-<短名>/TASK.md`（`defaults/handoff/TASK.md`，只有五项，没有对话摘要）；`HANDOFF.md` 有的话必须这一回读过、没变，临时文件 + 改名原子地换；挂上的项目没有就不建，八条规矩写进交接单。记 `base_commit`（只读的 git，`GIT_OPTIONAL_LOCKS=0`）。
  - `handoff::take`（`takeover_read`）：交接单原文、`REPORT.md`、`HANDOFF.md`、`base..HEAD` 的提交和 `--stat`、没提交的（没有 Git：交出去以后改过的文件），交接单文件夹里别的文件列成产出。`REPORT.md` 走 `kb::files::plant` 种进项目引用的第一个还在的库，没有就进暂存箱（删了就重建，`kb::store::inbox_ensure`）；按路径认，再接一次是更新同一份。
  - 交接单里给外面 Agent 的 `pith` 用法：写过骨架的项目一句话指到 `skills/pith/SKILL.md`（没有就在这次交接补上，`handoff::add_skill`）；挂上的项目几条常用的写进交接单，加「跑 `pith skill` 看全部用法」。
  - `inbox`（第 4 期，`inbox_list`、`inbox_plant`）：`inbox/` 第一层的文件，不算藏起来的、`organized/`、写来源的同名 `.md`（`报告.pdf.md` 或 `报告.md`；`pith inbox add` 写「来源：」「备注：」两行，别人写的第一行当来源）。列的时候按 SHA-256 看是不是已经在知识库里（`kb_files`、文献库附件种成的材料）。种：`kb::files::read` → 存一份 → `kb::files::plant`（EPUB 先做「导入前」备份），连来源挪到 `inbox/organized/<日期>/`，`kb_files.path` 跟着改；库按名字认，空的和「暂存箱」进暂存箱库。进哪个库模型定。输入框上的小标记读 `project_inbox`（5 秒取一次）。
  - 回答的 body 多一个 `task`（交出去：编号、标题、文件夹；接回来：报告种进了哪、产出），前端画成回答下面的卡（复制路径、在访达里显示 `project_reveal`，产出「种进来」走 `kb_plant_files`）。
  - 引擎工具：`engines::resolve` 收一个 `Scope`：项目里的对话 `file` 能写项目里的路径（同样走 `Files::resolve`）；`FILE-n` 只认这段对话勾的库和项目引用的库里的材料（勾的是空 = 全部）。
- **提议交接**：项目开着「提议交接」时系统提示的项目层多一句：很久、很重的活先用 ASK 卡提议交给外面的 Agent（第 6 期起改文件、跑命令 Pith 自己做）。
- 默认位置：设置项 `project.home`；空的时候正式版（数据目录是 `~/Pith`）是 `~/Documents/Studio`，开发版和测试是 `<数据目录>/Studio`，所以开发、测试不会写进 `~/Documents/Studio`。

## 项目工具（2.0.0 第 6 期，`decisions/0055`、`0056`）

- **六个工具**（「项目」插件，只在项目里的主对话；`project/act.rs` 按名字调，App 的 `ChatEnv` 和测试用同一份）：`read_notebook`（`notebook`：单元格带编号，输出去掉 ANSI，图给能看图的模型、存进 `chat-images`）、`write_file`、`write_patch`（`write`）、`apply_patch`（`v4a`，V4A 格式，解析改写自 Peck）、`bash_run`（`shell`）、`undo_round`。`Toolbox::for_chat(..).v4a(provider == Openai)` 把 `write_patch` 换成 `apply_patch`。`ACTIONS` 和引擎里出新文件的工具算「做事」（`gathers`）。
- **写**（`write.rs`）：`Files::resolve_write`：不许 `..`，最深的已有一截 `canonicalize`，必须在能改的文件夹里、不在 `.git` 里、不是目录。换掉已有文件要这一回 `read_file` / `read_notebook` 记过、没变；最多 4 MB。改几处先在内存里全做完（照原样找不到再宽松地比：行尾空白、缩进、引号；还找不到交回最像的几行），`commit` 一批临时文件 + 改名，中途失败把已改的换回去。每次写之前 `before_change()` 拍快照。
- **跑**（`shell.rs`、`sandbox.rs`、`risk.rs`、`spill.rs`）：`risk::assess` 先看：改历史的拒，删项目、`.git`、忽略着的文件弹 `AskCard::confirm`。`sandbox::run`：`sandbox-exec` + 现写的 SBPL（`Fences`：能改的、只读的、别的项目、数据目录、封住的、凭据），`setsid` 起进程组，到时或点停杀整组，`cwd` 是主文件夹；环境来自登录 shell（`warm`，App 启动时在后台读一次）去掉像密钥的，HOME 换成 `$TMPDIR/pith-sandbox/<uid>/home`。三种 `Mode`：`Project`、`Commit`（`plain_commit` 的那一条能写 `.git` 的对象和引用）、`Outside`（不挡项目外，硬边界照旧）。被挡了（不是 `.git`）弹三项的卡，「本次会话允许」记在 `shell::OUTSIDE`（内存，按对话 uid）。输出先 `redact` 再 `shape`：超过 16 KB 整份写 `数据目录/runs/<对话 uid>/`，上下文留头尾和路径。
- **快照和撤销**（`undo.rs`）：`Shadow` 是一个能改的文件夹的 bare 影子仓库（`数据目录/snapshots/<项目 uid>/<路径的 sha256 前 8 位>`），`tree()` = `add -A` + `write-tree`（排除 `BUILD_DIRS`、`materials/`、`inbox/`、`.git`，守 `.gitignore`），`changes(a, b)` = `diff --name-status`，`restore` = `checkout <tree> -- 路径` / 删新建的。`Recorder::ensure` 第一次要改之前拍「之前」，`finish` 拍「之后」、交回 `Round{project, folders, files}`，存进回答 body 的 `undo`（停在 ASK 卡上的那一回用 `resume` 接着记）。`undo(data, round, force)`：先比现在的和「之后」，有变化又不 `force` 交回 `Conflict(文件)`。git 用不了（`available()`）就不拍，`project_setup` 的 `snapshots` 是 false。
- **撤销的两条路**：回答下面的 `UndoRow`（`project_undo(conversation, position, force)`，这段对话在跑时不做；冲突先列出来「照样撤销 / 不撤销」；做完 `chat::store::mark_undone` 写 `undo.undone`）；模型的 `undo_round`：取这段对话最近一回没撤销过的（`chat::store::last_round`），先 `ensure`（撤销本身也是这一回的改动），冲突弹卡。
- **引擎里出新文件的工具**（`engines.rs`）：清单里 `effects.writes = new_bytes` 的标成 `Tool.writes`，只在 `Toolbox.project` 时给；Pith 给它们加 `save_as`。调完把附件读成 `Said.outputs`，`ChatEnv::engine` 交给 `write::place`：`save_as` → 那里；原文件在能改的文件夹里、只出一份、后缀一样 → 换掉；别的 → 主文件夹，重名加「 (2)」。`Confirm::Always` 先弹 `AskCard::confirm`，允许了带 `yes`。
- **提示**：基本规矩一句「项目文件夹里的文件可以直接改（都能撤销这一回）；项目外的不直接改，先给站主看」（`harness/prompt.rs`）；项目层说怎么读、改、跑、撤销（`context.rs`）。
- 模拟模型：说「写个脚本把 data/ 里的表合并」→ `list_directory` → `write_file merge.sh` → `bash_run` → 交回结果；「撤销这一回」→ `undo_round`（`brain.rs` 的 `work_turn`）；`?mock` 界面同样两句（`mockChat.ts` 的 `workReply`、`project_undo`）。

## 编码角色、「工」和「审」（2.0.0 第 7 期，`decisions/0055`、`0057`）

- **角色和预设**：`chat::store::BUILTIN` 第五个 `coding`（「编码」）；前端 `Composer` 的 `baseRole` 在 Code 类项目里是 `coding`。`gateway::presets::Slot` 加 `Coding`、`Worker`、`Review`；`Setup::chat_pick_for(项目的预设, 角色的预设, 是不是编码)`：项目 → 角色 → 「编码」或「对话」那一格；`Setup::picks` 一次挑好主、子代理、工、审（审：「审」→「编码」→ 主，取第一个有密钥的）。界面 `UsageLine` 在项目里换预设调 `project_update { preset }`。
- **派**（`harness/tools.rs` 的 `delegate`）：`kind` = `read` / `work` / `review`。`work` 的 `paths` 经 `Env::work_areas` 换成真路径（`Files::writable_area`），同一批里重叠的在 `run_all` 里拒；子代理的 Env 包一层 `Scoped`，项目工具走 `Env::project_scoped(…, only)`：`ChatEnv` 用 `Files::with_only` 收窄（`resolve_write` 拒范围外的；`shell::fences` 把项目改成只读、只放开 `only`；「工」不弹出沙箱的卡、不放开提交）。`review` 的任务后面接 `Env::round_diff()`（`undo::Recorder::diff`）。模型：`Env::crew()` 交回「工」「审」的模型和想多深。工具箱 `Toolbox::worker` / `reviewer`（`crew_with`：子代理那一份去掉 `web_search`，加 `WORKER_PROJECT` 的八个或前五个只读的）；系统提示 `prompt::crew_system`。
- **任务板**：`Event::Board(BoardItem)` → `LiveView.board`（同一格原地换）→ `Outcome.board` → `body.board`；前端 `Reply.tsx` 的 `Board`。
- **提醒**（`harness::run`）：工具箱能写文件、轮数上限 ≥ `NUDGE_MIN_ROUNDS`（10）的一回：过半还没改过（`ACTIONS` 成功或派过 `work`）提醒一次；离上限 `WRAP_ROUNDS`（2）轮提醒一次收尾。接在那一批最后一个结果后面。
- **同一个项目排队**（`project/workers.rs`）：进程里一张表「项目 → 拿着笔的对话、标题、拿了几次」。`ChatEnv::hold` 在第一次改文件（`act` 里除了 `read_notebook`，和出新文件的引擎工具）时 `take`，拿不到在状态行写「等「…」改完这个项目的文件」，点停交回错；`ChatEnv.pen` 随这一回结束放下。
- **关窗口不退出**（`window.rs`）：`WindowEvent::CloseRequested` 主窗口 `prevent_close` + `hide`；`RunEvent::Reopen` 显示；自己的菜单（默认菜单换掉「退出」），⌘Q → `window::quit`（`Runs::count` > 0 用对话框问）；`ExitRequested { code: None }` 挡掉；`RunEvent::Exit` 先 `window::drain`（`Runs::stop_all`，最多等 4 秒）。对话历史用 `chat_running` 每 1.5 秒取在跑的。
- 模拟模型：项目里说「小工具」「分头」→ 一批两个 `delegate work`（`tools/count.py`、`tests/test_count.py`）→ `bash_run` 跑测试 → `delegate review` → `bash_run git add && git commit` → 一句话；「工」照划给它的第一块 `write_file`，「审」数改了几个文件交「结论：通过」（`brain.rs` 的 `crew_turn`）。前端 `mockChat` 的 `crewReply` 照这个样子走、带任务板。

## 后台命令、截本机网页、预览窗、提示词库（2.0.0 第 8 期，`decisions/0055`、`0058`）

- **后台命令**（`project/background.rs`，工具 `bash_background`：start / read / stop / list）：进程里一张表，一条命令一个线程跑 `sandbox::run_with`（和 `bash_run` 同一套沙箱、环境、进程组）。模型起的这一回结束停（`chat/run.rs` 在 `harness::run` 之后 `stop_owned(对话)`），一段对话最多 `PER_ROUND`（4）个；`keep` 的跨回合，一个项目最多 `KEPT_PER_PROJECT`（4）个，`window.rs` 的 `drain` 先 `stop_all`。表有变化经 `on_change` 发 `pith:background`（项目 uid）；命令 `project_background`、`project_background_stop`；前端 `chat/Background.tsx` 画在项目对话顶上。
- **截本机网页**（`project/page.rs` + `page.js`，工具 `page_screenshot`，只读、要能看图的模型）：`osascript -l JavaScript` 开屏幕外的 WKWebView；`page::RULES`（WebKit 内容规则：先挡一切，再放开 localhost、127.0.0.1、[::1]、data、blob、about）开页面前装上；`page::local_url` 认地址。图经 `gateway::images::save` 存、随工具结果交给模型。
- **预览窗**（`preview.rs`，窗口 `preview`，权限 `capabilities/preview.json` 只有 `core:default`）：`preview_open` 建或换地址（`pith:preview`）；页面 `index.html?window=preview&u=`（`preview/Preview.tsx`）先调 `preview_guard`（`with_webview` 拿到 WKWebView，编 `preview::rules()` = `RULES` 加 `tauri:`、`ipc:`、`asset:`，装到 `userContentController`），装好才放 iframe；`preview_browser` 用 `/usr/bin/open` 开本机地址。交付卡 `kind = page` 带 `url`（`Delivery.url`）。
- **提示词库**（`prompts.rs`，表 `prompts`）：`prompt_list`、`prompt_save`、`prompt_update`、`prompt_delete`。前端 `Composer` 的 `/` 单子（命令后面一组、最后「存成提示词」）、`app/Palette.tsx`（一组「提示词」，名字和正文都搜；`PromptEdit` 改名、改、删）；⌘K 选了经 `pith:compose`（`{text}`）填进输入框。
- 模拟模型：项目里说「网页」→ `write_file index.html` → `bash_background start keep` → `page_screenshot` → `deliver page`；「停掉」→ `list` 再停在跑的。

## 命令行 `pith`（2.0.0 第 4 期，`decisions/0055`）

- 外面的 Agent（Claude Code……）在项目文件夹里查站主的知识库。代码在 `src-tauri/src/cli/`（`run(参数, Ctx)` 交回退出码和字，测试直接调），入口 `src/bin/pith.rs`；Cargo 里叫 `pith-cli`（App 的可执行文件已经叫 `pith`，`autobins = false`、`default-run = "pith"`），`scripts/install-cli.sh` 装成 `~/.local/bin/pith`：`pnpm app:install` 装完 App 跟着装正式版，`pnpm cli:install` 装调试版（读 `~/Pith Dev`）。数据目录照 `paths.rs`。
- **只读**：主库 `SQLITE_OPEN_READ_ONLY` + `mode=ro` + `query_only`，`search.db` 也 `mode=ro` 挂上；`search.db` 还没有知识库的索引（`kb_fts`、`kb_vecs`）就在内存里临时建一份。库的版本和命令对不上就停（旧库叫开一次新 Pith，新库叫重装）。WAL 的 `-shm` 是 SQLite 读的时候要的，别的文件一个不碰（测试比修改时间和摘要）。不带密钥、不联网、不花钱：本机模型 `LocalModels::passive()`，服务开着才用，不替它启动。
- **认项目**：从当前文件夹往上找 `.pith/project.json`；找不到拿真路径对每个项目的主文件夹和挂的文件夹（最长的那个）。不在项目里：一句话、退出码 2；用法错 64。**范围**只是项目引用的、还在的库：`find`（`kb::retrieve::search`，空范围不查）、`read`（`P` 和 `M` 都先查在不在范围里）、`file`、`cite`、对照译文都一样；空的什么都查不到、说去「设置 › 项目」勾。
- `kb file`：种进来的本机文件和文献库的 PDF 用 `cp -c` 克隆进 `materials/M<号>-<原名>`（克隆完去掉只读），一样的再拿一次是同一份；没有原件的写 `M<号>-<标题>.md`（每段带 `[P123]`）。只交回相对路径。`lib cite`：`word::csl::items_csl`；`--format text` 是简单的一行（作者. 年. 题名. 出处.），排版引擎在前端，命令行用不了。
- 用法只有一份：`src-tauri/defaults/skills/pith/SKILL.md`（编进 `cli::SKILL`）。

## 技能和 ASK 卡（2.0.0 第 5 期，`decisions/0047`、`0055`）

- **插件是文件夹**：`src-tauri/defaults/plugins/<名字>/.claude-plugin/plugin.json`（照 Claude Code 的格式，多一节 `pith`：中文名、图标、必带不必带、哪些工具或哪个引擎），技能在 `skills/<名字>/SKILL.md`，`plugins.rs` 编进 App（`include_str!`）。九个：`basic`、`kb`、`library`、`web`、`project`、`pdf`、`files`、`word`、`excel`。`TOOLS` 里每个工具的 `plugin` 就是这些英文名，引擎的分组经 `plugins::of_engine`；给模型看的是中文名。没有插件库的界面。
- **技能**：三处——自带插件的（名字 `插件:技能`，现在只有 `project:write-skill`）、站主的 `数据目录/skills/<名字>/SKILL.md`、项目里的 `skills/`、`.claude/skills/`、`.agents/skills/`（`project/skills.rs`）。读的时候：一份最多 64 KB、一处最多 200 个；软链接指到同一份只算一次；项目的真实路径不在主文件夹里的不认。名录（名字 + 一句话，顺序固定）进系统提示：自带和站主的在第一块（工具箱有 `load_skill` 才放），项目的接在项目层后面；`load_skill` 读全文（子代理没有）。站主在输入框打 `/名字`，这一句前面加上那份技能（`chat::run::you_body`）。站主的技能进整库导出、恢复时不覆盖已有的；每天的备份只备数据库，不含它们。
- **提议写技能**：`propose_skill`（项目插件，只在项目里）整理名字（小写、`-`）和正文、查像不像密钥（改写自 Peck 的 `skill_propose.rs`），只交回一张卡（`body.skill`）。站主点「存」（`chat_skill_save`）才写 `skills/<名字>/SKILL.md`（三处里已经有同名的就换那一份），写前再查一遍密钥、不跟着软链接写到外面。
- **ASK 卡**（`harness/ask.rs`）：`ask_user` 的参数照 Claude Code 的 AskUserQuestion（`questions[1–4]`：`question`、`header` ≤ 12 字、`multiSelect`、`options[2–4]` 带 `label`、`description`、可选 `preview`），旧的 `question + options` 照样认。一批工具里先跑别的，再一张张过闸门 `Env::ask(Gate)` → `Answered`（结果是「站主回答了：〈页签〉问题 → 答案」，同一回接着写）/ `Interrupted`（点停、退出：`waiting`，停在这次调用上，不把结果接回去）/ `Retired`（站主直接发了新消息：结果是「没回答」，同一批后面的卡记「没给站主」）/ `Unavailable`（测试、命令行）。一回（站主上一句以来）最多 5 次，问的不算打转。子代理没有 `ask_user`。
- **App 里的闸门**（`chat::run::ChatGate`）：先把这一回存成一条消息、卡片和这一批的结果存进 `chat_asks`，`LiveView.ask` 亮出卡片，每 80 毫秒看一次回答和停；等着时不发请求。答了（`chat_answer`）：正在等就把回答交给它；App 重开过、点过停的从库里的卡接着开一回（`resume_of`：历史 + 这一批的结果），写完并进同一条消息（`resumed`）。`chat_send` 先 `retire`：等着的卡记成没回答、补进 transcript。
- 用到 ASK 卡的：`/init`（一张卡问完名字、短名、类型、位置和这种类型要问的几句）、提议交接、引擎花钱前问（`AskCard::spend`，只有「允许 / 不要」，只在等着的这一回里问，不存进库；答「允许」带 `yes` 再调一次）。
- **界面**：`AskPanel` 替掉输入框（页签、最后一个「核对」、一题单选点了就交；数字键、↑↓ ←→ ↵；「其他」、预览和记一句、「跳过，直接说」）；问过的在回答里留一行淡字（`AskedLine`），旧的问题卡照旧画。卡片出来、跑了一分钟以上的回答写完而窗口不在前面时，发系统通知（`tauri-plugin-notification`），点了回到那段对话。

## 引擎（2.0.0 起，agent-engine，`decisions/0053`）

- 所有引擎在一个公开仓库 `../agent-engine`（MIT，一个版本号、一个 tag）。**程序自己调的**（阅读器的查找和导出、入库读 PDF、抓取和取正文、知识库读文字文件、概念研究的 Mathpix）照旧编译进来：`src-tauri/Cargo.toml` 钉 `engine-core`、`engine-pdf`（`pdfium`、`fake`；测试另开 `samples`）、`engine-web`（`render`）、`engine-txt`，都是同一个 tag。
- **模型用的工具**走装好的 `engine` 命令（`~/.local/bin/engine`，`agent-engine/scripts/install.sh`）：`engines.rs` 第一次用到时跑 `engine version`、`engine tools` 读清单（读成了这次启动就用这一份；没读成不记死，过 10 秒再试），挑出**不改文件、不出新文件**的（`effects.writes = none`）；网页引擎不给（「联网」插件自己的 `web_*` 存快照、编段落号）；花钱的只给 Pith 会算钱的 `pdf_mathpix`（过月上限），只在正式版给，引擎以后出的别的花钱工具先不给。和固定工具重名的让给固定的。清单里 Pith 读不懂的工具、和清单对不上的覆盖，只丢那一个。按引擎分组成插件（PDF、文件、Word、表格），排在固定的工具后面，顺序照清单。重装 `engine` 出了新工具，重开 Pith 就有，Pith 不用改。
- **调用**：`engine call <工具> @参数 --json --context -`（`engine-core::runtime`），context 交 App 名、允许读的文件（模型写的 `PDF-12`、`FILE-3` 由 `engines::resolve` 换成真路径，只放这几个）、Mathpix 的密钥（只在 `pdf_mathpix` 时）、账本（正式版共用的、开发版不记、测试在数据目录）、Pith 的覆盖（说明里怎么写 file、`pdf_read` 的默认和上限）。附件放在每次调用自己的临时文件夹：页图存成 `chat-images/` 里的文件，文字附件接在结果后面；结果里的真路径换回编号。停止按钮先 SIGTERM，几秒后强行结束；一次调用最长 10 分钟。问版本、读清单 15 秒没回应就放弃。
- `engine` 没装、比 `MIN_VERSION` 旧、清单读不出：对话里没有引擎工具，系统提示和工具结果里也不提它们（`engines::has`）；装好以后下一句话就有；「设置 › API 接口」最下面一行 engine 的圆点和版本，没装时给安装命令。
- `kb_search` 命中 PDF 的段落自动附的页图是程序自己画的（`pdf::tools::page_image`，不走命令）。
- 测试：`Toolbox::main()` 在测试里用编进来的 engine-pdf、engine-txt 的清单（`engines::built_in_manifest`），不看装没装；真调引擎的几个测试用装好的 `engine`：没装、比编进来的旧就不过（先在 agent-engine 跑 `./scripts/install.sh`），`PITH_SKIP_ENGINE_TESTS=1` 才跳过。

## PDF（1.2.0 起交给 engine-pdf，`decisions/0042`）

- **一处接线**：`src-tauri/src/pdf/`。`pdf::pages` 读整份（先取每页文字层，再把没字的页按顺序在本机 Vision 识别，有上限、能停）；`pdf::fetched_text` 给下载、取回的 PDF（最多现场识别 40 页扫描页，页和页之间放换页符 `\f`）；`pdf::mathpix` 是 Mathpix（报价、上传、等、下载、删副本、记账都在引擎）。页码一律是物理页码（从 1 起），页标签另给。引擎的 `Document` 不跨线程。
- **谁用**：`research/content.rs`（事实调查、对话的 `web_fetch`、概念研究的「查文献库」都经它）；联网取回的 PDF 按换页符分页切块，`web_blocks.page` 记页码，给模型看时换页说「（第 3 页）」，页边注写「第 3 页」；概念研究解析 PDF（Mathpix 或本机）。
- **PDFium**：engine-pdf 开 `pdfium`（补连字、中文框），静态库由 `scripts/pdfium.sh` 从 agent-engine 的 `local/pdf/pdfium/` APFS 克隆到 `src-tauri/vendor/pdfium/`（不进 Git），`.cargo/config.toml` 的 `PDFIUM_STATIC_LIB_PATH` 指过去；`pnpm check`、`app:dev`、`app:build`、`app:install` 先跑它。
- **文献库的 PDF 都能搜（第 2 期）**：`pdf::store` 把每份 PDF 每页的字按文件的 SHA-256 存在 `数据目录/pdf-text.db`（以 `pdftext` 名 ATTACH 到主连接；派生但识别贵：不进备份、和 `search.db` 分开，表变了改 `VERSION` 整个重读）。`pdf::index` 起一条后台线程（`pith-pdf-index`），一份一份、一页一页读文献库里不在回收站的 PDF（文字页直接取，扫描页本机识别），读一页存一页，关了 App 再开从下一页接着读；没得读就每分钟看一次。暂停记在设置 `pdf.index.paused`。按词的索引 `search.pdf_fts(body)`（rowid = `pdftext.pages.id`，分词同文献库），`search.db` 重建了就从 `pdf-text.db` 重建它。
- **文献库搜索**：`library::items_list` 把 PDF 里命中的页并进来（`ListRow.pdf_hit`：附件、物理页、页标签、那一页里的一句、一共几页），只在 PDF 里命中的排在标题、作者命中的后面；列表行下面一行「第 47 页 · …」点开阅读器到那一页（`Reader` 的 `page`、`ReadContext(id, page)`）。设置 › 知识库与检索「文献库的 PDF」看读到哪、暂停（`pdf_index_status`、`pdf_index_pause`）。
- **对话里的 PDF 工具（第 2 期；2.0.0 起走 `engine` 命令，见「引擎」，下面说的覆盖照旧）**：给模型 `pdf_info`、`pdf_read`、`pdf_render`（第 3 期）、`pdf_find`、`pdf_outline`、`pdf_annotations`、`pdf_mathpix_quote`、`pdf_mathpix`（插件组「PDF」；说明和参数从引擎的清单来，按工具名覆盖：`pdf_read` 默认不附页图、要时一次最多 8 张（1.3.2 起）、默认本机识别；别的都关掉）。文件写 `PDF-12`（附件号），只放行文献库里的 PDF；`library_search` 列出每条的 PDF 编号和 PDF 里命中的页，`library_item` 列出 PDF。Mathpix 先查月上限，引擎说要问的这一版不在对话里问、直接不调；密钥真要识别时才读。子代理有只读的几个，没有 `pdf_mathpix`。概念研究「查文献库」读后台已经存下的字（含扫描页）。
- **PDF 进知识库（第 3 期）**：`kb::pdf`。文献库的 PDF「种进知识库」是一份材料（`source_kind = attachment`、`source_ref` = 附件 id；一大半页是本机识别的算「扫描件」，别的是「全文」）：文献库详情里附件旁边「种进知识库」、右键集合或选中的文献「种进知识库…」（集合是种的时候有的 PDF，一次性的，站主 2026-11-29 定）、知识库「种进来」的「文献库的 PDF」一组（`kb_plant_pdfs`、`kb_candidates`）。块从 `pdf-text.db` 切：PDF 的字一行一行，先按短行认段、行接起来（西文行尾连字符去掉），再照别的材料并短拆长，**块不跨页**，记附件、物理页码（`passages.pdf_page`）、页标签（`page`）。章是 PDF 目录（`pdftext.outlines`，后台读时存）的第一层，没有目录 40 页以内一整份、再长每 20 页一章。后台还没读完的先种着（0 块），种进来的后台先读，读完了切块、补向量（`kb::pdf::on_pdf_ready`）。引用 `[P123]` 的页边注带附件和物理页码，「在阅读器里打开」跳到那一页；`kb_passage_marks` 在那一页上用引擎的 `find` 找这一段的字（整段，找不到就开头、结尾各一句）交回框，阅读器亮出来。`kb_search` 给模型的每段写「PDF-12 物理第 5 页」。
- **页图给能看图的模型（第 3 期）**：`gateway::images`。工具结果（`Part::ToolResult.images`）带页图，图存成文件（`数据目录/chat-images/<sha256>.jpg`，对话里只记 SHA-256，下一回 `hydrate` 读回来、没了就换成一句说明）；一次请求最多带最近的 16 张；看不了图的模型（DeepSeek，`ModelSpec::vision`）没有 `pdf_render`、`pdf_read` 没有图的参数，对话里有图也去掉。三家的编码：Anthropic 的 `tool_result.content` 是几块（文字、说明、图），OpenAI 的 `function_call_output.output` 是几项（`input_text`、`input_image`），Gemini 在 `functionResponse` 后面跟说明和 `inlineData`（真接口各跑过一次，`live_page_images`）。什么时候给图（站主 2026-11-29 定）：模型要时（`pdf_render` 一页，`pdf_read` 加 `images` 一次最多 4 张），加上 `kb_search` 命中文献库 PDF 的段落自动附那几页（一次最多 4 张）。
- **阅读器（第 4 期）**：`src/reader/` 用 engine-pdf 的 Web 套件：`EditorViewer` 看 PDF（页标签、缩放、查找结果的框），`AppMarks` 把库里的标注画在页上、画标注的工具画完交回草稿（不写文件），Pith 存进库再交回去画（`marks.ts` 两边换）。七种标注：高亮、下划线、删除线（选字；选择工具时选字出浮动工具条）、便签（点一下）、文本框（拖一个框，字在右边的列表里写）、手绘、形状（矩形、椭圆、直线、箭头）；便签、文本框、手绘、形状能拖着挪（`AnnotationPatch.moved`）。PDF 文件自带的标注（Zotero 导入时的 `is_external`）由 PDF.js 自己画，列表里只读。查找走 `reader_find`（Rust：engine-pdf 的 `find`；后台读完的 PDF 只查文字页和识别的字里对得上的扫描页，新的一次停掉上一次）。左边一栏目录（`readOutline`）、缩略图（`renderThumbnail`，看得见才画），只看。引用点开（`read(附件, 页, 段落)`）用 `kb_passage_marks` 的框 `spotlight`。「导出带标注的 PDF」（`annotations_export`，`reader::export`）：库里的标注换成引擎的 `Plan.add`、`edit::apply` 另存到站主选的地方，再用系统程序打开；原文件不动，有密码的要先去掉密码。阅读位置记页码和缩放。
- **整理页面、表单、签名、密码（第 5 期）**：都在阅读器「⋯」里，改出来的另存成**同一条文献下的新附件**（`reader_save_copy`，`reader::copy`：标题后面写「整理过」「填好的」「签好的」「去掉密码」），存好就打开那一份，提示条上能「回原来那份」。原附件和它的标注不动；库里的标注复制一份跟着页走（`page_map`：删掉的页上的不带，复制的页每份都带，转了的页坐标不用改），附件的标签、独立附件的集合也带上；新附件 `nudge` 后台读字。整理页面是盖住阅读器的一层（`Organize.tsx`：套件的 `PageOrganizer` 删页、转页、拖动排序、插入本机的另一份 PDF（`reader_source_read` 交回字节画缩略图），`OutlineEditor` 改目录，改过的目录页码换成新文件的）；有表单的调了页序引擎要先烧平，Rust 自动烧平、提示站主。表单直接在页上填（PDF.js 画的控件），签名（`Signature.tsx`：手写、打字、图片，存在 `signatures` 表里能再用）交给套件的 `insertSignature`；页上有没存的表单、签名时底下一条「存成新附件」「放弃」（放弃 = 重新打开这一份），关阅读器先问。存的时候 `capture(fields)`（字段来自 `reader_pdf_info`，改了 PDF 自带标注时用 `reader_pdf_annotations` 认出是哪一条）。设密码另存到站主选的地方（`reader_lock_export`，不进文献库，站主 2026-11-29 定；「打开就要密码」时权限密码随机生成，引擎要两个不一样）。有密码的 PDF 打开时问密码（`PasswordPrompt`），密码只在这次打开时记在内存里、每次调用交给 Rust（`Zeroizing`）；有密码的（含只设了权限密码的）只能「去掉密码」另存一份（要权限密码），整理、签名、导出等先去掉密码。
- **界面排查（第 6 期）**：所有弹出层一套定位（`src/shared/controls.tsx` 的 `useAnchoredPop`）：贴着按钮或右键的那一点，放不下翻过去，按内容定宽（量排版的宽：出场动画缩着 0.985，`getBoundingClientRect` 会短几个像素）、收在窗口里，高出来的自己滚；下拉框和菜单（`Menu`）、右键菜单、输入框的 `/@#` 单子（放在 body 上）、选模型（方案 `pith` 1.4.0 的两层选框 `Pick`）、用量都用它。藏着东西的外框（`.screen`、`.lib`、设置的枝桠）是 `overflow: clip`，焦点落进藏着的面板也不会把整屏挪走。知识库卡片墙列宽变了时卡的宽跟着慢慢变（`useMasonry`）。
- **Mathpix 的钱**：月上限照 Pith（`Meter::check`），要不要问照引擎（概念研究的确认框每次都问，更严）。引擎记进共用账本 `~/Library/Application Support/engine-pdf/mathpix-ledger.jsonl`（App 名：正式版「Pith」，开发版、测试、指定了数据目录的「Pith（测试）」；`cargo test` 记在数据目录的 `engine-ledger/`）；`agent::usage::Ledger::all` 把 Pith 自己名字的行读进来（用途「PDF 识别」），用量圈、月上限照算，Pith 不另记。概念研究的模拟模式用引擎的 `FakeTransport::echo()`；对话里的 `pdf_mathpix` 2.0.0 起只在正式版给（开发版、测试没有）。

