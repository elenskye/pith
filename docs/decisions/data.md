# 数据

管数据目录、migration、备份和恢复、整库导出、Zotero 导入。数据放哪见 `docs/schema.md`，流程见 `docs/architecture.md`「文献库、入库、备份」，升级测试见 `docs/testing.md`。

## 数据目录和附件

- 数据目录不放 iCloud 或同步盘（SQLite 和同步盘冲突）。代码里没有守卫，是约定。
- 附件按 SHA-256 存一份、写入后只读：用别的程序直接改会被拒是有意的（改了哈希就对不上）。
- 备份只有数据库，附件文件共用文件库，所以**还有任何一份备份用到的文件不删**：永久删除只删记录，每天第一次启动（清旧备份之后）扫一遍，现在的库和所有备份都没记录的文件才删，任何一份备份读不了就不删（`backup.rs` 的 `files_in_use`）。磁盘空间要等备份过期才回来。
- 备份标签和保留以 `backup.rs` 开头注释为准：`daily` 留 30 份加每月最新一份，`manual` 不自动删，各种 `before-*` 安全副本各留 3 份。

## migration 和设置键

- migration 只加表、加列、建索引（`migrations_only_add` 守着）；要改数据、删东西的是例外，单独写升级测试。所以：
  - 旧设置键读的时候删（`gateway/presets.rs` 的 `RETIRED`），不写 migration。
  - 不用的列留着不读不写（`projects.preset`、`roles.kb`、`roles.skills`），不重建表。
  - 老数据靠读的时候兼容（如 `messages.parent_id` 的 NULL），不 `UPDATE` 补。
- 加 migration 的同一轮更新 `docs/schema.md`、冻结样本库（`docs/testing.md`）、往 `rich_library` 补非空样本。

## 不改的旧名

改了会读不了旧数据、旧导出或旧文档：

- 整库导出格式标识 `research-lab-library`（`formatVersion` 另计）。
- Word 里的旧命名空间 `urn:research-lab:citations:v1`、旧 tag `rl:cite:`（照读，刷新时换成新名）。
- `rl-file://` 协议名；文献合并关联值 `researchlab:item:<uid>`；测试临时目录前缀 `researchlab-test-`；Zotero 副本目录 `~/ResearchLab-test/`。
- `research/` 搬家后没改的：设置键 `research.settings`、`research.key_saved.*`，目录 `数据目录/research/sources/`，账本用途名 `research_search`、`research_fetch`，包名 `research-engine`。
- `transfer.rs` 核对表里留着 migration `0032` 删掉的九张表的名字（恢复旧导出时要用），别删。

## 整库导出和恢复

- 导出是 `library.json`（全部表通用转储、带逐行摘要）加原件：**用 JSON 不用 `library.db`**，因为这是离开 Pith 的出口，不靠 Pith 和 SQLite 也能读。新表新列自动带上；有二进制列就拒绝导出。导出后立刻自检，不过就删掉这次导出。
- 恢复：缺表、多表、缺列、多列、格式版本比 App 新都拒绝；原件一份放不回去不中断整个恢复，记进结果。只整库替换，不做合并式导入、单条恢复。

## Zotero 导入

- 只读 `zotero.sqlite` 的**副本**，不走导出格式和本地 API；每条保留 `zotero_key` / `zotero_item_id`，原始字段一个不丢（`item_fields`、`source_meta`）。
- 两道核对（Zotero 库 ↔ 读出的；读出的 ↔ 写进库的），任一不一致整批回滚并删这次新复制的文件；同一个 Zotero 库已导过就拒绝，让先恢复导入前备份。
- Zotero 回收站里的原样进 Pith 回收站；云端有、本机没文件的附件标 `missing`，条目照常导入。群组库并入本库（`source_library` 记原库），feed 库不导入；单栏作者（中文姓名、机构）存 `literal` 不拆。
- 往正式数据里导东西只经 App 自己的导入功能，先自动备份（`CLAUDE.md` 规则 4）。
