# 测试

## 一条命令

`pnpm check`。内置脚本的 Python 测试在 `src-tauri/tests/text_audit/`（`pnpm test:scripts`），改了再用 `/usr/bin/python3` 跑一遍，守住 3.9。它不含 clippy，另跑 `cargo clippy --workspace --all-targets`，要 0 警告。

- 真调用引擎的测试要一个不比编进 Pith 的旧的 `engine`：在 agent-engine 编好 release 版，`ENGINE_BIN=<agent-engine>/target/release/engine pnpm check`。确实没有才设 `PITH_SKIP_ENGINE_TESTS=1`。
- 认字的几条（`kb`、`pdf` 里）报「没取到字」：先看是不是别的程序占着系统的神经引擎（`ps` 里 AppleNeuralEngine 很忙）。每次重编都要等它给新程序编模型，等不到就当没认出来；闲了单独重跑。
- 快照测试要 git；没有的设 `PITH_SKIP_GIT_TESTS=1`。

## 约定

- 临时目录用 `db::tests::temp_dir`；Studio、Trash 也都在测试目录里。CLI 测试用临时家目录和假 npm。
- 数据只用合成的：Zotero 用 `zotero_import::fixture`，整库用 `rich_library`，联网用虚构的示例市夹具。
- 开发版、测试、另指数据目录的包默认模拟模型、联网、Mathpix，不碰钥匙串。真窗口要真接口设 `PITH_REAL_MODEL=1`，密钥从界面填或用 `PITH_API_KEY_FILE`（每行 名字=密钥，放 `~/Documents/Sandbox/personal-api-key/`，不打印）。
- 本机向量和重排在单测里默认模拟；要真的设 `PITH_LOCAL_MODELS=real PITH_LLM_DIR=<LLM 文件夹>`。
- 改工具或流程时，模拟模型的两份一起改：`harness/brain.rs`、`src/dev/mockChat.ts`。
- 要真实副本、联网、Office、花钱的标 `#[ignore]`，手动跑；真实数据只读副本，终端只打印聚合数字。边界见[验收](decisions/acceptance.md)和 CLAUDE.md 规则 4。

## 升级测试（每次加 migration 都靠它）

