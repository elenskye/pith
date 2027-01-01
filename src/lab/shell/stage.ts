// 画布：下面一层 `paint` 的位图，上面一层照白名单重建的 SVG，最上面一层是拖柄的抓手。画布里的点和拖翻译成参数的变化。
// SVG 每帧全换新，触摸抓在换掉的元素上会被浏览器当场收走，所以抓手单独一层：不重建，每帧只挪到画着的柄上。
import { h } from "./dom";
import { rebuild } from "./svg";
import { Flight } from "./flight";
import { acceptText, nudge, snap, written, type Dial, type Param, type Scalar } from "./values";

type Axis = "x" | "y";
/** `drawn`：这一帧画着的柄，`at` 是它在图里的位置，占图宽、图高的几成 */
type Grip = { el: HTMLElement; drawn: Element; param: Dial; axis: Axis; from: number; to: number; at: { x: number; y: number; width: number; height: number } };
/** `off`：抓的地方离柄心多远（viewBox 单位）；`was`：抓之前的值，手势被浏览器收走时放回去 */
type Drag = { pointer: number; grip: Grip; from: number; to: number; off: number; was: number };
type Pan = { pointer: number; x: number; y: number; from: { x: number; y: number } };

type Hooks = {
  /** `held`：正拖着，直接跟手 */
  set(id: string, value: Scalar, held?: boolean): void;
  /** 画着的值、要走到的值，和这一步盖没盖住它（或者停了） */
  read(id: string): { value: Scalar; goal: Scalar; locked: boolean };
  /** 点了图上没东西的地方 */
  tap(): void;
  /** 放大、放回了 */
  zoomed(): void;
};

/** 手指按得准的最小一块 */
const TOUCH = 44;
/** 按下去挪过这么多像素才算拖，不到的算点 */
const SLOP = { touch: 8, mouse: 3 };
/** 两下隔得比这短、近才算双击 */
const TWICE = { ms: 350, px: 30 };
const ZOOM = 2;
/** 换步淡入（≤ 0.3 秒），曲线和 shell.css 同一条 */
const FADE = { duration: 280, easing: "cubic-bezier(.23, 1, .32, 1)" };

const clamp = (n: number, min: number, max: number) => Math.min(max, Math.max(min, n));
/** 点到一块矩形多远，在里面是 0 */
const away = (x: number, y: number, box: { left: number; top: number; right: number; bottom: number }) =>
  Math.hypot(Math.max(box.left - x, 0, x - box.right), Math.max(box.top - y, 0, y - box.bottom));

export class Stage {
  readonly el: HTMLElement;
  private under = h("canvas", { class: "under", "aria-hidden": "true" });
  private over = h("div", { class: "over", role: "img" });
  /** 换步时上一帧留在底下 */
  private past = h("div", { class: "past", "aria-hidden": "true" });
  private hands = h("div", { class: "grips" });
  /** 讲解的那句话：放在画布画出的 `lab-say` 那块地方 */
  private told = h("p", { class: "say", "aria-live": "polite", hidden: true });
  private words = h("span");
  private view = h("div", { class: "view" }, this.past, this.under, this.over, this.told, this.hands);
  private flight = new Flight();
  /** 这一拍的话，画下一帧时摆上去；没有的不是讲解 */
  caption: string | null = null;
  private fault = h("p", { class: "fault", role: "status" });
  private marks: string[] = [];
  private grips = new Map<string, Grip>();
  private drag: Drag | null = null;
  private pan: Pan | null = null;
  private down = { x: 0, y: 0, moved: false, touch: false, grip: false };
  private settling: ReturnType<typeof setTimeout> | undefined;
  private tapped: { x: number; y: number; time: number } | null = null;
  /** 放大后图往左上挪了几个图宽、图高（0 到 −1） */
  private shift = { x: 0, y: 0 };
  zoom = 1;
  painted = false;
  private prefix = "";
  private fading: Animation[] = [];

  constructor(title: string, private params: Param[], private hooks: Hooks) {
    this.over.setAttribute("aria-label", title);
    this.el = h("div", { class: "frame" }, this.view, this.fault);
    const { view } = this;
    view.addEventListener("click", (e) => this.click(e));
    view.addEventListener("pointerdown", (e) => this.press(e));
    view.addEventListener("pointermove", (e) => this.move(e));
    for (const end of ["pointerup", "pointercancel", "lostpointercapture"] as const) view.addEventListener(end, (e) => this.release(e.pointerId, end === "pointercancel"));
    this.hands.addEventListener("keydown", (e) => this.key(e));
  }

