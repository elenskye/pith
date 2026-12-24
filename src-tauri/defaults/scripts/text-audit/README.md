# text-audit

改稿前：`style` 列出套话、固定句式在哪，`overlap` 列出和别的文件字面重合的地方在哪。送检以后：`report` 读检测报告，`locate` 把标出的片段对回段落，`compare` 比两轮。只给位置和数，不打分，不判断是不是 AI 写的，也不算抄袭率。

## 调法

只读输入；`report`、`locate`、`compare` 带 `--save` 才写，而且只写轮次文件夹里自己那一份。结果是 JSON，写到标准输出；出错时标准错误里一句中文，退出码不是 0。

```bash
cd ~/Documents/Studio/Reports/reading-time
python3 ~/Documents/Studio/Scripts/text-audit/text_audit.py style 01-intro.md 02-methods.md 10-discussion.md
python3 ~/Documents/Studio/Scripts/text-audit/text_audit.py overlap 01-intro.md 02-methods.md 10-discussion.md --against ~/Downloads/papers old-draft.md --min 13
```

稿件收 Markdown、txt 或文件夹，能给几份。查报告就照 `大纲.md` 逐个列各章文件：用 `0*.md` 会漏掉第 10 章以后的；给整个报告文件夹会带进文献对比表、检索记录。文件夹只读它自己里面的 `.md`、`.markdown`、`.txt`，不进子文件夹，跳过隐藏文件、`大纲.md`、`参考文献.md`；`--against` 的文件夹连子文件夹一起读。文件夹里读不了的记进 `skipped`，接着读别的；点名给的读不了就报错。PDF、Word 先转成 txt 或 Markdown。

`style`、`overlap` 共用的规矩：

- 不看：代码、公式、YAML 头、注释、图片、链接地址、`[@key]`、`[12]`、`{{m:…}}`。「参考文献」那一节也跳过，跳过了哪几行写在 `skipped`。
- `line` 是原文件的行号。`paragraph` 是第几段：标题、代码、公式不算段，列表每条、表格、引用块各算一段；txt 一行一段。
- `text` 是原文，标点、标记和换行都在。

### style

| `type` | 报什么 | 不报 |
| --- | --- | --- |
| `cliche` | 词表里的套话，中英文 | |
| `not_but` | 「不是……而是……」这类 | 隔了句号的 |
| `parallel` | 一段里连着 3 句开头相同（中文前 2 字、英文前 2 词），或虚词和逗号排出来的骨架相同；分号也断句 | 列表各条之间 |
| `enumeration` | 一句里顿号超过 5 个，或超过 2 个分句带顿号 | 括号、引号、书名号里的 |
| `lead_colon` | 冒号前是空话，如「需要指出的是：」 | 冒号前有内容的 |
| `long_modifier` | 「的」前面一口气超过 20 个字，或一个分句里超过 3 个「的」；只看中文 | |

引用块、标题、表格不查。报出来的只是值得看一眼的地方，改不改由写的人定。

- `--limit <条>`：每类最多列几条，默认 20；`counts` 里 `total` 是实际有几处，`listed` 是列了几处。
- `--patterns <文件>`：换一份词表。词和门槛都在同目录的 `patterns.json`，照它的样子写，缺一项都会说出来。`regexes` 不分大小写；`breaks` 是量「的」前面有多长时从哪些字断开，加得越多报得越少。

### overlap

比之前先归一：去掉标点和空白，统一全角半角、大小写、简繁，接上行尾断开的英文词。简繁是逐字换的，「软件」和「軟體」这种用词不同的算不同。

- `--min <字>`：中文至少连着几个字才算，默认 13，最小 5。
- `--min-words <词>`：英文和数字按词算，默认 8 个词，最小 4。中英混排按比例加起来，如 7 个字加 4 个词也算够。
- `--limit <条>`：最多列几条，默认 100，先留长的，再按稿件里的先后排。

稿件里反复出现、归一后一模一样的逐字重合（多半是论文自己的术语）并成一条，列第一处，别的写在 `repeats`；只差几个字的不并。`total` 是并完以后一共几条，`listed` 是列了几条。

中间改了几个字的（隔开不超过 6 个字，两边各剩 6 个字以上）连成一处；够不够长看相同的字加起来有多少。跨段的按稿件的段切开。

| 字段 | 是什么 |
| --- | --- |
| `manuscript`、`source` | 稿件和对方的文件、起止行、原文 |
| `chars`、`words` | 相同的汉字数、词数 |
| `similarity` | 只说这一处两边有多像，1 是逐字相同 |
| `verbatim` | 归一以后逐字相同 |
| `differences` | 哪几个字不同，空的是对方多出或少了 |
| `quoted` | 稿件里这一处在引号或引用块里 |
| `also` | 对方别处还有同样这一段的，最多 3 处 |
| `repeats` | 稿件里别的出现处：`total` 是除这一处外还有几处，`places` 列前 20 处的文件、行号、在不在引号里 |

稿件的同一处只报重合最多的那一份；两处可以搭着几个字，一多半已经报过的不再报。改过字的重合，同样的 6 个字在对方出现很多遍时只跟前 8 遍比。

## 读检测报告

