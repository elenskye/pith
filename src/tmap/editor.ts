import type { Marker as SvgMarker } from "@svgdotjs/svg.js";
import MindMap, { type EditMode, type RenderNode } from "../vendor/simple-mind-map/index.js";
import RichText from "../vendor/simple-mind-map/src/plugins/RichText.js";
import { api, type MapHit as Passage, type MapImageInput } from "@/shared/ipc";
import { addBoundary, addSummary, annotationTitle, canAddAnnotation, cancelRelation, changeChildren, removeAnnotation, setAnnotationTitle, startRelation } from "./annotations";
import { center, fitView, reducedChanged, reveal, setCamera, stopCamera, zoomAt } from "./camera";
import { bindGestures, clearGesture, type Gesture } from "./gestures";
import { freezeMapSides } from "./layout";
import { alignableStructure, editResult, foldTarget, locateTopics, MapHistory, resolveReloadSelection, visibleTopics, type Located } from "./ops";
import { passageTitle, refsWithoutSources } from "./refs";
import { applyAppearance, buildRenderTree, decorate, layoutOf, layoutOptions, layoutTheme, prefix, readTheme, refBadges, renderedSides, safeHref, showNote, stopRelayout, afterRender } from "./renderTree";
import { applyTopicStyle, htmlToTitle, newTopic, prepareSheet, toXmind, type Background, type BranchColor, type Line, type MapPalette, type MapTree, type Marker, type Point, type Structure, type Swatch, type Topic, type TopicStyle, type TopicStyleUpdate, type XmindSheet } from "./xmind";

MindMap.usePlugin(RichText);

