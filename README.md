# Pith

Pith 是 macOS 上的研究工作台，也是站主各家 AI 客户端的中枢。笔记、对话、技能、思维导图、小实验收在本地 Studio，连成一张网「脉」，外部客户端经本机或云端 MCP 接入。文献库、PDF 阅读标注、带原文引用的对话、思维导图、Word 引文与排版、报告和 PowerPoint 演示稿是主力。

## 运行

```bash
pnpm install
pnpm app:dev      # 开发版，数据和 Studio 在 ~/Documents/Sandbox/Pith Dev/，模拟接口，不花钱
pnpm check        # 全部检查，准备见 docs/testing.md
pnpm app:install  # 装正式版，数据在 ~/Pith/，Studio 在 ~/Documents/Studio/，密钥在钥匙串
```

只看界面（不启动 Rust）：`pnpm dev`，打开 http://localhost:1430/?mock 。

## 文档分工

一件事只写一处，别处指过去。读代码就能知道的不写。

| 文件 | 管什么 |
| --- | --- |
| `CLAUDE.md` | Agent 的工作规则（开工前读、硬边界、工程约定、版本与 Git） |
| `HANDOFF.md` | 现在的状态：上一轮做了什么、测试、已知问题、下一步 |
| `ROADMAP.md` | 现在在哪、接下来、每版怎么做 |
| 云端验收画布（链接在 CLAUDE.md 规则 3） | 要站主亲自看、亲自做的 |
| `docs/requirements.md` | 站主定的需求：要什么、不要什么 |
| [`docs/decisions/`](docs/decisions/README.md) | 仍然管用的规则和取舍，按主题分 |
| `docs/architecture.md` | 跨模块必须一起守的约束和坑 |
| `docs/schema.md` | 数据和文件里从 SQL、代码看不出的语义 |
| `docs/testing.md` | 测试约定、真实验收的命令 |
| `docs/zotero-mapping.md` | Zotero 数据怎么读进来、怎么要一份副本 |
| `THIRD_PARTY.md` | 第三方依赖与许可证 |
| `crates/*/README.md` | 各库的约定和测试 |
