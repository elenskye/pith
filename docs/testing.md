# 测试

## 一条命令

```bash
pnpm check
```

- 按顺序（`package.json` 的 `check`）：编译缓存超过 20 GB 先清 → PDFium 就位（`scripts/pdfium.sh`）→ 核对阅读器套件没被单独改过（`scripts/engine-web.sh`）→ `tsc --noEmit` → 前端测试（`node --test`：`src/**/*.test.ts` 和阅读器套件的 `tests/*.test.mjs`；单跑 `pnpm test:web`）→ `cargo test --workspace`（App 后端和四个 crate：`zotero-import`、`docx-engine`、`research-engine`、`concept-engine`）→ `poc/word-addin` 的检查。每轮结束前必须通过。
- **要装好的 `engine`**：真调引擎的几个测试（`engines::installed_for_tests`）在 `engine` 没装、比编进来的旧时不过，先在 `../agent-engine` 跑 `./scripts/install.sh`；这台机器确实不装的设 `PITH_SKIP_ENGINE_TESTS=1`。
- **要能用的 `git`**：快照、撤销、沙箱里提交、项目的测试（`project::undo::git_for_tests`）在 git 用不了时不过；确实没有 git 的设 `PITH_SKIP_GIT_TESTS=1` 才跳过（打印一句）。
- 另跑 `cargo clippy --workspace --all-targets`，要 0 警告。

## 约定

- **合成数据**：Zotero 合成夹具 `zotero_import::fixture`、各格式的合成样例、`transfer::tests::rich_library`（夹具导入 + App 里会产生的各种数据，连同证据账、压缩摘要、重答两版、两版的报告、提示词、盯着的文件夹、字段来源，`later_sample`）；联网用虚构的「示例市」（`crate::fixtures`、`src-tauri/fixtures/web/`），概念研究的 EPUB 夹具现拼。
- **地方**：临时目录 `db::tests::temp_dir`（离开作用域删除）、内存库 `db::tests::memory_db`（带内存搜索索引）。Rust 测试分 fresh（新库）和 upgrade（旧库升上来）两类。
- **不联网、不花钱**：测试、开发版、用 `PITH_DATA_DIR` 另指数据目录的打包版里，模型、搜索、网页、Mathpix、本机向量和重排都是模拟的，不碰钥匙串；HTTP 用本地假服务器回放。`PITH_REAL_MODEL=1` 加 `PITH_API_KEY_FILE`（每行 `名字=密钥`）才用真接口，测试代码从不读钥匙串。
- **手动跑的**标 `#[ignore]`：读真实副本的、联网的、花钱的。真实验收在每版的上限内直接花（`CLAUDE.md` 规则 4），结果记进那一版的验收决策；真实数据只读副本、只打印聚合数字，绝不读写 `~/Zotero/`、`~/Pith/`。
- **浏览器预览**：`pnpm dev` → http://localhost:1430/?mock （假后端在 `src/dev/`，新增 Rust 命令时同步；1430 被占时用 `.claude/launch.json` 的 `web-mock-alt`，1432）。调阅读器：把一份 PDF 放到 `local/` 下，`?mock&pdf=/local/<文件名>.pdf`。排版试用选 `src-tauri/fixtures/agent/示例规范.txt`，出处才核对得上。
- **mock 数据由引擎生成**，改了引擎的输出结构就重新生成：`cargo run -q -p concept-engine --example mock_data > src/dev/mockConcept.json`。

## 模拟模型走哪条路

开发版（`harness/brain.rs`）和 `?mock`（`src/dev/mockChat.ts`）里，说这些话走固定的一串工具，测试和界面排查都用它：

