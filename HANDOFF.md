# HANDOFF — 交接记录

> 每轮开发结束更新（`CLAUDE.md` 规则 1）。只写当前状态：做过什么看 `ROADMAP.md`「做完的」和 git，留下的规矩在 `docs/decisions/`，现在怎么做的在 `docs/architecture.md`。

## 现在（2026-12-13）

- **3.1.0 第 1–6 期做完**。正式版仍是 3.0.0。agent-engine 1.3.0 的三期已完成，Pith 根 `Cargo.toml` 的 `[patch]` 仍指本机 `../agent-engine`。测试用 `ENGINE_BIN=<agent-engine>/target/release/engine`。
- **第 6 期 引擎工具**（`engines.rs`、`engine_tools.rs`、`EngineToolsPage.tsx`、`pith_tools/engine.rs` 和 MCP 接线）。对话用引擎里 Pith 那列的开关。设置有八列，可以按工具或整组改、全部恢复默认，附近 30 天的次数和付费服务近 24 小时的支出。改完清掉对话清单缓存。模拟时开关和调用日志都放在数据目录。
  - 本机 MCP 按客户端家族列出和转发引擎工具，订阅开关文件变化。MCP 写工具只另存新文件，缺省存进 `Studio/Projects/Pith 引擎/`。Mathpix 先查报价和月上限，要确认的由站主在 Pith 里做。云端入口可用 `Origin::Cloud` 调同一个 `request()`，由入口给已识别的客户端，文件路径经规范化后限在 Studio 里。
- **第 1 期 常驻**：菜单栏图标、关窗口藏程序坞、开机自启（`window.rs`、`autostart.rs`）；同轮修了装 gcloud 卡 0、gcloud 挪进 `Studio/CLI/gcloud`。
- **第 2 期 笔记**（`notes/`）：`Notes/<claim>.md`、头部字段、校验、快照、日志、设置 › 数据「日志」里撤回。
- **第 3 期 盯 Studio**（`studio_watch.rs`、`studio_index.rs`）：文件监听替掉轮询；`Notes/`、`Chats/`、`Skills/` 建索引（按词 + 笔记的本机向量）；相似笔记；⌘K 搜得到笔记、对话、技能。
- **第 4 期 Pith 的工具**（`pith_tools/`）：十一件工具，清单是 agent-engine 的 `ToolSpec` 格式（`specs/*.json`），`call` 先照清单校验参数：`pith_save_note`（交回相似笔记）、`pith_save_skill`、`pith_save_chat`、`pith_search`、`pith_read`、`pith_read_source`（带物理页码）、`pith_library_search`、`pith_citation`（CSL-JSON 或简版）、`pith_merge_notes`、`pith_supersede`、`pith_unsorted_chats`。写的几件都拍快照、记一条日志、能在 设置 › 数据 撤回。都不调模型。
- **第 5 期 本机 MCP 和「Pith 工具」页**：
  - `pith --mcp`（同一个程序，`main.rs` 在 Tauri 前分开）；Pith 启动时写 `<Studio>/CLI/bin/pith-mcp`。MCP 模式只打开库，不升级不备份；库没开过或版本旧答「先打开一次 Pith。」。
  - 认家按 `clientInfo.name`；开关、次数、见过的客户端存 `tool_access`、`tool_calls`、`tool_clients`（migration `0036`，随整库导出）；花钱的工具默认关（现在十一件都不花钱）；开关变了 5 秒内发 `tools/list_changed`。
  - 和开着的 Pith 同时写：Studio 写锁 `<Studio>/.pith/write.lock`（`flock`）；Pith 的监听认得 MCP 刚记过的改动，不重复记日志。
  - 设置 › Pith 工具（在「命令行工具」下面）：上面是命令和 Claude、ChatGPT、Gemini 三家放配置的位置，各一个复制按钮；下面行是工具、列是 Claude、ChatGPT、Gemini、AGY、Muse、其他，格子是开关和次数，列头圆点 = 连过。
  - Studio 根目录 `CLAUDE.md` 第 5 条改成点名 `pith_save_note`、`pith_save_chat`、`pith_save_skill`（`docs/decisions/data.md` 跟着改）。

### 这几期自己定的

