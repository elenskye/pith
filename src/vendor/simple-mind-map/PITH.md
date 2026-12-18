# Pith 维护记录

这份源码来自 [simple-mind-map 0.14.0-fix.3](https://github.com/wanglin2/mind-map)，按 [MIT 许可证](LICENSE) 复制并由 Pith 维护。

## Pith 改过的地方

- `VERSION` 记录上游版本。`src/core/command/Command.js` 从该文件读取版本号，供库的历史数据使用。
- `index.d.ts` 和 `src/plugins/RichText.d.ts` 声明 Pith 使用的构造选项、渲染树、视图和 RichText 接口。
- `src/constants/constant.js` 和 `src/core/render/Render.js` 注册括号图、Pith 竖向时间线两个布局。
- `src/layouts/LogicalStructure.js` 接入 Pith 版逻辑图的左右间距、居中排布与连接点。`src/layouts/OrganizationStructure.js` 接入一级横排和后续缩进竖排的 Pith 版组织图。
- `src/layouts/PithBrace.js` 加入括号图。一个子主题用曲线，多个子主题共用带尖的括号。`src/layouts/PithTimeline.js` 加入根下主线、圆点和横向分支。
- `src/layouts/Pith.js` 共用上面五种布局的排版和连线路径，坐标保留到 SVG 绘制层。游离主题的子树独立排版，位置以中心主题的中心为原点。逻辑图的线可用曲线和圆角折线，主题移动时可按插值坐标重画路径。
- `src/layouts/MindMap.js`、`src/layouts/Fishbone.js`、`src/layouts/Timeline.js` 沿用库的双侧、交错鱼骨、横排时间线布局。Pith 模式下由 `src/layouts/Pith.js` 排开游离主题、放置带坐标的主题并按插值坐标画线，颜色、线宽与间距由画布主题传入。鱼骨图支持镜像方向，概要跟随同一侧。横向贯穿时间线复用库的交错变体。
- `src/layouts/Pith.js` 加同级对齐和自动平衡（`opt.pith.align`、`opt.pith.balance`，`index.d.ts` 里声明）：逻辑图、括号图每层起点 = 上一层最宽主题的外缘 + 层间距；组织结构图各列的竖排从同一条线开始；思维导图按 `balance` 返回的左右重分一级分支（连同子树），按方向计算横坐标，再重算两侧高度。对齐和分支量高的规则见[架构](../../../docs/architecture.md#思维导图)。
- `src/layouts/Base.js` 将上述三种布局的 Pith 根节点中心设为坐标原点。思维导图排版时各侧的枝数由主题的渲染方向决定，游离主题不计入两侧的高度。
- `src/core/render/node/MindMapNode.js` 把 Pith 节点线交给相应布局，并让 Pith 容器接管节点指针事件。`src/core/event/Event.js` 在 Pith 模式停用库原有的画布指针监听，交给编辑器处理拖拽和平移。
- `src/core/render/node/nodeLayout.js` 支持 Pith 的最小框尺寸、文字内边距和垂直对齐，原文编号紧跟标题。`src/core/render/node/Shape.js` 限制圆角半径并支持胶囊。`src/core/render/node/Style.js` 给 Pith 节点图标传递主题文字色；标签文字用传入的颜色（原来写死白色）。
- `src/core/render/node/nodeGeneralization.js` 让 Pith 概要节点沿用传入 UID。`src/layouts/Base.js` 在概要的 UID 顺序改变时更新实例，避免撤销或删除后沿用旧概要的 UID。
- `src/plugins/RichText.js` 移除 Snow CSS 导入。Pith 使用无边框无底的 Quill 编辑层，接入画布缩放、失焦提交、Esc 取消、Enter 提交、Tab 加子主题及输入法事件。向 Pith 编辑器交回标题和结束方式，由编辑器记录历史。保留 Quill 的编辑快捷键和原位编辑逻辑。
- `src/plugins/RichText.js` 的编辑层不用 `transform: scale` 跟画布缩放（WebKit 把这一层按 1 倍画好再放大，字是糊的）：正文那层 `.ql-editor` 用 `zoom`，外层的宽高乘比例（`pithScaleEdit`）。改字时给画布挂 `smm-text-editing`（Pith 用它藏选中框）。
- `src/core/render/Render.js` 在 Pith 模式同步测量输入中的文字，随渲染更新编辑框位置。`src/plugins/RichText.js` 的 `updateTextEditNode` 在原文字藏着时先显示再量，量不到就不挪。`index.js` 销毁时清理待执行的渲染定时器。
- 没用到的插件和工具不带：`src/plugins/` 只留 `RichText`（联系线、外框、拖动、键盘、搜索、框选、触摸由 Pith 的编辑器自己做），`src/utils/` 去掉 `AutoMove`、`simulateCSSBackgroundInCanvas`。
- `src/constants/defaultOptions.js` 去掉已删插件独用的默认配置，库内仍读取的保留。
- `src/layouts/Pith.js` 的组织图竖列为概要留出高度；思维导图量分支时跳过独立定位的后代。
