# 第三方依赖

版本以 `Cargo.lock`、`pnpm-lock.yaml` 为准，改依赖时一起改这里。目前供站主自用，不分发二进制；分发前要复核许可证声明义务。

## Rust · src-tauri

| 名称 | 版本 | 许可证 | 用途 | 链接 |
| --- | --- | --- | --- | --- |
| tauri / tauri-build | 2.12.5 / 2.7.4 | MIT OR Apache-2.0 | 桌面框架、菜单栏图标、模拟运行时测试 | https://github.com/tauri-apps/tauri |
| tauri-plugin-opener / -dialog / -notification | 2.7.2 / 2.8.4 / 2.8.1 | MIT OR Apache-2.0 | 访达里显示、选文件、系统通知 | https://github.com/tauri-apps/plugins-workspace |
| rusqlite（bundled、backup、session） | 0.41.1 | MIT | library.db；backup 用于恢复，session 用于文献库撤销 | https://github.com/rusqlite/rusqlite |
| serde / serde_json | 1.0.229 / 1.0.154 | MIT OR Apache-2.0 | 序列化 | https://github.com/serde-rs |
| yaml-rust2 | 0.13.2 | MIT OR Apache-2.0 | 读 Studio Markdown 的 YAML 头部 | https://github.com/Ethiraric/yaml-rust2 |
| notify | 9.0.0 | CC0-1.0 | 监听 Studio 和入库文件夹（macOS 用 FSEvents） | https://github.com/notify-rs/notify |
| xxhash-rust（notify 间接依赖） | 0.8.21 | BSL-1.0 | notify 轮询监听器的文件内容哈希 | https://github.com/DoumanAsh/xxhash-rust |
| getrandom | 0.3.4 | MIT OR Apache-2.0 | ULID 随机部分 | https://github.com/rust-random/getrandom |
| biblatex | 0.12.0 | MIT OR Apache-2.0 | 解析 BibTeX | https://github.com/typst/biblatex |
| pinyin（plain） | 0.11.0 | MIT | 引用键里的中文转拼音 | https://github.com/mozillazg/rust-pinyin |
| sha2 | 0.11.1 | MIT OR Apache-2.0 | 附件的 SHA-256 | https://github.com/RustCrypto/hashes |
| unicode-normalization | 0.1.26 | (MIT OR Apache-2.0) AND Unicode-3.0 | 演示稿文件夹名、Office 锁文件名 Unicode 归一 | https://github.com/unicode-rs/unicode-normalization |
| tiny_http | 0.12.0 | MIT OR Apache-2.0 | 云端 MCP 的本机 HTTP | https://github.com/tiny-http/tiny-http |
| ureq（native-tls、gzip） | 3.5.2 | MIT OR Apache-2.0 | 联网补全、各家模型接口 | https://github.com/algesten/ureq |
| security-framework | 3.7.0 | MIT OR Apache-2.0 | 密钥存 macOS 钥匙串 | https://github.com/kornelski/rust-security-framework |
| libc | 0.2.191 | MIT OR Apache-2.0 | 后台读 PDF 的线程降优先级 | https://github.com/rust-lang/libc |
| block2 / objc2 / objc2-foundation | 0.6.2 / 0.6.5 / 0.3.2 | MIT | WKWebView 截图（换配色水面）；永久删除的原件放进系统废纸篓（NSFileManager）；接 AppKit 的退出询问；仅 macOS | https://github.com/madsmtm/objc2 |
| objc2-app-kit / objc2-web-kit / objc2-core-graphics | 0.3.2 | Zlib OR Apache-2.0 OR MIT | 同上 | https://github.com/madsmtm/objc2 |
| regex | 1.13.2 | MIT OR Apache-2.0 | 文字规则核对 | https://github.com/rust-lang/regex |
| pulldown-cmark | 0.13.6 | MIT | 报告大纲和章节 Markdown 的结构及行号 | https://github.com/raphlinus/pulldown-cmark |
| ignore / grep-searcher / grep-regex / globset | 0.4.35 / 0.1.18 / 0.1.15 / 0.4.22 | MIT OR Unlicense | 项目只读工具：遍历、搜字、glob | https://github.com/BurntSushi/ripgrep |
| zeroize | 1.9.1 | Apache-2.0 OR MIT | Mathpix 密钥用完清零 | https://github.com/RustCrypto/utils |
| roxmltree | 0.21.2 | MIT OR Apache-2.0 | 导入 XMind 8 老图的 content.xml；读取 Word 模板属性 | https://github.com/RazrFalcon/roxmltree |
| encoding_rs（开发） | 0.8.44 | (Apache-2.0 OR MIT) AND BSD-3-Clause | 测试造 GBK、Big5 样本 | https://github.com/hsivonen/encoding_rs |
| zip（deflate） | 9.9.0 | MIT | 导图 .xmind 的拆包打包；测试拼带图的 EPUB | https://github.com/zip-rs/zip2 |

