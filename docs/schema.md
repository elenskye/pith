# 数据库结构

> 以 `src-tauri/migrations/` 为准，用过永不改；改结构写新编号的 migration。本文详写 v0.1 的 0001–0005（用户 2026-11-08 同意的 4 个取舍），之后的见「0006 以后」。
> 依据：`decisions/0002`（Zotero 迁移）、`0003`（数据目录）、`0006`（Word 引文需要稳定 ID）、`docs/zotero-mapping.md` 第 7 节、Phase 0-A 真实库统计。
> 约定沿用 Pomelo：`INTEGER PRIMARY KEY`、`STRICT` 表、时间为 UTC ISO 字符串（`strftime('%Y-%m-%dT%H:%M:%fZ','now')`）、枚举值在 Rust 校验、版本号在 `PRAGMA user_version`、WAL + `foreign_keys = ON`。

## 4 个取舍（已同意）

| # | 取舍 | 定下的做法 | 后果 |
| --- | --- | --- | --- |
| S1 | 记录 ID | 整数主键 + 文本 `uid`（26 位 ULID，按时间可排序） | 表之间用整数关联；Word 引文、整库导出、将来的同步只认 `uid` |
| S2 | 附件、笔记放哪 | 独立的表（Zotero 把它们也当「条目」） | 约束清楚、查询简单；保留 Zotero key |
| S3 | 字段怎么存 | 常用字段提成列 + 全部原始字段存 `item_fields` | 排序、搜索、去重走列；Zotero 字段一个不丢 |
| S4 | 回收站 | 只在直接删除的记录上写 `deleted_at`，子附件 / 笔记随父条目进回收站 | 与 Zotero 语义一致；恢复父条目时子条目自动回来 |

**字段显示原则**（用户 2026-11-08）：存全不等于显示全。界面只显示提成列的常用字段（标题、作者、日期、期刊 / 书名、DOI、ISBN、语言、摘要、标签、集合）；`item_fields` 里的其余 Zotero 字段默认不显示，v0.2 生成 CSL 时按需映射。

## 表

