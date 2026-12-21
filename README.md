# Pith

Pith 是 macOS 上的研究工作台，也是站主各家 AI 客户端的中枢。笔记、对话、技能、思维导图收在本地 Studio，连成一张网「脉」，外部客户端经本机或云端 MCP 接入。文献库、PDF 阅读标注、带原文引用的对话、思维导图、Word 引文与排版、报告和 PowerPoint 演示稿是主力。现在的版本和进度看 [ROADMAP.md](ROADMAP.md)。

## 运行

```bash
pnpm install
pnpm app:dev      # 开发版，数据在 ~/Documents/Sandbox/Pith Dev/，Studio 在 ~/Documents/Sandbox/Pith Dev/Studio/，模拟接口
pnpm check        # 检查流程和引擎路径见 docs/testing.md
pnpm app:install  # 装正式版，数据在 ~/Pith/，Studio 在 ~/Documents/Studio/，密钥在钥匙串
```

只看界面（不启动 Rust）：`pnpm dev`，打开 http://localhost:1430/?mock 。

引擎接法见[架构](docs/architecture.md#引擎)，依赖见 [THIRD_PARTY.md](THIRD_PARTY.md)。

## 文档分工

一件事只写一处。

| 文件 | 管什么 |
| --- | --- |
| `CLAUDE.md` | Agent 的工作规则（开工前读、硬边界、工程约定、版本与 Git） |
| `HANDOFF.md` | 现在的状态：上一轮做了什么、测试、等站主的、下一步 |
| `ROADMAP.md` | 现在在哪、接下来、每版怎么做、用户验收清单 |
| `docs/requirements.md` | 站主定的需求：要什么、不要什么 |
| [`docs/decisions/`](docs/decisions/README.md) | 仍然管用的规则和取舍，按主题分 |
| `docs/architecture.md` | 代码怎么分、模块之间怎么接 |
| `docs/schema.md` | 数据目录、Studio、数据库表与设置键 |
| `docs/testing.md` | 测试约定、真实验收的做法 |
| `docs/zotero-mapping.md` | Zotero 数据怎么读进来、怎么要一份副本 |
| `THIRD_PARTY.md` | 第三方依赖与许可证 |
| `crates/` 内已有的 README | 各库的约定和测试 |
