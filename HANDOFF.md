# HANDOFF — 交接记录

> 每轮开发结束更新（`CLAUDE.md` 规则 1）。只写当前状态：做过什么看 `ROADMAP.md`「做完的」和 git，留下的规矩在 `docs/decisions/`，现在怎么做的在 `docs/architecture.md`。

## 现在（2026-12-13）

- **3.1.0 第 1 期「常驻」做完**（Opus 会话；版本号三处改成 3.1.0；没装正式版，正式版还是 3.0.0）。等站主说进第 2 期「笔记」。
- **常驻**（`window.rs`、新 `autostart.rs`；规矩在 `docs/decisions/product.md`「常驻」，做法在 `docs/architecture.md`）：
  - 菜单栏图标（蕨芽 Logo 渲染成模板图 `src-tauri/icons/tray.png`，脚本 `scripts/tray-icon.swift`），菜单「打开 Pith」「退出 Pith」；「退出」和 ⌘Q 同一条路（有回答在跑先问）。
  - 关主窗口：有菜单栏图标、又没别的可见窗口时，程序坞图标一起藏；窗口拿回来时回来。主窗口在 `tauri.conf.json` 里默认不显示，setup 末尾才显示。
  - 开机自启：设置 › 外观「开机自启」（默认关），开 = 写 LaunchAgent（带 `--hidden`，登录时不开窗口），关 = 删；正式版写 `~/Library/LaunchAgents/com.elenskye.pith.autostart.plist`，开发版、测试目录写进自己数据目录。
  - 开发版默认不建菜单栏图标（`PITH_TRAY=1` 才建），不和正式版抢。
  - `CLAUDE.md` 规则 4 的资源约束改成「可以常驻菜单栏，常驻时不开本机语言模型、不起别的重型服务」；`docs/requirements.md`、`docs/architecture.md` 跟着改。
- **修了正式版装 gcloud 进度一直 0**（站主 12-13 报的）：`cli_tools.rs` 下载用的 ureq 没指 TLS，默认 rustls 没编进来，连 https 时 ureq 直接 panic，后台线程死了，任务一直「在装」、进度停在 0（Codex 走 npm 不经这条路，所以装成了）。改成显式 native-tls（和 `gateway/http.rs` 一样）、加了收回应的超时；后台线程出 panic 也收尾成失败。测试 `downloads_use_the_tls_that_is_compiled_in` 守着。**正式版 3.0.0 里还有这个毛病**，装 3.1.0 前别在里面点 gcloud 的安装；现在那个卡住的任务退出 Pith 再开就没了。
- **gcloud 挪进 Studio**（站主 12-13 让做的）：仓库根的 `gcloud/google-cloud-sdk`（593.0.0）挪到 `~/Documents/Studio/CLI/gcloud/`，`CLI/bin/gcloud` 软链接照 Pith 装出来的样子建好，Pith 认得出（版本读 `VERSION`）。删了正式版留下的空 `.pith-gcloud-new/`。站主 `~/.zshrc` 第 66 行（指旧位置的 PATH）照站主选的删了；命令路径现在只靠 `~/.zshenv` 里 Pith 那段。开发版找 gcloud 不再认仓库根那份（`vertex.rs`），靠登录 shell 的 PATH 找到正式 Studio 里那份；`.gitignore`、`README.md`、`CLAUDE.md` 规则 4、`docs/architecture.md`、`docs/decisions/agent.md` 里的旧说法都改了。
- **Codex CLI**：`~/Documents/Studio/CLI/bin/codex` 0.177.4，已用 ChatGPT 登录，`codex exec -m gpt-6.2-sol` 跑通。这一期的实现交给它写（站主让重活先给 Codex），我审过、跑的检查。

### 这一期自己定的

- 开机自启用 LaunchAgent 文件（不加依赖、不用 `launchctl`），不用 SMAppService：要带 `--hidden` 参数才知道是登录时起来的。plist 里加 `AssociatedBundleIdentifiers`，登录项里显示成 Pith。开关的真值看文件在不在，不存数据库；正式版启动时 App 挪过位置就重写路径。
- 开关放 设置 › 外观（「明暗」下面一行），字只有「开机自启」。
- 菜单栏图标直接用已批的 `pith.svg` 渲染（黑色模板图，果子和蕨芽同色），没在 Atelier 新画、没同步方案。
- 开发版带了 `--hidden` 却没菜单栏图标时照样开窗口（不然找不回来）；菜单栏图标建不出来时也开窗口。
- 引文选择窗收起后也查一次「还有没有可见窗口」，没有就藏程序坞图标（`word/picker.rs`）。

### 留给审核看的

- **菜单栏、程序坞、自启都没在真窗口里点过**（站主 12-13 定：真窗口验收留到后面的 Phase 一起做，下一期有真窗口时顺手走一遍）：打了 `Pith Check` 调试包（`PITH_TRAY=1`、测试数据目录）起得来、没崩，但请求窗口控制的卡站主不在、超时了，没点成菜单栏。审核那期真窗口要走：关窗口 → 程序坞图标没了、菜单栏图标在 → 「打开 Pith」回来 → 「退出 Pith」真退；有回答在跑时点「退出」先问。注销再登录的那条只能站主做（验收清单）。
- `hide_dock_if_no_windows` 的判断：所有窗口都看不见、主窗口没最小化才藏程序坞。主窗口最小化在程序坞里时不藏；没在真机上看最小化以后再关的情形。
- 藏程序坞（`Accessory`）以后，从 Finder 双击 Pith 能不能把窗口叫回来（靠 `Reopen` 事件）没验。
- gcloud 的真下载没在正式版里重跑（要装 3.1.0）；只确认了 `dl.google.com` 这个包从本机能下、带 `content-length`。

## 测试

