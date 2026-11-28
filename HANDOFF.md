# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态，历史看 git。

> 规则更新（2026-11-27）：`CLAUDE.md` 加了规则 10：Pith 用到的引擎（含间接用到的）可以直接改、照那边的规矩提交和打 tag（总仓库 `personal-engine-studio/docs/decisions/0009`）。规则 9：Pith 的会话对 visual-atelier 有全部权限，用到 Atelier 前先读它的 `CLAUDE.md`。

## 现在：1.2.0 第 1、2 期做完（2026-11-29），等你说「进入下一期」开第 3 期

你让这一轮做第 1、2 期。计划在 `docs/decisions/0042`，表在 `ROADMAP.md`。正式版还是 1.1.0（第 7 期才装）。

### 第 1 期 换底层（提交 `v1.2.0: phase 1, pdf text and mathpix through engine-pdf`）

- **钉 engine-pdf `v0.8.0`，开 `pdfium`**：
  - `scripts/pdfium.sh` 把引擎的 PDFium 静态库 APFS 克隆到 `src-tauri/vendor/pdfium/`（不进 Git），`.cargo/config.toml` 指过去；
  - `pnpm check`、`app:dev`、`app:build`、`app:install` 都先跑这个脚本；
  - 版本号改成 1.2.0（三处）。
- **新模块 `src-tauri/src/pdf/`**：每页的字（扫描页本机识别，有上限、能停）、下载和取回的 PDF 正文（页和页之间放换页符）、Mathpix。
- **扫描件有字了**：事实调查、对话联网、概念研究「查文献库」的 PDF 取字都换成了引擎，以前扫描件报「取文字失败」。
- **联网取回的 PDF 按页切块**：
  - migration 0013 给 `web_blocks` 加了 `page`；
  - 给模型看时换页会写「（第 3 页）」，页边注写「第 3 页」。
- **概念研究解析 PDF**：
  - Mathpix 换成引擎的，模拟模式用引擎的假服务；
  - 本机解析时，扫描页也在本机识别。
- **Mathpix 的钱**：
  - 引擎记进它的共用账本，App 名正式版是「Pith」，开发版和测试是「Pith（测试）」；
  - Pith 的用量把账本里自己名字的行读进来（用途「PDF 识别」），用量圈和月上限照算，Pith 不另记。
- **删了 `pdf-extract`**。

### 第 2 期 PDF 的字能搜

- **后台读文献库的 PDF**（`pdf/store.rs`、`pdf/index.rs`）：
  - 一份一份、一页一页读：文字页直接取，扫描页本机识别，不联网、不花钱；
  - 读一页存一页，存在数据目录的 `pdf-text.db`，按文件内容存，不进备份；
  - 关了 App 再开从下一页接着读；
  - 设置 › 知识库与检索「文献库的 PDF」能看读到哪（正在读哪篇第几页、识别中）、能暂停。
- **文献库搜索搜得到 PDF 里的字**：
  - 结果行下面一行「第 47 页 · …那一页里的一句…（另 2 页）」，点开阅读器停在那一页；
  - 只在 PDF 里命中的排在标题、作者命中的后面；
  - 搜索框提示改成「……笔记、PDF 里的字」。
- **对话里能找、能读库里的 PDF**：
  - 新的「PDF」一组工具，用的是引擎的 `pdf_info`、`pdf_read`、`pdf_find`、`pdf_outline`、`pdf_annotations`、`pdf_mathpix_quote`、`pdf_mathpix`；
  - 文件写 `PDF-12`，只放行文献库里的 PDF；
  - `library_search` 每条列出 PDF 编号和 PDF 里命中的页，`library_item` 列出 PDF；
  - 页图照你定的这期不给，第 3 期给；
  - Mathpix：先查月上限；引擎说要问你的（一次超过 $0.5，或 24 小时合计超过 $5）这一版不在对话里问，直接不调并说明原因；
  - 密钥只在真要识别时才读，读 PDF 不会弹钥匙串；
  - 子代理只有只读的几个工具，没有 `pdf_mathpix`。
- **概念研究「查文献库」**：直接用后台已经读出的字（含扫描页），不再每次重取。

### 改的文件

- 新：
  - `src-tauri/src/pdf/{mod,mathpix,store,index,tools,tests}.rs`
  - `src-tauri/migrations/0013_pdf_pages.sql`
  - `scripts/pdfium.sh`、`.cargo/config.toml`
- 删：`src-tauri/src/concept/{mathpix,fixtures}.rs`
- Rust：
  - `research/{content,fixtures}.rs`、`concept/{commands,library,tests}.rs`
  - `web/{mod,store}.rs`、`kb/{cite,passages}.rs`
  - `agent/usage.rs`、`gateway/commands.rs`
  - `harness/{tools,prompt,tests}.rs`、`chat/{run,acceptance}.rs`
  - `library.rs`、`word/picker.rs`、`db.rs`、`paths.rs`、`text.rs`、`lib.rs`
