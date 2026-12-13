# HANDOFF — 交接记录

> 每轮开发结束更新（`CLAUDE.md` 规则 1）。只写当前状态：做过什么看 `ROADMAP.md`「做完的」和 git，留下的规矩在 `docs/decisions/`，现在怎么做的在 `docs/architecture.md`。

## 现在（2026-12-13）

- **3.1.0 第 4 期「Pith 的工具」做完，改动留在工作区。** `src-tauri/src/pith_tools/` 有 11 份工具清单、统一调用入口和测试。`lib.rs` 登记模块，MCP 接入排在第 5 期。正式版仍是 3.0.0。
- 第 4 期复用 `notes/`、`chat/handbook.rs`、`project/undo.rs` 的写入和快照，技能、对话也能从 Studio 日志撤回。`studio_index.rs` 支持按类筛选，`kb/read.rs` 和 `kb/retrieve.rs` 给新工具附物理 PDF 页码。知识库原有的 Agent 读法照旧。
- **第 1 期 常驻**（`window.rs`、`autostart.rs`；规矩 `docs/decisions/product.md`「常驻」）：菜单栏图标「打开 Pith」「退出 Pith」；关主窗口时程序坞图标一起藏；设置 › 外观「开机自启」（LaunchAgent 带 `--hidden`，登录时不开窗口）；开发版默认不建菜单栏图标（`PITH_TRAY=1` 才建）。同一轮修了正式版装 gcloud 进度一直 0（ureq 没指 TLS、碰 https 就 panic），把仓库里的 gcloud 挪进了 `~/Documents/Studio/CLI/gcloud`。
- **第 2 期 笔记**（`notes/`；规矩 `docs/decisions/data.md`「笔记」，做法 `docs/architecture.md`「Studio 和原件」）：
  - `Notes/<claim>.md`（站主定），头部字段照简报第六节，程序填的覆盖 Agent 写的，`model` 对官方编号表（网关推荐清单 + `notes/markdown.rs` 的静态表），对不上记 `unknown`；`sources` 从正文收 `[P…]`、`[W…]`、`[C…]`，范围展开。
  - 校验：缺「结论」「依据」退回；中文 600 / 1200、英文 400 / 800 提醒和退回；小标题中英对应 `section_key`。
  - 存、改：先拍 `Notes/` 快照，暂存后一次换进去；改 claim 文件跟着改名、别的笔记里指旧名的双链一起改。
  - 日志 `<Studio>/.pith/log.jsonl`；设置 › 数据 最下面一列「日志」，行尾「撤回」（站主定），撤了变灰。这期没有给模型的工具、没有 MCP（第 4、5 期）。
- **第 3 期 盯 Studio**（`studio_watch.rs`、`studio_index.rs`）：
  - `notify`（FSEvents）盯 Studio 根和入库盯着的文件夹；**20 秒轮询拿掉了**，没放稳的 6 秒后再看，十分钟兜底一遍；`Library/`、`Sources/` 外面挪了原件改成即时认回来。
  - `Notes/`、`Chats/`（含 `Chats/Pith/`）、`Skills/**/SKILL.md` 建索引（按词；笔记的 `claim`、`answers` 各一个本机向量），不调模型；`Projects/`、`.pith/` 不收（测试守着）。外面写进来的新建、改、删记日志（不能撤），Pith 自己刚写的不重复记。
  - 找相似笔记：向量 ≥ 0.75 取前 5，用不了退回按词取前 3；`notes::save`/`update` 返回 `similar`。
  - ⌘K 多三类结果（笔记、对话、技能），点开用默认程序打开（站主定）。
- 新依赖：`yaml-rust2`（读 YAML 头部）、`notify`（文件监听），登记在 `THIRD_PARTY.md`。

### 这几期自己定的

