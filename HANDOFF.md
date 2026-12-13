# HANDOFF — 交接记录

> 每轮开发结束更新（`CLAUDE.md` 规则 1）。只写当前状态：做过什么看 `ROADMAP.md`「做完的」和 git，留下的规矩在 `docs/decisions/`，现在怎么做的在 `docs/architecture.md`。

## 现在（2026-12-13）

- **3.1.0 第 1–9 期做完**（Opus 会话；第 6–9 期实现交 Codex CLI `gpt-6.2-sol` high 写，我写简报、审、改、真进程冒烟、跑检查）。正式版还是 3.0.0，没装。根 `Cargo.toml` 的 `[patch]` 指本机 `../agent-engine`；测试用 `ENGINE_BIN=<agent-engine>/target/release/engine`（编法见「测试」；**别装新 `engine`**：正式版 3.0.0 读清单不交 `caller`，会丢掉 Mathpix）。下一步第 10 期「审核和收尾」（Fable 会话）。
- **第 8 期 对话进 `Chats/`**（站主 12-13 改了范围：不解析官方导出包、不导旧对话）：
  - 外部各家经 `pith_save_chat` 存**摘要和字段**（`pith_tools/studio.rs` 的 `save_chat`、`specs/pith_save_chat.json`）：Agent 写 `title`、`summary`、`model`，选填 `started`、`notes`、`link`、`id`；程序填 `id`（`c-YYYYMMDD-NNNN`，扫遍 `Chats/` 全部子文件夹取当天最大号）、`client`、`saved`、`updated`，`sources` 从摘要正文的编号收，`model` 对官方编号表。带 `id` 或同一个 `link` 再存就更新那一份（标题变了改名，拍快照、记日志、能撤）；这次没给的 `started`、`link` 沿用旧的，`notes` 新旧合并；摘要一字不差的不重存。中文 1500 字 / 英文 1000 词提醒，超两倍退回。`Chats/Pith/` 永远不写；Pith 家族调用直接回绝。
  - Pith 自己的对话照旧存全文，头部补 `sources`（这一支 cites 的 `handle`，去重保序）、`notes`（总是 `[]`，3.1.0 Pith 的 Agent 还存不了笔记）（`chat/export.rs`）。
  - `pith_unsorted_chats` 排先后改成先看 `started`。
  - **正式 Studio 的 `CLAUDE.md`** 加了第 6 条（`Chats/` 只经 `pith_save_chat` 存摘要和字段），规矩从六条变七条；第 2、3、5 条点名 `pith_skills`、`pith-scripts`、`pith-curate`。
- **第 9 期 整理脉和技能**（站主 12-13 改了范围：不复制到各家技能文件夹、不打 zip，Cowork 直接读 `Studio/Skills/`）：
  - 新工具 `pith_skills`（第十二件）：不给名字列出 `Studio/Skills/` 的技能（名字、title、一句话），给名字交回 `SKILL.md` 全文和同文件夹别的文件的路径（最多 50 个，不跟软链接）。两个 MCP 口都有，各家默认开。
  - 两份技能 `pith_tools/skills/pith-curate.md`（整理脉）、`pith-scripts.md`（`Scripts/` 孵化区）随程序带着，App 启动时种进 `Studio/Skills/`（`studio::seed_skills` → `handbook::seed_skills`）：每个 Studio 每个名字只种一次（设置 `skills_seeded`），站主删了不种回、改了不覆盖。
- **引擎这轮也改了**（agent-engine `ebbb99c`，不打 tag）：花钱门槛全局改成单次 $3、24 小时 $20（站主 12-13 定；`core::spend`、引擎 `CLAUDE.md`「五」、几个清单的说明和测试）。
- **第 7 期 云端 MCP**（`pith_tools/remote/{mod,http,oauth}.rs`，`tiny_http` 依赖）：本机 HTTP（正式版 8775）+ Cloudflare 命名隧道 `pith` → `mcp-pith.elenskye.com`（站主定，**默认开**）+ 最小 OAuth 2.1（点「连接」开 120 秒窗口、4 位配对码、Pith 里点「允许」；回调只认 claude.ai、claude.com、chatgpt.com、agent.meta.ai，按回调认家）。JSON-RPC 走本机 MCP 同一个 `mcp::request()`（`Origin::Cloud`），两个口的工具清单逐项一致。云端 Agent 的引擎文件工具只认 Studio 里的文件（站主定）。隧道只在正式版、正式数据目录起；开发版只起本机 8776。设置 › Pith 工具 最上面一节「云端」：开关、状态圆点、域名、地址复制、连接（配对码 + 倒计时）、允许卡、授权列表和断开。试用口 `PITH_DATA_DIR=<临时目录> pith --mcp-http [127.0.0.1:端口]`（自动允许，给脚本走 OAuth）。令牌规矩在 `docs/architecture.md`「云端 MCP」。
- **第 6 期 引擎工具**（`engines.rs`、`engine_tools.rs`、`pith_tools/engine.rs`、`EngineToolsPage.tsx`）：「给不给」交给引擎开关，`OFF_ENGINES` 拿掉；Pith 只留自己那层（`app_allows`：同名的 `web_fetch`、`web_find` 不给，花钱的只给正式版的 `pdf_mathpix`）。开发版模拟时开关的底是数据目录（原来是 `off`）。设置 › 引擎工具（在「Pith 工具」上面）：八列（Pith、Pomelo、五家、其他）、按引擎分组、单格和整组开关、恢复默认、30 天次数、付费服务 24 小时花费 / 门槛；Pith 用不上的格子锁住。改了开关清缓存，下一句话就是新的。本机 MCP 按家列出、转发引擎工具（交 `caller: <家>`、`app: "Pith"`），改文件的只另存新文件（`save_as` 或 `Studio/Projects/Pith 引擎/`），Mathpix 用 Pith 的密钥、先报价过月上限，超门槛回绝。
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

