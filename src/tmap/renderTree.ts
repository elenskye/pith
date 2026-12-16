// 渲染树：读主题色、布局配置、建渲染树、前缀和编号签，排完以后的重排动画和选中、收起的装饰
import type { Layout, PithOptions, RenderData, RenderNode, RenderTree } from "../vendor/simple-mind-map/index.js";
import questionMark from "../vendor/pith/marks/markers/question.svg?raw";
import starMark from "../vendor/pith/marks/markers/star.svg?raw";
import { drawAnnotations, rangeOf } from "./annotations";
import { ease, fitView, reveal } from "./camera";
import type { MapEditor } from "./editor";
import { avoid } from "./gestures";
import { balanceSides, branchBox, placeDetached, type Box, type Side } from "./layout";
import { inkOn } from "./ops";
import { passageBadges } from "./refs";
import { escapeHtml, topicNumber, type Line, type Marker, type Point, type Structure, type Swatch, type Topic } from "./xmind";

declare module "../vendor/simple-mind-map/index.js" {
  interface RenderData {
    pithPassages?: { number: number; ref: string }[];
  }
}

const layouts: Record<Structure, Layout> = {
  right: "logicalStructure", left: "logicalStructureLeft", org: "organizationStructure", time: "pithTimeline", brace: "pithBrace",
  map: "mindMap", fish: "fishbone", timeline: "timeline",
};
const markerSvg = { "symbol-question": questionMark, "star-purple": starMark };
export const safeHref = (href: string) => /^(https?:\/\/|mailto:)/i.test(href);

// XMind 只认 #rrggbb：变量的值可能是 rgb()、color-mix()，经画布换成十六进制。
let colorProbe: CanvasRenderingContext2D | null | undefined;
function hexColor(value: string) {
  colorProbe ??= document.createElement("canvas").getContext("2d");
  if (!colorProbe || !value) return value;
  colorProbe.fillStyle = "#000000";
  colorProbe.fillStyle = value;
  const out = String(colorProbe.fillStyle);
  return out.startsWith("#") ? out : value;
}

export function readTheme(el: HTMLElement, line: Line) {
  const css = getComputedStyle(el);
  const raw = (name: string) => css.getPropertyValue(name).trim();
  const val = (name: string) => name.startsWith("--color-") ? hexColor(raw(name)) : raw(name);
  const n = (name: string) => parseFloat(val(`--tm-${name}`));
  const page = val("--color-page"), text = val("--color-text"), border = val("--color-line-2"), ink = val("--color-accent");
  const raised = val("--color-raised"), secondary = val("--color-text-2"), tint = val("--color-tint");
  const sans = val("--font-sans"), serif = val("--font-serif");
  const fishboneDeg = n("fish-angle");
  const pith: PithOptions = { page, border, ink, line, lineWidth: n("line-width"), spineWidth: n("spine-width"), tickRadius: n("tick-radius"), spineOffset: n("spine-offset"), timeOffset: n("time-offset"), timeTop: n("time-top"), timeGap: n("time-gap"), orgGap: n("org-gap"), orgIndent: n("org-indent"), orgFirstGap: n("org-first-gap"), orgStackGap: n("gap-y"),
    fishSide: 1, fishSlope: Math.tan(fishboneDeg * Math.PI / 180), ribIndent: n("rib-indent"), detachedX: n("detached-x"), detachedY: n("detached-y") };
  const theme = {
    backgroundColor: page, showLineMarker: false, iconSize: n("mark-size"), lineColor: ink, lineWidth: pith.lineWidth,
    generalizationLineColor: ink, generalizationLineWidth: pith.lineWidth,
    generalizationLineMargin: n("annotation-pad"), generalizationNodeMargin: n("summary-gap"),
    root: { fontFamily: serif, fontSize: n("root-font"), fontWeight: 600, color: page, fillColor: text },
    second: { fontFamily: serif, fontSize: n("branch-font"), fontWeight: 400, color: text, fillColor: raised, marginX: n("branch-gap-x"), marginY: n("branch-gap-y") },
    node: { fontFamily: sans, fontSize: n("leaf-font"), fontWeight: 400, color: secondary, fillColor: "transparent", marginX: n("gap-x"), marginY: n("gap-y") },
    generalization: { fontFamily: sans, fontSize: n("leaf-font"), fontWeight: 400, color: text, fillColor: raised },
  };
  const chart = [1, 2, 3, 4, 5].map((index) => val(`--color-chart-${index}`));
  return { pith, theme, n, text, secondary, tint, raised, chart, fishboneDeg, paper: { page, raised, tint },
    swatch: (value: Swatch) => typeof value === "number" ? chart[value - 1] : value === "none" ? "none" : val(`--color-${value}`) };
}

