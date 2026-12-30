// 手机上的底部抽屉：收着露一行主操作，展开最多半屏放全部参数。里面摆什么由 main.ts 定，这里只管开合。
import { h, icon } from "./dom";

/** 手指走过这么多像素就开、就收 */
const PULL = 20;

export class Drawer {
  readonly el: HTMLElement;
  open = false;
  private toggle = h("button", { type: "button", class: "tool", "aria-label": "参数", title: "参数", "aria-expanded": "false", click: () => this.set(!this.open) }, icon("dials"));
  private lead = h("div", { class: "lead" });
  private more = h("div", { class: "more dials" });
  private fold = h("div", { class: "fold" }, this.more);

  constructor(private opened: () => void) {
    const head = h("div", { class: "drawer-head" }, h("div", { class: "pull", "aria-hidden": "true", click: () => this.set(!this.open) }), this.lead);
    this.el = h("section", { class: "drawer" }, head, this.fold);
    this.fold.inert = true;
    let pulled = false;
    // 拉完松手还会来一个 click，别当成点了把手、按钮
    head.addEventListener("click", (e) => pulled && e.stopPropagation(), { capture: true });
    // 鼠标往上拉会选中参数的字，再按下就成了拖文字，抽屉收不回来
    head.addEventListener("mousedown", (e) => !(e.target as Element).closest("input, button") && e.preventDefault());
    head.addEventListener("pointerdown", (from) => {
      pulled = false;
      // 滑块自己要拖
      if ((from.target as Element).closest("input")) return;
      // 听在窗口上：鼠标从把手往上走，没几步就出了这一条
      const stop = new AbortController();
      const { signal } = stop;
      addEventListener("pointermove", (e) => {
        if (from.pointerId !== e.pointerId) return;
        const [dx, dy] = [e.clientX - from.clientX, e.clientY - from.clientY];
        if (Math.abs(dy) < PULL || Math.abs(dy) < Math.abs(dx)) return;
        stop.abort();
        pulled = true;
        this.set(dy < 0);
      }, { signal });
      for (const end of ["pointerup", "pointercancel"] as const) addEventListener(end, (e) => from.pointerId === e.pointerId && stop.abort(), { signal });
    });
  }

  /** `lead` 是收着也露的那一行，`rest` 展开才有 */
  fill(lead: HTMLElement, rest: HTMLElement[]) {
    this.lead.replaceChildren(lead, this.toggle);
    this.more.replaceChildren(...rest);
    this.toggle.hidden = rest.length === 0;
    if (!rest.length) this.set(false);
  }

  set(open: boolean) {
    if (open === this.open || (open && this.toggle.hidden)) return;
    this.open = open;
    this.el.classList.toggle("is-open", open);
    this.toggle.setAttribute("aria-expanded", String(open));
    // 焦点别跟着收起来的参数一起丢了
    if (!open && this.fold.contains(document.activeElement)) this.toggle.focus({ preventScroll: true });
    this.fold.inert = !open;
    if (open) this.opened();
  }
}