## Rust · crates

| 名称 | 版本 | 许可证 | 用到它的包 / 用途 | 链接 |
| --- | --- | --- | --- | --- |
| rusqlite（bundled） | 0.41.1 | MIT | zotero-import：只读打开 Zotero 数据库（内置 SQLite 3.54.1，Public Domain） | https://github.com/rusqlite/rusqlite |
| serde / serde_json | 1.0.229 / 1.0.154 | MIT OR Apache-2.0 | serde 四个包均用；serde_json 在 research-engine 仅测试用 | https://github.com/serde-rs |
| sha2 / md-5 | 0.11.1 / 0.11.0 | MIT OR Apache-2.0 | zotero-import 文件校验；pith-word 只用 sha2（引文部件指纹） | https://github.com/RustCrypto/hashes |
| zip（deflate） | 9.9.0 | MIT | concept-engine 现拼夹具 EPUB（正式依赖） | https://github.com/zip-rs/zip2 |
| roxmltree | 0.21.2 | MIT OR Apache-2.0 | pith-word 引文的独立核对 | https://github.com/RazrFalcon/roxmltree |
| cfb | 0.16.0 | MIT | pith-word 写 / 读 vbaProject.bin | https://github.com/mdsteele/rust-cfb |

间接依赖：宽松许可证为主（MIT / Apache-2.0 / Zlib / BSD / Unicode-3.0 / CC0 / 0BSD / BSL-1.0）；MPL-2.0 的有 cssparser、cssparser-macros、selectors、dtoa-short、option-ext（Tauri 带入）；锁文件中另有 webpki-root-certs、webpki-roots（CDLA-Permissive-2.0，Pith 直连采用 native-tls）；UEFI 目标的 r-efi（MIT OR Apache-2.0 OR LGPL-2.1-or-later）。无 GPL / AGPL。

## Node · 根目录