- `pnpm check`（2026-12-13，这一期全部改动之后）：全过（Rust 全工作区 747 过、0 失败、34 忽略；前端 84 个；Word 插件 29 个）。`cargo clippy --workspace --all-targets -- -D warnings` 0 警告。
- 新测试：`window` 的菜单栏和 `--hidden` 两个判断、`autostart` 的写删和挪位置后重写（临时目录）、`cli_tools` 的 TLS。
- `?mock`（Browser 面板）：设置 › 外观 最下面「开机自启」开关在、点了能切。
- 真窗口：只起了 `Pith Check`、没点（见上）。

## 等你

1. **推送**：Pith `main`（`git log origin/main..main`）。
2. **第一次打开正式版 3.0.0**（还没开过的话）：问一次钥匙串的登录密码；自动备份后文献库、知识库、对话清空（设置、密钥、预设留着）；补齐 Studio 的文件夹；往 `~/.zshenv` 写命令路径那一段；起本机的向量和重排服务；之后到 设置 › Word 与引文 点一次「更新」，重新导入 Zotero 副本。但**先别在 3.0.0 的 设置 › 命令行工具 里点 gcloud 的「安装」**（会卡在 0，3.1.0 修了）。gcloud 已经在 Studio 里，页上应该直接显示装好了。正开着的那个 Pith 里卡住的任务，退出再开就好。
3. **验收清单**：`ROADMAP.md`「用户验收清单」，新加了「常驻」一行（注销再登录要你本人），「命令行工具」一行改了。
4. **你 `~/.zshrc` 删了一行**（第 66 行，指仓库里旧 gcloud 的 PATH）；改前的副本这次会话临时目录里有，会话结束就没了；要恢复就把 `export PATH="$HOME/Documents/Forge/pith/gcloud/google-cloud-sdk/bin:$PATH"` 加回去（但那个文件夹已经不在了）。
5. **旧的 `~/.local/bin/pith`**（2.0.5 的命令行，3.0.0 删了这个功能）还在，不要就删这一个文件。
6. **3.1.0 第 8 期前要的**：ChatGPT、Claude、Gemini 的官方导出包各一份放 `~/Documents/Sandbox/`。
7. **留下的测试数据**：`local/acceptance-*`（约 1.3 GB）、`local/realwin-2.0.3/`、`local/tmp/phase16/`、`~/Documents/Sandbox/pith-acceptance/`，都不进 Git，不要就删。
8. **以前留下、还没做的**：废纸篓里 `personal-engine-studio-2026-12-02`、`peck-cleanup-2026-12-02`、四个 Peck 残留文件夹、`personal-cli-studio-2026-12-03`（含 4 笔没推的提交）看一眼再清空；钥匙串里的「Peck API」；`~/.codex/config.toml` 里 26 处 Peck 项目的信任记录；GitHub 上的旧引擎仓库。

## 已知的、没做的

- **Studio**：阅读器另存副本、知识库转进文献库时，外层事务失败会留一个没人认的文件；换了 Studio 位置要重开 Pith，本机服务才指过去；外面挪了文件靠启动时和用到时扫一遍认回来（不是即时）。
- **界面小事**：找不到本机模型时，设置 › 知识库与检索 里同一句提示出现两次；知识库记录的种类里还列着概念卡、调查报告、WonderLab 作品（建不出来了）；`.pl-card` 这些还没换成 Design System 的 `pith-tile`（四个组件待批）；本机转的 PDF 分段粗。
- **引擎工具的说明没瘦**：每次请求的工具说明很长（没重新量）；等引擎 1.3.0 的工具开关。
- **Word**：排版 Agent 没开引擎新补的几样（去留 3.3.0 第 1 期问）；Word 开着的改动卡只在这一回里等，卡换成「先关 Word」时勾的状态回到全勾，锁文件只认 `~$`，没在真 Word 上走过。
- **引用编号**：紧挨在英文字母、数字后面的 `[3]`（`GDP[3]`）不当引用；表格文件变了重种，旧回答指着旧块的页边注显示「原文不在了」；表格超过 2 万行只种前面的。
- **文献入库**：网址只认里面的 DOI、arXiv 号，不取网页；不读 XMP；补全默认直接改（能撤）；用「先写新文件再替换」存标注的软件，盯着的文件夹会再收一次；入库只收 PDF。
- **对话**：对话里只能读给过的网址，不能搜（3.4.0 来）；最近 3 次工具结果本身就过台阶的收不下去；跨支时「撤销这一回」只认这一支最近的一回；`@` 读回来最多 24000 字。
- **权限**：`kb_add` 只认网址和项目里的文件；在文献库 ⌘Z 撤了以后对话里那一行要点一下才变灰；有角色在用的预设删不掉。
- **项目**：超过 30 天的撤销不了；`.gitignore` 忽略着的文件不进快照。
- **钱和模型**：记账写不进时回答被丢掉；Meta、阶跃、Kimi 没在真接口上跑过；Qwen4-Max 缓存读价、Kimi 最大输出、DeepSeek 闲时半价先按保守的填；Gemini 4 的 long decode 没接。
- **读文件和知识库**：本机 PDF 不存读到哪；EPUB 只认 `<img>`，网上的图种的时候不下载；网页文献页和本机 PDF 是同一篇、都没有 DOI 时是两条。

## 下一轮

1. 等站主说「进入下一期」：**3.1.0 第 2 期「笔记」**，由 Opus 会话做。先读 `CLAUDE.md`、本文件、`ROADMAP.md`「3.1.0 起怎么做」「3.0.0 留给后面的」（`Notes/` 的快照已经能拍）和 3.1.0 那张表的第 2 行、简报第六节和第二节第 4 条。
2. 版本号已经是 3.1.0；每期做完停下，不装正式版。
