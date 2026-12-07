# 数据库结构

列、类型、索引、外键以 `src-tauri/migrations/*.sql` 为准（现在到 `0032`），本文只写 SQL 里看不出来的：数据放哪、表的地图、约定和不变量。migration 的规矩见 `CLAUDE.md` 规则 5。

## 数据放哪

数据目录：正式版 `~/Pith/`，调试构建 `~/Pith Dev/`，`PITH_DATA_DIR` 可覆盖（`src-tauri/src/paths.rs`）。

| 位置 | 内容 | 备份 / 整库导出 |
| --- | --- | --- |
| `library.db` | 主库，下面所有表；版本在 `PRAGMA user_version`，WAL，`foreign_keys = ON` | 备份和导出都带 |
| `search.db` | 派生：文献库 FTS（`docs`）、知识库（`kb_fts`、`kb_vecs`）、概念研究向量（`concept_vecs`）、PDF 页文字索引（`pdf_fts`）；删了重建，不写 migration，以 `search` 名 ATTACH | 不带 |
| `pdf-text.db` | 派生但识别贵：每份 PDF 每页的字（`files`、`pages`、`outlines`、`ocr_lines`），按文件 SHA-256 存，同一文件的几个附件共用；`user_version` 变了整个清空重读；以 `pdftext` 名 ATTACH；不和 `search.db` 合并是因为重建索引不该丢识别结果 | 不带 |
| `attachments/<前2位>/<sha256>.<ext>` | 文献库文件本体 | 带 |
| `kb/files/`、`web/`、`research/sources/`、`concept/sources/`、`chat-images/` | 知识库本机文件、联网网页快照、概念研究下载器存的原件（目录名是旧的，不能改）、概念研究来源快照、给模型看的页图；都按 SHA-256 存 | 前四个带，`chat-images/` 不带（能从 PDF 重画）；恢复时只认 `DIRS` 里的相对路径（`transfer/stores.rs`） |
| `backups/`、`exports/` | 自动备份、整库导出 | 不进表 |
| `snapshots/<项目 uid>/…`、`runs/<对话 uid>/` | 项目的影子 git 仓库、超 16 KB 的命令输出 | 都不带 |
| `intake/` | 拖进来拿不到路径的入库文件暂存 | 不带 |
| `service.json` | Word 本机服务的端口和令牌，0600 | 不带 |

## 表的地图

- 文献库：`items`、`item_fields`、`creators`、`item_relations`、`collections`、`collection_items`、`collection_attachments`、`collection_notes`、`tags`、`item_tags`、`attachment_tags`、`note_tags`、`annotation_tags`、`files`、`attachments`、`notes`、`annotations`、`reader_states`、`duplicate_dismissals`、`signatures`
- 导入、补全、入库：`import_runs`、`metadata_lookups`、`library_watch`、`import_queue`、`field_sources`、`settings`
- 对话：`conversations`、`messages`、`chat_asks`、`chat_evidence`、`chat_summaries`、`chat_tasks`、`roles`、`prompts`
- 知识库：`knowledge_bases`、`kb_members`、`kb_materials`、`passages`、`kb_files`、`kb_folders`、`kb_images`、`web_pages`、`web_blocks`、`web_images`
- 概念研究：`concept_texts`、`concept_units`、`concept_paragraphs`、`concept_alignments`、`concept_aligned_pairs`、`concept_aligned`（旧，不读不写）、`concept_runs`、`concept_steps`、`concept_cards`、`concept_sentences`、`concept_anchors`、`concept_relations`、`concept_sources`、`concept_rejected`
- 报告：`reports`、`report_versions`
- 项目：`projects`、`project_folders`、`project_tasks`

## 约定

