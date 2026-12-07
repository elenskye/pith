# 测试

## 一条命令

`pnpm check`，每轮结束前必须通过。按 `package.json` 的 `check` 顺序：编译缓存超 20 GB 先清（`scripts/clean-build.sh`）→ PDFium 就位（`scripts/pdfium.sh`）→ 核对阅读器套件没被单独改过（`scripts/engine-web.sh`）→ `tsc --noEmit` → 前端测试（`pnpm test:web`：`src/**/*.test.ts` 加阅读器套件的 `tests/*.test.mjs`）→ `cargo test --workspace`（App 后端加 `crates/` 下四个 crate）→ `poc/word-addin` 的检查。另跑 `cargo clippy --workspace --all-targets`，要 0 警告。

- **要装好的 `engine`**：真调引擎的测试在 `engine` 没装、比编进来的旧时不过：在 `../agent-engine` 跑 `./scripts/install.sh`；确实不装的设 `PITH_SKIP_ENGINE_TESTS=1`。
- **要能用的 `git`**：快照、撤销、沙箱提交的测试要 git；确实没有的设 `PITH_SKIP_GIT_TESTS=1`。

## 约定

- **合成数据**：Zotero 合成夹具（`zotero_import::fixture`）、`transfer::tests::rich_library`（夹具导入加 App 会产生的各类数据，新增表或功能时往里补）、联网用虚构的「示例市」（`src-tauri/fixtures/web/`）。临时目录用 `db::tests::temp_dir`，内存库用 `db::tests::memory_db`。
- **不联网、不花钱**：测试、开发版、用 `PITH_DATA_DIR` 另指数据目录的打包版里，模型、搜索、网页、Mathpix、本机向量都是模拟的，不碰钥匙串；HTTP 用本地假服务器回放。`PITH_REAL_MODEL=1` 加 `PITH_API_KEY_FILE`（每行 `名字=密钥`，密钥在 `~/Documents/Sandbox/personal-api-key/`，不打印）才用真接口。
- **模拟模型**：开发版（`harness/brain.rs`）和 `?mock`（`src/dev/mockChat.ts`）里，话里带特定词走固定的一串工具（`/init`、`/handoff`、`/research`、「撤销这一回」、「分几步」、「请编辑看看……」等），触发词和流程看这两个文件。改了工具或流程，两边一起改。
- **手动跑的**标 `#[ignore]`：读真实副本的、联网的、花钱的。真实验收在每版上限内直接花（`CLAUDE.md` 规则 4）；真实数据只读副本、只打印聚合数字，绝不读写 `~/Zotero/`、`~/Pith/`。

## 升级测试（每次加 migration 都靠它）

Rust 测试分 fresh（新库）和 upgrade（旧库升上来）两类，在 `src-tauri/src/transfer/tests.rs`：

1. `migrations_only_add`：migration 只建表、加列、建索引。要改数据、删东西的是例外，为它单独写升级测试（`0022` 的 `passage_ids_survive_the_rebuild`、`0032` 的 `old_research_tables_are_dropped`）。
2. `every_old_version_upgrades_without_loss`：合成库投影到第 1…N-1 版 → 升到最新 → 旧数据逐表一致、App 的读取（`exercise`）全能用。
3. `frozen_fixtures_upgrade_to_latest`：`src-tauri/fixtures/library-vN.json` 是当时的代码冻结的样本库，恢复 → 升级 → 同样检查。没冻的几版由第 2 条兜着。

**加新 migration 之前**先冻结当前版本：`cargo test -p pith --lib freeze_fixture -- --ignored`，提交生成的文件（用过的不改）。忘了先冻、migration 已加上的：`PITH_FREEZE_SCHEMA=<版本>` 把合成库投影到那一版再冻。往 `rich_library` 补新表的数据，升级测试才测得到。

## `?mock` 和无头浏览器