| 说什么 | 走什么 |
| --- | --- |
| `/init`、`/handoff`、`/takeover`、`/organize` | 四条命令各照真的走一遍（ASK 卡、交接单、接回、暂存箱） |
| 项目里「写个脚本把 data/ 里的表合并」；「撤销这一回」 | `list_directory` → `write_file merge.sh` → `bash_run` → 交回结果；`undo_round`（`work_turn` / `workReply`） |
| 项目里「小工具」「分头」 | 一批两个 `delegate work`（各写划给它的文件）→ `bash_run` 跑测试 → `delegate review`（交「结论：通过」）→ `bash_run git add && git commit`，带任务板（`crew_turn` / `crewReply`） |
| 项目里「网页」；「停掉」 | `write_file index.html` → `bash_background start keep` → `page_screenshot` → `deliver page`；`list` 再停在跑的 |
| 「分几步」「清单」 | `update_plan` 列三项（`?mock` 四项）→ 一项项查 → 交付 → 全勾上（`plan_turn` / `planReply`） |
| `@` 一段以前的对话再问 | `conversation_read(uid)` → 回答引那段的原话（`ref_turn` / `refReply`） |
| 「请编辑看看……」（话里写角色名，最多请两个） | 照话里的先后 `ask_role` → 被请的各答一条（开发版：「我是编辑……」）→ 接着答；第 3 个被拒（`guest_turn` / `guestReply`） |
| `/research`（或读进 `research:survey` 技能）；有报告后追问「和日本比」这类（话里有比、补、加） | `ask_user` 三题 → `update_plan` → `delegate find` + `delegate search` → 两次 `calculate`（C1、C2）→ `report_write new`（第 1 版）→ `delegate review`（带 `report`，挑 〔b3〕）→ `report_write edit` 改那一段（第 2 版）；追问：`report_read` → `report_write edit` 加一节和一张对照图（第 3 版）；跳过卡、问不了站主各收一句（`survey_turn`） |
| 「补全」（工具箱里有 `library_complete`） | `library_complete`（不写条目号 = 最近入库的那一批）→ 照它交回的说一句；默认能撤的直接做、回答里留一行，设成「先问」出改库卡（`complete_turn`；`?mock` 照着出一张改库卡） |
| 压缩（系统提示里有「把较早的对话压缩成一份交接摘要」） | 开发版写固定的四段摘要；`?mock` 里两回以后小环的「压缩」能点，摘要也是固定的；「重答」、点笔改字都走 `chat_retry`，模拟出新的一版 |

## 各模块测什么