```sql
-- 文献条目（不含附件、笔记）
CREATE TABLE items (
  id              INTEGER PRIMARY KEY,
  uid             TEXT NOT NULL UNIQUE,          -- 稳定外部 ID（Word 引文里的 CSL id）
  item_type       TEXT NOT NULL,                 -- journalArticle / book / …（Zotero 类型名）
  title           TEXT,
  title_norm      TEXT,                          -- 去标点、小写、全半角统一，去重用
  date_raw        TEXT,                          -- 原文日期（"3/2009"）
  date_sort       TEXT,                          -- 'YYYY-MM-DD'，未知月日为 00
  year            INTEGER,
  container_title TEXT,                          -- 期刊名 / 书名
  doi             TEXT,
  isbn            TEXT,
  language        TEXT,                          -- 原始 language 字段
  detected_lang   TEXT,                          -- 按内容判定（'zh' / 'en' / …），原字段为空时用
  abstract        TEXT,
  extra           TEXT,
  source          TEXT,                          -- 'zotero' / 'bibtex' / 'ris' / 'csl-json' / 'manual' / 'lookup' / 'kb' / 'intake'
  source_library  INTEGER,                       -- Zotero libraryID
  source_key      TEXT,                          -- Zotero key（8 位）
  created_at      TEXT NOT NULL,                 -- 迁移时保留 Zotero dateAdded
  updated_at      TEXT NOT NULL,
  deleted_at      TEXT,                          -- 回收站
  UNIQUE (source, source_library, source_key)
) STRICT;
CREATE INDEX items_doi ON items(doi) WHERE doi IS NOT NULL;
CREATE INDEX items_isbn ON items(isbn) WHERE isbn IS NOT NULL;
CREATE INDEX items_title_norm ON items(title_norm, year);

-- 全部原始字段（保证不丢；含类型专属字段，如 bookTitle）
CREATE TABLE item_fields (
  item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  field   TEXT NOT NULL,
  value   TEXT NOT NULL,
  PRIMARY KEY (item_id, field)
) STRICT;

-- 作者、编者等；中文单栏姓名存 literal，不拆姓名
CREATE TABLE creators (
  id       INTEGER PRIMARY KEY,
  item_id  INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  role     TEXT NOT NULL,                        -- author / editor / translator / …
  family   TEXT,
  given    TEXT,
  literal  TEXT,                                 -- Zotero fieldMode=1
  position INTEGER NOT NULL,
  UNIQUE (item_id, position)
) STRICT;

-- 条目之间的关联（Zotero relations：dc:relation、owl:sameAs …）
CREATE TABLE item_relations (
  item_id   INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  predicate TEXT NOT NULL,
  object    TEXT NOT NULL,
  PRIMARY KEY (item_id, predicate, object)
) STRICT;

-- 集合（文件夹树）
CREATE TABLE collections (
  id         INTEGER PRIMARY KEY,
  uid        TEXT NOT NULL UNIQUE,
  parent_id  INTEGER REFERENCES collections(id) ON DELETE CASCADE,
  name       TEXT NOT NULL,
  source_key TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  deleted_at TEXT
) STRICT;

CREATE TABLE collection_items (
  collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
  item_id       INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  PRIMARY KEY (collection_id, item_id)
) STRICT;

CREATE TABLE tags (
  id   INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE
) STRICT;

CREATE TABLE item_tags (
  item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  tag_id  INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
  kind    TEXT NOT NULL DEFAULT 'manual',        -- manual / automatic（Zotero tag type 0 / 1）
  PRIMARY KEY (item_id, tag_id)
) STRICT;

-- 文件本体：按 SHA-256 存一份（attachments/<前 2 位>/<sha256>.<ext>）
CREATE TABLE files (
  sha256     TEXT PRIMARY KEY,
  size       INTEGER NOT NULL,
  ext        TEXT NOT NULL,
  md5        TEXT,                               -- 与 Zotero storageHash 对比用
  created_at TEXT NOT NULL
) STRICT;

-- 附件记录；文件缺失时 sha256 为空、status = 'missing'，条目照常导入
CREATE TABLE attachments (
  id            INTEGER PRIMARY KEY,
  uid           TEXT NOT NULL UNIQUE,
  item_id       INTEGER REFERENCES items(id) ON DELETE CASCADE,  -- 为空 = 独立附件
  kind          TEXT NOT NULL,                   -- stored / linked_file / linked_url / embedded_image
  sha256        TEXT REFERENCES files(sha256),
  status        TEXT NOT NULL DEFAULT 'ok',      -- ok / missing
  title         TEXT,
  original_name TEXT,
  original_path TEXT,                            -- linked_file 的原始路径
  url           TEXT,
  content_type  TEXT,
  source_key    TEXT,
  created_at    TEXT NOT NULL,
  updated_at    TEXT NOT NULL,
  deleted_at    TEXT
) STRICT;

-- 笔记（HTML）；内嵌图片的 Zotero key 在导入时改写为附件 uid
CREATE TABLE notes (
  id         INTEGER PRIMARY KEY,
  uid        TEXT NOT NULL UNIQUE,
  item_id    INTEGER REFERENCES items(id) ON DELETE CASCADE,     -- 为空 = 独立笔记
  title      TEXT,
  html       TEXT NOT NULL,
  source_key TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  deleted_at TEXT
) STRICT;

-- PDF 高亮 / 摘录（L8）；位置与 Zotero 同格式，迁移无需转换
CREATE TABLE annotations (
  id            INTEGER PRIMARY KEY,
  uid           TEXT NOT NULL UNIQUE,
  attachment_id INTEGER NOT NULL REFERENCES attachments(id) ON DELETE CASCADE,
  kind          TEXT NOT NULL,                   -- highlight / underline / note / image / ink / text
  page_index    INTEGER NOT NULL,
  page_label    TEXT,
  position      TEXT NOT NULL,                   -- JSON：{"pageIndex":0,"rects":[[x1,y1,x2,y2]]}（PDF 坐标，pt）
  sort_key      TEXT NOT NULL,                   -- 页|字符偏移|纵向位置
  text          TEXT,                            -- 被高亮的原文
  comment       TEXT,
  color         TEXT,
  source_key    TEXT,
  created_at    TEXT NOT NULL,
  updated_at    TEXT NOT NULL,
  deleted_at    TEXT
) STRICT;

-- 每次导入的记录与报告
CREATE TABLE import_runs (
  id          INTEGER PRIMARY KEY,
  source      TEXT NOT NULL,                     -- zotero / bibtex / ris / csl-json
  source_path TEXT,
  backup_file TEXT,                              -- 导入前自动备份的文件名
  started_at  TEXT NOT NULL,
  finished_at TEXT,
  stats       TEXT,                              -- JSON：各类数量
  report      TEXT                               -- JSON：缺失文件、跳过项、警告
) STRICT;

CREATE TABLE settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
) STRICT;
```

## 0002：导入补全（Phase 2，`decisions/0009`）

0001 装不下 Zotero 的几类数据，0002 只**追加**表与可空列，不改 S1–S4：

```sql
-- 附件、笔记、标注的标签（kind：manual / automatic）
CREATE TABLE attachment_tags (attachment_id → attachments, tag_id → tags, kind, PRIMARY KEY (attachment_id, tag_id)) STRICT;
CREATE TABLE note_tags       (note_id → notes,             tag_id → tags, kind, PRIMARY KEY (note_id, tag_id)) STRICT;
CREATE TABLE annotation_tags (annotation_id → annotations, tag_id → tags, kind, PRIMARY KEY (annotation_id, tag_id)) STRICT;
-- 独立附件、独立笔记直接进集合
CREATE TABLE collection_attachments (collection_id → collections, attachment_id → attachments, PRIMARY KEY (…)) STRICT;
CREATE TABLE collection_notes       (collection_id → collections, note_id → notes, PRIMARY KEY (…)) STRICT;

ALTER TABLE attachments ADD note_id   → notes      -- 笔记内嵌图片的上级是笔记
ALTER TABLE attachments ADD note      TEXT         -- 旧版 Zotero 附件自带的笔记（HTML）
ALTER TABLE annotations ADD author_name TEXT, is_external INTEGER NOT NULL DEFAULT 0
-- items / collections / attachments / notes / annotations 各加：
ALTER TABLE … ADD source_meta   TEXT               -- JSON：来源里没有对应列的其余原始数据
ALTER TABLE … ADD import_run_id → import_runs      -- 由哪次导入带来（ON DELETE SET NULL）
-- 外键子列索引：attachments(item_id / note_id / sha256)、notes(item_id)、annotations(attachment_id)、
-- collections(parent_id)、collection_items(item_id)、item_tags(tag_id)
```

`source_meta` 的内容：

