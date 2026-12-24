---
name: pith-scripts
description: "在 Studio 里写会复用的脚本时用：脚本放 Scripts/ 孵化区，一个脚本一个文件夹，带说明。写一次性脚本、要把脚本放哪、要找以前写过的脚本时也看这份。"
title: Scripts 孵化区
---

# Scripts 孵化区

`Studio/Scripts/` 收本机 Agent 自己写、以后还会再用的脚本。谁写谁跑，Pith 不代跑。好用的以后由站主改写成引擎或 Pith 的正式工具。

## 放哪

- **会复用的**（第二次还会用、别的活也用得上）：放 `Scripts/<脚本名>/`。
- **只用一次的**：留在 `Projects/<那件活>/` 里（文件夹名也用英文），不进 `Scripts/`。
- 拿不准就先放 `Projects/`，第二次用到时再挪进 `Scripts/`。

## 一个脚本一个文件夹

```
Scripts/
  pdf-page-count/
    README.md        # 必有
    count.py         # 脚本本身，可以多个文件
    requirements.txt # 有依赖才写
```

- 文件夹名：小写英文、数字、连字符，说清做什么（`csv-merge-by-key`，不叫 `tool1`）。
- 先看 Studio 的 `Scripts/` 有没有同用途的，有就改那个。

## README.md 写什么

```markdown
# <脚本名>

<一句话：做什么>

## 调法

<完整的命令，带一个真实的例子；输入、输出各是什么>

## 依赖

<语言版本、要装的包；没有写「无」>

## 来历

- 客户端：<Claude 桌面版 / Cowork / Codex / …>
- 模型：<官方模型编号>
- 写于：<YYYY-MM-DD>
- 改过：<YYYY-MM-DD 改了什么>（每改一次加一行）
```

## 规矩

- 不在脚本里写密钥、密码、令牌；要用就从环境变量读，README 里写变量名。
- 脚本只读写调用时给的路径，不碰 `Library/`、`Chats/`、`Notes/`、`LLM/`、`CLI/` 和各处的 `.pith/`（笔记、对话经 Pith 的 MCP 存）。
- 能删、能覆盖用户文件的脚本，默认先另存，加参数才覆盖，README 里写清。
- 改别人（别家客户端）写的脚本：照旧能改，在 README「改过」里记一行。
- Pith 内置的（README「来历」的客户端写「Pith 内置」，如 `text-audit`）不直接改，要改另存一个文件夹：改了就不再跟着 Pith 更新。
