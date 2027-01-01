// 整个外壳（和 App、导出件里跑的是同一段打好的脚本）放进一个够用的假页面里跑，Worker 由测试替它回话。
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";
import { labShell } from "../../../scripts/lab-shell.ts";
import type { ShellData } from "../document";
import { acceptAll, defaults, type Spec, type Values } from "./values.ts";

const load = labShell().load as unknown as (this: object, id: string) => Promise<string>;
const built = load.call({ addWatchFile() {}, error(why: string) { throw new Error(why); } }, "\0virtual:lab-shell");
const shell = built.then((text) => JSON.parse(/^export const script = (.*);$/m.exec(text)![1]) as string);

type Happening = { key?: string; target?: unknown; preventDefault(): void };

class El {
  nodeType = 1;
  kids: (El | string)[] = [];
  parent: El | null = null;
  attrs = new Map<string, string>();
  heard = new Map<string, ((e: Happening) => void)[]>();
  classes = new Set<string>();
  style: Record<string, string> = {};
  dataset: Record<string, string> = {};
  title = "";
  value = "";
  disabled = false;
  hidden = false;
  clientWidth = 720;
  tag: string;
  bitmaps: boolean;
  constructor(tag: string, bitmaps = true) { this.tag = tag; this.bitmaps = bitmaps; }
  classList = {
    add: (name: string) => void this.classes.add(name),
    contains: (name: string) => this.classes.has(name),
    remove: (name: string) => void this.classes.delete(name),
    toggle: (name: string, on: boolean) => void (on ? this.classes.add(name) : this.classes.delete(name)),
  };
  setAttribute(name: string, value: string) { if (name === "title") this.title = value; this.attrs.set(name, value); }
  getAttribute(name: string) { return this.attrs.get(name) ?? null; }
  addEventListener(name: string, f: (e: Happening) => void) { this.heard.set(name, [...(this.heard.get(name) ?? []), f]); }
  append(...kids: (El | string)[]) { for (const kid of kids) { if (kid instanceof El) { kid.remove(); kid.parent = this; } this.kids.push(kid); } }
  replaceChildren(...kids: (El | string)[]) { for (const kid of this.children) kid.parent = null; this.kids = []; this.append(...kids); }
  remove() { if (this.parent) this.parent.kids = this.parent.kids.filter((k) => k !== this); this.parent = null; }
  replaceWith(other: El) { const up = this.parent!; up.kids = up.kids.map((k) => (k === this ? other : k)); other.parent = up; }
  get children() { return this.kids.filter((k) => k instanceof El); }
  get lastChild() { return this.kids.at(-1); }
  get textContent(): string { return this.kids.map((k) => (typeof k === "string" ? k : k.textContent)).join(""); }
  set textContent(text: string) { this.kids = text ? [text] : []; }
  querySelectorAll() { return []; }
  querySelector() { return null; }
  closest() { return null; }
  contains(other: unknown): boolean { return other === this || this.children.some((k) => k.contains(other)); }
  animate() { return { cancel() {} }; }
  getContext(kind: string) { return kind === "bitmaprenderer" && this.bitmaps ? { transferFromImageBitmap() {} } : null; }
  all(): El[] { return [this, ...this.children.flatMap((k) => k.all())]; }
  click() { if (!this.disabled) for (const f of this.heard.get("click") ?? []) f({ preventDefault() {} }); }
}

class FakeWorker {
  onmessage: ((e: { data: object }) => void) | null = null;
  onerror: ((e: { message: string; preventDefault(): void }) => void) | null = null;
  asked: { seq: number; values: string; step: number; round: number }[] = [];
  postMessage(ask: FakeWorker["asked"][number]) { this.asked.push(ask); }
  terminate() {}
}

