# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态，历史看 git。

## 现在：1.3.0 第 1–4 期做完（2026-11-30），等你说「进入下一期」开第 5 期；正式版是 1.2.1

你这一轮让做第 3、4 期。计划在 `docs/decisions/0044`，两期做的时候定的也记在那里（「第 3 期 / 第 4 期做的时候定的」）。没有要你拍板的事，没出提问。

**这一轮在另一个工作区做**：你说另一个会话在分支 `1.2.1` 上改钉 engine-pdf，我开工时它占着 `~/Documents/GitHub/pith`（检出在 `1.2.1`、有没提交的改动），所以我在 `~/Documents/GitHub/pith-1.3.0`（git worktree，不建分支，跟着 main）做。中间那个会话把 1.2.1 合回了 main，我把第 3 期变基到合并之后、再提交；每一笔都快进到 main（`~/Documents/GitHub/pith` 现在就在 main 的最新一笔上，干净）。那个工作区用完可以删（见「等你」）。

### 插进来的 1.2.1：engine-pdf 改钉 v1.0.0（另一个会话，`0045`）

- 分支 `1.2.1` 改钉、装正式版（`7519bad`），合回 main（`33914b3`）；Pith 不用改代码，全量检查、真实副本回归都过。
- 引擎清单 v0.9.0（扫描论文的引用点回阅读器同一页）在正式版 1.2.1 真窗口里代验**过了**：引用旁注「第 12 页」，阅读器开在 12 / 15，引的原话就在这页。扫描件没有文字层，只跳页、不亮那一段（照设计）。花了约 $0.009。截图在 `local/acceptance-1.2.1/screenshots/`。

### 第 3 期 网址和文本文件进知识库

- 知识库「种进来」多了「本机文件…」（一次多选）和「网址…」。认得 txt、Markdown、RTF、字幕（engine-txt）、存下的网页（engine-web 取正文，认出原网址）、Word（docx-engine；.doc 先用系统 `textutil` 转）。文件存一份在 `数据目录/kb/files/`（只读），原文件不动；`kb_files` 记原路径。同样的内容是同一份、同一条路径改过了更新同一份，块按引擎的编号对回（没改的块编号不变）。
- engine-txt 补了切块 `Document::chunks`；块记引擎的编号和位置，页边注写「〈小标题〉第 3 段」「第 120–135 行」「00:12:03–00:12:30」，点「知识库里这一段」到面板那一段，「打开原文件」用系统默认程序（原文件不在了开存的那一份）。1.3.0 起新种的、改了正文的笔记和回答也用引擎切；以前的照旧。
- 网址：取回（脚本页渲染，本机没取到让 Tavily、Claude 取），存成网页快照；同一个网址再种一次重抓、更新同一份。
- 给模型「文件」一组：engine-txt 的 `txt_info`、`txt_outline`、`txt_read`、`txt_find`（`FILE-3`，`kb_search`、`kb_read` 列材料时写着），子代理也有。
- 第 2 期留下的「这是列表页」补上了（`web_pages.listing`）。migration 0017；engine-web 补了 `Article::page_url`。

### 第 4 期 书和图

- EPUB 种进来先解析成书（概念研究也能打开），材料是全文，块带段落号、页码；同一条路径换了书重新解析同一份。
- 概念研究读 EPUB 换成 engine-txt：换之前三份夹具、两本《国富论》、engine-txt `local/epub/` 的九本书逐段对过，解析出的文本一样（只有《卡夫卡》末尾一个只有封底图的目录项，旧读法多一个空单元），对完删了 concept-engine 自己的读法和 `markup`。
- 图片是第十一种材料「图片」：本机识别图里的字（免费，系统 Vision），能搜、能引用；卡片上就是那张图；HEIC 先转 JPEG。
- 材料里的图：EPUB 的插图、Markdown 里插的本机图跟在它那一段后面，种网址时整页的图一起下好（最多 24 张）；面板、页边注里原位显示；检索命中带图的块时，能看图的模型一起看（和 PDF 页图合起来最多 4 张）。migration 0018（`kb_images`）。
- engine-txt 补了全部标识、页码跨度、注释配对、EPUB 的图，打了 tag `v0.4.0`。

### 改的文件