- 主键整数 + 文本 `uid`（ULID，26 位，按时间可排序）。表之间用整数关联；Word 引文（CSL id）、整库导出、项目文件夹里的记录只认 `uid`。
- 全部 `STRICT`；时间是 UTC ISO 字符串，精确到毫秒（`YYYY-MM-DDTHH:MM:SS.mmmZ`），Zotero 导入的时间保留原值（`.000Z`）；枚举值在 Rust 里校验，不用 CHECK。
- 回收站：`items`、`collections`、`attachments`、`notes`、`annotations` 的 `deleted_at` 只写在直接删的那一行，子附件、笔记随父条目隐藏，恢复父条目自动回来。
- 条目常用字段提成列（排序、搜索、去重走列），全部原始字段另存 `item_fields`，Zotero 字段一个不丢；界面只显示提成列的字段。`items.source`：`zotero` / `bibtex` / `ris` / `csl-json` / `manual` / `lookup`（按 DOI/ISBN 新建）/ `kb`（知识库里的网页或本机 PDF 导入文献库）/ `intake`（入库）。
- 非 Zotero 来源的字段映射成 Zotero 的名字；映射不到的以「格式:原名」进 `item_fields`（`bibtex:howpublished`、`ris:M3`、`csl:genre`）。`source_meta`（JSON，items、collections、attachments、notes、annotations 都有）装来源里没有对应列的原始数据（Zotero 的 `libraryID`、`version`、`relations`、附件的 `linkMode` 等；BibTeX/RIS/CSL 的 `raw`、`warnings`），增量导入靠它。
- 附件 `kind`：`stored` / `linked_file`（已复制进文件库，`original_path` 记原位置）/ `linked_url`（无文件）/ `embedded_image`（`note_id` 指向笔记）；`status`：`ok` / `missing`（文件缺失时 `sha256` 为空，条目照常导入）。
- 标注位置和 Zotero 同格式（`position` JSON，PDF 坐标 pt），迁移不转换；App 新建的标注 `source_key`、`import_run_id` 为空。Pith 自己的种类是 `shape`（`rects` 一个外框，加 `shape` = rectangle / ellipse / line / arrow、`width`，直线和箭头另有 `points`）。
- `metadata_lookups.changes`（JSON）每处改动：`kind` = fill / conflict，`state` = applied / pending / accepted / ignored / undone / kept。设置键 `metadata.enabled`（没有 = 还没问过）、`metadata.auto`、`metadata.email`。
- 字段来源 `field_sources.source` 优先级：站主（`user`）> 查到的 = 导入的 > 模型 > PDF 属性；没记来源但有值的当导入的。站主清空的字段也留一行 `user`（值空），谁都不再填。⌘Z 不记 `field_sources`、`import_queue`、`library_watch`。
- 知识库：`passages` 的编号 `AUTOINCREMENT`、永不重用（外面的 Agent 把它写进报告；`kb_fts` 的 rowid、`kb_vecs` 都按它）。`kb_materials.kb_id` 是「家」，一份材料能进几个库（`kb_members`），家一定也在 `kb_members` 里；同一来源全库只有一份，`(kb_id, source_kind, source_ref)` 去重在代码里做，没有外键。`source_kind`：`web_page`、`file`、`attachment`、`report`、`image`、`concept_text` 等，`source_ref` 指回原来的东西（页 id、`kb_files.id`、附件 id、报告 uid）。`passages.attachment_id` 不挂外键：附件删了块还在，只是点不回阅读器。`kb_materials.chunking`：0 按空行切，1 引擎切。启动时做一次的升级由设置 `kb.v11` 标记，别改名。
- 联网网页：同一网址同样内容只存一页（`(final_url, sha256)`）；块 id 就是回答里的 `[W12]`；`web_blocks.key` 是 engine-web 的段落编号，重抓内容变了是新的一页、同一段 `key` 不变。
- 概念研究：保存一次研究 = 一个事务里整份换掉子表；重新解析保持 `concept_texts` 的 id、uid 不变，换掉 `units` / `paragraphs`、重算对齐。对齐是派生的：`concept_alignments.algorithm` 比 App 旧就用两份文本重算（`store::alignment_ensure`）。`concept_aligned_pairs` 一对多、多对一写成多行。
- 对话：`messages.parent_id`（0 = 一支的开头，NULL = 老消息按位置接前一条）+ `variant` 表示重答的分支，`conversations.leaf_id` 是正在看的那一支，`history()` 只走这一支。`messages.author` 是 `you`、角色 uid 或 `task`；body 是 JSON，形状见 `docs/architecture.md`，加字段不改表。`chat_evidence` 是派生的（回答存下时从 `transcript` 记，老对话第一次打开补）；表里是所有支的，「这一支读过的」从这一支的 `transcript` 现扫。压缩（`chat_summaries`）不改原消息，摘要块存下后不再变。`chat_tasks.origin_id`、`reports.conversation` 不挂外键。
- 报告：一段对话最多一份，每改一次多一版（`report_versions`，旧版留着）；`doc` 存原编号。
- 项目：删项目只删记录，文件夹一个字不动；`<项目根>/.pith/project.json` 记着项目 `uid`，挪了地方的文件夹重新挂上时按它认回来。`projects.preset`、`roles.kb`/`roles.skills` 的列留着但不读不写；`roles.model` 存预设 id。
- 回答 body 里不改表的项：`undo`（一回改了哪些文件）、`plan`、`refs`、`board`、`guest` 等，形状在对应代码里。
- 入库：`import_queue` 是过程数据，整库导出不带，恢复后是空的；`library_watch.since` 恢复时改成恢复的时刻。
- 设置键、磁盘路径一旦用过不改名（旧库、旧备份、整库导出按名字读）：`kb.v11`、`metadata.*`、`project.home`、`model.defs` / `model.presets` / `model.slots`、`research/sources/`（概念研究下载器还在用）。
- `0022`（重建 `passages`）、`0032`（删旧事实调查的 `research_*` 九张表、`reports.legacy_run`）不是「只加」的 migration，升级测试单独写（`docs/testing.md`）。
- 整库导出 `library.json` 是全部表的逐行转储，格式随导出时的版本；Word 引文数据存在 Word 文档自己的数据部件里，主库只提供 `items.uid` 与 CSL-JSON 导出。