  // ---- 点 ----

  private click(e: MouseEvent) {
    if (this.down.moved) return;
    const [id, value] = this.settable(e.clientX, e.clientY)?.getAttribute("data-set")?.split("=") ?? [];
    const param = this.params.find((p) => p.id === id);
    const to = param && acceptText(param, value);
    if (to !== undefined) {
      this.tapped = null;
      return this.hooks.set(id, to);
    }
    const last = this.tapped;
    const now = { x: e.clientX, y: e.clientY, time: e.timeStamp };
    if (last && now.time - last.time < TWICE.ms && Math.hypot(now.x - last.x, now.y - last.y) < TWICE.px) {
      this.tapped = null;
      // 头一下算过点（讲解里会停、会接着演），再算一次抵掉
      this.hooks.tap();
      this.magnify(now.x, now.y);
    } else {
      this.tapped = now;
      this.hooks.tap();
    }
  }

  /** 点下去的那个能点的；抓手盖在上面的看它底下。手指没点准的认最近的，小的当成 44 见方 */
  private settable(x: number, y: number): Element | null {
    const hit = document.elementsFromPoint(x, y).find((el) => this.over.contains(el))?.closest("[data-set]");
    if (hit) return hit;
    if (!this.down.touch || this.down.grip) return null;
    let best: Element | null = null;
    let least = Infinity;
    for (const el of this.over.querySelectorAll("[data-set]")) {
      const box = el.getBoundingClientRect();
      const [mx, my] = [Math.max(0, (TOUCH - box.width) / 2), Math.max(0, (TOUCH - box.height) / 2)];
      if (x < box.left - mx || x > box.right + mx || y < box.top - my || y > box.bottom + my) continue;
      const far = away(x, y, box);
      if (far < least) [best, least] = [el, far];
    }
    return best;
  }

  // ---- 拖 ----

  private press(e: PointerEvent) {
    if (e.button !== 0) return;
    // 放下第二根手指是要缩放页面，不是接着调
    if (this.drag) return this.release(this.drag.pointer, true);
    if (this.pan) return;
    const grip = this.hands.contains(e.target as Node) ? this.nearest(e.clientX, e.clientY) : null;
    this.down = { x: e.clientX, y: e.clientY, moved: false, touch: e.pointerType !== "mouse", grip: !!grip };
    if (grip) {
      const { param, axis, from, to } = grip;
      const { value, goal } = this.hooks.read(param.id);
      const was = goal as number;
      const { at, scale } = this.place(e, axis);
      const here = from + (((value as number) - param.min) / (param.max - param.min)) * (to - from);
      // 抓偏了的照抓的地方走，柄不跳；按在长条上离柄远的，柄到手指这里来
      const off = Math.abs(at - here) * scale <= TOUCH ? at - here : 0;
      this.drag = { pointer: e.pointerId, grip, from, to, off, was };
      this.view.classList.add("is-dragging");
    } else if (this.zoom > 1) {
      this.pan = { pointer: e.pointerId, x: e.clientX, y: e.clientY, from: { ...this.shift } };
      this.view.classList.add("is-panning");
    } else return;
    // 免得拖出选区
    e.preventDefault();
    this.view.setPointerCapture(e.pointerId);
  }

  /** 按的是哪个柄：正按在小柄、细条上的就是它；没按准的认够得着的最近一个；都没有才是底下那一大片能拖的 */
  private nearest(x: number, y: number): Grip | null {
    const box = this.over.getBoundingClientRect();
    const wide = ({ at }: Grip) => Math.min(at.width * box.width, at.height * box.height) > TOUCH;
    const top = document.elementsFromPoint(x, y).find((el) => this.over.contains(el) && el.closest("[data-drag]"))?.closest("[data-drag]");
    const hit = [...this.grips.values()].find((g) => g.drawn === top && !g.el.hidden);
    if (hit && !wide(hit)) return hit;
    let best: Grip | null = null;
    let least = Infinity;
    for (const grip of this.grips.values()) {
      if (grip.el.hidden || (hit && wide(grip))) continue;
      const left = box.left + grip.at.x * box.width;
      const top = box.top + grip.at.y * box.height;
      const far = away(x, y, { left, top, right: left + grip.at.width * box.width, bottom: top + grip.at.height * box.height });
      // 有一大片垫底时，够不着的小柄不抢
      if (far < least && (!hit || far <= TOUCH / 2)) [best, least] = [grip, far];
    }
    return best ?? hit ?? null;
  }