| 来源 | 内容 |
| --- | --- |
| Zotero，所有类型 | `libraryID`、`version`、`synced`、`clientDateModified`（增量导入用） |
| Zotero，附件 / 笔记 / 标注 | 另含全部 `fields`、`relations`、`creators`（有就存）；上级找不到时的 `orphanParentKey` |
| Zotero，附件 | `linkMode`、`charset`、`path`、`syncState`、`storageModTime`、`storageHash`、`lastProcessedModificationTime`、`lastRead`、快照资源 `extraFiles: [[相对路径, sha256]]` |
| Zotero，标注 | `annotationType`（原始数字），`sortIndexMissing` / `positionMissing` 标记 |
| Zotero，集合 | `libraryID`、`version`、`synced`、`relations` |
| BibTeX / RIS / CSL JSON | `index`（文件里第几条）、`raw`（整条原文）、`warnings` |

**附件 `kind`**：`stored`（Zotero 的 imported_file / imported_url，原 linkMode 在 meta）、`linked_file`（已复制进文件库，`original_path` 记原位置）、`linked_url`（无文件）、`embedded_image`（`note_id` 指向笔记）。`status`：`ok` / `missing`。

**非 Zotero 来源的字段**：类型名、字段名、作者角色都映射成 Zotero 的；映射不到的以「格式:原名」进 `item_fields`（`bibtex:howpublished`、`ris:M3`、`csl:genre`）；日期统一写成 Zotero 两段式「排序值 原文」。

## 0003：管理（Phase 3，`decisions/0010`）

```sql
-- 用户确认「不是重复」的两条文献（item_a < item_b），去重提示不再把它们连在一起
CREATE TABLE duplicate_dismissals (
  item_a     INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  item_b     INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  created_at TEXT NOT NULL,
  PRIMARY KEY (item_a, item_b),
  CHECK (item_a < item_b)
) STRICT;
```

## 0004：阅读（Phase 4，`decisions/0011`）

```sql
-- 每个附件的阅读位置；state 的键与 Zotero 的 .zotero-reader-state 相同
-- {"pageIndex":3,"scale":"page-width","top":612.5,"left":-8,"rotation":0}（top / left 为 PDF 坐标，pt）
CREATE TABLE reader_states (
  attachment_id INTEGER PRIMARY KEY REFERENCES attachments(id) ON DELETE CASCADE,
  state         TEXT NOT NULL,
  updated_at    TEXT NOT NULL
) STRICT;
CREATE INDEX annotations_by_order ON annotations(attachment_id, sort_key);
```

## 0005：联网补全（Phase 5，`decisions/0012`）

```sql
-- 每次按 DOI / ISBN 联网查询的结果与改动
CREATE TABLE metadata_lookups (
  id         INTEGER PRIMARY KEY,
  item_id    INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  identifier TEXT NOT NULL,                -- doi:10.1038/nature14539 / isbn:9780140449136
  trigger    TEXT NOT NULL,                -- import / edit / manual / add
  status     TEXT NOT NULL,                -- found / not_found / failed
  source     TEXT,                         -- crossref / datacite / … / openlibrary
  message    TEXT,                         -- 没找到、失败的原因
  record     TEXT,                         -- JSON：查到的记录（Zotero 字段名）
  changes    TEXT NOT NULL DEFAULT '[]',   -- JSON：[{field, current, found, kind, state}]
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
) STRICT;
CREATE INDEX metadata_lookups_item ON metadata_lookups(item_id, id);
```

`changes` 里每处改动：`kind` = fill（原来空着，自动填）/ conflict（与现有不同）；`state` = applied / pending（待确认）/ accepted / ignored / undone / kept（要撤销时已被改过）。「待确认的补全」= 最近一次查询里还有 pending 的文献。设置存在 `settings` 表：`metadata.enabled`（1 / 0，没有 = 还没问过）、`metadata.auto`、`metadata.email`。按 DOI / ISBN 新建的文献 `items.source = 'lookup'`。

`annotations` 表 0001 就按 Zotero 格式建好了，Phase 4 不改结构：App 里新建的标注 `source_key`、`import_run_id`、`author_name` 为空，`is_external = 0`；删除写 `deleted_at`（可撤销）。1.2.0 第 4 期（`decisions/0042`）新建的种类多了：删除线 `strikeout`、文本框 `text`（Zotero 的名字，位置多 `fontSize`）、手绘 `ink`（Zotero 的 `paths`、`width`，没有 `rects`）、形状 `shape`（Pith 自己的：`rects` 一个外框，加 `shape` = rectangle / ellipse / line / arrow、`width`，直线和箭头另有 `points` [x1, y1, x2, y2]）；表不改。

时间戳从 Phase 3 起精确到毫秒（`YYYY-MM-DDTHH:MM:SS.mmmZ`，即本文开头约定的格式）；Zotero 导入的时间保留 Zotero 原值（`.000Z`）。

## 0006 以后