- 第 8、9 期：对话编号前缀 `c-`、跨家取号；同一分钟一字不差的重试交回「已更新」但不写文件、不记日志；更新时缺的字段沿用旧的、`notes` 合并（审核时加的，Codex 原来会丢掉）；技能只在 App 启动时种，**整库恢复时不种**（恢复时手里已经有库锁，种要拿 Studio 写锁，别处都是先写锁后库锁，会互相等）；`pith_skills` 只读 `Studio/Skills/`，不含 Pith 自带插件的技能；技能里的附件只交路径，云端 Agent 读不了（`pith_read` 只认 `SKILL.md`）。
- 第 7 期：端口 8775 / 8776 / 8777（和 Pomelo 的 8765–8767 错开）；改域名只重起隧道、会话和令牌留着；「最后用」一小时记一次（审核时改的，原来每个请求写一次库）；云端 `initialize` 说不推 `list_changed`（只答 JSON）；允许卡浮在任何页面上；试用口不收 `~/Pith`；`route dns` 报已存在时只有指的就是 `pith` 隧道才当成功。
- 第 6 期：MCP 的清单和调用用同一份覆盖（文件参数说明、写工具加 `save_as`、`pdf_read` 默认不附页图）；`save_as` 只收单文件结果、不能是已有文件；`confirm: always` 的经 MCP 直接加 `yes`（原文件从不被换掉）；外部各家那几列，Pith 代调不了的花钱工具也锁住（审核时加的）；引擎工具的次数只在引擎日志里。
- 第 5 期：MCP 不另打可执行文件（同一个程序加 `--mcp`，不改打包、版本不会对不上）；协议自己写（不加 MCP 库），认 2024-11-05 到 2025-11-25 四个版本；认家的词表：claude / chatgpt、openai、codex / antigravity、agy / gemini / muse，认不出归其他；次数按接受的调用计，执行失败也算；Gemini 配置位置写的是 `~/.gemini/settings.json`（Gemini CLI 的位置，Gemini 桌面版有没有本机 MCP 没查到）；ChatGPT 写 `Settings › MCP`。规矩写在 `docs/decisions/agent.md`「Pith 的工具和本机 MCP」。
- 第 4 期：工具写入拍不成快照就不写（工具存的都要能撤，和设置页里「拍不成照写」不同）；对话按正文去重、技能原样重存不记日志；「没整理的对话」= 没有笔记双链指到它；搜索四类轮流占名额；`pith_save_chat` 按家放 `Chats/<Claude|ChatGPT|Gemini|Muse|AGY|Other>/`；`Chats/Pith/` 也能拍快照了（原来排除）。
- 第 1–3 期见 git 和 `docs/decisions/`（自启 LaunchAgent、笔记编号和语言判断、去抖 1.25 秒、相似门槛 0.75 等）。

### 留给审核看的