  /** 指针落在 viewBox 的哪里，和一个单位合几像素。自己算：WebKit 的 `getScreenCTM` 不认外层 CSS 的放大 */
  private place(e: PointerEvent, axis: Axis): { at: number; scale: number } {
    const svg = this.over.querySelector("svg")!;
    const box = svg.getBoundingClientRect();
    const view = svg.viewBox.baseVal;
    const { align, meetOrSlice } = svg.preserveAspectRatio.baseVal;
    const scales = { x: box.width / view.width, y: box.height / view.height };
    // align：1 是不保比例；2 起从左上到右下九种
    const scale = align === 1 ? scales[axis] : meetOrSlice === 2 ? Math.max(scales.x, scales.y) : Math.min(scales.x, scales.y);
    const lean = align < 2 ? 0.5 : (axis === "x" ? (align - 2) % 3 : Math.floor((align - 2) / 3)) / 2;
    const [start, room, size, least] = axis === "x" ? [box.left, box.width, view.width, view.x] : [box.top, box.height, view.height, view.y];
    return { at: least + ((axis === "x" ? e.clientX : e.clientY) - start - (room - size * scale) * lean) / scale, scale };
  }

  private move(e: PointerEvent) {
    const { drag, pan, down } = this;
    if (Math.hypot(e.clientX - down.x, e.clientY - down.y) > (down.touch ? SLOP.touch : SLOP.mouse)) down.moved = true;
    // 手抖的那一点不改值，免得一下既调了又算点
    if (!down.moved) return;
    if (drag?.pointer === e.pointerId) {
      const { grip: { param, axis }, from, to } = drag;
      const { at } = this.place(e, axis);
      this.hooks.set(param.id, snap(param, param.min + ((at - drag.off - from) / (to - from)) * (param.max - param.min)), true);
    } else if (pan?.pointer === e.pointerId) {
      this.shift = { x: clamp(pan.from.x + (e.clientX - pan.x) / this.el.clientWidth, 1 - ZOOM, 0), y: clamp(pan.from.y + (e.clientY - pan.y) / this.el.clientHeight, 1 - ZOOM, 0) };
      this.settleView();
    }
  }

  private release(pointer: number, taken: boolean) {
    if (this.drag?.pointer === pointer) {
      const { grip, was } = this.drag;
      this.drag = null;
      this.view.classList.remove("is-dragging");
      // 浏览器拿去滚页面、两指缩放了：这一下不算调
      if (taken) this.hooks.set(grip.param.id, was, true);
      // 拖着时画面里已经没有它了的，这时才收
      this.hold();
      this.sync();
    }
    if (this.pan?.pointer === pointer) {
      this.pan = null;
      this.view.classList.remove("is-panning");
    }
  }

  private key(e: KeyboardEvent) {
    const grip = [...this.grips.values()].find((g) => g.el === e.target);
    if (!grip || e.metaKey || e.ctrlKey || e.altKey) return;
    const { param, axis, from, to } = grip;
    // 顺着柄的那两个键往哪按就往哪走，另外两个照滑块的规矩
    const along = Math.sign(to - from);
    const by = { ArrowRight: axis === "x" ? along : 1, ArrowLeft: axis === "x" ? -along : -1, ArrowUp: axis === "y" ? -along : 1, ArrowDown: axis === "y" ? along : -1 }[e.key];
    const value = this.hooks.read(param.id).goal as number;
    if (by !== undefined) this.hooks.set(param.id, nudge(param, value, by));
    else if (e.key === "Home" || e.key === "End") this.hooks.set(param.id, e.key === "Home" ? param.min : param.max);
    else return;
    e.preventDefault();
  }

