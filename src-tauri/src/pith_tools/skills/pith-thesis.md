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

能直接写本机文件的照路径写。只连着 Pith MCP 的用 `pith_report_write`：`folder` 填 `Reports/<报告名>`，`file` 填文件名（`大纲.md`、`参考文献.md` 或这一章），一次写一份；图片只能放本机文件。

稿子里不写双链 `[[…]]`，Word 里不显示、排版会退回；要提到笔记就写成文字，文献用 `[@key]`。

- 引文先用 `pith_library_search` 找，再用 `pith_citation` 的 `brief` 取题录。照 GB/T 7714 写进 `参考文献.md`，每条 `[@key] 著录文字`。正文写 `[@key]`、`[@a; @b]`，带页码写 `[@key, 12]`。
- 图片放 `images/`，单独一段写 `![图题](images/x.png)`。收 PNG、JPEG、GIF。
- 调 `pith_report_typeset`，`folder` 填 `Reports/<报告名>`，`template` 填 `毕业论文` 或派生模板名。退回时照问题清单逐条改 Markdown，再排一次。每次排出新的 `<报告名>-vN.docx`，不覆盖旧版。不自己从头排版，不改原生模板，不改站主改过的 Word。
- 站主要照某校规范时，把原生模板复制到 Studio 的 `Projects/` 下，用 engine 的 Word 工具（如 `word_style`）改副本的样式和页面。用 `pith_report_templates` 的 `derive` 登记为 `毕业论文-<学校>`，`source` 传副本相对 Studio 的路径。用这个工具的 `list` 看哪些派生已过期。

## 写完以后

站主认可这一版后，把报告的结论拆成笔记存进脉：

- 一个结论一篇，用 `pith_save_note`，照技能 `pith-curate` 的笔记写法。先 `pith_search`（`kinds` 带 `note`）看有没有说过的，有就补进那篇或写 `supersedes`。
- 「依据」每条一行：写出处在哪一章，挂这章的双链（如 `[[Reports/<报告名>/01-绪论]]`），再挂原文编号（`[P12]`）。至少挂一条报告的双链，脉上笔记才连到这份报告。
- 只拆站得住、以后还会用到的；方法、背景介绍不拆。存完告诉站主存了几篇。

## 站主改过 Word 以后

- 排版若退回并提示站主改过，或站主说改了 Word，先调 `pith_report_readback` 读回清单。Word 还开着最新一版时，请站主先保存并关掉。
- 文字改动照清单里的章节对应写回该章 Markdown。
- 批注当站主的修改意见处理，不当正文。
- 格式改动：标了「全文统一」候选的，问站主存成新的派生模板（`pith_report_templates` 的 `derive`）还是只算这篇；只算这篇或只改一处的，记进 `大纲.md` 的 YAML 头 `格式` 列表（样式级写 `- 样式: 正文`，单段写 `- 段落: "段首十几个字"`，加字号、字体、加粗、对齐、首行缩进、行距、段前、段后等属性）。
- 改完再调 `pith_report_typeset` 排出 vN+1。
