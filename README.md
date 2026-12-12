# Pith

站主所有 AI 客户端的中枢，也是研究软件（macOS）：各家的产出存回本地 Studio（`~/Documents/Studio`），文献库、PDF 阅读和标注、知识库、Word 引文和排版都在里面，理念是准、能核对、读得下去；本地优先，数据归自己。打开就是对话，回答带编号、点开是原文。Tauri 2 + React + TypeScript + Rust + SQLite。（开发名 Research Lab。）

## 运行

```bash
pnpm install
pnpm app:dev      # 开发版，数据在 ~/Pith Dev/，Studio 在 ~/Pith Dev/Studio/，模拟接口
pnpm check        # 每轮必过：tsc、前端测试、cargo test、poc 检查
pnpm app:install  # 装正式版，数据在 ~/Pith/，Studio 在 ~/Documents/Studio/，密钥在钥匙串
```

只看界面（不启动 Rust）：`pnpm dev`，打开 http://localhost:1430/?mock 。

## 仓库

| 路径 | 内容 |
| --- | --- |
| `src/` | 前端（React）；`src/vendor/pith/` 是从 Visual Atelier 同步来的视觉方案，不手改 |
| `src-tauri/` | Rust 后端：命令、数据库、Agent 循环、引擎接线；`defaults/` 是自带的插件（带技能）和项目模板 |
| `crates/` | 本仓库的库：`zotero-import`、`pith-word`、`research-engine`、`concept-engine` |
| `poc/word-addin/` | Word 引文的早期原型，现只在 `pnpm check` 里跑检查 |
| `scripts/` | 构建、装机、清理脚本 |
| `docs/` | 见下 |
| `local/`、`gcloud/` | 本机文件，不进 Git |

文件和网页引擎在 `../agent-engine`（公开仓库，按 tag 钉在 `src-tauri/Cargo.toml`）。

## 文档分工

一件事只写一处。

| 文件 | 管什么 |
| --- | --- |
| `CLAUDE.md` | Agent 的工作规则（开工前读、硬边界、工程约定、版本与 Git） |
| `HANDOFF.md` | 现在的状态：上一轮做了什么、测试、等站主的、下一步 |
| `ROADMAP.md` | 版本计划、用户验收清单 |
| `docs/requirements.md` | 站主定的需求：要什么、不要什么 |
| `docs/brief-3.x.md` | 3.x 的开发简报（站主给的范围和验收）；做完一版并进上下两行，全做完删掉 |
| `docs/decisions/<主题>.md` | 仍然管用的规则和取舍，按主题分 |
| `docs/architecture.md` | 代码怎么分、模块之间怎么接 |
| `docs/schema.md` | 数据库表 |
| `docs/testing.md` | 测试约定、真实验收的做法 |
| `docs/zotero-mapping.md` | Zotero 数据怎么读进来、怎么要一份副本 |
| `THIRD_PARTY.md` | 第三方依赖与许可证 |
| `crates/*/README.md` | 各个库管什么、怎么测 |