| 模块 | 测试在哪 | 要点 |
| --- | --- | --- |
| 数据库、备份、启动 | `db.rs`、`backup.rs`、`lib.rs` | 新库 / 升级（升级前备份、失败整步回滚）、比 App 新就拒绝；daily 每天一次与清理规则；数据库损坏时报告不崩溃；退出后的 `library.db` 单独拷走是完整的 |
| 恢复、导出、升级 | `transfer/tests.rs`、`transfer/stores.rs`、`lib.rs` | 导出自检、同一秒不覆盖；恢复到新库后每张表逐行一样，改过的、截断的、缺表的、比 App 新的、不是我们的都拒；从备份恢复（走真实的 AppState，主库损坏时也能恢复，恢复前开始的后台补全不写新库）；数据目录里的原件跟着导出、回来，伪造的清单写不出那五个文件夹；升级见下一节 |
| 导入 | `import/zotero/tests.rs`、`import/formats/*.rs`、`import/file.rs` | 夹具里的每种边界（缺失文件、MD5 不符、快照、内嵌图片、回收站、群组库……）；重复导入被拒、失败整批回滚并删掉新复制的文件；写入核对的「故意写错」检验 |
| 编辑、回收站、去重、撤销 | `edit/tests.rs`、`edit/undo.rs` | 字段 / 作者 / 换类型、批量一条失败整批不改、集合防成环；永久删除先备份、文件留到没有备份用到；合并；⌘Z：编辑、标签、集合、回收站、合并撤得回也重做得了，别处改过的那一步整步不做，最多 100 步 |
| 搜索 | `search/tests.rs` | 中文二元组、西文前缀、子笔记命中父文献、FTS 特殊字符、索引跟着改动更新 |
| 阅读 | `reader/tests.rs`、`reader/find.rs`、`protocol.rs`、`src/reader/marks.test.ts` | 矩形合并、排序键与位置 JSON 与 Zotero 逐字符一致；七种标注的位置、挪、改字；导出带标注的副本（引擎读回每页的标注）；查找只现做对得上的扫描页；库里的标注和引擎的 `AppMark` 互换；协议的 Range、拒绝路径穿越 |
| PDF | `pdf/tests.rs`、`gateway/images.rs` | engine-pdf `samples` 的样本（文字、两栏、文字 / 扫描 / 空白混排、页标签、加密）：每页的字、换页符、页标签、扫描页按上限识别；Mathpix 模拟不记账、过月上限不发；引擎共用账本只算 Pith 自己的行；后台一页页读、能接着读、暂停；`search.db` 删了从 `pdf-text.db` 重建；种进知识库（块不跨页、记附件和物理页码、章照目录）；一段在它那一页找得到框；页图只给能看图的模型、一次请求最多带最近 16 张 |
| 文献入库、补全 | `import/intake/tests.rs`、`import/complete.rs`、`import/commands.rs`、`chat/tests_intake.rs`、`src/library/intake.test.ts` | 录好的合成响应、模拟模型、代码生成的 PDF：同一份 PDF 两次只进一条；没 DOI 的扫描件靠模型读第一页（来源记 `model`）；arXiv 号、只有题名（Crossref）各补出 DOI；站主改的字段入库不换、补全不提；断网先入库、回头只填空的；花钱过门槛进 needs_you、不读；重复的并进只剩一条、PDF 挂上，全不勾另起一条；失败看得见、能重试；重开从卡住的那一步接着来；BibTeX 三条三行；不收的类型跳过、`~/Zotero`、`~/Pith`、`~/Pith Dev`、数据目录（挪了地方、软链接过去的也认）不让收、不往里走、不让盯；前两页字里的标识核过题名才认（脚注里引的别人的 DOI 不挂）；读文件崩了三次记失败；入库备份一次打开一份、不挤掉「导入前」的；补全点停在两条之间停；盯文件夹（下到一半、隐藏、加进来以前就有的不收，稳定了收一次，不在了标 missing，原文件逐字节不变）；导出带 `field_sources`、`library_watch`，不带 `import_queue`；补全走改库卡、照来源记 `field_sources`、作者名和刊名缩写的规矩；模拟模型「补全」走一遍 |
| 联网补全 | `metadata/tests.rs` | 认 DOI / ISBN、Crossref / Open Library 换成 Zotero 字段、只填空字段、待确认 / 撤销、后台队列 |
| 模型网关、预设 | `gateway/tests.rs`、`gateway/presets.rs` | 各接口的编码和流、页图的三家编码；第一次读填好推荐的；改模型和预设；角色的预设、最便宜的搜索模型；「工」「审」两格；旧设置里「对话」「编码」两格读进来跳过；角色在用的预设删不掉；「读」那一格从 Ember 改成 Haiku 只改一次；对话的覆盖、`@` 和 `ask_role` 各用自己的、改角色的预设只影响没换过的（`chat/tests_handbook.rs`） |
| Agent 循环 | `harness/tests.rs` | 查了再答、transcript 留着；只读工具并行且顺序不变；轮数上限给最后一轮、打转先提醒再收尾、拒答 / 停 / 出错各有一句；子代理用强的模型、每回有上限；知识库和联网工具；ASK：等着时不发请求、答了同一回接着写且前面的请求原样、点停卡片留着、发新消息收卡、一回最多 5 次、子代理不能问；「工」「审」不能问、不能再派、不能花钱；过半没动手和快到上限各提醒一次 |
| 研究的循环 | `chat/tests_loop.rs`、`chat/tests_plan.rs`、`chat/tests_cite.rs`、`harness/{clear,bind,plan}.rs`、`src/chat/numbers.test.ts` | 重答留旧版本、跟着看的那一支、加版成了才撤文件；别的支等着的卡答不了；证据账记一次、老对话补，只认看着的这一支；压缩留原话、ASK 回答和账，不盖等着的卡，不每回都压；小环和压缩按真发的页图算；清单一项在做、不进账；`@` 旧对话只读点名的、证据按那段看着的那一支、别的项目的也只读；一回之内过了台阶收起、`transcript` 原样；思考块前文变了以后不再发；引用编号整段对话连着编（重答的另一支沿自己的祖先、正在写的和存下的一样、站主写的 `[3]` 给模型注明是哪段、老对话只重排一次、核不上的不动） |
| 请角色、子代理、后台的活 | `chat/tests_guest.rs`、`chat/tests_tasks.rs`、`src/chat/side.test.ts` | 被请的排在前面、下一回跳过，一回第 3 次拒，名单去掉在答的、删了的角色不冒充 Picky；五种子代理的工具照表；后台的环境没闸门、不能再派、不能写；做完先落库再占位、两件一起做完只接一回、站主在答时等那一回；卡接回派活的那一支（0031 之前的照旧）；关 Pith 时没做完的下次存一张「没做完」、不重跑；一段最多 4 件；花钱照月上限 |
| 写工具和权限、说明书、插件开关 | `chat/tests_perms.rs`、`chat/tests_handbook.rs`、`edit/undo.rs`、`src/chat/{change,preset}.test.ts`、`src/settings/{perm,handbookMap}.test.ts` | 档只在一处查（扫源码守着入口）；先问出改库卡、勾一半做一半，直接做留一行能撤；卡出来以后改过的、删了的、换成链接的跳过；redo 清掉以后再撤算已撤；花钱门槛（单次 $0.5、算不出、24 小时同类合计 $5、月上限），概念研究确认时重报价；报告进知识库照权限；说明书的数据从真清单来；技能复制、改、新建（重名、名字不合规矩、空正文拒）；关掉一个插件它的工具、技能、斜杠命令、「先问」、权限那组都没了，必带的关不掉；「自己用」关了不进名录、`/` 点名照用，删站主的技能 |
| 深度调研 | `chat/tests_report.rs`、`report/tests.rs`、`harness/gate.rs`、`kb/cite.rs`、`src/report/{chart,report}.test.ts` | 先问三题（几张卡答的加起来、跳过、问不了站主当问过）才放搜和读，被拦的同一调用反复调算打转；报告里每个编号都是工具真交回过原文的（子代理复述的、旧报告和知识库块里内嵌的不算），图上的数在原文里、对照表的数格也核，范围写法拒；同一批先读后写看得见；`report_read` 只读这段对话的；计算编号只看这一支；新一版不盖站主手改过的材料；删对话报告留着、版本不再挂着被删的消息 |
| 对话、角色 | `chat/tests.rs` | 内置角色改了不多出一个、删掉就是改回默认；给模型看的对话照存下的重放；回答 body 的段落、卡片、transcript；代码围栏留着空行；等着的卡重开后还在、接着开一回并进同一条；新消息收卡；旧问题卡还读得出；以前的概念研究在有对话前列一条 |
| 知识库 | `kb/tests.rs`、`kb/folder_tests.rs`、`kb/tests_table.rs`、`src/kb/refs.test.ts` | 一份材料进几个库、同一来源只种一次；切块（改正文时同一位置的块 id 不变）；检索（没向量只按词并说明、中文问题从译本映射回原著、勾了空库找不到）；读原文不出这一章；引用编号 `[P12]` → `[n]` 和页边注；对齐用上相似度；本机文件各格式（Markdown、字幕、GBK 文本、Word、存下的网页、EPUB、图片、表格：按表按行切、物理行号、表头、合并格、上限）、再种是同一份；文件夹（跳过的、改过的、不在了的、停下接着种）；本机 PDF、扫描件亮段；导入文献库 |
| 联网 | `web/tests.rs`、`web/gemini.rs`、`web/download.rs`、`web/content.rs`、`web/claude.rs`、`web/tavily.rs` | 搜、取回存快照、分段带 `[W12]`、同样的内容只存一份、只取这段对话出现过的网址、重抓按编号对回同一段、`web_find`、文中的图读到才下载；各家用自己的搜索、没有的退到 Tavily 或借别家；账本记 `chat_web`；抓取走引擎（跳转、内网、大小、间隔、停）、编码（GBK、Big5、UTF-16） |
| 项目、交接 | `project/tests.rs`、`project/read.rs`、`project/context.rs` | 三种骨架逐个文件核对、有东西的文件夹整棵树不变、文件夹的规矩、挪了地方按 `.pith` 认回；读工具走不出项目（`..`、绝对路径、软链接）；交接单编号、没读过 `HANDOFF.md` 就拒、挂上的项目只多 `tasks/`；接回（有 Git、没 Git）、报告只种一份；`FILE-n` 只认这段对话的库 |
| 命令行 `pith`、暂存箱 | `cli/tests.rs`、`project/inbox.rs` | Pith 的连接一直开着：项目里、项目外（退出码 2）、挂上的、没引用库的项目；只看得到引用的库；`kb file` 是克隆、路径不露、再拿一次不多一份；向量建好才按意思找；`inbox add` 去重；跑完数据目录里 `-wal`、`-shm` 以外的文件没变。`0022` 重建 `passages`：编号和图挂的块不变、删了再加不重用（`transfer/tests.rs`） |
| 技能、插件 | `plugins.rs`、`project/tests.rs`、`src/settings/flowLayout.test.ts` | 十个插件读得出、和工具表对得上、名录顺序固定；流程图的小标题在技能里真有、摆得开；项目技能三处、软链接指同一份只算一次、指到项目外的不认；`propose_skill` 没点「存」不落盘、带密钥的拒；`/名字` 加上技能；站主的技能随整库导出恢复 |
| 项目工具：写、跑、撤销 | `project/{write,v4a,notebook,sandbox,shell,risk,spill,undo}.rs`、`project/tests.rs`、`engines.rs` | 写不出能改的文件夹、进不了 `.git`、换已有文件要这一回读过；一批改动要么全做要么不做；V4A 的增改挪删、宽松匹配留原缩进；Notebook 的单元格、输出和图；沙箱里写不出项目，数据目录、`~/Zotero`、别的项目、家目录别处出了沙箱也够不着，密钥不进环境、`PITH_API_KEY_FILE` 指的文件读不到，Coding CLI 起不来（同名的、软链接到装的位置的都拦，别的名字照跑）；只有 `add`、`commit` 算提交，推送和改历史拒、删项目和 `.git` 先问；超时杀整组进程；长输出留头尾和整份文件、密钥遮掉；撤销把删的拿回来、新建的拿掉、改的还原，后来改过的先问；引擎出的新文件落在项目里、能撤销；Pith 算不了钱的引擎工具不给 |
| 编码角色、「工」「审」、窗口 | `project/tests.rs`、`project/workers.rs`、`window.rs` | 「工」只改得了划给它的、同一批里重叠的拒；一回分工、审、提交用模拟模型走一遍；同一个项目一回拿着笔、别的等；关主窗口只藏、有回答在跑时退出先问 |
| 后台命令、截图、预览窗、提示词库 | `project/background.rs`、`project/page.rs`、`preview.rs`、`prompts.rs`、`project/tests.rs` | 后台命令随这一回停、留着的随 Pith 停、认出本机地址和端口；截图和预览窗只认本机地址、内容规则是本机那几条加 Pith 自己；提示词库从空的开始，存、用、改、删 |
| Word 集成 | `word/*.rs` | 本机服务（令牌、Origin、分块、超大、`service.json` 0600）；宏协议（插入、编辑、删除、切样式、旧名换新、Zotero 转换、搜索窗一次一个会话）；样式（内置清单与 CSL 文件一致、导入、依赖样式）；CSL 映射；模板含全部回调与图片；装进临时「家目录」再卸载 |
| 排版 Agent | `agent/*.rs`、`agent/tests.rs` | 整条流程用模拟模型和合成文档（提炼 → 规范 → 计划 → 排版 → 报告，原文件不变）；预算按最坏情况拦；截断 / 拒答 / 格式不对照样记账且不存结果；出处摘录核对、数值换算；计划里不存在的样式、编不过的正则、越界的分节被丢掉 |
| 文档引擎 | `crates/docx-engine/tests/`（`w5_layout`、`structure`、`outline`、`cite`）、`crates/docx-engine/src/` | 结构类排版六类、单面 / 双面、重复执行不重复加；**把排好的文档逐项改坏，校验器都查得出**；计划预览的命中数 = 排版器实际改的段落数；引文刷新、独立核对查出手改、Zotero 域代码转换、VBA 和模板生成确定 |
| 引文排版（前端） | `src/cite/*.test.ts` | citeproc-js：APA / GB/T / Chicago 的引文与书目、全部内置样式能排；GB/T 页码在方括号外「[2]17」；前后缀、中文全名；概念研究的页码 + 段落号写法 |
| 轻量 Markdown（前端） | `src/chat/markdown.test.ts` | 小标题、列表、段落按顺序拆开；整行加粗算小标题；`>` 引文连成一段；表格 |
| 文献库表格（前端） | `src/library/window.test.ts` | 窗口化：每行位置、看得见哪几行、让某行露出来滚到哪 |
| 研究用的纯逻辑 | `crates/research-engine`（单元测试） | 认数、文字折叠、可信度、Markdown |
| 概念研究 | `crates/concept-engine`（单元测试、`tests/text.rs`、`tests/flow.rs`、`tests/reanchor.rs`）、`concept/tests.rs`、`concept/reparse_tests.rs` | 单元、角色、段落号、页码（不一直往下带）；对齐（合并、拆分、多出一段，结果确定）；`SKILL.md` 格式检查；四种入口、反方、推演；**改坏**（引文改一个字、挂错段落、标成原文却没有锚点）都拦下；重新解析（uid、id、对齐、研究跟过去，中途出错整个回滚）；EPUB 经 engine-txt 读出 |
| 本机模型、语义检索 | `local/*.rs`、`concept/semantic.rs`、`crates/concept-engine/src/excerpt.rs` | 清单取每类第一个、只停自己启动的；向量只建一次、文字变了只重算那一段；索引没建、重排用不了、向量服务用不了各有退路；长文挑片段都是原文里连续的文字 |

