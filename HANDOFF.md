# HANDOFF — 交接记录

> 每轮开发结束更新（`CLAUDE.md` 规则 1）。只写当前状态：做过的看 `ROADMAP.md` 和 git，规矩在 `docs/`。要站主验收的在云端画布（`CLAUDE.md` 规则 3）。

## 现在（2026-12-24，第 2 期没收尾，中途停下）

3.7.0 第 2 期的代码都写完、合在分支 `v370-p2`（worktree `.claude/worktrees/p2`），**还没合回 `main`**。正式版还是 3.6.0，装着的 `engine` 还是 1.6.0。

剩下的，照顺序：

1. Codex Astra 复审修正（被打断，没有结论，要重跑）：任务书 `local/resume/briefs/rereview.md`，在干净 clone 里跑，clone 里放 `BASE`（内容 `0bdda82`）、`review-previous.md`（就是 `local/resume/review-all.out`）。提的问题改掉。
2. 合并后的全量检查：只有 `tsc` 过了，前端测试、脚本测试、`cargo test --workspace`、clippy 都要跑（各部分在自己的分支上跑过、全过）。
3. 真跑一遍：`local/resume/mcp.py <pith> <数据目录> <calls.json>` 走本机 MCP，测试数据在 `local/resume/acc/data`（Studio 是 `acc/studio`）；报告 `Reports/trust-review` 用新的匹配再导一次 `.bib`（7 条里最后一条是故意没入库的）；`local/resume/tex.sh <bib> <工作目录>` 用三种样式真编译。
4. 把本文件改成第 2 期做完的样子（补「自己定了什么」、已知问题、下一轮是第 3 期），合回 `main`。
5. 清理：worktree `p2`（连 `target/`、`local/resume/` 里的 TinyTeX）、分支 `v370-p2*`、软链接 `.claude/worktrees/agent-engine`、别的能清的磁盘占用。

## 自己定了什么

- **`metrics.json` 的写法**：格式只有 `number`、`grouped`、`percent`、`p`，占位符只有 `{{m:键}}`、`{{m:键|值}}`；全部字段在 `docs/schema.md`。小数照写出来的十进制舍入，不过浮点。
- **核对宁可少报**：阈值和不报的情形写在 `reports/numbers.rs` 开头。占位符填出来会差数量级的（表头「亿元」、数据是元），只说对得上，不给写法。
- **排版时的提醒**最多列 5 处加总数；核对一次最多 100 条；数据文件最多 4 MB。
- **改稿工具的 `save_as` 撞上别的文件**也另存成「 (2)」（原来会盖掉）。
- 正式 Studio 里的 `pith-thesis` 和改动前的内置版逐字一样，装新版时换掉不丢东西。

替掉的旧东西都删了：手写的文件参数名单、本机识别的进程内排队（引擎有整机锁）。

## 测试

- `source` 开发版引擎（`ENGINE_BIN` 指 agent-engine `local/bin/engine`）后全过：前端 298，Rust 主包 1379，其余各包全过（`pnpm check` 的各步分开并行跑的）；`cargo clippy --workspace --all-targets -- -D warnings` 干净。
- 真的 1.7.0 引擎跑过合成图片、`say` 出的录音各工具和 MCP 那条；`?mock` 看过附件标签和「引擎工具」页。
- 审核：Codex Astra 看整体、Sol 看数字核对，查出的改完后 Astra 复审了一遍；复审又提的也改了、补了测试，但改完的这一批没再请人看过。技能里的 Python 单独试过同名、改名、24 个脚本同时写、写坏的参数。

## 留给审核看的

第 5 期真验收时走（要真窗口、真接口，这一期说好不做）：

- 云端转写真调：百炼分说话人、OpenAI 英文各一小段；花钱卡、月用量里的那两行。
- 真窗口：拖进 HEIC、录音，用 `image_prep`、`audio_prep`、`image_render_svg` 出新文件，再撤销这一回。
- 真 Word 里看填出来的数字；真模型照 `pith-empirical`、`pith-thesis` 走一遍，看它会不会自己写占位符、调核对。
- 真论文上跑 `pith_report_check`，看误报多不多（真样本只在本机、只用 Claude 自己）。
- 刚开机、识别模型还没编译时，两处同时本机识别。

## 已知的、没做的

3.7.0：

- 核对只认写了 `label`、`aliases` 的指标；带引用的句子里恰好等于自己指标的数也会提示。
- `metrics.py` 合并时照 Python 的浮点读写别的脚本的数，17 位以上的小数会改掉末位；报错的行号指到这个键的值，不到具体字段。
- 站主另存的 Word 照编号最近的那版记录比数据，从更早一版另存的会比错（会说明照哪一版比）。

3.6.0：

- 两份文件写到一半崩溃（两次替换之间，毫秒级）会留下新旧各一份，读的时候整对重查得出来；旧的在 `.pith/.write-<日志号>/`，一天后清。
- 在访达里给声明写坏了的实验改名，修好之前脉上的点会消失。
- 原件和复制件的编号日志、索引都说不清时，照文件夹的 inode 认先后；整个 Studio 拷到另一块盘以后、或者关着 App 改名复制后又用编辑器把原件两个文件都存过一遍，这个先后不作数。
- 手写的问卷里有同名的页、同名的题，Agent 改稿时改了名又漏了答案，恰好另加了结构和答案都一样的一页，查不出来；旧的在快照里，撤得回。
- 发消息的途中切到别的对话再马上回来换回答版本，画面可能停在另一版（消息都在）。
- 同一回里并行的两个子代理改同一个实验，哪张算「最后一次」看谁先写完。
- 几万字没有收尾的 `[`、`www._` 这类怪字符，阅读器要一两秒（上游 micromark）。
- Studio 放在 exFAT 盘上存不了笔记：拍不进快照。

更早留下的：

- 固定文件夹的检查和动文件之间仍有极短的空当，系统接口只收路径，不再处理。
- 撤销技能时 Git 写回写到一半失败，再撤会报「后来又改过」。
- 删掉的引文，数据仍留在文档的数据部件里（为了 Word 能撤回）。
- `UndoRecord` 只在这台 Mac 的 Word 16 上验过。

## 下一轮

站主说「进入下一期」后做 3.7.0 第 2 期（综述、BibTeX、体检脚本），照 `ROADMAP.md`「每版怎么做」和 `docs/brief-3.7.0.md`；开工前先查简报「开工前」第 2 期那几条。

- 开发用的 1.7.0 引擎在 agent-engine `local/bin/engine`；`ENGINE_BIN` 要写绝对路径，转写测试另设 `ENGINE_AUDIO_DIR` 指 `local/audio/engine`。
- 3.7.0 第 2、4 期要用的真报告样本在 `local/samples/real-dedu/`、`real-aigc/`：含站主真名和论文原文，不进 Git、不进测试夹具、不交给外部子代理。