export function layoutOf(editor: MapEditor): Layout {
  return editor.structure === "timeline" && editor.tree.variant === "through" ? "timeline2" : layouts[editor.structure];
}

export function applyAppearance(editor: MapEditor) {
  const { background, backgroundColor } = editor.tree;
  editor.el.style.backgroundColor = background ? editor.look.paper[background] : backgroundColor ?? "";
}

export function layoutOptions(editor: MapEditor) {
  const { pith } = editor.look;
  const spacing = editor.compact ? .65 : 1;
  const balance = editor.structure === "map" && editor.balanced
    ? (heights: number[], gap: number) => balanceSides(heights, gap, editor.tree.variant === "anticlockwise") : undefined;
  return { ...pith, line: editor.line, page: editor.el.style.backgroundColor || pith.page, fishSide: editor.tree.variant === "rightHeaded" ? -1 : 1,
    align: editor.align && editor.alignable, balance,
    orgGap: pith.orgGap * spacing, orgIndent: pith.orgIndent * spacing, orgFirstGap: pith.orgFirstGap * spacing,
    orgStackGap: pith.orgStackGap * spacing, timeTop: pith.timeTop * spacing, timeGap: pith.timeGap * spacing };
}

export function layoutTheme(editor: MapEditor) {
  const { theme } = editor.look;
  if (!editor.compact) return theme;
  const { second, node } = theme;
  return { ...theme, second: { ...second, marginX: second.marginX * .65, marginY: second.marginY * .65 },
    node: { ...node, marginX: node.marginX * .65, marginY: node.marginY * .65 } };
}

export function buildRenderTree(editor: MapEditor): RenderTree {
  const { n, pith, raised, chart, tint, secondary, swatch } = editor.look;
  const sourceNumbers = new Map(editor.sources.map((source, index) => [source, index + 1]));
  const render = (topic: Topic, depth: number, branch: number | undefined, detached = false, summary = false, number = "", dir?: RenderData["dir"]): RenderTree => {
    const { style, image } = topic;
    const branchColor = topic.branchColor ?? branch;
    const color = branchColor ? chart[branchColor - 1] : undefined;
    const underline = style.shape ? style.shape === "line" : !summary && depth > 1;
    const radius = n(depth === 0 ? "root-radius" : "box-radius");
    const defaults = summary ? editor.look.theme.generalization : depth === 0 ? editor.look.theme.root : depth === 1 ? editor.look.theme.second : editor.look.theme.node;
    const rawImage = image ? editor.options.images.url(image.src) : undefined;
    const fillColor = (topic.fill === undefined ? style.fill : swatch(topic.fill)) ?? (underline ? "transparent" : depth === 0 ? editor.look.text : raised);
    const data: RenderData = {
      uid: topic.uid, text: topic.html ?? topic.title.split("\n").map((text) => `<p>${escapeHtml(text) || "<br>"}</p>`).join(""), richText: true, expand: true,
      pithPosition: depth && detached ? (topic.position ?? editor.detachedLayout.get(topic.uid)) : depth && editor.tree.free ? topic.position : undefined, pithDetached: detached, pithUnderline: underline, pithLine: style.line, dir,
      pithMinWidth: n(depth < 2 ? "box-min" : "leaf-min"), pithMinHeight: n(depth === 0 ? "root-height" : depth === 1 ? "branch-height" : "leaf-height"),
      paddingX: n(depth === 0 ? "root-pad" : depth === 1 ? "branch-pad" : underline ? "leaf-pad" : "box-pad"),
      paddingY: n("text-pad-y"), borderRadius: style.shape === "pill" ? -1 : radius,
      borderWidth: style.borderWidth ?? (depth > 0 && !underline ? n("border-width") : 0),
      borderColor: (topic.border === undefined ? style.borderColor : swatch(topic.border)) ?? color ?? pith.border,
      fillColor,
      fontFamily: style.fontFamily ?? defaults.fontFamily, fontSize: style.fontSize ?? defaults.fontSize,
      fontWeight: style.fontWeight ?? defaults.fontWeight, fontStyle: style.fontStyle,
      color: style.color ?? (depth === 0 && underline ? editor.look.text : inkOn(fillColor === "none" || fillColor === "transparent" ? "" : hexColor(fillColor), defaults.color, [editor.look.paper.page, editor.look.text])),
      lineColor: (topic.branchColor !== undefined ? color : style.lineColor) ?? color ?? pith.ink, lineWidth: style.lineWidth,
      customTextWidth: topic.width && topic.width > 0 ? topic.width : undefined,
      image: rawImage || undefined, imageSize: rawImage ? { custom: true, width: image?.width || n("image-width"), height: image?.height || n("image-height") } : undefined,
      hyperlink: topic.href && safeHref(topic.href) ? topic.href : undefined, note: topic.note || undefined,
      pithMarkers: Object.keys(markerSvg).filter((marker) => topic.markers.includes(marker)), pithNumber: number,
      pithPassages: passageBadges(topic.refs, editor.refSources, sourceNumbers),
      tag: topic.labels.map((text) => ({ text, style: { fill: tint, color: secondary, fontSize: n("tag-font"), height: n("tag-height") } })),
    };
    if (!topic.folded && topic.attached.length) {
      data.generalization = topic.summaries.flatMap((spec) => {
        const range = rangeOf(spec.range);
        const item = topic.summary.find((summaryTopic) => summaryTopic.uid === spec.topicId);
        if (!item || !range || range[0] > range[1] || range[1] >= topic.attached.length) return [];
        return [{ ...render(item, 2, branchColor, false, true).data, range }];
      });
    }
    const children = topic.folded ? [] : topic.attached.map((child, index) => {
      let side: RenderData["dir"];
      if (depth === 0 && editor.structure === "map" && !editor.balanced) {
        const { rightNumber } = editor.tree;
        if (rightNumber !== undefined) side = index < rightNumber ? "right" : "left";
      }
      return render(child, depth + 1, depth === 0 && editor.palette === "branches" ? index % 5 + 1 : branchColor,
        false, false, topicNumber(topic.numbering, index, number), side);
    });
    const islands = topic.detached.map((child) => render(child, 1, undefined, true));
    return { data, children: [...children, ...islands] };
  };
  return { ...render(editor.tree.root, 0, undefined), smmVersion: "0.14.0-fix.3" };
}