- 第 4 期：工具写入须能拍全这回改动，快照或日志失败时恢复文件。对话按正文去重，技能原样重存直接交回现有路径，两种情况都不加日志。搜索按类别轮流占总名额，再分组显示。`pith_read_source` 清单把段号声明为字符串，调用入口也接受整数段号。
- 第 1 期：自启用 LaunchAgent 文件（不加依赖），开关真值看文件在不在；菜单栏图标用已批的 `pith.svg` 渲染，没在 Atelier 新画；开发版带 `--hidden` 却没菜单栏图标时照样开窗口。
- 第 2 期：`id` 当天编号扫 `Notes/` 头部取最大 +1；`edits` 新建是 1；`confidence` 必填；语言按汉字数和英文单词数谁多定；`[P5–7]` 展开成 P5、P6、P7（最多 50 个，改了 `chat/calcs.rs` 的 `Group`）；没装 git 拍不成快照时照写、这条日志不能撤；日志列表里不显示「撤回」那一行本身。
- 第 3 期：去抖 1.25 秒；Pith 自己写的 30 秒内按（路径, 内容哈希）认；向量服务没起时先只建按词的、30 秒后补；`answers` 空的不建向量；相似门槛 0.75（3.2.0 做激活时重新量）；⌘K 点开是默认程序打开（不是访达里显示）。

### 留给审核看的

- **真窗口一次都没走**（站主 12-13 定延后，这一轮收尾时请求全屏控制，站主在远程、屏幕锁着，批不了）。审核那期要走：
  - 第 1 期：关窗口 → 程序坞图标没了、菜单栏图标在 → 「打开 Pith」回来 → 「退出 Pith」真退，有回答在跑先问；藏程序坞以后从 Finder 双击 Pith 能不能叫回窗口；最小化后再关的情形。
  - 第 2 期：设置 › 数据 的「日志」列表样子、点「撤回」后变灰（`?mock` 这次也没看成：Browser 面板的开发服务起不来，报读不了上级文件夹的权限错，不是代码问题；tsc 过了）。
  - 第 3 期：在 Finder 里放一篇笔记进 `Notes/`，几秒内 ⌘K 搜得到；⌘K 三类结果的样子和点开；盯着的文件夹放 PDF 不用等 20 秒就进队列。原生 FSEvents 在单测里真跑过（沙箱外，没退回轮询）。
- gcloud 的真下载没在正式版里重跑（要装 3.1.0）。
- 本机真向量（不是模拟的）下相似门槛 0.75 合不合适没量；索引一大批外部对话（几千个文件）时的耗时没量。
- 日志文件只增不减，每次列都整份读；以后多了要截。

## 测试

- 第 4 期在临时目录运行 `cargo test -p pith --lib --offline pith_tools`、`cargo test -p pith --lib --offline notes`、`cargo test -p pith --lib --offline studio`，分别通过 7、7、11 项。工具测试执行 11 份清单内的 22 个示例，并核对日志撤回后的文件字节。
- `cargo test -p pith --lib --offline -- skill_saves_and_deletes_can_be_undone reading_context_chapters_outlines_and_translations` 通过 2 项。`cargo clippy -p pith --lib --tests --offline -- -D warnings` 通过。第 4 期未跑前端检查。真实本机向量服务的验收仍留到收尾。
- `pnpm check`（2026-12-13，第 3 期提交前）：全过（Rust 全工作区 756 过、0 失败、36 忽略；前端 84 个；Word 插件 29 个）。`cargo clippy --workspace --all-targets -- -D warnings` 0 警告。
- 新测试：`notes`（第六节验收三条、存改撤和日志对得上、编号、文件名、改名改双链）、`studio_watch`（真 notify：外面写进 `Notes/` 搜得到、相似找得出、记日志、叫醒入库；`Projects/`、`.pith/` 搜不到；源码里没有模型网关）、`window`、`autostart`、`cli_tools` 的 TLS。
- `?mock`：第 1 期的「开机自启」开关看过；第 2、3 期的界面没看成（见上）。
- 真窗口：没走。

## 等你

