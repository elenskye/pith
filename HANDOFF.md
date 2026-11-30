# HANDOFF — 交接记录

> 规则：每轮开发结束必须更新本文件（`CLAUDE.md` 规则 1）。只写当前状态，历史看 git。

## 现在：1.3.0 计划定了（2026-11-30），等你说开工第 1 期；正式版是 1.2.0

你这一轮让拟 1.3.0 的计划（Pith 接 engine-web v0.6.0、engine-txt v0.4.0），决策点用提问问你。计划在 `docs/decisions/0044`，`ROADMAP.md` 有七期的表。没写代码。

### 你定的（2026-11-30 提问，记进 `0044`）

- `0034` 定的之外，**EPUB、存下的网页（.html）和 RTF、字幕都收**；概念研究读 EPUB 的老代码一起换成 engine-txt 的。
- 文件夹**一次性导入**，再导一次更新同一份。
- 文件夹里的 PDF、Word **只进知识库**；知识库里单选多选 PDF「导入文献库」。网页文献页也一样，手动导入。
- engine-web **全换**：对话、事实调查、概念研究的下载、取正文、Tavily、Claude 抓取后备都换，删 Pith 自己的。
- **不做 Flomo、Obsidian 专门的导入**（Markdown 照常收）。
- **知识库收图片**：图片文件、材料里带的图（网页、EPUB、Markdown）；**本机识别图里的字**，不让模型写描述。

### 我定的（要点，全文在 `0044`「我定的」）

- 导入的文件按 SHA-256 存一份进 Pith，原文件不动；新种类「图片」（第十一种）。
- 块和位置用引擎的，块记引擎的稳定编号；再导、重抓时按编号对回，引用编号不变。旧材料照旧切法。
- Word 先用 Pith 的 docx-engine 读（以后 engine-word 整块换）。
- 图片识别字用 engine-pdf 现成的公开接口（拼成一页 PDF 再识别），不改引擎、不先开 engine-image。
- 模型的「联网」一组换成引擎的工具，新开「文件」一组（engine-txt 的四个，只放行知识库里的本机文件）；Tavily 记进引擎账本，用量圈照算。
- 引擎要补的：engine-txt 切块、注释配对、页码跨度、书号、EPUB 的图（第 4 期收尾 tag `v0.4.0`，不做 Obsidian 写法）；engine-web 认出存下的网页原来的网址（第 5 期收尾 tag `v0.6.0`）。
- engine-pdf `v1.0.0`（Peck 那边发的，还没推）推上去后顺手改钉。

### 改的文件

- Pith：新 `docs/decisions/0044-v1.3.0-plan.md`；改 `ROADMAP.md`（现在、1.3.0 那一行和七期的表、引擎那一条）、`docs/requirements.md`（engine-txt 不等那句去掉，加「进知识库的路」）、`docs/decisions/0034`（状态、1.3.0 那一行、「engine-txt 不等」那条，engine-txt 计划里说的三处都改了）、`docs/decisions/README.md`、本文件。
- engine-txt：`ROADMAP.md`（v0.4.0 照站主定的改，指 Pith `0044`）、`HANDOFF.md`。
- engine-web：`ROADMAP.md`（v0.6.0 加站主定的和引擎要补的）、`HANDOFF.md`。

### 测试

- 只改了文档。`pnpm check` 全过（提交前跑的：Rust 605 个 + 前端、Word 加载项）。引擎两边只改了文档，没跑 `check.sh`；`./scripts/clean.sh --round` 两边都没有要清的。

### 提交

- Pith（1 笔）：`v1.3.0: plan`（`0044` 和几份计划文档）。
- engine-txt（1 笔）：`9115983 v0.4.0: plan with pith 1.3.0`。
- engine-web（1 笔）：`a377f92 v0.6.0: plan with pith 1.3.0`。

## 等你

1. **推送**：Pith、engine-txt、engine-web 的 `main`（这一轮各一笔计划，先后不要紧）。
2. **说开工**：说「开工 1.3.0 第 1 期」（或改计划里哪里）。
3. **资料**（第 3 期起用得上，第 7 期一定要）：在 Finder 里把一个真文件夹**复制**到 `local/import-1.3.0/`（别直接指原文件夹）：最好混着 PDF、Word、txt、Markdown、EPUB、截图；有字幕、浏览器「存储为…」（格式选「网页源码」）存下的知网页也放进去。
4. **钥匙串**：重装正式版以后第一次用密钥会问，输登录密码点「始终允许」。Google 的密钥介意的话去 AI Studio 换一把（1.2.0 第 7 期的一次调试输出露在了本机会话记录里），再在 设置 › 模型与费用 里「换」。
5. `ROADMAP.md`「用户验收清单」里 1.2.0-7 那几条；1.1.0 留下的 Anthropic 密钥「换」、Vertex 开 API。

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

1. 你说开工后做 1.3.0 第 1 期「换底层」（`0044`）：版本号改 1.3.0（三处）；钉 engine-web `v0.5.0`（`render`）、engine-txt `v0.3.3`；先读两个引擎的 `CLAUDE.md`、`docs/toolkit.md`、`CHANGELOG.md`，`git status` 有别人的改动不动。