export function prefix(editor: MapEditor, node: RenderNode) {
  const markers = node.getData("pithMarkers") ?? [];
  const number = node.getData("pithNumber");
  const root = node.layerIndex === 0 && !node.isGeneralization;
  if (!root && !markers.length && !number) return null;
  const { n } = editor.look;
  const el = document.createElement("div");
  el.className = `tm-prefix${root ? " tm-prefix-root" : ""}`;
  if (root) {
    el.style.setProperty("--marker-ink", node.getData("color") ?? "");
    const fill = node.getData("fillColor");
    if (fill && fill !== "none") el.style.setProperty("--marker-paper", fill);
    const dot = document.createElement("i");
    dot.className = "tm-root-dot";
    el.append(dot);
  }
  for (const marker of markers) el.insertAdjacentHTML("beforeend", markerSvg[marker as Marker]);
  let width = (root ? n("root-leading") : 0) + markers.length * n("mark-step") - n("content-gap");
  if (number) {
    const label = document.createElement("span");
    label.className = "tm-number";
    label.textContent = number;
    label.style.color = node.getData("color") ?? "";
    editor.el.append(label);
    width += label.offsetWidth + n("content-gap");
    el.append(label);
  }
  return { el, width, height: n("mark-size") };
}

export function refBadges(editor: MapEditor, node: RenderNode) {
  const refs = node.getData("pithPassages");
  if (!refs?.length) return null;
  const { n } = editor.look;
  const el = document.createElement("div");
  el.className = "tm-refs";
  for (const { number, ref } of refs) {
    const badge = document.createElement("button");
    badge.type = "button";
    badge.dataset.tmRef = ref;
    badge.setAttribute("aria-label", ref);
    badge.className = number ? "ref" : "ref is-missing";
    if (number) badge.textContent = String(number);
    badge.addEventListener("click", (event) => { if (event.detail === 0) editor.options.onPassage(ref, editor.editSignal); });
    el.append(badge);
  }
  return { el, width: n("ref-inset") + refs.length * n("ref-size") + (refs.length - 1) * n("content-gap"), height: n("ref-size") };
}

export function showNote(editor: MapEditor, text: string, x: number, y: number, node: RenderNode) {
  editor.notes.textContent = text;
  editor.notes.hidden = false;
  const rect = node.group.node.getBoundingClientRect();
  const inset = editor.look.n("menu-inset"), gap = editor.look.n("ring-pad");
  editor.notes.style.left = `${Math.max(inset, Math.min(x, innerWidth - editor.notes.offsetWidth - inset))}px`;
  const below = Math.max(y, rect.bottom + gap);
  editor.notes.style.top = `${below + editor.notes.offsetHeight < innerHeight - inset ? below : Math.max(inset, rect.top - editor.notes.offsetHeight - gap)}px`;
}