- Pith 新：`src-tauri/src/kb/{files,images}.rs`、`src-tauri/migrations/0017_kb_files.sql`、`0018_kb_images.sql`、`crates/concept-engine/src/epub_engine.rs`、`src-tauri/fixtures/library-v16.json`、`library-v17.json`（加 migration 之前冻的）
- Pith 删：`crates/concept-engine/src/markup.rs`（`epub.rs` 只留书的样子和几个小工具）
- Rust：`kb/{passages,store,commands,cite,retrieve,read,pdf,mod,tests}.rs`、`web/{mod,store,tests}.rs`、`chat/run.rs`、`harness/{tools,tests}.rs`、`protocol.rs`、`lib.rs`、`db.rs`、`transfer.rs`、`transfer/tests.rs`、concept-engine 的 `lib.rs`、`Cargo.toml`；根目录 `Cargo.toml`（engine-txt 的 `[patch]`）、`src-tauri/Cargo.toml`（测试用的 `zip`）、`Cargo.lock`
- 前端：`src/kb/KnowledgePage.tsx`、`src/chat/Reply.tsx`、`src/shared/{ipc.ts,marks.tsx}`、`src/styles/app.css`、`src/dev/{mockIpc,mockChat}.ts`
- 文档：`decisions/0044`、`docs/{architecture,schema,testing}.md`、`THIRD_PARTY.md`、`ROADMAP.md`、本文件
- engine-txt：`src/{chunks,types,epub,text,lib}.rs`、`tests/{chunks,epub,compare}.rs`、`Cargo.toml`、`docs/design.md`、`CHANGELOG.md`、`ROADMAP.md`、`README.md`、`HANDOFF.md`
- engine-web：`src/{article,lib,html/mod,html/meta,tools/extract}.rs`、`tests/toolkit.rs`、`docs/toolkit.md`、`CHANGELOG.md`、`HANDOFF.md`、`ROADMAP.md`

### 测试

- `pnpm check` 全过（两期各跑一遍，第 3 期变基到合并之后又跑一遍）。
- engine-txt `./scripts/check.sh` 全过；和 Pith 的逐块对照照旧一致（全部标识也一样）。engine-web `./scripts/check.sh` 全过（SOCKS 那条测试第一次撞上端口被占，单独重跑过了，和这次改动无关）。
- 新测试：本机文件种进来（各格式的位置、再种更新、同内容去重、打开原文件、`txt_*`、旧材料照旧切）、网址再种同一份、列表页；EPUB 种成书（插图跟在图注后面、再种重新解析）、图片认出字、Markdown 的本机图、检索命中交回图；concept-engine 的适配。真书的逐段对照在换之前跑过（结果见 `0044`）。
- 浏览器预览（`?mock`，无头 Chrome，因为内置浏览器的窗格收起来了）：「种进来」的「本机文件…」「网址…」、本机文件和字幕的面板（位置、打开原文件、原文件路径）、图片卡片和面板，明暗看过。
- 没跑：开发版 App 里点（第 6 期）；真网页种进来、真模型看图（第 7 期）。

### 提交

- Pith（2 笔 + 本文件 1 笔）：`185ca9e` 第 3 期；`90f391e` 第 4 期；交接一笔（见本轮汇报）。
- engine-txt（3 笔，tag `v0.4.0`）：`d3c6cb1` 切块；`32702e2` 全部标识、页码跨度、注释配对、EPUB 的图；`5463122` 发版。
- engine-web（1 笔，没打 tag）：`80b7ead` 存下的网页的原网址。

## 等你

1. **推送**（Pith 现在用 `[patch]` 指本机的 engine-txt、engine-web，先后不要紧；第 7 期改钉 tag 之前要推）：
   - engine-txt：`main` 和 tag `v0.4.0`（`v0.3.2`、`v0.3.3` 没推的话一起）；
   - engine-web：`main`；
   - Pith：`main`。
2. **说「进入下一期」**开第 5 期（文件夹和导入文献库）。
3. **删掉这一轮的工作区**（不急，Pith 的提交都在 main 上了；里面的 `target/` 有十几 GB）：

   ```bash
   cd ~/Documents/GitHub/pith && git worktree remove ../pith-1.3.0
   ```

