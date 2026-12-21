# 视觉

方案来源及同步规矩见 CLAUDE.md 规则 9，接法见 `src/vendor/pith/DESIGN.md`。

## 规矩

- 用别家方案（如 Pomelo 的）复制成 `pith-wonder-<名字>`，原方案的许可限制跟着走（如 Pomelo 的系统字体不能打包进导出）。
- 颜色、字号、时长、曲线只从方案变量取；状态色用语义变量（`--success`、`--warning`、`--highlight-*`）。阅读器的标注色是 Zotero 那 8 种（`src/reader/colors.ts`），不跟方案走。
- 字号只用方案的字号阶（`var(--text-*)` 或 `.t-*`），不写死；`src/styles/tokens.test.ts` 守着，例外登记在测试里并在那一行写为什么。
- 动画都要有减弱动效下的终态；转圈用 `st-spin`；设置行的开关用 `Switch`；状态圆点、进度条、空状态各一套，别另造。
- 配色和明暗记在本机 localStorage，不进库、不进导出。
- 新图标、新手画图形先给站主看再同步（规则 9「每次同步要站主说一声」）。
- Pith 不再用的图形留在 Atelier 方案里、标「暂不用」，只是不再进同步清单（`sync.json`），文件不删（站主 2026-12-14 定）。以后要用就加回同步清单。
- Pith 不再用的控件直接从 Atelier 方案移除（2026-12-18 站主定）：控件共用 bundle.css，退役类会盖住同名类（Tile 的 pith-chip 曾盖过输入框）。
- 中文用系统字体不打包；两套配色共用 App 图标；顶栏悬停每次都演；不设危险色，删除和报错借第二色。

## 换配色的水面

- 招牌时刻（站主定）：Rust `app_snapshot`（WKWebView `takeSnapshot`，原始像素）→ 前端 `app/water.ts` 的 WebGL2 画布盖住页面再换色；拍不到或没 WebGL 退回 View Transitions 洇开。
- 画布盖着时不再拍新样子（会拍到画布自己），所以新样子那一侧不晃，是有意的。

## 坑

- **动效卡不卡必须在 WebKit 里量**（`scripts/webkit-perf.swift`，`docs/testing.md`「性能探针」），无头 Chrome 量不出来。
- 衬线字（Newsreader + 宋体后备）的胶囊、标签行框居中以 WebKit 里量的为准，Chrome 排中文后备字体不一样。
- 窄窗口藏列不用 `@container`：WebKit 的容器查询管不到粘顶的表头，改用 ResizeObserver 量宽度写 `data-w`。
