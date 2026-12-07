# 引擎

管 Pith 怎么接 agent-engine。改引擎、钉 tag 的规矩在 `CLAUDE.md` 规则 10 和 agent-engine 的 `CLAUDE.md`，接法在 `docs/architecture.md`「视觉和引擎怎么接」。

- 混合接法：模型用的工具走装好的 `engine` 命令（重装 `engine`、重开 Pith 就有新工具）；程序自己调的编译进 App，`src-tauri/Cargo.toml` 和 `crates/concept-engine` 钉同一个 tag。
- 阅读器套件 `@elenskye/engine-pdf-web` 是 Pith 自己存的一份（Pomelo 另存一份，引擎里不留）：源码在 `src/vendor/engine-pdf-web/source/`，`package.json` 用 `link:` 指它；改了跑 `scripts/engine-web.sh --build`。
- PDFium 静态库不进 Git：`scripts/pdfium.sh` 把 agent-engine 的 `local/pdf/pdfium/` APFS 克隆（`cp -c`）到 `src-tauri/vendor/pdfium/`，不软链、不跨仓库指路径。
- 花钱的引擎工具钱由引擎算、记共用账本（App 名「Pith」），Pith 只读自己的行计入月上限；外面的 Agent 只能用不花钱的。
- 脚本里找旁边的仓库一律用相对路径（`../agent-engine`，可用环境变量覆盖），不写死绝对路径。

## 没做的、已知的

- Word 种进知识库还是用 docx-engine 读段落（`kb/files.rs`），没换成 engine-word。