| migration | 版本 | 内容 | 说明 |
| --- | --- | --- | --- |
| `0006_research.sql` | v0.3 | `research_questions`、`research_runs`、`research_searches`、`research_sources`、`research_facts`、`research_calcs`、`research_conclusions`、`research_conclusion_facts`、`research_steps` | 事实调查（`decisions/0020`）；快照文件在 `数据目录/research/sources/`。2.0.0 第 16 期起冻住、迁成报告（0029）；2.0.3 连同读取一起删掉（0032） |
| `0007_research_fetch.sql` | v0.3 | `research_sources.fetched_via` | 下载失败时改用 Claude 网页抓取（`0023`） |
| `0008_concept.sql` | v0.4 | `concept_texts`（一份解析好的文本：附件 SHA-256、解析器版本、关联的原著）、`concept_units`（篇章节、导读、注释、前后附）、`concept_paragraphs`（角色、引用名、页码与段内分页点、注释引用）、`concept_alignments` + `concept_aligned`（中英对齐）、`concept_runs`、`concept_steps`（含模型原始输出）、`concept_cards`、`concept_sentences`、`concept_anchors`（一句一行：段落号、核对状态、位置、页码、中译核对）、`concept_relations`、`concept_sources`、`concept_rejected` | 概念研究（`0024`、`0025`）；保存一次研究 = 一个事务里整份换掉子表；重新解析 = 一个事务里换掉这份文本的 `concept_units` / `concept_paragraphs`（`concept_texts` 那一行的 id、uid 不变）、重算 `concept_alignments`、重写受影响研究的子表，不加表不加列；评论来源的快照在 `数据目录/concept/sources/` |
| `0009_alignment.sql` | v0.5 | `concept_aligned_pairs`（对齐的段落，主键 `(alignment_id, original_seq, translation_seq)`：一段可以对几段、几段可以对一段，写成多行；按 `(alignment_id, translation_seq)` 另有索引）；`concept_alignments.algorithm`（对齐算法的版本 = `concept_engine::align::VERSION`，旧行默认 1）、`concept_alignments.similarity`（算的时候用了哪个向量模型的语义相似度，没用是 NULL） | 全书对齐：段数不同的章做单调对齐。`concept_alignments.units` 的 JSON 每章多了 `method`（exact / fitted / none）、`confidence`、`low`、`merged`、`unmatched`，旧的 JSON 照样读（按 `aligned` 补）。**0008 的 `concept_aligned`（主键 `(alignment_id, original_seq)`，存不了一对多）从这一版起不再读、不再写**，表留着。对齐是派生数据：读到 `algorithm` 比 App 旧的那一行，就用两份文本重算、存回去（`store::alignment_ensure`）；旧表里属于那份对齐的行这时随旧的那一行级联删掉 |
| `0010_chat.sql` | 1.0.2 | `conversations`（标题、角色 uid、勾的知识库 JSON、`skill` + `ref_uid` 连到那次运行、生长阶段）、`messages`（对话里的位置、作者 = `you` 或角色 uid、body JSON）、`roles`（改过的内置角色和新建的；`kb`、`skills` 两列 2.0.0 第 9 期起不读不写）、`knowledge_bases`、`kb_materials`（库、种类、标题、出处一行、正文、生长阶段、`source_kind` + `source_ref` 指回原来的东西、从哪段对话存的） | 对话、角色、知识库（`decisions/0031`）。只建表；消息 body 的形状见 `docs/architecture.md`「对话、角色、知识库」（1.1.0 起 body 里多了给模型看的 `sent`、`transcript`，不改表）。材料先一库一份，`(kb_id, source_kind, source_ref)` 去重在代码里做；对话删了材料留着（`conversation_id` 置空），知识库删了材料一起删。1.1.0 做检索时加段落块（`passages`）、材料共享 |
| `0011_passages.sql` | 1.1.0 | `kb_members`（材料在哪几个库：`(kb_id, material_id)`，两头都级联删）、`passages`（材料的段落块：`(material_id, seq)` 唯一，角色、段落号、所在的章、页码、正文） | 知识库检索（`decisions/0038`）。一份材料能进几个库：`kb_materials.kb_id` 从这一版起是「家」（第一次种进的库，一定也在 `kb_members` 里；从家里拿掉而别的库还有它时，家换过去，代码里做）；同一来源全库只有一份（代码里去重）。书的块从 `concept_paragraphs` 抄一份（seq 一样，对齐靠它）；别的材料按空行切。只建表；家补进 `kb_members`、并重复、解析好的书迁成全文材料（放进「书架」）、切块由 App 启动时做一次（`kb::store::upgrade`，设置 `kb.v11`），整库恢复后再做 |
| `0012_web.sql` | 1.1.0 | `web_pages`（对话里取回的一页：网址、跳转后的网址、标题、快照 SHA-256 和扩展名、类型、`via`、哪段对话、取回的时间；按 `(final_url, sha256)` 有索引）、`web_blocks`（一页的块：`(page_id, seq)` 唯一，`role` 是 body / heading、在哪个小标题下、正文） | 联网（`decisions/0039`）。同一个网址同样的内容只存一份；块 id 就是回答里的 `[W12]`。快照文件在 `数据目录/web/`。存进知识库是一份 `web` 材料（`source_kind = web_page`、`source_ref` = 这一页的 id），它的段落块从这里的块抄 |
| `0013_pdf_pages.sql` | 1.2.0 | `web_blocks.page`（联网取回的 PDF：这一块在第几页，物理页码；别的是 NULL） | PDF 交给 engine-pdf（`decisions/0042`）。取回的 PDF 正文里页和页之间有换页符，切块时按页分开 |
| `0014_passage_pdf.sql` | 1.2.0 | `passages.attachment_id`、`passages.pdf_page`（段落块出自文献库的哪个 PDF 附件、第几页，物理页码；别的是 NULL） | PDF 进知识库（1.2.0 第 3 期，`decisions/0042`）。文献库的 PDF 种进来是一份材料（`source_kind = attachment`、`source_ref` = 附件 id），块从 `pdf-text.db` 每页的字切、不跨页，`page` 写页标签（显示用）；概念研究从 PDF 解析的书，块也补上附件和物理页码。不加外键：附件永久删掉后块还在，只是点不回阅读器 |
| `0015_signatures.sql` | 1.2.0 | `signatures`（`kind` = text / draw / image，`data` 是 JSON：打的字、手写的几笔、图片的 data URL；`used_at` 最近用过的排前面） | 签名存在 Pith 里能再用（1.2.0 第 5 期，`decisions/0042`）。整库导出、备份照常带上 |
| `0016_web_engine.sql` | 1.3.0 | `web_blocks.key`（engine-web 的段落编号，有索引）、`web_blocks.label`（「〈小标题〉第 3 段」）、`web_pages.rendered`、`web_pages.paper`（文献信息 JSON）、`web_images`（文中的图：`(page_id, seq)` 唯一，网址、说明、`block_id` 在哪一块后面，下载了才有 `sha256`、`ext`，没成记 `error`） | 对话里的联网交给 engine-web（1.3.0 第 2 期，`decisions/0044`）。以前的块 `key` 是 NULL。重抓的网页内容变了还是新的一页，同一段的 `key` 一样：接着读（`from`）、`web_find` 的命中按它对回块。图只下载模型读到的那几段旁边的（一次最多 4 张），文件和快照放一起 |
| `0017_kb_files.sql` | 1.3.0 | `passages.anchor`（引擎给的段落编号，`(material_id, anchor)` 有索引）、`passages.loc`（位置的写法：「〈小标题〉第 3 段」「第 120–135 行」「00:12:03–00:12:30」）、`kb_materials.chunking`（0 是按空行切的，1 是引擎切的）、`web_pages.listing`（引擎说是列表页）、`kb_files`（种进知识库的本机文件：原路径、文件名、格式 txt / markdown / rtf / subtitles / html / docx / doc、存进来的那一份的 `sha256` 和 `ext`、大小、原文件的修改时间、`meta` 引擎读出的 JSON：编码、标题、作者、存下的网页原来的网址 `pageUrl`……；按 `path`、`sha256` 有索引） | 网址和本机文件进知识库（1.3.0 第 3 期，`decisions/0044`）。本机文件是一份材料（`source_kind = file`、`source_ref = kb_files.id`），文件存一份在 `数据目录/kb/files/`（按 SHA-256、只读；跟着整库导出，在导出的 `data/` 里）。块只由种进来写：再种同一条路径按 `anchor` 对回、同样的内容就是那一份。以前的块 `anchor` 是 NULL、`loc` 是空的；以前的材料 `chunking` 是 0，正文改了才换成 1 |
| `0018_kb_images.sql` | 1.3.0 | `kb_images`（知识库里的图：哪份材料、`passage_id` 跟在哪一块后面（图片材料自己那张是 NULL，块删了置空）、`(material_id, seq)` 唯一、`src` 原来写的位置、`caption`、存下的 `sha256`、`ext`，没拿到的记 `error`；按 `passage_id` 有索引） | 书和图进知识库（1.3.0 第 4 期，`decisions/0044`）。图的文件和本机文件存在一起（`数据目录/kb/files/`）。材料的种类多了 `image`（图片，代码里认，不改表）。种进来的 EPUB 是解析好的书（`concept_texts`），`kb_files.meta.text` 记它的 uid，材料的来源是那份书。种进来的网页的图照旧在 `web_images` |
| `0019_kb_folders.sql` | 1.3.0 | `kb_folders`（导过的文件夹：`path` 唯一、上次种进哪个库 `kb`（uid）、`added_at`、`planted_at`）；`kb_files.missing_at`（再导文件夹时发现原文件不在了，文件回来了清掉）、`kb_files.attachment_id`（这份本机文件是文献库里的哪个附件：本机 PDF 导入文献库以后、或者种的时候和文献库里的某份内容一样）；`kb_materials.item_id`（导入文献库建的条目：网页文献页） | 文件夹和导入文献库（1.3.0 第 5 期，`decisions/0044`）。`kb_files.format` 多了 `pdf`（本机 PDF：材料是「全文」、后台读完一大半页是识别的改「扫描件」，块有物理页码、没有附件号）；同样内容的另一条路径记一行、`meta.alias` 指回那一份。本机 PDF 导入文献库以后材料的来源换成那个附件（`source_kind = attachment`），块补上附件号，块和 id 不变。条目的 `source` 记 `kb`、`source_meta` 记哪份材料、信息从哪来 |
| `0020_projects.sql` | 2.0.0 | `projects`（`uid` 唯一、`name`、`slug`（英文短名）、`kind`（code / work / research，挂上的可空）、`root`（主文件夹，唯一，规范化后的绝对路径）、`initialized`（0 / 1：Pith 写了骨架，还是只挂上）、`kbs`（JSON：引用的知识库 uid）、`preset`（可空）、`suggest_handoff`（默认 1）、`created_at`、`updated_at`）；`project_folders`（`project_id` 删项目连带删、`path` 唯一、`writable` 0 / 1）；`conversations.project_id`（可空，项目删了置空） | 项目和初始化（2.0.0 第 2 期，`decisions/0053`、`0055`）。删项目只删记录：对话变成没有项目的，文件夹一个字不动。文件夹里 `.pith/project.json` 记着项目的 `uid`：挪了地方的文件夹重新挂上时按它认回来；记录删了又挂回来沿用原来的 `uid`。默认位置是设置项 `project.home`（`settings` 表；空：正式版 `~/Documents/Studio`，开发版和测试 `<数据目录>/Studio`） |
| `0021_project_tasks.sql` | 2.0.0 | `project_tasks`（`project_id` 删项目连带删、`number`（同一个项目里唯一，接着排）、`title`、`dir`（`tasks/007-short-name`）、`base_commit`（交出去时的 HEAD，没有 Git 是空）、`handed_at`、`taken_at`（接回来、报告种进去了才写）、`report_material`（`REPORT.md` 种成的材料 uid）） | 交接（2.0.0 第 3 期）。编号取库里记的和 `tasks/` 下已有文件夹的最大的加一。交接单和报告是项目文件夹里的文件，这里只记编号和接没接回 |
| `0022_passage_ids.sql` | 2.0.0 | `passages` 重建成 `id INTEGER PRIMARY KEY AUTOINCREMENT`（列、唯一约束、外键、`passages_anchor` 索引都照旧，编号原样抄过去） | 段落块的编号永不重用（2.0.0 第 4 期）：以前删了编号最大的材料，下一份会用掉同样的编号；从这一版起外面的 Agent 把编号写进报告。`kb_images.passage_id` 指向这张表（删旧表时会被置空），先存进临时表、换好再写回。`search.db` 里按编号存的（`kb_fts` 的 rowid、`kb_vecs`）不用动。不是「只加」的 migration，升级测试单独写（`transfer/tests.rs` 的 `passage_ids_survive_the_rebuild`） |
| `0023_chat_asks.sql` | 2.0.0 | `chat_asks`（`conversation_id` 唯一、删对话连带删；`message_id` 这一回存成的那条消息、删了连带删；`call_id`、`card`（JSON：1–4 题）、`results`（JSON：这一批工具的结果，这张卡那一格是占位）、`created_at`） | 等着的 ASK 卡（2.0.0 第 5 期，`0047`「ASK 卡」）：模型调 `ask_user` 时这一回停在闸门上，卡片存这里，退出、点停都还在；答了从这个工具结果接着开一回、续写同一条消息，这一行删掉；直接发新消息也删（那张卡记成没回答）。只建表。夹具 `fixtures/library-v22.json` 是 0023 之前冻结的 |
| `0024_prompts.sql` | 2.0.0 | `prompts`（`uid` 唯一、`name`、`body`、`created_at`、`updated_at`） | 提示词库（2.0.0 第 8 期，`0058`）：从空的开始；最近改过的排前面。整库导出带上（「提示词」）。只建表 |
| `0025_chat_loop.sql` | 2.0.0 | `messages.parent_id`（前一条；0 是一支的开头，NULL 是第 10 期以前的老消息、按位置接在前一条后面）、`messages.variant`（重答的第几版，默认 1）、`conversations.leaf_id`（正在看的那一支的最后一条）；`chat_evidence`（证据账：`conversation_id`、`message_id` 第一次读到是哪一回，都连带删；`key`（`P123` / `W45`，没编号的是 `资料#位置`）、`handle`、`source`、`locator`、`quote`（原话前 200 字）、`tool`、`cited`、`created_at`；`(conversation_id, key)` 唯一）；`chat_summaries`（压缩：`conversation_id`、`upto_id` 盖到哪一条，都连带删；`summary`（JSON：`text` 给人看的摘要、`block` 发给模型的整块）、`tokens_before`、`tokens_after`、`cost_usd`、`model`、`created_at`） | 研究的循环（一）（2.0.0 第 10 期，`0063`）。重答在站主那句同一个前一条下面加一条新版本，后面接新的回答；`history()` 只走正在看的那一支。证据账是派生的：回答存下时从 `transcript` 记，老对话第一次打开时补；表里是所有支的，要「这一支读过的」时从这一支存下的 `transcript` 现扫（`evidence::on_branch`）；整库导出照样带上。压缩不改原消息，摘要块存下以后不再变。只加列、只建表。夹具 `fixtures/library-v24.json` 是 0025 之前冻结的 |
| `0026_role_avatar.sql` | 2.0.0 | `roles.avatar`（印章的键，默认空 = 画字） | Picky 和头像（2.0.0 第 12 期，`0065`）。内置角色空着用默认的那枚；被请来说一条的消息 body 多 `guest: true`、`askedBy`（请它的角色 uid）、`said`（原话，编号还是 `[P…]`），不改表。只加列。夹具 `fixtures/library-v25.json` 是 0026 之前冻结的 |
| `0027_chat_tasks.sql` | 2.0.0 | `chat_tasks`（后台的活：`uid` 唯一、`conversation_id` 连带删、`kind`（find / search / read）、`title`、`task`、`status`（running / done / unfinished / stopped / failed，默认 running）、`report`、`note`（为什么失败、停了）、`cost_usd`、`steps`（JSON，默认 `[]`）、`posted_at`（任务卡存过的时候）、`started_at`、`finished_at`；索引 `chat_tasks_conv`，STRICT） | 子代理长全（2.0.0 第 13 期，`0066`）。`messages.author` 多一个取值 `task`：body `{task:{uid,kind,title,status,summary,report,note,costUsd}, cites, said, transcript}`（`said` 报告原文、`transcript` 那两段调用和结果，只给模型的历史、压缩、补账用，界面拿不到），不改表；`unfinished`（关 Pith 时还没做完）的也存一张卡。只建表。夹具 `fixtures/library-v26.json` 是 0027 之前冻结的 |
| `0028_conversation_preset.sql` | 2.0.0 | `conversations.preset`（可空：NULL = 跟着这段对话主角色的预设，有值 = 输入框下面换过的预设 id） | 预设新规则（2.0.0 第 15 期，`0068`）。`roles.model` 存预设 id：存的时候必填，读出来没设的、认不出的填「日常」（`daily`，认不得再用第一个认得的）；`projects.preset` 从这一版起不读不写（列留着）；设置 `model.slots` 不再有 `chat`、`coding` 两格（旧值读进来跳过，再存就不写了）。只加列。夹具 `fixtures/library-v27.json` 是 0028 之前冻结的 |
| `0029_reports.sql` | 2.0.0 | `reports`（`uid` 主键、`conversation`（可空，不挂外键）、`title`、`legacy_run`（从旧事实调查迁过来的那次，`research_runs.uid`；0032 删了）、`created_at`、`updated_at`；`conversation`、`legacy_run` 有索引）、`report_versions`（`(report, version)` 主键、删报告连带删；`doc` 报告的 JSON（`report::Doc`，存原编号）、`ledger` 这一版引到的证据、`message_id` 带这一版报告卡的那条回答、`created_at`），都是 STRICT | 深度调研（2.0.0 第 16 期，`0069`）。一段对话最多一份报告，每改一次多一版，旧版本留着。启动时把旧调查迁进来一次（设置 `reports.v1` 记迁过；先做「导入前」备份）；种进知识库的报告 `kb_materials.source_kind = report`、`source_ref` = 报告 uid（旧的 `research_run` 迁时改指过来）。只建表。夹具 `fixtures/library-v28.json` 是 0029 之前冻结的 |
| `0030_intake.sql` | 2.0.0 | `library_watch`（盯着的文件夹：`path` 唯一（真实路径）、`enabled`（默认 1）、`missing`（文件夹不在了是 1，回来了清掉）、`since`（加进来的时刻：这以前就有的文件不收）、`last_scan`）；`import_queue`（入库的队列：`uid` 唯一、`kind`（pdf / record（BibTeX、RIS 的一条）/ doi / arxiv / isbn / url / file（不收的类型））、`source`（路径、标识、拖进来的文件名；record 是那条的原文）、`label`、`staged`（拖进来拿不到路径的那一份，暂存在 `数据目录/intake/`）、`watch_id`（盯到的，文件夹删了置空）、`file_size`、`file_mtime`、`sha256`、`status`（queued / reading / completing / needs_you / done / failed / skipped）、`step`（recognize / dedup / lookup / model / write / done：重开从这一步接着来）、`reason`（needs_you 的：duplicate / spend / unrecognized；skipped 的：same_file）、`found`（JSON：各来源认到的、`pageIds` 前两页的字里认到还没核过的标识、`born` 文件的建立时间（盯文件夹认同一个文件）、站主答的、批次、收起了没有）、`item_id`（条目删了置空）、`error`、`attempts`、`next_try`、`created_at`、`updated_at`；`status`、`source`、`sha256`、`watch_id`、`item_id` 有索引）；`field_sources`（条目每个字段从哪来：`(item_id, field)` 主键、删条目连带删；`source` 是 user / lookup / import / model / file，`detail` 哪家、哪个模型、`rule`；作者整组的 `field` 是 `creators`），都是 STRICT | 文献入库（2.0.0 第 17 期，`0070`）。谁高：站主（user）> 查到的 = 导入的 > 模型 > PDF 属性；没记来源、有值的当导入的。站主在界面上改的记 user，入库、补全都不换；站主清空的也留一行 user（值空），谁都不再填。⌘Z 不记这三张表（撤掉条目时顺手清掉挂在它下面的 `field_sources`、`import_queue.item_id` 置空）。入库建的条目 `items.source = 'intake'`；一次打开第一次写库前备一份 `before-intake`。整库导出带 `field_sources`、`library_watch`，不带 `import_queue`（过程数据，恢复以后是空的）；恢复时 `library_watch.since` 改成恢复的时刻（恢复前就在文件夹里的不再收）。只建表。夹具 `fixtures/library-v29.json` 是 0030 之前冻结的 |
| `0031_task_origin.sql` | 2.0.0 | `chat_tasks.origin_id`（可空、不挂外键：派活那一刻看着的那一支的最后一条 `messages.id`） | 第 18 期（`0071`）。做完时这一条不在看着的那一支上（站主换了一版、重答过），任务卡接回它自己那一支（`store::add_message_on`），`leaf_id` 不动；只有别的支派的活做完，不自己接一回。旧数据是 NULL：照旧接在看着的那一支后面。只加列。夹具 `fixtures/library-v30.json` 是 0031 之前冻结的 |
| `0032_drop_research.sql` | 2.0.3 | 删掉 `research_*` 九张表（连索引）、`reports.legacy_run` 和索引 `reports_legacy_run`（先删索引再删列）、设置 `reports.v1` | 旧事实调查的读取（迁成报告、认旧 uid）2.0.3 删了，站主确认没有旧调查数据。快照文件夹 `数据目录/research/sources/` 不动（概念研究的下载器照旧存在那里）。不是「只加」的 migration，升级测试单独写（`transfer/tests.rs` 的 `old_research_tables_are_dropped`，用有两次旧调查的冻结样本库）。夹具 `fixtures/library-v31.json` 是 0032 之前冻结的 |

