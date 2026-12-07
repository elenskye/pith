# 第三方依赖

> 所有引入的依赖都登记在这里（名称、版本、许可证、用途、链接）。版本以 `Cargo.lock` 为准。
> 本项目目前不分发二进制；分发前需复核各许可证的声明义务（MIT / Apache-2.0 需保留版权与许可声明）。

## Rust · src-tauri（App 后端）

| 名称 | 版本 | 许可证 | 用途 | 链接 |
| --- | --- | --- | --- | --- |
| tauri / tauri-build | 2.12.5 / 2.7.4 | MIT OR Apache-2.0 | 桌面 App 框架 | https://github.com/tauri-apps/tauri |
| tauri-plugin-opener | 2.7.2 | MIT OR Apache-2.0 | 在访达里显示数据目录、文件 | https://github.com/tauri-apps/plugins-workspace |
| rusqlite（features: bundled、backup、session） | 0.41.1 | MIT | 读写 library.db；backup：恢复时整库复制；session：文献库的撤销（开了它，libsqlite3-sys 编译时多用 bindgen 生成绑定，只在编译时） | https://github.com/rusqlite/rusqlite |
| serde / serde_json | 1.0.229 / 1.0.154 | MIT OR Apache-2.0 | 命令参数与返回值 | https://github.com/serde-rs |
| getrandom | 0.3.4 | MIT OR Apache-2.0 | ULID 的随机部分 | https://github.com/rust-random/getrandom |
| tauri-plugin-dialog | 2.8.4 | Apache-2.0 OR MIT | 选择文件夹 / 文件的系统对话框 | https://github.com/tauri-apps/plugins-workspace |
| tauri-plugin-notification | 2.8.1 | Apache-2.0 OR MIT | Pith 不在前台时：等你回答 ASK 卡、一回做了一分钟以上做完，发系统通知（`decisions/0047`） | https://github.com/tauri-apps/plugins-workspace |
| biblatex | 0.12.0 | MIT OR Apache-2.0 | 解析 BibTeX / BibLaTeX | https://github.com/typst/biblatex |
| sha2 / md-5 | 0.11.1 / 0.11.0 | MIT OR Apache-2.0 | 附件复制进文件库时边写边算 SHA-256 / MD5 | https://github.com/RustCrypto/hashes |
| ureq（features: native-tls、gzip） | 3.5.2 | MIT OR Apache-2.0 | 联网补全的 HTTP 请求（`decisions/0012`）、各家模型接口（流式，`decisions/0036`、`0051`） | https://github.com/algesten/ureq |
| security-framework | 3.7.0 | MIT OR Apache-2.0 | 正式版把各家接口的密钥存进 macOS 钥匙串（`decisions/0018`；也是 native-tls 的间接依赖） | https://github.com/kornelski/rust-security-framework |
| libc | 0.2.191 | MIT OR Apache-2.0 | 后台读 PDF 的线程降到 macOS 的 utility 档（`pdf/index.rs`；也是间接依赖） | https://github.com/rust-lang/libc |
| objc2 / block2 / objc2-foundation | 0.6.5 / 0.6.2 / 0.3.2 | MIT | 换配色的水面：调 WKWebView 的 `takeSnapshot`（`snapshot.rs`，`decisions/0033`）；预览窗的内容规则（`preview.rs`，`0058`）。本来就是 Tauri（wry）的间接依赖，只在 macOS 上编译 | https://github.com/madsmtm/objc2 |
| objc2-app-kit / objc2-web-kit / objc2-core-graphics | 0.3.2 | Zlib OR Apache-2.0 OR MIT | 同上：NSImage → CGImage → 原始像素、`WKContentRuleList`（只开用到的几项特性） | https://github.com/madsmtm/objc2 |
| regex | 1.13.2 | MIT OR Apache-2.0 | 排版 Agent：核对模型给的文字规则、模拟模型认题注（文档引擎也在用） | https://github.com/rust-lang/regex |
| ignore / grep-searcher / grep-regex / globset | 0.4.35 / 0.1.18 / 0.1.15 / 0.4.22 | MIT OR Unlicense | 项目的只读工具（`project/read.rs`）：遍历守 `.gitignore`、进程内搜字（ripgrep 的库）、文件名的 glob | https://github.com/BurntSushi/ripgrep |
| zeroize | 1.9.1 | Apache-2.0 OR MIT | 交给 engine-pdf 工具的 Mathpix 密钥用完清零（和引擎同一个版本） | https://github.com/RustCrypto/utils |
| zotero-import（本仓库 `crates/zotero-import`） | 0.0.1 | 本项目 | Zotero 只读读取与审计 | — |
| docx-engine（本仓库 `crates/docx-engine`） | 0.2.0 | 本项目 | Word 文档引擎：排版与校验、引文写入与核对、VBA 工程与 Word 模板生成（`decisions/0016`） | — |
| roxmltree（开发） | 0.21.2 | MIT OR Apache-2.0 | 测试里读回 Word 模板的选项卡 XML | https://github.com/RazrFalcon/roxmltree |