## 升级流程（每次加 migration 都靠它，`decisions/0013`）

1. `migrations_only_add`：migration 只建表、加列、建索引。要改数据、删东西的是例外，为它单独写升级测试（`0022`：`passage_ids_survive_the_rebuild`；`0032` 删旧事实调查的表：`old_research_tables_are_dropped`，用冻结的 `library-v31.json`）。
2. `every_old_version_upgrades_without_loss`：合成的完整库投影到第 1 … N-1 版 → 升到最新 → 旧数据逐表一致、App 的读取全部能用（`exercise`）。
3. `frozen_fixtures_upgrade_to_latest`：`src-tauri/fixtures/library-vN.json`（当时的代码生成）恢复 → 升级 → 同样检查。**加新 migration 之前**先冻结当前版本（生成后提交，提交过的不改）：`cargo test -p pith --lib freeze_fixture -- --ignored`；忘了先冻、migration 已经加上的，`PITH_FREEZE_SCHEMA=<版本>` 把合成库投影到那一版再冻（还没提交的那一份可以重冻）。

## 手动跑的

格式：`<环境变量> cargo test -p pith <测试名> -- --ignored --nocapture`；每个测试完整的环境变量写在它自己的注释里。测试名要写全（`real_copy` 这样的前缀会连带跑别的，其中 `real_copy_lookup` 会联网）。

