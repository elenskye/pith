import assert from "node:assert/strict";
import { readFileSync, statSync } from "node:fs";
import { registerHooks } from "node:module";
import { extname } from "node:path";
import test from "node:test";

const vendor = new URL("../vendor/simple-mind-map/", import.meta.url);
const hooks = registerHooks({ resolve(specifier, context, next) {
  if (context.parentURL?.startsWith(vendor.href) && specifier.startsWith(".") && !extname(specifier)) {
    const url = new URL(specifier, context.parentURL);
    return next(url.href + (statSync(url, { throwIfNoEntry: false })?.isDirectory() ? "/index.js" : ".js"), context);
  }
  return next(specifier, context);
} });
// 库初始化只探测全屏 API，几何用例不需要 DOM。
Object.defineProperty(globalThis, "document", { configurable: true, value: { documentElement: {} } });
const { default: MindMap } = await import(new URL("src/layouts/MindMap.js", vendor).href);
const { default: Organization } = await import(new URL("src/layouts/OrganizationStructure.js", vendor).href);
const { defaultOpt } = await import(new URL("src/constants/defaultOptions.js", vendor).href);
Reflect.deleteProperty(globalThis, "document");
hooks.deregister();

class LayoutNode {
  left = 0;
  top = 0;
  height = 20;
  layerIndex = 0;
  parent?: LayoutNode;
  children: LayoutNode[] = [];
  dir?: "left" | "right";
  position?: { x: number; y: number };
  _generalizationNodeHeight = 0;
  _generalizationList: { range: [number, number]; node: LayoutNode; generalizationNode: LayoutNode; generalizationLine: { plot(): void } }[] = [];
  readonly title: string;
  readonly width: number;

  constructor(title: string, width = 40) {
    this.title = title;
    this.width = width;
  }
  getData(key: string) { return key === "dir" ? this.dir : key === "pithPosition" ? this.position : key === "expand" ? true : undefined; }
  hasCustomPosition() { return false; }
  checkHasGeneralization() { return !!this._generalizationList.length; }
  createGeneralizationNode() {}
}

type RenderFixture = { data: { expand: boolean }; node: LayoutNode; children: RenderFixture[]; _node?: LayoutNode };
const fixture = (node: LayoutNode, ...children: RenderFixture[]): RenderFixture => ({ data: { expand: true }, node, children });
const themeConfig = { generalizationLineMargin: 8, generalizationNodeMargin: 20 };

function arrange(prototype: object, tree: RenderFixture, pith: object) {
  const layout = Object.assign(Object.create(prototype), {
    renderer: { renderTree: tree }, mindMap: { opt: { pith }, themeConfig },
    getMarginX: () => 20, getMarginY: () => 8, transformPath: (path: string) => path,
    createNode(data: RenderFixture, parent: RenderFixture | null, root: boolean, depth: number) {
      const node = data._node = data.node;
      node.children = [];
      node.parent = parent?._node;
      node.layerIndex = depth;
      if (root) layout.root = node; else node.parent?.children.push(node);
      return node;
    },
  });
  layout.doLayout(() => {});
  return layout;
}

test("思维导图同级对齐跳过手动定位的宽枝和子树，平衡也跳过独立后代的高度", () => {
  const root = new LayoutNode("中心");
  const a = new LayoutNode("甲"), b = new LayoutNode("乙", 60), wide = new LayoutNode("宽枝", 400);
  const aChild = new LayoutNode("甲子"), bChild = new LayoutNode("乙子"), wideChild = new LayoutNode("宽枝子", 600);
  const fixedChild = new LayoutNode("甲的独立后代");
  fixedChild.height = 200;
  fixedChild.position = { x: 400, y: 450 };
  wide.position = { x: 500, y: 500 };
  a.dir = b.dir = wide.dir = "right";
  const tree = fixture(root, fixture(a, fixture(aChild), fixture(fixedChild)), fixture(wide, fixture(wideChild)), fixture(b, fixture(bChild)));
  for (const balanced of [false, true]) {
    const pith = balanced ? { align: true, balance(heights: number[]) {
      assert.deepEqual(heights, [20, 20, 20]);
      return ["right", "right", "right"];
    } } : { align: true };
    arrange(MindMap.prototype, tree, pith);
    assert.equal(aChild.left, b.left + b.width + 20);
    assert.equal(aChild.left, bChild.left);
    assert.equal(wide.left, wide.position.x - wide.width / 2);
    assert.equal(wideChild.left, wide.left + wide.width + 20);
    assert.equal(fixedChild.top, fixedChild.position.y - fixedChild.height / 2);
  }
});

test("组织图竖列中水运概要的下方留给陆运", () => {
  const root = new LayoutNode("中心主题"), parent = new LayoutNode("三个原因");
  const water = new LayoutNode("水运"), land = new LayoutNode("陆运"), summary = new LayoutNode("运费低");
  const tree = fixture(root, fixture(parent, fixture(water), fixture(land)));
  const pith = { orgIndent: 16, orgGap: 28, orgFirstGap: 10, orgStackGap: 8 };
  arrange(Organization.prototype, tree, pith);
  assert.equal(land.top, water.top + water.height + pith.orgStackGap);
  parent._generalizationList = [{ node: parent, range: [0, 0], generalizationNode: summary, generalizationLine: { plot() {} } }];
  const layout = arrange(Organization.prototype, tree, pith);
  layout.renderGeneralization(parent._generalizationList);
  assert.equal(summary.top, water.top + water.height + themeConfig.generalizationNodeMargin);
  assert.equal(land.top, summary.top + summary.height + pith.orgStackGap);
});

test("挂原文加号沿用导图图标尺寸变量", () => {
  const screen = readFileSync(new URL("MapScreen.tsx", import.meta.url), "utf8");
  const styles = readFileSync(new URL("../styles/tmap.css", import.meta.url), "utf8");
  assert.match(screen, /aria-label="挂原文"[^>]*><Plus\s*\/>/);
  assert.match(styles, /\.tm-picker \.pith-iconbtn > :is\(svg, \.mark\), \.tm-side-btn > \.mark \{\s*width: calc\(var\(--space-4\) \+ var\(--space-1\)\);\s*height: calc\(var\(--space-4\) \+ var\(--space-1\)\);/);
});

test("导图内部函数收回导出，库保留仍被读取的插件相关配置", () => {
  for (const [file, names] of [
    ["gestures.ts", ["keydown", "wheel", "paste", "contextMenu", "doubleClick", "targetNode", "pointerDown", "pointerMove", "finishPointer", "moveTopic", "restoreGesture"]],
    ["camera.ts", ["visibleArea", "moveCamera"]],
    ["annotations.ts", ["annotationRange"]],
  ] as const) {
    const source = readFileSync(new URL(file, import.meta.url), "utf8");
    for (const name of names) assert.match(source, new RegExp(`^function ${name}\\(`, "m"));
  }
  for (const removed of ["rainbowLinesConfig", "outerFramePaddingX", "imgResizeBtnSize"]) assert.equal(removed in defaultOpt, false);
  for (const kept of ["associativeLineIsAlwaysAboveNode", "watermarkConfig", "transformRichTextOnEnterEdit"]) assert.equal(kept in defaultOpt, true);
});