1. **推送**：Pith `main`（`git log origin/main..main`）。
2. **第一次打开正式版 3.0.0**（还没开过的话）：问一次钥匙串的登录密码；自动备份后文献库、知识库、对话清空（设置、密钥、预设留着）；补齐 Studio 的文件夹；往 `~/.zshenv` 写命令路径那一段；起本机的向量和重排服务；之后到 设置 › Word 与引文 点一次「更新」，重新导入 Zotero 副本。但**先别在 3.0.0 的 设置 › 命令行工具 里点 gcloud 的「安装」**（会卡在 0，3.1.0 修了）。gcloud 已经在 Studio 里，页上应该直接显示装好了。正开着的那个 Pith 里卡住的任务，退出再开就好。
3. **验收清单**：`ROADMAP.md`「用户验收清单」，新加了「常驻」一行（注销再登录要你本人），「命令行工具」一行改了。
4. **你 `~/.zshrc` 删了一行**（第 66 行，指仓库里旧 gcloud 的 PATH）；改前的副本这次会话临时目录里有，会话结束就没了；要恢复就把 `export PATH="$HOME/Documents/Forge/pith/gcloud/google-cloud-sdk/bin:$PATH"` 加回去（但那个文件夹已经不在了）。
5. **旧的 `~/.local/bin/pith`**（2.0.5 的命令行，3.0.0 删了这个功能）还在，不要就删这一个文件。
6. **3.1.0 第 8 期前要的**：ChatGPT、Claude、Gemini 的官方导出包各一份放 `~/Documents/Sandbox/`。
7. **留下的测试数据**：`local/acceptance-*`（约 1.3 GB）、`local/realwin-2.0.3/`、`local/tmp/phase16/`、`~/Documents/Sandbox/pith-acceptance/`，都不进 Git，不要就删。
8. **以前留下、还没做的**：废纸篓里 `personal-engine-studio-2026-12-02`、`peck-cleanup-2026-12-02`、四个 Peck 残留文件夹、`personal-cli-studio-2026-12-03`（含 4 笔没推的提交）看一眼再清空；钥匙串里的「Peck API」；`~/.codex/config.toml` 里 26 处 Peck 项目的信任记录；GitHub 上的旧引擎仓库。

## 已知的、没做的

- **Studio**：阅读器另存副本、知识库转进文献库时，外层事务失败会留一个没人认的文件；换了 Studio 位置要重开 Pith，本机服务才指过去；外面挪了文件靠启动时和用到时扫一遍认回来（不是即时）。
- **界面小事**：找不到本机模型时，设置 › 知识库与检索 里同一句提示出现两次；知识库记录的种类里还列着概念卡、调查报告、WonderLab 作品（建不出来了）；`.pl-card` 这些还没换成 Design System 的 `pith-tile`（四个组件待批）；本机转的 PDF 分段粗。
- **引擎工具的说明没瘦**：每次请求的工具说明很长（没重新量）；等引擎 1.3.0 的工具开关。
- **Word**：排版 Agent 没开引擎新补的几样（去留 3.3.0 第 1 期问）；Word 开着的改动卡只在这一回里等，卡换成「先关 Word」时勾的状态回到全勾，锁文件只认 `~$`，没在真 Word 上走过。
- **引用编号**：紧挨在英文字母、数字后面的 `[3]`（`GDP[3]`）不当引用；表格文件变了重种，旧回答指着旧块的页边注显示「原文不在了」；表格超过 2 万行只种前面的。
- **文献入库**：网址只认里面的 DOI、arXiv 号，不取网页；不读 XMP；补全默认直接改（能撤）；用「先写新文件再替换」存标注的软件，盯着的文件夹会再收一次；入库只收 PDF。
- **对话**：对话里只能读给过的网址，不能搜（3.4.0 来）；最近 3 次工具结果本身就过台阶的收不下去；跨支时「撤销这一回」只认这一支最近的一回；`@` 读回来最多 24000 字。
- **权限**：`kb_add` 只认网址和项目里的文件；在文献库 ⌘Z 撤了以后对话里那一行要点一下才变灰；有角色在用的预设删不掉。
- **项目**：超过 30 天的撤销不了；`.gitignore` 忽略着的文件不进快照。
- **钱和模型**：记账写不进时回答被丢掉；Meta、阶跃、Kimi 没在真接口上跑过；Qwen4-Max 缓存读价、Kimi 最大输出、DeepSeek 闲时半价先按保守的填；Gemini 4 的 long decode 没接。
- **读文件和知识库**：本机 PDF 不存读到哪；EPUB 只认 `<img>`，网上的图种的时候不下载；网页文献页和本机 PDF 是同一篇、都没有 DOI 时是两条。

## 下一轮

1. 等站主说「进入下一期」：**3.1.0 第 5 期「本机 MCP 和 Pith 工具页」**。从 `pith_tools::manifest`、`pith_tools::call` 和 `Family` 接入。第 4 期无需站主补资料。
2. 有真窗口时把上面「留给审核看的」那几步顺手走一遍。
