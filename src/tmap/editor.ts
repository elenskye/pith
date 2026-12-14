import type { Marker as SvgMarker } from "@svgdotjs/svg.js";
import MindMap, { type EditMode, type Layout, type PithOptions, type RenderData, type RenderNode, type RenderTree } from "../vendor/simple-mind-map/index.js";
import RichText from "../vendor/simple-mind-map/src/plugins/RichText.js";
import questionMark from "../vendor/pith/marks/markers/question.svg?raw";
import starMark from "../vendor/pith/marks/markers/star.svg?raw";
import { api, type MapHit as Passage, type MapImageInput } from "@/shared/ipc";
import { passageTitle, refsWithoutSources } from "./refs";
import { applyTopicStyle, escapeHtml, fromXmind, htmlToTitle, newId, newTopic, toXmind, topicNumber, type Background, type BranchColor, type Line, type MapPalette, type MapTree, type Marker, type Point, type Structure, type Swatch, type Topic, type TopicStyle, type TopicStyleUpdate, type XmindSheet } from "./xmind";

MindMap.usePlugin(RichText);

export interface MapImages {
  put(image: MapImageInput): Promise<string>;
  url(src: string): string;
}
export type TopicSelection = {
  uid: string; title: string; style: TopicStyle & { branchColor?: BranchColor }; width?: number;
  root: boolean; detached: boolean; folded: boolean; childCount: number;
  markers: string[]; href?: string; note?: string; labels: string[]; refs: string[];
  fill?: Swatch; border?: Swatch;
};
export type MapHit = { kind: "topic" | "boundary" | "relationship"; id: string };
export type MapContext = MapHit | { kind: "blank" };
type Options = {
  images: MapImages;
  onChange(): void;
  onSelect(selection: TopicSelection[]): void;
  onContext?(hit: MapContext, client: Point, canvas: Point): void;
  onError(message: string): void;
};
type Located = { topic: Topic; parent: Topic | null; kind: "attached" | "detached" | "summary" };
type Gesture = { id: number; start: Point; camera: Point; topic?: RenderNode; width?: number; moved: boolean; touch: boolean; timer?: number; opened?: boolean };
const layouts: Record<Structure, Layout> = {
  right: "logicalStructure", left: "logicalStructureLeft", org: "organizationStructure", time: "pithTimeline", brace: "pithBrace",
  map: "mindMap", fish: "fishbone", timeline: "timeline",
};
const markerSvg = { "symbol-question": questionMark, "star-purple": starMark };
const ease = "cubic-bezier(.23,1,.32,1)";
const directions: Record<string, Point> = { ArrowLeft: { x: -1, y: 0 }, ArrowRight: { x: 1, y: 0 }, ArrowUp: { x: 0, y: -1 }, ArrowDown: { x: 0, y: 1 } };
const center = (node: RenderNode) => ({ x: node.left + node.width / 2, y: node.top + node.height / 2 });
const rangeOf = (value: string): [number, number] | undefined => {
  const match = /^\(\s*(\d+)\s*,\s*(\d+)\s*\)$/.exec(value);
  return match ? [Number(match[1]), Number(match[2])] : undefined;
};
const rangeText = (first: number, last: number) => `(${first},${last})`;
const safeHref = (href: string) => /^(https?:\/\/|mailto:)/i.test(href);
const svgIcon = (path: string) => ({ icon: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${path}</svg>`, style: { size: 15 } });

function locateTopics(root: Topic) {
  const nodes = new Map<string, Located>();
  const visit = (topic: Topic, parent: Topic | null, kind: Located["kind"]) => {
    nodes.set(topic.uid, { topic, parent, kind });
    for (const group of ["attached", "detached", "summary"] as const) topic[group].forEach((child) => visit(child, topic, group));
  };
  visit(root, null, "attached");
  return nodes;
}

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

function readTheme(el: HTMLElement, line: Line) {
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

export class MapEditor {
  private map: MindMap;
  private original: XmindSheet;
  private tree: MapTree;
  private topics: Map<string, Located>;
  private selected = new Set<string>();
  private past: MapTree[] = [];
  private future: MapTree[] = [];
  private nodes = new Map<string, RenderNode>();
  private look: ReturnType<typeof readTheme>;
  private themeObserver: MutationObserver;
  private resizeObserver: ResizeObserver;
  private abort = new AbortController();
  private reduced = matchMedia("(prefers-reduced-motion: reduce)");
  private notes: HTMLDivElement;
  private frames: MindMap["otherDraw"];
  private edges: MindMap["otherDraw"];
  private arrow: SvgMarker;
  private relationFrom?: string;
  private editNext?: string;
  private fitNext = true;
  private animateNext = false;
  private animation = 0;
  private cameraAnimation = 0;
  private gesture?: Gesture;
  private pointers = new Map<number, Point>();
  private pinch?: { center: Point; distance: number };
  private previousTouch?: { uid: string; time: number };
  private previousClick?: { uid: string; time: number };
  private dropTarget?: RenderNode;
  private destroyed = false;
  private loadVersion = 0;
  private draft?: { node: RenderNode; text: string };
  private adjustedView = false;
  private refSources = new Map<string, string>();
  private refsReady: Promise<boolean>;
  private highlight?: string;

  constructor(private el: HTMLElement, sheet: XmindSheet, private options: Options) {
    this.original = structuredClone(sheet);
    this.tree = fromXmind(sheet);
    this.topics = locateTopics(this.tree.root);
    this.look = readTheme(el, this.tree.line);
    this.notes = document.createElement("div");
    this.notes.className = "tm-note pith-panel";
    this.notes.hidden = true;
    const { n } = this.look;
    this.applyAppearance();
    this.map = new MindMap({
      el, data: this.renderTree(), pith: this.layoutOptions(), themeConfig: this.layoutTheme(), layout: this.layout, fishboneDeg: this.look.fishboneDeg,
      customInnerElsAppendTo: el, addHistoryOnInit: false, customCheckEnableShortcut: () => false,
      notShowExpandBtn: true, enableDragModifyNodeWidth: false, isDisableDrag: true, disableMouseWheelZoom: true,
      selectTextOnEnterEditText: true, openRealtimeRenderOnNodeTextEdit: true, hoverRectPadding: 0,
      maxTag: Infinity, textContentMargin: n("content-gap"),
      pithTextCommit: (node, html, mode) => this.finishEdit(node, html, mode),
      createNodePrefixContent: (node) => this.prefix(node),
      createNodePostfixContent: (node) => this.refBadges(node),
      hyperlinkIcon: svgIcon('<path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/>'),
      noteIcon: svgIcon('<path d="M16 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10l6-6V5a2 2 0 0 0-2-2z"/><path d="M15 21v-4a2 2 0 0 1 2-2h4M7 8h10M7 12h6"/>'),
      customHyperlinkJump: (url) => { if (safeHref(url)) void api.openUrl(url).catch(console.error); },
      customNoteContentShow: { show: (text, x, y, node) => this.showNote(text, x, y, node), hide: () => { this.notes.hidden = true; } },
    });
    this.map.command.pause();
    el.append(this.notes);
    this.frames = this.map.draw.group().addClass("tm-frames").back();
    this.edges = this.map.associativeLineDraw.group().addClass("tm-edges");
    this.arrow = this.edges.marker(8, 8, (mark) => { mark.path("M1 1L7 4L1 7").addClass("tm-relationship-arrow"); }).ref(7, 4).orient("auto");
    this.map.on("node_tree_render_end", () => this.afterRender());
    this.map.on("node_text_edit_change", ({ node, text, richText }) => {
      if (!richText || !this.map.richText.showTextEdit) return;
      this.draft = { node, text };
      this.options.onChange();
    });
    this.themeObserver = new MutationObserver(() => {
      this.map.richText.hideEditText();
      this.look = readTheme(el, this.line);
      this.redraw(false, "changeTheme");
    });
    this.themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "data-palette"] });
    this.resizeObserver = new ResizeObserver(() => { if (el.clientWidth && el.clientHeight) this.map.resize(); });
    this.resizeObserver.observe(el);
    const signal = this.abort.signal;
    el.addEventListener("keydown", this.keydown, { signal });
    el.addEventListener("wheel", this.wheel, { signal, passive: false, capture: true });
    el.addEventListener("pointerdown", this.pointerDown, { signal });
    el.addEventListener("pointermove", this.pointerMove, { signal });
    el.addEventListener("pointerup", this.pointerUp, { signal });
    el.addEventListener("pointercancel", this.pointerCancel, { signal });
    el.addEventListener("contextmenu", this.contextMenu, { signal });
    el.addEventListener("dblclick", this.doubleClick, { signal });
    el.addEventListener("paste", this.paste, { signal, capture: true });
    this.refsReady = this.resolveRefs();
  }

  get structure() { return this.tree.structure; }
  set structure(value: Structure) {
    if (value === this.structure) return;
    this.fitNext = true;
    this.change(() => { this.tree.structure = value; });
  }
  private get layout(): Layout {
    return this.structure === "timeline" && this.tree.variant === "through" ? "timeline2" : layouts[this.structure];
  }
  get palette() { return this.tree.palette; }
  set palette(value: MapPalette) { if (value !== this.palette) this.change(() => { this.tree.palette = value; }); }
  get line() { return this.tree.line; }
  set line(value: Line) { if (value !== this.line) this.change(() => { this.tree.line = value; }); }
  get background() { return this.tree.background ?? (this.tree.backgroundColor ? undefined : "page"); }
  setBackground(value: Background) {
    if (value === this.background) return;
    this.change(() => { this.tree.background = value; this.tree.backgroundColor = this.look.paper[value]; });
  }
  get compact() { return this.tree.compact; }
  set compact(value: boolean) { if (value !== this.compact) this.change(() => { this.tree.compact = value; }); }
  get free() { return this.tree.free; }
  set free(value: boolean) { if (value !== this.free) this.change(() => { this.tree.free = value; }); }
  get swatches() { return this.look.swatch; }
  get fontSizes() { return ["leaf-font", "branch-font", "root-font", "large-font"].map(this.look.n); }
  get fonts() { return [this.look.theme.root.fontFamily, this.look.theme.node.fontFamily]; }

  sheet(includeDraft = false) {
    const draft = includeDraft && this.draft;
    const topic = draft && this.topics.get(draft.node.uid)?.topic;
    if (!draft || !topic) return toXmind(this.tree, this.original);
    const title = htmlToTitle(draft.text);
    if (!title.title.trim() || JSON.stringify(title) === JSON.stringify(htmlToTitle(draft.node.getData("text")))) return toXmind(this.tree, this.original);
    const before = { title: topic.title, html: topic.html };
    Object.assign(topic, { title: title.title, html: title.attributedTitle ? draft.text : undefined });
    try { return toXmind(this.tree, this.original); }
    finally { Object.assign(topic, before); }
  }

  commitText() { this.map.richText.hideEditText(); }

  get sources() { return this.tree.sources; }
  get highlightedSource() { return this.highlight; }

  highlightSource(source?: string) {
    this.highlight = source;
    this.decorate();
    this.options.onSelect(this.selection());
  }

  private async resolveRefs() {
    const handles = [...new Set([...this.topics.values()].flatMap(({ topic }) => topic.refs))];
    if (!handles.length) return true;
    const version = this.loadVersion;
    try {
      const found = await api.mapRefs(handles);
      if (this.destroyed || version !== this.loadVersion) return false;
      for (const [ref, source] of Object.entries(found)) if (!this.refSources.has(ref)) this.refSources.set(ref, source);
      this.redraw(false);
      return true;
    } catch {
      return false;
    }
  }

  async setSources(sources: string[]) {
    if (sources.length === this.sources.length && sources.every((source, index) => source === this.sources[index])) return true;
    const removed = new Set(this.sources.filter((source) => !sources.includes(source)));
    const version = this.loadVersion;
    if (removed.size && !await this.refsReady) {
      if (this.destroyed || version !== this.loadVersion) return false;
      this.refsReady = this.resolveRefs();
      if (!await this.refsReady) {
        if (!this.destroyed && version === this.loadVersion) this.options.onError("编号读取失败");
        return false;
      }
    }
    if (this.destroyed || version !== this.loadVersion) return false;
    this.commitText();
    this.change(() => {
      this.tree.sources = sources;
      if (removed.size) for (const { topic } of this.topics.values()) {
        topic.refs = refsWithoutSources(topic.refs, removed, this.refSources);
      }
    });
    return true;
  }

  clearRefs(uid: string) {
    const topic = this.topics.get(uid)?.topic;
    if (topic?.refs.length) this.change(() => { topic.refs = []; });
  }

  pullPassage(uid: string, hit: Passage) {
    const entry = this.topics.get(uid);
    if (!entry || entry.kind === "summary" || !this.sources.includes(hit.source)) return false;
    const { topic } = entry;
    const existing = topic.attached.find((child) => child.refs.includes(hit.passage));
    const learnedSource = this.refSources.get(hit.passage) !== hit.source;
    this.refSources.set(hit.passage, hit.source);
    if (existing) {
      if (topic.folded) this.change(() => {
        topic.folded = false;
        this.selected = new Set([existing.uid]);
      });
      else {
        this.select([existing.uid]);
        if (learnedSource) this.redraw(false);
      }
      return false;
    }
    const child = newTopic(passageTitle(hit.text) || hit.passage);
    child.note = hit.text;
    child.refs = [hit.passage];
    this.change(() => {
      topic.folded = false;
      topic.attached.push(child);
      this.selected = new Set([child.uid]);
    });
    return true;
  }

  topicRect(uid: string) { return this.nodes.get(uid)?.group.node.getBoundingClientRect(); }

  load(sheet: XmindSheet, { keepView = false } = {}) {
    this.stopCamera();
    this.stopRelayout();
    this.clearGesture();
    this.pointers.clear();
    this.pinch = undefined;
    this.map.richText.hideEditText(undefined, "cancel");
    this.original = structuredClone(sheet);
    this.tree = fromXmind(sheet);
    this.past = [];
    this.future = [];
    this.loadVersion++;
    this.relationFrom = undefined;
    this.editNext = undefined;
    this.el.classList.remove("tm-linking");
    if (!keepView) {
      this.selected.clear();
      this.adjustedView = false;
    }
    this.fitNext = !keepView;
    this.highlight = undefined;
    this.refSources.clear();
    this.refresh(false);
    this.refsReady = this.resolveRefs();
  }

  private change(edit: () => void, animate = true) {
    const before = structuredClone(this.tree);
    edit();
    this.past.push(before);
    this.future = [];
    this.refresh(animate);
    this.options.onChange();
  }

  undo() {
    this.map.richText.hideEditText();
    const before = this.past.pop();
    if (!before) return;
    this.future.push(this.tree);
    this.fitNext = before.structure !== this.structure;
    this.tree = before;
    this.refresh();
    this.options.onChange();
  }

  redo() {
    this.map.richText.hideEditText();
    const after = this.future.pop();
    if (!after) return;
    this.past.push(this.tree);
    this.fitNext = after.structure !== this.structure;
    this.tree = after;
    this.refresh();
    this.options.onChange();
  }

  private refresh(animate = true) {
    this.topics = locateTopics(this.tree.root);
    if (this.highlight && !this.sources.includes(this.highlight)) this.highlight = undefined;
    for (const uid of this.selected) if (!this.topics.has(uid)) this.selected.delete(uid);
    if (this.relationFrom && !this.topics.has(this.relationFrom)) this.cancelRelation();
    this.redraw(animate);
    this.options.onSelect(this.selection());
  }

  private redraw(animate: boolean, source?: string) {
    this.animateNext ||= animate;
    this.applyAppearance();
    Object.assign(this.map.opt.pith, this.layoutOptions());
    this.map.opt.fishboneDeg = this.look.fishboneDeg;
    this.map.setThemeConfig(this.layoutTheme(), true);
    if (this.map.opt.layout !== this.layout) {
      const view = this.map.view;
      const { x, y, scale } = view;
      this.map.setLayout(this.layout, true);
      this.setCamera(x, y, scale);
    }
    this.map.renderer.setData(this.renderTree());
    this.map.render(null, source);
  }

  private applyAppearance() {
    const { background, backgroundColor } = this.tree;
    this.el.style.backgroundColor = background ? this.look.paper[background] : backgroundColor ?? "";
  }

  private layoutOptions() {
    const { pith } = this.look;
    const spacing = this.compact ? .65 : 1;
    return { ...pith, line: this.line, page: this.el.style.backgroundColor || pith.page, fishSide: this.tree.variant === "rightHeaded" ? -1 : 1,
      orgGap: pith.orgGap * spacing, orgIndent: pith.orgIndent * spacing, orgFirstGap: pith.orgFirstGap * spacing,
      orgStackGap: pith.orgStackGap * spacing, timeTop: pith.timeTop * spacing, timeGap: pith.timeGap * spacing };
  }

  private layoutTheme() {
    const { theme } = this.look;
    if (!this.compact) return theme;
    const { second, node } = theme;
    return { ...theme, second: { ...second, marginX: second.marginX * .65, marginY: second.marginY * .65 },
      node: { ...node, marginX: node.marginX * .65, marginY: node.marginY * .65 } };
  }

  private renderTree(): RenderTree {
    const { n, pith, raised, chart, tint, secondary, swatch } = this.look;
    const sourceNumbers = new Map(this.sources.map((source, index) => [source, index + 1]));
    const render = (topic: Topic, depth: number, branch: number | undefined, detached = false, summary = false, number = "", dir?: RenderData["dir"]): RenderTree => {
      const { style, image } = topic;
      const branchColor = topic.branchColor ?? branch;
      const color = branchColor ? chart[branchColor - 1] : undefined;
      const underline = style.shape ? style.shape === "line" : !summary && depth > 1;
      const radius = n(depth === 0 ? "root-radius" : "box-radius");
      const defaults = summary ? this.look.theme.generalization : depth === 0 ? this.look.theme.root : depth === 1 ? this.look.theme.second : this.look.theme.node;
      const rawImage = image ? this.options.images.url(image.src) : undefined;
      const refNumbers = new Set<number>();
      const missing = new Set<string>();
      for (const ref of topic.refs) {
        const source = this.refSources.get(ref);
        const index = source && sourceNumbers.get(source);
        if (index) refNumbers.add(index);
        else missing.add(source ?? ref);
      }
      const data: RenderData = {
        uid: topic.uid, text: topic.html ?? topic.title.split("\n").map((text) => `<p>${escapeHtml(text) || "<br>"}</p>`).join(""), richText: true, expand: true,
        pithPosition: depth && (detached || this.tree.free) ? topic.position : undefined, pithDetached: detached, pithUnderline: underline, pithLine: style.line, dir,
        pithMinWidth: n(depth < 2 ? "box-min" : "leaf-min"), pithMinHeight: n(depth === 0 ? "root-height" : depth === 1 ? "branch-height" : "leaf-height"),
        paddingX: n(depth === 0 ? "root-pad" : depth === 1 ? "branch-pad" : underline ? "leaf-pad" : "box-pad"),
        paddingY: n("text-pad-y"), borderRadius: style.shape === "pill" ? -1 : radius,
        borderWidth: style.borderWidth ?? (depth > 0 && !underline ? n("border-width") : 0),
        borderColor: (topic.border === undefined ? style.borderColor : swatch(topic.border)) ?? color ?? pith.border,
        fillColor: (topic.fill === undefined ? style.fill : swatch(topic.fill)) ?? (underline ? "transparent" : depth === 0 ? this.look.text : raised),
        fontFamily: style.fontFamily ?? defaults.fontFamily, fontSize: style.fontSize ?? defaults.fontSize,
        fontWeight: style.fontWeight ?? defaults.fontWeight, fontStyle: style.fontStyle,
        color: style.color ?? (depth === 0 && (underline || topic.fill !== undefined) ? this.look.text : defaults.color),
        lineColor: (topic.branchColor !== undefined ? color : style.lineColor) ?? color ?? pith.ink, lineWidth: style.lineWidth,
        customTextWidth: topic.width && topic.width > 0 ? topic.width : undefined,
        image: rawImage || undefined, imageSize: rawImage ? { custom: true, width: image?.width || n("image-width"), height: image?.height || n("image-height") } : undefined,
        hyperlink: topic.href && safeHref(topic.href) ? topic.href : undefined, note: topic.note || undefined,
        pithMarkers: Object.keys(markerSvg).filter((marker) => topic.markers.includes(marker)), pithNumber: number,
        pithRefs: [...[...refNumbers].sort((a, b) => a - b), ...Array<number>(missing.size).fill(0)],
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
        if (depth === 0 && this.structure === "map") {
          const { rightNumber, variant } = this.tree;
          const half = Math.ceil(topic.attached.length / 2);
          if (rightNumber !== undefined) side = index < rightNumber ? "right" : "left";
          else if (variant === "clockwise") side = index < half ? "right" : "left";
          else if (variant === "anticlockwise") side = index < half ? "left" : "right";
        }
        return render(child, depth + 1, depth === 0 && this.palette === "branches" ? index % 5 + 1 : branchColor,
          false, false, topicNumber(topic.numbering, index, number), side);
      });
      const islands = topic.detached.map((child) => render(child, 1, undefined, true));
      return { data, children: [...children, ...islands] };
    };
    return { ...render(this.tree.root, 0, undefined), smmVersion: "0.14.0-fix.3" };
  }

  private prefix(node: RenderNode) {
    const markers = node.getData("pithMarkers") ?? [];
    const number = node.getData("pithNumber");
    const root = node.layerIndex === 0 && !node.isGeneralization;
    if (!root && !markers.length && !number) return null;
    const { n } = this.look;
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
      this.el.append(label);
      width += label.offsetWidth + n("content-gap");
      el.append(label);
    }
    return { el, width, height: n("mark-size") };
  }

  private refBadges(node: RenderNode) {
    const refs = node.getData("pithRefs");
    if (!refs?.length) return null;
    const { n } = this.look;
    const el = document.createElement("div");
    el.className = "tm-refs";
    el.setAttribute("aria-hidden", "true");
    for (const number of refs) {
      const badge = document.createElement("b");
      badge.className = number ? "ref" : "ref is-missing";
      if (number) badge.textContent = String(number);
      el.append(badge);
    }
    return { el, width: n("ref-inset") + refs.length * n("ref-size") + (refs.length - 1) * n("content-gap"), height: n("ref-size") };
  }

  private afterRender() {
    const root = this.map.renderer.root;
    if (!root) return;
    const old = this.nodes;
    const from = new Map<string, Point>();
    old.forEach((node, uid) => {
      if (node.pithMotion) from.set(uid, node.pithMotion);
      else if (this.previousPositions.has(uid)) from.set(uid, this.previousPositions.get(uid)!);
    });
    cancelAnimationFrame(this.animation);
    this.relayoutTiming?.cancel();
    old.forEach((node) => { node.pithMotion = undefined; node.group?.opacity(1); });
    this.nodes = new Map();
    const visit = (node: RenderNode) => {
      this.nodes.set(node.uid, node);
      node.group.attr("data-tm-topic", node.uid);
      node.children.forEach(visit);
      node._generalizationList.forEach(({ generalizationNode }) => visit(generalizationNode));
    };
    visit(root);
    for (const id of this.selected) if (!this.nodes.has(id)) this.selected.delete(id);
    this.decorate();
    this.options.onSelect(this.selection());
    const end = new Map([...this.nodes].map(([uid, node]) => [uid, { x: node.left, y: node.top }]));
    this.previousPositions = end;
    this.notes.hidden = true;
    this.drawAnnotations();
    const fit = this.fitNext;
    if (fit) { this.fitNext = false; this.fit(old.size > 0); }
    const editing = this.map.richText.showTextEdit;
    if (this.animateNext && !this.reduced.matches && from.size && !editing) {
      const starts = new Map<RenderNode, { point: Point; fresh: boolean }>();
      this.nodes.forEach((node, uid) => {
        if (uid === this.editNext) return;
        const point = from.get(uid) ?? (node.parent && from.get(node.parent.uid));
        if (point && (point.x !== node.left || point.y !== node.top)) starts.set(node, { point, fresh: !from.has(uid) });
      });
      const timing = this.el.animate([{ opacity: 1 }, { opacity: 1 }], { duration: 420, easing: ease });
      const frame = () => {
        const t = timing.effect?.getComputedTiming().progress ?? 1;
        starts.forEach(({ point, fresh }, node) => {
          const next = { x: point.x + (node.left - point.x) * t, y: point.y + (node.top - point.y) * t };
          node.pithMotion = t < 1 ? next : undefined;
          node.group.transform({ translate: [next.x, next.y] });
          if (fresh) node.group.opacity(t);
        });
        root.renderLine(true);
        if (t < 1 && timing.playState !== "finished") this.animation = requestAnimationFrame(frame);
        else timing.cancel();
      };
      this.relayoutTiming = timing;
      starts.forEach(({ point, fresh }, node) => {
        node.pithMotion = point;
        node.group.transform({ translate: [point.x, point.y] });
        if (fresh) node.group.opacity(0);
      });
      root.renderLine(true);
      this.animation = requestAnimationFrame(frame);
    } else {
      this.nodes.forEach((node) => node.group.transform({ translate: [node.left, node.top] }).opacity(1));
    }
    this.animateNext = false;
    if (this.editNext) {
      const id = this.editNext;
      this.editNext = undefined;
      this.openEdit(id, true);
    }
  }

  private previousPositions = new Map<string, Point>();
  private relayoutTiming?: Animation;
  private cameraTiming?: Animation;

  private decorate() {
    const { n, pith } = this.look;
    this.nodes.forEach((node, uid) => {
      const topic = this.topics.get(uid)?.topic;
      if (!topic) return;
      const group = node.group;
      group.node.classList.toggle("tm-source-dim", !!this.highlight && !topic.refs.some((ref) => this.refSources.get(ref) === this.highlight));
      group.findOne(".tm-node-decor")?.remove();
      const decor = group.group().addClass("tm-node-decor");
      const underline = node.getData("pithUnderline");
      const r = topic.style.shape === "pill" ? node.height / 2 : underline ? n("box-radius") : node.getData("borderRadius") ?? n("box-radius");
      if (underline) decor.line(0, node.height, node.width, node.height).stroke({
        color: topic.border === undefined ? topic.style.borderColor ?? node.getData("lineColor") ?? pith.ink : this.look.swatch(topic.border),
        width: topic.style.borderWidth ?? pith.lineWidth, opacity: .75, linecap: "round",
      }).attr("pointer-events", "none");
      const active = this.selected.has(uid);
      if (active) {
        const pad = n("ring-pad");
        decor.rect(node.width + pad * 2, node.height + pad * 2).move(-pad, -pad).radius(r + pad)
          .addClass("tm-ring").attr("pointer-events", "none");
        const handle = n("width-handle");
        decor.rect(handle, node.height).move(node.width - handle / 2, 0).addClass("tm-width-handle").attr("data-tm-width", uid);
      }
      if (!topic.attached.length || (!active && !topic.folded)) return;
      const growsLeft = this.structure === "left" || (this.structure === "map" && node.dir === "left")
        || (this.structure === "fish" && this.tree.variant === "rightHeaded" && !node.getData("pithDetached"));
      let x = growsLeft ? -n("fold-gap") : node.width + n("fold-gap");
      let y = underline ? node.height : node.height / 2;
      if (this.structure === "org" || (this.structure === "time" && (node.layerIndex === 0 || node.getData("pithDetached")))) {
        x = this.structure === "time" ? pith.spineOffset : node.layerIndex === 0 || node.getData("pithDetached") ? node.width / 2 : n("org-fold-x");
        y = node.height + n("fold-bottom");
      }
      if (this.structure === "timeline" && node.layerIndex > 0 && !node.getData("pithDetached")) {
        x = node.width * pith.ribIndent;
        y = node.dir === "top" && node.layerIndex === 1 ? -n("fold-bottom") : node.height + n("fold-bottom");
      }
      const fold = decor.group().translate(x, y).addClass("tm-fold").attr({ "data-tm-fold": uid, role: "button", "aria-label": topic.folded ? "展开" : "收起" });
      fold.circle(n("fold-size")).center(0, 0);
      if (topic.folded) fold.plain(String(topic.attached.length)).attr({ x: 0, y: .5 });
      else fold.line(-n("fold-minus"), 0, n("fold-minus"), 0);
    });
  }

  private drawAnnotations() {
    this.frames.clear();
    this.edges.clear();
    const { n } = this.look;
    const visit = (node: RenderNode): { left: number; top: number; right: number; bottom: number } => {
      const bounds = { left: node.left, top: node.top, right: node.left + node.width, bottom: node.top + node.height };
      for (const child of node.children) {
        if (child.getData("pithDetached")) continue;
        const box = visit(child);
        bounds.left = Math.min(bounds.left, box.left);
        bounds.top = Math.min(bounds.top, box.top);
        bounds.right = Math.max(bounds.right, box.right);
        bounds.bottom = Math.max(bounds.bottom, box.bottom);
      }
      return bounds;
    };
    this.nodes.forEach((node, uid) => {
      const topic = this.topics.get(uid)?.topic;
      if (!topic || topic.folded) return;
      const children = node.children.filter((child) => !child.getData("pithDetached"));
      for (const boundary of topic.boundaries) {
        const range = rangeOf(boundary.range);
        if (!range || range[0] > range[1] || range[1] >= children.length) continue;
        const boxes = children.slice(range[0], range[1] + 1).map(visit);
        const pad = n("annotation-pad"), left = Math.min(...boxes.map((box) => box.left)) - pad, top = Math.min(...boxes.map((box) => box.top)) - pad;
        const width = Math.max(...boxes.map((box) => box.right)) - left + pad;
        const height = Math.max(...boxes.map((box) => box.bottom)) - top + pad;
        const g = this.frames.group().addClass("tm-boundary").attr("data-tm-boundary", boundary.id);
        g.rect(width, height).move(left, top).radius(n("box-radius"));
        if (boundary.title) g.plain(boundary.title).attr({ x: left + pad, y: top });
      }
    });
    for (const edge of this.tree.relationships) {
      const source = this.nodes.get(edge.end1Id), target = this.nodes.get(edge.end2Id);
      if (!source || !target || source === target) continue;
      const a = center(source), b = center(target);
      const dx = b.x - a.x, dy = b.y - a.y;
      const aRatio = Math.max(Math.abs(dx) / (source.width / 2), Math.abs(dy) / (source.height / 2));
      const bRatio = Math.max(Math.abs(dx) / (target.width / 2), Math.abs(dy) / (target.height / 2));
      if (!aRatio || !bRatio) continue;
      const start = { x: a.x + dx / aRatio, y: a.y + dy / aRatio }, end = { x: b.x - dx / bRatio, y: b.y - dy / bRatio };
      const vx = end.x - start.x, vy = end.y - start.y;
      const control = (i: string, point: Point, sign: number) => {
        const raw = (edge.controlPoints as Record<string, { amount?: number; angle?: number }> | undefined)?.[i];
        const amount = typeof raw?.amount === "number" ? raw.amount : .35;
        const angle = (typeof raw?.angle === "number" ? raw.angle : 28) * Math.PI / 180;
        return { x: point.x + amount * (sign * vx * Math.cos(angle) - vy * Math.sin(angle)), y: point.y + amount * (sign * vy * Math.cos(angle) + vx * Math.sin(angle)) };
      };
      const c1 = control("0", start, 1), c2 = control("1", end, -1);
      const group = this.edges.group().addClass("tm-relationship").attr("data-tm-relationship", edge.id);
      const d = `M${start.x} ${start.y} C${c1.x} ${c1.y} ${c2.x} ${c2.y} ${end.x} ${end.y}`;
      group.path(d).addClass("tm-relationship-hit");
      group.path(d).addClass("tm-relationship-line").marker("end", this.arrow);
      if (edge.title) group.plain(edge.title).attr({ x: (start.x + end.x + 3 * (c1.x + c2.x)) / 8, y: (start.y + end.y + 3 * (c1.y + c2.y)) / 8 - n("annotation-pad") / 2 });
    }
  }

  selection(): TopicSelection[] {
    return [...this.selected].flatMap((uid) => {
      const entry = this.topics.get(uid);
      if (!entry) return [];
      const { topic, parent, kind } = entry;
      const node = this.nodes.get(uid);
      const style = node ? {
        shape: topic.style.shape ?? (node.getData("pithUnderline") ? "line" as const : "box" as const),
        fill: node.getData("fillColor"), color: node.getData("color"), fontSize: node.getData("fontSize"),
        fontWeight: node.getData("fontWeight"), fontFamily: node.getData("fontFamily"), fontStyle: node.getData("fontStyle"),
        borderColor: node.getData("borderColor"),
        borderWidth: node.getData("pithUnderline") ? topic.style.borderWidth ?? this.look.pith.lineWidth : node.getData("borderWidth"),
        line: topic.style.line ?? this.line, lineColor: node.getData("lineColor"), lineWidth: node.getData("lineWidth") ?? this.look.pith.lineWidth,
      } : {};
      return [{ uid, title: topic.title, root: !parent, detached: kind === "detached", folded: topic.folded, childCount: topic.attached.length,
        style: { ...(node ? style : topic.style), branchColor: this.branchFor(topic).branchColor }, width: topic.width,
        markers: [...topic.markers], href: topic.href, note: topic.note, labels: [...topic.labels], refs: [...topic.refs], fill: topic.fill, border: topic.border }];
    });
  }

  private select(ids: Iterable<string>) {
    this.selected = new Set(ids);
    this.decorate();
    this.options.onSelect(this.selection());
  }

  private active() { return this.selected.values().next().value; }

  addChild(uid = this.active()) { return uid && this.insert(uid, false); }
  addSibling(uid = this.active()) { return uid && this.insert(uid, true); }

  private insert(uid: string, sibling: boolean) {
    const entry = this.topics.get(uid);
    if (!entry || entry.kind === "summary") return;
    const { topic, parent, kind } = entry;
    const child = newTopic("新主题");
    this.change(() => {
      if (sibling && parent) {
        const list = parent[kind];
        const at = list.indexOf(topic) + 1;
        if (kind === "detached") {
          const node = this.nodes.get(uid);
          const position = topic.position ?? (node && center(node)) ?? { x: 0, y: 0 };
          child.position = { x: position.x, y: position.y + this.look.n("branch-height") + this.look.n("gap-y") };
        }
        this.changeChildren(() => list.splice(at, 0, child));
      } else {
        topic.folded = false;
        topic.attached.push(child);
      }
      this.selected = new Set([child.uid]);
      this.editNext = child.uid;
    });
    return child.uid;
  }

  addDetached(point: Point) {
    const child = newTopic("游离主题");
    child.position = { ...point };
    this.change(() => {
      this.tree.root.detached.push(child);
      this.selected = new Set([child.uid]);
      this.editNext = child.uid;
    });
    return child.uid;
  }

  remove(ids = [...this.selected]) {
    const targets = ids.flatMap((uid) => {
      const entry = this.topics.get(uid);
      return entry?.parent ? [entry] : [];
    });
    if (!targets.length) return;
    this.change(() => {
      this.changeChildren(() => {
        for (const { topic, parent, kind } of targets) {
          if (!parent) continue;
          parent[kind] = parent[kind].filter((child) => child !== topic);
          if (kind === "summary") parent.summaries = parent.summaries.filter((item) => item.topicId !== topic.uid);
        }
      });
      const fallback = targets[0].parent?.uid;
      this.selected = new Set(fallback ? [fallback] : []);
    });
  }

  private changeChildren(edit: () => void) {
    const affected = [...this.topics.values()].flatMap(({ topic }) => {
      if (!topic.boundaries.length && !topic.summaries.length) return [];
      return [{ topic, attached: topic.attached.slice() }];
    });
    edit();
    for (const { topic, attached } of affected) {
      if (topic.attached.length === attached.length && attached.every((child, index) => child === topic.attached[index])) continue;
      const remap = <T extends { range: string }>(entries: T[]) => entries.flatMap((entry) => {
        const range = rangeOf(entry.range);
        if (!range || range[0] > range[1] || range[1] >= attached.length) return [entry];
        const indexes = attached.slice(range[0], range[1] + 1).map((child) => topic.attached.indexOf(child)).filter((index) => index >= 0);
        if (!indexes.length) return [];
        const newRange = rangeText(Math.min(...indexes), Math.max(...indexes));
        return [newRange === rangeText(...range) ? entry : { ...entry, range: newRange }];
      });
      const owned = new Set(topic.summaries.map((item) => item.topicId));
      topic.boundaries = remap(topic.boundaries);
      topic.summaries = remap(topic.summaries);
      const retained = new Set(topic.summaries.map((item) => item.topicId));
      topic.summary = topic.summary.filter((item) => !owned.has(item.uid) || retained.has(item.uid));
    }
    const remaining = locateTopics(this.tree.root);
    this.tree.relationships = this.tree.relationships.filter(({ end1Id, end2Id }) =>
      (remaining.has(end1Id) || !this.topics.has(end1Id)) && (remaining.has(end2Id) || !this.topics.has(end2Id)));
  }

  editText(uid = this.active()) { if (uid) this.openEdit(uid, false); }

  editRoot() {
    const { uid } = this.tree.root;
    if (this.nodes.has(uid)) this.openEdit(uid, true);
    else this.editNext = uid;
  }

  private openEdit(uid: string, inserting: boolean) {
    const node = this.nodes.get(uid);
    if (!node) return;
    if (!inserting) this.stopRelayout();
    this.stopCamera();
    this.selected = new Set([uid]);
    this.decorate();
    this.options.onSelect(this.selection());
    void this.map.renderer.textEdit.show({ node, isInserting: inserting });
  }

  private finishEdit(node: RenderNode, html: string, mode: EditMode) {
    const wasDraft = !!this.draft;
    this.draft = undefined;
    const topic = this.topics.get(node.uid)?.topic;
    if (!topic || this.destroyed) return;
    const title = htmlToTitle(html);
    const before = htmlToTitle(node.getData("text"));
    if (mode !== "cancel" && title.title.trim() && JSON.stringify(title) !== JSON.stringify(before)) {
      this.change(() => {
        topic.title = title.title;
        topic.html = title.attributedTitle ? html : undefined;
      });
    } else {
      // 实时排版移动过主题，提交空白或取消时重新测量原文。
      this.redraw(false, "changeTheme");
      if (wasDraft) this.options.onChange();
    }
    if (mode !== "commit") this.el.focus({ preventScroll: true });
    if (mode === "child") this.addChild(topic.uid);
  }

  toggleFold(ids = [...this.selected]) {
    const topics = ids.flatMap((uid) => {
      const topic = this.topics.get(uid)?.topic;
      return topic?.attached.length ? [topic] : [];
    });
    if (topics.length) this.change(() => { for (const topic of topics) topic.folded = !topic.folded; });
  }

  private annotationRange() {
    const entries = [...this.selected].map((uid) => this.topics.get(uid)).filter((entry) => entry !== undefined);
    const first = entries[0];
    if (!first) return;
    const { topic, parent, kind } = first;
    if (parent && kind === "attached" && entries.every((entry) => entry.parent === parent && entry.kind === "attached")) {
      const indexes = entries.map((entry) => parent.attached.indexOf(entry.topic));
      return { topic: parent, range: rangeText(Math.min(...indexes), Math.max(...indexes)) };
    }
    if (entries.length === 1 && kind !== "summary" && topic.attached.length) return { topic, range: rangeText(0, topic.attached.length - 1) };
  }

  canAddAnnotation() { return !!this.annotationRange(); }

  addSummary() {
    const target = this.annotationRange();
    if (!target) return;
    const summary = newTopic("概要");
    this.change(() => {
      target.topic.folded = false;
      target.topic.summaries.push({ id: newId(), topicId: summary.uid, range: target.range });
      target.topic.summary.push(summary);
      this.selected = new Set([summary.uid]);
      this.editNext = summary.uid;
    });
  }

  addBoundary(title?: string) {
    const target = this.annotationRange();
    if (!target) return;
    this.change(() => {
      target.topic.folded = false;
      target.topic.boundaries.push({ id: newId(), ...(title ? { title } : {}), range: target.range });
    });
  }

  startRelation(uid = this.active()) {
    if (!uid || !this.nodes.has(uid)) return;
    this.relationFrom = uid;
    this.el.classList.add("tm-linking");
    this.el.focus({ preventScroll: true });
  }

  private cancelRelation() {
    this.relationFrom = undefined;
    this.el.classList.remove("tm-linking");
  }

  private completeRelation(uid: string) {
    const source = this.relationFrom;
    if (!source || source === uid) return;
    this.cancelRelation();
    if (this.tree.relationships.some((edge) => edge.end1Id === source && edge.end2Id === uid)) return;
    this.change(() => { this.tree.relationships.push({ id: newId(), end1Id: source, end2Id: uid }); });
  }

  annotationTitle(hit: MapHit) {
    if (hit.kind === "boundary") return [...this.topics.values()].flatMap(({ topic }) => topic.boundaries).find(({ id }) => id === hit.id)?.title;
    if (hit.kind === "relationship") return this.tree.relationships.find(({ id }) => id === hit.id)?.title;
  }

  setAnnotationTitle(hit: MapHit, title: string) {
    const item = hit.kind === "boundary" ? [...this.topics.values()].flatMap(({ topic }) => topic.boundaries).find(({ id }) => id === hit.id)
      : this.tree.relationships.find(({ id }) => id === hit.id);
    if (!item || (item.title ?? "") === title) return;
    this.change(() => { if (title) item.title = title; else delete item.title; });
  }

  removeAnnotation(hit: MapHit) {
    if (hit.kind === "boundary") {
      const owner = [...this.topics.values()].find(({ topic }) => topic.boundaries.some(({ id }) => id === hit.id));
      if (owner) this.change(() => { owner.topic.boundaries = owner.topic.boundaries.filter(({ id }) => id !== hit.id); });
    } else if (hit.kind === "relationship" && this.tree.relationships.some(({ id }) => id === hit.id)) {
      this.change(() => { this.tree.relationships = this.tree.relationships.filter(({ id }) => id !== hit.id); });
    }
  }

  toggleMarker(marker: Marker, ids = [...this.selected]) {
    const topics = ids.flatMap((uid) => this.topics.get(uid)?.topic ?? []);
    if (!topics.length) return;
    const remove = topics.every((topic) => topic.markers.includes(marker));
    this.change(() => {
      for (const topic of topics) {
        if (remove) topic.markers = topic.markers.filter((item) => item !== marker);
        else if (!topic.markers.includes(marker)) topic.markers.push(marker);
      }
    });
  }

  setLink(value: string, uid = this.active()) {
    const topic = uid ? this.topics.get(uid)?.topic : undefined;
    const href = value.trim() || undefined;
    if (!topic || href === topic.href) return true;
    if (href && !safeHref(href)) return false;
    this.change(() => { topic.href = href; });
    return true;
  }

  setNote(value: string, uid = this.active()) {
    const topic = uid ? this.topics.get(uid)?.topic : undefined;
    const note = value.trim() || undefined;
    if (topic && note !== topic.note) this.change(() => { topic.note = note; });
  }

  setLabels(labels: string[], uid = this.active()) {
    const topic = uid ? this.topics.get(uid)?.topic : undefined;
    const value = labels.map((label) => label.trim()).filter(Boolean);
    if (topic && JSON.stringify(value) !== JSON.stringify(topic.labels)) this.change(() => { topic.labels = value; });
  }

  async insertImage(input: MapImageInput | null, uid = this.active()) {
    if (!uid || !this.topics.has(uid)) return;
    if (!input) {
      const topic = this.topics.get(uid)?.topic;
      if (topic?.image) this.change(() => { delete topic.image; });
      return;
    }
    const version = this.loadVersion;
    const src = await this.options.images.put(input);
    if (this.destroyed || version !== this.loadVersion) return;
    const image = new Image();
    image.src = this.options.images.url(src);
    try { await image.decode(); }
    catch { throw "图片打不开。"; }
    const topic = this.topics.get(uid)?.topic;
    if (!topic || this.destroyed || version !== this.loadVersion) return;
    const scale = Math.min(1, this.look.n("max-image-size") / Math.max(image.naturalWidth, image.naturalHeight));
    this.change(() => { topic.image = { ...topic.image, src, width: Math.round(image.naturalWidth * scale), height: Math.round(image.naturalHeight * scale) }; });
  }

  private paste = (event: ClipboardEvent) => {
    const uid = this.active();
    const file = [...event.clipboardData?.files ?? []].find((item) => item.type.startsWith("image/"));
    if (!file || !uid) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    const ext = file.type.slice("image/".length);
    const version = this.loadVersion;
    const reader = new FileReader();
    reader.onerror = () => this.options.onError("图片打不开");
    reader.onload = () => {
      if (this.destroyed || version !== this.loadVersion) return;
      const data = String(reader.result).split(",", 2)[1];
      void this.insertImage({ data, ext }, uid).catch((error) => this.options.onError(String(error)));
    };
    reader.readAsDataURL(file);
  };

  hasImage(uid: string) { return !!this.topics.get(uid)?.topic.image; }
  isSummary(uid: string) { return this.topics.get(uid)?.kind === "summary"; }

  private branchFor(topic: Topic) {
    let entry = this.topics.get(topic.uid);
    while (entry?.parent && entry.parent !== this.tree.root && entry.kind !== "detached") entry = this.topics.get(entry.parent.uid);
    return entry?.topic ?? topic;
  }

  setStyle(update: TopicStyleUpdate, ids = [...this.selected]) {
    const topics = ids.flatMap((uid) => this.topics.get(uid)?.topic ?? []);
    if (!topics.length) return;
    this.change(() => applyTopicStyle(this.tree.root, topics.map((topic) => ({ topic, branch: this.branchFor(topic) })), update));
  }

  refreshImages() { this.redraw(false); }

  setWidth(width: number | undefined, uid = this.active()) {
    const topic = uid ? this.topics.get(uid)?.topic : undefined;
    if (topic && width !== topic.width) this.change(() => { topic.width = width; });
  }

  fit(animate = true) {
    if (!this.nodes.size || !this.el.clientWidth || !this.el.clientHeight) return;
    const { n } = this.look;
    const nodes = [...this.nodes.values()];
    const left = Math.min(...nodes.map((node) => node.left));
    const right = Math.max(...nodes.map((node) => node.left + node.width));
    const top = Math.min(...nodes.map((node) => node.top));
    const bottom = Math.max(...nodes.map((node) => node.top + node.height));
    const inset = n("fit-inline"), above = n("fit-top"), below = n("fit-bottom");
    const side = parseFloat(getComputedStyle(this.el).getPropertyValue("--tm-fit-side"));
    const width = this.el.clientWidth - inset * 2 - side, height = this.el.clientHeight - above - below;
    const scale = Math.max(.25, Math.min(1.3, width / (right - left), height / (bottom - top)));
    const x = inset + (width - (right + left) * scale) / 2;
    const y = above + (height - (bottom + top) * scale) / 2;
    this.stopCamera();
    if (!animate || this.reduced.matches) { this.setCamera(x, y, scale); return; }
    const start = { x: this.map.view.x, y: this.map.view.y, scale: this.map.view.scale };
    const timing = this.el.animate([{ opacity: 1 }, { opacity: 1 }], { duration: 420, easing: ease });
    this.cameraTiming = timing;
    const frame = () => {
      const t = timing.effect?.getComputedTiming().progress ?? 1;
      this.setCamera(start.x + (x - start.x) * t, start.y + (y - start.y) * t, start.scale + (scale - start.scale) * t);
      if (t < 1 && timing.playState !== "finished") this.cameraAnimation = requestAnimationFrame(frame);
      else timing.cancel();
    };
    this.cameraAnimation = requestAnimationFrame(frame);
  }

  fitIfUnmoved() { if (!this.adjustedView) this.fit(); }

  focus() { this.el.focus({ preventScroll: true }); }

  zoom(k: number, at = { x: this.el.clientWidth / 2, y: this.el.clientHeight / 2 }) {
    this.adjustedView = true;
    this.stopCamera();
    const view = this.map.view;
    const scale = Math.max(.25, Math.min(3, view.scale * k));
    const ratio = scale / view.scale;
    this.setCamera(at.x + (view.x - at.x) * ratio, at.y + (view.y - at.y) * ratio, scale);
  }

  private stopCamera() {
    cancelAnimationFrame(this.cameraAnimation);
    this.cameraTiming?.cancel();
  }

  private setCamera(x: number, y: number, scale = this.map.view.scale) {
    const view = this.map.view;
    view.x = x;
    view.y = y;
    view.scale = scale;
    view.transform();
    if (this.map.richText.showTextEdit) this.map.richText.updateTextEditNode();
  }

  private local(point: Point) {
    const rect = this.el.getBoundingClientRect();
    return { x: point.x - rect.left, y: point.y - rect.top };
  }

  private canvas(point: Point) {
    const local = this.local(point), view = this.map.view;
    return { x: (local.x - view.x) / view.scale, y: (local.y - view.y) / view.scale };
  }

  private showNote(text: string, x: number, y: number, node: RenderNode) {
    this.notes.textContent = text;
    this.notes.hidden = false;
    const rect = node.group.node.getBoundingClientRect();
    this.notes.style.left = `${Math.max(8, Math.min(x, innerWidth - this.notes.offsetWidth - 8))}px`;
    const below = Math.max(y, rect.bottom + 6);
    this.notes.style.top = `${below + this.notes.offsetHeight < innerHeight - 8 ? below : Math.max(8, rect.top - this.notes.offsetHeight - 6)}px`;
  }

  private wheel = (event: WheelEvent) => {
    if ((event.target as Element).closest(".smm-richtext-node-edit-wrap, .tm-note")) return;
    event.preventDefault();
    event.stopPropagation();
    this.map.richText.hideEditText();
    this.zoom(Math.exp(-event.deltaY * (event.ctrlKey ? .012 : .0016)), this.local({ x: event.clientX, y: event.clientY }));
  };

  private keydown = (event: KeyboardEvent) => {
    if (event.isComposing || event.keyCode === 229 || event.target !== this.el) return;
    const { key } = event;
    const meta = event.metaKey || event.ctrlKey;
    if (meta && key.toLowerCase() === "z") {
      if (event.shiftKey) this.redo(); else this.undo();
    } else if (meta && key.toLowerCase() === "a") this.select(this.nodes.keys());
    else if (meta || event.altKey) return;
    else if (key === "Escape") {
      if (this.relationFrom) this.cancelRelation();
      else if (this.highlight) this.highlightSource();
      else this.select([]);
    } else if (directions[key]) {
      const start = this.nodes.get(this.active() ?? "");
      if (!start) this.select([this.tree.root.uid]);
      else {
        const p = center(start), direction = directions[key];
        let best: RenderNode | undefined, score = Infinity;
        this.nodes.forEach((node) => {
          const q = center(node), dx = q.x - p.x, dy = q.y - p.y;
          const forward = dx * direction.x + dy * direction.y;
          if (forward <= 1) return;
          const distance = forward + Math.abs(dx * direction.y - dy * direction.x) * 2.5;
          if (distance < score) { score = distance; best = node; }
        });
        if (best) this.select([best.uid]);
      }
    } else if (!this.selected.size) return;
    else if (key === "Enter" && this.relationFrom) this.completeRelation(this.active()!);
    else if (key === "Enter") this.addSibling();
    else if (key === "Tab" && !event.shiftKey) this.addChild();
    else if (key === "F2") this.editText();
    else if (key === "Delete" || key === "Backspace") this.remove();
    else if (key === " ") this.toggleFold();
    else if (key === "ContextMenu" || (key === "F10" && event.shiftKey)) {
      const node = this.nodes.get(this.active()!);
      if (node) {
        const rect = node.group.node.getBoundingClientRect();
        const at = { x: rect.right, y: rect.bottom };
        this.options.onContext?.({ kind: "topic", id: node.uid }, at, this.canvas(at));
      }
    } else return;
    event.preventDefault();
    event.stopPropagation();
  };

  private targetNode(target: Element | null) {
    const id = target?.closest("[data-tm-topic]")?.getAttribute("data-tm-topic");
    return id ? this.nodes.get(id) : undefined;
  }

  private contextMenu = (event: MouseEvent) => {
    if ((event.target as Element).closest(".smm-richtext-node-edit-wrap")) return;
    event.preventDefault();
    const target = event.target as Element;
    const boundary = target.closest("[data-tm-boundary]")?.getAttribute("data-tm-boundary");
    const relation = target.closest("[data-tm-relationship]")?.getAttribute("data-tm-relationship");
    const node = this.targetNode(target);
    const point = { x: event.clientX, y: event.clientY };
    if (node) {
      if (!this.selected.has(node.uid)) this.select([node.uid]);
      this.options.onContext?.({ kind: "topic", id: node.uid }, point, this.canvas(point));
    } else if (boundary || relation) this.options.onContext?.({ kind: boundary ? "boundary" : "relationship", id: boundary ?? relation! }, point, this.canvas(point));
    else this.options.onContext?.({ kind: "blank" }, point, this.canvas(point));
  };

  private doubleClick = (event: MouseEvent) => {
    if ((event.target as Element).closest("a, [data-tm-fold], [data-tm-width], .smm-node-note, .smm-richtext-node-edit-wrap")) return;
    const node = this.targetNode(event.target as Element);
    if (node && !this.map.richText.showTextEdit) this.openEdit(node.uid, false);
  };

  private pointerDown = (event: PointerEvent) => {
    if (event.button !== 0) return;
    const target = event.target as Element;
    if (target.closest("a, .smm-node-note, .smm-richtext-node-edit-wrap, .tm-note")) return;
    this.map.richText.hideEditText();
    this.stopCamera();
    this.focus();
    const fold = target.closest("[data-tm-fold]")?.getAttribute("data-tm-fold");
    if (fold) { this.toggleFold([fold]); return; }
    const point = { x: event.clientX, y: event.clientY };
    this.pointers.set(event.pointerId, point);
    const touch = event.pointerType === "touch";
    if (this.pointers.size === 2 && touch) {
      this.clearGesture();
      const [a, b] = [...this.pointers.values()];
      this.pinch = { center: { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 }, distance: Math.hypot(b.x - a.x, b.y - a.y) };
      this.el.setPointerCapture(event.pointerId);
      return;
    }
    if (this.pointers.size !== 1) return;
    const topic = this.targetNode(target);
    const width = topic && target.closest("[data-tm-width]") ? topic.getData("customTextWidth") ?? Math.max(this.look.n("leaf-min"), topic.width - 2 * (topic.getData("paddingX") ?? 0)) : undefined;
    const gesture: Gesture = { id: event.pointerId, start: point, camera: { x: this.map.view.x, y: this.map.view.y }, topic, width, moved: false, touch };
    this.gesture = gesture;
    if (touch && topic) gesture.timer = window.setTimeout(() => {
      gesture.opened = true;
      this.select([topic.uid]);
      this.options.onContext?.({ kind: "topic", id: topic.uid }, point, this.canvas(point));
    }, 560);
    if (touch) this.el.setPointerCapture(event.pointerId);
  };

  private pointerMove = (event: PointerEvent) => {
    const point = { x: event.clientX, y: event.clientY };
    if (!this.pointers.has(event.pointerId)) return;
    this.pointers.set(event.pointerId, point);
    if (this.pinch && this.pointers.size > 1) {
      const [a, b] = [...this.pointers.values()];
      const midpoint = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 }, distance = Math.hypot(b.x - a.x, b.y - a.y);
      if (distance && this.pinch.distance) this.zoom(distance / this.pinch.distance, this.local(this.pinch.center));
      const view = this.map.view;
      this.setCamera(view.x + midpoint.x - this.pinch.center.x, view.y + midpoint.y - this.pinch.center.y);
      this.pinch = { center: midpoint, distance };
      return;
    }
    const gesture = this.gesture;
    if (!gesture || gesture.id !== event.pointerId || gesture.opened || this.relationFrom) return;
    const dx = point.x - gesture.start.x, dy = point.y - gesture.start.y;
    if (!gesture.moved && Math.hypot(dx, dy) <= 6) return;
    if (!gesture.moved) {
      clearTimeout(gesture.timer);
      gesture.moved = true;
      this.el.setPointerCapture(event.pointerId);
      this.el.classList.add(gesture.width === undefined ? "tm-dragging" : "tm-sizing");
      this.stopRelayout();
    }
    if (!gesture.topic) {
      this.adjustedView = true;
      this.setCamera(gesture.camera.x + dx, gesture.camera.y + dy);
      return;
    }
    const node = gesture.topic;
    if (gesture.width !== undefined) {
      const outline = node.group.findOne(".tm-ring");
      if (outline) outline.attr("width", Math.max(this.look.n("leaf-min"), node.width + dx / this.map.view.scale) + this.look.n("ring-pad") * 2);
      return;
    }
    if (node.uid === this.tree.root.uid || node.isGeneralization) return;
    node.group.addClass("tm-drag-topic").front();
    node.pithMotion = { x: node.left + dx / this.map.view.scale, y: node.top + dy / this.map.view.scale };
    node.group.transform({ translate: [node.pithMotion.x, node.pithMotion.y] });
    this.map.renderer.root?.renderLine(true);
    const p = this.canvas(point);
    const candidates = [...this.nodes.values()].reverse();
    const drop = this.free ? undefined : candidates.find((other) => other !== node && !other.isGeneralization && p.x >= other.left && p.x <= other.left + other.width && p.y >= other.top && p.y <= other.top + other.height);
    this.dropTarget?.group.removeClass("tm-drop");
    this.dropTarget = drop;
    this.dropTarget?.group.addClass("tm-drop");
  };

  private pointerUp = (event: PointerEvent) => {
    this.pointers.delete(event.pointerId);
    if (this.pointers.size < 2) this.pinch = undefined;
    const gesture = this.gesture;
    if (!gesture || gesture.id !== event.pointerId) return;
    const topic = gesture.topic;
    const drop = this.dropTarget;
    const position = topic?.pithMotion;
    this.clearGesture();
    if (gesture.opened) return;
    if (gesture.moved) {
      if (topic && gesture.width !== undefined) {
        const delta = (event.clientX - gesture.start.x) / this.map.view.scale;
        this.setWidth(Math.max(this.look.n("leaf-min"), Math.round(gesture.width + delta)), topic.uid);
      } else if (topic && position) this.moveTopic(topic, drop, position);
      return;
    }
    if (!topic) {
      if (!this.relationFrom) this.select([]);
      return;
    }
    if (this.relationFrom) { this.completeRelation(topic.uid); return; }
    if (event.metaKey || event.ctrlKey || event.shiftKey) {
      const ids = new Set(this.selected);
      if (ids.has(topic.uid)) ids.delete(topic.uid); else ids.add(topic.uid);
      this.select(ids);
      return;
    }
    const wasSelected = this.selected.has(topic.uid);
    this.select([topic.uid]);
    const time = performance.now();
    if (gesture.touch) {
      if (this.previousTouch?.uid === topic.uid && time - this.previousTouch.time < 400) {
        this.previousTouch = undefined;
        this.openEdit(topic.uid, false);
      } else if (wasSelected) this.options.onContext?.({ kind: "topic", id: topic.uid }, gesture.start, this.canvas(gesture.start));
      else this.previousTouch = { uid: topic.uid, time };
    } else if (this.previousClick?.uid === topic.uid && time - this.previousClick.time < 400) {
      this.previousClick = undefined;
      this.openEdit(topic.uid, false);
    } else this.previousClick = { uid: topic.uid, time };
  };

  private moveTopic(node: RenderNode, drop: RenderNode | undefined, position: Point) {
    const entry = this.topics.get(node.uid);
    if (!entry?.parent) return;
    const { topic, parent, kind } = entry;
    const target = drop && this.topics.get(drop.uid)?.topic;
    if (!target && !this.free && kind !== "detached") { this.redraw(true); return; }
    let ancestor = drop;
    while (ancestor && ancestor !== node) ancestor = ancestor.parent ?? undefined;
    if (ancestor === node || (target === parent && !topic.position)) { this.redraw(true); return; }
    this.change(() => {
      this.selected = new Set([node.uid]);
      if (target && target !== parent) {
        this.changeChildren(() => {
          parent[kind] = parent[kind].filter((child) => child !== topic);
          target.attached.push(topic);
          target.folded = false;
          delete topic.position;
        });
      } else if (target) delete topic.position;
      else topic.position = { x: position.x + node.width / 2, y: position.y + node.height / 2 };
    });
  }

  private clearGesture() {
    if (this.gesture) {
      clearTimeout(this.gesture.timer);
      this.gesture.topic?.group.removeClass("tm-drag-topic");
    }
    this.gesture = undefined;
    this.dropTarget?.group.removeClass("tm-drop");
    this.dropTarget = undefined;
    this.el.classList.remove("tm-dragging", "tm-sizing");
    this.decorate();
  }

  private pointerCancel = (event: PointerEvent) => {
    this.pointers.delete(event.pointerId);
    if (this.pointers.size < 2) this.pinch = undefined;
    if (this.gesture?.id !== event.pointerId) return;
    this.clearGesture();
    this.redraw(false);
  };

  private stopRelayout() {
    cancelAnimationFrame(this.animation);
    this.relayoutTiming?.cancel();
    this.nodes.forEach((node) => {
      if (!node.pithMotion) return;
      node.pithMotion = undefined;
      node.group.transform({ translate: [node.left, node.top] }).opacity(1);
    });
    this.map.renderer.root?.renderLine(true);
  }

  destroy() {
    this.map.richText.hideEditText();
    this.destroyed = true;
    this.abort.abort();
    clearTimeout(this.gesture?.timer);
    this.stopRelayout();
    this.stopCamera();
    this.resizeObserver.disconnect();
    this.themeObserver.disconnect();
    this.map.destroy();
  }
}
