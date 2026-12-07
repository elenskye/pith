# poc/word-addin

Word 动态引用的早期原型（Phase 0-B，Office.js + citeproc-js），正式的 Word 引文在 `crates/docx-engine` 和 `src-tauri`。现在只作 Office.js 路线的备用，`pnpm check` 里跑它的检查。

三条路共用 `src/` 的数据格式与刷新逻辑：docx 直写（`docx/rl-docx.ts`，实测通过）、Word 宏（`vba/`，实测通过）、Office.js 任务窗格（`src/taskpane.ts`、`manifest.xml`，**本机 Word 16.114 侧载被忽略，没实测过**，只过了类型检查和构建）。

## 数据格式

- 引文：行内内容控件，tag `rl:cite:<引文ID>`，内容锁定；参考文献表：块级内容控件，tag `rl:bibliography`。
- 数据：一个 Custom XML Part，命名空间 `urn:research-lab:citations:v1`，内含 JSON（样式、每处引文的文献与页码、文献快照）；带版本号，版本比程序新时只读不改。
- Zotero 的域（`ADDIN ZOTERO_ITEM …`）只读识别，不改。

## 命令

```bash
pnpm install
pnpm check    # tsc --noEmit + node:test 单测
node docx/rl-docx.ts seed|refresh|verify ...   # Word 外生成、刷新、校验，输出放 ../../local/tmp/
```

## 坑

- Word 宏路线：桥接脚本（`vba/install-word-bridge.sh`，只写 `~/Library/Application Scripts/com.microsoft.Word/ResearchLab.scpt`）在 `~/Documents` 下时 macOS 要给 Word「文稿」权限；Mac 版 VBA 输入框不能显示中文；每次开 .docm 都要点「启用宏」。
- Office.js 路线：Word for Mac 要求 HTTPS 加载项地址，证书放 `local/certs/`，由站主自己在钥匙串里设信任；`manifest.xml` 要放进 `~/Library/Containers/com.microsoft.Word/Data/Documents/wef/`，但本机 Word 不读这个文件夹。