```bash
cd ~/Documents/Studio/Reports/reading-time-submission/rounds
python3 ~/Documents/Studio/Scripts/text-audit/text_audit.py report 2026-05-13-cnki-1/report.pdf --round 2026-05-13-cnki-1 --save
python3 ~/Documents/Studio/Scripts/text-audit/text_audit.py locate 2026-05-13-cnki-1/report.json --round 2026-05-13-cnki-1 --save
python3 ~/Documents/Studio/Scripts/text-audit/text_audit.py compare 2026-05-13-cnki-1 2026-05-20-cnki-2 --save
```

轮次文件夹由 `pith_report_round` 建，里面有 `round.json` 和送检版 `sent/`。送检版改过一个字就不收。占位符 `{{m:键}}` 照 `round.json` 的 `filled` 换成送检时的样子再比。`--save` 整份写好才换上去，标准输出只留摘要。

### report

只认两种报告：

- 知网个人查重「全文对照」报告单（PDF，`cnki`）。「简洁」「全文标明引文」那两份不行。读 PDF 要本机有 `engine` 命令。
- 学校 AIGC 系统的 HTML「统计报告」（`fanyu`）。同一次检测的 PDF 不行。

知网的 PDF 左右两栏串着行，要拿送检稿认左栏：给 `--round`，没开过轮次的给 `--draft <稿件…>`。都不给也行，只有总数、各章和来源，`text` 空着。

| 字段 | 是什么 |
| --- | --- |
| `platform`、`kind` | `cnki` 是 `overlap`，`fanyu` 是 `aigc` |
| `report` | 文件名、散列、编号、检测时间、题目、类型；作者、单位不写出来 |
| `totals`、`chapters` | 报告自己写的数。`share` 都是百分数；知网另有 `share_without_cited`（去除引用文献复制比）、`share_without_own`，各章另有 `marked_without_cited` |
| `fragments` | 每一处：`id`、`chapter`、`chars`（报告写的字数）、`text`、`kind`（`copied`、`cited`、`aigc`）、`cited`、`sources`、`exact`、`before`、`after`（前后文） |
| `checks` | 报告写的数 `said` 和解析出来的 `got`；`ok: false` 的先看报告原件 |
| `notes` | 哪里没认准 |

- `cited` 是报告有没有把这一处从「去除引用文献复制比」里减掉。一处有几个来源、只有一个引证过的，知网也减；每个来源引证没有看 `sources[].cited`。
- `exact: false` 是起止定不准，给的是最可能的一段；`text` 空着是稿子里找不到。
- 知网把一次换段算成 2 个字，`chars` 会比 `text` 多一点。AIGC 报告全是英文的片段按词数算。

### locate

报告给原件或 `report.json` 都行。存成 `marked.json`：

- `marks`：一段一条，同一段的几个片段并在一起。`line`、`end_line` 是 `sent/` 里那份的行号；`chars`、`total` 是标出几个字、这一段几个字；`fragments` 是哪几个片段；`cited` 是这一段的片段全都已引证。
- `unlocated`：没对回去的，`why` 是原因。摘要、致谢这些不在章节里的会在这里。
- 一个片段跨几段的，每段够 6 个汉字或 4 个英文词才算。标题、图题、表格、列表都可能被标。
- 引用标注、标点、占位符写得不一样都对得上。同样的字稿子里有几处的，看前后文、章节和先后定；还分不出就取前面的，写进 `notes`。

### compare

两个文件夹要同一个平台、前一轮写在前面、都有 `marked.json`。总数取自各自的 `report.json`，改法取自前一轮的 `changes.json`。`--save` 存进后一轮。

| 字段 | 哪些段 |
| --- | --- |
| `cleared` | 改了，标记没了 |
| `still` | 改了，标记还在 |
| `raised` | 改了，原来没标、现在标了 |
| `drifted` | 没改，标记变了：`change` 是 `gone`、`appeared`、`resized`（字数变了一半以上） |
| `added`、`removed` | 后一轮多出来的、少掉的段 |
| `by_method` | 每种改法试过几段（只数原来标出的）、`cleared` 几段、`still` 几段；一段用几种的各算一次 |
| `control` | 没改的段：原来标出的 `marked` 几段、自己没了的 `gone` 几段；原来没标的 `unmarked` 几段、冒出来的 `appeared` 几段 |

`control` 是检测自己的波动，看改法的数要对着它看。

- `--format md`：给人看的记录，`record.md` 用它起头。
- `--format rows`：给 `有效改法.md` 的表格行，每种改法一行：`| 平台 | 改法 | 试过 | 消失 | 对照段（没改自己消失／原来标出的没改段） | 日期 | 轮次 |`。只追加；同样的「轮次」已经在表里就别再加。

## 依赖

Python 3.9 以上，macOS 自带的 `/usr/bin/python3` 就行；不用装包。只有读知网的 PDF 要 `engine`。

`t2s.json` 是 OpenCC 1.1.9 的逐字简繁表（Apache-2.0，<https://github.com/BYVoid/OpenCC>）。

## 来历

- 客户端：Pith 内置
- 模型：claude-opus-5-6
- 写于：2026-12-24

Pith 升级时，没改过的文件跟着换新；改过的、删掉的不动。
