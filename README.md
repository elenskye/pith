# Pith

All in One 的研究软件兼研究助理（macOS，`docs/decisions/0060`）：文献管理、PDF 阅读和标注、知识库、Word 引文、论文排版、深度调研都在里面，理念是准、能核对、读得下去；本地优先，数据归自己。打开就是对话；读过的书、做完的调查、对话里的好回答都种进知识库，回答时带编号、点开是原文。Tauri 2 + React + TypeScript + Rust + SQLite。（开发名 Research Lab，`docs/decisions/0014`。）

## 有什么

- 对话（Agent 循环、五种子代理和后台的活、联网、引擎工具、插件和技能、工具权限）、知识库（材料、段落块、按意思找、带编号的回答；本机文件、表格、网址、文件夹都能种进来）、文献库（Zotero 导入、文献入库、阅读与标注、联网补全、⌘Z）、Word 里的引用和排版；深度调研（`/research`）、概念研究在对话里用 `/` 点名；设置 › 插件管插件和技能。
- 项目（`docs/decisions/0053`）：一个项目 = 一个真文件夹 + 它的对话：在里面读写、跑命令、撤销这一回，分给几个「工」再「审」；重活交给外面的 Agent（`/handoff`、`/takeover`），它用命令行 `pith` 查知识库。引擎来自公开的 `../agent-engine`。
- 正式版装的是哪一版、做到哪看 `HANDOFF.md`，分期看 `ROADMAP.md`。

## 运行

```bash
pnpm install
```

| | 命令 | 数据 | 模型与密钥 |
| --- | --- | --- | --- |
| 开发版 | `pnpm app:dev` | `~/Pith Dev/` | 模拟接口，不联网、不碰钥匙串 |
| 打包版 | `pnpm app:build`，再 `open --env PITH_DATA_DIR=<临时目录> target/release/bundle/macos/Pith.app` | 你指定的目录 | 同上（测试用） |
| 正式版 | `pnpm app:install` | `~/Pith/` | 真接口，密钥在钥匙串 |
| 命令行 `pith`（给外面的 Agent 查知识库） | `pnpm app:install` 一起装成 `~/.local/bin/pith`；`pnpm cli:install` 换成调试版 | 正式版读 `~/Pith`，调试版读 `~/Pith Dev`（只读） | 不用、不花钱 |

- 正式版装在「应用程序」里，用固定的自签名证书「Pith Self-Signed」签名（钥匙串访问 › 证书助理 › 创建证书：自签名根证书、代码签名，建一次）。新版第一次打开会先备份、再升级数据库；装完到 设置 › Word 与引文 点一次「更新」。
- 只看界面（浏览器，不启动 Rust）：`pnpm dev`，打开 http://localhost:1430/?mock 。
- 编译输出在 `target/`，`pnpm clean:build` 随便清；超过 20 GB 时几条命令会自动清。
- App 图标从同步来的方案生成：`pnpm app:icon`。

每轮必过的检查：

```bash
pnpm check
```

## 文档分工

一件事只写一处，别处指过去。

| 文件 | 写什么 | 谁看 |
| --- | --- | --- |
| `CLAUDE.md`（`AGENTS.md` 指向它） | Agent 的工作规则：开工前读什么、硬边界、工程约定、版本与 Git、和 Atelier 联动 | Agent，每次开工必读 |
| `HANDOFF.md` | 只写现在：上一轮做了什么、测试、等用户的、下一轮从哪开始 | 用户、接手的 Agent |
| `ROADMAP.md` | 版本计划（现在、2.0.0 分期、做完的）、用户验收清单 | 用户、Agent |
| `docs/requirements.md` | 拍过板、仍然管用的需求 | 动功能前 |
| `docs/decisions/` | 为什么这么定，一事一文；`README.md` 是索引，标了哪些现行、哪些被取代 | 查理由 |
| `docs/architecture.md` | 代码怎么分、工程规矩、各模块的流程 | 动代码前 |
| `docs/schema.md` | 数据库表 | 动表前 |
| `docs/testing.md` | 测试约定、各模块测什么、真实验收的命令 | 写测试、做验收 |
| `docs/zotero-mapping.md`、`docs/zotero-copy-guide.md` | Zotero 字段怎么对过来；怎么给 Pith 一份 Zotero 副本 | 动导入时、要用户给副本时 |
| `docs/questionnaire/` | 规划问卷的源文件（答案读回后写进 ROADMAP 和决策） | 出问卷时 |
| `docs/diagrams/` | 架构图的源；发在 Artifact 上 | 改架构图时 |
| `THIRD_PARTY.md` | 第三方依赖与许可证 | 加依赖时 |
| `src/vendor/pith/DESIGN.md` | 视觉基线（同步来的，不手改） | 动界面前 |
| `crates/*/README.md` | 本仓库自己的几个库（Word 文档、研究用的纯逻辑、概念研究；Zotero 读取 `crates/zotero-import` 没有 README）；文件和网页引擎在 `../agent-engine` | 动这几个库时 |

## 本机环境

macOS 27.2，Apple M3 Pro，18 GB；Microsoft Word 16.114；Zotero 9.0.3（`~/Zotero` 是真实库，只读、不碰）；Node 24、pnpm 12、Rust 1.99。
