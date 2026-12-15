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

## 站主改过 Word 以后

- 排版若退回并提示站主改过，或站主说改了 Word，先调 `pith_report_readback` 读回清单。Word 还开着最新一版时，请站主先保存并关掉。
- 文字改动照清单里的章节对应写回该节 Markdown。
- 批注当站主的修改意见处理，不当正文。
- 格式改动：标了「全文统一」候选的，问站主存成新的派生模板（`pith_report_templates` 的 `derive`）还是只算这篇；只算这篇或只改一处的，记进 `大纲.md` 的 YAML 头 `格式` 列表（样式级写 `- 样式: 正文`，单段写 `- 段落: "段首十几个字"`，加字号、字体、加粗、对齐、首行缩进、行距、段前、段后等属性）。
- 改完再调 `pith_report_typeset` 排出 vN+1。
