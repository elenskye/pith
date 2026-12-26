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
- `line` 是原文件的行号。`paragraph` 是第几段：标题、代码、公式不算段；列表每条、表格、引用块里的每段各算一段；`$$…$$`、单独一行的注释把前后的字分成两段；txt 一行一段。一段到哪为止和 Pith 核对时切的一样；只有空四格起头的中文段，Pith 当代码，这里照样当正文。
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

轮次文件夹由 `pith_report_round` 建，里面有 `round.json` 和送检版 `sent/`。送检版改过一个字就不收。占位符 `{{m:键}}` 照 `round.json` 的 `filled` 换成送检时的样子再比。`--save` 整份写好才换上去，标准输出只留摘要。报告的平台和这一轮的不一样，不收。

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
| `notes` | 哪里没认准；检测日期和这一轮的、题目和提交稿 `大纲.md` 里写的对不上，也在这里说（`locate` 也说），先看是不是拿错了报告 |

- `cited` 是报告有没有把这一处从「去除引用文献复制比」里减掉。一处有几个来源、只有一个引证过的，知网也减；每个来源引证没有看 `sources[].cited`。
- `exact: false` 是起止定不准，给的是最可能的一段，`locate` 不自动标它；`text` 空着是稿子里找不到。
- 知网把一次换段算成 2 个字，`chars` 会比 `text` 多一点。AIGC 报告全是英文的片段按词数算。

### locate

报告给原件或 `report.json` 都行。标出的段才许改，所以拿不准的不标。存成 `marked.json`：

- `marks`：一段一条，表格一行一条，几个片段落在同一段的并在一起。`line`、`end_line` 是 `sent/` 里那份的行号；`chars`、`total` 是标出多少、这一段多少，照平台的数法（AIGC 报告里没有汉字的按词，别的按字；跨段的片段切回各段再数），引用编号、公式不在内；`fragments` 是哪几个片段；`cited` 是这一段的片段全都已引证；`by_hand` 是人指定的。
- `unlocated`：没标的片段。`why` 是原因；`candidates` 是可能的几处（文件、行号、原文，最多 5 处）；`spots` 是全部可能的位置，写成 `[文件, 行号]`，空的是在哪都有可能；`outside` 是报告写明在摘要、致谢、附录这类前置后置页，送检版里又没有这一章。章名和稿子里哪一级的标题对得上，都不算 `outside`。
- `report`：报告的编号和散列。换了报告就要重跑。
- `at`：人指定过的，同一份报告重跑时照着沿用，换了报告就不沿用。要撤就重新指定，或者删掉 `marked.json` 再跑。
- `notes`：跨段的片段带到别的段几个字、不够数没标的，写在这里。

什么算拿得准：报告里这一处的起止认得准；一段里标出的够 6 个汉字或 4 个英文词，光是数字的不算词（表格整张够数的，整行都标出的短行也算）；报告写明的章节、前后文和这一处不矛盾；同样的字有几处的，看前后文、章节和先后分得出是哪一处。引用标注、标点、占位符写得不一样都对得上。标题、图题、表格、列表都可能被标。

剩下的看着报告原件找，站主点头以后用 `--at` 指定，能给几次：

```bash
python3 ~/Documents/Studio/Scripts/text-audit/text_audit.py locate 2026-05-13-cnki-1/report.json --round 2026-05-13-cnki-1 --save --at 3=01-intro.md:12 --at 5=none
```

- `编号=文件:行`：第几个片段在哪一段，写段里任意一行；表格写那一行。片段的字和那一段对不上就退回。跨几段的，每段给一次，编号写一样的。`text` 空着、`exact: false` 的不核对文字，对不上就把整段记成标出，写在 `notes`。
- `编号=none`：不在正文里。只有一截没对上的，说的是那一截。
- 先照指定的落实，剩下的片段再重新分：同样的字有几处的，指定过的那一处不会再给别的片段。

一行中间夹着 `$$…$$` 的，前后两半行号一样，Pith 核对时算同一段。同一轮别同时跑两个 `locate --save`，后存的会盖掉先存的。

### compare

两个文件夹要在同一份提交稿的 `rounds/` 里、同一个平台、前一轮写在前面、都有 `marked.json`。总数取自各自的 `report.json`，改法取自 `changes.json`。`--save` 往后一轮存两份：`compare.json`，和给人看的 `compare.md`。不碰 `record.md`。