| 测试 | 要什么 | 看什么（记在哪） |
| --- | --- | --- |
| `real_copy_imports_without_loss`、`real_copy_export`、`real_copy_csl`、`real_copy_tokenizers` | `ZOTERO_COPY_DIR=~/ResearchLab-test/zotero-copy` | Zotero 副本导入 + 写入核对；导出再恢复逐表一致；每条能换成 CSL-JSON；两种中文分词的对比 |
| `real_copy_lookup`、`real_network_samples` | 同上；`RL_CONTACT_EMAIL`；联网 | 联网补全对真实接口 |
| `real_copy_pdfs`、`real_copy_background_reading`、`real_notion_pdfs`、`real_scan_marks` | 同上（后两个见注释） | 逐份读 PDF、导入后台读完再搜、碎行的文字层、真扫描件亮段 |
| `cargo test -p zotero-import -- --ignored` | `ZOTERO_COPY_DIR` | Zotero 读取层与审计，副本读完不变 |
| `real_thesis_zotero` | `PITH_THESIS`（默认 `local/real-thesis/src/` 里的终稿） | 真实论文的 Zotero 引文在 Word 外转换，和 Zotero 原来显示的逐处比（`0017`） |
| `prepare_e2e_library`、`prepare_e2e_thesis` | `ZOTERO_COPY_DIR`、`PITH_E2E_DIR=<空目录>` | 把副本导进一个目录留着，给下面「Word 端到端」和界面排查用 |
| `real_epubs_first_three_chapters`、`real_epubs_full_alignment`（`-p concept-engine --test real_books`） | `PITH_BOOK_EN`、`PITH_BOOK_ZH`（`local/wealth-of-nations/`）；可加 `PITH_EMBED_URL`、`PITH_EMBED_MODEL` | 两本真实 EPUB 的解析、归类、全书对齐（`0025`、`0038`） |
| `real_reparse` | `PITH_ACCEPT_DIR=<数据目录的副本>`（会被改）、`PITH_EXPECT_SAME=1`、`PITH_PERTURB=1` | 每份 EPUB 文本重新解析，研究逐句跟过去 |
| `real_embedding`、`real_rerank`、`real_semantic`、`real_excerpt`、`real_alignment` | `PITH_LOCAL_MODELS=real`（经 `llmctl.sh` 启动服务，测完 `llmctl.sh stop embedding` / `stop rerank`） | 真的本机向量和重排；两本书的对齐比较（`0038`） |
| `real_pages_fetch_render_and_find` | 联网，不花钱 | 维基百科一页、只有脚本外壳的页渲染后有正文、没出现过的网址不取 |
| `live_page_images`、`live_max_output`、`live_presets`、`live_native_search` | `PITH_API_KEY_FILE`，`PITH_ONLY=<接口>`；各几美分以内 | 页图的三家编码、最大输出收不收、推荐的每个模型走一回工具调用、接口自带的搜索（`0048`、`0051`） |
| `real_concept_run`、`import_concept_runs` | 见下 | 概念研究真实验收（`0025`）；把研究导进另一个数据目录 |
| `real_thesis_digest`、`real_agent_extract`、`real_agent_plan`、`real_agent_reapply`、`real_ruleset_spec` | 见下 | 排版 Agent 的真模型验收和不花钱的复查（`0018`、`0019`、`0021`） |
| `real_chat_acceptance`、`real_pdf_acceptance`、`real_kb_acceptance`（`chat/acceptance.rs`） | 见下 | 1.1.0、1.2.0、1.3.0 的真实验收（`0040`、`0043`、`0046`） |
| `real_survey_acceptance`（`chat/acceptance_survey.rs`） | `PITH_API_KEY_FILE`、`PITH_ACCEPT_DIR`，命令在注释里 | 2.0.0 第 16 期深度调研的真跑（`0069`） |
| `real_intake_acceptance`（`import/acceptance_intake.rs`） | `PITH_API_KEY_FILE`、`PITH_ACCEPT_DIR`、`PITH_INTAKE_FILES`（`local/import-1.3.0/资料`）；联网，Haiku 几美分 | 2.0.0 第 17 期入库的真跑：真 PDF、arXiv 号、DOI、ISBN 走同一条路，打印每条的字段和来源、补全的提议（`0070`） |
| `real_app_acceptance`（`chat/acceptance_app.rs`） | `PITH_REAL_MODEL=1`、`PITH_API_KEY_FILE`（只放 Anthropic 一把）、`PITH_ACCEPT_DIR`、`PITH_SCENES=<场景,场景>`；可选 `PITH_MAIN`、`PITH_ACCEPT_BUDGET`（默认 18）、`PITH_TURN_SECS`、`PITH_INTAKE_FILES` | 2.0.0 第 18 期的真实验收（`0071`）：模拟运行时上一个真的 `AppHandle`，调真的命令函数走 App 那条路（占位、权限、压缩、ASK 卡停住再接着跑、后台的活）。场景：`intake`、`tools`、`long`、`compact`、`cite`（2.0.3：连着编号）、`background`、`library`、`complete`、`roles`、`survey`、`code`、`work`、`research`、`takeover`；每个场景导出 `<数据目录的上一级>/out/<场景>.md`。不设 `PITH_REAL_MODEL` 就用模拟模型把驱动走一遍（不花钱） |
| `bench_rebuild_5000`；`RL_WORD_DOCX=<绝对路径> cargo test -p docx-engine --test format -- --ignored`；`node scripts/pdf-check.mjs <storage 目录>` | | 索引重建耗时；真实论文过文档引擎；PDF 兼容性 |

