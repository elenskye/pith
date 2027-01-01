# 架构

只写跨模块要一起守的约束和坑；模块各自怎么做看文件头注释。工程约定见 [CLAUDE.md](../CLAUDE.md) 规则 5，数据见[数据结构](schema.md)，取舍见[决定](decisions/README.md)。

## 通用规矩

- 加、改 Rust 命令时一起改 `src/shared/ipc.ts`、`src/dev/mockIpc.ts`。Tauri 类型用 `crate::` 下的别名，真的和模拟的运行时才都能编译。
- 事务提交以后才更新搜索索引。联网、调模型、供应资源这类慢事在主库锁外做。`VACUUM INTO` 要在事务外。
- `convertFileSrc` 把斜杠编码成 `%2F`：`rl-file://` 先解码再认子路径。
- `ureq` 要显式指 native-tls：只开了这一个，默认的 rustls 连接器碰 https 会 panic。
- 主窗口关着 Tauri 的 `dragDropEnabled`，HTML5 才收得到拖放。
- 藏着的面板用 `overflow: clip`：用 `hidden` 时焦点会带动整屏滚动。弹层用 `useAnchoredPop`，长设置列表用 `ScrollList`；纯显示偏好用 `useStoredState`，不进库和导出。
- 文本框关掉 macOS 自动更正（`plainInputs.ts`）：作者名、DOI 要原样存。
- pdf.js 的页要 `content-box`，并还原 App 的 `.page` 样式，不然画布和文字层错位；Vite 去重保证和阅读器套件用同一份 pdfjs-dist。

## 窗口和开机自启

- 退出前的存盘登记在 `app/flush.ts`，加了会晚存的编辑器要登记。⌘Q、程序坞、注销、脚本都走（`window/terminate.rs` 接 `applicationShouldTerminate`，最多等 5 秒）：第一次存盘失败留在主窗口，再退出就不拦；注销到点放行。
- 菜单栏图标只在正式版或 `PITH_TRAY=1` 有；`--hidden` 启动靠它，没有图标就照常开窗口。
- 开机自启只有正式版写系统的 LaunchAgent 目录，其他构建写进数据目录。

## Studio 和原件