| 名称 | 版本 | 许可证 | 用途 | 链接 |
| --- | --- | --- | --- | --- |
| react / react-dom | 19.3.1 | MIT | 界面 | https://react.dev |
| @tanstack/react-query | 5.107.1 | MIT | 后端数据缓存 | https://tanstack.com/query |
| @tauri-apps/api | 2.12.4 | MIT OR Apache-2.0 | 调 Rust 命令 | https://github.com/tauri-apps/tauri |
| @tauri-apps/plugin-dialog / plugin-notification | 2.8.4 / 2.8.1 | MIT OR Apache-2.0 | 选文件、系统通知 | https://github.com/tauri-apps/plugins-workspace |
| lucide-react | 1.70.0 | ISC | 图标；Word 选项卡图标也由它生成 | https://lucide.dev |
| pdfjs-dist | 6.5.438 | Apache-2.0 | PDF 阅读器（阅读器套件同一份） | https://github.com/mozilla/pdf.js |
| citeproc（citeproc-js） | 2.4.63 | CPAL-1.0 OR AGPL-1.0（包内声明） | Word 引文排版，在 WebView 里跑；分发前需复核 | https://github.com/Juris-M/citeproc-js |
| simple-mind-map（复制进 `src/vendor/simple-mind-map/`） | 0.14.0-fix.3 | MIT | 思维导图编辑器（维护规矩见[导图决定](docs/decisions/map.md)） | https://github.com/wanglin2/mind-map |
| @svgdotjs/svg.js | 3.2.0 | MIT | 导图编辑器画 SVG | https://github.com/svgdotjs/svg.js |
| quill / quill-delta / parchment | 2.0.3 / 5.1.0 / 3.0.0 | BSD-3-Clause | 导图主题的富文本标题 | https://github.com/slab/quill |
| fast-diff（Quill 带进来） | 1.3.0 | Apache-2.0 | quill-delta 算差异 | https://github.com/jhchen/fast-diff |
| lodash-es / lodash.clonedeep / lodash.isequal（Quill 带进来） | 4.18.1 / 4.5.0 / 4.5.0 | MIT | quill 用 lodash-es，quill-delta 用另两个 | https://github.com/lodash/lodash |
| eventemitter3（Quill 带进来） | 5.0.4 | MIT | quill 的事件（和下一行导图库核心用的 4.0.7 是两份） | https://github.com/primus/eventemitter3 |
| deepmerge / eventemitter3 / uuid | 1.5.2 / 4.0.7 / 9.0.1 | MIT | 导图编辑器的小依赖 | https://github.com/TehShrike/deepmerge 、https://github.com/primus/eventemitter3 、https://github.com/uuidjs/uuid |
| mdast-util-from-markdown / mdast-util-gfm / micromark-extension-gfm | 2.1.0 / 3.1.0 / 3.0.0 | MIT | Markdown 阅读器解析 CommonMark、GFM（连同它们带进来的 micromark、mdast 小包，都是 MIT） | https://github.com/syntax-tree/mdast-util-from-markdown 、https://github.com/micromark/micromark |
| micromark-extension-cjk-friendly | 2.0.3 | MIT | 汉字旁边的 `**强调：**` 也认 | https://github.com/tats-u/markdown-cjk-friendly |
| temml | 0.14.1 | MIT | Markdown 阅读器的公式：TeX → MathML；随包的 `Temml.woff2`（KaTeX_Script 改名，MIT）一起打包 | https://github.com/ronkok/Temml |
| @fontsource/lato | 5.3.0 | OFL-1.1 | 界面字 Lato，随 App 打包 | https://fontsource.org/fonts/lato |
| @fontsource-variable/newsreader | 5.3.0 | OFL-1.1 | 读的字 Newsreader，随 App 打包 | https://fontsource.org/fonts/newsreader |
| @tauri-apps/cli（开发） | 2.12.4 | MIT OR Apache-2.0 | tauri dev / build / icon | https://github.com/tauri-apps/tauri |
| vite / @vitejs/plugin-react（开发） | 8.3.6 / 6.2.1 | MIT | 开发服务器与打包 | https://vite.dev |
| tailwindcss / @tailwindcss/vite（开发） | 4.3.5 | MIT | 样式 | https://tailwindcss.com |
| typescript（开发） | 6.0.3 | Apache-2.0 | 类型检查 | https://www.typescriptlang.org |
| @types/mdast / micromark-util-types（开发） | 4.0.4 / 2.0.3 | MIT | 语法树、解析扩展的类型 | https://github.com/DefinitelyTyped/DefinitelyTyped 、https://github.com/micromark/micromark |
| @types/react / @types/react-dom / @types/node（开发） | 19.3.0 / 19.3.0 / 26.6.6 | MIT | 类型 | https://github.com/DefinitelyTyped/DefinitelyTyped |

