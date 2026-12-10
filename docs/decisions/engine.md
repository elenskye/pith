# 引擎

管 Pith 怎么接 agent-engine。改引擎、钉 tag 的规矩在 `CLAUDE.md` 规则 10 和 agent-engine 的 `CLAUDE.md`，接法在 `docs/architecture.md`「视觉和引擎怎么接」。

- 混合接法：模型用的工具走装好的 `engine` 命令（重装 `engine`、重开 Pith 就有新工具）；程序自己调的编译进 App，`src-tauri/Cargo.toml` 和 `crates/concept-engine` 钉同一个 tag。
- 阅读器套件 `@elenskye/engine-pdf-web` 是 Pith 自己存的一份（Pomelo 另存一份，引擎里不留）：源码在 `src/vendor/engine-pdf-web/source/`，`package.json` 用 `link:` 指它；改了跑 `scripts/engine-web.sh --build`。
- PDFium 静态库不进 Git：`scripts/pdfium.sh` 把 agent-engine 的 `local/pdf/pdfium/` APFS 克隆（`cp -c`）到 `src-tauri/vendor/pdfium/`，不软链、不跨仓库指路径。
- 花钱的引擎工具钱由引擎算、记共用账本（App 名「Pith」），Pith 只读自己的行计入月上限；外面的 Agent 只能用不花钱的。
- 脚本里找旁边的仓库一律用相对路径（`../agent-engine`，可用环境变量覆盖），不写死绝对路径。
- Word 的排版、读 Word 都用 engine-word（2.0.5 起，Pith 自己的 docx-engine 删了）；学校规范的提炼和计划（`agent/extract.rs`、`planner.rs`）、引文、宏、模板（`crates/pith-word`）留在 Pith。换的时候新旧两份对同一批输入（合成样本、真实论文副本、存下的排版 Agent 存档）排出来逐字节一样。
- 排版 Agent 只迁移、不开引擎后来补的几样（目录、公式编号、四线表、表注、脚注分隔线、合计线、全文字数）：`planner` 的 `Layout` 新字段留默认，`extract` 不认 `word_count`。要开放到 2.1.0「排版旧流程改成插件」时一起做（要改提炼的提示词、要求清单、界面）。
- 知识库读 Word 用 engine-word 的 `outline`（段落、大纲级别），不用 `Document::read`：换了会改分块、要重种。
