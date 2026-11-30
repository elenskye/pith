# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态，历史看 git。

## 现在：1.3.0 第 1、2 期做完（2026-11-30），等你说「进入下一期」开第 3 期；正式版是 1.2.1

你这一轮让做第 1、2 期（engine-pdf 先不改钉，等 Peck 那边）。计划在 `docs/decisions/0044`，两期做的时候定的也记在那里（「第 1 期 / 第 2 期做的时候定的」）。这一轮没有要你拍板的事，没出提问。

### 插进来的 1.2.1：engine-pdf 改钉 v1.0.0（2026-11-30，`0045`）

engine-pdf 跟着 Peck 1.4.0 发了 `v1.0.0`（完全体）。你定做成 1.2.1 补丁：从 1.2.0 最后一笔开分支 `1.2.1`，改钉、`pnpm check`、真实副本回归、装了正式版 1.2.1，再合回 main（合并那一笔）。Pith 的代码一行没改（引擎只多了转格式重试，Pith 不转格式）；Web 套件编出来和 v0.10.0 一字不差。main 上 engine-core 并成一份 `v0.5.0`（以前 engine-pdf 带 0.4.1）。引擎清单 v0.9.0 那条的代验见「等你」。

### 第 1 期 换底层

- 版本号 1.3.0（三处）。钉 engine-web `v0.5.0`（开 `render`）、engine-txt `v0.3.3`；`Cargo.lock` 跟着升了 regex、ureq、url 的补丁号（引擎要的最低版本）。
- 新 `net.rs`：engine-web 的设置（UA、整个 App 一份每站 1.5 s 的间隔、对话用的缓存）、模拟模式的合成网页、Pith 的停止标记和引擎的 `Cancel` 两头接、引擎的错误换成中文的一句、engine-web 的账本。
- 事实调查、概念研究的下载（`research/download.rs`）：抓取交给引擎，Pith 自己的 HTTP、跳转、内网、限速删了；快照、本机文件、Claude 抓取后备照旧在 Pith。网页取正文（`research/content.rs`）交给引擎的 `full` 模式，纯文本和 CSV 的编码交给 engine-txt；`scraper` 删了，`encoding_rs` 只留在测试里。
- Tavily（`research/tavily.rs`）走引擎的 `web_search` 工具：报价、花钱的规矩、记账都在引擎；Pith 的用量圈和月上限把引擎账本里 Pith 的几行算进来，明细里叫「Tavily 搜索」。
- 排版的规范文件（txt、Markdown）的编码交给 engine-txt。
- **逐字比**：243 份网页（引擎 `local/pages/` 的真实页、合成页）新旧取正文：232 份一字不差，11 份不同都是修好了的（3 份没声明编码的乱码、4 份网站给的 Markdown 以前挤成一行、4 篇公众号以前只取到「不喜欢」）。标题去掉了站名。

### 第 2 期 对话里的联网

- **engine-web 补了 `Web::app_article`**（在引擎仓库，v0.6.0 的第一样，没打 tag）：打开后 `web_fetch` 另交整篇的分段和原件，给模型的字不变、默认关（Pomelo、Peck 不受影响）。Pith 用 `[patch]` 指本机的引擎（根目录 `Cargo.toml`），第 7 期装正式版前改钉推上去的 tag。
- 对话的 `web_fetch` 调引擎的工具：只取这段对话里出现过的网址（站主的话、搜到的、读过的网页里的；一段对话一份，重开从站主的话和取回过的网页补）、守 robots.txt、App 一份 15 分钟的缓存、脚本页用 WebKit 渲染、文章分页接着抓、本机没取到依次让 Tavily、Claude 取（Claude 写成引擎的后备）。新参数 `fresh`、`render`。
- Pith 存引擎分好的段：migration 0016（`web_blocks.key`、`label`，`web_pages.rendered`、`paper`，新表 `web_images`）。给模型看的照旧是 `[W12]`；`fresh` 重抓以后 `from` 写旧一版的编号，在新的一版里按段落编号接着读。文献页开头多一行「文献：作者 · 刊 · DOI · PDF」。
- 新工具 `web_find`：引擎的找（简繁、全角、按词），命中处写 `[W12]` 和「〈小标题〉第 N 段」。子代理也有。
- 文中的图：存网址、说明、在哪一段后面；模型读到那几段才下载（一次最多 4 张），能看图的模型一起看（太大的用系统 `sips` 缩），页边注里显示图和说明（`rl-file://localhost/web-image/<id>`）。页边注的位置写「网站 · 〈小标题〉第 N 段 · 取于…」。

### 改的文件