间接依赖：biblatex 带入 paste、unscanny、unicode-normalization（MIT OR Apache-2.0，后者另含 Unicode-3.0）、strum / strum_macros（MIT）、tinyvec（Zlib OR Apache-2.0 OR MIT）、roman-numerals-rs（0BSD OR CC0-1.0）；tauri-plugin-dialog 带入 tauri-plugin-fs（Apache-2.0 OR MIT）、rfd（MIT）。无 GPL / AGPL。

ureq 带入 ureq-proto、native-tls、security-framework / security-framework-sys（macOS 系统 TLS）、rustls-pki-types、der、pem-rfc7468、base64ct、zeroize、utf8-zero、foreign-types（MIT OR Apache-2.0）；webpki-root-certs（CDLA-Permissive-2.0，根证书数据；我们用系统证书，不用它）；openssl / openssl-sys / schannel（Apache-2.0 / MIT，只在 Linux / Windows 上编译，macOS 不用）。无 GPL / AGPL。

间接依赖（Tauri 带入，约 300 个）：绝大多数 MIT / Apache-2.0；另有 Unicode-3.0、Zlib、BSD-3-Clause（brotli 等）、MPL-2.0（cssparser、selectors、dtoa-short、option-ext，文件级著佐权，个人使用无影响）、CC0。无 GPL / AGPL。

## Node · 根目录（App 前端）

版本以 `pnpm-lock.yaml` 为准。

