# 测试

## 一条命令

`pnpm check`，每轮结束前必须通过。脚本以 `package.json` 的 `check`、`test:web` 为准，顺序：`target/` 达到 `PITH_TARGET_LIMIT_GB`（默认 20）GiB 就整份清理，目录里有程序在跑时跳过（`scripts/clean-build.sh --auto`）→ PDFium 就位（`scripts/pdfium.sh`）→ 核对阅读器套件没被单独改过（`scripts/engine-web.sh`）→ `tsc --noEmit` → 前端测试（`check` 里直接跑 `node --test`，和单独跑的 `pnpm test:web` 同一条：`src/**/*.test.ts` 加阅读器套件的 `tests/*.test.mjs`）→ `cargo test --workspace`（App 后端加 `crates/` 下四个 crate）→ `poc/word-addin` 的检查。另跑 `cargo clippy --workspace --all-targets`，要 0 警告。

- **真调用引擎**：先在 agent-engine 仓库编好 release 版，运行 `ENGINE_BIN=<agent-engine>/target/release/engine pnpm check`。指定的二进制须至少与编进 Pith 的引擎同版。需要跳过真调用时设 `PITH_SKIP_ENGINE_TESTS=1`。
- **要能用的 `git`**：快照、撤销的测试要 git；确实没有的设 `PITH_SKIP_GIT_TESTS=1`。

## 约定