  /** 抓手挪到这一帧画着的柄上：没见过的加一个，没了的收走（正抓着的留着，收了手势就断） */
  private hold() {
    const seen = new Set<string>();
    const drawn = [...this.over.querySelectorAll("[data-drag]")];
    const box = drawn.length ? this.over.getBoundingClientRect() : null;
    for (const el of drawn) {
      const [id, axis, from, to] = el.getAttribute("data-drag")!.split(" ");
      const param = this.params.find((p) => p.id === id);
      const own = el.getBoundingClientRect();
      // 起点终点一样的拖不出数来。检查器会退回，没抽查到的那组参数在这里不理
      if (!param || !("min" in param) || Number(from) === Number(to) || !box?.width || !box.height || (!own.width && !own.height)) continue;
      // 起点终点会跟着别的参数变，不算进来：换了抓手，焦点和正拖着的手势都会断
      let key = `${id} ${axis}`;
      while (seen.has(key)) key += "+";
      seen.add(key);
      let grip = this.grips.get(key);
      if (!grip) {
        const hand = h("div", { class: `grip is-${axis}`, role: "slider", "aria-label": param.label, "aria-orientation": axis === "x" ? "horizontal" : "vertical", "aria-valuemin": param.min, "aria-valuemax": param.max });
        grip = { el: hand, drawn: el, param, axis: axis as Axis, from: 0, to: 0, at: { x: 0, y: 0, width: 0, height: 0 } };
        this.grips.set(key, grip);
        this.hands.append(hand);
      }
      grip.drawn = el;
      [grip.from, grip.to] = [Number(from), Number(to)];
      const at = (grip.at = { x: (own.left - box.left) / box.width, y: (own.top - box.top) / box.height, width: own.width / box.width, height: own.height / box.height });
      const { style } = grip.el;
      style.left = `${(at.x + at.width / 2) * 100}%`;
      style.top = `${(at.y + at.height / 2) * 100}%`;
      style.width = `max(var(--grip), ${at.width * 100}%)`;
      style.height = `max(var(--grip), ${at.height * 100}%)`;
    }
    for (const [key, grip] of this.grips) {
      if (seen.has(key) || this.drag?.grip === grip) continue;
      grip.el.remove();
      this.grips.delete(key);
    }
    // 同一个参数画了几处的，键盘只停第一处
    const stops = new Set<Param>();
    for (const { el, param } of this.grips.values()) {
      el.setAttribute("tabindex", stops.has(param) ? "-1" : "0");
      stops.add(param);
    }
  }

  /** 抓手报的值；调不动的收起来 */
  sync() {
    for (const { el, param } of this.grips.values()) {
      const { value, locked } = this.hooks.read(param.id);
      el.hidden = locked;
      el.setAttribute("aria-valuenow", String(value));
      el.setAttribute("aria-valuetext", written(param, value as number));
    }
  }

  // ---- 放大 ----

  /** 双击：放大到以点的地方为中心，再双击回原样 */
  private magnify(x: number, y: number) {
    if (this.zoom > 1) return this.shrink();
    const box = this.el.getBoundingClientRect();
    const to = (at: number) => clamp(0.5 - ZOOM * at, 1 - ZOOM, 0);
    this.zoom = ZOOM;
    this.shift = { x: to((x - box.left) / box.width), y: to((y - box.top) / box.height) };
    this.ease();
  }

  shrink() {
    if (this.zoom === 1) return;
    this.zoom = 1;
    this.shift = { x: 0, y: 0 };
    this.ease();
  }

  private settleView() {
    const { style } = this.view;
    style.setProperty("--zoom", String(this.zoom));
    style.transform = this.zoom === 1 ? "" : `translate(${this.shift.x * 100}%, ${this.shift.y * 100}%) scale(${this.zoom})`;
    this.el.classList.toggle("is-zoomed", this.zoom > 1);
  }

  /** 走着的那一会儿也裁住，缩回来时别盖到外面 */
  private ease() {
    this.el.classList.add("is-easing");
    clearTimeout(this.settling);
    this.settling = setTimeout(() => this.el.classList.remove("is-easing"), 320);
    this.settleView();
    this.hooks.zoomed();
  }

  // ---- 画 ----