- 第 6 期用同一份引擎覆盖生成 MCP 清单和执行参数。`save_as` 只接收单文件结果，多文件结果省略 `save_as` 后按默认规则逐个编号。Pomelo 的引擎编号已对齐，Pomelo 本身直接调引擎。
- 第 5 期：MCP 不另打可执行文件（同一个程序加 `--mcp`，不改打包、版本不会对不上）；协议自己写（不加 MCP 库），认 2024-11-05 到 2025-11-25 四个版本；认家的词表：claude / chatgpt、openai、codex / antigravity、agy / gemini / muse，认不出归其他；次数按接受的调用计，执行失败也算；Gemini 配置位置写的是 `~/.gemini/settings.json`（Gemini CLI 的位置，Gemini 桌面版有没有本机 MCP 没查到）；ChatGPT 写 `Settings › MCP`。规矩写在 `docs/decisions/agent.md`「Pith 的工具和本机 MCP」。
- 第 4 期：工具写入拍不成快照就不写（工具存的都要能撤，和设置页里「拍不成照写」不同）；对话按正文去重、技能原样重存不记日志；「没整理的对话」= 没有笔记双链指到它；搜索四类轮流占名额；`pith_save_chat` 按家放 `Chats/<Claude|ChatGPT|Gemini|Muse|AGY|Other>/`；`Chats/Pith/` 也能拍快照了（原来排除）。
- 第 1–3 期见 git 和 `docs/decisions/`（自启 LaunchAgent、笔记编号和语言判断、去抖 1.25 秒、相似门槛 0.75 等）。

### 留给审核看的

- 第 6 期留真窗口和 Mathpix 真钥匙串验收。前端类型检查由站主执行。两项既有 PDF OCR 测试在沙箱里识别失败，沙箱外重跑的审批未能发起。
- **真窗口一次都没走**（站主 12-13 定延后；这轮收尾申请全屏控制，另一个 Claude 会话正占着电脑，没批成）。审核那期要走：
  - 第 1 期：关窗口 → 程序坞图标没了、菜单栏图标在 → 「打开 Pith」回来 → 「退出 Pith」真退，有回答在跑先问；藏程序坞后 Finder 双击能不能叫回窗口。
  - 第 2、3 期：设置 › 数据「日志」和撤回；Finder 放笔记进 `Notes/` 几秒内 ⌘K 搜得到；盯着的文件夹放 PDF 马上进队列。
  - 第 5 期：**真客户端**：Claude 桌面版（含 Cowork）、ChatGPT 桌面版、Gemini 接上，各家报的名字是不是归到对的列、复制的配置能不能直接用、关了开关客户端会不会刷新工具列表（看它认不认 `list_changed`）。
- 本机真向量下相似门槛 0.75 没量；`pith_read_source` 的物理页码只在测试样本上看过。
- 日志文件只增不减，每次列都整份读；`tool_calls` 每次调用写一次主库。
- MCP 协议最新一版（2026-07-28）据说去掉了 `initialize` 握手，我们只认握手的四版；没握手就来的请求按「其他」处理、不报错。

## 测试

- 第 6 期用现成的引擎跑 `cargo test --offline --lib`，按 `engines::tests`、`engine_tools::tests`、`pith_tools` 过滤共 22 项通过。`pdf::tests::chat_tool` 中 Mathpix 月上限通过，两项 Vision OCR 失败。`cargo clippy --offline --workspace --all-targets -- -D warnings` 通过。
- `pnpm check`（2026-12-13，第 5 期提交前）：全过（Rust 全工作区 771 过、0 失败、36 忽略；前端 84 个；Word 插件 29 个）。`cargo clippy --workspace --all-targets -- -D warnings` 0 警告。原生 FSEvents 的 `real_notify…` 在沙箱外跑过。
- **真进程冒烟**（脚本当客户端，临时数据目录，先用调试包开一次 Pith 建库再关掉）：经 `CLI/bin/pith-mcp` 起、Pith 没开：initialize、列出十一件、存笔记、存近似笔记交回第一篇的编号、搜、读、存对话、列没整理的对话、存技能、搜文献库、次数入库、关掉「存笔记」后列不出也调不了、stdin 关了以 0 退出，15 项全过。再开着 Pith 用 `ChatGPT` 的名字跑一遍：照样全过，日志 7 行、没有监听重复记的。脚本在会话临时目录（`mcp_smoke.py`），会话结束就没了；同样的覆盖在 `pith_tools/mcp/tests.rs`。
- `?mock`：设置 › Pith 工具 看过（接入四行、六列开关和次数、点开关能切）。
- 真窗口：没走（见上）。

## 等你