| 名称 | 版本 | 许可证 | 用途 | 链接 |
| --- | --- | --- | --- | --- |
| react / react-dom | 19.3.1 | MIT | 界面 | https://react.dev |
| @tanstack/react-query | 5.107.1 | MIT | 调用后端的数据缓存 | https://tanstack.com/query |
| @tauri-apps/api | 2.12.4 | MIT OR Apache-2.0 | 调用 Rust 命令、浏览器 mock | https://github.com/tauri-apps/tauri |
| lucide-react | 1.70.0 | ISC | 图标；Word 选项卡的 6 个图标也由它的图标数据生成 PNG（`scripts/word-icons.mjs`，打包进 Pith.dotm） | https://lucide.dev |
| @tauri-apps/plugin-dialog | 2.8.4 | MIT OR Apache-2.0 | 选择文件夹 / 文件 | https://github.com/tauri-apps/plugins-workspace |
| @tauri-apps/plugin-notification | 2.8.1 | MIT OR Apache-2.0 | 发系统通知（`src/chat/notify.ts`） | https://github.com/tauri-apps/plugins-workspace |
| pdfjs-dist | 6.5.438 | Apache-2.0 | PDF 阅读器：解析、渲染、文字层（`decisions/0011`、`0042`；阅读器套件用同一份） | https://github.com/mozilla/pdf.js |
| @tauri-apps/cli（开发） | 2.12.4 | MIT OR Apache-2.0 | `tauri dev / build / icon` | https://github.com/tauri-apps/tauri |
| vite / @vitejs/plugin-react（开发） | 8.3.6 / 6.2.1 | MIT | 开发服务器与打包 | https://vite.dev |
| tailwindcss / @tailwindcss/vite（开发） | 4.3.5 | MIT | 样式 | https://tailwindcss.com |
| typescript（开发） | 6.0.3 | Apache-2.0 | 类型检查 | https://www.typescriptlang.org |
| @types/react / @types/react-dom（开发） | 19.3.0 | MIT | 类型 | https://github.com/DefinitelyTyped/DefinitelyTyped |
| citeproc（citeproc-js） | 2.4.63 | CPAL-1.0 OR AGPL-1.0（包内声明） | Word 引文排版，在 WebView 里跑（`decisions/0006`、`0016`）；个人使用不分发没有问题，分发前需复核 | https://github.com/Juris-M/citeproc-js |
| @types/node（开发） | 26.6.6 | MIT | 前端引文排版测试（node --test）的类型 | https://github.com/DefinitelyTyped/DefinitelyTyped |
| @fontsource/lato | 5.3.0 | OFL-1.1 | 界面的字 Lato（300 / 400 / 700），随 App 打包（`src/fonts.css`、`src/vendor/pith/DESIGN.md` 第 3 节） | https://fontsource.org/fonts/lato |
| @fontsource-variable/newsreader | 5.3.0 | OFL-1.1 | 读的字 Newsreader，可变字重、带光学尺寸，随 App 打包；在 `src/fonts.css` 里改登记成「Newsreader」 | https://fontsource.org/fonts/newsreader |

视觉方案 `src/vendor/pith/`：从本人的 visual-atelier 仓库按 tag 同步来的已发版本（方案 `pith`，样式、图形、App 图标），不是第三方，不手改（`CLAUDE.md` 规则 9）。

引文样式与语言文件（`src/cite/csl/`、`src/cite/locales/`，打包进 App）：citation-style-language 官方仓库，CC BY-SA 3.0，按提交固定，来源与哈希见 `src/cite/SOURCES.md`。

pdfjs-dist 随包带的运行时资源（打包时复制到 `dist/pdfjs/`，各自的许可证文件一并复制）：

| 资源 | 许可证 | 用途 |
| --- | --- | --- |
| `cmaps/`（Adobe CMap） | BSD-3-Clause（Adobe） | 中日韩等没嵌入编码表的字体 |
| `standard_fonts/` Foxit 字体 | BSD-3-Clause（PDFium） | PDF 标准 14 种字体的替代 |
| `standard_fonts/` Liberation 字体 | GPL-2.0 + 字体例外（只用来显示 PDF，不影响 App 本身的许可） | Arial / Times 等没嵌入时的替代 |
| `wasm/` openjpeg、jbig2、qcms | BSD-2-Clause、BSD-3-Clause（PDFium）、MIT | JPEG 2000、JBIG2 图片解码，色彩管理 |
| `iccs/` | CC0-1.0 | CMYK 色彩配置 |
| `web/images/` | Apache-2.0（pdf.js 自己的） | PDF 自带标注（便签等）的图标 |

没带：PDF 脚本解释器 quickjs（App 不运行 PDF 里的脚本）、无 wasm 时的后备脚本。pdfjs-dist 的可选依赖 `@napi-rs/canvas`（MIT）只在 Node 里渲染时用，会装进 `node_modules`，不进 App。

App 图标（`src-tauri/icons/`）从方案 `pith` 的图标生成（`scripts/app-icon.sh`，`tauri icon` 出各尺寸），属本项目。

## Rust · crates/zotero-import

### 直接依赖

