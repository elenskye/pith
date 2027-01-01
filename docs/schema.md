# 数据结构

只写 SQL 和代码里看不出的语义、不变量、易误解的取值。表和列合起来的样子：`(cat src-tauri/migrations/*.sql; echo .schema) | sqlite3 :memory:`。迁移规则见 [CLAUDE.md](../CLAUDE.md) 规则 5 和[数据决定](decisions/data.md#migration-和设置键)。

## 数据放哪

两个根：数据目录放库、派生数据和缓存（`paths.rs`），Studio 放站主的文件（`studio.rs`）。正式目录的限制见[数据决定](decisions/data.md#两个根)。

### 数据目录

| 位置 | 要知道的 |
| --- | --- |
| `library.db` | 主库，唯一进备份的东西；整库导出不带库文件，带转储 `library.json` |
| `search.db` | 派生，ATTACH 成 `search`：文献库、原文层、PDF、Studio 的索引，脉的线的原样写法。删了重建；结构变了加 `SEARCH_VERSION`，不写 migration |
| `pdf-text.db` | 派生但识别贵，ATTACH 成 `pdftext`，按文件 SHA-256 存每页的字。和 `search.db` 分开，免得重建索引丢识别结果；结构变了加 `VERSION` 会整个清空重读，只加表就不用加。`ocr_tables` 有一行就是这页看过有没有表格了，没有的是 `[]`；`ocr_table_tries` 记没认成的页试了几次、为什么（认之前就记，崩掉的也算），满 3 次不再试，引擎换版本从头数；认了表格的页，`pages.text` 是换好 Markdown 表的，`ocr_lines` 仍是识别的原行，切块从原行来 |
| `cache/text/`、`chat-images/` | 抽出的正文、给模型看的页图，能从原件重做 |
| `logs/` | 外部 Agent 的调用日志（[架构](architecture.md#pith-工具与-mcp)），不进备份 |
| `snapshots/` | 项目和 Studio 的影子 git 仓库；撤回记录在 Studio 的 `.pith/log.jsonl` |
| `agent/usage*` | 用量账本、在途占额和锁。不在库里：恢复旧备份不能抹掉花过的钱 |
| `format/plans/`、`intake/` | 学校排版的计划；拖进来拿不到路径的入库文件暂存 |
| `lab/` | 实验的检查记录 `checks/`（按内容认，最多 500 份）、连续没过几次 `tries.json`、检查器的两个位置锁。都能删 |
| `Trash/` | 只在非正式版：永久删除的原件放这里（正式版进系统废纸篓） |

### Studio

各文件夹归谁、Agent 能做什么见 Studio 根的 `CLAUDE.md`；下面是库和索引怎么对上它。

| 路径 | 要知道的 |
| --- | --- |
| `Library/<条目号>/` | 文献原件；没有父条目的附件在 `Library/a<附件 id>/`。`attachments.path` |
| `Sources/Web/` | 取回的网页，图在同名 `.assets/`。`web_pages.path`、`web_images.path` |
| `Sources/` 其他 | 原文层原地读，跳过隐藏文件、`.assets/`、软链接。`kb_files`；抽出的图记在 `kb_images.path` |
| `Chats/Pith/`、`Chats/<家>/` | 前者是对话全文（`conversations.path`，头部字段看 `chat/export.rs`），后者是外部各家的摘要（头部字段看 `pith_save_chat`）。`families` 是写过这份的各家文件夹名，最后写的排最后；没有就是只有存它的那一家写过。`client`、`model` 是最后一次写的 |
| `Notes/` | 见[笔记](decisions/data.md#笔记)；头部有 `form` 的是[待办和问卷](#待办和问卷) |
| `Reports/<名>/`、`Decks/<名>/`、`Maps/<名>/` | 一个文件夹一份，格式见下面三节。`Decks/` 只有受控层能写 |
| `WonderLab/<名>/` | 一个实验一个文件夹，格式见[实验的文件](#实验的文件) |
| `Projects/` | 新项目的默认位置，不进索引；项目根的 `.pith/project.json` 记着项目 `uid` |
| `.pith/log.jsonl` | 写入和撤回的日志；超过 4 MiB 轮转，只留一份旧的（`log.1.jsonl`），更早的撤不了。合并那条的 `note` 是留下的编号，`merged` 是被并的，没有编号的记原来的路径（早先的没有，照路径推；推出来的只用来认旧名，不当作合并过的凭据） |
| `.pith/moved.jsonl` | 不轮转：日志轮转掉之前收下挪过位置的、撤掉它们的、让出去的名字最后给了谁的那几行（同一种行，去掉快照），旧双链照它认旧名；撤销当它们过期 |
| `.pith/placed.json` | Pith 放过的内置文件（路径 → SHA-256），用来分清旧版内置和站主自己的同名文件，见[模板](decisions/report.md) |
| `.pith/ids.json` | [笔记和摘要的编号](decisions/data.md#笔记和对话摘要编号) |
| `.pith/*.lock`、`.pith/locks/` | Studio 写锁、报告锁、每份演示稿一把锁，App 和 MCP 进程共用 |

固定文件夹、`Library/<条目号>/` 和它下面放资源的子文件夹逐级须是实际文件夹：哪一级是软链接就不往里建、不写、不改名、不删（`studio::real_dirs`、`real_chain`）。Studio 根自己可以是软链接。

### 待办和问卷

`Notes/` 里头部写 `form: todo` 或 `form: survey` 的一份 Markdown，给模型看的写法在 `pith_tools/skills/pith-forms.md`。索引里是种类 `form`（`studio_files.note` 照旧放编号），日志里记成笔记。代码里不容易看出的约定：

- 头部只有 `id`、`form`、`title`、`due`、`client`、`model`、`created`、`updated`、`edits`、`submitted`；没有 `claim`。别的 `form` 值当普通笔记。
- 填只动三处：勾选框里那一个字、答案块、头部的 `updated` 和 `submitted`。文字答案存在题目最后的 ` ```answer ` 代码块，每页的话存在这一页末尾的 `### 补充（文字）`。交了以后还能改，`submitted` 不动，再交一次才换时间；Agent 改了整份的，`submitted` 去掉。
- 新旧按内容版本 `rev`（整份的散列）判，界面填表和 `pith_save_note` 用同一种；`updated` 只到分钟，不拿来比。Agent 的 `rev` 对不上，填过的全照文件里的；没带就退回。普通笔记没带或对不上都退回。对话摘要对不上退回；没带的，只有本家、而且盘上还是本家最后存的那一版（日志里的散列对得上）才收。规矩见 [Agent](decisions/agent.md#pith-工具和本机-mcp)。
- 页名、题目不能重复，存的时候退回。手写的里有同名的，对不上填的话是哪一处就不写：Agent 的改稿退回；界面上没存的字列在面板末尾，取走或丢掉以前不能提交。
- 界面没存的字只写回原来那条路径，而且版本接得上自己写的、或者还是同一个非空编号、那一格的字也还是动笔时那样（别人写的不盖掉）；不照编号去别处找。原路径没了、改了名、换了编号、换了 Studio（恢复备份也算）、一直读不了的，字留着，随便打开哪篇都列得出，等站主取走。
- 界面按「第几个」指一处，带上那一处的字；文件这中间被别人改了、字对不上就不写，让界面重读。
- 勾、填记进日志、能撤；Agent 交来整份时，字没变的那几处照站主勾过填过的留着，同一份再交认回原来那份。

### 导图正本

- `content.json` 就是 `.xmind` 包里的那份 sheet 数组。认不得的字段、键的顺序、重复键、数字和转义的原样写法都要留着，改一处只动那一处（`maps/ojson.rs`）；从 `.xmind` 带来的别的文件原样放着，导出时装回。
- 存之前查结构（`maps/mod.rs`）：主题 `id` 非空且画布内不重复，概要的 `topicId` 指得到主题，最深 200 层。前端和 Agent 写的都过这一关。
- 样式值（`style.properties`）一律写字符串（字号、线宽带 `pt`，字重不带单位），写成数字导出后 XMind 不认；读时两种都认。
- 画布选项用 XMind 自己的字段，没动过的图一个键都不碰：
  - 分支自由布局：sheet 的 `topicPositioning`（`free` / `fixed`）；旧图的 `pith.free` 照认，改了换成它。
  - 主题层叠：sheet 的 `topicOverlapping: "overlap"`，没有这个键就是不层叠；只在分支自由布局开着时有用。
  - 同级对齐：中心主题 `style.properties["alignment-by-level"]`（`actived` / `inactived`，XMind 就这么拼）；没写或 `inherited` 时看 `theme.centralTopic`。
  - 自动平衡（只对思维导图）：中心主题 `structureClass` 是 `org.xmind.ui.map`（及顺、逆时针）为平衡，`org.xmind.ui.map.unbalanced` 为不平衡，右边的一级分支数是 `extensions` 里同名 `provider` 的 `right-number`（字符串）。
- XMind 没有的放 sheet、主题的 `pith` 字段：画布的配色、背景、紧凑、线型、挂的原文 `sources`（脉上原文点的 key，顺序就是界面上的编号）；主题的 `branchColor`、`fill`、`border`（语义色，样式里同时写当时的色值）、拖过的 `position`、原文编号 `refs`（`["P12", "W3"]`）。
- 冲突稿的文件夹里有隐藏的 `.pith-conflict.json`：不进脉、激活，导出不带，改名时去掉。
- 索引只认 `Maps/<名>/content.json` 和顶层单个 `Maps/<名>.json`，供脉和激活用，普通的 Studio 搜索不找它。

### 报告的文件

- 稿件是 `大纲.md`（YAML 头、按顺序链到各章）、各章 `.md`、`参考文献.md`、`images/`；成品 `<名>-vN.docx`，站主改的就是它。文件夹改名、复制以后旧成品不改名：`record.json` 里出现过的名字也认（只在自己的文件夹里找），新排的接着编号、用新名字。同一个版号有几份、又不能靠留底认定旧的那份没动过，排版、建提交稿、读回都退回。没有自己留底的（另存的）借原稿的：先同名更低的，再别的名字同号的、更低的；定不了也退回。没有记录的只认文件夹现在的名字。
- `<名>.bib` 是 `pith_report_bibtex` 写的，再写就覆盖；不是 Pith 上次写的那份（站主改过、别处放进来的）不动，另存 `<名> (2).bib`。认法是和 Studio 日志里这个路径最后一次的散列比。
- `.pith/pristine/` 是刚排出来的原样副本，`.pith/record.json` 每版一条：
  - `pristine_from`：没有自己留底的另存稿固定借哪一份。
  - `read_back`：已读回的那份文件的 SHA-256，文件再变就要重读；读到一半的游标在 `reading`。
  - `retired`：撤销过的最高版号，不复用。
  - `log`：这次排版那条 Studio 日志的编号；撤销时对不上就是后来重排的同名文件，不动。没有这一项的（3.7.0 以前的、从留底补出来的、另存的）不核。
  - `data`：排这一版用的数据，`path`（大纲里写的那样）、`sha256`、`filled`（`键` 或 `键|值` → 填出来的样子）。大纲没写「数据」的、3.7.0 以前的、从留底补出来的没有这一项。
  - `pictures`：排这一版用的图，稿子里写的路径 → SHA-256，看 Word 落没落后用。3.7.3 以前的没有。
- 大纲 YAML 头的 `数据` 指到一份 `metrics.json`：Studio 相对路径，或登记过的项目文件夹（含挂的）里的完整路径、`~/…`。它是配置，不当封面字段。
- `验收` 同样是配置：站主验收过的那份 `metrics.json` 的 SHA-256，64 位十六进制。程序只比、不代写；写法不对排版退回。
- `术语` 同样是配置：改提交稿时不许丢的词，一列词，或用顿号、逗号、分号隔开的一行字。
- 提交稿是 `<名>-submission/`，格式同上，由 `pith_report_fork` 从终稿复制。**有 `.pith/base.json` 的就是提交稿**，`studio_index` 照它整个不收。基准建好以后不改，文件设成只读：
  - `base.json`：`schema`、`from`、`at`、`files`（复制的每个文件 → SHA-256）、`chapters`（照大纲的先后）、`data`（大纲里写的路径和 SHA-256，没有是 `null`）、`terms`、`seal`（前面几样的 SHA-256，改过就对不上）。
  - `base/`：大纲、各章、参考文献和 `metrics.json` 的原文；图只记散列。
- 提交稿的 `.pith/sent/v<N>/` 是第 N 版排版时读进来的各章原文（散列同 `record.json` 的 `chapters`），撤销那一版就跟着删；还有另存稿借着它的留底时，和留底一起留着。`record.json` 的 `order` 是排版时大纲里各章的先后，早先排的没有。
- `rounds/<YYYY-MM-DD>-<平台>-<第几轮>/` 是提交稿送检一次的东西，第几轮按平台数、跨日期接着数。`round.json`（最后写，有它才算一轮）和 `sent/`（送检那一版各章的原文，不改）由 `pith_report_round` 写；报告原件、`marked.json`（标出的段）、`changes.json`（改法，`owner: true` 是站主自己要改的没标出的段）、`record.md` 后来放进去。`marked.json`、`changes.json` 的行号都是 `sent/` 里那份的，从 1 起；`marked.json` 的 `round`、`platform`、`chapters`（章和散列都要齐）和 `round.json` 对不上，整份不用；`marks` 一块一条，表格一行一条（`line`、`end_line` 都是那一行），起止要正好是块的边界。`round.json` 的 `edited: true` 是送检的 Word 手改过，`sent/`、`filled` 是读回以后的；`unordered: true` 是认不出章的先后，不查调序。核对时每个平台取编号最大的一轮，它坏了就不查；比的是其中版号最大的送检版，早一版的报告标出的块在它上面字和数都没变才算：同一章块数、种类都一样就按位置对，结构变了的在这一章里找唯一对得上的，不跨章（整章换了文件名的除外）。放进了别的东西，这一轮就撤不掉。
- `Reports/` 下两种隐藏的暂存，启动时处理：`.fork-<编号>.pith-report.tmp` 是没建成的提交稿，清掉；`.unfork-<日志编号>.pith-report.tmp/<名>-submission/` 是撤销到一半挪开的，**不是垃圾**，编号对得上日志、里面是基准好的提交稿才放回原处（启动时、再建提交稿之前），别的原样留着。

`metrics.json` 是 `{"schema": 1, "metrics": {"<键>": {…}}}`，由研究项目的脚本写（技能 `pith-empirical`）。键用小写英文、数字、下划线，点分，每段以字母或数字开头。

| 字段 | 收什么 |
| --- | --- |
| `value` | 有限的数，必填 |
| `format` | `number`（默认）、`grouped`（千分位）、`percent`（乘 100 加 `%`）、`p`（0 到 1） |
| `decimals` | 0 到 12；省了照原值最短的写法，`p` 默认 3、至少 1 |
| `unit` | 原样接在后面，空格也由它写 |
| `label`、`aliases` | 稿子里怎么叫它，核对靠它认 |
| `simulated` | `true` 的键排不进报告 |
| `kind`、`source` | 说明用的文字 |

不认识的字段放过；认识的类型不对、键重复都报出是哪个键。占位符只有两种：`{{m:键}}`，和不带单位、`%`、`= ` 的 `{{m:键|值}}`。p 值写 `p {{m:键}}`，填成 `= 0.023` 或 `< 0.001`。

为什么这样存见[报告决定](decisions/report.md)。

### 演示文稿的文件

- `大纲.md`、`设计说明.md`，成品 `<名>-vN.pptx`。`.pith/` 里 `pristine/` 是留底，`draft/` 是草稿各次修订（给模型的名字是 `Decks/<名>/草稿-r<N>.pptx`）和起草时的底稿副本，`text/` 是改 `.md` 之前的原文，`out-<日志编号>/` 只在撤交稿途中有。
- `record.json` 坏了或缺键时另存成 `record-<编号>.bad`，草稿挪到 `draft-<编号>.bad/`，不清理：
  - `pristine_sha`（留底）和 `published_sha`（交稿）分开记，撤交稿只按后者核对。
  - `missed_base`：交稿中断期间底稿变过，读回后清除。
  - `retired`、`revisions`：版号、修订号的高水位，不复用。
  - `pending`、`renaming`、`rename_log`、`index_from`、`previous_names`：提交和改名中断后接着做用的，别当多余字段删。
  - 最近 5 版交稿和最近 5 份丢弃的草稿留着，供撤销。

为什么这样存见[演示文稿的决定](decisions/deck.md)。

### 实验的文件

文件夹里只有 `spec.json`、`canvas.js` 两份正本，合规的样例在 `src/lab/samples/`。每一项收什么、最多多少以 `lab/spec.rs` 为准，给模型看的写法在 `pith_tools/specs/pith_lab_write.json`。代码里不容易看出的约定（都归 `api: 1`）：

- **参数的值**：数归到档上，第 `k` 档是 `min + k × step`，四舍五入到 `min`、`step` 里较长的小数位（JS 用 `toFixed`），`max − min` 须是 `step` 的整数倍。交给画布的一组是：默认值 → 盖上站主调的（或预设、用例写的）→ 停在某一步时盖上那一步的 `values`。步骤的 `values` 不带到别的步，也不改站主调的。
- **步骤和轮次**：`step` 从 0 起，每步都从 `compute(params, step)` 独立重算。推演型 `init` 是第 0 轮，`step(state, params, round)` 的 `round` 从 1 起；改参数、切预设、重置都从 `init` 重演。`rounds.default` 是一次跑几轮，`rounds.max` 是硬上限。
- **`state`**：每次交回先核对（没有 `NaN`、`undefined`、函数，不是 Promise），再过一遍 JSON，下一次收到的是过了 JSON 的新对象；`draw`、`paint` 改它不影响后面。
- **随机**：`Math.random` 是 mulberry32，每次调用前由 `seed`、用途（算、画、铺底、载入）重置，算的再加轮次，和之前调过什么无关。画和铺底各轮同一串，随机摆的位置不会一轮一跳。
- **不变量的比较**：`approx`、`sum` 的容差默认 1e-6；`rises`、`falls` 在 `from` 到 `to` 之间均匀取最多 9 档，一路不降（不升）且首尾有差别，相邻两个差不过 1e-12（相对）的算一样。用例里写的、扫的参数不能是那一步盖住的。取不到的路径、类型不对都算没过。用例没写 `step` 看最后一步，没写 `round` 看第 `rounds.default` 轮。
- **`paint` 的 `ctx`** 不是真画布，是运行器给的一层：只有列出的方法和属性，颜色和 SVG 写法一样，由外壳经 `setup` 的 `look` 换成现在的色值。
- **画布里的交互**：`data-set="参数=值"`；`data-drag="参数 x|y 起点 终点"`，坐标是 viewBox 单位，两头对着参数的 `min`、`max`，可以反着，不能相等。
- **出处 `anchor`**：`ref` 和笔记引原文同一写法（`P12`、`W3`、双链）；还没切段的 PDF 写 `attachment` 或 `file` 编号加物理页码。`assumptions` 的 `anchor` 是第几条出处，从 1 起（命令 `lab_anchor` 的 `index` 从 0 起）。

快照是一篇笔记，没有别的正本。头部多一段 `lab: {"id": …, "step": 2, "values": {…}}`：

- `id` 是 `spec.json` 的 `id`；`values` 每个参数都有，记的是站主调的那组，不含那一步盖上去的；`step` 从 0 起，只分步型有，`round` 只推演型有。
- 只有存快照写得进。以后改正文、合并（跟留下的那篇）、改名都带着；交来的 Markdown 自己写的 `lab` 丢掉。
- 列表照现在的声明核：对不上的参数用默认，`step`、`round` 夹进范围。

`src/lab/svg.json` 是 SVG 的白名单，检查器和界面重建时照同一张；它的正则只用 Rust 和 JS 都认的写法。为什么这样定见[小实验的决定](decisions/lab.md)。

## 表的地图（53 张）

整库导出剔掉过程表 `import_queue`、`library_steps`，是 51 张。名字看不出用途的：

- 文献库：`files` 只按内容去重；`field_sources` 每个字段谁填的；`item_openalex` 参考文献，脉画论文引用线用；`local_reader_states` 没入库的 PDF 读到哪；`library_steps` MCP 改库的撤销步。
- 原文层：`knowledge_bases`（只有一行「原文」，`kb_id` 都指它）→ `kb_materials` → `passages`（`[P12]`）；`web_pages` → `web_blocks`（`[W12]`）；来源是本机文件的记在 `kb_files`。
- 文本层（书）：`concept_*`，名字是以前的，见[不改的旧名](decisions/data.md#不改的旧名)。
- 对话：`chat_asks` 问题卡，`chat_evidence` 证据账，`chat_summaries` 压缩摘要；`prompts` 是「/」单子里存下的提示词，和对话的系统提示词（设置 `chat.prompt`）无关。
- 工具：`tool_access` 只管 Pith 自有工具给各家的开关；引擎工具的开关在引擎那边，Pith 自己写工具的档在设置 `agent.permissions`。

## 约定

- 设置键、磁盘路径用过就不改名：旧库、旧备份、整库导出按名字读。
- migration 只加不删的例外（`migrations_only_add` 跳过它们，各有自己的升级测试）：`0022` 重建 `passages`、`0032` 删旧事实调查、`0033` 清库（只留设置、提示词、签名）、`0037` 角色并进设置、`0038` 知识库并成一层原文、`0042` 重建 `tags`、`creators`。
- 主键整数，另有文本 `uid`（ULID）。表之间用整数关联；Word 引文、整库导出、项目文件夹里的记录只认 `uid`。
- 全部 `STRICT`；时间是 UTC ISO 字符串，精确到毫秒，Zotero 导入的保留原值（`.000Z`）；枚举值在 Rust 里校验，不用 CHECK。
- 库里记的 Studio 位置一律相对 Studio，站主挪动后认回来时更新；例外是 `kb_files.path`（绝对路径，和 `copy_path` 指同一份）。
- 回收站：`deleted_at` 只写在直接删的那一行，子附件、笔记随父条目隐藏，恢复父条目自动回来。查「没删的」要连父条目一起看。
- 条目的列由 `item_fields` 推出，改字段只写 `item_fields`。非 Zotero 来源的字段映射成 Zotero 的名字，映射不到的记成「格式:原名」（`bibtex:howpublished`、`ris:M3`、`csl:genre`）；来源里没有对应位置的原始数据进 `source_meta`。`items.source = 'kb'` 只有旧数据有。
- 附件 `kind` 为 `linked_file` 的也已复制进 `Library/`，`original_path` 只是原来的位置；`embedded_image` 的父是 `note_id`。`status = 'missing'` 不是错误，文件回来自动变回 `ok`。`auto_name` 是程序上次起的名字，和现在的文件名不同就是站主改过，不再动。
- 标注的 `position` 和 Zotero 同格式（PDF 坐标 pt）；Pith 自己的种类只有 `shape`（`rects` 是外框，另有 `shape`、`width`，直线和箭头有 `points`）。
- 阅读位置：`reader_states` 按附件号，`local_reader_states` 按打开时实际字节的 SHA-256，`state` 都是 Zotero 格式。
- `metadata_lookups` 一条文献有几条时，详情和「待确认」要用同一个判定（`metadata::latest`、`REVIEW_IDS`）：OpenAlex 的记录挤不掉 doi.org / Open Library 还待确认的，也不在那几处另起待确认。联网回来先核对站主没改 DOI、条目没进回收站（`still_asked`）再写。设置 `metadata.enabled` 没有值是「还没问过」，不是关。
- `item_openalex.doi` 是发请求时问的那个，和条目现在的 DOI 对不上就不用；`openalex_id` 空着是查过、没收录，防止重复查。
- `field_sources` 优先级：站主 > 查到的 = 导入的 > 模型 > PDF 属性；没记来源但有值的当导入的。站主清空的字段也留一行 `user`（值空），谁都不再填。
- `tags`、`creators` 的编号永不重用：撤销按编号认行。整库导出带着各表用到的最大编号（`sequences`），恢复后接着排。3.7.0 以前存在对话里的改库步没有 `stableIds`，标签对不准的不撤。
- ⌘Z 不记 `edit/undo.rs` 的 `SKIP` 里那些表；加了派生、过程、阅读状态这类新表要列进去。
- 原文层：`passages` 的编号永不重用（`[P123]`、`kb_fts` 的 rowid、`kb_vecs` 都按它）。`(source_kind, source_ref)` 唯一由代码保证，没有约束。附件永久删除后来源改成 `attachment_gone`，块和页码留着；`passages.attachment_id` 因此不挂外键。PDF 的 `matter` 块是重切时对不上的旧段落（字进了表格的、识别的字变了的）：留编号和原文给旧引用，不进检索，排在那一页后面。`kb_files.meta.cut` 记本机 PDF 的段落切自哪份内容，和 `sha256` 不一样时旧段落不开新文件。`kb_materials.chunking` 是旧材料（0 按空行）和引擎切法（1）的分界，换切法会让旧编号对不上。
- Studio 索引：`studio_links` 存原样写法和规范化的地址键（`kind=url`），脉现算时才解析成点。`SEARCH_VERSION` 清空整个 `search.db`（连原文向量一起重算）；只变 Studio 内容规则的加 `studio_content` 的版本；折叠规则见[文献库](decisions/library.md#搜索)，`folds` 记各表重写到哪。
- `as_of` 只认 `YYYY`、`YYYY-MM`、`YYYY-MM-DD`，写坏的按没填处理。
- 网页：规范化最终网址、类型和各块文字、页码都相同只存一页（上次没图、这次有图的另存），搜索快照仍比最终网址和文件哈希；`web_blocks.key` 是 engine-web 的段落编号，内容变了是新的一页、同一段 `key` 不变。`web_pages.conversation_id` 只记第一段用到它的对话。
- 书：重新解析保持 `concept_texts` 的 id、uid。对齐是派生的，`concept_alignments.algorithm` 比 App 旧就重算；一对多写成多行 `concept_aligned_pairs`。
- 对话：`messages.parent_id` 0 是一支的开头，NULL 是老消息、按位置接前一条；`variant` 是重答的分支，`conversations.leaf_id` 是正在看的那一支。`author` 是 `you` / `pith`。`body` 是 JSON，加字段不改表。`conversations.skill`、`ref_uid` 只有旧对话有值。`chat_evidence` 含所有支，「这一支读过的」要从这一支的 `transcript` 现扫。
- `library_steps` 只留 100 行、7 天。恢复整库后它和 `import_queue` 清空，`library_watch.since` 改成恢复的时刻（不把旧文件当新的收）。
- Word 文档里的引文数据在自身的 `urn:pith:citations:v1` 部件，控件标签 `pith:cite:<ID>`、`pith:bibliography`；宏、桥、直接改 .docx 三处认同一格式。引文里每条文献的键照 CSL：`id`、`locator`、`label`、`prefix`、`suffix`、`suppress-author`，没有的不写，不认识的原样留着。