### 对话的真实验收（`chat/acceptance.rs`）

和 App 走同一条路（网关的真模型、`ChatEnv`、本机检索、真联网），回答存进 `PITH_ACCEPT_DIR`；`PITH_ROUNDS` 空着只建库、不花钱，轮次的名字在文件里的 `ROUNDS`、`PDF_ROUNDS`、`KB_ROUNDS`。

```bash
PITH_LOCAL_MODELS=real PITH_API_KEY_FILE=<密钥文件> PITH_ACCEPT_DIR=$PWD/local/acceptance-<版本>/data PITH_ROUNDS=<轮次,轮次> cargo test -p pith --lib <real_chat_acceptance | real_pdf_acceptance | real_kb_acceptance> -- --ignored --nocapture
```

- `real_chat_acceptance` 另要 `PITH_BOOK_EN`、`PITH_BOOK_ZH`（第一次解析、补向量约 6 分钟）；Vertex 的轮次要 `PITH_VERTEX_PROJECT`。
- `real_pdf_acceptance` 另要 `ZOTERO_COPY_DIR`，可加 `PITH_EXTRA_PDFS`；每个 PDF 的引用还核对点开在那一页找得到框。
- `real_kb_acceptance` 另要 `PITH_FOLDER`（材料在 `local/import-1.3.0/`），可加 `PITH_URLS`、`PITH_TO_LIBRARY`。
- 在正式版的真窗口里接着看（不碰正式数据和钥匙串，先退出开着的 Pith）：`PITH_DATA_DIR=<那个数据目录> PITH_REAL_MODEL=1 PITH_API_KEY_FILE=<密钥文件> /Applications/Pith.app/Contents/MacOS/pith`。

