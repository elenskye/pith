// 画布 Worker 的开头：source.ts 换掉几处占位，后面接模型的 canvas.js 和一句交接。
// 运行器会把全局的 postMessage、performance 这些拿掉，要用的先留一份。不能写 "use strict"（canvas.js 是宽松的经典脚本）。
(() => {
  const G = globalThis;
  const post = G.postMessage.bind(G);
  const listen = G.addEventListener.bind(G);
  const clock = G.performance.now.bind(G.performance);
  const Canvas = G.OffscreenCanvas;
  const { parse, stringify } = JSON;
  const { min } = Math;
  const lab = (
__RUNNER__
  );
  const setup = __SETUP__;
  // 一次最多连着推这么久，先交一帧，剩下的由外壳接着要
  const SPELL = 250;
  let painting = false;
  /** 推演型推到哪了 */
  let at = null;
  let canvas = null;

  function show({ values, step, round, width, height, scale }) {
    let state;
    if (setup.rounds) {
      if (!at || at.values !== values || at.round > round) at = { values, round: 0, state: lab.begin(values, 0) };
      const since = clock();
      while (at.round < round && clock() - since < SPELL) {
        const next = at.round + 1;
        at.state = lab.advance(at.state, values, next);
        at.round = next;
      }
      state = at.state;
      round = at.round;
    } else state = lab.begin(values, step);
    const view = stringify({ width, height, step, round });
    const svg = lab.draw(state, view);
    if (!painting) return { round, svg, bitmap: null };
    const wide = min(4096, width * scale) | 0;
    const tall = min(4096, height * scale) | 0;
    if (!canvas || canvas.width !== wide || canvas.height !== tall) canvas = new Canvas(wide, tall);
    const ctx = canvas.getContext("2d");
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, wide, tall);
    ctx.scale(wide / width, tall / height);
    lab.paint(ctx, state, view);
    return { round, svg, bitmap: canvas.transferToImageBitmap() };
  }

  listen("message", ({ data }) => {
    const { seq } = data;
    try {
      const frame = show(data);
      post({ seq, ...frame }, frame.bitmap ? [frame.bitmap] : []);
    } catch (e) {
      at = null;
      let why = "";
      try {
        why = String(e && e.message !== undefined ? e.message : e).slice(0, 300);
      } catch {
        // 抛出来的东西自己也不好好说话
      }
      post({ seq, error: why || "出错了" });
    }
  });

  lab.setup(stringify(setup));
  Object.defineProperty(G, "__BIND__", {
    configurable: true,
    value(pick) {
      delete G["__BIND__"];
      const missing = parse(lab.bind(pick));
      painting = !missing.includes("paint");
      // 画不了位图就当起不来，外壳改放存下的那张；照跑的话会静悄悄少一层
      if (painting && !(setup.bitmaps && Canvas && new Canvas(1, 1).getContext("2d"))) throw new Error("画不了位图");
      post({ ready: true });
    },
  });
})();