| 名称 | 版本 | 许可证 | 用途 | 链接 |
| --- | --- | --- | --- | --- |
| rusqlite（features: bundled） | 0.41.1 | MIT | 只读打开 Zotero 数据库 | https://github.com/rusqlite/rusqlite |
| SQLite（经 libsqlite3-sys 0.39.1 内置） | 3.54.1 | Public Domain | 数据库引擎 | https://sqlite.org/copyright.html |
| serde | 1.0.229 | MIT OR Apache-2.0 | 序列化 | https://github.com/serde-rs/serde |
| serde_json | 1.0.154 | MIT OR Apache-2.0 | JSON 输出 | https://github.com/serde-rs/json |
| sha2 | 0.11.1 | MIT OR Apache-2.0 | 文件 SHA-256 | https://github.com/RustCrypto/hashes |
| md-5 | 0.11.0 | MIT OR Apache-2.0 | 文件 MD5（对比 Zotero storageHash） | https://github.com/RustCrypto/hashes |

### 间接依赖（许可证汇总）

全部为宽松许可证，无 GPL / AGPL：

- MIT OR Apache-2.0：bitflags、block-buffer、cc、cfg-if、const-oid、cpufeatures、crypto-common、digest、fallible-iterator、fallible-streaming-iterator、find-msvc-tools、hashbrown、hashlink、hybrid-array、itoa、libc、pkg-config、proc-macro2、quote、serde_core、serde_derive、shlex、smallvec、syn、thiserror、thiserror-impl、typenum、vcpkg
- MIT：libsqlite3-sys、rsqlite-vfs、sqlite-wasm-rs、zmij
- Zlib：foldhash
- Unlicense OR MIT：memchr
- (MIT OR Apache-2.0) AND Unicode-3.0：unicode-ident

## Rust · crates/docx-engine

### 直接依赖

| 名称 | 版本 | 许可证 | 用途 | 链接 |
| --- | --- | --- | --- | --- |
| zip（features: deflate） | 9.9.0 | MIT | 读写 .docx 包，未改部件原样复制 | https://github.com/zip-rs/zip2 |
| quick-xml | 0.42.0 | MIT | 可编辑 XML 树的底层（排版器） | https://github.com/tafia/quick-xml |
| roxmltree | 0.21.2 | MIT OR Apache-2.0 | 独立校验器的 XML 解析 | https://github.com/RazrFalcon/roxmltree |
| serde / serde_json | 1.0.229 / 1.0.154 | MIT OR Apache-2.0 | 排版规范 JSON | https://github.com/serde-rs |
| sha2 | 0.11.1 | MIT OR Apache-2.0 | 部件指纹 | https://github.com/RustCrypto/hashes |
| regex | 1.13.2 | MIT OR Apache-2.0 | 文档计划里按文字识别段落（如题注） | https://github.com/rust-lang/regex |
| cfb | 0.16.0 | MIT | 写 / 读复合文件（vbaProject.bin） | https://github.com/mdsteele/rust-cfb |
| docx-rs（开发，仅评估） | 0.4.22 | MIT | 往返评估 | https://github.com/bokuweb/docx-rs |
| docx-rust（开发，仅评估） | 0.1.11 | MIT | 往返评估 | https://github.com/cstkingkey/docx-rs |

间接依赖（正式依赖部分）：MIT OR Apache-2.0（flate2、crc32fast、indexmap、hashbrown、typed-path、getrandom、log；cfb 带入的 fnv、uuid、web-time 等）、MIT（nix、simd-adler32、zmij）、Zlib（zlib-rs）、Apache-2.0（zopfli）、Unlicense OR MIT（memchr）、Unicode-3.0（unicode-ident）。无 GPL / AGPL。

## Node · poc/word-addin

版本以 `poc/word-addin/pnpm-lock.yaml` 为准。PoC 不分发。

### 直接依赖

