// 参数区的一行：滑块、步进、开关、选项。`show` 照值更新，`locked` 是这一步盖住了它。
import { h, iconButton } from "./dom";
import { nudge, type Param, type Scalar } from "./values";

export type Control = { el: HTMLElement; show(value: Scalar, locked: boolean): void };

export function control(param: Param, set: (value: Scalar) => void): Control {
  if (param.type === "slider") {
    const out = h("output", { class: "num" });
    const range = h("input", {
      type: "range", class: "pith-range", min: param.min, max: param.max, step: param.step, "aria-label": param.label,
      input: () => set(Number(range.value)),
    });
    return {
      el: h("div", { class: "param" }, h("div", { class: "param-top" }, h("span", {}, param.label), out), range),
      show(value, locked) {
        range.value = String(value);
        range.disabled = locked;
        const said = `${value}${param.unit ?? ""}`;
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
      show(value, locked) {
        now = Number(value);
        out.textContent = `${value}${param.unit ?? ""}`;
        less.disabled = locked || now <= param.min;
        more.disabled = locked || now >= param.max;
      },
    };
  }
  if (param.type === "toggle") {
    const box = h("input", { type: "checkbox", class: "pith-check", change: () => set(box.checked) });
    return {
      el: h("label", { class: "param param--line" }, h("span", {}, param.label), box),
      show(value, locked) {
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
      show(value, locked) {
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
    show(value, locked) {
      list.value = String(value);
      list.disabled = locked;
    },
  };
}
