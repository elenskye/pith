# 引擎

管 Pith 怎么接 agent-engine。版本和改引擎的规矩见 `CLAUDE.md` 规则 10。程序内和外部命令的接线见[架构](../architecture.md#引擎)。

- 阅读器套件 `@elenskye/engine-pdf-web` 是 Pith 自己存的一份（Pomelo 另存一份，引擎里不留）：源码在 `src/vendor/engine-pdf-web/source/`，`package.json` 用 `link:` 指它；改了跑 `scripts/engine-web.sh --build`。
- PDFium 静态库不进 Git：`scripts/pdfium.sh` 把 agent-engine 的 `local/pdf/pdfium/` APFS 克隆（`cp -c`）到 `src-tauri/vendor/pdfium/`，不软链、不跨仓库指路径。
- 引擎开关存 `<账本底>/engine/callers.json`，引擎工具次数以引擎的调用日志为准。引擎给的清单再经过 Pith 的许可筛选。导出给模型或外部 MCP 时，Schema 经引擎的 `overrides::slim_params` 压缩；文件编号、写回、另存、撤销与 Word 占用等共用规矩统一写在系统提示词或 MCP `instructions` 中，不再逐件追加。详见[引擎接线](../architecture.md#引擎)。
- Pith 经 MCP 直接代调的付费引擎工具只有 Mathpix。须启用真实接口，并开该家 `pdf_mathpix` 和 `pdf_mathpix_quote` 两格。Pith 先走引擎报价，触发引擎确认门槛（单次超过 $3、该服务各 App 近 24 小时加上本次超过 $20 或无法报价）时请站主在 App 里自行操作，还须通过 Pith 月上限。支付用 Pith 的 Mathpix 密钥，账记在「Pith」名下。联网的搜索、论文题录、引用关系、论文 PDF、爬站与列网址走编译进来的 engine-web，由 Pith 自有工具报价、确认、记账（外部客户端默认关、按家开，见[联网](agent.md)）。另存规则见 [MCP 转出](agent.md#引擎工具的开关和转出)。
- 外部各家的 `web_fetch`（3.4.2，站主 12-17 定）：给，但只许本机抓。清单里去掉 `via`、`depth`，调用时 `via` 不是 `local` 的直接拒、不调引擎（`engines::LOCAL_ONLY`、`external_offers`）。别的付费网页工具（`web_tavily` 等）照旧不给外部各家。引擎工具页里锁着的格子不画灰开关：让给 Pith 工具的画小箭头（点了去 Pith 工具的「联网」组），付费不给的画小锁，悬停几个字说原因。
- 脚本里找旁边的仓库一律用相对路径（`../agent-engine`，可用环境变量覆盖），不写死绝对路径。
- Word 的排版、读 Word 都用 engine-word；学校规范的提炼和计划（`format/extract.rs`、`planner.rs`）、引文、宏、模板（`crates/pith-word`）留在 Pith。
- 学校规范排版的能力见 [Word](word.md#学校规范排版)。
- 原文层读 Word 用 engine-word 的 `outline`（段落、大纲级别），不用 `Document::read`：换了会改分块、全部重切。
- 会触发本机识别的引擎调用（`pdf_ocr`、`pdf_read`、`pdf_find`、`pdf_searchable`、`pdf_redact`；`pdf_read` 写明 `ocr:false` 的除外）在 Pith 进程里排队、一次只跑一个：新装或重启后第一次识别要等系统编译模型（约 40 秒），这时并发的第二个会直接失败。只排进程内，App 和本机 MCP 两个进程同时冷启动仍可能撞。
