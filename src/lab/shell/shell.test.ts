import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test, { type TestContext } from "node:test";
import { Worker } from "node:worker_threads";
import { parseXml as parse } from "../../dev/xml.ts";
import cases from "../svg-cases.json" with { type: "json" };
import { heard } from "../messages.ts";
import { Engine, type Frame } from "./engine.ts";
import { workerSource } from "./source.ts";
import { still } from "./still.ts";
import { clean, scoped } from "./svg.ts";
import { frameAt, isNext, roundAt, sweep, walk, type Path } from "./motion.ts";
import { accept, acceptAll, acceptText, defaults, isAt, nudge, snap, written, type Dial, type Param, type Spec, type Values } from "./values.ts";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");
const sample = (name: string) => ({ spec: JSON.parse(read(`../samples/${name}/spec.json`)) as Spec, canvas: read(`../samples/${name}/canvas.js`) });

// ---- 两份重画过的样例 ----

test("样例图上的字：不出画、不互相压着、没有一长串小数", () => {
  type Said = { x: number; y: number; wide: number; size: number; text: string };
  let seed = 7;
  const run = (name: string) => new Function("random", `const Math = Object.assign(Object.create(globalThis.Math), { random }); ${sample(name).canvas}\nreturn { draw, compute: typeof compute === "function" && compute, init: typeof init === "function" && init, step: typeof step === "function" && step };`)(() => (seed = (seed * 48271) % 2147483647) / 2147483647);
  const look = (svg: string, where: string) => {
    const all: Said[] = [...svg.matchAll(/<text x="([-\d.]+)" y="([-\d.]+)" font-size="(\d+)"[^>]*text-anchor="(\w+)"[^>]*>([^<]*)</g)].map(([, x, y, size, anchor, text]) => {
      const wide = [...text].reduce((n, c) => n + (c > "\u2e80" ? 1 : c === " " ? 0.25 : 0.56), 0) * Number(size);
      return { x: Number(x) - (anchor === "end" ? wide : anchor === "middle" ? wide / 2 : 0), y: Number(y), wide, size: Number(size), text };
    });
    assert.ok(all.length > 3, where);
    for (const one of all) {
      assert.ok(one.size >= 24 && one.x >= 0 && one.x + one.wide <= 736 && one.y <= 480, `${where}：${JSON.stringify(one)}`);
      assert.doesNotMatch(one.text, /\d\.\d{2,}|NaN|undefined/, where);
      const hit = all.find((o) => o !== one && one.x < o.x + o.wide && o.x < one.x + one.wide && Math.abs(one.y - o.y) < 20);
      assert.equal(hit, undefined, `${where}：「${one.text}」压着「${hit?.text}」`);
    }
  };
  const view = { width: 720, height: 480 };
  const bayes = run("bayes-update");
  for (const prior of [0.01, 0.2, 0.5, 0.99]) for (const hit of [0, 0.05, 0.6, 1]) for (const alarm of [0, 0.05, 0.2, 1]) for (const step of [0, 1, 2, 3])
    look(bayes.draw(bayes.compute({ prior, hit, alarm }, step), view), `贝叶斯 ${prior} ${hit} ${alarm} 第 ${step} 步`);
  const school = run("berkeley-1973");
  let was = school.compute({ easy: 0, guess: "none" }).women;
  for (let easy = 1; easy <= 100; easy++) {
    const { women } = school.compute({ easy, guess: "none" });
    assert.ok(women.all >= was.all && women.hardIn <= was.hardIn && women.easyIn >= was.easyIn && women.easyIn <= easy, `挪到 ${easy} 个时倒着变`);
    was = women;
  }
  for (let step = 0; step < 8; step++) assert.match(school.draw(school.compute({ easy: 7, guess: "none" }), { ...view, step }), /class="lab-say"/, `第 ${step} 拍没有放话的地方`);
  for (let easy = 0; easy <= 100; easy++) for (const guess of ["none", "0", "6"]) for (let step = 0; step < 8; step++)
    look(school.draw(school.compute({ easy, guess }), { ...view, step }), `伯克利 ${easy} ${guess} 第 ${step} 拍`);
  const shop = run("repeated-prisoner");
  const plans = ["tft", "grim", "coop", "defect"];
  for (const me of plans) for (const you of plans) for (const noise of [0, 0.05, 0.2]) {
    let state = shop.init({ me, you, noise });
    for (let day = 0; day <= 200; day++) {
      if (day) state = shop.step(state, { me, you, noise }, day);
      if (day < 32 || day % 10 < 2) look(shop.draw(state, view), `囚徒 ${me} ${you} ${noise} 第 ${day} 天`);
    }
  }
});

