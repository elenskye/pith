# HANDOFF — 交接记录

> 每轮开发结束更新（`CLAUDE.md` 规则 1）。只写当前状态：做过的看 `ROADMAP.md` 和 git，规矩在 `docs/`。要站主验收的在云端画布（`CLAUDE.md` 规则 3）。

## 现在（2026-12-23）

**3.6.0 第 1 期做完了**（可行性、文件、检查器、工具），没装正式版（照规则 7 等最后一期），版本号还是 3.5.2。正式版装着 3.5.2，钉引擎 `v1.6.0`。

- 外部 Agent 和对话能用 `pith_lab_read`、`pith_lab_write` 读写 `Studio/WonderLab/<名>/` 里的实验，写之前在子进程里跑一遍，不过就整份退回。**还打不开、看不见**：外壳和实验页是第 2 期。
- 格式见 `docs/schema.md`「实验的文件」，为什么见 `docs/decisions/lab.md`，接线见 `docs/architecture.md`「小实验」。

## 自己定了什么

- 参数种类加了 `choice`（站主定）；出处 `anchor` 可空（站主定）。
- 推演型 `init` 算第 0 轮；分步型的 `compute` 多收一个 `step`，每步独立重算；步骤的 `values` 只盖那一步，不累积。
- `paint` 拿到的是一层统一的画笔，不是真画布：只有有限的方法，颜色只收 `var(--lab-…)`。
- 主页面加了 `frame-src 'none'`（`index.html`）：拦住沙箱往外跳；现在别处没用 iframe。
- `notes::commit_files` 改已有文件时，交了预期内容的改用原子对调（`put_over`），核对和替换之间没有空当；笔记那几样也走这条。
- 装正式版的脚本不把 `--lab-check` 子进程当成开着的窗口。

## 测试

`ENGINE_BIN=$HOME/.local/bin/engine pnpm check`（前端 214 项、主包 1247 过、31 ignore，其余包全过）、`cargo clippy --workspace --all-targets -- -D warnings`、`bash scripts/lab-probe.sh --release`（真窗口沙箱加打好的包里的检查器）：全过。简报里「做完的标志」逐条有测试（`src-tauri/src/lab/tests.rs`、`src-tauri/tests/lab_mcp.rs`）。

没测的：调试版的沙箱探针是在 `index.html` 写死 `frame-src` 之前跑的（那时由探针临时加上），之后只在正式构建里重跑过；`scripts/install-app.sh` 改的那一处没有真装过；没有让真模型写过实验（第 5 期）。

代码经 Codex Astra High 设计、代码各审一次，25 条代码意见都核过，没全改的三条（写到一半崩溃、撤销那一瞬、复制后同号）在下面「已知的」。

## 留给审核看的

- 沙箱探针在调试版和正式构建里的结果（`bash scripts/lab-probe.sh [--release]`）：Worker 死循环按设的 1 秒叫停、几毫秒重建；iframe 里敲原生口子（缺 key、错 key、坏 JSON、对象）没有命令被执行；断网；往 http 和 `data:` 跳都被拦；没有请求打到本机服务。
- `src-tauri/src/lab/check.rs`、`src/lab/runner.js` 是底线所在，值得再细看。

## 已知的、没做的

3.6.0：

- 两份文件写到一半崩溃（两次替换之间，毫秒级）会留下新旧各一份：读的时候整对重查，查得出来；旧的那份在 `.pith/.write-<日志号>/`。
- 撤销时核对完另一份到真撤之间，外部再改仍可能拼出没查过的一对（同上，读时查得出来）。
- 在访达里复制实验文件夹，两份同一个 `id`；改名以后日志、快照怎么跟：第 4 期定。
- 出处写笔记双链的只查写法，不查在不在。
- 手写的 SVG 白名单只有检查器一头在用，界面照它重建和两头对照的测试在第 2 期。

3.5.2 留下的：

- 排版认附件、文件夹改名、技能图标只有单元测试，没在真窗口走过；曲别针一次选几个文件也是（后台控制多选不了）。
- Claude 桌面版和云端都还没接过（在画布里）；ChatGPT、Codex、Gemini（本机和云端）、Muse 站主都接通了。
- 云端 MCP 没在手机上改过演示稿（在画布里）。
- 固定文件夹的检查和动文件之间仍有极短的空当，系统接口只收路径，不再处理。
- 撤销技能时 Git 写回写到一半失败，再撤会报「后来又改过」。
- 删掉的引文，数据仍留在文档的数据部件里（为了 Word 能撤回）。
- `UndoRecord` 只在这台 Mac 的 Word 16 上验过。

## 下一轮

站主说「进入下一期」后做 3.6.0 第 2 期（外壳和沙箱），一期一个 Opus 会话：先读 `docs/brief-3.6.0.md`、`docs/schema.md`「实验的文件」、`docs/decisions/lab.md`，把「开工前」第 2 期那几条测完再动手。开工先读一遍画布的进度。

- Worker 照检查器的顺序用 `src/lab/runner.js`：求值它 → `setup`（带 `look`：`--lab-…` 现在的色值和 `--lab-sans`）→ `canvas.js` → `bind`；每帧先清空画布再 `paint`。三份样例在 `src/lab/samples/`。
- 3.7.0 第 2、4 期要用的真报告样本在 `local/samples/real-dedu/`、`real-aigc/`：含站主真名和论文原文，不进 Git、不进测试夹具、不交给外部子代理。
- 引擎 1.7.0 发了以后由引擎那边的会话来改钉、接图片和音频的工具，算进当时在做的这一版。
