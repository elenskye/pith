# text-audit

文风体检和重合定位：列出稿件里的套话、固定句式在哪，和别的文件字面重合的地方在哪。只给位置，不打分，不判断是不是 AI 写的，也不算抄袭率。

## 调法

只读输入，不写任何文件。结果是 JSON，写到标准输出；出错时标准错误里一句中文，退出码不是 0。

```bash
python3 ~/Documents/Studio/Scripts/text-audit/text_audit.py style ~/Documents/Studio/Reports/reading-time
python3 ~/Documents/Studio/Scripts/text-audit/text_audit.py overlap ~/Documents/Studio/Reports/reading-time --against ~/Downloads/papers old-draft.md --min 13
```

稿件收 Markdown、txt 或文件夹，能给几份。文件夹只读它自己里面的 `.md`、`.markdown`、`.txt`，不进子文件夹，跳过隐藏文件、`大纲.md`、`参考文献.md`；`--against` 的文件夹连子文件夹一起读。PDF、Word 先转成 txt 或 Markdown。

两个子命令共用的规矩：

- 不看：代码、公式、YAML 头、注释、图片、链接地址、`[@key]`、`[12]`、`{{m:…}}`。「参考文献」那一节也跳过，跳过了哪几行写在 `skipped`。
- `line` 是原文件的行号。`paragraph` 是第几段：标题、代码、公式不算段，列表每条、表格、引用块各算一段；txt 一行一段。
- `text` 是原文，标点和标记都在。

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
| `also` | 对方别处还有的，最多 3 处 |
| `repeats` | 稿件里别的出现处：`total` 是除这一处外还有几处，`places` 列前 20 处的文件、行号、在不在引号里 |

稿件的同一处只报重合最多的那一份。大量重复的句子只跟对方的前几次出现比。

## 依赖

Python 3.9 以上，macOS 自带的 `/usr/bin/python3` 就行；不用装包。

`t2s.json` 是 OpenCC 1.1.9 的逐字简繁表（Apache-2.0，<https://github.com/BYVoid/OpenCC>）。

## 来历

- 客户端：Pith 内置
- 模型：claude-opus-5-6
- 写于：2026-12-24

Pith 升级时，没改过的文件跟着换新；改过的、删掉的不动。