- 新：`src-tauri/src/net.rs`、`src-tauri/migrations/0016_web_engine.sql`
- Rust：`research/{download,content,tavily,anthropic,tests}.rs`、`concept/tests.rs`、`agent/{usage,extract}.rs`、`gateway/commands.rs`、`web/{mod,store,tests}.rs`、`harness/{tools,prompt,tests}.rs`、`chat/{run,acceptance,tests}.rs`、`kb/cite.rs`、`pdf/tests.rs`、`protocol.rs`、`db.rs`、`lib.rs`、`Cargo.toml`（两处）、`Cargo.lock`
- 前端：`src/shared/ipc.ts`（`ChatCite.images`、`webImageUrl`）、`src/chat/Reply.tsx`（页边注里的图）、`src/styles/app.css`、`src/dev/{mockIpc,mockChat}.ts`
- 文档：`decisions/0044`、`docs/{architecture,schema,testing}.md`、`THIRD_PARTY.md`、`ROADMAP.md`、本文件
- package.json、tauri.conf.json（版本号）
- engine-web：`src/tools/{mod,fetch,extract}.rs`、`tests/tools_net.rs`、`CHANGELOG.md`、`docs/toolkit.md`

### 测试

- `pnpm check` 全过（最后一笔提交前）：Rust `pith` 611 个 + 别的 crate，前端、Word 加载项全过。
- engine-web `./scripts/check.sh` 全过（三种配置，加了 `app_article` 的测试）。
- 新测试：抓取走引擎（跳转、内网、大小、间隔、停）、GBK / Big5 / UTF-16 的文本和 CSV、Tavily 的账在引擎账本里 Pith 读得到、存块带编号和位置、只取出现过的网址、重抓对回同一段、`web_find` 带编号、文中的图（下载、页边注、给模型、协议）、取回的 PDF、表的个数。
- 真的联网（不花钱）：`cargo test -p pith --lib real_pages -- --ignored --nocapture` 过了：维基百科 449 段、读到的那段旁边下了 4 张图、`web_find` 带 `[W]` 和〈History › Founding〉；crates.io 渲染后有正文；没出现过的网址给的是「先用 web_search 搜到它，或请用户把网址贴给你」。
- 浏览器预览（`?mock`）：页边注里的位置、图和说明，暗色下看过。
- 没跑：真模型、真 Tavily（第 7 期验收）；开发版 App 里点（第 6 期）。

### 提交

- Pith（3 笔）：`f7e48b8` 第 1 期；第 2 期一笔；HANDOFF 一笔（见本轮汇报）。
- engine-web（1 笔）：`a70d2fe v0.6.0: whole article and original for apps that keep pages`（没打 tag）。

## 等你

1. **推送**：Pith、engine-web 的 `main`（先后不要紧：Pith 现在指本机的 engine-web，不靠 GitHub 上的）。
2. **说「进入下一期」**开第 3 期（网址和文本文件进知识库）。
3. **资料**（第 3 期起用得上，第 7 期一定要）：在 Finder 里把一个真文件夹**复制**到 `local/import-1.3.0/`（别直接指原文件夹）：最好混着 PDF、Word、txt、Markdown、EPUB、截图；有字幕、浏览器「存储为…」（格式选「网页源码」）存下的知网页也放进去。
4. **整屏控制**：engine-pdf 清单 v0.9.0 那条（扫描论文的引用点回阅读器同一页）要在正式版 1.2.1 的真窗口里点；Pith 的窗口后台截不到图、弹出层后台点不中，要你点一次「允许整屏控制」。
5. **钥匙串**：重装正式版以后第一次用密钥会问，输登录密码点「始终允许」。Google 的密钥介意的话去 AI Studio 换一把（1.2.0 第 7 期的一次调试输出露在了本机会话记录里），再在 设置 › 模型与费用 里「换」。
6. `ROADMAP.md`「用户验收清单」里 1.2.0-7 那几条；1.1.0 留下的 Anthropic 密钥「换」、Vertex 开 API。

## 已知的、没做的（1.3.0 第 1、2 期）

- Tavily 的钱记在引擎账本里，不分事实调查还是对话、不记是哪段对话：「这段对话花了多少」里没有 Tavily（每次约 $0.008），月合计里有。
- 「出现过的网址」进程里记着：App 重开以后，以前搜到、没取回过的网址要再搜一次才能取。
- 列表页（新闻列表、搜索结果页）引擎不合并下一页；Pith 给模型的字里没写「这是列表页」（引擎的提示行被 Pith 自己的写法换掉了），下一期顺手补。
- 图只认 PNG、JPEG、GIF、WebP（SVG、AVIF 不下）；图前面的二十几个字和别的段一样时，引擎会把它记到前面那一段后面（引擎按字找位置）。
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

1. 你说「进入下一期」后做第 3 期「网址和文本文件进知识库」（`0044`）：知识库「种进来」加「网址…」「文件…」；engine-txt 补切块（在引擎仓库，照它的 `CLAUDE.md`）；engine-web 补认出存下的网页原来的网址；「文件」一组工具给模型。顺手补「这是列表页」那一句。