| 名称 | 版本 | 许可证 | 用途 | 链接 |
| --- | --- | --- | --- | --- |
| citeproc（citeproc-js） | 2.4.63 | CPAL-1.0 OR AGPL-1.0（包内声明） | CSL 引用格式化引擎 | https://github.com/Juris-M/citeproc-js |
| fflate（开发） | 0.8.3 | MIT | 读写 .docx（zip） | https://github.com/101arrowz/fflate |
| @xmldom/xmldom（开发） | 0.9.12 | MIT | Node 端 XML 解析 | https://github.com/xmldom/xmldom |
| vite（开发） | 8.3.6 | MIT | 加载项开发服务器与构建 | https://vite.dev |
| typescript（开发） | 6.0.3 | Apache-2.0 | 类型检查 | https://www.typescriptlang.org |
| @types/office-js（开发） | 1.0.616 | MIT | Office.js 类型 | https://www.npmjs.com/package/@types/office-js |
| @types/node（开发） | 26.6.6 | MIT | Node 类型 | https://www.npmjs.com/package/@types/node |

间接依赖（均为开发依赖）：MIT（rolldown、postcss、nanoid、picomatch、tinyglobby、fdir、@oxc-project/types 等）、Apache-2.0（detect-libc）、BSD-3-Clause（source-map-js）、ISC（picocolors）、MPL-2.0（lightningcss）。无 GPL / AGPL。

### 数据文件

| 名称 | 许可证 | 用途 | 来源 |
| --- | --- | --- | --- |
| CSL 样式 5 个、语言文件 2 个 | CC BY-SA 3.0 | 引用格式 | citation-style-language/styles、/locales，按提交固定，见 `poc/word-addin/public/csl/SOURCES.md` |

### 运行时加载（不打包）

| 名称 | 条款 | 用途 |
| --- | --- | --- |
| Office.js（`appsforoffice.microsoft.com`） | 微软服务条款 | Word 加载项 API，微软要求从官方 CDN 加载 |

## Rust · 联网、报告的纯逻辑（crates/research-engine）

| 名称 | 版本 | 许可证 | 用途 | 链接 |
| --- | --- | --- | --- | --- |
| research-engine（本仓库 `crates/research-engine`） | 0.3.0 | 本项目 | v0.3 旧事实调查留下的纯逻辑，2.0.3 瘦过身：认数、文字折叠、精确小数、可信度等级表、模型 / 搜索 / 下载的接口、报告的 `render::Doc`、合成夹具（概念研究、联网、报告的来源等级用；只依赖 serde） | — |
| encoding_rs（开发） | 0.8.44 | (Apache-2.0 OR MIT) AND BSD-3-Clause | 测试里造 GBK、Big5 的样本；编码识别在 engine-web、engine-txt（引擎里也用它） | https://github.com/hsivonen/encoding_rs |

许可证评估：都是 MIT / ISC / Apache-2.0 一类的宽松许可证，没有 GPL / AGPL。

间接依赖：表格取正文 2.0.1 起交给 engine-excel（见下「引擎」那一行），calamine 0.38 成了它带入的间接依赖，连同 atoi_simd、debug_unsafe、fast-float2、codepage（MIT OR Apache-2.0）。

测试与假服务器只用标准库（`std::net::TcpListener`），没有新的开发依赖。

## Rust · 概念研究（src-tauri 的 `concept` 模块与 crates/concept-engine）

| 名称 | 版本 | 许可证 | 用途 | 链接 |
| --- | --- | --- | --- | --- |
| concept-engine（本仓库 `crates/concept-engine`） | 0.4.0 | 本项目 | 概念研究的纯逻辑：EPUB / Mathpix 文本层、段落号与页码、中英对齐、技能与工作流、核对与审计、关系图、渲染 | — |
| zip（features: deflate） | 9.9.0 | MIT | concept-engine 现拼夹具 EPUB（`fixture.rs`，测试和生成 mock 数据都用，所以是正式依赖；读 EPUB 交给 engine-txt）；src-tauri 的测试里拼带图的 EPUB（开发）；和 docx-engine 同一个版本 | https://github.com/zip-rs/zip2 |