async function open(name: string, { bitmaps = true, still = { svg: "", under: "" }, narrow = false, reduce = false, edit = (_: Spec) => {} } = {}) {
  const read = (file: string) => readFileSync(new URL(`../samples/${name}/${file}`, import.meta.url), "utf8");
  const spec = JSON.parse(read("spec.json")) as Spec;
  edit(spec);
  const data: ShellData = { spec, canvas: read("canvas.js"), session: "s", still, fonts: [], palette: "paper-sea", theme: "light" };
  const said: { type: string }[] = [];
  const workers: FakeWorker[] = [];
  const scripts: string[] = [];
  const timers = new Map<number, { f: () => void; ms: number; at: number }>();
  const heard = new Map<string, ((e: Happening) => void)[]>();
  const listen = (type: string, f: (e: Happening) => void) => void heard.set(type, [...(heard.get(type) ?? []), f]);
  const fire = (type: string, more: Partial<Happening> = {}) => { for (const f of heard.get(type) ?? []) f({ target: body, preventDefault() {}, ...more }); };
  let clock = 1000;
  /** 这个 Worker 答到第几问、`play` 交回到第几问 */
  let answered = 0;
  let taken = 0;
  let beats: ((now: number) => void)[] = [];
  const body = new El("body");
  let n = 0;
  const page = {
    document: {
      hidden: false, addEventListener: listen,
      documentElement: new El("html"), body, fonts: { add() {} },
      getElementById: () => ({ textContent: JSON.stringify(data) }),
      createElement: (tag: string) => new El(tag, bitmaps), createElementNS: (_: string, tag: string) => new El(tag),
    },
    parent: { postMessage: (message: { type: string }) => void said.push(JSON.parse(JSON.stringify(message))) },
    matchMedia: (query: string) => ({ matches: query.includes("max-width") ? narrow : query.includes("reduced-motion") && reduce, addEventListener() {} }), scrollTo() {},
    getComputedStyle: () => ({ getPropertyValue: () => "#000" }),
    addEventListener: listen, performance: { now: () => clock },
    ResizeObserver: class { observe() {} }, Element: El, devicePixelRatio: 1, requestAnimationFrame: (f: (now: number) => void) => void beats.push(f),
    setTimeout: (f: () => void, ms: number) => (timers.set(++n, { f, ms, at: clock }), n), clearTimeout: (id: number) => void timers.delete(id),
    Blob: class { constructor(parts: string[]) { scripts.push(parts[0]); } }, URL: { createObjectURL: () => "blob:", revokeObjectURL() {} }, TextEncoder,
    Worker: class extends FakeWorker { constructor() { super(); workers.push(this); answered = taken = 0; } },
    DOMParser: class { parseFromString() { return { getElementsByTagName: () => [], documentElement: { nodeType: 1, localName: "svg", namespaceURI: "http://www.w3.org/2000/svg", attributes: [{ localName: "viewBox", name: "viewBox", namespaceURI: null, value: "0 0 720 480" }], childNodes: [] } }; } },
  };
  vm.runInNewContext(await shell, page);
  const now = () => workers.at(-1)!;
  const reply = (more: object) => now().onmessage!({ data: { seq: now().asked.at(-1)!.seq, ...more } });
  const draw = () => {
    answered = now().asked.length;
    reply({ round: now().asked.at(-1)!.round, svg: "<svg/>", bitmap: null });
  };
  /** 过一帧 */
  const beat = (ms = 16) => {
    clock += ms;
    const due = beats;
    beats = [];
    for (const f of due) f(clock);
  };
  return {
    body, spec, said, scripts, now, page, fire, beat,
    /** 一帧一帧过 `ms` 毫秒，Worker 每问都过 `slow` 毫秒才答；交回上一次 `play` 之后问的（头一帧那一问不算） */
    play: (ms: number, slow = 2) => {
      const { asked } = now();
      if (!answered) {
        draw();
        taken = 1;
      }
      for (const end = clock + ms; clock < end;) {
        if (asked.length > answered) {
          clock += slow;
          draw();
        }
        beat();
      }
      const from = taken;
      taken = asked.length;
      return asked.slice(from).map((a) => ({ values: JSON.parse(a.values) as Values, step: a.step, round: a.round }));
    },
    wake: () => now().onmessage!({ data: { ready: true } }),
    draw,
    fail: () => reply({ error: "算不出" }),
    /** 等够三秒没回话 */
    late: () => { for (const [id, { f, ms }] of [...timers]) if (ms === 3000) { timers.delete(id); f(); } },
    /** 讲解停一拍的表，到点的响。只认不是超时（3 秒）、又比放大回弹长的 */
    ring: () => { for (const [id, { f, ms, at: when }] of [...timers]) if (ms !== 3000 && ms > 2000 && clock - when >= ms) { timers.delete(id); f(); } },
    key: (key: string) => fire("keydown", { key }),
    find: (title: string) => body.all().find((el) => el.title === title)!,
    has: (cls: string) => body.all().find((el) => el.attrs.get("class") === cls)!,
    heard: (type: string) => said.filter((m) => m.type === type).length,
  };
}