// ---- 白名单 ----

const full = (c: (typeof cases.ok)[number]) => (typeof c === "string" ? c : c.head + c.repeat.repeat(c.times) + c.tail);

test("白名单：和检查器同一份例子，收的收、不收的不收", () => {
  for (const text of cases.ok.map(full)) assert.doesNotThrow(() => clean(parse(text)), text.slice(0, 200));
  for (const text of cases.bad.map(full)) assert.throws(() => clean(parse(text)), Error, text.slice(0, 200));
});

test("重建时只带表里的属性和字", () => {
  const out = clean(parse('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><!-- x --><text x="1">a<tspan>b</tspan></text></svg>'));
  assert.deepEqual(out, { name: "svg", attrs: [["viewBox", "0 0 1 1"]], kids: [{ name: "text", attrs: [["x", "1"]], kids: ["a", { name: "tspan", attrs: [], kids: ["b"] }] }] });
});

test("同一页放几张：id 和指它的都带上各自的前缀", () => {
  const one = clean(parse('<svg viewBox="0 0 1 1"><defs><linearGradient id="g"/><clipPath id="c"/></defs><rect fill="url(#g)" clip-path="url(#c)" aria-label="url(#g) 是字"/><g data-mark="g">#g</g></svg>'));
  type Kid = { attrs: unknown; kids: Kid[] };
  const [defs, rect, g] = scoped(one, "f1-").kids as Kid[];
  assert.deepEqual(defs.kids.map((k) => k.attrs), [[["id", "f1-g"]], [["id", "f1-c"]]]);
  assert.deepEqual(rect.attrs, [["fill", "url(#f1-g)"], ["clip-path", "url(#f1-c)"], ["aria-label", "url(#g) 是字"]]);
  assert.deepEqual([g.attrs, g.kids], [[["data-mark", "g"]], ["#g"]]);
  assert.deepEqual(scoped(one, ""), one);
});

// ---- 参数 ----

const slider = (min: number, max: number, step: number): Param => ({ id: "a", label: "a", type: "slider", min, max, step, default: min });

test("数归到档上，照检查器同一条算", () => {
  const tenth = slider(0, 1, 0.1) as Extract<Param, { type: "slider" }>;
  assert.equal(snap(tenth, 0.30000000000000004), 0.3);
  assert.equal(snap(tenth, 9), 1);
  assert.equal(snap(tenth, -9), 0);
  assert.equal(nudge(tenth, 0.2, 1), 0.3);
  assert.equal(snap(slider(-0.3, 0.3, 0.1) as never, 0), 0);
  assert.equal(Object.is(snap(slider(-0.3, 0.3, 0.1) as never, -0.01), 0), true);
  assert.equal(snap(slider(0, 1e-6, 1e-7) as never, 3.1e-7), 3e-7);
  assert.equal(accept(tenth, 0.35), undefined);
  assert.equal(accept(tenth, 1.1), undefined);
  assert.equal(accept(tenth, "0.1"), undefined);
  assert.equal(accept(tenth, Number.NaN), undefined);
  assert.equal(acceptText(tenth, "0.4"), 0.4);
  assert.equal(acceptText(tenth, "alert(1)"), undefined);
  assert.equal(acceptText({ id: "b", label: "b", type: "toggle", default: false }, "true"), true);
});

test("百分数：没写单位、0 到 1 之间的小数才是，尾数不露出来", () => {
  const say = (min: number, max: number, step: number, n: number, unit?: string) => written({ ...slider(min, max, step), unit } as Dial, n);
  assert.deepEqual([say(0, 1, 0.05, 0.2), say(0, 1, 0.01, 0.57), say(0, 0.2, 0.01, 0.07), say(0.01, 0.99, 0.01, 0.29), say(0, 1, 0.1, 0.3)], ["20%", "57%", "7%", "29%", "30%"]);
  assert.deepEqual([say(0, 0.1, 0.005, 0.005), say(0, 0.1, 0.005, 0.035), say(0, 0.01, 0.0005, 0.0035)], ["0.5%", "3.5%", "0.35%"]);
  assert.deepEqual([say(0, 1, 1, 1), say(0, 2, 0.1, 0.3), say(-1, 1, 0.1, 0.3), say(0, 1, 0.1, 0.3, " 米"), say(0, 9, 1, 3, "%")], ["1", "0.3", "0.3", "0.3 米", "3%"]);
});

