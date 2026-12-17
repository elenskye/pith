# 数据

管数据目录、Studio、原件、笔记、编号、备份和恢复。磁盘位置与数据库见[数据结构](../schema.md)，模块接线见[架构](../architecture.md)。

## 两个根

- 数据目录放数据库、索引和缓存，站主文件放 Studio。数据目录避开 iCloud 等同步盘，以免与 SQLite 冲突。
- Studio 换位置只换指向。把文件搬到新位置后，后台扫描会认回原件。
- 开发版打开数据目录前用 `paths::check_root` 检查配置路径和解析软链接后的真实路径，拒绝 `~/Pith`、`~/Zotero`、`~/Documents/Studio` 及其子目录。非正式版会忽略指向正式 Studio 的设置（`studio.rs`）。默认位置见[数据结构](../schema.md#数据放哪)。
- Studio 根的 `CLAUDE.md` 和指向它的 `AGENTS.md` 由站主管理，Pith 不建不改。Pith 的工具规矩要和它对得上，改规矩时两处一起改。脚本与技能的约定见 [Studio 技能](agent.md#studio-技能)。
- `Library/`、`Sources/`、`LLM/`、`CLI/`（`studio::SEALED`）不能当项目或入库来源。Studio 本身、`Projects/` 本身、包着 Studio 的文件夹也不能当项目。
- 数据目录里 2.x 留下的 `attachments/`、`kb/files/`、`web/` 等旧文件不读、不搬、不删。

## 盯 Studio 和入库文件夹

- Studio 和启用入库的文件夹由文件事件驱动，十分钟轮询兜底（`import/intake/` 的 `WATCH_FALLBACK`）。
- 事件按类去抖 1.25 秒，连续改动最多攒 5 秒。Studio 根的监听恢复注册后补扫一遍。更新索引时若 Studio 写锁被占用，稍后重试。新 PDF 未放稳时隔 6 秒核对大小和修改时间。
- `Projects/` 的过程文件不进索引。监听与索引接线见[架构](../architecture.md#studio-和原件)。

## 原件

- 文献原件用读得懂的名字：`Library/<条目号>/<作者 年份 题名>.<扩展名>`，一条一个文件夹；起名、截断、重名的规矩在 `originals.rs` 开头。改题名跟着改名，站主在 Finder 里改过的名字不动（`attachments.auto_name` 记着程序上次起的名字）。
- 写入后只读。内容照旧按 SHA-256 记：`files` 表只用来按内容去重，`pdf-text.db`、原文层也按它认。同一份内容挂在两条上，各自的文件夹里各一份（APFS 上是克隆，不多占地方）。
- **认回来**：记着的位置上没有或大小不对，先在原来的文件夹、再在整个 `Library/`（`Sources/` 同理）按大小和 SHA-256 找；找不到标缺失，回来了变回正常。取文件、启动后扫描和文件监听都会触发定位。`Sources/` 里名字要逐层一字不差（只改大小写算挪过），修改时间变了还要核对内容，免得挪走后原位放进一份等长的新文件被当成原来那份；原位和候选都逐层绕开软链接（批量认回 `relocate` 和单个取文件 `locate` 一个规矩）；一批认回要么全成、要么不改。认回没扫完时这批路径留着重试，越隔越久（最长 5 分钟），见[架构](../architecture.md#studio-和原件)。
- 永久删除时原件进废纸篓、空了的条目文件夹删掉；合并后被并掉那条的原件挪进留下那条的文件夹。
- 备份不护着文件：恢复旧备份以后已经删掉的原件显示缺失，从废纸篓拿回来就认。
- 网页快照和站主、各家放的原始资料在 `Sources/`（网页快照同内容不存第二份，规矩同上）；原文层原地读，不复制。从原件抽出来的正文是数据目录里的缓存（`cache/text/`）。

## 笔记

- 一篇一个结论。正文用 Markdown，须有「结论」「依据」或 `Conclusion`、`Evidence` 小标题。可加「条件和例外」「未解决」「相关」及对应的英文标题，依据用原文编号或双链。
- Agent 填 `claim`、`confidence`（高、中、低），按需填 `answers`、`as_of`、`supersedes`；`supersedes` 会让几篇互相取代（成环，合并后的也算）就拒收。Pith 填 `id`、`client`、`model`、`created`、`updated`、`edits`，从正文收 `sources`（`P`、`W`、`C` 编号）。客户端须提供模型编号，匹配不到已知编号时记 `unknown`。
- 正文汉字逐字算，其余连续字母或数字算一词，词内的直或弯撇号连着算。汉字数至少和词数一样多时，按两者之和计，超过 600 字提醒拆、超过 1200 字拒收。其余按词计，超过 400 词提醒、超过 800 词拒收（`notes/markdown.rs`）。
- 文件名取 `claim`，清理不合法字符后最多留 100 个字符，重名加序号。新笔记的 `edits` 是 1，更新时加 1。改名、合并时一起更新其他笔记正文里的文件名、`Notes/…` 路径及带锚点的双链。改名沿用原编号，合并把指向被并篇的编号双链和 `supersedes` 改成留下的编号。
- 设置 › 数据可看保存日志、撤回有快照的改动。原文件后来又改过、所在文件夹哪一级换成了软链接时拒绝撤回。
- 不设标签、不分草稿和定稿、不让 Agent 自报作者。正文怎么写（一篇一件事、语言只分中英、不写铺垫和总结段）在技能 `pith-curate` 和工具说明里，程序只校验上面这些。

## 笔记和对话摘要编号

`n-YYYYMMDD-NNNN` 和 `c-YYYYMMDD-NNNN` 按本地日期、各自递增。`<Studio>/.pith/ids.json` 按日期和类型记发到几号，分配时也参考现有文件里的编号，并清掉更早的计数。删除或撤回都不会让编号退回。

## migration 和设置键

- migration 只加表、加列、建索引（`migrations_only_add` 守着）。改数据或删除的例外要有[单独的升级测试](../testing.md#升级测试每次加-migration-都靠它)。
  - 无需迁值的退役设置键由各模块处理（如 `gateway/presets.rs`、`studio.rs` 的 `RETIRED`）。预设格子里认不得的键读取时跳过，下次保存时省去。
  - 一并迁值、删表、删列的范围见[数据结构](../schema.md#约定)的 `0037`、`0038`；这类升级照常先做升级前备份，退役的材料不另存一份。
  - 老数据靠读的时候兼容（如 `messages.parent_id` 的 NULL），不 `UPDATE` 补。
- 跨过第 33 版时，升级前的备份记为 `before-v33`，界面显示「升级到第 33 版前」。清库范围见[数据结构](../schema.md#约定)。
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

- 导出（格式版本 3）是一个文件夹：`library.json`（应用表的通用转储、带逐行摘要；剔掉哪些表见[数据结构](../schema.md#约定)最后一条）+ `files/<相对 Studio 的路径>`（库里记着的 `Library/`、`Sources/` 的原件，APFS 克隆）+ `files.json` + `skills/`（站主的技能）+ `README.txt`。**用 JSON 不用 `library.db`**：这是离开 Pith 的出口，不靠 Pith 和 SQLite 也能读。新表新列自动带上；有二进制列就拒绝导出。导出后立刻自检，不过就删掉这次导出。导出期间换了 Studio 位置，删掉这次导出、报错（`transfer::export_while`），免得原件和库记的对不上。
- 恢复：缺表、多表、缺列、多列、格式版本比 App 新、格式 1 和 2（清库以前的）都拒绝。`files/` 放回 Studio：没有的放回去，一样的跳过，不同的不覆盖、记进结果（`RestoreReport.files_kept`）；一份放不回去不中断整个恢复。按整库替换。
- 恢复和本机 MCP（另一个进程）之间有一把跨进程的锁（数据目录的 `restore.lock`）：恢复从「恢复前」备份到重建索引全程独占，先等 MCP 手上那一笔（最多 10 秒）；这期间 MCP 读写都报「正在恢复数据，稍后再试」，不等。App 自己进程里靠主库的锁。
- 恢复备份或导入整库时，沿用当前库的云端授权（`mcp.remote.auth`），已断开的客户端不会回来。当前授权读取失败或没有设置时清掉来源里的授权。

## Zotero 导入

- 只读 `zotero.sqlite` 的**副本**，不走导出格式和本地 API；每条保留 `zotero_key` / `zotero_item_id`，原始字段一个不丢（`item_fields`、`source_meta`）。原件照上面的规矩进 `Library/`。
- 两道核对（Zotero 库 ↔ 读出的；读出的 ↔ 写进库的），任一不一致整批回滚并撤掉这次放进 `Library/` 的文件；同一个 Zotero 库已导过就拒绝，让先恢复导入前备份。
- Zotero 回收站里的原样进 Pith 回收站；云端有、本机没文件的附件标 `missing`，条目照常导入。群组库并入本库（`source_library` 记原库），feed 库不导入；单栏作者（中文姓名、机构）存 `literal` 不拆。
- 往正式数据里导东西只经 App 自己的导入功能，先自动备份（`CLAUDE.md` 规则 4）。