test("头一帧算不出，后来画成了照样说就绪，只说一次", async () => {
  const at = await open("simpson-paradox");
  at.wake();
  at.fail();
  assert.deepEqual([at.heard("fault"), at.heard("ready")], [1, 0]);
  at.find("重置").click();
  at.wake();
  at.draw();
  assert.equal(at.heard("ready"), 1);
  at.find("重置").click();
  at.wake();
  at.draw();
  assert.deepEqual([at.heard("values"), at.heard("ready")], [2, 1]);
});

test("连着两回停不下来：步骤按钮、方向键都停，重置后恢复", async () => {
  const at = await open("bayes-update");
  at.wake();
  at.draw();
  const step = () => at.has("num count").textContent[0];
  at.key("ArrowRight");
  assert.equal(step(), "2");
  at.late();
  at.wake();
  at.late();
  assert.equal(at.has("fault").textContent, "停不下来，已停");
  assert.ok(at.find("上一步").disabled && at.find("下一步").disabled);
  at.key("ArrowRight");
  at.key("ArrowLeft");
  assert.equal(step(), "2", "字和图不会对不上");
  at.find("重置").click();
  assert.equal(step(), "1");
  at.wake();
  at.draw();
  at.find("下一步").click();
  assert.deepEqual([step(), at.now().asked.at(-1)!.step], ["2", 1]);
});

test("接不住位图：告诉 Worker；它起不来就放存下的两层图，步骤也不再动", async () => {
  const at = await open("repeated-prisoner", { bitmaps: false, still: { svg: "<svg/>", under: "data:image/png;base64,AAAA" } });
  assert.match(at.scripts[0], /"bitmaps":false/);
  assert.match((await open("repeated-prisoner")).scripts[0], /"bitmaps":true/);
  at.now().onerror!({ message: "画不了位图", preventDefault() {} });
  assert.ok(at.body.classes.has("is-still"));
  assert.ok(at.body.all().some((el) => el.tag === "img" && el.attrs.get("src") === "data:image/png;base64,AAAA"));
});

test("窄的参数进抽屉：收着露主操作，参数一个不少；宽的照旧在右栏", async () => {
  // 每类实验收着露的那一行
  for (const [name, lead] of [["simpson-paradox", "占比一样"], ["bayes-update", "下一步"], ["repeated-prisoner", "运行"]]) {
    const wide = await open(name);
    assert.equal(wide.has("drawer"), undefined, name);
    assert.deepEqual(wide.has("side").children.at(-2)!.attrs.get("class"), "dials", name);
    const small = await open(name, { narrow: true });
    const [head, fold] = small.has("drawer").children;
    assert.ok(head.all().some((el) => el.title === lead || el.textContent === lead), name);
    const count = (el: { all(): { attrs: Map<string, string> }[] }) => el.all().filter((e) => e.attrs.get("class")?.split(" ")[0] === "param").length;
    assert.equal(count(fold), count(wide.body), name);
    assert.equal(count(small.has("side")), 0, name);
    const { attrs } = small.find("参数");
    small.find("参数").click();
    assert.equal(attrs.get("aria-expanded"), "true");
    small.key("Escape");
    assert.equal(attrs.get("aria-expanded"), "false");
  }
});

// ---- 走档和开场 ----

type At = Awaited<ReturnType<typeof open>>;
const told = (at: At) => at.said.filter((m) => m.type === "values") as unknown as { values: Values; round: number }[];
/** 打开、画出头一帧、演完开场 */
async function opened(name: string, more: Parameters<typeof open>[1] = {}) {
  const at = await open(name, more);
  at.wake();
  const intro = at.play(1600);
  return { at, intro };
}
const allowed = (at: At, asks: { values: Values }[]) => { for (const { values } of asks) assert.ok(acceptAll(at.spec.params, values), JSON.stringify(values)); };
const label = (el: { title: string; textContent: string }, text: string) => el.title === text || el.textContent === text;
const press = (at: At, text: string) => at.body.all().find((el) => el.tag === "button" && label(el, text))!.click();
/** 参数区里写着的数 */
const written = (at: At) => at.body.all().filter((el) => el.tag === "output").map((el) => el.textContent);