- 读 EPUB 用 engine-txt（见下「引擎」）。
- 夹具的英文文字来自 Project Gutenberg #3300（公有领域，去掉了 PG 的商标和许可说明），见 `crates/concept-engine/fixtures/wealth/README.md`。

## 引擎（agent-engine，`decisions/0053`）

| 名称 | 版本 | 许可证 | 用途 | 链接 |
| --- | --- | --- | --- | --- |
| agent-engine 的 engine-core、engine-pdf（features: pdfium、fake；测试另开 samples）、engine-web（features: render）、engine-txt、engine-excel | 1.1.1（git tag `v1.1.1`，一个仓库一个 tag；concept-engine 也钉 engine-txt） | MIT（站主自己的，公开） | 程序自己调的：取字、扫描页本机识别、阅读器查找和导出、抓取、取正文、脚本页的离屏渲染、文字文件和 EPUB 的读法和切块、下载到的表格（XLSX、XLS、CSV）取正文（engine-excel 的 `Book::text`）、Mathpix 和 Tavily（报价、记账在引擎的共用账本）；`fake` 是模拟模式的 Mathpix；`engine-core` 的 `runtime` 起装好的 `engine` 命令给模型用工具 | https://github.com/elenskye/agent-engine |
| `@elenskye/engine-pdf-web`（阅读器套件，前端） | 1.0.1（源码在 `src/vendor/engine-pdf-web/source/`，源自 engine-pdf v1.0.3 的 `web/`；改了跑 `scripts/engine-web.sh --build`，编译用它自己的 typescript ^5.9.3） | 站主自己的 | 阅读器的 PDF.js 视图、查找高亮、标注画在页上、目录、缩略图；Pith 自己存的一份，不跟引擎同步；用 Pith 的 pdfjs-dist（同一份） | 本仓库 |
| PDFium | chromium/8085（libviprs 的预编译静态库，`scripts/pdfium.sh` 从 agent-engine 的 `local/pdf/pdfium/` 克隆，不进 Git） | BSD-3-Clause | engine-pdf 的 `pdfium`：补回 PDFKit 取丢的连字、收紧中文行框（静态链接，约 +7 MiB） | https://github.com/libviprs/libviprs-dep/releases/tag/pdfium-8085 |

- agent-engine 带入的第三方依赖（lopdf、pdfium-render、objc2-pdf-kit、objc2-vision、dom_smoothie、pulldown-cmark、chardetng 等，都是 MIT / Apache-2.0 / Zlib / BSD 一类）见它的 `THIRD_PARTY.md`。无 GPL / AGPL。
- PDFium 静态库里还有 FreeType（采用 FTL）、Abseil、ICU、HarfBuzz、AGG、Little CMS、OpenJPEG、zlib、libjpeg-turbo 的代码；Pith 不分发二进制，分发前照 agent-engine 的 `THIRD_PARTY.md` 附上这些通知。

## 本机工具（不进 Git、不随 App 分发）

| 名称 | 版本 | 许可证 | 用途 | 链接 |
| --- | --- | --- | --- | --- |
| Google Cloud SDK（`gcloud/google-cloud-sdk/`，仓库根，`.gitignore` 忽略） | 593.0.0 | Apache-2.0（附带的组件各有许可，见它的 `LICENSE`） | Vertex AI 的令牌由 `gcloud auth application-default print-access-token` 换（`gateway/vertex.rs`）；站主自己装的，Pith 只调命令 | https://cloud.google.com/sdk |

## 参考但未引入

| 名称 | 许可证 | 关系 |
| --- | --- | --- |
| Zotero | AGPL-3.0 | 只读取其数据库文件，不复制代码 |
| zotero-word-for-mac-integration | AGPL-3.0 | 只研究其机制（全局模板 + AppleScriptTask），不复制代码 |
