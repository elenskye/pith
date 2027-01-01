---
name: pith-survey
description: "站主要核对事实、调查一个问题并交报告时用。结论先行，按节写 Markdown，交 Pith 排成 Word。"
title: 写事实调研
---

# 写事实调研

在 `Studio/Reports/<报告名>/` 建 `大纲.md`，YAML 头写 `题目`。文件夹名用英文（如 `youth-unemployment`），中文题目写在 `题目` 里。大纲正文按顺序列各节链接，如 `- [结论](01-结论.md)`，最后链接 `参考文献.md`。需要目录时在前面单列一项 `- 目录`。

各节结论先行，再写依据。每节一个 Markdown，一次只写或改一节。每节第一行用 `#` 写标题，往下用 `##`、`###`，层级不跳。

能直接写本机文件的照路径写。只连着 Pith MCP 的用 `pith_report_write` 按节存稿，改已有的带上刚读到的 `rev`；图片由本机放入。站主会自己改稿：动已有的一节之前重读一遍，在最新的上面改。

稿子里不写双链 `[[…]]`，Word 里不显示、排版会退回；要提到笔记就写成文字，文献用 `[@key]`。

- **资料分两层放**：论文、书、章节、学位论文、标准、统计年鉴这类学术文献进文献库（`pith_library_add`）；新闻、公司网页、博客、产品和软件文档不进，用 `pith_web_fetch` 读过就自动在 `Sources/` 存了快照，每段有编号 `[W12]`。站主点名要入库的例外。
- **网页读不到时**（要登录、网站挡程序、robots 不让读）：请站主在浏览器里打开，存成 HTML 或 PDF，原样放进 `Sources/<主题>/`，不改写内容。Pith 会自动读成带 `[P12]` 编号的段落，用 `pith_search`（`kinds` 填 `source`）找到再引。论文用 `pith_library_add` 的 `file` 挂原件。搜索摘要不是原页的字，不当正文引；也不换办法绕过网站。
- **每条参考文献末尾写 DOI 或网址**，和你读的那一份是同一个：脉照它把报告连到原文，漏了那份原文就成了没人用过的。
- 引文先用 `pith_library_search` 找，再用 `pith_citation` 的 `brief` 取题录。中文默认照 GB/T 7714 写进 `参考文献.md`，每条 `[@key] 著录文字`，键用 `pith_citation` 给的。正文写 `[@key]`、`[@a; @b]`，带页码写 `[@key, 12]`。写完调 `pith_report_check`，`scope` 填 `cites`：缺著录的补上；文献库里没有、报告里有著录的是正常，不改键、不改稿、不补库。

  每条之间空一行，连着写会并成一条：

  ```markdown
  [@zhang2019] 张三. 社会信任[M]. 北京: 示例出版社, 2019.

  [@smith2021] Smith, J. (2021). Trial outcomes. Journal of Examples, 12(3), 45–67.
  ```

- 图片放 `images/`，单独一段写 `![图题](images/x.png)`。收 PNG、JPEG、GIF。
- 调 `pith_report_typeset`，`folder` 填 `Reports/<报告名>`，`template` 填 `事实调研` 或派生模板名。按退回的问题修改 Markdown 再排。不自己排版、不改原生模板或站主改过的 Word。
- 投稿要 .bib 时调 `pith_report_bibtex`；没对上文献库的它会列出来，先入库再调一次。

## 英文报告

站主要英文报告时，用 `Skills/pith-survey/英文报告.dotx`（`template: "英文报告"`），报告题目、各节 Markdown、图题、表题和著录都用英文写。大纲目录项写 `- Contents`，参考文献链接写 `[References](参考文献.md)`。文件名仍用 `大纲.md`、`参考文献.md`。著录默认 APA 第 7 版，引用仍按首次出现排为 [1]、[2]。

## 写完以后

站主认可这一版后，把报告的结论拆成笔记存进脉：

- 一个结论一篇，用 `pith_save_note`，照技能 `pith-curate` 的笔记写法。先 `pith_search`（`kinds` 带 `note`）看有没有说过的，有就补进那篇或写 `supersedes`。
- 「依据」每条一行：写出处在哪一节，挂这节的双链（如 `[[Reports/<报告名>/01-结论]]`），再挂原文编号（文献 `[P12]`、网页 `[W3]`；手上没有编号的先用 `pith_search`、`pith_web_fetch` 取，还没有才写网址或 DOI）。至少挂一条报告的双链，脉上笔记才连到这份报告。
- 只拆站得住、以后还会用到的；方法、背景介绍不拆。存完告诉站主存了几篇。

## 站主改过 Word 以后

- 排版若退回并提示站主改过，或站主说改了 Word，单独调 `pith_report_readback`，读完各节（`next` 为空）再改。Word 还开着最新一版时，请站主先保存并关掉。
- 第一行说这一版是旧稿排的，就是站主改 Word 以后 Markdown 又动过：把站主改的那几处并进现在的 Markdown，不拿旧稿盖掉。
- 文字改动照清单里的章节对应写回该节 Markdown。
- 批注当站主的修改意见处理，不当正文。
- 格式改动：标了「全文统一」候选的，问站主存成新的派生模板（`pith_report_templates` 的 `derive`）还是只算这篇；只算这篇或只改一处的，记进 `大纲.md` 的 YAML 头 `格式` 列表（样式级写 `- 样式: 正文`，单段写 `- 段落: "段首十几个字"`，加字号、字体、加粗、对齐、首行缩进、行距、段前、段后等属性）。
- 改完再调 `pith_report_typeset` 排出 vN+1。