- 第 8、9 期：真客户端存对话没走（Claude 桌面版、Cowork 会不会照 Studio `CLAUDE.md` 第 6 条带齐字段、`link` 填不填得出网址）；Cowork 照 `pith-curate` 整理一轮也没走：「在测试数据上走一轮」这期是我照技能一步步写成脚本走的（见「测试」），没让真 Agent 自己读技能去做；外部家存的对话，整理的那家改不了它的 `notes` 字段（只能本家更新），所以技能只让挂双链。正式 Studio 的 `CLAUDE.md` 已经点名 `pith_skills` 和两份技能，装 3.1.0、开一次 Pith 之前它们在正式版里都还没有。旧的 `Chats/<家>/` 里没有 `id` 的整段对话（开发时的测试数据）不参与编号和去重。
- 第 7 期：**真 Cloudflare 一次没跑**（开发和测试都不起 `cloudflared`）：装正式版后第一次启动会建 `pith` 隧道、加 `mcp-pith.elenskye.com` 的 DNS 记录，要看建成、注册上、断网重试、DNS 已存在的分支；三家真客户端（Claude 网页 / 手机、ChatGPT 网页、Muse）走一遍登录，回调主机是不是就是那四个（Claude 的回调写的是 `claude.ai` / `claude.com`、ChatGPT 是 `chatgpt.com`，都没实测）；窗口藏在菜单栏时有人登录，Pith 会不会叫回窗口、允许卡在不在。
- 第 6 期：Mathpix 经 MCP 真调（钥匙串、报价、月上限）没跑；`app_allows` 在真窗口里锁格对不对。
- **真窗口一次都没走**（站主 12-13 定延后；这轮收尾申请全屏控制，另一个 Claude 会话正占着电脑，没批成）。审核那期要走：
  - 第 1 期：关窗口 → 程序坞图标没了、菜单栏图标在 → 「打开 Pith」回来 → 「退出 Pith」真退，有回答在跑先问；藏程序坞后 Finder 双击能不能叫回窗口。
  - 第 2、3 期：设置 › 数据「日志」和撤回；Finder 放笔记进 `Notes/` 几秒内 ⌘K 搜得到；盯着的文件夹放 PDF 马上进队列。
  - 第 5 期：**真客户端**：Claude 桌面版（含 Cowork）、ChatGPT 桌面版、Gemini 接上，各家报的名字是不是归到对的列、复制的配置能不能直接用、关了开关客户端会不会刷新工具列表（看它认不认 `list_changed`）。
- 本机真向量下相似门槛 0.75 没量；`pith_read_source` 的物理页码只在测试样本上看过。
- 日志文件只增不减，每次列都整份读；`tool_calls` 每次调用写一次主库。
- MCP 协议最新一版（2026-07-28）据说去掉了 `initialize` 握手，我们只认握手的四版；没握手就来的请求按「其他」处理、不报错。

## 测试

- `pnpm check`（12-13，第 8、9 期提交前，`ENGINE_BIN` 指 agent-engine 新编的 release 1.3.0）：全过（tsc；前端；Rust 主库 714 过、0 失败、32 忽略，其余各包全过；Word 插件）。`cargo clippy --workspace --all-targets -- -D warnings`：0 警告。
- **照「整理脉」走一轮**（同一个临时数据目录，脚本当客户端）：ChatGPT 存两段（一段有结论、一段闲聊）→ Claude 读 `pith-curate`、列出两条没整理的、读摘要、搜笔记、存一篇挂对话双链的笔记、闲聊那条挂进笔记的「相关」→ 再列为空 → ChatGPT 带 `id` 回写 `notes`，5 项全过（`curate_round.py`，会话临时目录）。**注意**：`pnpm check` 开头的 `clean-build.sh --auto` 在 `target/` 超过 20 GB 时整个清掉，工作区里编的 `target/debug/engine` 会跟着没。引擎测试用的那份编到 agent-engine 自己的 `target/`：`cd ../agent-engine && PDFIUM_STATIC_LIB_PATH=<pith>/src-tauri/vendor/pdfium/lib cargo build --release --locked -p engine-cli --features render,pdfium`，再 `ENGINE_BIN=../agent-engine/target/release/engine pnpm check`。
- **第 8、9 期真进程冒烟**（调试版在临时数据目录开一次建库、种出两份技能，关掉后脚本经 `pith --mcp` 当 `claude-ai` 客户端）：列出 `pith_skills`、`save_chat` 的参数换成 `summary`、列两份技能、读整理脉全文、没有的技能报错、新存给编号、头部字段齐、放在 `Chats/Claude`、同一 `link` 更新同一份、更新沿用 `started`、按 `id` 更新改名并警告找不到的笔记、只剩一份、超两倍退回、没整理的对话里有它、stdin 关了 0 退出，15 项全过，日志 3 行。脚本在会话临时目录（`mcp_smoke_p8.py`），同样的覆盖在 `pith_tools/tests.rs`（`chat_summaries_use_global_ids_and_update_with_undo`、`skills_list_and_read_only_real_files`）和 `studio::tests::startup_seeds_skills_once_per_studio`。
- `pnpm check`（12-13，第 7 期提交前，`ENGINE_BIN` 指新编的 1.3.0）：全过（tsc；前端 84 个；Rust 主库 711 过、0 失败、32 忽略，其余各包全过；Word 插件 29 个）。`cargo clippy --workspace --all-targets -- -D warnings`：0 警告。第 6 期提交前同样全过（Rust 主库 699 过、0 失败、32 忽略）。
- 第 6 期守「做完的标志」的测试：`engines::tests::engine_defaults_match_pith_3_0`（默认值下 Pith 的 Agent 的引擎工具和 3.0.0 逐个一样，真调、模拟各一次）、`pith_catalog_respects_the_switch_in_the_mock_data_dir`、`pith_tools::mcp::tests`（关掉 Claude 的 `pdf_find` 后 Claude 列不出、调不了，ChatGPT 照样有，5 秒内发 `list_changed`）。
- **第 7 期真进程冒烟**（脚本当客户端，临时数据目录，先用调试包开一次 Pith 建库再关掉，再起 `pith --mcp-http`）：没令牌 401、Host / Origin 不对 403、元数据由 Host 拼、登记、外来回调拒、等待页和 cookie、没 cookie 查不到、允许后带 code 和 state 跳回、错 verifier 拒、换令牌、code 只能用一次、initialize 给会话、通知 202、列出 67 个工具（Pith 11 + 引擎 56）、经云端存一篇笔记、云端读 Studio 外的文件被拒、刷新轮换、旧访问令牌失效、旧刷新令牌再用拒、并且整个授权作废，21 项全过。脚本在会话临时目录（`oauth_smoke.py`），会话结束就没了；同样的覆盖在 `pith_tools/remote/http/tests.rs`。
- `?mock`：设置 › 引擎工具（八列、分组、点格子能切）、设置 › Pith 工具 › 云端（连接出配对码和倒计时、允许卡、允许后多一条授权）看过。
- `pnpm check`（2026-12-13，第 5 期提交前）：全过（Rust 全工作区 771 过、0 失败、36 忽略；前端 84 个；Word 插件 29 个）。`cargo clippy --workspace --all-targets -- -D warnings` 0 警告。原生 FSEvents 的 `real_notify…` 在沙箱外跑过。
- **真进程冒烟**（脚本当客户端，临时数据目录，先用调试包开一次 Pith 建库再关掉）：经 `CLI/bin/pith-mcp` 起、Pith 没开：initialize、列出十一件、存笔记、存近似笔记交回第一篇的编号、搜、读、存对话、列没整理的对话、存技能、搜文献库、次数入库、关掉「存笔记」后列不出也调不了、stdin 关了以 0 退出，15 项全过。再开着 Pith 用 `ChatGPT` 的名字跑一遍：照样全过，日志 7 行、没有监听重复记的。脚本在会话临时目录（`mcp_smoke.py`），会话结束就没了；同样的覆盖在 `pith_tools/mcp/tests.rs`。
- `?mock`：设置 › Pith 工具 看过（接入四行、六列开关和次数、点开关能切）。
- 真窗口：没走（见上）。