- 前端：
  - `library/{ItemList,LibraryScreen}.tsx`、`reader/{Reader,useRead}.ts(x)`、`app/App.tsx`
  - `settings/SettingsScreen.tsx`、`shared/ipc.ts`、`dev/{mockIpc,mockChat}.ts`、`styles/app.css`
- 文档：
  - `docs/{architecture,schema,testing}.md`、`ROADMAP.md`、`THIRD_PARTY.md`、`decisions/0042`（状态里记了页图放第 3 期）、本文件
- 依赖：
  - 加 engine-pdf（带进 engine-core、PDFium）、zeroize；
  - 删 pdf-extract。

### 测试

- `pnpm check` 全过：Rust 580 个、前端 29 个、Word 加载项 23 个。
- `src-tauri/src/pdf/tests.rs` 用 engine-pdf 生成的样本测了：
  - 每页的字不缺不乱、页标签、扫描页按上限识别；
  - Mathpix 模拟不记账、过月上限一个请求都不发、共用账本只算 Pith 的；
  - 后台读：一页页存、接着读、暂停时不读、扫描页识别后搜得到、要密码的跳过；
  - 文献库列表带命中的页，搜索索引删了能重建；
  - 工具只读文献库里的 PDF、不给页图、不给改文件的。
- 真实文件（手动跑）：
  - `~/ResearchLab-test` 里 28 份论文 PDF（24 个不同的文件）全部读出，后台读完一共 2.3 秒，期刊的页标签都在，知网论文中文干净；
  - 搜「political efficacy」15 条、「random forests」8 条都带命中的页，每次查询 61 毫秒以内；
  - 这份副本里没有扫描件，4 篇中文论文在 Zotero 的回收站里，所以不搜。
- 模拟界面（`?mock`）里看过：
  - 文献库搜一句摘要里的话，行下面出「第 47 页 · …」，点开阅读器到第 3 页；
  - 设置里「文献库的 PDF」的进度和暂停 / 接着读。

提交：
- `v1.2.0: phase 1, pdf text and mathpix through engine-pdf`
- `v1.2.0: phase 2, library pdfs searchable, pdf tools for chat`

## 等你

1. 说「进入下一期」开第 3 期：PDF 进知识库、引用回到那一页、页图给能看图的模型。
2. **推送**：Pith `main`（计划、第 1 期、第 2 期三个提交）、engine-pdf `main`（计划一个提交，没有新 tag）。
3. 1.1.0 验收时留下的，还没回音：
   - 钥匙串的询问点「始终允许」；
   - Anthropic 密钥在 设置 › 模型与费用 里「换」成现在用的那把（刷新报 401）；
   - Vertex 要用的话先开 API：`gcloud services enable aiplatform.googleapis.com --project gen-lang-client-0389669195`。

## 已知的、没做的

- 第 6 期会查的：
  - 卡片滑的时候宽度一下变；
  - 洇开的圈里是静的；
  - 回答里的 `###`、`---` 没认；
  - 两层选框还没进 Atelier 的 Design System（待批）；
  - 下拉、菜单、`/@#` 菜单还各用各的定位；
  - 文献库那一屏比窗口宽（右边藏着的面板），焦点落进去时整屏会往左挪（`overflow: hidden` 也会被程序滚动），模拟界面里碰到过。
- 第 2 期留下的：
  - 后台读 PDF 的线程没调低优先级，扫描书读的时候可能会让风扇转；
  - 文献库详情里还看不到每个 PDF 读没读完；
  - 打开阅读器到那一页时，那一句还没亮出来（第 4 期新阅读器做「跳页亮框」）；
  - 对话里读文献库 PDF 的引用还是写在正文里（哪篇、第几页），没有 [n] 页边注（第 3 期 PDF 进知识库后有）。
- 不在 1.2.0：
  - 文献库表格没虚拟滚动；
  - 输入框下面换的是默认模型，不能每段对话各选各的；
  - 子代理只有「读」一种。

## 下一轮（第 3 期 PDF 进知识库）

1. 新的材料来源 `attachment`：文献库面板「种进知识库」（一份或一个集合），知识库「种进来」的候选里也有。
2. 段落块按页切，从 `pdf-text.db` 来；块记附件、物理页码、页标签（migration）。种进的建向量。
3. 引用 [n] 带 PDF 位置，页边注写页标签，「在阅读器里打开」跳到那一页。
4. 页图给能看图的模型：Claude、GPT、Gemini 的工具结果加图片，DeepSeek 不给；`pdf_read` 放开 `max_images`，`pdf_render` 打开。

动之前读 `kb/{store,passages,cite,retrieve}.rs`、`gateway` 三家的工具结果编码。