// ---- 走档和开场的取值 ----

const RANGES = [[0, 1, 0.05], [0.01, 0.99, 0.01], [-0.3, 0.3, 0.1], [0, 1e-6, 1e-7], [3, 200, 1], [-50, 50, 2.5], [0, 10_000, 1], [0, 3, 1]];
/** 每一帧都在档上、头尾对、帧数和时长封顶 */
function sound(path: Path, params: Param[], from: Values, to: Values, most: { ms: number; frames: number }) {
  for (const frame of path.frames) assert.deepEqual(acceptAll(params, frame), frame);
  assert.deepEqual([path.frames[0], path.frames.at(-1)], [from, to]);
  assert.ok(path.ms > 0 && path.ms <= most.ms && path.frames.length <= most.frames + 1);
  assert.deepEqual([frameAt(path, -5), frameAt(path, 0), frameAt(path, path.ms), frameAt(path, 1e9)], [0, 0, path.frames.length - 1, path.frames.length - 1]);
}

test("走档：任意起止都在档上，只往一个方向走，不超过 0.6 秒、36 帧", () => {
  for (const [min, max, step] of RANGES) {
    const dial = slider(min, max, step) as Dial;
    const all = Math.round((max - min) / step);
    for (const [i, j] of [[0, all], [all, 0], [0, 2], [all, all - 2], [Math.floor(all / 3), all], [Math.floor(all / 2), 0]]) {
      const [a, b] = [nudge(dial, min, i), nudge(dial, min, j)];
      const path = walk([dial], { a }, { a: b });
      if (Math.abs(i - j) < 2) { assert.equal(path, null); continue; }
      sound(path!, [dial], { a }, { a: b }, { ms: 600, frames: 36 });
      const seen = path!.frames.map((f) => (f.a as number) * Math.sign(j - i));
      assert.ok(seen.every((v, k) => !k || v >= seen[k - 1]), `${min} ${max} ${step}：${a} → ${b}`);
    }
  }
});

test("走档：选项一上来就换，差一档的不走，路越长越久", () => {
  const params: Param[] = [slider(0, 1, 0.1), { ...slider(0, 9, 1), id: "b" }, { id: "c", label: "c", type: "toggle", default: false }];
  const from = { a: 0.2, b: 4, c: false };
  assert.equal(walk(params, from, { a: 0.3, b: 3, c: true }), null);
  assert.equal(walk(params, from, from), null);
  const near = walk(params, from, { a: 0.5, b: 5, c: true })!;
  assert.ok(near.frames.every((f) => f.c === true));
  assert.deepEqual([near.frames[0], near.frames.at(-1)], [{ ...from, c: true }, { a: 0.5, b: 5, c: true }]);
  assert.ok(near.ms < walk(params, from, { ...from, a: 1 })!.ms);
  assert.ok(isNext(params[0], 0.2, 0.30000000000000004) && !isNext(params[0], 0.2, 0.4) && !isNext(params[2], false, true));
});

test("开场：扫到两头，先近后远，停回默认，不超过 1.4 秒", () => {
  for (const [min, max, step] of RANGES) {
    const all = Math.round((max - min) / step);
    for (const k of [0, 1, Math.floor(all * 0.7), all]) {
      const dial = slider(min, max, step) as Dial;
      const home = { a: nudge(dial, min, k) };
      const path = sweep([dial], ["a"], home)!;
      sound(path, [dial], home, home, { ms: 1400, frames: 75 });
      const seen = path.frames.map((f) => f.a as number);
      assert.deepEqual([Math.min(...seen), Math.max(...seen)], [min, max]);
      if (k && k < all) assert.ok((seen.indexOf(min) < seen.indexOf(max)) === (k <= all / 2), `${min} ${max} ${step} ${k}`);
    }
  }
});

