# 数据

管两个根（数据目录、Studio）、原件怎么存、migration 和设置键、备份、整库导出和恢复、Zotero 导入。各放在哪见 `docs/schema.md`「数据放哪」，流程见 `docs/architecture.md`「Studio 和原件」「文献库、入库、备份」，升级测试见 `docs/testing.md`。

## 两个根

- 数据库只放文献库、知识库的记录、设置、对话进行时的过程数据（分支、引用账、压缩摘要）；能重建的（搜索索引、PDF 的字、向量、抽出来的正文）当缓存。站主的文件都在 Studio（`docs/brief-3.x.md` 第一节）。
- 数据目录不放 iCloud 或同步盘（SQLite 和同步盘冲突），代码里没有守卫，是约定。Studio 靠 Time Machine，Pith 只备数据库。
- Studio 的位置存设置 `studio.home`；换位置只换指向、不搬文件（站主在 Finder 里整个挪过去，后台扫描认回来）。库里记的 Studio 路径一律相对 Studio。
- **Studio 根目录的 `CLAUDE.md`**（`AGENTS.md` 是它的软链接；站主 2026-12-13 定，手写的，Pith 不建不改）：给在 Studio 里干活的各家 Agent 的规矩。新活进 `Projects/`；`SKILL.md` 只放 `Skills/`；会复用的脚本放 `Scripts/`；原始资料放 `Sources/`；笔记、对话、导图、报告成稿走 MCP（`pith_save_note`、`pith_save_chat`；报告的章节 Markdown 可以直接写）；`Chats/` 只经 `pith_save_chat` 存摘要和字段（3.1.0 第 8 期）；技能细则在 `Skills/pith-curate`、`Skills/pith-scripts`；`Library/`、`Chats/`、`LLM/`、`CLI/` 和各处的 `.pith/` 只读或只调用。Pith 以后的功能要和它对得上，改规矩两处一起改。
- **`Projects/` 不建索引**（站主 2026-12-13 定）：过程文件、一次性脚本都在里面，不进搜索、不进脉。
- **非正式版永不解析到 `~/Documents/Studio`**（设置里写着也当没设，`studio.rs` 有测试）：开发版、测试、`PITH_DATA_DIR` 另指的打包版都用 `<数据目录>/Studio`，永久删除进 `<数据目录>/Trash/`，不碰系统废纸篓。
- `Library/`、`Sources/`、`LLM/`、`CLI/`（`studio::SEALED`）不能当项目、不能当入库来源；Studio 本身、`Projects/` 本身、包着 Studio 的文件夹也不能当项目。
- 数据目录里旧版留下的 `attachments/`、`kb/files/`、`web/` 等旧文件不读、不搬、不删（被去掉功能的旧数据都是测试数据）。

## 原件

- 文献原件用读得懂的名字：`Library/<条目号>/<作者 年份 题名>.<扩展名>`，一条一个文件夹；起名、截断、重名的规矩在 `originals.rs` 开头。改题名跟着改名，站主在 Finder 里改过的名字不动（`attachments.auto_name` 记着程序上次起的名字）。
- 写入后只读。内容照旧按 SHA-256 记：`files` 表只用来按内容去重，`pdf-text.db`、知识库也按它认。同一份内容挂在两条上，各自的文件夹里各一份（APFS 上是克隆，不多占地方）。
- **认回来**：记着的位置上没有或大小不对，先在原来的文件夹、再在整个 `Library/`（`Sources/` 同理）按大小和 SHA-256 找；找不到标缺失，回来了变回正常。不加文件监听：取文件时找，启动后后台扫一遍。
- 永久删除时原件进废纸篓、空了的条目文件夹删掉；合并后被并掉那条的原件挪进留下那条的文件夹。
- 备份不护着文件：恢复旧备份以后已经删掉的原件显示缺失，从废纸篓拿回来就认。
- 网页快照、种进知识库的本机文件放 `Sources/`（同内容不存第二份，规矩同上）；从原件抽出来的正文是数据目录里的缓存（`cache/text/`）。

## 笔记（3.1.0 第 2 期）

字段和写法照 `docs/brief-3.x.md` 第六节，这里只记落地时定的：

