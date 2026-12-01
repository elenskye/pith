# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态，历史看 git。

## 现在：1.3.1 做完（2026-12-01），正式版还是 1.3.0（等 engine-pdf 推了再装）；1.4.0 计划拟好，等你说开工第 1 期

### 1.4.0 计划（2026-12-01，只拟计划、没写代码）

- 你让拟 1.4.0，加了两条：学 Peck、Pomelo 的 Agent（尤其 ASK 卡，完全照 Claude Code）；插件库要清晰美观、做成两家的标杆。先派两个只读子代理把 Peck、Pomelo 的 ASK、各种卡片、插件库、流程图看了一遍，再分四轮用提问问你。
- **你定的**（全在 `docs/decisions/0047`）：只做 Pith、另在 Atelier 写插件库的样式说明；ASK 卡完全照 Claude Code、占住输入框；还借任务清单、上下文压缩、重答留旧版本、等你时通知、花钱用 ASK 卡问、`@` 引用以前的对话；`/调查` 每次先用 ASK 卡问你至少三个问题、留可信度和官方统计降权、留三种导出；技能能在对话里让 Pith 拟、在库里自己写；三件全放 1.4.0；插件库分插件 / 技能两类、设置里一页、卡片墙 + 点开小窗、图标都手画（你的技能从一套里挑）、流程图只在小窗里照真实做法画、开关是「启用」「Pith 自己决定用」。
- **我定的**：改文献库的确认卡（你选了要）放进 1.8.0，和「知识体系改动给你看」、记忆卡是同一种卡；八期（你看到的是「约 7 期」，借的四件单独成了一期）。
- 改了：新 `docs/decisions/0047-v1.4.0-plan.md`；`ROADMAP.md`（现在、1.4.0 和 1.8.0 两行）；`docs/requirements.md`（设置、插件库、ASK 卡、事实调查）；`docs/decisions/README.md`；`0034`、`0035` 的状态行指到 `0047`。
- 测试：只改文档，没跑 `pnpm check`。

### 1.3.1（engine-pdf 的会话做的）

engine-pdf 的会话来改的（`CLAUDE.md` 规则 10，站主 12-01 让引擎修好后直接改钉三家）。1.3.0 的经过看 `docs/decisions/0044`、`0046` 和 git。

### 1.3.1 engine-pdf 改钉 v1.0.2

- **问题**（`0046`「看到的、没改的」）：Notion 导出的 PDF（验收里两篇纽约时报）在 PDFKit 里碎成一两个字一行（「t / he Trump administrat / ion」），块跟着碎、按词检索差。查下来只有 PDFKit 碎，PDFium 同一页的字是整行的。
- **引擎 v1.0.2**：认出碎行（有字的行至少 20 行、一两个字的碎片行占 30% 以上、平均每行不到 10 个字），开着 `pdfium` 就换成 PDFium 的整行（Pith 开着，所以是 `Text`、不用识别）；换不了的当扫描页（`NoText(Fragmented)`，Pith 照扫描页识别）。详见引擎的 `CHANGELOG.md`「v1.0.2」。
- **Pith 这边**：
  - `src-tauri/Cargo.toml` 的 engine-pdf 还写 `v1.0.1`，根目录 `Cargo.toml` 加了 `[patch]` 指本机的 engine-pdf（v1.0.2 没推）；`Cargo.lock` 跟着换。
  - **以前读碎的重读一次**：`pdf::store::reread_fragmented`、`pdf::index::reread_once`：后台读字启动时，把 v1.0.2 以前读完、存下的文字页碎了的 PDF（用引擎新公开的 `engine_pdf::fragmented` 认）标回「读了一半」从第 1 页重读，读完照常重切知识库的块、补向量；别的文件不动；做过一次记在设置 `pdf.index.reread_fragmented`，以后不再翻。
  - 测试：`pdf::tests` 加了引擎的碎行样本读出原样 24 行、旧版存碎的标回重读后是整行且搜得到整句（不碎的不重读、只做一次）、默认忽略的 `real_notion_pdfs`（两份真文件每页整行、碎片 0%）。
  - 版本 1.3.1（三处）；`ROADMAP.md`「做完的」、`docs/architecture.md`（种本机 PDF 那节）各一行。
- **没做的**：正式版没装（规则 10：钉的 tag 要先推上 GitHub）；阅读器的 Web 套件还是 `v1.0.1` 那份（引擎 `web/` 在两个 tag 之间一个字没变），推了以后和 `Cargo.toml` 一起换。

### 测试

