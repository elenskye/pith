# 项目

管项目、项目里改文件和撤销、Studio 的快照、挂文件夹、项目技能、不调 Coding CLI 和命令行工具页。做法见 `docs/architecture.md`「项目和快照」「命令行工具」。

## 项目

- 项目 = 一个真文件夹 + 它的对话；删项目只删记录，文件夹一个字不动。新项目默认放 `<Studio>/Projects`。
- 类型只有 Work、Research，只是初步预设：模板是文件（`src-tauri/defaults/init/<类型>/`），加类型只加文件夹、不改 Rust。唯一的斜杠命令是 `/init`，规矩写在工具里由程序把关，不靠提示词。
- **认回来**：`<项目根>/.pith/project.json` 记着项目 `uid`（只认 26 位 Crockford）。启动时、换 Studio 时扫 `Studio/*/` 和 `Studio/Projects/*/` 两层，库里没有的挂回来；挪了地方的文件夹重新挂上时也按它认。
- Pith 的对话留在 Pith 的库里（写一份 Markdown 到 `Chats/Pith/`），不落进项目文件夹；快照不进备份和整库导出。项目记忆不做成功能，要记的写进项目文档。
- 项目里的文件模型写相对主文件夹的路径，挂的其他文件夹写绝对路径。

## 改文件和撤销

- **不写代码**（简报「〇」）：模型没有写文件、打补丁、跑命令的工具。项目里改文件只有一条路：引擎工具交回新文件的字节，Pith 写回（`project/write.rs`），写前拍快照，回答下面「撤销这一回」。Word 开着的那份先给站主看（`decisions/agent.md`「权限和卡」）。
- 只写项目里能改的文件夹；不写 `.git` 里面；一批要么全写、要么一份都不写。同一项目同一时刻只一段对话能改文件（「笔」，拿不到就排队）。
- 撤销永远不删文件：新长出来的挪进 `snapshots/<项目>/trash/<回>/`，多占地方换「撤销丢不了东西」；只删这一回里新长出来的空文件夹。
- 不拍的只有不可能是成果的缓存目录（固定）和项目自己 `.gitignore` 忽略的；影子仓库路径照字面认、不做换行和过滤转换，撤销回来逐字节一样。
- 改动后又被别人改过的先问；git 用不了就不拍。超过 30 天的快照清掉，撤不了会明说。

## Studio 的快照

- Pith 改 Studio 里任何文件前拍快照、能撤（简报第一节）：`undo::before_write(数据目录, studio, 文件夹)`，改完 `StudioWrite::finish()`，撤销 `undo_last`；记录在 `snapshots/studio/rounds.json`，留最近 200 回。
- 不拍：`Library/`、`Sources/`、`LLM/`、`CLI/`（原件只读、模型和工具不归 Pith 改）、`Chats/Pith/`（随对话重写）和 Studio 的根。

## 挂文件夹、技能

- 挂已有内容的、默认位置以外的文件夹先出确认卡；禁区只有 `roots::off_limits` 一份（含 `~/Library`、点文件夹、`~/Documents`、`~/Desktop`、`~/Downloads` 本身，加 Studio 的规矩，`decisions/data.md`「两个根」）。项目主文件夹不能互相嵌套。
- 项目里的技能优先于站主的、不许同名（存的时候发现同名就让换名）；项目和站主的技能名不许带 `:`（自带的才有 `插件:名字`）。

## 不调 Coding CLI、命令行工具页

- Pith 不启动、不编排、不替任何 Coding CLI 登录，不拿站主的密钥启动它们，不读它们的会话记录（`CLAUDE.md` 规则 4）。
- 设置 › 命令行工具统一管站主用的命令行工具，现在两个：gcloud（Vertex AI 用）、Codex CLI。都装在 `Studio/CLI/`，`CLI/bin/` 放指向它们的软链接，加进命令路径的只有这一个文件夹。
- 版本**不靠运行工具**：gcloud 读 `google-cloud-sdk/VERSION`，Codex 读它的 `package.json`；登录只看凭据文件在不在（`~/.config/gcloud/application_default_credentials.json`、`~/.codex/auth.json`），不读内容、不搬、不替站主登录。
- 装和更新只在站主点了才做：gcloud 下载官方 macOS arm64 包、已装的跑它自己的 `components update`；Codex 用站主登录 shell 里的 `npm` 装进 `CLI/codex/`。
- 加进命令路径：在 `~/.zshenv` 里维护一段有头尾标记的块（`# >>> Pith CLI >>>` … `# <<< Pith CLI <<<`），别的内容一个字不动；Studio 换了位置跟着改。**只有正式版写真的 `~/.zshenv`**，调试构建、测试、`PITH_DATA_DIR` 另指的包不碰站主的家目录。