/** 没摆过位置的游离主题压住主树或别的游离主题时，算一组只用于显示的避让坐标再排一次 */
function repositionDetached(editor: MapEditor, root: RenderNode) {
  editor.detachedSettled = true;
  const unpositioned: { uid: string; center: Point; box: Box }[] = [];
  const obstacles: Box[] = [{ left: root.left, top: root.top, right: root.left + root.width, bottom: root.top + root.height }];
  const visitBranch = (node: RenderNode) => {
    const detached = !!node.getData("pithDetached");
    if (detached && !editor.topics.get(node.uid)?.topic.position) {
      unpositioned.push({
        uid: node.uid,
        center: { x: node.left + node.width / 2, y: node.top + node.height / 2 },
        box: branchBox(node),
      });
    } else {
      obstacles.push(branchBox(node));
    }
    const collectIndependent = (current: RenderNode) => {
      for (const child of current.children) {
        if (child.getData("pithDetached") || child.getData("pithPosition")) visitBranch(child);
        else collectIndependent(child);
      }
    };
    collectIndependent(node);
  };
  for (const child of root.children) visitBranch(child);
  if (!unpositioned.length) return false;
  const moved = placeDetached(obstacles, unpositioned, editor.look.n("branch-gap-y"));
  if (!moved.size) return false;
  editor.detachedLayout = moved;
  editor.redraw(false);
  return true;
}

export function afterRender(editor: MapEditor) {
  const root = editor.map.renderer.root;
  if (!root) return;
  if (!editor.detachedSettled && !editor.map.richText.showTextEdit && repositionDetached(editor, root)) return;
  if (editor.avoidNext && avoid(editor, root, editor.avoidNext)) return;
  const old = editor.nodes;
  const from = new Map<string, Point>();
  old.forEach((node, uid) => {
    if (node.pithMotion) from.set(uid, node.pithMotion);
    else if (editor.previousPositions.has(uid)) from.set(uid, editor.previousPositions.get(uid)!);
  });
  cancelAnimationFrame(editor.animation);
  editor.relayoutTiming?.cancel();
  old.forEach((node) => { node.pithMotion = undefined; node.group?.opacity(1); });
  editor.nodes = new Map();
  const visit = (node: RenderNode) => {
    editor.nodes.set(node.uid, node);
    node.group.attr("data-tm-topic", node.uid);
    node.children.forEach(visit);
    node._generalizationList.forEach(({ generalizationNode }) => visit(generalizationNode));
  };
  visit(root);
  for (const id of editor.selected) if (!editor.nodes.has(id)) editor.selected.delete(id);
  if (editor.ensureSelection) {
    editor.ensureSelection = false;
    if (!editor.selected.size && editor.nodes.has(root.uid)) editor.selected.add(root.uid);
  }
  decorate(editor);
  editor.options.onSelect(editor.selection());
  const end = new Map([...editor.nodes].map(([uid, node]) => [uid, { x: node.left, y: node.top }]));
  editor.previousPositions = end;
  editor.notes.hidden = true;
  drawAnnotations(editor);
  const fit = editor.fitNext;
  if (fit) { editor.fitNext = false; fitView(editor, old.size > 0); }
  const editing = editor.map.richText.showTextEdit;
  if (editor.animateNext && !editor.reduced.matches && from.size && !editing) {
    const starts = new Map<RenderNode, { point: Point; fresh: boolean }>();
    editor.nodes.forEach((node, uid) => {
      if (uid === editor.editNext) return;
      const point = from.get(uid) ?? (node.parent && from.get(node.parent.uid));
      if (point && (point.x !== node.left || point.y !== node.top)) starts.set(node, { point, fresh: !from.has(uid) });
    });
    const timing = editor.el.animate([{ opacity: 1 }, { opacity: 1 }], { duration: 420, easing: ease });
    const frame = () => {
      const t = timing.effect?.getComputedTiming().progress ?? 1;
      starts.forEach(({ point, fresh }, node) => {
        const next = { x: point.x + (node.left - point.x) * t, y: point.y + (node.top - point.y) * t };
        node.pithMotion = t < 1 ? next : undefined;
        node.group.transform({ translate: [next.x, next.y] });
        if (fresh) node.group.opacity(t);
      });
      root.renderLine(true);
      drawAnnotations(editor);
      if (t < 1 && timing.playState !== "finished") editor.animation = requestAnimationFrame(frame);
      else timing.cancel();
    };
    editor.relayoutTiming = timing;
    starts.forEach(({ point, fresh }, node) => {
      node.pithMotion = point;
      node.group.transform({ translate: [point.x, point.y] });
      if (fresh) node.group.opacity(0);
    });
    root.renderLine(true);
    drawAnnotations(editor);
    editor.animation = requestAnimationFrame(frame);
  } else {
    editor.nodes.forEach((node) => node.group.transform({ translate: [node.left, node.top] }).opacity(1));
  }
  editor.animateNext = false;
  if (editor.editNext) {
    const id = editor.editNext;
    editor.editNext = undefined;
    editor.openEdit(id, true);
  }
  if (editor.revealNext) {
    const id = editor.revealNext;
    editor.revealNext = undefined;
    if (!fit) reveal(editor, id);
  }
  if (editor.restoreFocus) {
    editor.restoreFocus = false;
    if (!document.activeElement || document.activeElement === document.body) editor.el.focus({ preventScroll: true });
  }
}

