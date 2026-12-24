# 引擎

版本与 feature 见[架构](../architecture.md#引擎)，改引擎的规矩见 CLAUDE.md 规则 10。

- 阅读器套件 `@elenskye/engine-pdf-web` 是 Pith 自己存的一份（Pomelo 另存一份，引擎里不留），改了 `src/vendor/engine-pdf-web/source/` 要跑 `scripts/engine-web.sh --build`。
- PDFium 静态库不进 Git，用 `scripts/pdfium.sh` 从 agent-engine 克隆一份，不软链、不跨仓库指路径。脚本里找旁边的仓库一律用相对路径、可用环境变量覆盖。
- 工具开关和用量以引擎那边的共用文件为准，Pith 不另存一份。
- 外部各家经 Pith 能调的付费引擎工具只有 Mathpix：要启用真实接口并开那家的 `pdf_mathpix`、`pdf_mathpix_quote` 两格，用 Pith 的密钥、记在「Pith」名下，仍过 Pith 月上限；过了引擎的花钱门槛时请站主在 App 里自己做。
- 云端转写（`audio_transcribe_cloud`，百炼、OpenAI）只给 Pith 自己的对话，外部各家和经 MCP 的 Pith 都不给，两家的密钥不出这个 App（站主定）。对话里不为「录音离开本机」另外问，只照花钱门槛和月上限。每次只交用得到的那家的密钥；没写 `service` 时用哪家照引擎的规矩先算出来（`engines::payee`，测试拿真的引擎核对）。百炼一律走北京，和阿里云的密钥同一个站。
- `image_prep`、`audio_prep`、`image_render_svg` 出的是独立的新文件：Pith 自己的对话里只在项目对话、只给主模型，存进主文件夹，不弹卡，能「撤销这一回」；子代理和普通对话没有（站主定）。外部各家照旧能用，照另存规则存。
- 转写附带的 `.vtt` 哪里都不存、也不提：逐字稿引擎有留底，要看用 `audio_read`（站主定）。
- 交给引擎的图片附件一律是原件，HEIC 这类由引擎自己转；转成 JPEG 的那份只给模型看。
- 外部各家的 `web_fetch` 只给本机抓（站主定），其他付费网页工具不给；Pith 自己的联网见[联网](kb-chat.md#联网)，另存规则见[转出](agent.md#引擎工具的开关和转出)。
- 原文层读 Word 用 engine-word 的 `outline`，不用 `Document::read`：换了会改分块、全部重切。
- Pith 项目对话里，改稿的工具只换被改的那份原件；`save_as` 或文件名撞上别的文件一律另存成「 (2)」（站主定）。经 `ATT-n` 调的从不换原件。
- 转写期间整份报价都占着月上限，引擎又逐段入账，同时花钱的别处会看到同一笔钱算两遍：只会多拦、不会超支，转完就恢复。
- 本机识别的排队归引擎（整台机器跨进程一把锁，排着也能取消），Pith 不另排。