`changes.json` 写成 `{"changes": [{"file": "01-intro.md", "line": 12, "methods": ["改写转述", "拆长句"]}, {"file": "01-intro.md", "line": 30, "owner": true}]}`。`methods` 要是一列字串；表格写那一行。同一版送了几家的，别家在后一轮开之前开的那一轮（有几轮的取最近一轮）里的 `changes.json` 合起来算；同一家更早的不合。用了哪几轮写在 `changes_from`，每段的写在 `from`。

两版的段这样对：同一章块数一样、每块的种类一样，就照位置一对一，不看像不像；结构变了的章才找像的，段数变了又不像的算说不准。连着几段一字不差、只标出其中几段，段数又变了的，留下的是哪一段分不清，也算说不准。换了文件名的章，字过半一样、只有一种对法才当同一章；认不出是哪一章的合起来找像的，不照位置。表格一行算一段。

| 字段 | 哪些段 |
| --- | --- |
| `cleared` | 改了，标记没了 |
| `still` | 改了，标记还在 |
| `raised` | 改了，原来没标、现在标了 |
| `quiet` | 改了，前后都没标（多半是站主要改的，或者别家标出的） |
| `drifted` | 没改，标记变了：`change` 是 `gone`、`appeared`、`resized`（标出的字数变了一半以上，照报告的数法） |
| `unsure` | 两轮里标没标出、是不是对上的那一段，说不准；`change` 是看起来的样子：`cleared`、`still`、`raised`、`quiet`、`gone`、`appeared`，没改也还标着的是 `kept`，没改、两轮都没标的是 `unmarked`；`why` 是原因 |
| `added`、`removed` | 后一轮多出来的、少掉的段 |
| `by_method` | 每种改法试过几段（只数原来标出的）、`cleared` 几段、`still` 几段；一段用了几种的，组合单独一行，如 `改写转述＋拆长句` |
| `control` | 没改的段：原来标出的 `marked` 几段、自己没了的 `gone` 几段；原来没标的 `unmarked` 几段、冒出来的 `appeared` 几段 |

- `control` 是检测自己的波动，看改法的数要对着它看。
- `unsure` 不进 `by_method` 和 `control`。哪一轮有片段没对回段落，它的 `spots` 那几段就说不准，`spots` 空着的，那一轮没标出的段都说不准；报告的数核不上、没有 `report.json` 的，整轮都说不准。后两种的原因列在 `undecided`，写明是哪一轮；没改、两轮都没标的段太多，只因为它们说不准的不列进 `unsure`。先用 `locate --at` 定下来、把报告核对清楚再比。
- `waiting`：定下来以后会改变 `by_method`、`control` 的片段，哪一轮的第几个。
- 改了却没记改法的，文件和行号都在 `notes`。
- `--format md`：就是 `compare.md` 的内容。
- `--format rows`：给 `有效改法.md` 的表格行，每种改法一行：`| 报告 | 平台 | 改法 | 试过 | 消失 | 对照段（没改自己消失／原来标出的没改段） | 日期 | 轮次 |`。「报告」是提交稿的文件夹名。只追加；「报告」「轮次」「改法」都一样的已经在表里就别再加。`undecided` 或 `waiting` 不空时不出，退出码 2，列出是哪几个片段；段数变了而说不准的不拦，只是不计。

## 依赖

Python 3.9 以上，macOS 自带的 `/usr/bin/python3` 就行；不用装包。只有读知网的 PDF 要 `engine`。

`t2s.json` 是 OpenCC 1.1.9 的逐字简繁表（Apache-2.0，<https://github.com/BYVoid/OpenCC>）。

## 来历

- 客户端：Pith 内置
- 模型：claude-opus-5-6
- 写于：2026-12-24

Pith 升级时，没改过的文件跟着换新；改过的不动，新版放在旁边的 `<文件名>.new`，把它改回原名就是新的原样；删掉的不补。几个 `.py` 要配套：留下来的旧文件和新的配不上时，`report`、`locate`、`compare` 会说是哪一份；缺了这个命令用到的文件也会说。要改就另存一个脚本文件夹。