## 等你

1. **推送**：先推 agent-engine `main`（这轮 `ebbb99c`），再推 Pith `main`（`git log origin/main..main`）。
2. **第一次打开正式版 3.0.0**（还没开过的话）：问一次钥匙串的登录密码；自动备份后文献库、知识库、对话清空（设置、密钥、预设留着）；补齐 Studio 的文件夹；往 `~/.zshenv` 写命令路径那一段；起本机的向量和重排服务；之后到 设置 › Word 与引文 点一次「更新」，重新导入 Zotero 副本。但**先别在 3.0.0 的 设置 › 命令行工具 里点 gcloud 的「安装」**（会卡在 0，3.1.0 修了）。gcloud 已经在 Studio 里，页上应该直接显示装好了。正开着的那个 Pith 里卡住的任务，退出再开就好。
3. **验收清单**：`ROADMAP.md`「用户验收清单」，这几期加了「常驻」「笔记和盯 Studio」「本机 MCP」「引擎工具」「云端 MCP」五行（都要先装 3.1.0；注销再登录、接各家客户端要你本人）。
4. **你 `~/.zshrc` 删了一行**（第 66 行，指仓库里旧 gcloud 的 PATH）；改前的副本这次会话临时目录里有，会话结束就没了；要恢复就把 `export PATH="$HOME/Documents/Forge/pith/gcloud/google-cloud-sdk/bin:$PATH"` 加回去（但那个文件夹已经不在了）。
5. **旧的 `~/.local/bin/pith`**（2.0.5 的命令行，3.0.0 删了这个功能）还在，不要就删这一个文件。
6. **Studio 的 `CLAUDE.md`** 这轮加了第 6 条（`Chats/` 存摘要），改前的副本在会话临时目录，会话结束就没了；不满意直接改那份文件。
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

1. 等站主进入 **第 10 期「审核和收尾」**（Fable 会话）：照 ROADMAP「审核和收尾」，引擎打 `v1.3.0`、去掉 `[patch]`、装正式版；真客户端存一段对话、在 Cowork 里照 `pith-curate` 整理一轮。
2. 有真窗口、站主在时把「留给审核看的」走一遍，特别是三家真客户端。
