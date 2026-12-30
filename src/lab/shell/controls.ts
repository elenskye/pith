// 参数区的一行：滑块、步进、开关、选项。`show` 照画着的值更新，`goal` 是要走到的（走档时两个不一样），`locked` 是这一步盖住了它。
import { h, iconButton } from "./dom";
import { nudge, written, type Param, type Scalar } from "./values";

export type Control = { el: HTMLElement; show(value: Scalar, goal: Scalar, locked: boolean): void };

export function control(param: Param, set: (value: Scalar, held?: boolean) => void): Control {
  if (param.type === "slider") {
    const out = h("output", { class: "num" });
    let aim: Scalar = param.default;
    /** 按下以后挪过了才是拖：点一下轨道跳一大截的要走过去，拖着的跟手 */
    let held = false;
    const range = h("input", {
      type: "range", class: "pith-range", min: param.min, max: param.max, step: param.step, "aria-label": param.label,
      input: () => set(Number(range.value), held),
      pointerdown: () => { held = false; },
      pointermove: () => { held = true; },
      // 浏览器从滑块现在的值挪一档：走到半路的先放到终点
      keydown: () => {
        held = false;
        range.value = String(aim);
      },
    });
    return {
      el: h("div", { class: "param" }, h("div", { class: "param-top" }, h("span", {}, param.label), out), range),
      show(value, goal, locked) {
        aim = goal;
        range.value = String(value);
        range.disabled = locked;
        const said = written(param, value as number);
        range.setAttribute("aria-valuetext", said);
        out.textContent = said;
      },
    };
  }
  if (param.type === "stepper") {
    let now = param.default;
    const by = (n: number) => () => set(nudge(param, now, n));
    const less = iconButton("minus", `${param.label} 减`, by(-1));
    const more = iconButton("plus", `${param.label} 加`, by(1));
    const out = h("output", { class: "num", "aria-label": param.label });
    return {
      el: h("div", { class: "param param--line" }, h("span", {}, param.label), h("span", { class: "stepper" }, less, out, more)),
      show(value, goal, locked) {
        now = goal as number;
        out.textContent = written(param, value as number);
        less.disabled = locked || now <= param.min;
        more.disabled = locked || now >= param.max;
      },
    };
  }
  if (param.type === "toggle") {
    const box = h("input", { type: "checkbox", class: "pith-check", change: () => set(box.checked) });
    return {
      el: h("label", { class: "param param--line" }, h("span", {}, param.label), box),
      show(value, _, locked) {
        box.checked = value === true;
        box.disabled = locked;
      },
    };
  }
  // 选项少又短的一排摆开，其余收进下拉
  const short = param.options.length <= 4 && param.options.reduce((n, o) => n + [...o.label].length + 2, 0) <= 18;
  if (short) {
    const buttons = param.options.map((o) => h("button", { type: "button", click: () => set(o.value) }, o.label));
    return {
      el: h("div", { class: "param", role: "group", "aria-label": param.label }, h("span", {}, param.label), h("div", { class: "pith-seg pith-seg--s" }, ...buttons)),
      show(value, _, locked) {
        buttons.forEach((b, i) => {
          const on = param.options[i].value === value;
          b.classList.toggle("is-on", on);
          b.setAttribute("aria-pressed", String(on));
          b.disabled = locked;
        });
      },
    };
  }
  const list = h("select", { class: "pick", "aria-label": param.label, change: () => set(list.value) }, ...param.options.map((o) => h("option", { value: o.value }, o.label)));
  return {
    el: h("label", { class: "param" }, h("span", {}, param.label), h("span", { class: "pick-box" }, list)),
    show(value, _, locked) {
      list.value = String(value);
      list.disabled = locked;
    },
  };
}
