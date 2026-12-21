# 数据库结构

列、类型、索引、外键以 `src-tauri/migrations/*.sql` 为准，当前库是第 41 版。这里记录数据位置、表的地图、约定和不变量。migration 的规矩见 `CLAUDE.md` 规则 5，为什么这样存见 `docs/decisions/data.md`。

## 数据放哪

两个根：数据目录放库、派生数据和缓存；Studio 放站主的文件。

- 数据目录：正式版 `~/Pith/`，调试构建 `~/Documents/Sandbox/Pith Dev/`，`PITH_DATA_DIR` 可覆盖（`src-tauri/src/paths.rs`）。
- Studio：设置 `studio.home`；没设时正式版（发布构建、数据目录是 `~/Pith`）是 `~/Documents/Studio`，其余默认 `<数据目录>/Studio`（`src-tauri/src/studio.rs`）。正式目录的限制见[数据决定](decisions/data.md#两个根)。

### 数据目录

| 位置 | 内容 | 备份 / 整库导出 |
| --- | --- | --- |
| `library.db` | 主库，下面所有表；版本在 `PRAGMA user_version`，WAL，`foreign_keys = ON` | 备份带主库文件；整库导出不带文件，带转储的 `library.json`（见[约定](#约定)最后一条） |
| `search.db` | 派生：文献库 FTS（`docs`）、原文层（`kb_fts`、`kb_vecs`）、PDF 页文字索引（`pdf_fts`）、Studio 文件记录（`studio_files`）、词索引（`studio_fts`）、笔记向量（`studio_vecs`）和脉的线的原样写法（`studio_links`）；删了重建，不写 migration，以 `search` 名 ATTACH；启动时版本（`search.rs` 的 `SEARCH_VERSION`，现在 6）或文档集合对不上就重建 | 不带 |
| `pdf-text.db` | 派生但识别贵：每份 PDF 每页的字（`files`、`pages`、`outlines`、`ocr_lines`），按文件 SHA-256 存（`files.status`：`reading` / `done` / `locked` 要密码 / `failed` 打不开 / `missing` 暂缺），同一文件的几个附件共用；`user_version`（现在 2）变了整个清空重读；以 `pdftext` 名 ATTACH；不和 `search.db` 合并是因为重建索引不该丢识别结果 | 不带 |
| `cache/text/<前2位>/<sha256>.txt` | 从网页、本机文件原件抽出来的正文，能从原件重抽 | 不带 |
| `chat-images/` | 给模型看的页图，按 SHA-256 存 | 不带（能从 PDF 重画） |
| `backups/`、`exports/` | 自动备份、整库导出 | 不进表 |
| `snapshots/<项目 uid>/…`、`snapshots/studio/` | 项目和 Studio 的影子 git 仓库；Studio 的撤回记录在 Studio 的 `.pith/log.jsonl` | 不带 |
| `agent/usage.jsonl` | 用量账本（不在库里：恢复旧备份不抹掉花过的钱） | 不带 |
| `agent/usage-held.jsonl`、`agent/usage.lock` | 各进程正在路上的占额（每行一笔：进程号、进程内编号、金额、用途、时间）和它的排他文件锁，App 和本机 MCP 共用，见[模型网关](architecture.md#模型网关) | 不带 |
| `format/plans/` | 学校规范排版（`pith_format_plan`）的计划（规范在 Studio `Skills/pith-format/规范/`） | 不带 |
| `intake/` | 拖进来拿不到路径的入库文件暂存 | 不带 |
| `mcp-tunnel.pid` | 正式版云端 MCP 的 `cloudflared` 进程号 | 不带 |
| `service.json` | Word 本机服务的端口和令牌，0600 | 不带 |
| `Trash/` | 只在非正式版：永久删除的原件放这里（正式版进系统废纸篓） | 不带 |

旧数据目录若有 `snapshots/studio/rounds.json`，原文件留存，不参与新的日志读取和撤回；无法可靠地把重叠的技能快照追溯成 Studio 日志。影子仓库及现有 Studio 日志照常使用，无需数据库迁移。

### Studio

| 路径 | 放什么 |
| --- | --- |
| `Library/<条目号>/<作者 年份 题名>.<扩展名>` | 文献原件（`originals.rs`）；没有父条目的附件在 `Library/a<附件 id>/`。库里记在 `attachments.path` |
| `Sources/Web/<主机名>/<标题>.html` + 同名 `.assets/` | 取回的网页和它的图（`sources.rs`）。库里记在 `web_pages.path`、`web_images.path` |
| `Sources/` 下别的（如 `Sources/Files/`） | 站主和各家放的原件，原文层原地读、不复制（跳过隐藏文件、`.assets/`、软链接）。库里记在 `kb_files`（`path` 绝对路径，`copy_path` 相对 Studio）；从文件里抽出的图放同名 `.assets/`，记在 `kb_images.path` |
| `Chats/Pith/<日期> <标题> <uid 后 6 位>.md` | Pith 的对话全文（`chat/export.rs`）。头部 `id`、`client`、`model`、`created`、`updated`、`title`、`sources`、`notes`；库里记在 `conversations.path` |
| `Chats/<家>/<saved 日期> <标题>.md` | 外部各家的对话摘要（`pith_save_chat`）。按[客户端分家](requirements.md#studio)。头部 `id`、`title`、`client`、`model`、`started`（有才写）、`saved`、`updated`、`sources`、`notes`、`link`（有才写），正文是摘要 |
| `Skills/<名字>/SKILL.md` | 站主的技能，平铺 |
| `Projects/` | 新建项目的默认位置；项目根的 `.pith/project.json` 记着项目 `uid` |
| `LLM/` | 本机服务（向量、重排）的模型、清单、`llmctl.sh`，归站主，Pith 只读 |
| `CLI/` | 命令行工具：`codex/`、`bin/`（工具软链接和本机 MCP 的 `pith-mcp` 脚本） |
| `Notes/` | Markdown 笔记，见[写法](decisions/data.md#笔记) |
| `Decks/<名>/` | 演示文稿，一个文件夹一份（文件见下面[演示文稿的文件](#演示文稿的文件)）。只有受控层能写。进 Studio 索引：两份 `.md` 和版号最大的那份 .pptx |
| `Reports/<名>/` | 报告，一个文件夹一份（文件见下面[报告的文件](#报告的文件)）。进 Studio 索引 |
| `Maps/<名>/` | 思维导图，一张一个文件夹（字段详见下面[导图正本](#导图正本)）。进 Studio 索引的只有 `Maps/<名>/content.json`（文件夹里别的文件、`.md` 都不算），外加顶层单个 `Maps/<名>.json` 作兼容入口，两种的导图名都是 `<名>`；只取 `title`、`text`、`content`、`labels` 的字，真主题的 `pith.refs` 写成 `[P12]` 成线；供脉和激活用，普通的 Studio 搜索不找它 |
| `Scripts/` | 本机 Agent 的可复用脚本，见 [Studio 技能](decisions/agent.md#studio-技能) |
| `.pith/write.lock` | GUI 和 MCP 进程共用的 Studio 写锁 |
| `.pith/log.jsonl` | Studio 写入及撤回日志（含设置和 Agent 的技能写入，`kind: skill`）。每行一项操作，路径对应内容哈希，删除用 `null`。超过 4 MiB 时下次写之前换成 `log.1.jsonl`（旧的只留这一份，读的时候接在前面） |
| `.pith/reports.lock` | 报告排版、读回共用的锁（`flock`），见[报告的文件](#报告的文件) |
| `.pith/ids.json` | 笔记和对话摘要的每日序号，见[编号规则](decisions/data.md#笔记和对话摘要编号) |

导出范围见[整库导出和恢复](decisions/data.md#整库导出和恢复)。

### 导图正本

- `content.json`：XMind 的 sheet 数组（一张画布一项，`rootTopic` → `children.attached` / `detached` / `summary`），和 `.xmind` 包里的同一份。导入时一字不改；Pith 写过以后是一行紧凑的写法（空白不留），认不得的字段、键的顺序、重复键、数字和带转义字符串的原样写法都留着，改一处只动那一处（`maps/ojson.rs`）。存、导入、Agent 写之前查结构：每张画布有中心主题；主题是对象、`id` 非空且画布内不重复；`children` 是对象，`attached`、`detached`、`summary` 必须是主题数组，其他键的数组也按主题检查，其余值原样保留；概要的 `topicId` 指得到主题；主题最深 200 层。
- 图片在 `resources/`：Pith 插的按内容 SHA-256 前 10 字节（20 位十六进制）起名，同一张图只存一份；导入的照包里的相对路径，可带子文件夹。正本里写 `xap:resources/…`。从 `.xmind` 导入的另带着包里别的文件（`metadata.json`、`manifest.json`、`content.xml`、`Thumbnails/`、认不得的），导出时原样装回。
- 样式值（`style.properties`）一律写字符串，数字字号、边框粗细、线宽存为带 `pt` 的字符串，数字字重存为无单位的字符串；读时数字、字符串都认。
- 画布选项用 XMind 自己的字段：
  - 分支自由布局：sheet 的 `topicPositioning`（`free` / `fixed`）；旧的 `pith.free` 照认，改了换成它。
  - 主题层叠：sheet 的 `topicOverlapping: "overlap"`，没有这个键就是不层叠；只在分支自由布局开着时有用。
  - 同级对齐：中心主题 `style.properties["alignment-by-level"]`（`actived` / `inactived`；没写或 `inherited` 时看画布主题 `theme.centralTopic`）；子主题上的 `inherited` 原样留。组织结构图、时间线、鱼骨图不用它。
  - 自动平衡：只对思维导图。中心主题 `structureClass` 是 `org.xmind.ui.map`（及顺时针、逆时针两种）为平衡，`org.xmind.ui.map.unbalanced` 为不平衡，这时 `rootTopic.extensions` 里 `provider` 为 `org.xmind.ui.map.unbalanced` 那条的 `right-number`（字符串）是右边的一级分支数；`right-number` 在任何结构下都读。
  - 没动过的图这几个键一个不碰。
- Pith 自己的在 sheet、主题的 `pith` 字段：画布的 `palette`（`ink` 纸墨 / `branches` 五色枝）、`background`、`compact`、`line`，画布挂的原文 `sources`（脉上原文点的 key：`item:<条目 uid>`、`source:<材料 uid>`，顺序就是界面上的编号 1、2、3）；主题的 `branchColor`、`fill`、`border`（语义色，样式里同时写当时的色值）、附着主题在 Pith 里拖过的位置 `position`、挂的原文编号 `refs`（`["P12", "W3"]`）。
- 冲突稿：文件夹里多一个隐藏的 `.pith-conflict.json`（`{"from": "<原图名>"}`），不进索引、导出 `.xmind` 不带，改名时去掉。见[思维导图](architecture.md#思维导图)。

### 报告的文件

`Reports/<名>/` 一份报告一个文件夹（`reports/`，为什么这样存见[报告决定](decisions/report.md)）：

| 路径 | 放什么 |
| --- | --- |
| `大纲.md` | YAML 头（模板等）、按顺序链到各章、可写一行 `- 目录` |
| 各章 `.md` | 一章一份，文件名随意，由大纲链接 |
| `参考文献.md` | 引用的条目，章里的引用照它核对 |
| `images/` | 章里引的图 |
| `<名>-vN.docx` | 排出来的第 N 版，站主在 Word 里改的就是它 |
| `.pith/pristine/<名>-vN.docx` | 这一版刚排出来的原样副本（真复制，不硬链接） |
| `.pith/record.json` | 每版一条，在 `versions[]` 里，见下 |

`record.json` 的一条：`version`、`file`（docx 文件名）、`sha256`、`same_as`（引擎比过、内容一样的另存件的 SHA-256）、`fingerprint`（内容指纹，引擎 `readback::fingerprint`）、`template`、`base` / `base_version`（派生模板的来源）、`chapters`（章文件名 → Markdown 的 SHA-256）、`chapter_ranges`（`{file, start, end}`，各章在 Word 里的段号范围）、`typeset_at`、`read_back`（读回过的那份 Word 的 SHA-256；排版前 Word 的 SHA-256 等于它，就当改动已经读回、可以排新版。旧记录里 `wfp` 开头的值不认，再读一次）、`reading`（分批读回的进度：`original_sha`、`user_sha`、`next`，读完去掉）、`pristine_from`（另存稿：这一版没有自己的留底，第一次认定时记下借的是哪份留底，之后读回都用它）。`versions[]` 里可以有没有留底的一版（站主另存的 vN+1，读回时照借来的留底建出这一条）。顶层 `retired`：撤销过的排版里最大的版号（没有就不写），算新版号时算进去，号不再用。排版、读回在 Studio 的 `.pith/reports.lock`（`flock`）上排队，不占笔记写锁。

### 演示文稿的文件

`Decks/<名>/` 一份稿一个文件夹（`decks/`，为什么这样存见[演示文稿的决定](decisions/deck.md)）：

| 路径 | 放什么 |
| --- | --- |
| `大纲.md`、`设计说明.md` | Agent 写的大纲和这份稿的设计规矩 |
| `<名>-vN.pptx` | 交出来的第 N 版，站主在 PowerPoint 里改的就是它 |
| `.pith/pristine/<名>-vN.pptx` | 这一版刚交出来的原样副本 |
| `.pith/draft/r<N>.pptx` | 草稿第 N 次修订；给模型的名字是 `Decks/<名>/草稿-r<N>.pptx` |
| `.pith/draft/base-r<N>.pptx` | 以 rN 起草时底稿的副本 |
| `.pith/text/<日志编号>` | 写 `.md` 之前的原文，撤销用 |
| `.pith/out-<日志编号>/` | 撤交稿时临时挪出来的成品，核对完就没了 |
| `.pith/record.json` | 见下；坏了或缺键时另存成 `record-<编号>.bad`，草稿挪到 `draft-<编号>.bad/` |

`record.json`：
- `versions[]` 每版一条：`version`、`file`、`pristine_sha`（拿来比的原样）、`published_sha`（交稿时的，只有撤稿用）、`missed_base`（交稿断在半路时底稿又变了的那一版，读回那一版以后去掉）、`same_as`（引擎判过内容一样的另存件的 SHA-256）、`fingerprint`（只存着，不拿来判）、`template`、`base`（底稿是哪一版）、`revision`（由第几次修订交的）、`published_at`、`read_back`（读回过的那份的 SHA-256）、`reading`（读回的进度：`original_sha`、`user_sha`、`next` 是「节 → 游标」）、`pristine_from`（借的哪份留底）、`adopted`（没有留底、收下当原样的）、`draft`（由它交的草稿，撤稿时还回去，留最近 5 版的）、`entry`（交稿那条日志的编号，撤稿时核对）。
- `draft`：`current` 和 `undo[]`，每步是 `revision`、`sha`、`template`、`base`（`version`、`sha`、`copy`）、`entry`（日志编号）。
- `name`（稿名，和文件夹名对不上就是站主改过名）、`rename_log`（改名还没记下的那条日志）、`renaming`（正在从哪个名改到哪个名，断了先接着改完）、`previous_names`（以前的名字，后到的旧名文件照它补改）、`index_from`（索引还没跟上的旧名）。
- `retired`（撤掉的最大版号）、`revisions`（修订号的高水位）、`discarded[]`（丢掉的草稿，最近 5 份）、`pending`（提交到一半的日志条目和旧状态，下次拿到锁时补完或退回）。

每份稿的锁是 `.pith/locks/deck-<稿名 SHA-256 前 16 位>.lock`（Studio 的 `.pith/`，`flock`）；日志的 `kind` 是 `deck`。

## 表的地图（53 张）

主库第 41 版共 53 张应用表（不算 SQLite 自己的 `sqlite_*`，`db.rs` 的测试数着）；整库导出剔掉过程表 `import_queue`、`library_steps`，是 51 张。

- 文献库：`items`、`item_fields`、`creators`、`item_relations`、`collections`、`collection_items`、`collection_attachments`、`collection_notes`、`tags`、`item_tags`、`attachment_tags`、`note_tags`、`annotation_tags`、`files`、`attachments`、`notes`、`annotations`、`reader_states`、`duplicate_dismissals`、`signatures`
- 本机 PDF 阅读位置：`local_reader_states`（SHA-256 主键、`state`、`updated_at`）
- 本机 MCP 的撤销步：`library_steps`（`id`、`label`、`forward` 正向 changeset、`refs`、`caller`、`at`），收法见[文献库 ⌘Z](architecture.md#文献库入库备份)
- 导入、补全、入库、设置：`import_runs`、`metadata_lookups`、`item_openalex`、`library_watch`、`import_queue`、`field_sources`、`settings`
- Pith 工具：`tool_access` 按家族和工具保存开关（缺行时的默认见[架构](architecture.md#pith-工具与-mcp)，Pith 写工具的档另存设置键 `agent.permissions`）；`tool_calls` 同一维度的累计调用次数和最近调用时间；`tool_clients` 按家族存客户端最近自报的原名、首次和最近连接时间。三表都随库导出和恢复。引擎工具的开关存在引擎那边（[引擎决定](decisions/engine.md)）。
- 对话：`conversations`、`messages`、`chat_asks`、`chat_evidence`、`chat_summaries`、`prompts`
- 原文层：`knowledge_bases`、`kb_materials`、`passages`、`kb_files`、`kb_images`、`web_pages`、`web_blocks`、`web_images`
- 文本层（书）：`concept_texts`、`concept_units`、`concept_paragraphs`、`concept_alignments`、`concept_aligned_pairs`
- 项目：`projects`、`project_folders`

## 设置键

| 键 | 内容 |
| --- | --- |
| `chat.prompt` | 对话提示词正文。缺省、空串或等于两份退役默认中的一份时，读取内置默认。保存内置默认写空串 |
| `model.slots` | 各用途格子的预设 ID（`chat`、`import`、`subagent_worker`、`subagent_member`、`subagent_auditor`、`map`、`reader`），`model.slots.chat` 指其中的 `chat` 字段。见[模型网关](architecture.md#模型网关) |
| `agent.confront` | 对峙 Hook 开关（`"1"` / `"0"`），缺省为开。见[Agent 循环和对话](architecture.md#agent-循环和对话) |
| `mcp.remote.on` | 云端 MCP 开关，缺省为开 |
| `mcp.remote.host` | 云端 MCP 域名 |
| `mcp.remote.auth` | OAuth 已登记的客户端与授权，刷新令牌只存哈希。恢复时沿用当前库的值，见[恢复规则](decisions/data.md#整库导出和恢复) |
| `skills_seeded` | 已补的自带技能，JSON 数组，每项 `<Studio 路径>|<技能名>|<种入时内容的 SHA-256>`；3.4.0 以前的只有前两段，照认。见[技能](architecture.md#技能) |
| `agent.permissions` | Pith 写工具的档（JSON：工具名 → `Never` / `Ask` / `Auto`）；旧工具名读成新名，保存时清掉退役的。缺的取默认（能撤的 Auto，不能撤的 Ask）。见[工具权限](architecture.md#工具权限) |

## 约定

- 主键整数 + 文本 `uid`（ULID，26 位，按时间可排序）。表之间用整数关联；Word 引文（CSL id）、整库导出、项目文件夹里的记录只认 `uid`。
- 全部 `STRICT`；时间是 UTC ISO 字符串，精确到毫秒（`YYYY-MM-DDTHH:MM:SS.mmmZ`），Zotero 导入的时间保留原值（`.000Z`）；枚举值在 Rust 里校验，不用 CHECK。
- 库里记的 Studio 位置（`attachments.path`、`web_pages.path`、`web_images.path`、`kb_files.copy_path`、`kb_images.path`、`conversations.path`）一律相对 Studio；站主在 Finder 里改名、挪动后认回来时更新。`size` 列是那份文件的字节数（认回来先比大小）。`kb_files.path` 是同一份原件的绝对路径。
- 回收站：`items`、`collections`、`attachments`、`notes`、`annotations` 的 `deleted_at` 只写在直接删的那一行，子附件、笔记随父条目隐藏，恢复父条目自动回来。
- 条目常用字段提成列（排序、搜索、去重走列），全部原始字段另存 `item_fields`，Zotero 字段一个不丢；界面只显示提成列的字段。`items.source`：`zotero` / `bibtex` / `ris` / `csl-json` / `manual` / `lookup`（按 DOI/ISBN 新建）/ `kb`（3.2.0 以前从知识库导入文献库的，只剩旧数据）/ `intake`（入库）。
- 非 Zotero 来源的字段映射成 Zotero 的名字；映射不到的以「格式:原名」进 `item_fields`（`bibtex:howpublished`、`ris:M3`、`csl:genre`）。`source_meta`（JSON，items、collections、attachments、notes、annotations 都有）装来源里没有对应列的原始数据（Zotero 的 `libraryID`、`version`、`relations`、附件的 `linkMode` 等；BibTeX/RIS/CSL 的 `raw`、`warnings`），增量导入靠它。
- 附件 `kind`：`stored` / `linked_file`（已复制进 `Library/`，`original_path` 记原位置）/ `linked_url`（无文件）/ `embedded_image`（`note_id` 指向笔记）；`status`：`ok` / `missing`（文件缺失时 `sha256` 为空，条目照常导入；`Library/` 里找不到的也标 `missing`，回来了变回 `ok`）。`auto_name` 是程序上次起的文件名。`files` 表只用来按内容去重。
- 标注位置和 Zotero 同格式（`position` JSON，PDF 坐标 pt），迁移不转换；App 新建的标注 `source_key`、`import_run_id` 为空。Pith 自己的种类是 `shape`（`rects` 一个外框，加 `shape` = rectangle / ellipse / line / arrow、`width`，直线和箭头另有 `points`）。
- 阅读位置：`reader_states` 以附件号记，附件永久删除时级联删除；`local_reader_states` 以 `kb_files.sha256` 记，保存时淘汰到最近 1000 份。两表的 `state` 都是 Zotero 格式 JSON（`pageIndex`、`scale`、`top`、`left`、`rotation`），都随库备份、导出和恢复，⌘Z 不记。
- `metadata_lookups.changes`（JSON）每处改动：`kind` = fill / conflict，`state` = applied / pending / accepted / ignored / undone / kept。一条文献有几条记录时，详情和「待确认」视图（`metadata::latest`、`REVIEW_IDS`）用还算数的那条：doi.org / Open Library 那条只被之后同类的盖掉，OpenAlex 补旧插的那条被之后任何一条盖掉，挤不掉原来还待确认的；doi.org 那条还有待确认的字段，OpenAlex 不在这几处另起待确认。联网回来时站主已改了 DOI、条目进了回收站，查到的不写（`still_asked`）。设置键 `metadata.enabled`（没有 = 还没问过）、`metadata.auto`、`metadata.email`。`item_openalex` 存条目按 DOI 从 OpenAlex 取到的规范化 DOI（发请求时问的那个；脉画论文引用线只用和条目现在的规范化 DOI 对得上的记录）、`openalex_id`（`W…`，OpenAlex 未收录时为空，防止补旧重复查）、`refs`（JSON 数组：`referenced_works` 的 `W…` 列表）与 `fetched_at`，删条目时外键级联删除，⌘Z 不记它。
- 字段来源 `field_sources.source` 优先级：站主（`user`）> 查到的 = 导入的 > 模型 > PDF 属性；没记来源但有值的当导入的。站主清空的字段也留一行 `user`（值空），谁都不再填。⌘Z 不记 `field_sources`、`import_queue`、`library_watch`、`library_steps`。
- 原文层：只有一层，`knowledge_bases` 只留一行「原文」，`kb_materials.kb_id` 都指它（`kb::layer::home`）；材料没有暂存、没有「进哪个库」。`passages` 的编号 `AUTOINCREMENT`、永不重用（`kb_fts` 的 rowid、`kb_vecs` 都按它）。同一来源只有一份，`(source_kind, source_ref)` 去重在代码里做，没有外键。`source_kind`：`web_page`、`file`、`attachment`、`attachment_gone`（附件永久删掉以后，种过它的材料改成这个，块和物理页码留着、不再跟任何附件走，`kb::pdf::detach_attachment`）、`concept_text` 等，`source_ref` 指回原来的东西（页 id、`kb_files.id`、附件 id、文本 uid）。原件没了标 `kb_files.missing_at`，材料和段落留着。本机 PDF 的 `kb_files.meta.cut` 记段落切自哪份内容（SHA-256），和 `sha256` 不一样时旧段落不开原文件，等新内容读完重切。`passages.attachment_id` 不挂外键：附件删了块还在、物理页码照给，只是点不回阅读器。`kb_materials.chunking`：0 按空行切，1 引擎切。
- Studio 索引（`search.db`，`studio_index.rs`）：`studio_files` 一份文件一行，`kind` 是 note / chat / skill / report / map / deck；.pptx 不读内容，`hash` 由大小和修改时间算，`created` 取最早一版的；笔记头部的 `edits`、`as_of`、`supersedes`（多个用换行连起来）提成列；`created` 是建立时间（头部 `created` / `started` / `saved` / `date`，都没有就用文件的修改时间，脉按时间重放用）。`studio_links(path, kind, target)` 记线的原样写法（`wiki` 双链、`cite` 原文编号、`note` 对话写出的笔记），脉现算时才解析成点。`studio_fts` 三个索引栏：题名（笔记连同头部 `answers`）、结论（`## 结论` / `## Conclusion` 下面那节，中英小标题同一栏，`markdown::section_key`；小标题、围栏的认法和笔记校验同一套 `markdown::structure`，缩进超过 3 格的是代码）、正文，权重 8 : 4 : 1，另有不进索引的 `raw`（原样正文，取片段用）。`studio_vecs` 主键 `(path, slot)`：`slot` 是 `claim` 或 `answers`，笔记的 `claim` 一个向量、整组 `answers` 合成一个向量，分开存。报告、演示的题名栏是文件夹名加标题。导图进这几张表，只供脉和激活；`pith_search`、⌘K 找其余五种。`studio_content(version)` 是 Studio 这几张表的内容版本（`CONTENT_VERSION`，现在 1），单独记：写法变了只把 Studio 重扫一遍，不清原文的词索引和向量（重算要很久）；整遍扫完才写版本，没扫完下次再来。
- 笔记头部 `as_of` 的过期判断只认 `YYYY`、`YYYY-MM`、`YYYY-MM-DD`，年份 1000–9999，月日照历法校验。写坏的按没填处理。见[激活](architecture.md#激活)。
- 联网网页：同一网址同样内容只存一页（`(final_url, sha256)`）；块 id 就是回答里的 `[W12]`；`web_blocks.key` 是 engine-web 的段落编号，重抓内容变了是新的一页、同一段 `key` 不变。
- 文本层：重新解析保持 `concept_texts` 的 id、uid 不变，换掉 `units` / `paragraphs`、重算对齐。对齐是派生的：`concept_alignments.algorithm` 比 App 旧就用两份文本重算。`concept_aligned_pairs` 一对多、多对一写成多行。
- 对话：`messages.parent_id`（0 = 一支的开头，NULL = 老消息按位置接前一条）+ `variant` 表示重答的分支，`conversations.leaf_id` 是正在看的那一支，`history()` 只走这一支。`messages.author` 给站主消息记 `you`，给助手回答记 `pith`。`conversations.skill`、`ref_uid` 两列只有旧对话有值，新对话不写；`ref_uid` 不再读。body 是 JSON，加字段不改表。`chat_evidence` 是派生的（回答存下时从 `transcript` 记）；表里是所有支的，「这一支读过的」从这一支的 `transcript` 现扫。压缩（`chat_summaries`）不改原消息，摘要块存下后不再变。
- 项目：删项目只删记录，文件夹一个字不动；`<项目根>/.pith/project.json` 记着项目 `uid`，启动时扫 Studio 认回来（`docs/decisions/project.md`）。
- 回答 body 里不改表的项：`undo`（一回改了哪些文件）、`plan`、`refs`、`cites`、`rebuttals`（auditor 的反方意见）、`unconfronted` 等，形状在对应代码里。
- 入库：`import_queue` 是过程数据，整库导出不带，恢复后是空的；`library_watch.since` 恢复时改成恢复的时刻。
- `library_steps` 也是过程数据：整库导出不带，恢复时清空（备份里带着的行在整库复制前清掉）；最多留 100 行，超过 7 天的 App 启动时清。
- 设置键、磁盘路径一旦用过不改名（旧库、旧备份、整库导出按名字读），如 `metadata.*`、`model.defs` / `model.presets` / `model.slots`、`studio.home`。退役设置的处理见[数据决定](decisions/data.md#migration-和设置键)。
- 改数据、删东西的 migration 各有升级测试（[测试](testing.md#升级测试每次加-migration-都靠它)）：`0022` 重建 `passages`（编号不变）；`0032` 删旧事实调查的表和列；`0033` 清库（删 13 张废弃表、清空研究数据，只留 `settings`（除 `chat_numbers:*`，对话配置迁进新键）、`prompts`、`signatures`，磁盘上的用户文件原地留）；`0037` 把 `roles` 里 `pith` 那行的提示词和预设迁到 `chat.prompt`、`model.slots`，删 `roles` 表和四列；`0038` 知识库并成原文层（删退役的材料和 `kb_members`、`kb_folders` 等，原文的段落编号不变）。升级前自动备份，标签是 `before-v<要升到的第一版>`（跨过第 33 版的记 `before-v33`，`db.rs`）。
- 备份是主库文件的副本。整库导出 `library.json` 是应用表的逐行转储（剔掉过程表 `import_queue`、`library_steps` 和 SQLite 内部表，51 张），格式随导出时的版本；选 JSON 的原因见[数据决定](decisions/data.md#整库导出和恢复)。Word 引文数据存在 Word 文档自己的数据部件里，主库只提供 `items.uid` 与 CSL-JSON 导出。