- **临时目录**：用 `PITH_DATA_DIR` 指向测试目录，Studio 用其中的 `Studio/`，永久删除进其中的 `Trash/`。正式路径的保护见[数据决定](decisions/data.md#两个根)。命令行工具测试用临时家目录和假的 `npm` 执行器。
- **合成数据**：Zotero 合成夹具（`zotero_import::fixture`）、`transfer::tests::rich_library`（夹具导入加 App 会产生的各类数据，新增表或功能时往里补）、联网用虚构的「示例市」（`src-tauri/fixtures/web/`）。临时目录用 `db::tests::temp_dir`，内存库用 `db::tests::memory_db`。
- **不联网、不花钱**：测试、开发版、用 `PITH_DATA_DIR` 另指数据目录的打包版里，模型、网页和 Mathpix 使用模拟接口，不碰钥匙串。单测的本机向量和重排走模拟，开发版的空 `LLM/` 会关闭本机服务。HTTP 用本地假服务器回放。真窗口里由 `PITH_REAL_MODEL=1` 切到真接口，密钥从 `PITH_API_KEY_FILE`（每行 `名字=密钥`，密钥在 `~/Documents/Sandbox/personal-api-key/`，不打印）或界面里填；手动驱动直接造真客户端，各自的做法看它的文件头注释。
- **模拟模型**：开发版（`harness/brain.rs`）和 `?mock`（`src/dev/mockChat.ts`）里，话里带特定词走固定的一串工具（`/init`、「撤销……」、「打上标签放进新集合」、「补全」、带网址的问题等），触发词和流程看这两个文件。改了工具或流程，两边一起改。
- **手动跑的**标 `#[ignore]`：读真实副本的、联网的、花钱的。真实验收在每版上限内直接花（`CLAUDE.md` 规则 4）；真实数据只读副本、只打印聚合数字，绝不读写 `~/Zotero/`、`~/Pith/`。

## 升级测试（每次加 migration 都靠它）

Rust 测试分 fresh（新库）和 upgrade（旧库升上来）两类，在 `src-tauri/src/transfer/tests.rs`：

1. `migrations_only_add` 检查 migration 只建表、加列、建索引。改数据或删除的例外各有升级测试（`0022` 的 `passage_ids_survive_the_rebuild`、`0032` 的 `old_research_tables_are_dropped`、`0033` 的 `old_libraries_are_reset_keeping_settings`、`0037` 的 `v36_role_settings_upgrade`、`0038` 的 `v37_source_layer_upgrade`，最后两项在 `src-tauri/src/db.rs`）。
2. `every_old_version_upgrades_to_latest` 把合成库投影到第 1…N-1 版，再升到最新。第 33 版（`db::RESET_VERSION`）以前用 `assert_reset` 核对清库范围、保留的行和迁入新键的对话配置。第 33 版起比较保留的表和列逐行一致。两种都用 `exercise` 验证 App 能读取。
3. `frozen_fixtures_upgrade_to_latest`：`src-tauri/fixtures/library-vN.json` 是当时的代码冻结的样本库（现在到 `library-v39.json`）。第 33 版以后的：恢复 → 升级 → 同样检查；以前的不再走恢复（3.0.0 以前的导出拒收，`exports_from_before_the_reset_are_refused`），而是当作那一版的库升上来、照第 2 条核清库。没冻的几版由第 2 条兜着。
4. `old_libraries_are_reset_keeping_settings`：第 20、32 版的合成库照正式版那样打开（`AppState::init`）：先有 `before-v33` 备份且里面是旧数据，留的逐行一样、别的清空，数据目录里的旧文件一个不少，之后照常入库、写原文材料、开对话。

**加新 migration 之前**先冻结当前版本：`cargo test -p pith --lib transfer::tests::freeze_fixture -- --ignored --exact`，提交生成的文件（用过的不改）。忘了先冻、migration 已加上的：`PITH_FREEZE_SCHEMA=<版本>` 把合成库投影到那一版再冻（小于 33 的导出自检会拒）。往 `rich_library` 补新表的数据，升级测试才测得到。

## `?mock` 和无头浏览器

- `pnpm dev` → http://localhost:1430/?mock，假后端在 `src/dev/`，新增 Rust 命令时同步 `mockIpc.ts`；1430 被占用 `.claude/launch.json` 的 `web-mock-alt`（1432）。调阅读器：PDF 放 `local/samples/pdf/`，`?mock&pdf=/local/samples/pdf/<文件名>.pdf`。
- 读书的页的 mock 是手写的两本小书（`src/dev/mockBook.ts`），文本层的命令结构变了一起改。
- 无头截图：visual-atelier 的 `playwright-core`，`channel: "chrome"`，驱动 `?mock`；1280 × 800、900 × 560，亮暗各一遍；`reducedMotion: "reduce"` 下用 `document.getAnimations()` 查还在跑的动画。浏览器窗格在后台时截不到图，用无头。
- **`?mock` 看不出的 bug**：不走 Rust、协议和事务，所以 `convertFileSrc`（资源协议）、事务和级联删除、权限、Tauri 事件、真的文件读写（Studio 里的原件、认回来）都看不出；PDF.js 页面上 Pith 的 `.page` 样式会串味；窗格里拖选不产生选区（要选区用 JS Range + pointerup）。每版末尾要在真窗口里点一遍。

## 手动跑的真模型驱动

格式：`<环境变量> cargo test -p pith --lib <完整模块名> -- --ignored --exact --nocapture`。名字不带模块或不加 `--exact` 是子串过滤（`real_copy` 这类前缀会连带跑别的）。每个测试完整的环境变量写在它自己的文件头注释里：

| 测试（完整模块名） | 管什么 |
| --- | --- |
| `chat::acceptance_app::real_app_acceptance` | 经模拟运行时的真 `AppHandle` 调真命令函数，走对话那条路；`PITH_SCENES=<场景,场景>` 一次跑几个场景（`intake`、`tools`、`long`、`compact`、`cite`、`library`、`complete`、`work`、`research`、`attach`、`decks`，以代码里的 `SCENES` 为准）；不设 `PITH_REAL_MODEL` 用模拟模型把驱动走一遍（不花钱） |
| `chat::acceptance::real_chat_acceptance` | 对话的真跑；`PITH_ROUNDS` 空着默认跑 `anthropic` 那一轮（真调用、花钱） |
| `chat::acceptance::real_pdf_acceptance` | PDF 的真跑；`PITH_ROUNDS` 空着只建库（导入、读字、同步原文、补向量），不花钱、不要密钥 |
| `import::acceptance_intake::real_intake_acceptance` | 文献入库 |
| `format::tests::real_thesis_format_flow` | 学校规范排版（`pith-format`）：`local/samples/real-thesis/` 的重庆大学规范（三份 .doc）和同一篇论文的草稿、终稿，走存规范、出计划、应用三步，写到 `local/tmp/p3-real/`；不花钱、不要环境变量 |
| `word::tests::prepare_e2e_library` | 把 `ZOTERO_COPY_DIR` 的副本导进 `PITH_E2E_DIR`（必须不存在或是空的，不能是正式目录），Word 端到端用 |
| `maps::tests::real_xmind_round_trip` | 站主的真图（`local/samples/xmind/`，不进 Git，只读）：导入再导出每个文件逐字节一样，每张画布转成 Markdown 再原样交回不变；不要环境变量 |
| `activate::tests::real_activation_time` | 真本机服务下激活的用时；要 `PITH_LOCAL_MODELS=real PITH_LLM_DIR=<LLM 文件夹>` |

共同的环境变量：`PITH_API_KEY_FILE`、`PITH_ACCEPT_DIR`（数据目录，放 `local/runs/<版本>/data`，别用正式目录）、`PITH_LOCAL_MODELS=real` 加 `PITH_LLM_DIR=<Studio 的 LLM 文件夹>`（用真本机服务；开发版的 Studio 里 `LLM/` 是空的，不设就是关的）、`ZOTERO_COPY_DIR`（`~/Documents/Sandbox/zotero-copy/` 的副本）。账本落在 `PITH_ACCEPT_DIR`，超上限拒绝。其余只在 `#[ignore]` 测试里读的变量（如各驱动的场景、轮次、样本路径）写在那个测试的文档注释里，以代码为准。

预算各驱动不一样（以代码为准）：

| 驱动 | 上限 |
| --- | --- |
| `real_app_acceptance` | `PITH_ACCEPT_BUDGET`，默认 $18（这个数据目录的月上限） |
| `real_chat_acceptance` | 写死 $20（网关的计量上限），不读 `PITH_ACCEPT_BUDGET` |
| `real_pdf_acceptance` | 每一轮开始前查账本，已花到 $5 就停；轮内的计量上限仍是 $20，不读 `PITH_ACCEPT_BUDGET` |

在正式版的真窗口里接着看（不碰正式数据和钥匙串，先退出开着的 Pith）：`PITH_DATA_DIR=<数据目录> PITH_REAL_MODEL=1 PITH_API_KEY_FILE=<密钥文件> /Applications/Pith.app/Contents/MacOS/pith`。

## 真窗口

先备好 PDFium（`bash scripts/pdfium.sh`，可用 `AGENT_ENGINE_DIR` 指引擎仓库；直接跑 `tauri` 命令不会像 `app:*` 那样先跑它），再用 `pnpm tauri build --debug --bundles app` 打出调试 `.app`，从包里启动 `target/debug/bundle/macos/Pith.app/Contents/MacOS/pith`，环境里设 `PITH_DATA_DIR` 为测试目录。测菜单栏再加 `PITH_TRAY=1`，在包里验证关窗口、恢复窗口和退出。用正本所在目录不可写的测试图做一处改动，验证 ⌘Q 存盘失败后回到主窗口，再从菜单栏退出。测开机自启时到设置 › 数据点开关，核对测试目录的 LaunchAgent 文件，可带 `--hidden` 重启检查隐藏启动。测完退出并删测试包。

Word 端到端：用 `prepare_e2e_library` 备好临时数据目录，`PITH_DATA_DIR` 指它开 Pith；服务端口和令牌在 `<目录>/service.json`，`curl -H "Authorization: Bearer <令牌>" http://127.0.0.1:<端口>/v1/ping`，宏协议 `POST /v1/word`（格式见 `src-tauri/src/word/bridge.rs` 文件头）。先备份站主自己的桥接脚本（`~/Library/Application Scripts/com.microsoft.Word/Pith-bridge.sh`、`Pith.scpt`，测试用的 Pith 安装时会改连测试目录），测完放回去。看排版结果：`bash scripts/word-pdf.sh <.docx> <输出目录>` 用 Mac Word 导出 PDF、逐页渲染、标空白页；Word 是沙盒应用，第一次往某目录写会弹授权，所以固定一个输出目录。只渲染已有 PDF：`swift scripts/pdf-pages.swift <in.pdf> <输出目录>`。

## MCP 和 Studio

- 先用测试目录打开一次 GUI 建库。从脚本客户端连接 `PITH_DATA_DIR=<测试目录> <pith路径> --mcp`，在标准输入逐行发 JSON-RPC。发 `initialize`（带 `clientInfo.name`）、`notifications/initialized`、`tools/list`（外部各家默认的件数见[架构](architecture.md#pith-工具与-mcp)；在设置 › 工具 › Pith 工具给那家打开一件就多一件），再用 `tools/call` 存笔记和对话摘要。用该家开关重复列工具和调用，退出 GUI 后再试本机入口。也可直接让客户端运行 Studio 里的 `pith-mcp`。
- 用同一测试目录启动 `PITH_DATA_DIR=<测试目录> <pith路径> --mcp-http 127.0.0.1:<端口>`。用脚本客户端在本机走 OAuth 发现、登记、授权和换令牌，回调设在 `127.0.0.1`。试用口自动同意配对。带 Bearer 令牌向 `/mcp` 发 `initialize`，后续请求带返回的 `Mcp-Session-Id`，再试列工具、读原文和存摘要。试用口不需要隧道。
- 在测试 Studio 中添加、改名和删除笔记或对话文件，用 ⌘K 查索引。在盯着的入库文件夹里放入夹具，从别的屏回文献库看列表更新。要验真向量和相似笔记，给 GUI 和 MCP 进程设 `PITH_LOCAL_MODELS=real PITH_LLM_DIR=<带模型清单和 llmctl.sh 的 LLM 目录>`。

## 性能探针

动画卡不卡要在 WebKit 里量（无头 Chrome 用 GPU 画 SVG 滤镜，量不出来）。`pnpm dev` 后：

```bash
swiftc -O scripts/webkit-perf.swift -o /tmp/pith-wk && /tmp/pith-wk "http://localhost:1430/?mock&perf"
```

小窗口会浮在最前面一两分钟（看不见的窗口 WebKit 会停动画帧）。`?perf` 量换配色的帧数、点下去到第一帧、超过 34 毫秒的帧（满帧 144 左右），`?perf=water` 只量外观页。整页水面（原生截图加 WebGL）小窗口里没有 Tauri，要在真 App 里量：打带探针的测试包（换包名、数据放临时目录），探针结果 POST 到本机 7788（`src/dev/perfProbe.ts`）：

```bash
pnpm tauri build --debug --bundles app --no-sign --config '{"identifier":"com.elenskye.pith.check","productName":"Pith Check","build":{"beforeBuildCommand":"NODE_ENV=development VITE_PITH_PERF=water pnpm exec vite build --mode development"},"bundle":{"macOS":{"signingIdentity":null}}}'
open -n --env PITH_DATA_DIR=<临时目录> "target/debug/bundle/macos/Pith Check.app"
```

用完删掉 `Pith Check.app`。

脉页的帧数：开发版 `?mock&graph=3000&perf`，页角出帧数，`window.__maiPerf.frames` 有每帧的模拟、绘制毫秒。
