# 引擎

版本与 feature 见[架构](../architecture.md#引擎)，改引擎的规矩见 CLAUDE.md 规则 10。

- 阅读器套件 `@elenskye/engine-pdf-web` 是 Pith 自己存的一份（Pomelo 另存一份，引擎里不留），改了 `src/vendor/engine-pdf-web/source/` 要跑 `scripts/engine-web.sh --build`。
- PDFium 静态库不进 Git，用 `scripts/pdfium.sh` 从 agent-engine 克隆一份，不软链、不跨仓库指路径。脚本里找旁边的仓库一律用相对路径、可用环境变量覆盖。
- 工具开关和用量以引擎那边的共用文件为准，Pith 不另存一份。
- 外部各家经 Pith 能调的付费引擎工具只有 Mathpix：要启用真实接口并开那家的 `pdf_mathpix`、`pdf_mathpix_quote` 两格，用 Pith 的密钥、记在「Pith」名下，仍过 Pith 月上限；过了引擎的花钱门槛时请站主在 App 里自己做。
- 外部各家的 `web_fetch` 只给本机抓（站主定），其他付费网页工具不给；Pith 自己的联网见[联网](kb-chat.md#联网)，另存规则见[转出](agent.md#引擎工具的开关和转出)。
- 原文层读 Word 用 engine-word 的 `outline`，不用 `Document::read`：换了会改分块、全部重切。
- 会触发本机识别的引擎调用在 Pith 进程里排队、一次只跑一个：新装或重启后第一次识别要等系统编译模型（约 40 秒），这时并发的第二个会直接失败。只排进程内，App 和本机 MCP 两个进程同时冷启动仍可能撞。