- 引文样式与语言文件（`src/cite/csl/`、`src/cite/locales/`）：citation-style-language 官方仓库，CC BY-SA 3.0，来源与哈希见 `src/cite/SOURCES.md`。
- pdfjs-dist 随包资源（打包进 `dist/pdfjs/`，许可证文件一并复制）：Adobe CMap（BSD-3-Clause）、Foxit 标准字体（BSD-3-Clause）、Liberation 字体（GPL-2.0 + 字体例外，只用来显示 PDF，不影响 App 许可）、openjpeg / jbig2 / qcms wasm（BSD / MIT）、ICC 配置（CC0-1.0）、自带标注图标（Apache-2.0）。不带 PDF 脚本解释器；可选依赖 `@napi-rs/canvas`（MIT）只在 Node 里装、不进 App。
- 简繁字表 `src-tauri/defaults/scripts/text-audit/t2s.json`：OpenCC `ver.1.1.9` 的 `TSCharacters.txt`（Apache-2.0，https://github.com/BYVoid/OpenCC ），从 agent-engine 的 `core/src/find/data/` 导出，逐字折到首个简体字；随 App 种进 Studio。
- 夹具文字：`crates/concept-engine/fixtures/wealth/` 的英文来自 Project Gutenberg #3300（公有领域），见该目录 README。

## 引擎（agent-engine）

| 名称 | 版本 | 许可证 | 用途 | 链接 |
| --- | --- | --- | --- | --- |
| engine-core、engine-pdf、engine-web、engine-txt、engine-excel、engine-word、engine-ppt、engine-image | 1.7.4（git tag v1.7.4；feature 见[架构](docs/architecture.md#引擎)） | MIT（站主自己的，公开） | 文件读写、识别、联网、引擎工具运行、报价记账 | https://github.com/elenskye/agent-engine |
| `@elenskye/engine-pdf-web`（阅读器套件） | 1.0.1 | UNLICENSED（站主自己的） | 阅读器的 PDF.js 视图、查找高亮、标注、目录、缩略图 | 本仓库 |
| PDFium | chromium/8085（`scripts/pdfium.sh` 从 agent-engine 的 `local/pdf/pdfium/` 克隆，不进 Git） | BSD-3-Clause | engine-pdf 的 `pdfium` 特性（静态链接） | https://github.com/libviprs/libviprs-dep/releases/tag/pdfium-8085 |

agent-engine 带入的第三方依赖见它的 `THIRD_PARTY.md`。PDFium 静态库含 FreeType（FTL）、Abseil、ICU、HarfBuzz、AGG、Little CMS、OpenJPEG、zlib、libjpeg-turbo；分发前照 agent-engine 的 `THIRD_PARTY.md` 附上这些通知。

## 本机工具（不进 Git、不随 App 分发）

| 名称 | 版本 | 许可证 | 用途 | 链接 |
| --- | --- | --- | --- | --- |
| cloudflared | 本机 Homebrew 安装，Pith 不钉版本 | Apache-2.0 | 正式版云端 MCP 的 Cloudflare 命名隧道 | https://github.com/cloudflare/cloudflared |
| Codex CLI（`Studio/CLI/codex/`） | 设置 › 工具 › 命令行工具用 `npm` 装 `@openai/codex` 最新版 | Apache-2.0 | 站主自己在终端里用；Pith 只装和更新，不运行、不随 App 分发 | https://github.com/openai/codex |
| Playwright（连它的 Chromium、WebKit） | 用云端容器里全局的那一版（1.63.0），Pith 不钉版本 | Apache-2.0 | 小实验的浏览器回归（`pnpm lab:e2e`） | https://playwright.dev |
| libjavascriptcoregtk-4.1（WebKitGTK） | 云端容器里用 apt 装，Pith 不钉版本 | LGPL-2.0-or-later 和 BSD-2-Clause | 小实验样例的第二层核对（`pnpm lab:check --jsc`） | https://webkitgtk.org |

## 参考但未引入

Zotero（AGPL-3.0，只读其数据库文件）、zotero-word-for-mac-integration（AGPL-3.0，只研究机制）；都不复制代码。
