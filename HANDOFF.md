# HANDOFF — 交接记录

> 每轮开发结束更新（`CLAUDE.md` 规则 1）。只写当前状态：做过的看 `ROADMAP.md` 和 git，规矩在 `docs/`。要站主验收的在云端画布（`CLAUDE.md` 规则 3）。

## 现在（2026-12-27）

**3.7.2 做完，正式版已装。** 只接上引擎 1.7.3：`word_edit` 能改 Word 文本框里的字（写成修订的，要在 Word 里接受或拒绝）。以前留下的问题和原定下一版的「写作」都在 3.7.1 做掉了；不打算做的写在 `ROADMAP.md`「已知局限性」。引擎是 1.7.3：Pith 钉着、`engine` 命令装着，都是它。

- 按规范排版在 `src-tauri/src/format/`：不该动的段（封面、声明、没把握的、规范没提的）留在原样式或它的拷贝 `Pith Original …` 上（`protected.rs`），要排的正文用 `Pith Body`；页眉页脚在 `running.rs`；成品用另一套解析器逐项核对。规矩在 `docs/decisions/word.md`。
- 撤销改库按记录里的 UID 认人，对不准就不撤（`src-tauri/src/edit/undo.rs`）。

## 测试

- `pnpm check` 各项都过：tsc 0 错；前端 303 过；cargo 1910 过、0 失败、40 忽略（要手动跑的）。下面真论文、真 Word、真模型、真窗口几条是 3.7.1 跑的，3.7.2 没动那些代码，没有重跑。`test:scripts` 138 过，clippy 无警告。
- 两份真论文（`auto_plan_on_real`）：和人手计划 0 段不同，保真 0 处问题；不符 1 项（图没按章编号，原稿如此），未核对 2 项。
- 真 Word（Mac，Word 16）：五份合成样稿都能打开、不提示修复，封面题目不进目录，对称页眉、声明页、公式编号都对；真论文终稿照「重庆大学-2023」（页眉只要求横线）排成 46 页，页眉文字和横线都在、奇偶交替，规范核对 66 项全过。Convert Zotero（63 处加书目）、Refresh、Final Copy、Check、Format 都跑过。
- 真模型（约 $0.1）：DeepSeek、OpenAI 各把 10 份真 PDF 入库；DeepSeek 上三回对话的引用编号前后一致，追问能照抄原文。**没跑**：Anthropic（账户没余额），它自己那套收发这一版只改了报错的话。
- 真窗口：测试版上派子代理（新图标）、在外面改报告章节后从 设置 › 数据 撤回、真 PDF 入库后的列表、阅读器打开，都对。

## 已知的、没做的

- 工具预算快满的两处（`harness/snapshots.rs`）：项目对话 8892/9500，`pdf_read` 单件贴着 500。下次加工具、加长说明要先腾地方。

## 下一轮

照站主验收的结果优化。先读云端画布里勾了哪些、写了什么。

- 真报告样本在 `local/samples/real-dedu/`、`real-aigc/`，对应的论文在 `real-thesis/`：含站主真名和论文原文，不进 Git、不进测试夹具、不交给外部子代理。合成报告怎么造看 `src-tauri/tests/text_audit/test_rounds.py`。