## 不在主库里的

- **知识库的检索索引**（1.1.0，`decisions/0038`）也在 `search.db`：`kb_fts(body)`（FTS5，rowid = `passages.id`，只收正文、旁注、注释、导读，分词同文献库）；`kb_vecs(passage_id INTEGER PRIMARY KEY, model TEXT, sig INTEGER, vec BLOB)`（本机向量模型算的，`sig` 是文字的散列，对不上就重算；书以前在 `concept_vecs` 算过的直接抄过来）。启动时按词的索引和主库的块对一遍，对不上整张重建；主库里没有的块，向量删掉。
- **语义检索的向量**（2026-11-15）也在 `search.db`：`concept_vecs(para_id INTEGER PRIMARY KEY, model TEXT, sig INTEGER, vec BLOB)`，`para_id` = `concept_paragraphs.id`，`model` 是本机向量模型的 key，`sig` 是段落文字的散列（对不上就重算），`vec` 是归一化的 f32（小端）。主库里没有的段落启动检索时清掉。
- **搜索索引**放 `search.db`（派生数据，可删了重建，不写 migration，以 `search` 名 ATTACH 到主连接）：一张 FTS5 表 `docs(title, creators, tags, abstract, notes, other)`；中文用「重叠二元组 + 末字单字」改写后交给 unicode61（实测选定，`decisions/0010`）。
- **PDF 每页的字**（1.2.0 第 2 期，`decisions/0042`）放 `pdf-text.db`（派生但识别贵：不进备份、和 `search.db` 分开，不写 migration，`user_version` 变了整个清空重读；以 `pdftext` 名 ATTACH 到主连接）：`files(sha256 PRIMARY KEY, pages, done, status, error, ocr, engine, updated_at)`（`status` 是 reading / done / locked / failed，`done` 读到第几页，能接着读）、`pages(id INTEGER PRIMARY KEY, sha256, page, label, source, text, UNIQUE(sha256, page))`（`page` 是物理页码，`label` 是页标签，`source` 是 text / ocr / blank / no_text / failed）。按文件内容存，同一个文件的几个附件共用。1.2.0 第 3 期加了 `outlines(sha256 PRIMARY KEY, items)`（目录里当章用的那一层，`[[物理页, 标题], …]`；只加表、不改版本，以前读完的种进知识库时补）。1.3.0 第 5 期加了 `ocr_lines(sha256, page, lines, PRIMARY KEY(sha256, page))`（本机识别出的行和框 `[[字, x, y, 宽, 高], …]`，PDF 坐标；后台识别扫描页时存，引用点开时亮扫描页上的那一段；以前读完的点开时现识别一次再存；只加表、不改版本）。种进知识库的本机 PDF（`kb_files` 里 `format = pdf`）也在这里读，按内容和文献库的共用。按词的索引在 `search.db`：`pdf_fts(body)`（FTS5，rowid = `pdftext.pages.id`，只收有字的页，分词同文献库），对不上就从 `pdf-text.db` 重建。
- **Word 引文数据**存在 Word 文档自己的数据部件里（`decisions/0006`），主库只提供 `items.uid` 与 CSL-JSON 导出。
- **备份文件**在 `backups/`，不进表。
- **项目的快照和长输出**（2.0.0 第 6 期，`decisions/0056`）：`snapshots/<项目 uid>/<文件夹路径摘要>/` 是 bare 的影子 git 仓库，`runs/<对话 uid>/` 是超过 16 KB 的命令输出。都不进表、不进每天的备份和整库导出。一回改了哪些文件记在那条回答的 body 里（`undo`：`project`、`folders`（每个文件夹的 `root`、`before`、`after` 两棵 tree）、`files`（`path`、`kind` = added / modified / deleted）、撤销过了 `undone`），不改表、不加 migration。
- **任务清单、`@`**（2.0.0 第 11 期，`decisions/0064`）：回答的 body 多一项 `plan`（`[{content, status = pending / in_progress / completed}]`，最后一份），你那句的 body 多一项 `refs`（`[{kind = chat / research, uid, title}]`；research 的 uid 第 16 期起是报告的；以前存的旧调查 uid 2.0.3 起不再认，点名的那份当不在了）。不改表、不加 migration。
- **任务板**（2.0.0 第 7 期，`decisions/0057`）：派过「工」「审」的回答 body 多一项 `board`：`[{ id, kind = work / review, title, paths（「工」划的，相对主文件夹）, status = waiting / running / done / failed }]`，顺序照派的先后。不改表、不加 migration。
- **整库导出**：`library.json` 是全部表的逐行转储（列与本文一致，按导出时的版本），格式见 `decisions/0013`。加 migration 之前把当时的合成样本库冻结成 `src-tauri/fixtures/library-vN.json`，升级测试用（哪几版有看那个文件夹；没冻的几版由投影式的升级测试兜着，`docs/testing.md`「升级流程」）。

## 与 Zotero 的对应（摘要，详见 `docs/zotero-mapping.md`）

| Zotero | 本库 |
| --- | --- |
| items（非附件、非笔记、非标注） | `items` + `item_fields` + `creators` |
| itemAttachments / itemNotes / itemAnnotations | `attachments` / `notes` / `annotations` |
| collections / collectionItems | `collections` / `collection_items` |
| tags / itemTags | `tags` / `item_tags` |
| itemRelations | `item_relations` |
| collectionRelations | `collections.source_meta.relations`（0002 起保存） |
| deletedItems / deletedCollections | 各表 `deleted_at` |
| storage/<key>/文件 | `files`（SHA-256）+ `attachments.sha256` |