export function stopRelayout(editor: MapEditor) {
  cancelAnimationFrame(editor.animation);
  editor.relayoutTiming?.cancel();
  editor.nodes.forEach((node) => {
    if (!node.pithMotion) return;
    node.pithMotion = undefined;
    node.group.transform({ translate: [node.left, node.top] }).opacity(1);
  });
  editor.map.renderer.root?.renderLine(true);
  drawAnnotations(editor);
}

export function decorate(editor: MapEditor) {
  const { n, pith } = editor.look;
  editor.nodes.forEach((node, uid) => {
    const topic = editor.topics.get(uid)?.topic;
    if (!topic) return;
    const group = node.group;
    group.node.classList.toggle("tm-source-dim", !!editor.highlight && !topic.refs.some((ref) => editor.refSources.get(ref) === editor.highlight));
    group.findOne(".tm-node-decor")?.remove();
    const decor = group.group().addClass("tm-node-decor");
    const underline = node.getData("pithUnderline");
    const r = topic.style.shape === "pill" ? node.height / 2 : underline ? n("box-radius") : node.getData("borderRadius") ?? n("box-radius");
    if (underline) decor.line(0, node.height, node.width, node.height).stroke({
      color: topic.border === undefined ? topic.style.borderColor ?? node.getData("lineColor") ?? pith.ink : editor.look.swatch(topic.border),
      width: topic.style.borderWidth ?? pith.lineWidth, opacity: .75, linecap: "round",
    }).attr("pointer-events", "none");
    const active = editor.selected.has(uid);
    if (active) {
      const pad = n("ring-pad");
      decor.rect(node.width + pad * 2, node.height + pad * 2).move(-pad, -pad).radius(r + pad)
        .addClass("tm-ring").attr("pointer-events", "none");
      const handle = n("width-handle");
      decor.rect(handle, node.height).move(node.width - handle / 2, 0).addClass("tm-width-handle").attr("data-tm-width", uid);
    }
    if (!topic.attached.length || (!active && !topic.folded)) return;
    const growsLeft = editor.structure === "left" || (editor.structure === "map" && node.dir === "left")
      || (editor.structure === "fish" && editor.tree.variant === "rightHeaded" && !node.getData("pithDetached"));
    let x = growsLeft ? -n("fold-gap") : node.width + n("fold-gap");
    let y = underline ? node.height : node.height / 2;
    if (editor.structure === "org" || (editor.structure === "time" && (node.layerIndex === 0 || node.getData("pithDetached")))) {
      x = editor.structure === "time" ? pith.spineOffset : node.layerIndex === 0 || node.getData("pithDetached") ? node.width / 2 : n("org-fold-x");
      y = node.height + n("fold-bottom");
    }
    if (editor.structure === "timeline" && node.layerIndex > 0 && !node.getData("pithDetached")) {
      x = node.width * pith.ribIndent;
      y = node.dir === "top" && node.layerIndex === 1 ? -n("fold-bottom") : node.height + n("fold-bottom");
    }
    const fold = decor.group().translate(x, y).addClass("tm-fold").attr({ "data-tm-fold": uid, role: "button", "aria-label": topic.folded ? "展开" : "收起" });
    fold.circle(n("fold-size")).center(0, 0);
    if (topic.folded) fold.plain(String(topic.attached.length)).attr({ x: 0, y: .5 });
    else fold.line(-n("fold-minus"), 0, n("fold-minus"), 0);
  });
}

/** 思维导图此刻各枝在哪边 */
export function renderedSides(editor: MapEditor) {
  const root = editor.nodes.get(editor.tree.root.uid);
  const branches = root?.children.filter((child) => !child.getData("pithDetached")) ?? [];
  return new Map<string, Side>(branches.map((child) => [child.uid, child.dir === "left" ? "left" : "right"]));
}