4. **资料**（第 5 期用得上，第 7 期一定要）：在 Finder 里把一个真文件夹**复制**到 `local/import-1.3.0/`（别直接指原文件夹）：最好混着 PDF、Word、txt、Markdown、EPUB、截图；有字幕、浏览器「存储为…」（格式选「网页源码」）存下的知网页也放进去。
5. **钥匙串**：重装正式版以后第一次用密钥会问，输登录密码点「始终允许」。Google 的密钥介意的话去 AI Studio 换一把（1.2.0 第 7 期的一次调试输出露在了本机会话记录里），再在 设置 › 模型与费用 里「换」。
6. `ROADMAP.md`「用户验收清单」里 1.2.0-7 那几条；1.1.0 留下的 Anthropic 密钥「换」、Vertex 开 API。

## 已知的、没做的（1.3.0）

- 存进知识库的本机文件和图（`数据目录/kb/files/`）不进整库导出（和网页快照一样）：换电脑恢复以后材料和块都在，「打开原文件」开原来的路径，`txt_*` 读不了、图不显示。
- 网上的图（Markdown 里写网址的、存下的网页里的）种的时候不下载；种网址时整页最多下 24 张。EPUB 只认 `<img>`（SVG 里的 `<image>`、CSS 背景图不收）。
- 方案 `pith` 还没有「图片」的类型图标，先借扫描件的；第 6 期进 Atelier 画、标待批。
- `text.rs` 的注释配对、页码照旧是 Pith 自己的（和引擎的 `note_target`、`page_span` 结果一样），以后改它时再换，不为少几行冒改对齐的险。
- 块的第一段改了、在块开头插了一段：那一块换新编号，以前引用它的编号点不开（不会指到别的字上）。
- Tavily 的钱记在引擎账本里，不分事实调查还是对话、不记是哪段对话：「这段对话花了多少」里没有 Tavily（每次约 $0.008），月合计里有。
- 「出现过的网址」进程里记着：App 重开以后，以前搜到、没取回过的网址要再搜一次才能取。
- 对话里取回的网页的图只认 PNG、JPEG、GIF、WebP；图前面的二十几个字和别的段一样时，引擎会把它记到前面那一段后面。
- 事实调查、概念研究照旧不渲染脚本页（取正文要和旧结果逐字一样），脚本页还是「取文字失败」。

## 已知的、没做的（1.2.0 留下的，1.3.0 不管）

- 引擎 `selectionBox().client` 是选区的外框，跨页时在 WebKit 里会到下一页底；Pith 自己算了最后一行。引擎下一版可以顺手交回最后一行的位置。
- 跨页选字时，PDF 里文字的顺序和看到的不一样的页（知网的页眉页脚、DOI 行），高亮会把夹在中间的那几行也带上（浏览器的选区按文字顺序走，Zotero 一样）。
- 知网论文 ⑩ 以上的圈码脚注取出来是「瑏瑤」这类字：要在 engine-pdf 的取字和查找里一起换，记进引擎下一版（`0043`）。
- 本机识别对差的扫描件错字多（系统 Vision 的上限），要准的页用 Mathpix。
- Gemini 3.8 Flash 这一天两次请求挂着不回（网关一次最多等 30 分钟，界面上能点停）。
- 知识库窗口最窄、面板开着时，「＋ 知识库」在标签那一排的淡出边上（能横着滑出来）。
- 方案 `pith` 的 Sidenote：链接不该在中间断行（Pith 里覆盖了），下次 Atelier 发版顺手改。
- 两栏、表格多的 PDF 页：阅读顺序对，页眉、表题偶尔并进一块，没改。
- 不在 1.2.0：文献库表格没虚拟滚动；输入框下面换的是默认模型；子代理只有「读」一种。

## 下一轮

1. 你说「进入下一期」后做第 5 期「文件夹和导入文献库」（`0044`）：「种进来」加「文件夹…」（先列清单再种、能停、再导一次只更新改过的）；本机 PDF 进知识库；卡片多选「导入文献库」（PDF、网页文献页）；engine-web 打 tag `v0.6.0`。第 3、4 期的 `kb::files::read`、`plant` 一份一份种，文件夹照它们套一层清单和进度。
