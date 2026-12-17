# 项目

管项目、项目里改文件和撤销、Studio 的快照、挂文件夹、不调 Coding CLI 和命令行工具页。做法见 `docs/architecture.md`「项目和快照」「命令行工具」。

## 项目

- 项目 = 一个真文件夹 + 它的对话；删项目只删记录，文件夹一个字不动。新项目默认放 `<Studio>/Projects`。
- 自带 Work、Research 两类模板，由 `/init` 起项目。项目模板是 `src-tauri/defaults/init/<类型>/` 下的文件，加类型只需加文件夹。项目工具按类型记录产出或研究方法、怎么核对结果、有哪些边界。
- 新项目生成 `CLAUDE.md`、`.pith/project.json`、`docs/decisions/`，把 `AGENTS.md` 链到 `CLAUDE.md`。
- **认回来**：`<项目根>/.pith/project.json` 记着项目 `uid`（只认 26 位 Crockford）。启动时、换 Studio 时扫 `Studio/*/` 和 `Studio/Projects/*/` 两层，库里没有的挂回来；挪了地方的文件夹重新挂上时也按它认。
- Pith 的对话留在 Pith 的库里（写一份 Markdown 到 `Chats/Pith/`），不落进项目文件夹；快照不进备份和整库导出。项目记忆不做成功能，要记的写进项目文档。
- 项目里的文件模型写相对主文件夹的路径，挂的其他文件夹写绝对路径。

## 改文件和撤销

- **不写代码**（简报「〇」）：模型没有写文件、打补丁、跑命令的工具。项目里改文件只有一条路：引擎工具交回新文件的字节，Pith 写回（`project/write.rs`），写前拍快照，回答下面「撤销这一回」（`undo_round` 先撤项目文件，再按倒序撤同一回答里 Pith 工具写进 Studio 的改动；日志已轮转掉的标不可撤，整回只剩过期日志时继续撤更早的）。Word 正开着的那份先给站主看（`decisions/agent.md`「权限和卡」）。要换掉的已有文件不在快照里（按这一回实际拍下的「之前」快照核对：项目 `.gitignore` 忽略的、git 用不了没拍的）就撤不回：主对话写之前出一张「<文件名> · 撤不回」的卡，站主点头才写；子代理不写，写进交回的建议由主模型问（`ChatEnv::before_write`）。新建的文件撤销时挪走就行，不问；先前没文件的目标，确认后或提交时发现已有文件就停下整批写回（新建目标以禁止覆盖的硬链接提交）。
- 只写项目里能改的文件夹；不写 `.git` 里面；一批要么全写、要么一份都不写。同一项目同一时刻只一段对话能改文件（「笔」，拿不到就排队）。
- 撤销永远不删文件：新长出来的挪进 `snapshots/<项目>/trash/<回>/`，多占地方换「撤销丢不了东西」；只删这一回里新长出来的空文件夹。
- 不拍的只有不可能是成果的缓存目录（固定）和项目自己 `.gitignore` 忽略的；影子仓库路径照字面认、不做换行和过滤转换，撤销回来逐字节一样。
- 改动后又被别人改过的先问；git 用不了就不拍。超过 30 天的快照清掉，撤不了会明说。

## Studio 的快照

- 笔记、外部对话摘要和 MCP 存技能要求写入前拍快照。设置里的技能修改也走 Studio 快照。快照记录留最近 200 回，撤回规则见[笔记](data.md#笔记)。
- 不拍：`Library/`、`Sources/`、`LLM/`、`CLI/`（原件只读、模型和工具不归 Pith 改）、`Chats/Pith/`（随对话重写）和 Studio 的根。

## 挂文件夹

- 挂已有内容的、默认位置以外的文件夹先出确认卡；禁区只有 `roots::off_limits` 一份（含 `~/Library`、点文件夹、`~/Documents`、`~/Desktop`、`~/Downloads` 本身，加 Studio 的规矩，`decisions/data.md`「两个根」）。项目主文件夹不能互相嵌套。

## 不调 Coding CLI、命令行工具页

- Pith 不启动、不编排、不替任何 Coding CLI 登录，不拿站主的密钥启动它们，不读它们的会话记录（`CLAUDE.md` 规则 4）。
- 设置 › 命令行工具统一管站主用的命令行工具，现在两个：gcloud（Vertex AI 用）、Codex CLI。都装在 `Studio/CLI/`，`CLI/bin/` 放指向它们的软链接，加进命令路径的只有这一个文件夹。
- 版本**不靠运行工具**：gcloud 读 `google-cloud-sdk/VERSION`，Codex 读它的 `package.json`；登录只看凭据文件在不在（`~/.config/gcloud/application_default_credentials.json`、`~/.codex/auth.json`），不读内容、不搬、不替站主登录。
- 装和更新只在站主点了才做：gcloud 下载官方 macOS arm64 包、已装的跑它自己的 `components update`；Codex 用站主登录 shell 里的 `npm` 装进 `CLI/codex/`。
- 加进命令路径：在 `~/.zshenv` 里维护一段有头尾标记的块（`# >>> Pith CLI >>>` … `# <<< Pith CLI <<<`），别的内容一个字不动；Studio 换了位置跟着改。**只有正式版写真的 `~/.zshenv`**，调试构建、测试、`PITH_DATA_DIR` 另指的包不碰站主的家目录。

## 没做的、已知的

- 项目超过 30 天撤销不了（界限：影子快照只保留 30 天，到期清掉）。