test("开场：调参的扫到两头又停回默认，路上不说参数，值始终是默认", async () => {
  const { at, intro } = await opened("simpson-paradox");
  const home = defaults(at.spec.params);
  allowed(at, intro);
  assert.ok(intro.length > 20, String(intro.length));
  const seen = intro.map((a) => a.values.aEasy as number);
  assert.deepEqual([Math.min(...seen), Math.max(...seen), seen.at(-1)], [0, 1, 0.2]);
  assert.ok(seen.indexOf(0) < seen.indexOf(1), "先去近的一头");
  assert.ok(intro.every((a) => a.values.bEasy === home.bEasy && a.values.edge === home.edge));
  assert.deepEqual(told(at).map((m) => m.values), [home, home], "只有头一帧和停稳的那一帧");
  assert.equal(at.heard("ready"), 1);
  assert.ok(!at.body.classes.has("is-opening"));
  assert.equal(at.play(1000).length, 0, "只演一次");
});

test("开场：没写核心变量、分步的都不演", async () => {
  assert.equal((await opened("simpson-paradox", { edit: (spec) => { delete spec.intent; } })).intro.length, 0);
  assert.equal((await opened("bayes-update")).intro.length, 0);
});

test("开场：推演的自己跑到默认那一轮，照正在跑的样子；重置回第 0 轮，不再演", async () => {
  const at = await open("repeated-prisoner");
  at.wake();
  at.draw();
  assert.ok(at.find("暂停"));
  const intro = at.play(1400);
  const rounds = intro.map((a) => a.round);
  assert.deepEqual(rounds, [...rounds].sort((a, b) => a - b));
  assert.deepEqual([rounds.at(-1), told(at).at(-1)!.round], [30, 30]);
  assert.ok(at.find("运行") && !at.body.classes.has("is-opening"));
  at.find("重置").click();
  at.wake();
  at.draw();
  at.play(1000);
  assert.equal(at.has("num count").textContent, "0 / 200");
  // 轮数多的一帧跨几轮，照样按时到
  const { intro: long } = await opened("repeated-prisoner", { edit: (spec) => { spec.rounds = { default: 1000, max: 5000 }; } });
  assert.ok(long.length < 100 && long.at(-1)!.round === 1000);
});

test("开场：手一碰就停，调参的马上回默认", async () => {
  for (const type of ["pointerdown", "keydown", "wheel"]) {
    const at = await open("simpson-paradox");
    at.wake();
    assert.ok(at.play(300).length > 3);
    at.fire(type);
    const [last, ...more] = at.play(1500);
    assert.deepEqual([last.values, more.length], [defaults(at.spec.params), 0], type);
    assert.deepEqual(told(at).at(-1)!.values, defaults(at.spec.params));
  }
});

test("开场：没画出来就碰了的不演", async () => {
  const at = await open("simpson-paradox");
  at.fire("pointerdown");
  at.wake();
  assert.equal(at.play(1000).length, 0);
});

test("开场：按的正是暂停钮、空格，停在这一轮，不会接着又跑起来", async () => {
  for (const how of ["鼠标", "空格", "只来 click"]) {
    const at = await open("repeated-prisoner");
    at.wake();
    at.play(300);
    const play = at.find("暂停");
    if (how === "鼠标") at.fire("pointerdown", { target: play });
    if (how === "空格") at.key(" ");
    else play.click();
    at.play(1000);
    const count = at.has("num count").textContent;
    assert.ok(play.title === "运行" && Number(count.split(" ")[0]) < 30, `${how} ${count}`);
    // 再按一下才是跑
    at.fire("pointerdown", { target: play });
    play.click();
    assert.equal(play.title, "暂停", how);
    at.play(8000);
    assert.equal(at.has("num count").textContent, "30 / 200", how);
  }
});