- `pnpm dev` → http://localhost:1430/?mock，假后端在 `src/dev/`，新增 Rust 命令时同步 `mockIpc.ts`；1430 被占用 `.claude/launch.json` 的 `web-mock-alt`（1432）。调阅读器：PDF 放 `local/`，`?mock&pdf=/local/<文件名>.pdf`。
- 概念研究的 mock 数据由引擎生成，引擎输出结构变了就重生成：`cargo run -q -p concept-engine --example mock_data > src/dev/mockConcept.json`。
- 无头截图：visual-atelier 的 `playwright-core`，`channel: "chrome"`，驱动 `?mock`；1280 × 800、900 × 560，亮暗各一遍；`reducedMotion: "reduce"` 下用 `document.getAnimations()` 查还在跑的动画。浏览器窗格在后台时截不到图，用无头。
- **`?mock` 看不出的 bug**：不走 Rust、协议和事务，所以 `convertFileSrc`（资源协议）、事务和级联删除、权限和沙箱、Tauri 事件、真的文件读写都看不出；PDF.js 页面上 Pith 的 `.page` 样式会串味；窗格里拖选不产生选区（要选区用 JS Range + pointerup）。每版末尾要在真窗口里点一遍。

## 手动跑的真模型驱动

格式：`<环境变量> cargo test -p pith --lib <测试名> -- --ignored --nocapture`。测试名写全（`real_copy` 这类前缀会连带跑别的）。每个测试完整的环境变量写在它自己的文件头注释里：

| 测试 | 文件 | 管什么 |
| --- | --- | --- |
| `real_app_acceptance` | `chat/acceptance_app.rs` | 经模拟运行时的真 `AppHandle` 调真命令函数，走对话那条路；`PITH_SCENES=<场景,场景>` 一次跑几个场景；不设 `PITH_REAL_MODEL` 用模拟模型把驱动走一遍（不花钱） |
| `real_chat_acceptance`、`real_pdf_acceptance`、`real_kb_acceptance` | `chat/acceptance.rs` | 对话、PDF、知识库的真跑；`PITH_ROUNDS` 空着只建库不花钱 |
| `real_survey_acceptance`、`real_intake_acceptance` | `chat/acceptance_survey.rs`、`import/acceptance_intake.rs` | 深度调研、文献入库 |
| `real_concept_run`、`import_concept_runs` | `concept/commands.rs` | 概念研究（`PITH_STAGE`：`books` / `pdf` / `run` / `search` / `export` / `quotes`；`run` 先打印确认框，加 `PITH_GO=1` 才发） |
| `real_thesis_digest`、`real_agent_extract`、`real_agent_plan`、`real_agent_reapply` | `agent/tests.rs` | 排版 Agent；按先看发多少、提炼、计划并排版、不花钱复查的顺序 |
| `prepare_e2e_library` | `word/mod.rs` | 把副本导进临时数据目录，Word 端到端用 |

共同的环境变量：`PITH_API_KEY_FILE`、`PITH_ACCEPT_DIR`（数据目录，放 `local/acceptance-<版本>/data`，别用正式目录）、`PITH_ACCEPT_BUDGET`（月上限，默认 5 或 18，看各文件）、`PITH_LOCAL_MODELS=real`（用真本机向量）、`ZOTERO_COPY_DIR`（`~/ResearchLab-test/` 的副本）。账本落在 `PITH_ACCEPT_DIR`，超上限拒绝。

在正式版的真窗口里接着看（不碰正式数据和钥匙串，先退出开着的 Pith）：`PITH_DATA_DIR=<数据目录> PITH_REAL_MODEL=1 PITH_API_KEY_FILE=<密钥文件> /Applications/Pith.app/Contents/MacOS/pith`。

## 真窗口

开发版是裸可执行文件，整屏控制截不到：`pnpm tauri build --debug --bundles app`，`PITH_DATA_DIR` 指测试目录，启动 `target/debug/bundle/macos/Pith.app/Contents/MacOS/pith`，用完删掉这个 `.app`（免得系统多认一个 Pith）。

Word 端到端：用 `prepare_e2e_library` 备好临时数据目录，`PITH_DATA_DIR` 指它开 Pith；服务端口和令牌在 `<目录>/service.json`，`curl -H "Authorization: Bearer <令牌>" http://127.0.0.1:<端口>/v1/ping`，宏协议 `POST /v1/word`（格式见 `src-tauri/src/word/bridge.rs` 文件头）。先备份站主自己的桥接脚本（`~/Library/Application Scripts/com.microsoft.Word/Pith-bridge.sh`、`Pith.scpt`，测试用的 Pith 安装时会改连测试目录），测完放回去。看排版结果：`bash scripts/word-pdf.sh <.docx> <输出目录>` 用 Mac Word 导出 PDF、逐页渲染、标空白页；Word 是沙盒应用，第一次往某目录写会弹授权，所以固定一个输出目录。只渲染已有 PDF：`swift scripts/pdf-pages.swift <in.pdf> <输出目录>`。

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