在 `src-tauri/src/transfer/tests.rs`：守只增不删，合成库投影成每个旧版再升级，冻结的样本库（`src-tauri/fixtures/library-v*.json`，现到 v41）恢复再升级，真打开旧库验清库。例外的迁移要各写一个测试，名单见[约定](schema.md#约定)。

1. **加 migration 之前**先冻结当前版本：`cargo test -p pith --lib transfer::tests::freeze_fixture -- --ignored --exact`，提交生成的文件；用过的不改。
2. 忘了先冻、migration 已经加上的：`PITH_FREEZE_SCHEMA=<版本>` 把合成库投影到那一版再冻（小于 33 的不行）。
3. 往 `rich_library` 补新表的非空样本，不补就测不到。

## `?mock` 和无头浏览器

- `pnpm dev` → http://localhost:1430/?mock，假后端在 `src/dev/`；1430 被占用 `.claude/launch.json` 的 `web-mock-alt`（1432）。调阅读器：PDF 放 `local/samples/pdf/`，`?mock&pdf=/local/samples/pdf/<文件名>.pdf`。
- 文本层的命令结构变了，手写的两本小书 `src/dev/mockBook.ts` 要一起改。
- 截图：visual-atelier 的 `playwright-core`，`channel: "chrome"`，驱动 `?mock`；1280 × 800、900 × 560，亮暗各一遍；`reducedMotion: "reduce"` 下用 `document.getAnimations()` 查还在跑的动画。浏览器窗格在后台时截不到图，用无头。
- **`?mock` 看不出的**：`convertFileSrc`、事务和级联删除、权限、Tauri 事件、真的文件读写、PDF.js 页面上 `.page` 样式串味；窗格里拖选也不产生选区（用 JS Range + pointerup）。所以每版末尾要在真窗口里点一遍。

## 手动跑的真模型驱动

`<环境变量> cargo test -p pith --lib <完整模块名> -- --ignored --exact --nocapture`。不带模块名或不加 `--exact` 会按子串连带跑别的。各自的环境变量看驱动文件头。

| 测试 | 管什么 |
| --- | --- |
| `chat::acceptance_app::real_app_acceptance` | 经真命令走整条对话，首选这个；`PITH_SCENES` 选场景。不设 `PITH_REAL_MODEL` 就用模拟模型走一遍，不花钱 |
| `chat::acceptance::real_chat_acceptance` | 对话；`PITH_ROUNDS` 空着也会真调用、花钱 |
| `chat::acceptance::real_pdf_acceptance` | PDF；`PITH_ROUNDS` 空着只建库，不花钱、不要密钥 |
| `import::acceptance_intake::real_intake_acceptance` | 文献入库 |
| `format::auto_tests::auto_plan_on_real_theses` | 自动出的排版计划和人手确认的比，用 `PITH_REAL_THESIS` 指 `local/samples/real-thesis/`；只读、只打印段数，不花钱 |
| `format::tests::real_thesis_format_flow` | 学校规范排版，用 `local/samples/real-thesis/`，写到 `local/tmp/p3-real/`；不花钱 |
| `final_copy_of_real_files`（`cargo test -p pith-word --test cite`） | 真实文件的交稿副本；`PITH_DOCX_DIR` 只读，写到 `PITH_DOCX_OUT` |
| `word::tests::prepare_e2e_library` | 把 `ZOTERO_COPY_DIR` 的副本导进 `PITH_E2E_DIR`（空目录），给 Word 端到端用 |
| `maps::tests::real_xmind_round_trip` | 站主的真图（`local/samples/xmind/`，只读）导入再导出逐字节一样 |
| `activate::tests::real_activation_time` | 真本机服务下激活的用时 |

验收数据目录 `PITH_ACCEPT_DIR` 放 `local/runs/<版本>/data`。月上限读 `PITH_ACCEPT_BUDGET`，默认 $5；`real_pdf_acceptance` 固定 $5。

在真窗口里接着看（先退出正式版）：`PITH_DATA_DIR=<数据目录> PITH_REAL_MODEL=1 PITH_API_KEY_FILE=<密钥文件> /Applications/Pith.app/Contents/MacOS/pith`。

## 真窗口

`bash scripts/pdfium.sh`（直接跑 `tauri` 命令不会先跑它），再 `pnpm tauri build --debug --bundles app`，从 `target/debug/bundle/macos/Pith.app/Contents/MacOS/pith` 启动，设 `PITH_DATA_DIR` 为测试目录。测完退出并删包。

- 菜单栏：加 `PITH_TRAY=1`，验关窗口、恢复、退出。
- 存盘失败：用正本所在目录不可写的导图改一处，⌘Q 应留在主窗口，再从菜单栏能退出。
- 程序坞退出、注销走系统的 quit 事件，和 ⌘Q 不是一条路，也要验：`osascript -e 'tell application id "com.elenskye.pith.accept" to quit'`。写不进的笔记文件夹（`chmod 555`）里打一段字，两条路都该拦住、出「有内容没存上。」，放开权限再退应当先存好。
- 开机自启：在 设置 › 数据 点开关，看测试目录里的 LaunchAgent 文件；`--hidden` 重启查隐藏启动。

Word 端到端：

1. 先备份站主的桥接脚本（`~/Library/Application Scripts/com.microsoft.Word/` 的 `Pith-bridge.sh`、`Pith.scpt`）：测试用的 Pith 安装时会改连测试目录，测完放回去。
2. `prepare_e2e_library` 备好目录，`PITH_DATA_DIR` 指它开 Pith。端口和令牌在 `<目录>/service.json`：`curl -H "Authorization: Bearer <令牌>" http://127.0.0.1:<端口>/v1/ping`；宏协议 `POST /v1/word`，格式见 `src-tauri/src/word/bridge.rs` 文件头。
3. 看排版：`bash scripts/word-pdf.sh <.docx> <输出目录>`，用 Mac Word 导出、逐页渲染。Word 是沙盒应用，第一次往某目录写会弹授权，所以固定一个输出目录。只渲染已有 PDF：`swift scripts/pdf-pages.swift <in.pdf> <输出目录>`。

## 实验沙箱探针

`bash scripts/lab-probe.sh`（调试版）、加 `--release`（正式构建）：打一份「Pith Check」开在最前面约二十秒（别挡住它，被挡住的窗口定时器会越压越慢，测不完），测沙箱 iframe 里的 Worker、原生口子、断网、往外跳（`src/dev/labProbe.ts`），再用这份包的 `--mcp` 走一遍检查器，结果直接打印，测完自己删包。改了沙箱、CSP、Tauri 或 wry 的版本就跑一次。该看到的：

- `control.changed` 是 false、别处的 `enabled` 都是 true（敲原生口子没有关掉开关）。
- `watchdog.stuck` 是 timeout 而 `again` 是 8；`reach` 里除 `ipcPort`、`rtc`（iframe 主线程才有，Worker 里没有）、`popup`（`null`，没弹出来）外都是 blocked 或 undefined。
- 真外壳：`shellText` 里几个口子都是 undefined 并且就绪，`shellBad` 画不出来，`shellRunaway` 停得下来，`shellWorstGapMs`（主线程最长卡多久）在几百毫秒以内。
- 「打到本机服务上的请求」是空的。

外壳在 `?mock` 里看：实验页有三份样例，加 Runaway（调到 7 就死循环）和一份没过检查的。改了共用的 SVG 白名单，两头对照的例子在 `src/lab/svg-cases.json`。

## 小实验的回归和预检（云端、本机都能跑）

- `pnpm lab:e2e`：在 `?mock` 里照 App 的路导出，再用 Chromium 和 WebKit 走导出件：六种屏、亮暗、触摸、键盘、走档和开场、讲解按拍播放、减弱动效、断网、坏输入、停不下来、起不来，量数并截图，约九十秒。不进 `pnpm check`。结果在 `local/lab-e2e/`（`result.md`、`index.html` 是截图一览）。
  - 现在就不过的记在 `scripts/lab-e2e.baseline.json`：基线外多一项不过、桌面版面挪了，退出码 1；修好了的用 `--update` 从基线拿掉，别拿它盖掉新弄坏的。
  - 桌面版面的数跟机器上的字体走，换了机器（云端回 Mac）先重写基线再比。
  - 触摸只有 Chromium 测得了（CDP 发真的触摸）；WebKit 的留给真机。Playwright 的 WebKit 也不是 WKWebView、iOS Safari。
  - 用全局的 Playwright，不进 `package.json`。云端每开一个新容器都要补 WebKit（只补这一个，不动 Playwright）：`P=$(npm root -g)/playwright/cli.js; PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD= node $P install webkit; node $P install-deps webkit`，约半分钟。没装就跳过并写明。
- `pnpm lab:check [名字或文件夹…]`：样例的预检，不写名字就查 `src/lab/samples/` 全部。照 Rust 检查器的规矩核声明、排用例、判底线、过白名单，另加「推到两头、字里没有 NaN」。跑的是 V8，**不是原生检查器**，过了也只是候选。`check.rs`、`spec.rs`、`child.rs`、`svg.rs` 改了，`src/dev/labCheck*.ts` 跟着改。
- `pnpm lab:check --jsc`：多一层核对（2026-12-28 站主同意长期用），只在云端的 Linux。把仓库里的检查器拷到 `local/lab-jsc/`，在拷出来的那份上换掉两处（链接的库、读内存），编好再跑同样的样例。头一次约 10 秒，之后一两秒。
  - 每个新容器先装库：`apt-get update && apt-get install -y libjavascriptcoregtk-4.1-dev`。没装会报错并给出这条命令。
  - 它是 GTK 版 JavaScriptCore，**不等于 macOS 那份，两层都过了也只是候选**。只查 `spec.rs`、`check.rs` 管的，`scene` 必有那条看预检。
  - 仓库里的 Rust 不为它改。要换的那两处原文变了，脚本会停下，改 `scripts/lab-jsc.ts` 的 `SWAPS`。

## MCP 和 Studio

先用测试目录打开一次 GUI 建库，MCP 自己不建库。

- 本机：`PITH_DATA_DIR=<测试目录> <pith 路径> --mcp`，标准输入逐行发 JSON-RPC：`initialize`（带 `clientInfo.name`，按它认家）、`notifications/initialized`、`tools/list`、`tools/call`。退出 GUI 后再试一次。
- 真客户端：`codex exec` 加 `-c 'mcp_servers.pith.command="<pith 路径>"' -c 'mcp_servers.pith.args=["--mcp"]' -c 'mcp_servers.pith.env={PITH_DATA_DIR="<测试目录>"}' -c 'mcp_servers.pith.required=true' -c 'mcp_servers.pith.default_tools_approval_mode="approve"'`：盖掉站主配置里连正式版的那条，只对这一次有效。不写 `required`，工具可能赶不上第一轮。调了什么看 `<测试目录>/logs/mcp.jsonl`。
- 云端：`PITH_DATA_DIR=<测试目录> <pith 路径> --mcp-http 127.0.0.1:<端口>`，不要隧道，配对自动同意。脚本走 OAuth 登记、授权、换令牌（回调设在 `127.0.0.1`），再带 Bearer 向 `/mcp` 发 `initialize`，后面的请求带返回的 `Mcp-Session-Id`。
- 盯文件：在测试 Studio 里加、改名、删笔记，用 ⌘K 查；往盯着的入库文件夹放夹具，从别的屏回文献库看列表。

## 性能探针

动画卡不卡要在 WebKit 里量（无头 Chrome 用 GPU 画 SVG 滤镜，量不出来）。`pnpm dev` 后：

```bash
swiftc -O scripts/webkit-perf.swift -o /tmp/pith-wk && /tmp/pith-wk "http://localhost:1430/?mock&perf"
```

小窗口会浮在最前面一两分钟：看不见的窗口 WebKit 会停动画帧。`?perf` 量换配色，满帧 144 左右；`?perf=water` 只量外观页。整页水面（原生截图加 WebGL）要在真 App 里量：打带探针的测试包，结果 POST 到本机 7788（`src/dev/perfProbe.ts`），用完删掉包：

```bash
pnpm tauri build --debug --bundles app --no-sign --config '{"identifier":"com.elenskye.pith.check","productName":"Pith Check","build":{"beforeBuildCommand":"NODE_ENV=development VITE_PITH_PERF=water pnpm exec vite build --mode development"},"bundle":{"macOS":{"signingIdentity":null}}}'
open -n --env PITH_DATA_DIR=<临时目录> "target/debug/bundle/macos/Pith Check.app"
```

脉页：开发版 `?mock&graph=3000&perf`，页角出帧数，`window.__maiPerf.frames` 有每帧毫秒。