test("开场：路上算不出、停不下来的都不接着演", async () => {
  const at = await open("simpson-paradox");
  at.wake();
  at.play(300);
  at.beat(40);
  at.fail();
  // 算不出的那一问，后面只有默认
  assert.deepEqual(at.play(1500).slice(1).map((a) => a.values), [defaults(at.spec.params)]);
  assert.equal(at.heard("fault"), 0);
  const slow = await open("simpson-paradox");
  slow.wake();
  slow.play(300);
  slow.beat(40);
  slow.late();
  slow.wake();
  assert.deepEqual(slow.now().asked.map((a) => JSON.parse(a.values)), [defaults(slow.spec.params)]);
});

test("换预设：沿档位走到目标，路上不说，参数区跟着走，按下的预设看目标", async () => {
  const { at } = await opened("simpson-paradox");
  const before = told(at).length;
  press(at, "全反过来");
  assert.equal(at.body.all().find((el) => el.textContent === "全反过来")!.attrs.get("aria-pressed"), "true");
  assert.deepEqual(written(at).slice(0, 2), ["20%", "80%"]);
  const asks = at.play(150);
  assert.notDeepEqual(written(at).slice(0, 2), ["0%", "100%"], "还在路上");
  assert.equal(told(at).length, before);
  asks.push(...at.play(450));
  allowed(at, asks);
  assert.ok(asks.length > 2 && asks.length <= 38, String(asks.length));
  const goal = { ...defaults(at.spec.params), aEasy: 0, bEasy: 1 };
  assert.deepEqual(asks.at(-1)!.values, goal);
  assert.deepEqual(told(at).slice(before).map((m) => m.values), [goal]);
  assert.deepEqual(written(at).slice(0, 2), ["0%", "100%"]);
});

test("走到半路换了主意：从画着的值接着走；拖着的、挪一档的直接到", async () => {
  const { at } = await opened("simpson-paradox");
  press(at, "全反过来");
  const half = at.play(120).at(-1)!.values;
  press(at, "占比一样");
  const next = at.play(50).map((a) => a.values.aEasy as number);
  assert.ok(next.length > 0 && Math.abs(next[0] - (half.aEasy as number)) < 0.2 && next[0] !== 0.5, `${half.aEasy} → ${next}`);
  at.play(600);
  assert.deepEqual(told(at).at(-1)!.values, { ...defaults(at.spec.params), aEasy: 0.5, bEasy: 0.5 });
  const range = at.body.all().find((el) => el.attrs.get("type") === "range")!;
  const happen = (type: string) => { for (const f of range.heard.get(type)!) f({ preventDefault() {} }); };
  const slide = (value: number) => { range.value = String(value); happen("input"); };
  // 点轨道：走过去
  happen("pointerdown");
  slide(1);
  assert.ok(at.play(600).length > 2);
  // 拖：跟手
  happen("pointermove");
  slide(0.3);
  assert.deepEqual(at.play(600).map((a) => a.values.aEasy), [0.3]);
  // 键盘：半路上挪一档，从终点算
  press(at, "全反过来");
  at.play(120);
  happen("keydown");
  assert.equal(range.value, "0");
  slide(0.05);
  const nudged = at.play(600).map((a) => a.values.aEasy);
  assert.ok(nudged.length > 0 && nudged.every((v) => v === 0.05), nudged.join());
});

test("翻步骤：这一步盖住的参数也走过去", async () => {
  const { at } = await opened("bayes-update");
  const { steps = [], params } = at.spec;
  const to = steps.findIndex((s) => Object.keys(s.values ?? {}).some((id) => params.some((p) => p.id === id && "min" in p)));
  assert.ok(to > 0);
  for (let i = 0; i < to - 1; i++) at.key("ArrowRight");
  at.play(700);
  at.key("ArrowRight");
  const asks = at.play(700);
  allowed(at, asks);
  assert.ok(asks.length > 2 && asks.every((a) => a.step === to));
  assert.deepEqual(asks.at(-1)!.values, { ...defaults(params), ...steps[to].values });
});

