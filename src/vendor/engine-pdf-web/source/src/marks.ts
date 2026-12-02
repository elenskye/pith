// 标注交给 App 存：标注不进 Plan、不写文件。
// App 交已有的标注（物理页 + PDF 坐标），这里画在页上、能点选、拖着挪、拉大小（onResize）、跨页（acrossPages）、
// 在页上写文本框的字（editText / onText）；画标注的工具画完交回草稿（带选中的字），App 存好后再用 setMarks 交回来。
// 删除、改颜色、改文字由 App 做完再 setMarks。坐标一律是 PDF 点（左下原点，含 CropBox 偏移），页码是物理页码（从 1 起）。
import { SVG, toPdf, viewBox } from "./geometry.js";
import { bounds, type Point, type Rect } from "./plan.js";
import type { EditorViewer, PageView } from "./viewer.js";

export type AppMarkKind = "highlight" | "underline" | "strikeout" | "note" | "textBox" | "ink" | "rectangle" | "ellipse" | "line" | "arrow";
export type AppMarkTool = "select" | AppMarkKind;

export interface AppMark {
  id: string;
  page: number;
  kind: AppMarkKind;
  /** CSS 颜色 */
  color: string;
  /** 文字标注：一行一个框；便签：图标的框；文本框、矩形、椭圆：外框 */
  rects: readonly Rect[];
  /** 手绘：几笔；直线、箭头：[[起点, 终点]] */
  points?: readonly (readonly Point[])[];
  /** 线宽（pt） */
  width?: number;
  /** 文本框里的字 */
  text?: string;
  /** 字号（pt） */
  fontSize?: number;
  /** 有评论：画一个小角标 */
  comment?: boolean;
  /** 只能看（来自 PDF 文件本身之类）：能点选，不能拖 */
  readOnly?: boolean;
  /** 文字标注跨页：后面几页上的框，同一个 id；画、点选都算这一个 */
  continues?: readonly AppMarkPart[];
}

/** 文字标注在后面一页上的那一截 */
export interface AppMarkPart {
  page: number;
  rects: readonly Rect[];
  /** 这一页上选中的字（只在草稿里） */
  selected?: string;
}

/** 拉大小的手柄：框的四个角（屏幕上的左上、右上、左下、右下），直线、箭头的两头 */
export type AppMarkHandle = "nw" | "ne" | "sw" | "se" | "start" | "end";

/** 工具画完交回的：存好以后 App 给它一个 id、放进 setMarks */
export type AppMarkDraft = Omit<AppMark, "id"> & {
  /** 文字标注选中的字 */
  selected?: string;
};

export interface AppMarkStyle {
  color: string;
  /** 手绘、形状的线宽（pt） */
  width: number;
  /** 文本框的字号（pt） */
  fontSize: number;
}

export interface AppMarkOptions {
  /** 画完一个：App 存起来 */
  onCreate?: (draft: AppMarkDraft) => void;
  /** 点选了一个（null：点了空白处） */
  onSelect?: (id: string | null, mark: AppMark | null) => void;
  /** 拖着挪了一个：新的框和线 */
  onMove?: (id: string, moved: Pick<AppMark, "rects" | "points">) => void;
  /** 拉了大小：选中的文本框、矩形、椭圆、手绘拖角上的手柄，直线、箭头拖两头。给了才出手柄 */
  onResize?: (id: string, resized: Pick<AppMark, "rects" | "points">) => void;
  /** 文本框在页上写完了（`editText` 或双击文本框；失焦、Esc、⌘↩ 算写完）：写的字。给了才能在页上写 */
  onText?: (id: string, text: string) => void;
  /** 选字跨页（v0.10.0）：`selectionBox`、`fromSelection` 也认跨页的选区，草稿后面几页的框放在 `continues`。默认不认 */
  acrossPages?: boolean;
}

type Grip = { mark: AppMark; handle: AppMarkHandle; corner: Point };
type Draft = { page: number; view: PageView; pointer: number; start: Point; points: Point[]; moving?: AppMark; resizing?: Grip };
type Editor = { id: string; page: number; area: HTMLTextAreaElement; before: string };

const NOTE_SIZE = 22;
const TEXT_BOX = { width: 180, height: 44 };
/** 点到一条线上算选中：离线多少点以内 */
const HIT = 4;
/** 手柄的大小（屏幕像素）和拉到最小多大（pt） */
const HANDLE = 7;
const MIN_SIZE = 4;

export class AppMarks {
  readonly #viewer: EditorViewer;
  readonly #options: AppMarkOptions;
  readonly #events = new AbortController();
  #marks: AppMark[] = [];
  #byPage = new Map<number, AppMark[]>();
  #selected: string | null = null;
  #tool: AppMarkTool = "select";
  #style: AppMarkStyle = { color: "#ffd400", width: 2, fontSize: 12 };
  #draft: Draft | null = null;
  #layers = new Map<number, SVGSVGElement>();
  #editor: Editor | null = null;