test("开场：扫的是核心变量里头一个数值的；没有就不演；推演的按时到", () => {
  const { spec } = sample("simpson-paradox");
  const home = defaults(spec.params);
  assert.ok(sweep(spec.params, ["bEasy", "aEasy"], home)!.frames.every((f) => f.aEasy === home.aEasy));
  assert.equal(sweep(spec.params, [], home), null);
  assert.equal(sweep([{ id: "c", label: "c", type: "toggle", default: false }], ["c", "没有的"], { c: false }), null);
  assert.deepEqual([roundAt(30, 0), roundAt(30, 1400), roundAt(1, 10), roundAt(5000, 1400)], [0, 30, 1, 5000]);
});

test("停在哪篇快照上：调参、推演没有步，调参、分步没有轮", () => {
  const shot = { note: "n", claim: "c", values: { a: 1 } };
  assert.ok(isAt({ ...shot, step: null, round: null }, { a: 1 }, 0, 0));
  assert.ok(isAt({ ...shot, step: null, round: 12 }, { a: 1 }, 0, 12));
  assert.ok(!isAt({ ...shot, step: null, round: 12 }, { a: 1 }, 0, 11));
  assert.ok(isAt({ ...shot, step: 2, round: null }, { a: 1 }, 2, 0));
  assert.ok(!isAt({ ...shot, step: 2, round: null }, { a: 1 }, 1, 0));
  assert.ok(!isAt({ ...shot, step: null, round: null }, { a: 2 }, 0, 0));
});

// ---- 外壳说的话 ----

test("父页面只收对得上的四种话", () => {
  const { spec } = sample("repeated-prisoner");
  const values = defaults(spec.params);
  const say = (more: object, session = "s1") => heard({ lab: session, ...more }, "s1", spec);
  assert.deepEqual(say({ type: "values", values, step: 0, round: 30 }), { type: "values", values, step: 0, round: 30 });
  assert.equal(say({ type: "values", values: { ...values, noise: 0.9 }, step: 0, round: 0 }), null);
  assert.equal(say({ type: "values", values: { ...values, you: "x" }, step: 0, round: 0 }), null);
  assert.equal(say({ type: "values", values: { ...values, more: 1 }, step: 0, round: 0 }), null);
  assert.equal(say({ type: "values", values: { me: "tft", you: "tft", __proto__: { noise: 0 } }, step: 0, round: 0 }), null);
  assert.equal(say({ type: "values", values, step: 0, round: 201 }), null);
  assert.equal(say({ type: "values", values, step: 1, round: 0 }), null);
  assert.deepEqual(say({ type: "ready", more: 1 }), { type: "ready" });
  assert.equal(say({ type: "ready" }, "别的"), null);
  const under = "data:image/png;base64,iVBORw0KGgo=";
  assert.deepEqual(say({ type: "still", id: 2, svg: "<svg/>", under }), { type: "still", id: 2, still: { svg: "<svg/>", under } });
  assert.deepEqual(say({ type: "still", id: 1, svg: "", under: "" }), { type: "still", id: 1, still: { svg: "", under: "" } });
  assert.equal(say({ type: "still", svg: "", under: "" }), null, "不说是哪一回问的不收");
  assert.equal(say({ type: "still", id: 1, svg: "x".repeat(600_000), under }), null);
  assert.equal(say({ type: "still", id: 1, svg: "<svg/>", under: "https://example.com/a.png" }), null);
  assert.equal(say({ type: "still", id: 1, svg: "<svg/>", under: "data:image/svg+xml;base64,AAAA" }), null);
  assert.equal(say({ type: "open", url: "https://example.com" }), null);
  assert.equal(heard(null, "s1", spec), null);
  assert.equal(heard("ready", "s1", spec), null);
  assert.equal((say({ type: "fault", message: "长".repeat(900) }) as { message: string }).message.length, 300);
});

// ---- Worker 的脚本 ----

type Reply = { ready?: true; seq?: number; round?: number; svg?: string; error?: string };

