---
name: pith-thesis
description: "站主要写、改毕业论文时用。按章写 Markdown，交 Pith 用中文学位论文模板排成 Word。"
title: 写毕业论文
---

# 写毕业论文

在 `Studio/Reports/<报告名>/` 建 `大纲.md`。YAML 头写 `题目`、`英文题目`、`学校`、`学位`、`作者`、`学号`、`学院`、`专业`、`导师`、`日期`，供封面填写。正文用列表按这个顺序写链接，目录一项直接写 `- 目录`。

1. `摘要.md`、`Abstract.md`
2. 目录
3. 各章，如 `[第1章 绪论](01-绪论.md)`
4. `参考文献.md`、`致谢.md`

一章一个 Markdown，一次只写或改一章。第一行用 `# 第1章 绪论` 这样的章标题，往下用 `##`、`###`，层级不跳。摘要、Abstract、致谢也各以自己的 `#` 标题开头。

- 引文先用 `pith_library_search` 找，再用 `pith_citation` 的 `brief` 取题录。照 GB/T 7714 写进 `参考文献.md`，每条 `[@key] 著录文字`。正文写 `[@key]`、`[@a; @b]`，带页码写 `[@key, 12]`。
- 图片放 `images/`，单独一段写 `![图题](images/x.png)`。收 PNG、JPEG、GIF。
- 调 `pith_report_typeset`，`folder` 填 `Reports/<报告名>`，`template` 填 `毕业论文` 或派生模板名。退回时照问题清单逐条改 Markdown，再排一次。每次排出新的 `<报告名>-vN.docx`，不覆盖旧版。不自己从头排版，不改原生模板，不改站主改过的 Word。
- 站主要照某校规范时，把原生模板复制到 Studio 的 `Projects/` 下，用 engine 的 Word 工具（如 `word_style`）改副本的样式和页面。用 `pith_report_templates` 的 `derive` 登记为 `毕业论文-<学校>`，`source` 传副本相对 Studio 的路径。用这个工具的 `list` 看哪些派生已过期。
- 写完用 `pith_save_note` 把结论存进脉，一个结论一篇。