  /** 画一帧；表外的东西整帧不要，抛出去。`turned`：换了步，新的淡进来；`lively`：讲解里同一个 id 的点走过去，不跳 */
  draw(svg: string, bitmap: ImageBitmap | null, turned = false, lively = false) {
    let next: SVGSVGElement;
    // 新旧两帧叠着时，各自的 url(#…) 别指到对方身上
    const prefix = turned && !this.prefix ? "n-" : turned ? "" : this.prefix;
    try {
      next = rebuild(svg, prefix);
    } catch (e) {
      bitmap?.close();
      throw e;
    }
    const before = this.prefix;
    this.prefix = prefix;
    next.setAttribute("focusable", "false");
    const tale = this.caption !== null;
    if (tale) {
      const was = this.over.querySelector("svg");
      const land = this.flight.plan(was, next, turned, lively, [before.length, prefix.length]);
      if (turned) this.fade(false);
      this.over.replaceChildren(next);
      land();
      this.speak(next);
    } else {
      if (turned) this.fade();
      this.over.replaceChildren(next);
    }
    if (bitmap || this.painted) {
      if (bitmap) {
        this.under.width = bitmap.width;
        this.under.height = bitmap.height;
      }
      this.under.getContext("bitmaprenderer")?.transferFromImageBitmap(bitmap);
      this.painted = !!bitmap;
    }
    this.light();
    this.hold();
    this.sync();
    this.say("");
  }

  /** 旧的挪到底下，新的盖着它淡进来，盖住大半旧的才退：一样的地方不闪，不一样的字也不叠太久 */
  private fade(whole = true) {
    const was = this.under;
    this.under = h("canvas", { class: "under", "aria-hidden": "true" });
    was.replaceWith(this.under);
    this.past.replaceChildren(was, ...this.over.children);
    for (const move of this.fading) move.cancel();
    const { duration, easing } = FADE;
    const out = this.past.animate([{ opacity: 1 }, { opacity: 0 }], { delay: duration / 4, duration: duration / 2, fill: "both" });
    out.onfinish = () => this.past.replaceChildren();
    // 讲解的由 flight.ts 一个个淡进来：走着的点不淡
    this.fading = [out, ...(whole ? [this.under, this.over] : []).map((el) => el.animate([{ opacity: 0 }, { opacity: 1 }], { duration, easing }))];
  }

  private speak(svg: SVGSVGElement) {
    const { told } = this;
    told.hidden = false;
    if (this.words.textContent !== this.caption) {
      // 换的是里面那一层：读屏认得出话变了，新的也重新淡进来
      this.words = h("span", {}, this.caption);
      told.replaceChildren(this.words);
    }
    // 哪一拍漏画了放话的地方，就还放在上一拍那里
    const spot = svg.querySelector(".lab-say");
    if (!spot) return;
    const view = svg.viewBox.baseVal;
    const at = (name: string) => Number(spot.getAttribute(name)) || 0;
    told.style.left = `${((at("x") - view.x) / view.width) * 100}%`;
    told.style.top = `${((at("y") - view.y) / view.height) * 100}%`;
    told.style.width = `${(at("width") / view.width) * 100}%`;
    told.style.minHeight = `${(at("height") / view.height) * 100}%`;
  }

  /** 存下的那张：位图是一张现成的 PNG，柄拖不动 */
  show({ svg, under }: { svg: string; under: string }) {
    this.draw(svg, null);
    this.hands.remove();
    if (under) this.under.replaceWith(h("img", { class: "under", src: under, alt: "" }));
  }

  /** 这一步讲的是哪几处：下一帧起，别的带 `data-mark` 的退到后面 */
  focus(marks: string[]) {
    this.marks = marks;
  }

  private light() {
    if (!this.marks.length) return;
    const lit = (el: Element) => el.getAttribute("data-mark")?.split(" ").some((m) => this.marks.includes(m));
    for (const el of this.over.querySelectorAll("[data-mark]")) {
      // 套在亮着的里面、或里面有亮着的，都不退
      const kept = lit(el) || el.parentElement?.closest(".is-lit") || [...el.querySelectorAll("[data-mark]")].some(lit);
      if (lit(el)) el.classList.add("is-lit");
      else if (!kept) el.classList.add("is-dim");
    }
  }

  say(text: string) {
    this.fault.textContent = text;
    this.el.classList.toggle("is-stale", text !== "");
  }

  get width() {
    return this.el.clientWidth;
  }
}
