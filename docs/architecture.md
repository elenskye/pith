# 架构

工程约定见 [CLAUDE.md](../CLAUDE.md) 规则 5；数据见[数据结构](schema.md)，取舍见[决定](decisions/README.md)。

## 目录

- Cargo 工作区统一输出到根 `target/`；`local/`、PDFium 静态库不进 Git。
- 视觉方案、阅读器套件、导图库的维护边界见[视觉](decisions/visual.md)、[引擎](decisions/engine.md)、[导图](decisions/map.md)。

## 通用规矩

- 新 Rust 命令同步 `src/shared/ipc.ts`、`src/dev/mockIpc.ts`。错误用中文。正式运行时和模拟运行时用 `crate::` 下的 Tauri 类型别名。
- 数据库打不开仍启动 App 显示原因；退出时合并 WAL。事务提交后更新搜索索引。
- `rl-file://` 只供资源显示，不暴露原件路径；`convertFileSrc` 会把斜杠编码成 `%2F`，先解码再认子路径。
- 转书的 Mathpix 先离线估价，再确认执行；导入前备份用 `VACUUM INTO`，须在事务外。
- 弹层用 `useAnchoredPop`；藏着的面板用 `overflow: clip`（否则焦点会带动整屏）。长设置列表用 `ScrollList`，纯显示偏好用 `useStoredState`，不进库和导出。文本框关 macOS 自动更正等自动输入功能，作者名、DOI 原样存。
- 主窗口关闭 Tauri 的 `dragDropEnabled`，HTML5 才收到拖放。
- pdf.js 内用 `content-box`，还原 App 的 `.page` 样式，避免画布与文字层错位；Vite 去重保证阅读器套件使用同一份 pdfjs-dist。
- `ureq` 显式指 native-tls；直连只开 native-tls，默认 rustls 连接器碰 https 会 panic。

## 窗口和开机自启

- 无可见窗口切到 `Accessory`，显示时回 `Regular`。`--hidden` 用于 LaunchAgent 隐藏启动。
- ⌘Q 和菜单栏退出时有回答在跑先问；同意退出后经 `app:flush`（前端在 `app/flush.ts` 登记）等最多 2 秒。首次存盘失败留在主窗口，再退出仍尝试存盘，有回执或超时均退；窗口不在或未加载直接退。
- 正式版 LaunchAgent 写系统用户目录，其他构建只写数据目录。

## Studio 和原件