- 文件名 = `claim`（站主 12-13 定）：去掉 `/ \ : * ? " < > |` 和控制字符、压掉连续空白，最长 100 个字符，重名加 ` (2)`。claim 改了文件跟着改名，`Notes/` 里别的笔记指向旧名的 `[[旧名]]`、`[[旧名|显示字]]` 一起改（同一回快照）；`[[n-…]]` 指编号的不用改。双链两种写法都认。
- `id` 是 `n-本地日期-当天第几篇`，扫 `Notes/` 各篇头部取最大号 +1；`edits` 新建是 1、每改一次 +1；`confidence` 必填（高 / 中 / 低）。
- `sources` 只收 `[P…]`、`[W…]`、`[C…]` 三种编号，范围（`[P5–7]`）展开成每一个（最多 50 个）。
- `model` 对「官方编号表」：模型网关的推荐清单加 `notes/markdown.rs` 里一张静态表，去掉 `@…`、日期后缀再比；对不上记 `unknown`。新模型出了要补这张表。
- 语言按正文汉字数和英文单词数谁多定；中文长度 = 汉字 + 英文单词。
- 存和改都先拍 `Notes/` 的快照（`undo::before_write`）；没装 git 拍不成时照写，日志里这条不能撤。
- 日志：`<Studio>/.pith/log.jsonl`，一行一条（存、改、撤、外面写进来的），撤回在 设置 › 数据 最下面（站主 12-13 定）。撤回只用那条的快照，后来又改过的不强撤。

## migration 和设置键

- migration 只加表、加列、建索引（`migrations_only_add` 守着）；要改数据、删东西的是例外，单独写升级测试（`0022`、`0032`、`0033`）。所以：
  - 旧设置键读的时候删（`gateway/presets.rs`、`studio.rs` 的 `RETIRED`），不写 migration；预设格子里认不得的键（以前的子代理那几格）读的时候跳过。
  - 不用的列留着不读不写（`projects.preset`、`roles.kb`、`roles.skills`），不重建表。
  - 老数据靠读的时候兼容（如 `messages.parent_id` 的 NULL），不 `UPDATE` 补。
- **`0033` 清库**（站主 2026-12-12 定）：删掉去掉功能的 13 张表；文献库、知识库、对话、文本层、项目、导入记录全部清空，`roles` 只留 Picky；留 `settings`（按对话记的编号账 `chat_numbers:*` 除外）、`prompts`、`signatures`。升级前的备份叫 `before-v33`（跨过第 33 版的升级都记这个名字），永不自动删，界面上叫「升级到第 33 版前」。反悔：装回 2.x 再恢复这份；在现在的版本里恢复它，升上来照样被清空。
- 加 migration 的同一轮更新 `docs/schema.md`、冻结样本库（`docs/testing.md`）、往 `rich_library` 补非空样本。

## 备份

- 标签和保留以 `backup.rs` 开头注释为准：`daily` 留 30 份加每月最新一份，`manual` 不自动删，各种 `before-*` 安全副本各留 3 份，`before-v33` 永不自动删。
- 备份只有数据库：Studio 里的文件靠 Time Machine。

## 不改的旧名

改了会读不了旧数据、旧导出或旧文档：

- 整库导出格式标识 `research-lab-library`（`formatVersion` 另计）。
- Word 里的旧命名空间 `urn:research-lab:citations:v1`、旧 tag `rl:cite:`（照读，刷新时换成新名）。
- `rl-file://` 协议名；文献合并关联值 `researchlab:item:<uid>`；测试临时目录前缀 `researchlab-test-`；Zotero 副本目录 `~/ResearchLab-test/`。
- 文本层沿用的 `concept` 名字：包 `concept-engine`、表 `concept_texts` 等、命令 `concept_*`；包名 `research-engine`。

## 整库导出和恢复

- 导出（格式版本 3）是一个文件夹：`library.json`（全部表通用转储、带逐行摘要）+ `files/<相对 Studio 的路径>`（库里记着的 `Library/`、`Sources/` 的原件，APFS 克隆）+ `files.json` + `skills/`（站主的技能）+ `README.txt`。**用 JSON 不用 `library.db`**：这是离开 Pith 的出口，不靠 Pith 和 SQLite 也能读。新表新列自动带上；有二进制列就拒绝导出。导出后立刻自检，不过就删掉这次导出。
- 恢复：缺表、多表、缺列、多列、格式版本比 App 新、格式 1 和 2（清库以前的）都拒绝。`files/` 放回 Studio：没有的放回去，一样的跳过，不同的不覆盖、记进结果（`RestoreReport.files_kept`）；一份放不回去不中断整个恢复。只整库替换，不做合并式导入、单条恢复。

## Zotero 导入

- 只读 `zotero.sqlite` 的**副本**，不走导出格式和本地 API；每条保留 `zotero_key` / `zotero_item_id`，原始字段一个不丢（`item_fields`、`source_meta`）。原件照上面的规矩进 `Library/`。
- 两道核对（Zotero 库 ↔ 读出的；读出的 ↔ 写进库的），任一不一致整批回滚并撤掉这次放进 `Library/` 的文件；同一个 Zotero 库已导过就拒绝，让先恢复导入前备份。
- Zotero 回收站里的原样进 Pith 回收站；云端有、本机没文件的附件标 `missing`，条目照常导入。群组库并入本库（`source_library` 记原库），feed 库不导入；单栏作者（中文姓名、机构）存 `literal` 不拆。
- 往正式数据里导东西只经 App 自己的导入功能，先自动备份（`CLAUDE.md` 规则 4）。