### 概念研究

```bash
PITH_REAL_MODEL=1 PITH_API_KEY_FILE=<密钥文件> PITH_ACCEPT_DIR=<数据目录> PITH_BUDGET=<月上限> PITH_STAGE=run PITH_REQUEST='<请求>' PITH_GO=1 cargo test -p pith real_concept_run -- --ignored --nocapture
```

`PITH_STAGE`：`books`（不联网：`PITH_BOOK_EN`、`PITH_BOOK_ZH` 进文献库、解析、对齐）；`pdf`（`PITH_PDF` 经 Mathpix 转文字）；`run`（`PITH_TEXT=en|zh|pdf`，`PITH_REQUEST` 是页面发的请求，如 `{"skill":"chapter","entry":"chapter","unit":"I.i"}`；先打印确认框，加 `PITH_GO=1` 才发送）；`search PITH_SEARCH=<词>`；`export PITH_RUN=<uid>`；`quotes`。密钥文件每行 `名字=密钥`（`openai=…`、`mathpix=app_id:app_key`）。导进另一个数据目录：`import_concept_runs`，用法同上。

### 排版 Agent

1. 不联网，先看要发多少：`PITH_THESIS=<论文.docx> cargo test -p pith real_thesis_digest -- --ignored --nocapture`。
2. 提炼：`PITH_API_KEY_FILE=… PITH_ACCEPT_DIR=<目录> PITH_REQ_DOCS=<文档 1>:<文档 2> [PITH_HUMAN_SPEC=<人工规范.json>]` 跑 `real_agent_extract`。
3. 计划并排版：`PITH_RULESET=<第 2 步打印的规范 id> PITH_THESIS=… PITH_MODE=brief|full [PITH_HUMAN_PLAN=…]` 跑 `real_agent_plan`。账本在 `PITH_ACCEPT_DIR`，合计超过 `PITH_ACCEPT_BUDGET`（默认 5 美元）就拒。
4. 不花钱地复查（引擎改了以后，用存下的计划重排到 `PITH_OUT_DIR`，路径用绝对路径）：`PITH_ACCEPT_DIR=… PITH_RULESET=… PITH_RUN=<计划 id> PITH_THESIS=… PITH_OUT_DIR=…` 跑 `real_agent_reapply`。
5. 不联网地试引擎：`cargo run -p docx-engine -- apply <论文.docx> --spec <规范.json> --plan <计划.json> --out <新文件.docx> --report <新文件.md>`。