interface MapImages {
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
  onPassage(ref: string, signal: AbortSignal): void;
  onError(message: string): void;
};
const historyLimit = 100;
const svgIcon = (path: string) => ({ icon: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${path}</svg>`, style: { size: 15 } });

/**
 * 导图编辑器：会话、选中、树的改动、提交文字、历史、销毁。
 * 渲染树和重排在 renderTree，概要、外框、联系线在 annotations，镜头在 camera，指针、滚轮、键盘在 gestures；
 * 没标 private 的字段是给它们读写的，界面只用公开的方法。
 */
export class MapEditor {
  map: MindMap;
  private original: XmindSheet;
  tree: MapTree;
  topics: Map<string, Located>;
  selected = new Set<string>();
  private history = new MapHistory<MapTree, XmindSheet>(historyLimit);
  nodes = new Map<string, RenderNode>();
  look: ReturnType<typeof readTheme>;
  private themeObserver: MutationObserver;
  private resizeObserver: ResizeObserver;
  private abort = new AbortController();
  reduced = matchMedia("(prefers-reduced-motion: reduce)");
  notes: HTMLDivElement;
  frames: MindMap["otherDraw"];
  edges: MindMap["otherDraw"];
  arrow: SvgMarker;
  relationFrom?: string;
  editNext?: string;
  revealNext?: string;
  fitNext = true;
  animateNext = false;
  animation = 0;
  cameraAnimation = 0;
  gesture?: Gesture;
  pointers = new Map<number, Point>();
  pinch?: { center: Point; distance: number };
  previousTouch?: { uid: string; time: number };
  previousClick?: { uid: string; time: number };
  dropTarget?: RenderNode;
  destroyed = false;
  private loadVersion = 0;
  private reloading = false;
  ensureSelection = false;
  restoreFocus = false;
  detachedLayout = new Map<string, Point>();
  detachedSettled = false;
  private edits = new AbortController();
  private imageTicket = 0;
  private imageRequests = new Map<string, number>();
  private draft?: { node: RenderNode; text: string };
  private composeBase?: string;
  adjustedView = false;
  refSources = new Map<string, string>();
  private refsReady: Promise<boolean>;
  highlight?: string;
  avoidNext?: { uid: string; axis: "x" | "y" };
  previousPositions = new Map<string, Point>();
  relayoutTiming?: Animation;
  cameraTiming?: Animation;
  cameraTarget?: { x: number; y: number; scale: number };

  constructor(readonly el: HTMLElement, { original, tree }: ReturnType<typeof prepareSheet>, readonly options: Options) {
    this.original = original;
    this.tree = tree;
    this.topics = locateTopics(this.tree.root);
    this.look = readTheme(el, this.tree.line);
    this.notes = document.createElement("div");
    this.notes.className = "tm-note pith-panel";
    this.notes.hidden = true;
    const { n } = this.look;
    applyAppearance(this);
    this.map = new MindMap({
      el, data: buildRenderTree(this), pith: layoutOptions(this), themeConfig: layoutTheme(this), layout: layoutOf(this), fishboneDeg: this.look.fishboneDeg,
      customInnerElsAppendTo: el, addHistoryOnInit: false, customCheckEnableShortcut: () => false,
      notShowExpandBtn: true, enableDragModifyNodeWidth: false, isDisableDrag: true, disableMouseWheelZoom: true,
      selectTextOnEnterEditText: true, openRealtimeRenderOnNodeTextEdit: true, hoverRectPadding: 0,
      maxTag: Infinity, textContentMargin: n("content-gap"),
      pithTextCommit: (node, html, mode) => this.finishEdit(node, html, mode),
      createNodePrefixContent: (node) => prefix(this, node),
      createNodePostfixContent: (node) => refBadges(this, node),
      hyperlinkIcon: svgIcon('<path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/>'),
      noteIcon: svgIcon('<path d="M21 9a2.4 2.4 0 0 0-.706-1.706l-3.588-3.588A2.4 2.4 0 0 0 15 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2z"/><path d="M15 3v5a1 1 0 0 0 1 1h5"/>'),
      customHyperlinkJump: (url) => { if (safeHref(url)) void api.openUrl(url).catch(console.error); },
      customNoteContentShow: { show: (text, x, y, node) => showNote(this, text, x, y, node), hide: () => { this.notes.hidden = true; } },
    });
    this.map.command.pause();
    el.append(this.notes);
    this.frames = this.map.draw.group().back();
    this.edges = this.map.associativeLineDraw.group();
    this.arrow = this.edges.marker(8, 8, (mark) => { mark.path("M1 1L7 4L1 7").addClass("tm-relationship-arrow"); }).ref(7, 4).orient("auto");
    this.map.on("node_tree_render_end", () => afterRender(this));
    this.map.on("node_text_edit_change", ({ node, text, richText }) => {
      if (!richText || !this.map.richText.showTextEdit) return;
      this.draft = { node, text };
      this.options.onChange();
    });
    this.themeObserver = new MutationObserver(() => {
      this.map.richText.hideEditText();
      this.look = readTheme(el, this.line);
      this.detachedLayout.clear();
      this.detachedSettled = false;
      this.redraw(false, "changeTheme");
    });
    this.themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "data-palette"] });
    this.resizeObserver = new ResizeObserver(() => { if (el.clientWidth && el.clientHeight) this.map.resize(); });
    this.resizeObserver.observe(el);
    const signal = this.abort.signal;
    bindGestures(this, signal);
    el.addEventListener("compositionstart", this.compositionStart, { signal, capture: true });
    el.addEventListener("compositionend", () => { this.composeBase = undefined; }, { signal, capture: true });
    this.reduced.addEventListener("change", () => reducedChanged(this), { signal });
    this.refsReady = this.resolveRefs();
  }

  get structure() { return this.tree.structure; }
  set structure(value: Structure) {
    if (value === this.structure) return;
    this.fitNext = true;
    this.change(() => { this.tree.structure = value; });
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
  /** 自动平衡（只有思维导图）；关掉时把此刻右边的枝数记成 right-number，图不跳 */
  get balanced() { return this.tree.balanced; }
  set balanced(value: boolean) {
    if (value === this.balanced) return;
    this.change(() => {
      if (value) this.tree.balanced = true;
      else changeChildren(this, () => freezeMapSides(this.tree, renderedSides(this)));
    });
  }
  /** 同级对齐：组织图、时间线、鱼骨图不生效 */
  get align() { return this.tree.align; }
  set align(value: boolean) { if (value !== this.align) this.change(() => { this.tree.align = value; }); }
  get alignable() { return alignableStructure(this.structure); }
  /** 主题层叠：分支自由布局里放下时允许压住别的 */
  get overlap() { return this.tree.overlap; }
  set overlap(value: boolean) { if (value !== this.overlap) this.change(() => { this.tree.overlap = value; }); }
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

  get editSignal() { return this.edits.signal; }
  pauseEdits() { this.edits.abort(); }
  resumeEdits() { if (this.editSignal.aborted && !this.destroyed) this.edits = new AbortController(); }

  get sources() { return this.tree.sources; }
  get highlightedSource() { return this.highlight; }

  highlightSource(source?: string) {
    this.highlight = source;
    decorate(this);
    this.options.onSelect(this.selection());
  }

  private async resolveRefs() {
    const handles = [...new Set([...this.topics.values()].flatMap(({ topic }) => topic.refs))];
    if (!handles.length) return true;
    const version = this.loadVersion;
    try {
      const found = await api.mapRefs(handles, this.sources);
      if (this.destroyed || version !== this.loadVersion) return false;
      for (const [ref, source] of Object.entries(found)) if (!this.refSources.has(ref)) this.refSources.set(ref, source);
      this.redraw(false);
      return true;
    } catch {
      return false;
    }
  }

  async setSources(sources: string[]) {
    const signal = this.editSignal;
    if (signal.aborted) return false;
    if (sources.length === this.sources.length && sources.every((source, index) => source === this.sources[index])) return true;
    const removed = new Set(this.sources.filter((source) => !sources.includes(source)));
    if (removed.size && !await this.refsReady) {
      if (signal.aborted) return false;
      this.refsReady = this.resolveRefs();
      if (!await this.refsReady) {
        if (!signal.aborted) this.options.onError("编号读取失败");
        return false;
      }
    }
    if (signal.aborted) return false;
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

  /** 拉入一段原文当子主题；已经拉过的回到那个主题。交回选中的主题 */
  pullPassage(uid: string, hit: Passage) {
    if (this.editSignal.aborted) return undefined;
    const entry = this.topics.get(uid);
    if (!entry || entry.kind === "summary" || !this.sources.includes(hit.source)) return undefined;
    const { topic } = entry;
    const existing = topic.attached.find((child) => child.refs.includes(hit.passage));
    const learnedSource = this.refSources.get(hit.passage) !== hit.source;
    this.refSources.set(hit.passage, hit.source);
    if (existing) {
      if (topic.folded) this.change(() => {
        topic.folded = false;
        this.selected = new Set([existing.uid]);
        this.revealNext = existing.uid;
      });
      else {
        this.select([existing.uid]);
        if (learnedSource) {
          this.revealNext = existing.uid;
          this.redraw(false);
        } else reveal(this, existing.uid);
      }
      return existing.uid;
    }
    const child = newTopic(passageTitle(hit.text) || hit.passage);
    child.note = hit.text;
    child.refs = [hit.passage];
    this.revealNext = child.uid;
    this.change(() => {
      topic.folded = false;
      topic.attached.push(child);
      this.selected = new Set([child.uid]);
    });
    return child.uid;
  }

  topicRect(uid: string) { return this.nodes.get(uid)?.group.node.getBoundingClientRect(); }

  load(sheet: XmindSheet, { keepView = false } = {}) {
    const { original, tree } = prepareSheet(sheet);
    const hadFocus = this.el.contains(document.activeElement) || !document.activeElement || document.activeElement === document.body;
    if (!this.editSignal.aborted) {
      this.pauseEdits();
      this.resumeEdits();
    }
    stopCamera(this);
    stopRelayout(this);
    clearGesture(this);
    this.pointers.clear();
    this.pinch = undefined;
    // 正改着字：原来的字是藏着的，换完要重新画出来
    const redrawAll = this.map.richText.showTextEdit ? "changeTheme" : undefined;
    this.reloading = true;
    try { this.map.richText.hideEditText(undefined, "cancel"); }
    finally { this.reloading = false; }
    this.original = original;
    this.tree = tree;
    this.history.clear();
    this.loadVersion++;
    this.relationFrom = undefined;
    this.editNext = undefined;
    this.revealNext = undefined;
    this.avoidNext = undefined;
    this.el.classList.remove("tm-linking");
    if (!keepView) this.adjustedView = false;
    this.selected = new Set(resolveReloadSelection(this.selected, visibleTopics(this.tree.root), this.tree.root.uid, keepView));
    this.ensureSelection = true;
    this.restoreFocus = hadFocus;
    this.fitNext = !keepView;
    this.highlight = undefined;
    this.refSources.clear();
    this.refresh(false, redrawAll);
    if (hadFocus) this.el.focus({ preventScroll: true });
    this.refsReady = this.resolveRefs();
  }

  /**
   * 导图 AI 写了这张画布（`round` 是小窗的那一回）：安静换成磁盘上的新版，镜头、选中照旧；整回算撤销栈里的一步，
   * ⌘Z 回到 AI 改之前（撤了照常自动存盘），⌘⇧Z 再回来。磁盘上就是这一版，不算改动、不存
   */
  adopt(sheet: XmindSheet, round: unknown) {
    const { original, tree } = prepareSheet(sheet);
    const hadSelection = this.selected.size > 0;
    const hadFocus = this.el.contains(document.activeElement);
    stopCamera(this);
    stopRelayout(this);
    // 正改着字：原来的字是藏着的，换完要重新画出来
    const redrawAll = this.map.richText.showTextEdit ? "changeTheme" : undefined;
    this.reloading = true;
    try { this.map.richText.hideEditText(undefined, "cancel"); }
    finally { this.reloading = false; }
    this.history.adopt(this.tree, this.original, round);
    this.fitNext = tree.structure !== this.structure;
    this.original = original;
    this.tree = tree;
    this.loadVersion++;
    if (hadSelection) {
      this.selected = new Set(resolveReloadSelection(this.selected, visibleTopics(this.tree.root), this.tree.root.uid, true));
      this.ensureSelection = true;
    }
    if (hadFocus) this.restoreFocus = true;
    this.refresh(true, redrawAll);
    if (hadFocus) this.el.focus({ preventScroll: true });
    this.refsReady = this.resolveRefs();
  }

  change(edit: () => void, animate = true) {
    const before = structuredClone(this.tree);
    edit();
    this.history.record(before, this.original);
    this.refresh(animate);
    this.options.onChange();
  }

  undo() { this.step("undo"); }

  redo() { this.step("redo"); }

  private step(way: "undo" | "redo") {
    this.map.richText.hideEditText();
    const next = this.history[way](this.tree, this.original);
    if (!next) return;
    this.fitNext = next.tree.structure !== this.structure;
    this.tree = next.tree;
    this.original = next.original;
    this.refresh();
    this.options.onChange();
  }

  private refresh(animate = true, source?: string) {
    this.detachedLayout.clear();
    this.detachedSettled = false;
    this.topics = locateTopics(this.tree.root);
    if (this.highlight && !this.sources.includes(this.highlight)) this.highlight = undefined;
    for (const uid of this.selected) if (!this.topics.has(uid)) this.selected.delete(uid);
    if (this.relationFrom && !this.topics.has(this.relationFrom)) cancelRelation(this);
    this.redraw(animate, source);
    this.options.onSelect(this.selection());
  }

  redraw(animate: boolean, source?: string) {
    this.animateNext ||= animate;
    applyAppearance(this);
    Object.assign(this.map.opt.pith, layoutOptions(this));
    this.map.opt.fishboneDeg = this.look.fishboneDeg;
    this.map.setThemeConfig(layoutTheme(this), true);
    if (this.map.opt.layout !== layoutOf(this)) {
      const view = this.map.view;
      const { x, y, scale } = view;
      this.map.setLayout(layoutOf(this), true);
      setCamera(this, x, y, scale);
    }
    this.map.renderer.setData(buildRenderTree(this));
    this.map.render(null, source);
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

  select(ids: Iterable<string>) {
    this.selected = new Set(ids);
    decorate(this);
    this.options.onSelect(this.selection());
  }

  active() { return this.selected.values().next().value; }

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
        changeChildren(this, () => list.splice(at, 0, child));
      } else {
        topic.folded = false;
        topic.attached.push(child);
      }
      this.selected = new Set([child.uid]);
      this.editNext = child.uid;
      this.revealNext = child.uid;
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
      this.revealNext = child.uid;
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
      changeChildren(this, () => {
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

  editText(uid = this.active()) { if (uid) this.openEdit(uid, false); }

  editRoot() {
    const { uid } = this.tree.root;
    if (this.nodes.has(uid)) this.openEdit(uid, true);
    else this.editNext = uid;
  }

  openEdit(uid: string, inserting: boolean) {
    const node = this.nodes.get(uid);
    if (!node) return;
    if (!inserting) stopRelayout(this);
    stopCamera(this);
    this.selected = new Set([uid]);
    decorate(this);
    this.options.onSelect(this.selection());
    this.rich.isCompositing = false;
    this.composeBase = undefined;
    void this.map.renderer.textEdit.show({ node, isInserting: inserting });
  }

  private get rich() { return this.map.richText as MindMap["richText"] & { isCompositing: boolean; getEditText(): string }; }

  /** 输入法开始组合时记下组合前的字：组合没结束就收起编辑，只提交组合前的 */
  private compositionStart = () => {
    if (this.rich.showTextEdit && this.composeBase === undefined) this.composeBase = this.rich.getEditText();
  };

  private finishEdit(node: RenderNode, edited: string, mode: EditMode) {
    if (this.reloading) {
      this.rich.isCompositing = false;
      this.composeBase = undefined;
      this.draft = undefined;
      return;
    }
    const composing = this.rich.isCompositing;
    const html = composing && this.composeBase !== undefined ? this.composeBase : edited;
    this.rich.isCompositing = false;
    this.composeBase = undefined;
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
    if (!topics.length) return;
    const folded = foldTarget(topics);
    this.change(() => { for (const topic of topics) topic.folded = folded; });
  }

  canAddAnnotation() { return canAddAnnotation(this); }

  addSummary() { addSummary(this); }

  addBoundary(title?: string) { addBoundary(this, title); }

  startRelation(uid = this.active()) { startRelation(this, uid); }

  annotationTitle(hit: MapHit) { return annotationTitle(this, hit); }

  setAnnotationTitle(hit: MapHit, title: string) { setAnnotationTitle(this, hit, title); }

  removeAnnotation(hit: MapHit) { removeAnnotation(this, hit); }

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
    const signal = this.editSignal;
    if (signal.aborted || !uid || !this.topics.has(uid)) return;
    const ticket = ++this.imageTicket;
    this.imageRequests.set(uid, ticket);
    if (!input) {
      const topic = this.topics.get(uid)?.topic;
      if (topic?.image) this.change(() => { delete topic.image; });
      return;
    }
    // 解码回来时换了图、换了会话，或这个主题后来又选了别的图，结果丢掉
    const current = () => !signal.aborted && this.imageRequests.get(uid) === ticket;
    const src = await editResult(signal, () => this.options.images.put(input));
    if (src === undefined || !current()) return;
    const image = new Image();
    image.src = this.options.images.url(src);
    try { await image.decode(); }
    catch { if (current()) throw "图片打不开。"; return; }
    const topic = this.topics.get(uid)?.topic;
    if (!topic || !current()) return;
    const scale = Math.min(1, this.look.n("max-image-size") / Math.max(image.naturalWidth, image.naturalHeight));
    // 主题加了图会变大：超出看得见的区域时镜头跟过去
    this.revealNext = uid;
    this.change(() => { topic.image = { ...topic.image, src, width: Math.round(image.naturalWidth * scale), height: Math.round(image.naturalHeight * scale) }; });
  }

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

  fit(animate = true) { fitView(this, animate); }

  fitIfUnmoved(animate = true) { if (!this.adjustedView) fitView(this, animate); }

  focus() { this.el.focus({ preventScroll: true }); }

  zoom(k: number, at = { x: this.el.clientWidth / 2, y: this.el.clientHeight / 2 }) { zoomAt(this, k, at); }

  destroy() {
    this.pauseEdits();
    this.reloading = true;
    try { this.map.richText.hideEditText(undefined, "cancel"); }
    finally { this.reloading = false; }
    this.destroyed = true;
    this.abort.abort();
    clearTimeout(this.gesture?.timer);
    stopRelayout(this);
    stopCamera(this);
    this.resizeObserver.disconnect();
    this.themeObserver.disconnect();
    this.map.destroy();
  }
}
