// 整个外壳（和 App、导出件里跑的是同一段打好的脚本）放进一个够用的假页面里跑，Worker 由测试替它回话。
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";
import { labShell } from "../../../scripts/lab-shell.ts";
import type { ShellData } from "../document";
import type { Spec } from "./values.ts";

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
  closest() { return null; }
  contains() { return false; }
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

async function open(name: string, { bitmaps = true, still = { svg: "", under: "" }, narrow = false } = {}) {
  const read = (file: string) => readFileSync(new URL(`../samples/${name}/${file}`, import.meta.url), "utf8");
  const spec = JSON.parse(read("spec.json")) as Spec;
  const data: ShellData = { spec, canvas: read("canvas.js"), session: "s", still, fonts: [], palette: "paper-sea", theme: "light" };
  const said: { type: string }[] = [];
  const workers: FakeWorker[] = [];
  const scripts: string[] = [];
  const timers = new Map<number, { f: () => void; ms: number }>();
  const keys: ((e: Happening) => void)[] = [];
  const body = new El("body");
  let n = 0;
  const page = {
    document: {
      documentElement: new El("html"), body, fonts: { add() {} },
      getElementById: () => ({ textContent: JSON.stringify(data) }),
      createElement: (tag: string) => new El(tag, bitmaps), createElementNS: (_: string, tag: string) => new El(tag),
    },
    parent: { postMessage: (message: { type: string }) => void said.push(message) },
    matchMedia: (query: string) => ({ matches: narrow && query.includes("max-width"), addEventListener() {} }), scrollTo() {},
    getComputedStyle: () => ({ getPropertyValue: () => "#000" }),
    addEventListener: (type: string, f: (e: Happening) => void) => void (type === "keydown" && keys.push(f)),
    ResizeObserver: class { observe() {} }, Element: El, devicePixelRatio: 1, requestAnimationFrame() {},
    setTimeout: (f: () => void, ms: number) => (timers.set(++n, { f, ms }), n), clearTimeout: (id: number) => void timers.delete(id),
    Blob: class { constructor(parts: string[]) { scripts.push(parts[0]); } }, URL: { createObjectURL: () => "blob:", revokeObjectURL() {} }, TextEncoder,
    Worker: class extends FakeWorker { constructor() { super(); workers.push(this); } },
    DOMParser: class { parseFromString() { return { getElementsByTagName: () => [], documentElement: { nodeType: 1, localName: "svg", namespaceURI: "http://www.w3.org/2000/svg", attributes: [{ localName: "viewBox", name: "viewBox", namespaceURI: null, value: "0 0 720 480" }], childNodes: [] } }; } },
  };
  vm.runInNewContext(await shell, page);
  const now = () => workers.at(-1)!;
  const reply = (more: object) => now().onmessage!({ data: { seq: now().asked.at(-1)!.seq, ...more } });
  return {
    body, said, scripts, now,
    wake: () => now().onmessage!({ data: { ready: true } }),
    draw: () => reply({ round: now().asked.at(-1)!.round, svg: "<svg/>", bitmap: null }),
    fail: () => reply({ error: "算不出" }),
    /** 等够三秒没回话 */
    late: () => { for (const [id, { f, ms }] of [...timers]) if (ms === 3000) { timers.delete(id); f(); } },
    key: (key: string) => { for (const f of keys) f({ key, target: body, preventDefault() {} }); },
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