- 改 Studio 里的文字文件（笔记、摘要、导图、技能、报告章节）一律走 `notes::commit_files`：写锁（App 和 MCP 共用）、快照、原子替换、日志、索引都在里面。要求可撤的写，拍不成快照就不写。排出的 Word、演示稿、原件、网页、对话全文各有自己的写法，不经它。
- 盯 `Sources/` 时先认回挪动的原件，再同步改动的路径；认回失败就留着重试，不能先同步，否则旧段落会当成没了。规则见[原件](decisions/data.md#原件)。
- 自己写的不能记成「外部改动」：同进程、跨进程的写都要去重。
- 向量服务没起来先建词索引，稍后补向量。

## 脉

- 点的 key：笔记、对话用 Studio 相对路径，报告、导图、演示、实验用文件夹路径，原文用 `item:<uid>` 或 `source:<材料 uid>`。顶层单个 JSON 导图的 key 是文件路径，但题名和激活读取的参数去掉扩展名。
- 改了 Studio、原文或答完对话要让脉的缓存失效。
- 连线、重名、次数的规则见[脉和激活](decisions/kb-chat.md#脉和激活)。

## Markdown 阅读器

- 打开 Studio 里的 Markdown 一律 `nav.openNote`，从点或双链来的走 `note/open.ts`（报告、演示稿、导图、实验、Pith 自己的对话各去各的地方）。双链指哪由 Rust 的 `graph::Names` 定，和脉同一套。
- 正文是数据：语法树直接画成 React，不经 HTML 字符串；原始 HTML 照字面显示，外网图片不取。公式由 Temml 建 MathML 节点，`trust` 不许开。
- 公式从严：钱数、转义的括号宁可漏认。改 `note/syntax.ts` 后用 `node --conditions=development --test src/note/parse.test.ts` 再跑一遍：micromark 的断言只有开发版有，平时的测试碰不到。
- 待办和问卷（头部 `form`）也在这里开，只有它们能改：`note_fill` 一次填一处，业务规则全在 `notes/form.rs`，交回重读的一整份。界面先照 `note/form.ts` 的 `apply` 变，存按次序走（`note/fills.ts`，一份文件一条队列，不跟着面板关；没存成的字留着，退出前补完）。每次交回画面上那份的 `rev`，文件已经不是它就不写。`apply` 只管样子，和 Rust 不一致时以交回的为准。
- 它们搜得到，不成脉上的点，也不进激活和相似笔记。

## 激活

- 全程只有一个绝对截止时刻（`activate::BUDGET`），等锁、查库、重排都算在内，新加的步骤也要收它。只用已经启动的本机服务。到时对话直接放弃，MCP 报 `locked`。
- 冲突稿不进结果，也不当邻居。
- 激活到的内容随消息的 `sent` 存下；重答时字、命令、引用没变就沿用，不重新激活。

## 思维导图

- 存盘和查戳串行；切图、切画布、离页时作废编辑信号，迟到的回写丢掉。显式存盘遇冲突要返回失败，依赖它的操作跟着停。
- AI 小窗的会话绑定打开时的那张画布；清对话先叫停，等在写的落盘。AI 写完登记正本的戳，前端靠它并进一步撤销；本地也改过就另存冲突稿。
- 正本见[导图正本](schema.md#导图正本)，读改约定见[导图决定](decisions/map.md)。

## Pith 工具与 MCP

- 本机、云端 MCP 共用 `pith_tools::mcp::request`，对话直接调 Rust，三处共用 `pith_tools/specs/` 的清单和参数校验。Pith 工具自己不调语言模型。
- 默认关着的：外部计费联网和 `access.rs` 的 `OPT_IN`。对话里的写工具另看权限档。
- 本机 MCP 是同一个可执行文件加 `--mcp`，另一个进程：不升级库，缺库或待升级时让人先开 App；没有盯盘线程，打开时自己检查 Studio 索引。`Studio/CLI/bin/pith-mcp` 由 App 启动和换 Studio 时重写，不手改；给客户端填的是 App 的可执行文件加 `--mcp`，不填这个脚本：它在「文稿」里，Claude 启动会被 macOS 拦（`Operation not permitted`）。
- 云端 MCP 的请求体：没授权的最多 1 MB，配过对的调工具最多 8 MB（两万位作者有两三兆）；本机的不限。
- 外部调用的日志在数据目录 `logs/`：`mcp.jsonl` 记连上、断开、每次调用（谁、凭什么认的、本机还是云端、哪个工具、成没成、原因、用时），`mcp-refused.jsonl` 记云端没放进来的请求。不记参数、结果、令牌；各满 1 MB 挪成 `.old`。查「没得到确认」先看这里有没有那次调用。办完才记，办到一半进程没了的看 `tool_calls` 的次数和时间（接下来就计数）；两边都没有就是没到 Pith。
- 取消（`notifications/cancelled`）：本机主线程只读，办和回话全在一个工作线程按先后做，输入结束时排着的办完再退；云端按（授权, 会话号, id）认，没带会话号又对上几处就不动。取消了的不回话。新的写工具在动手写之前调 `Ctx::go_on` 看一次，拿到锁后和落盘前再看，开始写了就做完这一批。付费引擎交回的附件照存；慢的工具把 `Ctx::cancel()` 接下去。日志另标 `cancelled`，`ok` 照实：办完才收到取消的是 `true`。
- 报告和演示稿读回在保存进度前决定交付。对话看本轮停止标记，MCP 同时撤掉取消登记。此前取消仍能用原游标，之后到的取消照常回话。
- 引擎清单按家缓存，开关文件或 `engine` 二进制变了才失效。

### 云端 MCP

- 只听回环地址，随 App 起停：正式版 8775，经 Cloudflare 命名隧道 `pith`（`mcp-pith.elenskye.com`）；其他构建 8776，不走隧道。DNS 有冲突不覆盖。
- 各个时限、次数看 `pith_tools/remote/oauth.rs`。刷新令牌一次一换，用了上一枚就作废整个授权；Gemini 例外，Google 要求每次交回同一枚。取舍见[Agent](decisions/agent.md#云端-mcp)。

## 引擎

- agent-engine 统一钉 `v1.7.5`，三处一起改：`src-tauri`、`crates/concept-engine`、`crates/pith-word`；用到新引擎才有的东西时升 `engines/mod.rs` 的 `MIN_VERSION`。包：engine-core、engine-pdf（`pdfium`、`fake`）、engine-web（`render`）、engine-txt、engine-excel、engine-word、engine-ppt、engine-image（只开 `documents`，给 engine-pdf 认扫描页的表格；最后的程序带 `-rpath /usr/lib/swift`，在 `build.rs`；图片、音频两组工具只经命令用）；测试另开 PDF、Word 的 `samples`。
- 模型用的工具经 `engines/` 调装好的 `engine` 命令，不走编译进来的包。文件编号换成真路径、临时输出换回编号都在这一层，私有路径不给模型。
- 哪些参数是文件、写工具改的是哪一份，只看清单的 `files`、`revises`，不按工具名另记。没有 `revises` 的一律另存，同名加「 (2)」，`save_as` 写了已有的名字也不盖。
- 花钱的工具都走 `engines/bill.rs`：报价 → 占月上限 → 引擎说要问才弹卡 → 带着同意的价当上限去调；调的时候涨价引擎会退回来，从报价重来。`result_unknown`（付没付说不清）、已经花了一部分的都不自动重试。
- 按次付费和引擎共用账本；模拟时账本底是数据目录。读账只经 `Book::try_entries`：转写先记估值、再补差额（可能是负的），逐行加会算错。

## 模型网关

- 月上限统一经 `agent::usage::fits`，App 和 MCP 合计；Pith 自己记过的联网不再加引擎那边的账。
- 思考签名、密文只回放给同一来源（Anthropic 按家）。Claude 5 系的签名绑着前面全部内容：凡是改发送历史的地方都要经 `harness/bind.rs`，从第一处变化起去掉后面的思考块，不然接口报错。
- 服务报错先遮密钥，再截短。

## Agent 循环和对话

- 真实验收也走 `ChatEnv` 和界面用的命令，不另写一条路。
- 按需加载的工具在这一批跑完后才进工具箱：同批的调用按请求发出时的工具箱判断。对话按压缩后保留的消息顺序重放附件、命令和加载记录，清单只在末尾追加。压缩以前的改动仍能撤，所以保留撤销入口。
- 重答先撤原回答里能撤的文件改动，再开新分支。
- 阅读器和导图 AI 房间的会话只在内存，不进库。

## 工具权限

- 档在给工具和执行时各判断一次：点了确认以后现读，期间被关掉的不执行。
- 子代理、导图小窗只拿到直接档的写工具，阅读侧栏一件都没有。

## 技能

- 供应原生模板、种入技能和脚本不进可撤销的日志，都拿 Studio 写锁，调用者不能拿着主库锁。规则见[Studio 技能](decisions/agent.md#studio-技能)。

## 项目和快照

- 禁区只在 `project::roots::off_limits` 定义，文献入库也用它。项目外的软链接不读。
- Office 是否开着统一问 `chat::opened::open_in_office`：锁文件名要按 NFC、NFD 各比一遍，自己比字符串会漏。

## 原文、PDF、联网

- 本机 PDF 的字按内容哈希存：读前读后各核对一次 SHA-256，对不上不切块，旧段落不能打开新文件。
- 文献库 PDF 对模型叫 `PDF-n`（附件号），本机文件叫 `FILE-n`；页码是从 1 起的物理页，页标签另给。
- 站主在阅读器里的标注和条目笔记经 `pith_annotations` 给模型（只读，站主定：标注的出口只做这一个）；PDF 文件里自带的标注归引擎的 `pdf_annotations`。续读的 offset 照抄 next_offset。已读部分有变就从头交回，标 restarted。颜色、种类的名字和 `src/reader/colors.ts` 同一套，改一边测试会报。
- 本机 PDF 的阅读位置按 `rl-file` 完整响应的字节算 SHA-256（响应头 `X-Pith-Pdf-Sha256`），不能先读文件另算：两次之间文件可能被换掉。

## 本机服务

- 向量、重排经 `LLM/scripts/llmctl.sh` 启动，只认第 3 版清单，`PITH_LLM_DIR` 优先。换 Studio 后旧的模型句柄不得再启动服务或发请求。启停见[检索和本机服务](decisions/kb-chat.md#检索和本机服务)。

## 文献库、入库、备份

- App 的 ⌘Z 是内存里的 SQLite session，MCP 的改动在 `library_steps`：撤销时两边在同一个写事务里按真实先后收步。冲突只丢那一步，失败整笔回滚，提交前查外键。
- `pith_library_add` 和入库队列共用查（`lookup::fetch`、`enrich`）、比重、建（`write::create`、`merge_into`），不写 `import_queue`；走 `chat/changes` 的计划和撤销。
- 题录里写着的附件，导入和入库共用 `import/attachments.rs`；队列要在第一次写条目的那个事务里收。
- 恢复先在锁外升级、校验来源，锁内才停补全、清过程状态、备份当前库、替换。见[整库导出和恢复](decisions/data.md#整库导出和恢复)。

## 报告

- 锁序：报告锁 → Studio 写锁。撤销排版时已经拿着写锁，只能试一下报告锁、拿不到就退，等的话会和写章互锁。

## 演示文稿

- 锁序：稿锁 → Studio 写锁。盯盘先补完没交完的稿和改名，再更新索引；MCP 没有盯盘，补完要当场同步索引。
- 各入口共用 `decks::draft::write`，只传怎么调引擎。`.pith/` 里的真路径一律换成稿引用再给模型。见[演示决定](decisions/deck.md)。

## 小实验

- `pith_lab_write` 不拿锁先检查（最长二十几秒），过了才拿 Studio 写锁，重读两份逐字节比过再经 `notes::commit_files_beside` 一次提交；读回、展示、导出用的须是检查过的那一份字节（`lab::read` 交回的）。
- 检查器是同一个可执行文件加 `--lab-check`，`main.rs` 在进 Tauri 之前分出去；窗口版和 `--mcp` 都这样起，同一个数据目录最多两个一起跑。标准输入断开它就自己退。App 更新后旧的 `--mcp` 进程会起到新版的检查器，版本对不上就请用户重开客户端。
- 单元测试里它起的是测试程序自己（`lab::child::entry`），真的可执行文件由 `tests/lab_mcp.rs` 测。
- `src/lab/runner.js` 由检查器和界面里的 Worker 共用，改了它旧的检查记录自动作废。
- 界面：`LabFrame` 把 `labDocument` 拼的整份文档放进沙箱 iframe；外壳的脚本和样式来自 Vite 插件的 `virtual:lab-shell`，改 `src/lab/shell/` 会热更新。父页面只收 `messages.ts` 核过的几种消息（会话号、大小、参数在不在范围）。
- 从别处打开一个实验用 `nav.openLab(编号)`（认 `spec.json` 的 `id`，改了名也开得到）；对话里的卡靠 `harness::perms::Row.lab`。`Studio/WonderLab/` 变了发 `labs-changed`；快照是笔记，存了、改了、撤了发的是 `studio-changed`。格式见[实验的文件](schema.md#实验的文件)。
- 进索引只取 `spec.json` 里给人看的字（`lab::net::words`）。声明写坏的留着点和编号，不留旧字。`studio_files.note` 对实验放的是 `spec.id`。

## Word

- 一次刷新经过：宏 → AppleScript → `pith-bridge.sh` → 本机服务 → Rust 出计划 → 前端 citeproc-js 排版 → 宏。排版在 WebView 里，所以 Pith 必须开着（脚本会启动它）。直接改 .docx 走同一份计划，两边的规则要一起改，见[引文](decisions/word.md#引文)。

## 文本层（书）

- 书的原文块和文本表共用段落序号，重新解析后一起重抄。删了书，已存的原文块照样能读。
