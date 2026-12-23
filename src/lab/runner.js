// 实验的运行器：检查器（src-tauri/src/lab，系统的 JavaScriptCore）和界面里的 Worker 跑同一份，两边算出来的才一样。
// 整个文件是一个表达式，值就是运行器。顺序：先跑它，`lab.setup`，再跑 canvas.js，再 `lab.bind(在全局求 lab.picker 的值)`。
// 经典脚本、ES2020，不碰 DOM。模型写的代码能用什么、交回什么，以 docs/schema.md「实验的文件」为准。
(function (global) {
  "use strict";

  const { stringify, parse } = JSON;
  const { getOwnPropertyNames, getOwnPropertyDescriptor, getPrototypeOf, defineProperty, prototype: objectProto } = Object;
  const { isArray } = Array;
  const { isFinite: finite } = Number;
  const { charCodeAt } = String.prototype;
  const { imul, floor } = Math;
  const NumberFormat = global.Intl && global.Intl.NumberFormat;
  const Fail = Error;

  // ---- 全局只留语言自带的，时钟、网络、定时器、编译字符串的都拿掉（Worker 和裸 JSC 因此一样） ----
  const KEEP = new Set(
    ("undefined NaN Infinity globalThis isNaN isFinite parseInt parseFloat decodeURI decodeURIComponent encodeURI encodeURIComponent " +
      "Object Array String Number Boolean Symbol BigInt Math JSON RegExp Map Set WeakMap WeakSet Proxy Reflect " +
      "Error EvalError RangeError ReferenceError SyntaxError TypeError URIError AggregateError " +
      "ArrayBuffer DataView Int8Array Uint8Array Uint8ClampedArray Int16Array Uint16Array Int32Array Uint32Array Float32Array Float64Array BigInt64Array BigUint64Array").split(" "),
  );
  for (let at = global; at && at !== objectProto; at = getPrototypeOf(at)) {
    for (const name of getOwnPropertyNames(at)) {
      if (KEEP.has(name) || name === "constructor") continue;
      try {
        delete at[name];
      } catch {
        // 删不掉的下面遮住
      }
      if (name in global) {
        try {
          defineProperty(global, name, { value: undefined, configurable: true, writable: true });
        } catch {
          // 引擎不让动的留着（两边的 CSP 和裸上下文各自兜底）
        }
      }
    }
  }
  // `(() => {}).constructor("…")` 也是编译字符串
  for (const f of [function () {}, function* () {}, async function () {}, async function* () {}]) {
    defineProperty(getPrototypeOf(f), "constructor", { value: undefined });
  }
  // 跟系统语言走的写法固定成一种
  if (NumberFormat) {
    defineProperty(Number.prototype, "toLocaleString", {
      value: function toLocaleString(_, options) {
        return new NumberFormat("en-US", options).format(this);
      },
    });
  }
  defineProperty(String.prototype, "localeCompare", {
    value: function localeCompare(other) {
      const a = String(this);
      const b = String(other);
      return a < b ? -1 : a > b ? 1 : 0;
    },
  });

  // ---- 带种子的随机数（mulberry32）：每次调用前重置，和之前调过什么无关；算、画、铺底、载入各用一串。
  // 算的每轮一串；画的各轮同一串，随机摆的位置不会一轮一跳 ----
  const [COMPUTE, DRAW, PAINT, LOAD] = [0, 1, 2, 3];
  let random = 0;
  function reseed(turn, use) {
    random = (imul(seed | 0, 0x9e3779b1) ^ imul(turn + 1, 0x85ebca6b) ^ imul(use, 0xc2b2ae35)) >>> 0;
  }
  defineProperty(Math, "random", {
    value: function () {
      random = (random + 0x6d2b79f5) >>> 0;
      let t = random;
      t = imul(t ^ (t >>> 15), t | 1);
      t ^= t + imul(t ^ (t >>> 7), t | 61);
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    },
  });

  // ---- 交回的东西 ----
  const STATE_CHARS = 256 * 1024;
  const STATE_DEPTH = 32;
  const SVG_CHARS = 512 * 1024;

  /** `state` 只许能过 JSON 的；交回哪里不行，没事是 null */
  function odd(value, path, depth) {
    if (value === null || typeof value === "string" || typeof value === "boolean") return null;
    if (typeof value === "number") return finite(value) ? null : `${path} 是 ${value}`;
    if (typeof value !== "object") return `${path} 是 ${typeof value}`;
    if (typeof value.then === "function") return `${path} 是 Promise，请直接交回结果`;
    // 下面核对的和 JSON 写出去的要是同一个值
    if (typeof value.toJSON === "function") return `${path} 带着 toJSON`;
    if (depth > STATE_DEPTH) return `${path} 嵌得太深`;
    if (isArray(value)) {
      for (let i = 0; i < value.length; i++) {
        const bad = odd(value[i], `${path}.${i}`, depth + 1);
        if (bad) return bad;
      }
      return null;
    }
    const proto = getPrototypeOf(value);
    if (proto !== objectProto && proto !== null) return `${path} 不是普通对象或数组`;
    for (const key of Object.keys(value)) {
      if (getOwnPropertyDescriptor(value, key).get) return `${path}.${key} 是 getter，要是现成的值`;
      const bad = odd(value[key], `${path}.${key}`, depth + 1);
      if (bad) return bad;
    }
    return null;
  }

  function settle(name, state) {
    if (state === null || typeof state !== "object" || isArray(state)) throw new Fail(`${name} 要交回一个对象`);
    const bad = odd(state, "state", 0);
    if (bad) throw new Fail(`${name} 交回的 ${bad}`);
    const text = stringify(state);
    if (text.length > STATE_CHARS) throw new Fail(`${name} 交回的 state 超过 ${STATE_CHARS / 1024} KB`);
    return text;
  }

  // ---- 画笔：`paint` 拿到的不是真画布，是只留下面这几样的一层；颜色和 SVG 里写法一样，字号写 "600 14px lab" ----
  /** 方法 → 最少、最多几个参数，半径是第几个（负的真画布会抛） */
  const METHODS = {
    save: [0, 0], restore: [0, 0], translate: [2, 2], rotate: [1, 1], scale: [2, 2],
    beginPath: [0, 0], closePath: [0, 0], moveTo: [2, 2], lineTo: [2, 2], quadraticCurveTo: [4, 4], bezierCurveTo: [6, 6],
    arc: [5, 6, 2], arcTo: [5, 5, 4], ellipse: [7, 8, 2, 3], rect: [4, 4],
    fill: [0, 1], stroke: [0, 0], clip: [0, 1], fillRect: [4, 4], strokeRect: [4, 4], clearRect: [4, 4],
    fillText: [3, 4], strokeText: [3, 4], setLineDash: [1, 1],
  };
  const NUMBERS = ["lineWidth", "miterLimit", "lineDashOffset", "globalAlpha"];
  const WORDS = {
    lineCap: ["butt", "round", "square"],
    lineJoin: ["miter", "round", "bevel"],
    textAlign: ["left", "right", "center", "start", "end"],
    textBaseline: ["top", "middle", "alphabetic", "bottom", "hanging"],
  };
  const COLOR = /^var\((--lab-(?:[1-6]|text|muted|grid|axis|bg|accent))\)$/;
  const FONT = /^(?:(normal|bold|[1-9]00) )?([0-9]{1,3}(?:\.[0-9]+)?px) lab$/;
  const STROKES = 200000;

  /** `target` 是真画布或 null（检查器）；`heard` 每次调用、赋值都听一下 */
  function brush(target, heard) {
    let calls = 0;
    /** 读回来的属性，和真画布一样跟着 save、restore 走 */
    let kept = {
      __proto__: null,
      lineWidth: 1, miterLimit: 10, lineDashOffset: 0, globalAlpha: 1,
      lineCap: "butt", lineJoin: "miter", textAlign: "start", textBaseline: "alphabetic",
      fillStyle: "var(--lab-text)", strokeStyle: "var(--lab-text)", font: "400 14px lab",
    };
    const stack = [];
    const note = (name, value) => {
      if (++calls > STROKES) throw new Fail(`paint 调画布超过 ${STROKES} 次`);
      heard(name, value);
    };
    const number = (name, value) => {
      if (typeof value !== "number" || !finite(value)) throw new Fail(`ctx.${name} 收到 ${String(value)}，要是有限的数`);
    };
    const ctx = { __proto__: null };
    for (const name of Object.keys(METHODS)) {
      const [least, most, ...radii] = METHODS[name];
      const texts = name === "fillText" || name === "strokeText";
      const fills = name === "fill" || name === "clip";
      ctx[name] = (...args) => {
        if (args.length < least || args.length > most) throw new Fail(`ctx.${name} 收到 ${args.length} 个参数，要 ${least === most ? least : `${least} 到 ${most}`} 个`);
        if (name === "setLineDash") {
          if (!isArray(args[0])) throw new Fail("ctx.setLineDash 要一个数组");
          for (const n of args[0]) number(name, n);
        } else if (fills) {
          if (args.length > 1 || (args.length && args[0] !== "evenodd" && args[0] !== "nonzero")) throw new Fail(`ctx.${name} 只收 "evenodd"、"nonzero"`);
        } else {
          args.forEach((arg, i) => {
            if (texts && i === 0) args[0] = String(arg);
            else if (radii.length && i === most - 1 && most > least) args[i] = Boolean(arg);
            else number(name, arg);
          });
          for (const i of radii) if (args[i] < 0) throw new Fail(`ctx.${name} 的半径是 ${args[i]}`);
        }
        if (name === "save") stack.push({ __proto__: null, ...kept });
        if (name === "restore") {
          if (!stack.length) throw new Fail("ctx.restore 比 save 多");
          kept = stack.pop();
        }
        note(name, args);
        if (target) target[name](...args);
      };
    }
    const prop = (name, check) => {
      if (target) target[name] = check(kept[name]);
      defineProperty(ctx, name, {
        get: () => kept[name],
        set: (value) => {
          const real = check(value);
          kept[name] = value;
          note(name, value);
          if (target) target[name] = real;
        },
      });
    };
    for (const name of NUMBERS) {
      prop(name, (value) => {
        number(name, value);
        return value;
      });
    }
    for (const name of Object.keys(WORDS)) {
      prop(name, (value) => {
        if (!WORDS[name].includes(value)) throw new Fail(`ctx.${name} 只收 ${WORDS[name].join("、")}`);
        return value;
      });
    }
    for (const name of ["fillStyle", "strokeStyle"]) {
      prop(name, (value) => {
        const found = typeof value === "string" && COLOR.exec(value);
        if (!found) throw new Fail(`ctx.${name} = ${String(value)} 不行，颜色只用 "var(--lab-…)"`);
        return look[found[1]];
      });
    }
    prop("font", (value) => {
      const found = typeof value === "string" && FONT.exec(value);
      if (!found) throw new Fail(`ctx.font = ${String(value)} 不行，写成 "600 14px lab"`);
      return `${found[1] || "normal"} ${found[2]} ${look["--lab-sans"]}`;
    });
    return {
      ctx: Object.preventExtensions(ctx),
      done() {
        while (target && stack.pop()) target.restore();
      },
    };
  }

  function painted(back) {
    if (back && typeof back.then === "function") throw new Fail("paint 不能是异步的");
  }

  let model = {};
  let seed = 0;
  let rounds = false;
  /** 界面里：`--lab-…` → 现在的颜色和字体 */
  let look = {};

  const lab = {
    /** 在 canvas.js 之后、在全局求它的值，交给 `bind` */
    picker:
      "({" + ["compute", "init", "step", "draw", "paint"].map((n) => `${n}: typeof ${n} === "function" ? ${n} : undefined`).join(", ") + "})",

    /** `{ seed, rounds, look? }`：种子，是不是推演型，画笔用的颜色。在 canvas.js 之前 */
    setup(text) {
      const given = parse(text);
      seed = given.seed;
      rounds = given.rounds;
      look = given.look || {};
      reseed(0, LOAD);
      return "";
    },

    /** 交回缺哪几个函数（JSON 数组） */
    bind(functions) {
      model = { ...functions };
      return stringify(Object.keys(model).filter((name) => model[name] === undefined));
    },

    /** 开头的 state（JSON）：分步型 `step` 是第几步（从 0 起），推演型是第 0 轮 */
    begin(values, step) {
      reseed(0, COMPUTE);
      return rounds ? settle("init", model.init(parse(values))) : settle("compute", model.compute(parse(values), floor(Number(step))));
    },

    /** 推演型走一轮：`round` 是要算出的那一轮，从 1 起 */
    advance(state, values, round) {
      const turn = floor(Number(round));
      reseed(turn, COMPUTE);
      return settle("step", model.step(parse(state), parse(values), turn));
    },

    /** 画一帧，交回 SVG 字符串 */
    draw(state, view) {
      reseed(0, DRAW);
      const svg = model.draw(parse(state), parse(view));
      if (typeof svg !== "string") throw new Fail("draw 要交回一段 SVG 字符串");
      if (svg.length > SVG_CHARS) throw new Fail(`draw 交回的 SVG 超过 ${SVG_CHARS / 1024} KB`);
      return svg;
    },

    /** 往真画布上画（界面里的 Worker）。上一帧由外壳先清掉 */
    paint(target, state, view) {
      if (!model.paint) return;
      reseed(0, PAINT);
      target.save();
      target.beginPath();
      const { ctx, done } = brush(target, () => {});
      try {
        painted(model.paint(ctx, parse(state), parse(view)));
      } finally {
        done();
        target.restore();
      }
    },

    /** 没有画布：照同样的规矩走一遍，交回画了什么的摘要（两次一样才是同一幅） */
    rehearse(state, view) {
      if (!model.paint) return "";
      let sum = 0x811c9dc5;
      let count = 0;
      const { ctx } = brush(null, (name, value) => {
        const text = name + stringify(value);
        count++;
        for (let i = 0; i < text.length; i++) sum = imul(sum ^ charCodeAt.call(text, i), 0x01000193);
      });
      reseed(0, PAINT);
      painted(model.paint(ctx, parse(state), parse(view)));
      return `${count}:${sum >>> 0}`;
    },
  };
  return lab;
})(globalThis)
