---
name: pith-thesis
description: "站主要写、改毕业论文时用。按章写 Markdown，交 Pith 用中文学位论文模板排成 Word。"
title: 写毕业论文
---

# 写毕业论文

在 `Studio/Reports/<报告名>/` 建 `大纲.md`。文件夹名用英文，中文题目写在 `题目` 里。YAML 头写 `题目`、`英文题目`、`学校`、`学位`、`作者`、`学号`、`学院`、`专业`、`导师`、`日期`，供封面填写。正文用列表按这个顺序写链接，目录一项直接写 `- 目录`。

1. `摘要.md`、`Abstract.md`
2. 目录
3. 各章，如 `[第1章 绪论](01-绪论.md)`
4. `参考文献.md`、`致谢.md`

一章一个 Markdown，一次只写或改一章。第一行用 `# 第1章 绪论` 这样的章标题，往下用 `##`、`###`，层级不跳。摘要、Abstract、致谢也各以自己的 `#` 标题开头。

能直接写本机文件的照路径写。只连着 Pith MCP 的用 `pith_report_write` 按章存稿；图片由本机放入。

稿件的引文、图片和双链规矩照 `pith-survey`，中文著录默认 GB/T 7714。
- 调 `pith_report_typeset`，`folder` 填 `Reports/<报告名>`，`template` 填 `毕业论文` 或派生模板名。按退回的问题修改 Markdown 再排。不自己排版、不改原生模板或站主改过的 Word。
- 站主要照某校规范时，把原生模板复制到 Studio 的 `Projects/` 下，用 engine 的 Word 工具（如 `word_style`）改副本的样式和页面。用 `pith_report_templates` 的 `derive` 登记为 `毕业论文-<学校>`（`base: "毕业论文"`）。

## 写完以后和改稿

读 `pith-survey` 的「写完以后」「站主改过 Word 以后」，照那两节做：站主认可后把结论拆成笔记，依据双链挂到各章；Word 改动先读回各节，再改母本或格式备注，长期用的改法经站主确认后派生模板。