test("减弱动效、页面藏着、算得太慢：直接到终点", async () => {
  const { at, intro } = await opened("simpson-paradox", { reduce: true });
  assert.equal(intro.length, 0);
  press(at, "全反过来");
  assert.deepEqual(at.play(700).map((a) => a.values.aEasy), [0]);
  const rounds = await opened("repeated-prisoner", { reduce: true });
  assert.deepEqual(rounds.intro.map((a) => a.round), [30]);

  const { at: hidden } = await opened("simpson-paradox");
  press(hidden, "全反过来");
  hidden.play(60);
  hidden.page.document.hidden = true;
  hidden.fire("visibilitychange");
  assert.deepEqual(hidden.play(100).map((a) => a.values.aEasy), [0]);
  press(hidden, "占比一样");
  assert.deepEqual(hidden.play(700).map((a) => a.values.aEasy), [0.5]);

  const { at: heavy } = await opened("simpson-paradox");
  press(heavy, "全反过来");
  const asks = heavy.play(1500, 150).map((a) => a.values.aEasy);
  assert.ok(asks.length <= 3 && asks.at(-1) === 0, asks.join());
});

// ---- 讲解：按拍演 ----

/** 过 `ms` 毫秒：到点的表先响（讲解停一拍用的），再一帧帧过 */
function pass(at: At, ms: number) {
  const asks: ReturnType<At["play"]> = [];
  for (let left = ms; left > 0; left -= 100) {
    at.ring();
    asks.push(...at.play(100));
  }
  return asks;
}
const steps = (asks: { step: number }[]) => asks.map((a) => a.step).filter((s, i, all) => s !== all[i - 1]);

test("讲解：不摆参数区，停在头一拍等人点；点了猜的就一拍一拍演到底，每拍停够读完", async () => {
  const { at, intro } = await opened("berkeley-1973");
  const { params, steps: beats = [] } = at.spec;
  assert.equal(intro.length, 0);
  assert.equal(at.body.all().filter((el) => /^param\b/.test(el.attrs.get("class") ?? "")).length, 0);
  assert.equal(at.has("drawer"), undefined);
  assert.equal(at.has("goal").hidden, true, "结论先不说");
  assert.equal(pass(at, 20_000).length, 0, "不点不演");
  at.find("播放").click();
  const asks = pass(at, 80_000);
  allowed(at, asks);
  assert.deepEqual(steps(asks), beats.slice(1).map((_, i) => i + 1));
  assert.equal(at.has("goal").hidden, false);
  assert.equal(at.find("重放").disabled, false);
  // 挪了女生的那一拍走档：一个个过去，最后正好是那一步写的
  const moved = asks.filter((a) => a.step === 6).map((a) => a.values.easy as number);
  assert.ok(moved.length > 20 && moved.at(-1) === 51, moved.join());
  assert.deepEqual(asks.at(-1)!.values, defaults(params));
  at.find("重放").click();
  assert.deepEqual(steps(pass(at, 80_000)), beats.map((_, i) => i));
});

test("讲解：能暂停、接着演；自己翻就不再往下演；空格也管", async () => {
  const { at } = await opened("berkeley-1973");
  at.key(" ");
  assert.deepEqual(steps(pass(at, 1000)), [1]);
  at.find("暂停").click();
  assert.equal(pass(at, 20_000).length, 0);
  at.key(" ");
  assert.deepEqual(steps(pass(at, 12_000)), [2]);
  at.find("上一步").click();
  assert.deepEqual(steps(pass(at, 20_000)), [1]);
  assert.ok(at.find("播放"));
  at.page.document.hidden = true;
});

test("讲解：减弱动效时不演，没有播放钮，一拍一拍走，每拍一帧到位", async () => {
  const { at } = await opened("berkeley-1973", { reduce: true });
  assert.equal(at.find("播放").hidden, true);
  for (let i = 1; i < at.spec.steps!.length; i++) {
    at.find("下一步").click();
    assert.deepEqual(pass(at, 9000).map((a) => a.step), [i]);
  }
  assert.equal(at.has("goal").hidden, false);
});

test("讲解：Worker 起不来，结论和每一拍的话都列出来", async () => {
  const at = await open("berkeley-1973");
  at.now().onerror!({ message: "不行", preventDefault() {} });
  assert.equal(at.has("goal").hidden, false);
  assert.equal(at.has("lines").children.length, at.spec.steps!.length);
  at.key("ArrowRight");
  assert.equal(at.has("goal").hidden, false, "按了键也不收");
});

test("讲解只认画布里的记号：旧的分步型照旧有参数区、没有播放钮", async () => {
  const { at } = await opened("bayes-update");
  assert.equal(at.find("播放"), undefined);
  assert.ok(at.has("param"));
});