- `pnpm check` 全过（各 crate 的 Rust 测试共 631 个过、40 个默认忽略，加前端、Word 加载项）。
- 顺手修的测试：`research::tests::whole_investigation…` 把月份写死成「2026-11」，Tavily 那几行记在 engine-web 的账本里、用真时间，过了 11 月就对不上；改成按账本里出现的每个月合计。
- 默认忽略的 `real_notion_pdfs` 跑过：两份 Notion 新闻 7 页都是整行的文字页、碎片 0%，第一份切成 9 块。

### 提交

- Pith：`v1.3.1: pin engine-pdf v1.0.2, reread fragmented pdfs`（这一笔连本文件）。
- engine-pdf：`f31674d v1.0.2: detect fragmented text layers`，tag `v1.0.2`。同一轮 Pomelo 1.2.3、Peck 1.4.2 也改钉了（各自的 `HANDOFF.md`）。

## 等你

1. **推送**：先推 engine-pdf `main` 和 tag `v1.0.2`，再推 Pith `main`（还有上一轮的 Atelier `main` 和 tag `pith-v1.5.0`，推过就不用管）。
2. **推了 engine-pdf 以后**说一声，我来：`src-tauri/Cargo.toml` 改钉 `v1.0.2`、拿掉根目录的 `[patch]`、`bash scripts/engine-web.sh --sync v1.0.2`、`pnpm check`，再 `pnpm app:install` 装 1.3.1。装好第一次启动，后台读字会把以前读碎的 PDF 重读一遍（只碰碎的那几份）。
3. **钥匙串**：正式版重装后第一次用密钥会问，输登录密码点「始终允许」。
4. `ROADMAP.md`「用户验收清单」：1.3.0-7 那四条（种一个文件夹、截图和 EPUB 字幕 Word、本机 PDF 导入文献库、存下的知网页——这条要你在浏览器里过了验证再存）；还有以前留下的几条。
5. **1.4.0**：计划在 `0047`，你说「开工第 1 期」就开（第 1 期是 ASK 卡）。第 4 期要你看 Atelier 画的插件图标、点头了才同步。

## 已知的、没做的

- **引擎下一版**：知网 ⑩ 以上的圈码脚注（「瑏瑤」）；`selectionBox().client` 交回最后一行的位置。
- 存进知识库的本机文件和图（`数据目录/kb/files/`）不进整库导出：换电脑恢复以后「打开原文件」开原来的路径，`txt_*` 读不了、图不显示。
- 本机 PDF 在阅读器里不存读到哪；导入文献库以后原文件又改了，文献库里那份不换。
- 文件夹里每本 EPUB 各做一份「导入前」备份（只留最近 3 份）；「改过没有」按大小和修改时间看；一次最多 5000 份、16 层。
- 网上的图（Markdown 里写网址的、存下的网页里的）种的时候不下载；种网址时整页最多 24 张；EPUB 只认 `<img>`。
- 网页文献页和本机 PDF 是同一篇、都没有 DOI 时，文献库里是两条（「可能重复」会列）。PubMed 这类挡脚本的站拿不到文献信息。
- 块的第一段改了、在开头插了一段：那一块换新编号，以前引用它的编号点不开。
- Tavily 的钱记在引擎账本里：「这段对话花了多少」里没有（每次约 $0.008），月合计里有。
- 「出现过的网址」进程里记着：App 重开以后，以前搜到、没取回过的网址要再搜一次。
- 事实调查、概念研究照旧不渲染脚本页（取正文要和旧结果逐字一样）。
- 本机识别对差的扫描件错字多（系统 Vision 的上限），要准的页用 Mathpix；Gemini 3.8 Flash 不稳（挂着不回、503）。
- 跨页选字时文字顺序和看到的不一样的页（知网页眉页脚），高亮会带上夹在中间的几行。
- 不在 1.3.0：文献库表格没虚拟滚动；输入框下面换的是默认模型；子代理只有「读」一种。

## 下一轮

1. 你说开工：1.4.0 第 1 期 ASK 卡（`0047`「ASK 卡」「八期」）。开头版本号改 1.4.0；engine-pdf v1.0.2 推了就顺手改钉、拿掉 `[patch]`。Peck、Pomelo 的 ASK 怎么做的看 `0047`「从两家看到的」（Pomelo `src-tauri/src/youzi/ask.rs`、Peck `src-tauri/src/harness/loop.rs` 的 `ask_user`）。
2. 推了 engine-pdf 以后：照「等你」第 2 条换回钉 tag、装 1.3.1。