  constructor(viewer: EditorViewer, options: AppMarkOptions = {}) {
    this.#viewer = viewer;
    this.#options = options;
    const container = viewer.container;
    const signal = this.#events.signal;
    for (const name of ["pagerendered", "pagerender"]) {
      viewer.events.on(name, ({ pageNumber }: { pageNumber: number }) => this.#drawPage(pageNumber), { signal });
    }
    viewer.events.on("scalechanging", () => { this.#finishText(); queueMicrotask(() => this.#drawAll()); }, { signal });
    container.addEventListener("pointerdown", event => this.#down(event), { signal });
    container.addEventListener("dblclick", event => this.#double(event), { signal });
    container.addEventListener("pointermove", event => this.#move(event), { signal });
    container.addEventListener("pointerup", event => this.#up(event), { signal });
    container.addEventListener("pointercancel", () => { this.#draft = null; this.#drawAll(); }, { signal });
  }

  get tool(): AppMarkTool { return this.#tool; }
  get selected(): string | null { return this.#selected; }
  get marks(): readonly AppMark[] { return this.#marks; }

  /** App 交全部标注（存好、改好、删好以后再交一次） */
  setMarks(marks: readonly AppMark[]): void {
    this.#marks = marks.slice();
    this.#byPage.clear();
    for (const m of this.#marks) {
      for (const page of pagesOf(m)) {
        const list = this.#byPage.get(page);
        if (list) list.push(m);
        else this.#byPage.set(page, [m]);
      }
    }
    if (this.#selected && !this.#marks.some(m => m.id === this.#selected)) this.#selected = null;
    const editing = this.#editor;
    if (editing && !this.#marks.some(m => m.id === editing.id)) this.#closeText();
    this.#drawAll();
  }

  setTool(tool: AppMarkTool): void {
    // 换成画别的工具时写完文本框；换回「选择」不算（App 建好文本框就换回选择，接着在页上写）
    if (tool !== this.#tool && tool !== "select") this.#finishText();
    this.#tool = tool;
    this.#draft = null;
    this.#viewer.container.dataset.engineMarkTool = tool;
    this.#drawAll();
  }

  setStyle(style: Partial<AppMarkStyle>): void {
    this.#style = { ...this.#style, ...style };
  }

  /** 选中一个（App 从列表里点的）；滚到它那一页 */
  select(id: string | null, scroll = false): void {
    this.#selected = id;
    this.#drawAll();
    const mark = id ? this.#marks.find(m => m.id === id) : undefined;
    if (mark && scroll) {
      const r = mark.rects[0] ?? (mark.points?.[0]?.[0] ? { ...mark.points[0][0], width: 0, height: 0 } : undefined);
      this.#viewer.spotlight(mark.page, [], { scroll: true, at: r });
    }
  }

  /** 把选中的字做成文字标注的草稿（App 在浮动工具条上点了颜色）。不在字上：null；跨页：没开 `acrossPages` 时 null，开了时后面几页在 `continues` */
  fromSelection(kind: "highlight" | "underline" | "strikeout"): AppMarkDraft | null {
    const selection = this.#viewer.container.ownerDocument.getSelection();
    const parts = this.#selectionParts();
    if (!parts?.length || !selection) return null;
    const selected = selection.toString().replace(/\s+/g, " ").trim();
    selection.removeAllRanges();
    const [first, ...rest] = parts;
    const draft: AppMarkDraft = { page: first.page, kind, color: this.#style.color, rects: first.rects, selected };
    return rest.length ? { ...draft, continues: rest } : draft;
  }

  /** 选中的字在哪一页、屏幕上的位置（App 放浮动工具条用）；没选：null；跨页：没开 `acrossPages` 时 null，开了时 `page` 是第一页、`last` 是最后一页 */
  selectionBox(): { page: number; last: number; client: DOMRect; text: string } | null {
    const selection = this.#viewer.container.ownerDocument.getSelection();
    if (!selection?.rangeCount || selection.isCollapsed) return null;
    const range = selection.getRangeAt(0);
    const ends = this.#selectionEnds(range);
    if (!ends) return null;
    const text = selection.toString().replace(/\s+/g, " ").trim();
    return text ? { page: ends.first.number, last: ends.last.number, client: range.getBoundingClientRect(), text } : null;
  }

  /** 选区的头尾在哪两页（都在字上）；跨页而没开 `acrossPages`：undefined */
  #selectionEnds(range: Range): { first: { number: number; view: PageView }; last: { number: number; view: PageView } } | undefined {
    const first = this.#pageOf(range.startContainer);
    const last = this.#pageOf(range.endContainer);
    if (!first || !last || last.number < first.number) return undefined;
    if (last.number !== first.number && !this.#options.acrossPages) return undefined;
    if (!first.view.div.querySelector(".textLayer")?.contains(range.startContainer)) return undefined;
    if (!last.view.div.querySelector(".textLayer")?.contains(range.endContainer)) return undefined;
    return { first, last };
  }

  /** 选区在每一页上的字框（一页一截，按页序；只算画出来了的页） */
  #selectionParts(): AppMarkPart[] | null {
    const selection = this.#viewer.container.ownerDocument.getSelection();
    if (!selection?.rangeCount || selection.isCollapsed) return null;
    const range = selection.getRangeAt(0);
    const ends = this.#selectionEnds(range);
    if (!ends) return null;
    const parts: AppMarkPart[] = [];
    for (let n = ends.first.number; n <= ends.last.number; n++) {
      const view = n === ends.first.number ? ends.first.view : n === ends.last.number ? ends.last.view : this.#viewer.pageView(n);
      const textLayer = view?.div.querySelector(".textLayer");
      if (!view || !textLayer) continue;
      const rects: Rect[] = [];
      const words: string[] = [];
      const doc = textLayer.ownerDocument;
      const walker = doc.createTreeWalker(textLayer, NodeFilter.SHOW_TEXT);
      for (let node = walker.nextNode() as Text | null; node; node = walker.nextNode() as Text | null) {
        if (!node.data.trim() || !range.intersectsNode(node)) continue;
        const part = doc.createRange();
        part.setStart(node, node === range.startContainer ? range.startOffset : 0);
        part.setEnd(node, node === range.endContainer ? range.endOffset : node.length);
        words.push(part.toString());
        for (const r of part.getClientRects()) {
          if (r.width < 0.5 || r.height < 0.5) continue;
          rects.push(bounds([toPdf(view, r.left, r.top), toPdf(view, r.right, r.bottom)]));
        }
      }
      if (rects.length) parts.push({ page: n, rects: mergeLines(rects), selected: words.join(" ").replace(/\s+/g, " ").trim() });
    }
    return parts.length ? parts : null;
  }

  /** 在页上写这个文本框的字（App 刚建好一个文本框时调；双击文本框也会）。不是文本框、只能看、那一页没画出来、没给 onText：false */
  editText(id: string): boolean {
    const mark = this.#marks.find(m => m.id === id);
    if (!mark || mark.kind !== "textBox" || mark.readOnly || !this.#options.onText) return false;
    const view = this.#viewer.pageView(mark.page);
    if (!view?.div.querySelector(".canvasWrapper")) return false;
    if (this.#editor?.id === id) {
      this.#editor.area.focus();
      return true;
    }
    this.#finishText();
    const doc = view.div.ownerDocument;
    const area = doc.createElement("textarea");
    area.className = "engine-pdf-mark-editor";
    area.value = mark.text ?? "";
    area.spellcheck = false;
    area.setAttribute("aria-label", "文本框里的字");
    const b = viewBox(view, mark.rects[0] ?? { x: 0, y: 0, width: TEXT_BOX.width, height: TEXT_BOX.height });
    const w = view.viewport.width, h = view.viewport.height, scale = view.viewport.scale;
    Object.assign(area.style, {
      position: "absolute", left: `${(b.x / w) * 100}%`, top: `${(b.y / h) * 100}%`, width: `${(b.width / w) * 100}%`, height: `${(b.height / h) * 100}%`,
      zIndex: "4", margin: "0", boxSizing: "border-box", resize: "none", overflow: "hidden",
      fontSize: `${(mark.fontSize ?? 12) * scale}px`, lineHeight: "1.3", padding: `${2 * scale}px ${4 * scale}px`, whiteSpace: "pre-wrap",
    });
    // 标注的颜色交给 App 的样式用（`.engine-pdf-mark-editor` 里 `var(--engine-pdf-mark-color)`）
    area.style.setProperty("--engine-pdf-mark-color", mark.color);
    area.addEventListener("keydown", event => {
      if (event.key === "Escape" || (event.key === "Enter" && (event.metaKey || event.ctrlKey))) {
        event.preventDefault();
        this.#finishText();
      }
      // 打字时的 Delete、方向键不交给 App（别删了选中的标注、翻了页）
      if (!event.metaKey && !event.ctrlKey) event.stopPropagation();
    });
    area.addEventListener("blur", () => this.#finishText());
    area.addEventListener("pointerdown", event => event.stopPropagation());
    view.div.append(area);
    this.#editor = { id, page: mark.page, area, before: area.value };
    this.#drawPage(mark.page);
    area.focus();
    area.setSelectionRange(area.value.length, area.value.length);
    return true;
  }

  /** 正在页上写的文本框（没有：null） */
  get editing(): string | null { return this.#editor?.id ?? null; }

  /** 写完：交回写的字（没改不交），收起编辑框 */
  #finishText(): void {
    const e = this.#editor;
    if (!e) return;
    const text = e.area.value;
    this.#closeText();
    if (text !== e.before) this.#options.onText?.(e.id, text);
  }

  #closeText(): void {
    const e = this.#editor;
    if (!e) return;
    this.#editor = null;
    e.area.remove();
    this.#drawPage(e.page);
  }

  /** 一个标注在屏幕上的位置（App 放编辑框用）；那一页没画出来：null */
  clientRect(id: string): DOMRect | null {
    const mark = this.#marks.find(m => m.id === id);
    const view = mark && this.#viewer.pageView(mark.page);
    if (!mark || !view) return null;
    const box = view.div.querySelector(".canvasWrapper")?.getBoundingClientRect() ?? view.div.getBoundingClientRect();
    const b = viewBox(view, extent(mark));
    const sx = box.width / view.viewport.width, sy = box.height / view.viewport.height;
    return new DOMRect(box.left + b.x * sx, box.top + b.y * sy, b.width * sx, b.height * sy);
  }

  destroy(): void {
    this.#finishText();
    this.#events.abort();
    for (const layer of this.#layers.values()) layer.remove();
    this.#layers.clear();
  }

  // ---------- 指针 ----------

  #down(event: PointerEvent): void {
    if (event.button !== 0) return;
    const page = this.#pageOf(event.target as Node);
    if (!page) return;
    const at = toPdf(page.view, event.clientX, event.clientY);
    const tool = this.#tool;
    if (tool === "select") {
      // 选中的那个角上的手柄：拉大小
      const handle = this.#handleAt(page.number, at, page.view);
      if (handle) {
        event.preventDefault();
        this.#draft = { page: page.number, view: page.view, pointer: event.pointerId, start: at, points: [at], resizing: handle };
        this.#capture(event.pointerId);
        return;
      }
      // 点在标注上：选中；已经选中、能挪的：拖着挪
      const hit = this.#hit(page.number, at, page.view);
      if (!hit) return;
      if (hit.id !== this.#selected) {
        this.#selected = hit.id;
        this.#options.onSelect?.(hit.id, hit);
        this.#drawAll();
      }
      if (!hit.readOnly && !isTextMarkup(hit.kind)) {
        event.preventDefault();
        this.#draft = { page: page.number, view: page.view, pointer: event.pointerId, start: at, points: [at], moving: hit };
        this.#capture(event.pointerId);
      }
      return;
    }
    if (isTextMarkup(tool)) return; // 选字以后在 up 里做
    event.preventDefault();
    if (tool === "note") {
      this.#create({ page: page.number, kind: "note", color: this.#style.color, rects: [{ x: at.x - NOTE_SIZE / 2, y: at.y - NOTE_SIZE / 2, width: NOTE_SIZE, height: NOTE_SIZE }] });
      return;
    }
    this.#draft = { page: page.number, view: page.view, pointer: event.pointerId, start: at, points: [at] };
    this.#capture(event.pointerId);
  }

  #move(event: PointerEvent): void {
    const d = this.#draft;
    if (!d) this.#hover(event);
    if (d?.pointer !== event.pointerId) return;
    d.points.push(toPdf(d.view, event.clientX, event.clientY));
    this.#drawPage(d.page);
  }

  #up(event: PointerEvent): void {
    const tool = this.#tool;
    if (isTextMarkup(tool) && !this.#draft) {
      const draft = this.fromSelection(tool);
      if (draft) this.#create(draft);
      return;
    }
    if (tool === "select" && !this.#draft && event.button === 0) {
      // 点在空白处（没拖出选区）：取消选中
      const page = this.#pageOf(event.target as Node);
      const selection = this.#viewer.container.ownerDocument.getSelection();
      if (page && this.#selected && (selection?.isCollapsed ?? true) && !this.#hit(page.number, toPdf(page.view, event.clientX, event.clientY), page.view)) {
        this.#selected = null;
        this.#options.onSelect?.(null, null);
        this.#drawAll();
      }
      return;
    }
    const d = this.#draft;
    if (d?.pointer !== event.pointerId) return;
    this.#draft = null;
    const end = toPdf(d.view, event.clientX, event.clientY);
    if (d.resizing) {
      const { mark, handle, corner } = d.resizing;
      if (Math.hypot(end.x - d.start.x, end.y - d.start.y) >= 1) this.#options.onResize?.(mark.id, resize(mark, handle === "start" || handle === "end" ? handle : corner, end));
      this.#drawPage(d.page);
      return;
    }
    if (d.moving) {
      const dx = end.x - d.start.x, dy = end.y - d.start.y;
      if (Math.hypot(dx, dy) >= 1) this.#options.onMove?.(d.moving.id, shift(d.moving, dx, dy));
      this.#drawPage(d.page);
      return;
    }
    const draft = this.#shape(d, end);
    if (draft) this.#create(draft);
    else this.#drawPage(d.page);
  }

  /** 双击文本框：在页上写字 */
  #double(event: MouseEvent): void {
    if (this.#tool !== "select" || !this.#options.onText) return;
    const page = this.#pageOf(event.target as Node);
    if (!page) return;
    const hit = this.#hit(page.number, toPdf(page.view, event.clientX, event.clientY), page.view);
    if (hit?.kind === "textBox" && !hit.readOnly) {
      event.preventDefault();
      this.#viewer.container.ownerDocument.getSelection()?.removeAllRanges();
      this.editText(hit.id);
    }
  }

  /** 鼠标停在手柄上：容器上标 `data-engine-mark-handle`（nwse、nesw、point），App 换光标 */
  #hover(event: PointerEvent): void {
    const box = this.#viewer.container;
    const page = this.#tool === "select" && this.#selected ? this.#pageOf(event.target as Node) : undefined;
    const hit = page && this.#handleAt(page.number, toPdf(page.view, event.clientX, event.clientY), page.view);
    const cursor = hit ? (hit.handle === "start" || hit.handle === "end" ? "point" : hit.handle === "nw" || hit.handle === "se" ? "nwse" : "nesw") : "";
    if ((box.dataset.engineMarkHandle ?? "") === cursor) return;
    if (cursor) box.dataset.engineMarkHandle = cursor;
    else delete box.dataset.engineMarkHandle;
  }

  /** 这一点在选中的那个标注的哪个手柄上（没给 onResize、只能看、不能拉的：没有手柄） */
  #handleAt(page: number, at: Point, view: PageView): Grip | undefined {
    if (!this.#options.onResize || !this.#selected) return undefined;
    const mark = this.#marks.find(m => m.id === this.#selected);
    if (!mark || mark.page !== page || mark.readOnly || !resizable(mark.kind)) return undefined;
    const tol = HANDLE / Math.max(view.viewport.scale, 0.1);
    for (const [handle, p] of handles(mark, view)) {
      if (Math.abs(p.x - at.x) <= tol && Math.abs(p.y - at.y) <= tol) return { mark, handle, corner: p };
    }
    return undefined;
  }

  /** 拖出页面也收得到 move、up；没有真的指针（合成的事件）时不管 */
  #capture(pointer: number): void {
    try {
      this.#viewer.container.setPointerCapture(pointer);
    } catch {
      // 没有这个指针：照样画，只是拖出页面收不到
    }
  }

  #create(draft: AppMarkDraft): void {
    this.#options.onCreate?.(draft);
  }

  /** 拖完：手绘、形状、文本框的草稿；太小的不要 */
  #shape(d: Draft, end: Point): AppMarkDraft | null {
    const { color, width, fontSize } = this.#style;
    const base = { page: d.page, color };
    const box = bounds([d.start, end]);
    switch (this.#tool) {
      case "ink": {
        const pts = simplify(d.points.concat(end));
        if (pts.length < 2) return null;
        const b = bounds(pts);
        return { ...base, kind: "ink", rects: [pad(b, width)], points: [pts], width };
      }
      case "line":
      case "arrow":
        if (Math.hypot(end.x - d.start.x, end.y - d.start.y) < 3) return null;
        return { ...base, kind: this.#tool, rects: [pad(box, Math.max(width, 6))], points: [[d.start, end]], width };
      case "rectangle":
      case "ellipse":
        if (box.width < 3 || box.height < 3) return null;
        return { ...base, kind: this.#tool, rects: [box], width };
      case "textBox": {
        const r = box.width >= 20 && box.height >= 12 ? box : { x: d.start.x, y: d.start.y - TEXT_BOX.height, ...TEXT_BOX };
        return { ...base, kind: "textBox", rects: [r], text: "", fontSize };
      }
      default:
        return null;
    }
  }

  #hit(page: number, at: Point, view: PageView): AppMark | undefined {
    const list = this.#byPage.get(page) ?? [];
    const tol = HIT / Math.max(view.viewport.scale, 0.1);
    // 后画的在上面：倒着找
    for (let i = list.length - 1; i >= 0; i--) {
      const m = list[i];
      if ((m.kind === "ink" || m.kind === "line" || m.kind === "arrow") && m.points) {
        if (m.points.some(stroke => stroke.some((p, j) => j > 0 && nearSegment(at, stroke[j - 1], p) <= tol + (m.width ?? 1)))) return m;
        continue;
      }
      if (m.kind === "rectangle" || m.kind === "ellipse") {
        const r = m.rects[0];
        if (r && inside(at, pad(r, tol)) && !inside(at, pad(r, -tol - (m.width ?? 1)))) return m;
        continue;
      }
      if (rectsOn(m, page).some(r => inside(at, pad(r, tol / 2)))) return m;
    }
    return undefined;
  }

  #pageOf(node: Node | null): { number: number; view: PageView } | undefined {
    const element = node instanceof Element ? node : node?.parentElement;
    const page = element?.closest<HTMLElement>(".page[data-page-number]");
    if (!page || !this.#viewer.container.contains(page)) return undefined;
    const number = Number(page.dataset.pageNumber);
    const view = this.#viewer.pageView(number);
    return view ? { number, view } : undefined;
  }

  // ---------- 画 ----------

  #drawAll(): void {
    const pages = new Set<number>([...this.#byPage.keys(), ...this.#layers.keys()]);
    if (this.#draft) pages.add(this.#draft.page);
    for (const p of pages) this.#drawPage(p);
  }

  #drawPage(page: number): void {
    const view = this.#viewer.pageView(page);
    const old = this.#layers.get(page);
    if (!view?.div.querySelector(".canvasWrapper")) {
      old?.remove();
      this.#layers.delete(page);
      return;
    }
    const doc = view.div.ownerDocument;
    let layer = old && view.div.contains(old) ? old : undefined;
    if (!layer) {
      old?.remove();
      layer = doc.createElementNS(SVG, "svg");
      layer.classList.add("engine-pdf-marks");
      layer.setAttribute("aria-hidden", "true");
      Object.assign(layer.style, { position: "absolute", inset: "0", width: "100%", height: "100%", pointerEvents: "none", zIndex: "3", overflow: "visible" });
      view.div.append(layer);
      this.#layers.set(page, layer);
    }
    layer.setAttribute("viewBox", [0, 0, view.viewport.width, view.viewport.height].join(" "));
    layer.replaceChildren();
    const d = this.#draft;
    const handles = !!this.#options.onResize;
    for (const m of this.#byPage.get(page) ?? []) {
      const at = d && d.page === page ? d.points[d.points.length - 1] : null;
      let shown: AppMark = m.page === page ? m : { ...m, page, rects: rectsOn(m, page), comment: false };
      const grip = d?.resizing;
      if (at && d!.moving?.id === m.id) shown = { ...m, ...shift(m, at.x - d!.start.x, at.y - d!.start.y) };
      if (at && grip?.mark.id === m.id) shown = { ...m, ...resize(m, grip.handle === "start" || grip.handle === "end" ? grip.handle : grip.corner, at) };
      drawMark(layer, view, shown, m.id === this.#selected, false, handles && m.page === page, this.#editor?.id === m.id);
    }
    if (d && !d.moving && d.page === page) {
      const end = d.points[d.points.length - 1];
      const draft = this.#tool === "ink" ? { page, kind: "ink" as const, color: this.#style.color, rects: [], points: [d.points], width: this.#style.width } : this.#shape(d, end);
      if (draft) drawMark(layer, view, { ...draft, id: "" }, false, true);
    }
  }
}

function isTextMarkup(k: AppMarkTool): k is "highlight" | "underline" | "strikeout" {
  return k === "highlight" || k === "underline" || k === "strikeout";
}

/** 能拉大小的种类（文字标注跟着字，便签是图标） */
function resizable(k: AppMarkKind): boolean {
  return k === "textBox" || k === "rectangle" || k === "ellipse" || k === "ink" || k === "line" || k === "arrow";
}

/** 一个标注占了哪几页（跨页的文字标注不止一页） */
export function pagesOf(m: Pick<AppMark, "page" | "continues">): number[] {
  return [m.page, ...(m.continues ?? []).map(p => p.page).filter(p => p !== m.page)];
}

/** 一个标注在某一页上的框 */
export function rectsOn(m: Pick<AppMark, "page" | "rects" | "continues">, page: number): readonly Rect[] {
  if (page === m.page) return m.rects;
  return m.continues?.find(p => p.page === page)?.rects ?? [];
}

/** 外框（框和线一起算）的四个角，按屏幕上的位置叫（页转了也对） */
function corners(m: Pick<AppMark, "kind" | "rects" | "points">, view: PageView): [AppMarkHandle, Point][] {
  const r = m.kind === "ink" ? extent({ rects: [], points: m.points }) : (m.rects[0] ?? extent(m));
  const pts = [{ x: r.x, y: r.y }, { x: r.x + r.width, y: r.y }, { x: r.x, y: r.y + r.height }, { x: r.x + r.width, y: r.y + r.height }];
  const screen = pts.map(p => view.viewport.convertToViewportPoint(p.x, p.y) as number[]);
  const cx = screen.reduce((s, p) => s + p[0], 0) / 4, cy = screen.reduce((s, p) => s + p[1], 0) / 4;
  return pts.map((p, i): [AppMarkHandle, Point] => [`${screen[i][1] < cy ? "n" : "s"}${screen[i][0] < cx ? "w" : "e"}` as AppMarkHandle, p]);
}

/** 选中时画的手柄（PDF 坐标） */
function handles(m: AppMark, view: PageView): [AppMarkHandle, Point][] {
  if (m.kind === "line" || m.kind === "arrow") {
    const s = m.points?.[0];
    return s && s.length >= 2 ? [["start", s[0]], ["end", s[s.length - 1]]] : [];
  }
  return corners(m, view);
}

/**
 * 拉一个手柄到 to：新的框和线。直线、箭头：grip 是 "start" / "end"，挪那一头；
 * 别的：grip 是拖着的那个角（PDF 坐标），对角不动来拉（不翻过去，最小 4 pt），手绘照比例缩放
 */
export function resize(m: Pick<AppMark, "kind" | "rects" | "points" | "width">, grip: "start" | "end" | Point, to: Point): Pick<AppMark, "rects" | "points"> {
  if (m.kind === "line" || m.kind === "arrow") {
    const s = m.points?.[0];
    if (!s || s.length < 2 || typeof grip !== "string") return { rects: m.rects, ...(m.points && { points: m.points }) };
    const start = grip === "start" ? to : s[0], end = grip === "end" ? to : s[s.length - 1];
    const line = [{ x: round(start.x), y: round(start.y) }, { x: round(end.x), y: round(end.y) }];
    return { rects: [pad(bounds(line), Math.max(m.width ?? 2, 6))], points: [line] };
  }
  const box = m.kind === "ink" ? extent({ rects: [], points: m.points }) : (m.rects[0] ?? extent(m));
  const at = typeof grip === "string" ? { x: box.x + box.width, y: box.y + box.height } : grip;
  // 拖的是离 grip 最近的那个角，对角不动
  const corner = { x: Math.abs(at.x - box.x) < Math.abs(at.x - box.x - box.width) ? box.x : box.x + box.width, y: Math.abs(at.y - box.y) < Math.abs(at.y - box.y - box.height) ? box.y : box.y + box.height };
  const anchor = { x: corner.x === box.x ? box.x + box.width : box.x, y: corner.y === box.y ? box.y + box.height : box.y };
  const dirX = Math.sign(corner.x - anchor.x) || 1, dirY = Math.sign(corner.y - anchor.y) || 1;
  const nx = anchor.x + dirX * Math.max(MIN_SIZE, dirX * (to.x - anchor.x));
  const ny = anchor.y + dirY * Math.max(MIN_SIZE, dirY * (to.y - anchor.y));
  if (m.kind === "ink") {
    const sx = box.width ? (nx - anchor.x) / (corner.x - anchor.x) : 1, sy = box.height ? (ny - anchor.y) / (corner.y - anchor.y) : 1;
    const points = (m.points ?? []).map(s => s.map(p => ({ x: round(anchor.x + (p.x - anchor.x) * sx), y: round(anchor.y + (p.y - anchor.y) * sy) })));
    return { rects: [pad(extent({ rects: [], points }), m.width ?? 2)], points };
  }
  const r = bounds([anchor, { x: nx, y: ny }]);
  return { rects: [{ x: round(r.x), y: round(r.y), width: round(r.width), height: round(r.height) }], ...(m.points && { points: m.points }) };
}

function extent(m: Pick<AppMark, "rects" | "points">): Rect {
  const pts: Point[] = m.rects.flatMap(r => [{ x: r.x, y: r.y }, { x: r.x + r.width, y: r.y + r.height }]);
  for (const s of m.points ?? []) pts.push(...s);
  return pts.length ? bounds(pts) : { x: 0, y: 0, width: 0, height: 0 };
}

function pad(r: Rect, n: number): Rect {
  return { x: r.x - n, y: r.y - n, width: r.width + 2 * n, height: r.height + 2 * n };
}

function inside(p: Point, r: Rect): boolean {
  return r.width >= 0 && r.height >= 0 && p.x >= r.x && p.x <= r.x + r.width && p.y >= r.y && p.y <= r.y + r.height;
}

function nearSegment(p: Point, a: Point, b: Point): number {
  const dx = b.x - a.x, dy = b.y - a.y;
  const len = dx * dx + dy * dy;
  const t = len ? Math.max(0, Math.min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / len)) : 0;
  return Math.hypot(p.x - (a.x + t * dx), p.y - (a.y + t * dy));
}

export function shift(m: Pick<AppMark, "rects" | "points">, dx: number, dy: number): Pick<AppMark, "rects" | "points"> {
  return {
    rects: m.rects.map(r => ({ ...r, x: r.x + dx, y: r.y + dy })),
    ...(m.points && { points: m.points.map(s => s.map(p => ({ x: p.x + dx, y: p.y + dy }))) }),
  };
}

/** 手绘的点去掉挤在一起的（小于 0.75 pt），省存储 */
function simplify(points: Point[]): Point[] {
  const out: Point[] = [];
  for (const p of points) {
    const last = out[out.length - 1];
    if (!last || Math.hypot(p.x - last.x, p.y - last.y) >= 0.75) out.push({ x: round(p.x), y: round(p.y) });
  }
  return out;
}

function round(n: number): number {
  return Math.round(n * 100) / 100;
}

/** 同一行的几个字框并成一个（选区跨了几个文字块） */
export function mergeLines(rects: readonly Rect[]): Rect[] {
  const sorted = rects.slice().sort((a, b) => (b.y + b.height / 2) - (a.y + a.height / 2) || a.x - b.x);
  const out: Rect[] = [];
  for (const r of sorted) {
    const last = out[out.length - 1];
    const sameLine = last && Math.abs((last.y + last.height / 2) - (r.y + r.height / 2)) < Math.min(last.height, r.height) * 0.5 && r.x <= last.x + last.width + Math.max(last.height, r.height);
    if (sameLine) out[out.length - 1] = bounds([{ x: last.x, y: last.y }, { x: last.x + last.width, y: last.y + last.height }, { x: r.x, y: r.y }, { x: r.x + r.width, y: r.y + r.height }]);
    else out.push({ ...r });
  }
  return out.map(r => ({ x: round(r.x), y: round(r.y), width: round(r.width), height: round(r.height) }));
}

/** 一个标注画进页面的 SVG。样式交给 App：`.engine-pdf-mark`、`[data-kind]`、`[data-selected]`、`.engine-pdf-mark-draft`、`.engine-pdf-mark-handle` */
function drawMark(layer: SVGSVGElement, view: PageView, m: AppMark, selected: boolean, draft = false, withHandles = false, editing = false): void {
  const doc = layer.ownerDocument;
  const g = doc.createElementNS(SVG, "g");
  g.classList.add("engine-pdf-mark");
  if (draft) g.classList.add("engine-pdf-mark-draft");
  g.dataset.kind = m.kind;
  g.dataset.id = m.id;
  if (selected) g.dataset.selected = "true";
  g.style.color = m.color;
  const el = (tag: string, attrs: Record<string, string | number>, parent: Element = g) => {
    const node = doc.createElementNS(SVG, tag);
    for (const [k, v] of Object.entries(attrs)) node.setAttribute(k, String(v));
    parent.append(node);
    return node;
  };
  const scale = view.viewport.scale;
  const stroke = Math.max(1, (m.width ?? 1.5) * scale);
  const project = (p: Point) => view.viewport.convertToViewportPoint(p.x, p.y);
  switch (m.kind) {
    case "highlight":
      for (const r of m.rects) el("rect", { ...viewBox(view, r), fill: "currentColor", class: "engine-pdf-mark-fill" });
      break;
    case "underline":
    case "strikeout":
      for (const r of m.rects) {
        const b = viewBox(view, r);
        const y = m.kind === "underline" ? b.y + b.height * 0.94 : b.y + b.height * 0.55;
        el("line", { x1: b.x, y1: y, x2: b.x + b.width, y2: y, stroke: "currentColor", "stroke-width": Math.max(1, scale) });
      }
      break;
    case "note": {
      const b = viewBox(view, m.rects[0] ?? { x: 0, y: 0, width: NOTE_SIZE, height: NOTE_SIZE });
      el("path", { d: `M${b.x},${b.y} h${b.width} v${b.height * 0.72} l${-b.width * 0.28},${b.height * 0.28} h${-b.width * 0.72} z`, fill: "currentColor", class: "engine-pdf-mark-note" });
      break;
    }
    case "textBox": {
      const b = viewBox(view, m.rects[0] ?? { x: 0, y: 0, width: TEXT_BOX.width, height: TEXT_BOX.height });
      el("rect", { ...b, fill: "none", stroke: "currentColor", "stroke-width": Math.max(1, scale * 0.75), class: "engine-pdf-mark-frame" });
      const fo = el("foreignObject", { ...b });
      const div = doc.createElement("div");
      div.className = "engine-pdf-mark-text";
      Object.assign(div.style, { fontSize: `${(m.fontSize ?? 12) * scale}px`, lineHeight: "1.3", padding: `${2 * scale}px ${4 * scale}px`, width: "100%", height: "100%", overflow: "hidden", boxSizing: "border-box", whiteSpace: "pre-wrap", wordBreak: "break-word" });
      div.textContent = editing ? "" : (m.text ?? "");
      fo.append(div);
      break;
    }
    case "ink":
      for (const s of m.points ?? []) el("polyline", { points: s.map(p => project(p).join(",")).join(" "), fill: "none", stroke: "currentColor", "stroke-width": stroke, "stroke-linecap": "round", "stroke-linejoin": "round" });
      break;
    case "rectangle":
    case "ellipse": {
      const b = viewBox(view, m.rects[0] ?? { x: 0, y: 0, width: 0, height: 0 });
      if (m.kind === "rectangle") el("rect", { ...b, fill: "none", stroke: "currentColor", "stroke-width": stroke });
      else el("ellipse", { cx: b.x + b.width / 2, cy: b.y + b.height / 2, rx: b.width / 2, ry: b.height / 2, fill: "none", stroke: "currentColor", "stroke-width": stroke });
      break;
    }
    case "line":
    case "arrow": {
      const s = m.points?.[0];
      if (!s || s.length < 2) break;
      const [x1, y1] = project(s[0]), [x2, y2] = project(s[s.length - 1]);
      el("line", { x1, y1, x2, y2, stroke: "currentColor", "stroke-width": stroke, "stroke-linecap": "round" });
      if (m.kind === "arrow") {
        const angle = Math.atan2(y2 - y1, x2 - x1);
        const len = Math.max(8 * scale, stroke * 4);
        const tips = [-0.5, 0.5].map(o => [x2 - Math.cos(angle + o) * len, y2 - Math.sin(angle + o) * len].join(","));
        el("polyline", { points: [tips[0], [x2, y2].join(","), tips[1]].join(" "), fill: "none", stroke: "currentColor", "stroke-width": stroke, "stroke-linecap": "round", "stroke-linejoin": "round" });
      }
      break;
    }
  }
  if (m.comment && m.kind !== "note" && m.rects[0]) {
    const b = viewBox(view, m.rects[0]);
    el("circle", { cx: b.x + b.width, cy: b.y, r: 3 * Math.max(scale, 0.6), fill: "currentColor", class: "engine-pdf-mark-dot" });
  }
  if (selected) {
    const b = viewBox(view, pad(extent(m), 2));
    el("rect", { ...b, fill: "none", class: "engine-pdf-mark-outline", "stroke-dasharray": "4 3" });
    if (withHandles && !m.readOnly && resizable(m.kind)) {
      for (const [handle, p] of handles(m, view)) {
        const [x, y] = view.viewport.convertToViewportPoint(p.x, p.y);
        el("rect", { x: x - HANDLE / 2, y: y - HANDLE / 2, width: HANDLE, height: HANDLE, class: "engine-pdf-mark-handle", "data-handle": handle });
      }
    }
  }
  layer.append(g);
}