## Word 端到端（`decisions/0016`）

不碰 `~/Pith/`：先准备一个临时数据目录，再让 Pith 用它。

1. `prepare_e2e_library`（上表）把副本导进 `<目录>`。
2. 开发版：`pnpm dev` 开着，`PITH_DATA_DIR=<目录> ./target/debug/pith`；打包版：`pnpm app:build` 后照 `README.md`「运行」用 `PITH_DATA_DIR` 打开。
3. 不经 Word 先测服务（端口、令牌在 `<目录>/service.json`）：`curl -H "Authorization: Bearer <令牌>" http://127.0.0.1:<端口>/v1/ping`；宏协议 `POST /v1/word`（格式见 `src-tauri/src/word/bridge.rs` 文件头）；Word 外 `POST /v1/docx/refresh`、`/v1/docx/verify`。
4. 先备份站主自己的桥接脚本（`~/Library/Application Scripts/com.microsoft.Word/Pith-bridge.sh`、`Pith.scpt`：测试用的 Pith 安装时会改连测试目录），再 设置 › Word › 安装到 Word；只是测试也可以直接用 Word 打开 `<目录>/word/Pith.dotm`。
5. 用 Word 打开一份论文副本：Convert Zotero、Add/Edit Citation（插入、编辑、删除；概念研究的「卡片里的原文」）、Style、Bibliography、Refresh、Open Pith；存盘后 `/v1/docx/verify` 核对。用自动化点选项卡时先移动鼠标再点。
6. 测完退出 Word 与测试用的 Pith，把第 4 步的桥接脚本放回去。

- **在 Word 里看排版结果**（`0021`）：`bash scripts/word-pdf.sh <排好的.docx> <输出目录>` 用 Mac Word 导出 PDF、逐页渲染、列出每页页眉页脚、标出空白页（`BLANK-BODY`）；原件不动。Word 是沙盒应用，第一次往某个目录写会弹授权，所以固定用一个输出目录。只渲染已有的 PDF：`swift scripts/pdf-pages.swift <in.pdf> <输出目录> [倍数]`。
- **调试模板**：`cargo run -p docx-engine -- dotm <输出.dotm> --bas <模块.bas> --ribbon <customUI.xml>`；`cargo run -p docx-engine -- vba-dump <vbaProject.bin>`。Office.js 路线保留待用：`cd poc/word-addin && pnpm check`。

## 界面和帧

- **`?mock` 截图**：无头 Chrome（visual-atelier 的 `playwright-core`，`channel: "chrome"`）在 1280 × 800、900 × 560，亮、暗各截一遍；`reducedMotion: "reduce"` 下用 `document.getAnimations()` 列出还在跑的动画。
- **真窗口**：`?mock` 不走 Rust、不走协议和事务，每版末尾在真窗口里点一遍。开发版是裸的可执行文件，整屏控制截不到：打 `pnpm tauri build --debug --bundles app`，`PITH_DATA_DIR` 指测试目录启动 `target/debug/bundle/macos/Pith.app/Contents/MacOS/pith`，用完删掉这个 `.app`（免得系统多认一个 Pith）。

### 换配色的帧（`decisions/0032`、`0033`）

动效卡不卡要在 WebKit 里量（无头 Chrome 用 GPU 画 SVG 滤镜，量不出来）。先 `pnpm dev`，小窗口会浮在最前面一两分钟（看不见的窗口 WebKit 会停掉动画帧）：

```bash
swiftc -O scripts/webkit-perf.swift -o /tmp/pith-wk && /tmp/pith-wk "http://localhost:1430/?mock&perf"
```

`?perf` 量一遍 `small`（假数据原样；文献库表格已经窗口化，不再复制成 1500 行），`?perf=water` 只量外观页那两次；每遍换三次配色，各记 2.4 秒里的帧数、点下去到第一帧、超过 34 毫秒的帧，满帧 144 左右。小窗口里没有 Tauri，**整页水面**（原生截图 + WebGL）要在真 App 里量：打一个换了包名、带探针的测试包，数据放临时目录，探针自己去外观页换两次，结果 POST 到本机 7788：

```bash
pnpm tauri build --debug --bundles app --no-sign --config '{"identifier":"com.elenskye.pith.check","productName":"Pith Check","build":{"beforeBuildCommand":"NODE_ENV=development VITE_PITH_PERF=water pnpm exec vite build --mode development"},"bundle":{"macOS":{"signingIdentity":null}}}'
open -n --env PITH_DATA_DIR=<临时目录> "target/debug/bundle/macos/Pith Check.app"
```

结果里的 `water` 是拍照、上传到 GPU、点下去到开始动各花的毫秒数。用完删掉 `Pith Check.app`。