- 换 Studio 当场切换位置、供应内置资源、刷新监听与本机模型；资源供应在主库锁外。原件的认回见[数据决定](decisions/data.md#原件)。
- Studio 写入统一走 `notes::commit_files`（受控演示稿另见[演示文稿](#演示文稿)）：进程内及跨进程写锁、快照、原子替换、日志、索引。要求可撤的写拍不成快照就不写。崩溃暂存只在能认回原位时清理，撤回前检查各级目录。
- 监听 `Sources/` 时先认回挪动的原件，再同步改动路径；认回失败留待重试，不先同步。演示稿先恢复未完成交稿、改名，再更新索引。节流见[文件监听](decisions/data.md#盯-studio-和入库文件夹)。
- Studio 索引的数据约定见[数据结构](schema.md#约定)。向量服务未就绪先建词索引，稍后补向量。
- 外部改动才另记日志；同进程与跨进程的自己写入去重，`Chats/Pith/` 的导出不计外部改动。

## 脉

- 点 key：笔记、对话用 Studio 相对路径，报告、导图、演示用文件夹路径；顶层单个 JSON 导图保留文件路径作 key，题名和激活读取参数取去扩展名的文件名。原文用 `item:<uid>` 或 `source:<材料 uid>`。回收站条目和已永久删除附件留下的材料不上脉。
- 双链重名时笔记优先；编辑次数取笔记头部或报告、导图、演示日志（导图同一小时算一次），原文、对话为 1。连线规则见[原文和对话](decisions/kb-chat.md#脉和激活)。
- 监听、原文同步及对话答完使脉的缓存失效。量帧见[测试](testing.md#性能探针)。

## 激活

- 多路候选按名次融合，再本机重排，只用已启动服务；全程一个绝对截止（4 秒），包括等锁和查库。对话超时可放弃，MCP 报 `locked`。
- 过期、取代关系和完整条目取舍见[脉和激活](decisions/kb-chat.md#脉和激活)。冲突稿不进结果、不当邻居。
- 每句激活（续写、`/init` 除外）随消息的 `sent` 存下；重答时字、命令、引用没变则沿用原来的 body。

## 思维导图

- 正本见[数据结构](schema.md#导图正本)，取舍与读改约定见[导图决定](decisions/map.md)。
- Agent 按图名读，文件夹正本优先，顶层单 JSON 也能读；写仍用文件夹正本。Markdown 合并认主题编号，不出现的编号连子主题删除，改动单有白名单。
- 存盘与查戳串行；切图、切画布、离页时作废编辑信号，丢弃迟到回写。字段小窗开着推迟外部刷新。显式存盘冲突返回失败，依赖它的操作停下。
- AI 小窗和阅读器共用内存房间，随机 session 绑定目标；清对话先叫停，等在写的落盘。AI 写图登记实际正本戳，前端据此并入一步撤销，本地也改过则另存冲突稿。

## Pith 工具与 MCP

- 两个 MCP 口共用 `pith_tools::mcp::request`，对话直接调 Rust，共用 `pith_tools/specs/` 清单与参数校验。Pith 工具自身不调语言模型。
- 默认开关以 `pith_tools/access.rs` 为准；外部计费联网及 `OPT_IN` 默认关，Pith 写工具另按权限档（如默认关闭 `pith_save_chat`）。工具出口见[Agent](decisions/agent.md#pith-工具和本机-mcp)。
- 本机 MCP 是同一可执行文件加 `--mcp`，逐行 JSON-RPC；启动、换 Studio 时生成 `Studio/CLI/bin/pith-mcp`（带数据目录）。MCP 不升级库，缺库或待升级先开 App。
- MCP 提供全量获准清单，自有工具长版；引擎清单按家缓存，开关文件或二进制变动使缓存失效。路径、另存约定见[引擎工具转出](decisions/agent.md#引擎工具的开关和转出)。

### 云端 MCP

- HTTP 只听回环地址；正式版 8775，其他构建 8776。正式版通过 Cloudflare 命名隧道 `pith`（`mcp-pith.elenskye.com`），DNS 冲突不覆盖。HTTP 随 App 起停。
- OAuth 动态登记、PKCE S256；连接窗口 120 秒（最多登记 3 次、授权一次），配对码、授权码各 5 分钟，访问令牌 1 小时，授权闲置 30 天或满 90 天到期。刷新令牌一次一换，重复使用上一枚作废授权。限流和配对见[Agent](decisions/agent.md#云端-mcp)，独立入口见[测试](testing.md#mcp-和-studio)。

## 引擎

- 编译进 App 的 agent-engine 统一钉 `v1.6.0`（`src-tauri`、`crates/concept-engine`、`crates/pith-word`）。包为 engine-core、engine-pdf（`pdfium`、`fake`）、engine-web（`render`）、engine-txt、engine-excel、engine-word、engine-ppt；测试另开 PDF、Word 的 `samples`。改钉规矩见 CLAUDE.md 规则 10。
- 模型工具经 `engines.rs` 调装好的 `engine`（最低 1.6.0），上下文带调用方、读文件范围、密钥、账本底和覆盖项；输入文件编号映射真路径，输出的临时路径换回编号。
- 文件写工具在项目对话及其子代理中提供，子代理不做须确认的写入；演示草稿另走受控层，普通对话也可写。Pith 自有的联网工具替代引擎对应工具，外部付费、路径规则见[引擎决定](decisions/engine.md)。
- 按次付费用真引擎共用账本，模拟时账本底为数据目录；清单和工具参数压缩约定见[Agent](decisions/agent.md#循环)。

## 模型网关

- 四种线协议共用模型网关；预设按当前对话、用途格、默认预设退回。导图、阅读和子代理的退回约定见[Agent](decisions/agent.md)。
- 月上限统一经 `agent::usage::fits`，App 与 MCP 合计，联网在 Pith 自有账中记过，不重复累加引擎账。占额、补记、价格见[预设和模型接口](decisions/agent.md#预设和模型接口)。
- 思考签名、密文只回放给同一来源（Anthropic 按家）。Claude 5 系签名绑定全部前文；改发送历史的地方统一经 `harness/bind.rs`，从第一处变化起去掉后面的 Anthropic 思考块。
- 密钥只经网关取；服务报错先遮密钥再截短。模拟与真接口的切换见[测试](testing.md#约定)。

## Agent 循环和对话

- 同段对话同时只答一句，先占位再存站主那句。真实验收同样走 `ChatEnv` 和界面所用命令。
- 核心工具常驻、其余按需加载，缓存前缀及子代理规则见[Agent](decisions/agent.md#循环)。同批按请求发出时的工具箱判断，批结束后才追加新加载的项。
- 一支对话由 `parent_id` 和 `leaf_id` 决定；重答新建分支，先撤原回答能撤的文件改动。引用、证据账、压缩见[原文和对话](decisions/kb-chat.md#引用编号和证据账)。
- ASK 先存回答再等，卡号不符返回 `CARD_GONE`。对峙记号与反方意见见[Agent](decisions/agent.md#对峙-hook)。
- 阅读器与导图 AI 房间的联网只在内存，工具范围见[导图](decisions/map.md#导图里的-ai)、[阅读器](decisions/library.md#阅读器里的-ai)。

## 工具权限

- Pith 自有写工具的档由 Rust 在给工具和执行时统一判断。确认后现读权限，期间被关掉的工具不再执行。外部各家只用开关。
- 子代理与导图小窗只给 Auto 写工具，阅读侧栏不给写工具。按次花钱的门槛见[需求](requirements.md#总体)，MCP 无法发卡的付费调用见[引擎决定](decisions/engine.md)。

## 技能

- 正本、种入和改动规则见[Studio 技能](decisions/agent.md#studio-技能)。原生模板供应与技能种入不计入用户的可撤销日志。
- 重答旧对话中已不存在的斜杠命令时告知模型命令已退役，排版指向 `/pith-format`。

## 项目和快照

- 路径的禁区只在 `project::roots::off_limits` 定义，文献入库也用它。读写先规范化；项目外的软链接不读。
- 文件写入及快照撤销见[项目决定](decisions/project.md#改文件和撤销)。
- Office 占用判断统一走 `chat::opened::open_in_office`：原文件和 `~$` 锁文件名先 NFC 归一，再比结尾和字数（最多短两个字），避免分解形式文件名漏认。

## 命令行工具

- 安装先到临时目录，成功再替换；命令执行器可在测试替换。命令路径、登录与安装规矩见[项目决定](decisions/project.md#不调-coding-cli命令行工具页)。

## 原文、PDF、联网

- 原文层自动同步见[原文全自动](decisions/kb-chat.md#原文全自动)，编号和重切规则见[数据结构](schema.md#约定)。
- PDF 后台逐页存字、可续；本机 PDF 内容替换时，读前读后核对 SHA-256，对不上不切块，旧段落不打开新文件。暂缺重新入队。
- 文献库 PDF 用 `PDF-n`（附件号），本机文件用 `FILE-n`；块不跨页，页码为从 1 开始的物理页，页标签另给。两种 PDF 阅读状态共用校验和格式，本机用 `rl-file` 完整响应的字节计算 SHA-256，在响应头交给阅读器，按它查、存位置。
- 检索、联网及本机服务的取舍见[原文和对话](decisions/kb-chat.md)；联网补全的读库、联网、写库分开拿锁。

## 本机服务

- 向量、重排经 Studio 的 `LLM/llmctl.sh`（`PITH_LLM_DIR` 优先），只认清单第 3 版。换 Studio 时旧模型句柄停止启动和发请求；启停规则见[原文和对话](decisions/kb-chat.md#检索和本机服务)。

## 文献库、入库、备份

- ⌘Z 的 SQLite session、App 内存栈与 MCP 的 `library_steps` 在同一个写事务中按真实先后收步；冲突只丢冲突的一步，失败整笔回滚，提交前查外键。字段冲突与入库规则见[文献库](decisions/library.md)。
- 入库后台每步落状态，重开可续；联网和调模型在库锁之外，一次打开首次写库前备 `before-intake`。导入先预览，写入与核对同一事务，失败撤掉本轮复制的原件。题录里写着的附件两条路共用 `import/attachments.rs`，队列在首次写条目的事务里收。
- 恢复先在锁外升级校验来源，锁内停补全、清过程状态、备份当前库、替换、重建索引。文件及授权保留规则见[整库导出和恢复](decisions/data.md#整库导出和恢复)。

## 报告

- 排版、读回和写章的锁序见[报告决定](decisions/report.md#云端-agent-写章pith_report_write)。撤销排版尝试取报告锁而不等待，避免与写章互锁。记录格式见[数据结构](schema.md#报告的文件)。

## 演示文稿

- `decks::draft::write` 不依赖对话环境，各入口只传引擎调用方式；私有路径换回稿引用，禁止读 `.pith/`。闸门与恢复见[演示决定](decisions/deck.md)。
- 锁序是稿锁 → Studio 写锁；盯盘先恢复再更新索引。MCP 没有盯盘线程，打开时检查 Studio 索引版本，恢复完成立即同步索引。

## Word

- 宏 → AppleScript → `pith-bridge.sh` → Word 本机服务 → Rust 刷新计划 → 前端 citeproc-js 排版 → 宏。Pith 未开时桥接脚本启动它；直接改 .docx 走同一引文计划。引文控件和数据部件的格式见[数据结构](schema.md#约定)。
- 学校规范排版的程序边界见[Word 决定](decisions/word.md#学校规范排版)。

## 文本层（书）

- 书的原文块与文本表共用段落序号，`kb_passage_where` 给章和段位置，译本另带原著对齐位置；原文面板和导图共用跳转。删书仍能读已存原文块。