/** 另开一个线程，在它真的全局里跑（vm 的假全局里函数声明能被删掉，和浏览器不一样） */
async function boot(t: TestContext, canvas: string, rounds: boolean, seed = 1, { bitmaps = true, offscreen = true } = {}) {
  const text = workerSource(read("./worker.js"), read("../runner.js"), canvas, { seed, rounds, look: {}, bitmaps });
  const worker = new Worker(`
    const { parentPort, workerData } = require("node:worker_threads");
    globalThis.postMessage = (m) => parentPort.postMessage(m);
    globalThis.addEventListener = (_, f) => parentPort.on("message", (data) => f({ data }));
    if (${offscreen}) globalThis.OffscreenCanvas = class {
      getContext() { return new Proxy({}, { get: () => () => {}, set: () => true }); }
      transferToImageBitmap() { return null; }
    };
    require("node:vm").runInThisContext(workerData);`, { eval: true, workerData: text });
  t.after(() => worker.terminate());
  const next = () => new Promise<Reply>((ok, no) => {
    worker.once("message", ok);
    worker.once("error", no);
  });
  assert.deepEqual(await next(), { ready: true });
  let seq = 0;
  return {
    async ask(values: object, step = 0, round = 0) {
      const reply = next();
      worker.postMessage({ seq: ++seq, values: JSON.stringify(values), step, round, width: 720, height: 480, scale: 1 });
      return reply;
    },
  };
}

test("样例在 Worker 的脚本里跑得起来", async (t) => {
  for (const name of ["simpson-paradox", "bayes-update", "repeated-prisoner", "berkeley-1973"]) {
    const { spec, canvas } = sample(name);
    const worker = await boot(t, canvas, spec.kind === "rounds", spec.seed);
    const frame = await worker.ask(defaults(spec.params), 0, spec.rounds?.default ?? 0);
    assert.match(frame.svg ?? "", /^<svg/, `${name} ${frame.error}`);
    clean(parse(frame.svg!));
  }
});

test("画不了位图的地方：有 paint 的实验当起不来（外壳改放静态图），没有的照跑", async (t) => {
  const painted = sample("repeated-prisoner");
  await assert.rejects(boot(t, painted.canvas, true, 1, { offscreen: false }), /画不了位图/);
  await assert.rejects(boot(t, painted.canvas, true, 1, { bitmaps: false }), /画不了位图/);
  await boot(t, sample("bayes-update").canvas, false, 1, { offscreen: false, bitmaps: false });
});

test("推演：改了参数、往回走都从头重演，和一路走来的一样", async (t) => {
  const { spec, canvas } = sample("repeated-prisoner");
  const worker = await boot(t, canvas, true, spec.seed);
  const noisy = { ...defaults(spec.params), noise: 0.1 };
  const far = await worker.ask(noisy, 0, 40);
  assert.equal(far.round, 40);
  const ten = await worker.ask(noisy, 0, 10);
  assert.equal(ten.round, 10);
  await worker.ask(defaults(spec.params), 0, 5);
  assert.equal((await worker.ask(noisy, 0, 10)).svg, ten.svg);
  assert.equal((await worker.ask(noisy, 0, 40)).svg, far.svg);
});

test("模型的代码碰不到网络和消息口，写了 use strict 就照严格的跑，抛错不影响下一问", async (t) => {
  const code = `"use strict";\nconst seen = [typeof postMessage, typeof fetch, typeof performance].join();\nfunction compute(p) { if (p.a > 1) throw new Error("太大"); return { seen, strict: (() => { try { leak = 1; return false; } catch { return true; } })() }; }\nfunction draw(s) { return close() + '<svg viewBox="0 0 1 1"><text>' + s.seen + s.strict + '</text></svg>'; } \nfunction close() { return ''; } // 尾巴上的注释`;
  const worker = await boot(t, code, false);
  assert.match((await worker.ask({ a: 1 })).svg ?? "", /undefined,undefined,undefinedtrue/);
  assert.equal((await worker.ask({ a: 2 })).error, "太大");
  assert.ok((await worker.ask({ a: 1 })).svg);
});

test("开头一串注释不卡，注释后面的 use strict 照认", () => {
  const strict = (canvas: string) => workerSource("", "", canvas, { seed: 1, rounds: false, look: {}, bitmaps: true }).startsWith('"use strict";');
  const notes = "/* 甲 */ // 乙\n\n";
  const from = performance.now();
  assert.equal(strict(`${"/* 甲 */\n".repeat(5000)}const a = 1;`), false);
  assert.ok(performance.now() - from < 200);
  assert.ok(strict(`${notes}'use strict';`));
  assert.ok(strict('"use strict"'));
  assert.ok(!strict(`${notes}/* "use strict" 没收尾`));
  assert.ok(!strict('const a = "use strict";'));
});

// ---- 引擎：超时、过期的回话、暂停 ----