1. **推送**：Pith `main`（`git log origin/main..main`）。
2. **第一次打开正式版 3.0.0**（还没开过的话）：问一次钥匙串的登录密码；自动备份后文献库、知识库、对话清空（设置、密钥、预设留着）；补齐 Studio 的文件夹；往 `~/.zshenv` 写命令路径那一段；起本机的向量和重排服务；之后到 设置 › Word 与引文 点一次「更新」，重新导入 Zotero 副本。但**先别在 3.0.0 的 设置 › 命令行工具 里点 gcloud 的「安装」**（会卡在 0，3.1.0 修了）。gcloud 已经在 Studio 里，页上应该直接显示装好了。正开着的那个 Pith 里卡住的任务，退出再开就好。
3. **验收清单**：`ROADMAP.md`「用户验收清单」，这几期加了「常驻」「笔记和盯 Studio」「本机 MCP」三行（都要先装 3.1.0；注销再登录、接各家客户端要你本人）。
4. **你 `~/.zshrc` 删了一行**（第 66 行，指仓库里旧 gcloud 的 PATH）；改前的副本这次会话临时目录里有，会话结束就没了；要恢复就把 `export PATH="$HOME/Documents/Forge/pith/gcloud/google-cloud-sdk/bin:$PATH"` 加回去（但那个文件夹已经不在了）。
5. **旧的 `~/.local/bin/pith`**（2.0.5 的命令行，3.0.0 删了这个功能）还在，不要就删这一个文件。
6. **3.1.0 第 8 期前要的**：ChatGPT、Claude、Gemini 的官方导出包各一份放 `~/Documents/Sandbox/`。
7. **留下的测试数据**：`local/acceptance-*`（约 1.3 GB）、`local/realwin-2.0.3/`、`local/tmp/phase16/`、`~/Documents/Sandbox/pith-acceptance/`，都不进 Git，不要就删。
8. **以前留下、还没做的**：废纸篓里 `personal-engine-studio-2026-12-02`、`peck-cleanup-2026-12-02`、四个 Peck 残留文件夹、`personal-cli-studio-2026-12-03`（含 4 笔没推的提交）看一眼再清空；钥匙串里的「Peck API」；`~/.codex/config.toml` 里 26 处 Peck 项目的信任记录；GitHub 上的旧引擎仓库。

## 已知的、没做的

- **Studio**：阅读器另存副本、知识库转进文献库时，外层事务失败会留一个没人认的文件；换了 Studio 位置要重开 Pith，本机服务才指过去；外面挪了文件靠启动时和用到时扫一遍认回来（不是即时）。
- **界面小事**：找不到本机模型时，设置 › 知识库与检索 里同一句提示出现两次；知识库记录的种类里还列着概念卡、调查报告、WonderLab 作品（建不出来了）；`.pl-card` 这些还没换成 Design System 的 `pith-tile`（四个组件待批）；本机转的 PDF 分段粗。
- **引擎工具的说明长度**：第 6 期接了调用方开关，尚未重新测量请求里工具说明的长度。
- **Word**：排版 Agent 没开引擎新补的几样（去留 3.3.0 第 1 期问）；Word 开着的改动卡只在这一回里等，卡换成「先关 Word」时勾的状态回到全勾，锁文件只认 `~$`，没在真 Word 上走过。
- **引用编号**：紧挨在英文字母、数字后面的 `[3]`（`GDP[3]`）不当引用；表格文件变了重种，旧回答指着旧块的页边注显示「原文不在了」；表格超过 2 万行只种前面的。
- **文献入库**：网址只认里面的 DOI、arXiv 号，不取网页；不读 XMP；补全默认直接改（能撤）；用「先写新文件再替换」存标注的软件，盯着的文件夹会再收一次；入库只收 PDF。
- **对话**：对话里只能读给过的网址，不能搜（3.4.0 来）；最近 3 次工具结果本身就过台阶的收不下去；跨支时「撤销这一回」只认这一支最近的一回；`@` 读回来最多 24000 字。
- **权限**：`kb_add` 只认网址和项目里的文件；在文献库 ⌘Z 撤了以后对话里那一行要点一下才变灰；有角色在用的预设删不掉。
- **项目**：超过 30 天的撤销不了；`.gitignore` 忽略着的文件不进快照。
- **钱和模型**：记账写不进时回答被丢掉；Meta、阶跃、Kimi 没在真接口上跑过；Qwen4-Max 缓存读价、Kimi 最大输出、DeepSeek 闲时半价先按保守的填；Gemini 4 的 long decode 没接。
- **读文件和知识库**：本机 PDF 不存读到哪；EPUB 只认 `<img>`，网上的图种的时候不下载；网页文献页和本机 PDF 是同一篇、都没有 DOI 时是两条。

## 下一轮

1. 等站主进入 **第 7 期「云端 MCP」**。复用 `pith_tools::mcp::request`，用 `Origin::Cloud` 和 OAuth 已识别的客户端。
2. 有真窗口、站主在时把「留给审核看的」走一遍，特别是三家真客户端。
