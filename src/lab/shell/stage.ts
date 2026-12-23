// 画布：下面一层 `paint` 的位图，上面一层照白名单重建的 SVG。画布里的点和拖翻译成参数的变化。
import { h } from "./dom";
import { rebuild } from "./svg";
import { acceptText, snap, type Param, type Scalar } from "./values";

type Drag = { pointer: number; param: Extract<Param, { min: number }>; axis: "x" | "y"; from: number; to: number };

export class Stage {
  readonly el: HTMLElement;
  private under = h("canvas", { class: "under", "aria-hidden": "true" });
  private over = h("div", { class: "over", role: "img" });
  private fault = h("p", { class: "fault", role: "status" });
  private marks: string[] = [];
  private drag: Drag | null = null;
  painted = false;

  constructor(title: string, params: Param[], private set: (id: string, value: Scalar) => void) {
    this.over.setAttribute("aria-label", title);
    this.el = h("div", { class: "frame" }, this.under, this.over, this.fault);
    const over = this.over;
    over.addEventListener("click", (e) => {
      const [id, value] = this.near(e.target, "data-set")?.split("=") ?? [];
      const param = params.find((p) => p.id === id);
      const to = param && acceptText(param, value);
      if (to !== undefined) set(id, to);
    });
    over.addEventListener("pointerdown", (e) => {
      const [id, axis, from, to] = this.near(e.target, "data-drag")?.split(" ") ?? [];
      const param = params.find((p) => p.id === id);
      // 起点终点一样的拖不出数来。检查器会退回，没抽查到的那组参数在这里不理
      if (!param || !("min" in param) || e.button !== 0 || Number(from) === Number(to)) return;
      e.preventDefault();
      // 每一帧都换新元素，指针抓在不换的这一层上
      over.setPointerCapture(e.pointerId);
      this.drag = { pointer: e.pointerId, param, axis: axis as "x" | "y", from: Number(from), to: Number(to) };
      over.classList.add("is-dragging");
    });
    over.addEventListener("pointermove", (e) => this.move(e));
    for (const end of ["pointerup", "pointercancel", "lostpointercapture"] as const) {
      over.addEventListener(end, () => {
        this.drag = null;
        over.classList.remove("is-dragging");
      });
    }
  }

  private near(target: EventTarget | null, attr: string) {
    return target instanceof Element ? target.closest(`[${attr}]`)?.getAttribute(attr) : null;
  }

  private move(e: PointerEvent) {
    const { drag } = this;
    const matrix = this.over.querySelector("svg")?.getScreenCTM();
    if (!drag || e.pointerId !== drag.pointer || !matrix) return;
    const at = new DOMPoint(e.clientX, e.clientY).matrixTransform(matrix.inverse())[drag.axis];
    const { param } = drag;
    this.set(param.id, snap(param, param.min + ((at - drag.from) / (drag.to - drag.from)) * (param.max - param.min)));
  }

  /** 画一帧；表外的东西整帧不要，抛出去 */
  draw(svg: string, bitmap: ImageBitmap | null) {
    let next: SVGSVGElement;
    try {
      next = rebuild(svg);
    } catch (e) {
      bitmap?.close();
      throw e;
    }
    next.setAttribute("focusable", "false");
    this.over.replaceChildren(next);
    if (bitmap || this.painted) {
      if (bitmap) {
        this.under.width = bitmap.width;
        this.under.height = bitmap.height;
      }
      this.under.getContext("bitmaprenderer")?.transferFromImageBitmap(bitmap);
      this.painted = !!bitmap;
    }
    this.light();
    this.say("");
  }

  /** 存下的那张：位图是一张现成的 PNG */
  show({ svg, under }: { svg: string; under: string }) {
    this.draw(svg, null);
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