/** 假的 Worker：不跑代码，测试替它回话 */
class Mute {
  static all: Mute[] = [];
  onmessage: ((e: { data: object }) => void) | null = null;
  asked: { seq: number; values: string; step: number; round: number }[] = [];
  gone = false;
  constructor() { Mute.all.push(this); }
  postMessage(ask: Mute["asked"][number]) { this.asked.push(ask); }
  terminate() { this.gone = true; }
  say(data: object) { this.onmessage?.({ data }); }
  /** 答最近那一问，`round` 是只推到了第几轮 */
  answer(round?: number) {
    const ask = this.asked.at(-1)!;
    this.say({ seq: ask.seq, round: round ?? ask.round, svg: "<svg/>", bitmap: null });
  }
}

function bench(t: TestContext, rounds: boolean) {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  Mute.all = [];
  const real = globalThis.Worker;
  Object.assign(globalThis, { Worker: Mute });
  t.after(() => Object.assign(globalThis, { Worker: real }));
  const seen: string[] = [];
  const engine = new Engine(() => "", { seed: 1, rounds, look: {}, bitmaps: true }, () => 1, {
    frame: ({ ask, round }: Frame) => seen.push(`${ask.given.a}/${ask.step}/${round}`),
    wrong: (m) => seen.push(`错 ${m}`),
    stuck: (final) => seen.push(final ? "停" : "卡"),
    dead: (m) => seen.push(`起不来 ${m}`),
  });
  const now = () => Mute.all.at(-1)!;
  const wake = () => now().say({ ready: true });
  return { engine, seen, now, wake, want: (a: number, step = 0, round = 0) => engine.want({ values: { a }, given: { a }, step, round }) };
}

test("引擎：推演每次重建都先交回前几轮，也只重试一回", (t) => {
  const { seen, now, wake, want } = bench(t, true);
  want(1, 0, 9);
  for (let i = 0; i < 2; i++) {
    wake();
    now().answer(1);
    assert.equal(now().asked.at(-1)!.round, 9);
    t.mock.timers.tick(3000);
  }
  assert.deepEqual(seen, ["1/0/1", "卡", "1/0/1", "停"]);
  assert.ok(Mute.all.every((w) => w.gone));
  want(1);
  assert.equal(Mute.all.length, 2);
});

test("引擎：同一步里拖着调的照画，换了步、出错的旧回话不要", (t) => {
  const { seen, now, wake, want } = bench(t, false);
  want(1);
  wake();
  want(2);
  now().answer();
  want(3, 1);
  now().answer();
  want(4, 1);
  now().say({ seq: now().asked.at(-1)!.seq, error: "过时的" });
  now().say({ seq: now().asked.at(-1)!.seq, error: "太大" });
  assert.deepEqual(seen, ["1/0/0", "错 太大"]);
});

test("引擎：暂停就不再接着推；闲着时换颜色照上一帧重画", (t) => {
  const { engine, seen, now, wake, want } = bench(t, true);
  want(1, 0, 50);
  wake();
  now().answer(10);
  engine.halt();
  now().answer(20);
  assert.ok(engine.idle);
  engine.recolor({ "--lab-1": "red" });
  wake();
  assert.equal(now().asked.at(-1)!.round, 20);
  now().answer();
  assert.deepEqual(seen, ["1/0/10", "1/0/20", "1/0/20"]);
});

test("引擎：慢的那一问画出来时，说的是画的那一组，不是正调着的", (t) => {
  const { seen, now, wake, want } = bench(t, false);
  want(1);
  wake();
  now().answer();
  want(2);
  want(3);
  assert.deepEqual(seen, ["1/0/0"]);
  now().answer();
  assert.deepEqual(seen, ["1/0/0", "2/0/0"]);
});

test("静态图：算超时就收掉，不再重试", async (t) => {
  const { now, wake } = bench(t, false);
  const image = still(() => "", { seed: 1, rounds: false, look: {}, bitmaps: true }, { values: { a: 1 }, given: { a: 1 }, step: 0, round: 0 });
  wake();
  assert.equal(now().asked.length, 1);
  t.mock.timers.tick(3000);
  assert.deepEqual(await image, { svg: "", under: "" });
  t.mock.timers.tick(30_000);
  assert.equal(Mute.all.length, 1);
  assert.ok(now().gone);
});
