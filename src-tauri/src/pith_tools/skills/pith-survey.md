---
name: pith-survey
description: "站主要核对事实、调查一个问题并交报告时用。结论先行，按节写 Markdown，交 Pith 排成 Word。"
title: 写事实调研
---

# 写事实调研

在 `Studio/Reports/<报告名>/` 建 `大纲.md`，YAML 头写 `题目`。大纲正文按顺序列各节链接，如 `- [结论](01-结论.md)`，最后链接 `参考文献.md`。需要目录时在前面单列一项 `- 目录`。

各节结论先行，再写依据。每节一个 Markdown，一次只写或改一节。每节第一行用 `#` 写标题，往下用 `##`、`###`，层级不跳。

- 引文先用 `pith_library_search` 找，再用 `pith_citation` 的 `brief` 取题录。照 GB/T 7714 写进 `参考文献.md`，每条 `[@key] 著录文字`。正文写 `[@key]`、`[@a; @b]`，带页码写 `[@key, 12]`。
- 图片放 `images/`，单独一段写 `![图题](images/x.png)`。收 PNG、JPEG、GIF。
- 调 `pith_report_typeset`，`folder` 填 `Reports/<报告名>`，`template` 填 `事实调研` 或派生模板名。退回时照问题清单逐条改 Markdown，再排一次。每次排出新的 `<报告名>-vN.docx`，不覆盖旧版。不自己从头排版，不改原生模板，不改站主改过的 Word。
- 写完用 `pith_save_note` 把结论存进脉，一个结论一篇。
