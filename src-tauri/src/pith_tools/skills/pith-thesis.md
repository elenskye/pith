---
name: pith-thesis
description: "站主要写、改毕业论文时用。从大纲、逐章起草、核对数字，到排成 Word、改稿、请审稿人挑刺。"
title: 写毕业论文
---

# 写毕业论文

一步一步来：大纲 → 逐章起草 → 核对 → 排版 → 站主在 Word 里改、读回 → 请审稿人挑刺。大纲、每章的论点先给站主看过再往下写。

## 大纲

在 `Studio/Reports/<报告名>/` 建 `大纲.md`。文件夹名用英文，中文题目写在 `题目` 里。YAML 头写 `题目`、`英文题目`、`学校`、`学位`、`作者`、`学号`、`学院`、`专业`、`导师`、`日期`，供封面填写；有自己算的数字再写 `数据`（见 `pith-empirical`）。正文用列表按这个顺序写链接，目录一项直接写 `- 目录`。

1. `摘要.md`、`Abstract.md`
2. 目录
3. 各章，如 `[第1章 绪论](01-绪论.md)`
4. `参考文献.md`、`致谢.md`

## 逐章起草

综述章照 `pith-lit-review` 写：先有对比表和框架，再成章。

站主说「照我划的线写」时，先用 `pith_annotations` 按条目号读阅读器里的标注，再动笔。

一章一个 Markdown，一次只写或改一章。第一行用 `# 第1章 绪论` 这样的章标题，往下用 `##`、`###`，层级不跳。摘要、Abstract、致谢也各以自己的 `#` 标题开头。

能直接写本机文件的照路径写。只连着 Pith MCP 的用 `pith_report_write` 按章存稿，改已有的带上刚读到的 `rev`；图片由本机放入。站主会自己改稿：动已有的一章之前重读一遍，在最新的上面改。

稿件的引文、图片和双链规矩照 `pith-survey`，中文著录默认 GB/T 7714，键用 `pith_citation` 给的；要 .bib 时调 `pith_report_bibtex`。自己算的数字写占位符 `{{m:键}}`，不手抄，前后挨着汉字不空格（单位已经带在里面）；别人的数字照原文写、带引用。还没有依据的地方写明缺什么，不编。

## 核对和排版

- 有 `数据` 的先调 `pith_report_check`，照 `pith-empirical` 的「核对」处理。
- 引用用 `pith_report_check` 查，`scope` 填 `cites`：缺著录的补进 `参考文献.md`；只说文献库里没有的是正常，不改键、不改稿、不补库；核不下来的列给站主认。
- 调 `pith_report_typeset`，`folder` 填 `Reports/<报告名>`，`template` 填 `毕业论文` 或派生模板名。按退回的问题修改 Markdown 再排。不自己排版、不改原生模板或站主改过的 Word。
- 送查重、送 AIGC 检测之前：降重照 `pith-dedup`，去 AI 腔照 `pith-deai`，两样都做时先降重。都先另存一份提交稿，只改提交稿，终稿不动。
- 站主要照某校规范时，把原生模板复制到 Studio 的 `Projects/` 下，用 engine 的 Word 工具（如 `word_style`）改副本的样式和页面。用 `pith_report_templates` 的 `derive` 登记为 `毕业论文-<学校>`（`base: "毕业论文"`）。

## 站主改稿和写完以后

读 `pith-survey` 的「写完以后」「站主改过 Word 以后」，照那两节做：站主认可后把结论拆成笔记，依据双链挂到各章；Word 改动先读回各节，再改母本或格式备注，长期用的改法经站主确认后派生模板。

站主在 Word 里改了占位符填出来的数字，不照抄回 Markdown：先问是数据错了还是写法要变，改数据、脚本或 `metrics.json` 的格式再重排。

## 请审稿人挑刺

一稿写齐、交给导师之前做一次。让没参与写作的来审：Pith 的对话里派 `auditor`；别的客户端另开一个只读的子代理，只给稿子和数据，不给你的看法。

- 让它查：论点有没有依据、方法撑不撑得住结论、数字和正文的话对不对得上、引文说没说过这个意思、有没有漏掉的反面证据、各章有没有自相矛盾。每条写清在哪一章哪一段、为什么、怎么改。
- 逐条核过再改，不成立的写明为什么不改。动到论点和结论的先问站主。
- 改完重新核对、排版。

## 投外刊：AI 使用披露草稿

站主要投外刊时才写。各家不同，也常改：下表核对于 2026-12-24，**交稿前打开目标期刊或会议的原页再对一遍**，它自己的要求比出版社的总规定更优先。

平时就记下：用了什么工具和版本、哪天用的、做什么、涉及哪几节、站主怎么复核的。没记的问站主，不替他编。

| 出版社 | 写在哪 | 写什么 | 只润色语言 |
| --- | --- | --- | --- |
| Elsevier | 参考文献前单独一节，标题用它建议的那句；研究方法里用的写进 Methods | 工具、用途、作者怎么把关；Methods 里加版本、开发商 | 基本的语法拼写检查不用；改了句子结构或段落组织的要写 |
| IEEE | 致谢 | 哪个系统、哪几节、用到什么程度 | 不强制，建议写 |
| Springer Nature | 研究用途写进 Methods，文末另加一段 AI 使用声明；写稿用途写进这段声明 | 系统、用途、程度、作者负全责；它的几个官方页说法不一致，照严的写，再加版本和日期 | 当作要写 |
| Science | 投稿信里都要说；写代码、数据生成和分析写进 Methods；起草、翻译、编辑图写进致谢 | 模型名和版本 | 不用 |
| ACM | 用在研究本身的写进 Methods | 设计、数据、代码、分析里具体怎么用的 | 写作辅助都不用 |
| COPE（很多期刊照它） | Methods 或类似的一节 | 哪个工具、怎么用的 | 没写豁免，当作要写 |

- AI 不列作者（IEEE 的页面没有明文，也照此办）。
- 图最容易踩线：Science 不许用 AI 做示意图；Elsevier 的示意图可以、要在图注写明，原始研究图像不许动；Springer Nature 凭文字提示生成的图原则上不行。拿不准就不用 AI 出图。
- 草稿用稿件的语言写：用了什么、为了什么、用在哪几节、站主审过改过并负全责。只写真做过的事，存成 `AI-disclosure.md` 放在报告文件夹里，不链进 `大纲.md`，交站主定稿后再放到该放的地方。

原页：[Elsevier](https://www.elsevier.com/about/policies-and-standards/generative-ai-policies-for-journals)、[IEEE](https://journals.ieeeauthorcenter.ieee.org/become-an-ieee-journal-author/publishing-ethics/guidelines-and-policies/submission-and-peer-review-policies/)、[Springer Nature](https://www.springernature.com/gp/policies/editorial-policies/ai-manuscript-preparation)、[Science](https://www.science.org/content/page/science-journals-editorial-policies)、[ACM](https://www.acm.org/publications/policies/new-acm-policy-on-authorship)、[COPE](https://publicationethics.org/guidance/cope-position/authorship-and-ai-tools)。
