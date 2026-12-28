// 云端预检的子进程（labCheck.ts 起的）：照 src-tauri/src/lab/child.rs，把代码在空的 V8 上下文里跑两遍，逐行说看到了什么。
// 另开进程是因为死循环、疯长、没人接的 Promise 都会带倒跑它的那个。`node:vm` 不是沙箱，只拿来跑自己写的样例。
import { createHash } from "node:crypto";
import { readFileSync, writeSync } from "node:fs";
import vm from "node:vm";
import { Worker } from "node:worker_threads";
import { clean, type Clean } from "../lab/shell/svg.ts";
import table from "../lab/svg.json" with { type: "json" };
import { broken } from "./labCheckSpec.ts";
import { parseXml } from "./xml.ts";

export type Look = { round: number; wants: string[] };
export type Shot = { values: string; step: number; looks: Look[] };
/** `extra`：预检另加的用例，原生的都跑完再跑，只跑一遍 */
export type Job = { canvas: string; seed: number; rounds: boolean; shots: Shot[]; extra: Shot[] };
export type Wrong = { line: number; message: string };
export type Found =
  | { is: "num"; value: number } | { is: "bool"; value: boolean } | { is: "text"; value: string } | { is: "null"; value: null }
  /** 一组数：合计、几个 */
  | { is: "numbers"; value: number; count: number }
  | { is: "other" | "missing"; value: string };
export type Seen = {
  round: number; picture: string; marks: string[]; sets: [string, string][]; drags: string[]; found: Record<string, Found>;
  /** 预检另加的：字、属性里的 NaN 这些 */
  odd: string[];
};
/** 用例的号：原生的在前，另加的接着数 */
export type Said =
  | { start: number | null } | { done: number; seen: Seen[]; wrong: Wrong[] } | { broken: Wrong[] }
  | { cut: string } | { native: true } | { end: true };

/** 一个用例最多跑多久、一段（原生的、另加的各一段）最多跑多久，毫秒 */
const CASE = 3000;
export const ALL = 25_000;
const MEMORY = 600;
/** 拿来比的文字最长多少字节 */
const TEXT = 8 * 1024;
const RUNNER = readFileSync(new URL("../lab/runner.js", import.meta.url), "utf8");

class Cut extends Error {}
class Thrown extends Error {
  line: number;
  constructor(message: string, line = 0) {
    super(message);
    this.line = line;
  }
}

const sha = (...parts: string[]) => parts.reduce((h, part) => h.update(part).update("\0"), createHash("sha256")).digest("hex").slice(0, 24);

let phase = 0;
let begun = 0;

/** 都在上下文里求值，`vm` 的 timeout 才拦得住 */
function evaluate(ctx: vm.Context, script: string, filename: string): string {
  const now = performance.now();
  if (now - phase > ALL) throw new Cut(`全部用例 ${ALL / 1000} 秒没跑完，算得太慢`);
  try {
    return String(vm.runInContext(script, ctx, { filename, timeout: Math.max(1, Math.ceil(CASE - (now - begun))) }));
  } catch (e) {
    const error = e as { code?: unknown; stack?: unknown } | null | undefined;
    if (error?.code === "ERR_SCRIPT_EXECUTION_TIMEOUT") throw new Cut(`跑了 ${CASE / 1000} 秒还没完，多半是死循环`);
    let message = "抛了一个读不出的错";
    try {
      message = String(e);
    } catch {
      // 自己也读不出
    }
    throw new Thrown(message, Number(/canvas\.js:(\d+)/.exec(String(error?.stack ?? ""))?.[1] ?? 0));
  }
}

type Call = (method: string, ...args: string[]) => string;

/** 载好代码的一个新上下文 */
function load(job: Job): Call {
  // 要真的全局对象：假的那种，顶层的函数声明会被运行器删掉
  const ctx = vm.createContext(vm.constants.DONT_CONTEXTIFY, { microtaskMode: "afterEvaluate" });
  // 顶层的 const 不挂在 globalThis 上，画布的代码看不见多了东西
  evaluate(ctx, `const __pith_lab = (${RUNNER}\n);`, "runner.js");
  // 照着往真画布上画的那条路走一遍，只收写了什么字
  evaluate(ctx, `const __pith_words = ((lab, Proxy, stringify) => (state, view) => {
    const words = [];
    const write = (text) => { words[words.length] = text; };
    lab.paint(new Proxy({}, { get: (_, key) => (key === "fillText" || key === "strokeText" ? write : () => {}), set: () => true }), state, view);
    return stringify(words);
  })(__pith_lab, Proxy, JSON.stringify);`, "runner.js");
  const call: Call = (method, ...args) =>
    evaluate(ctx, `${method === "words" ? "__pith_words" : `__pith_lab.${method}`}(${args.map((a) => JSON.stringify(a)).join(",")})`, "call");
  call("setup", JSON.stringify({ seed: job.seed, rounds: job.rounds }));
  evaluate(ctx, job.canvas, "canvas.js");
  const missing = JSON.parse(evaluate(ctx, "__pith_lab.bind((0, " + evaluate(ctx, "__pith_lab.picker", "call") + "))", "picker")) as string[];
  const lacks = (job.rounds ? ["init", "step", "draw"] : ["compute", "draw"]).filter((name) => missing.includes(name));
  if (lacks.length) throw lacks.map((name) => ({ line: 0, message: `顶层没有函数 ${name}` }));
  return call;
}

/** 照 `a.b.0` 取一个值，`-1` 是数组最后一个 */
export function find(state: unknown, path: string): Found {
  let at = state;
  let walked = "state";
  for (const part of path.split(".")) {
    let next: unknown;
    if (Array.isArray(at)) {
      const i = /^[+-]?\d+$/.test(part) ? Number(part) : NaN;
      next = at[i < 0 ? i + at.length : i];
    } else if (at !== null && typeof at === "object" && Object.hasOwn(at, part)) next = (at as Record<string, unknown>)[part];
    if (next === undefined) {
      const has = Array.isArray(at) ? `是 ${at.length} 个的数组` : at !== null && typeof at === "object" ? `下有 ${Object.keys(at).sort().slice(0, 12).join("、")}` : "下面没有东西";
      return { is: "missing", value: `没有这一项（${walked} ${has}）` };
    }
    walked = walked === "state" ? part : `${walked}.${part}`;
    at = next;
  }
  if (typeof at === "number") return { is: "num", value: at };
  if (typeof at === "boolean") return { is: "bool", value: at };
  if (typeof at === "string") return Buffer.byteLength(at) > TEXT ? { is: "other", value: `超过 ${TEXT / 1024} KB 的文字` } : { is: "text", value: at };
  if (at === null) return { is: "null", value: null };
  if (!Array.isArray(at)) return { is: "other", value: "对象" };
  if (!at.every((n) => typeof n === "number")) return { is: "other", value: "数组，里面不全是数" };
  const total = at.reduce((a, b) => a + b, 0);
  return Number.isFinite(total) ? { is: "numbers", value: total, count: at.length } : { is: "other", value: "一组数，合计大得算不出" };
}

/** 白名单；`clean` 比 svg.rs 少的补在这里：字节数、声明、拖动的两头 */
function frame(svg: string): Clean {
  if (Buffer.byteLength(svg) > table.limits.chars) throw new Error(`SVG 超过 ${table.limits.chars / 1024} KB`);
  let root;
  try {
    root = parseXml(svg);
  } catch (e) {
    throw new Error(`SVG 不是合规的 XML：${(e as Error).message}`);
  }
  const out = clean(root);
  for (const [, key, value] of attrs(out)) {
    if (key !== "data-drag") continue;
    const [, , from, to] = value.split(" ");
    if (Number(from) === Number(to)) throw new Error(`data-drag="${value}" 的起点和终点一样`);
  }
  return out;
}

/** 每个属性：元素、名字、值 */
function* attrs(node: Clean): Generator<[string, string, string]> {
  for (const [key, value] of node.attrs) yield [node.name, key, value];
  for (const kid of node.kids) if (typeof kid !== "string") yield* attrs(kid);
}

const ODD = /NaN|Infinity|undefined/;

function* oddWords(at: Clean): Generator<string> {
  for (const [key, value] of at.attrs) if (ODD.test(value)) yield `<${at.name}> 的 ${key} 里有 ${ODD.exec(value)}`;
  for (const kid of at.kids) {
    if (typeof kid !== "string") yield* oddWords(kid);
    else if (ODD.test(kid)) yield `画出来的字里有 ${ODD.exec(kid)}：「${kid.trim().slice(0, 40)}」`;
  }
}

/** `state` 里的数运行器已经核过，这里看字 */
function* oddState(value: unknown, path: string): Generator<string> {
  if (typeof value === "string" && ODD.test(value)) yield `${path} 里有 ${ODD.exec(value)}`;
  else if (value !== null && typeof value === "object") for (const [key, inner] of Object.entries(value)) yield* oddState(inner, `${path}.${key}`);
}

function shoot(call: Call, shot: Shot) {
  const [seen, trail, wrong]: [Seen[], string[], Wrong[]] = [[], [], []];
  const fail = (e: unknown, more = "") => {
    if (e instanceof Cut) throw e;
    wrong.push({ line: e instanceof Thrown ? e.line : 0, message: (e as Error).message + more });
  };
  let state = "";
  let walked = "";
  let round = 0;
  try {
    state = call("begin", shot.values, String(shot.step));
    walked = sha(state);
    for (const look of shot.looks) {
      while (round < look.round) {
        round++;
        state = call("advance", state, shot.values, String(round));
        walked = sha(walked, state);
      }
      // 和 check.rs 的 `view` 一样
      const view = JSON.stringify({ width: 720, height: 480, step: shot.step, round });
      const json = broken(state) ? null : JSON.parse(state);
      const now: Seen = { round, picture: "", marks: [], sets: [], drags: [], found: {}, odd: [...oddState(json, "state")] };
      try {
        const svg = Buffer.from(call("draw", state, view)).toString();
        const under = call("rehearse", state, view);
        now.picture = sha(svg, under);
        const read = frame(svg);
        for (const [, key, value] of attrs(read)) {
          if (key === "data-mark") now.marks.push(...value.split(" "));
          if (key === "data-drag") now.drags.push(value.split(" ")[0]);
          if (key === "data-set") now.sets.push(value.split("=") as [string, string]);
        }
        now.odd.push(...oddWords(read));
        for (const word of under ? (JSON.parse(call("words", state, view)) as string[]) : []) if (ODD.test(word)) now.odd.push(`paint 写的字里有 ${ODD.exec(word)}：「${word.slice(0, 40)}」`);
      } catch (e) {
        fail(e);
      }
      now.odd = [...new Set(now.odd)].slice(0, 8);
      now.drags = [...new Set(now.drags)];
      now.sets = [...new Map(now.sets.map((set) => [set.join("="), set])).values()];
      now.found = Object.fromEntries(look.wants.map((path) => [path, find(json, path)]));
      seen.push(now);
      trail.push(walked);
    }
  } catch (e) {
    fail(e, round ? `，第 ${round} 轮` : "");
  }
  return { seen, trail, wrong };
}

const say = (said: Said) => {
  const text = Buffer.from(`${JSON.stringify(said)}\n`);
  for (let at = 0; at < text.length; ) at += writeSync(1, text, at);
};

/** 跑两遍：第二遍换一个新上下文、倒着跑。藏着上一次的东西、看先后的，两遍就对不上 */
function work(job: Job) {
  const start = (which: number | null) => {
    begun = performance.now();
    say({ start: which });
  };
  phase = performance.now();
  start(null);
  const first = load(job);
  const before = job.shots.map((shot, i) => {
    start(i);
    const { seen, trail, wrong } = shoot(first, shot);
    say({ done: i, seen, wrong });
    return wrong.length ? null : { trail: trail.join(), pictures: seen.map((s) => s.picture).join() };
  });
  start(null);
  const second = load(job);
  for (let i = job.shots.length - 1; i >= 0; i--) {
    const was = before[i];
    if (!was) continue;
    start(i);
    const again = shoot(second, job.shots[i]);
    const what = again.trail.join() !== was.trail ? "算的结果" : again.seen.map((s) => s.picture).join() !== was.pictures ? "画面" : "";
    if (what) say({ done: i, seen: [], wrong: [{ line: 0, message: `同一组参数两次${what}不一样：函数外面留着会变的东西，每次都要从参数和 state 重新算` }] });
  }
  say({ native: true });
  if (job.extra.length) {
    phase = performance.now();
    start(null);
    const third = load(job);
    job.extra.forEach((shot, i) => {
      const at = job.shots.length + i;
      start(at);
      const { seen, wrong } = shoot(third, shot);
      say({ done: at, seen, wrong });
    });
  }
  say({ end: true });
}

if (process.argv[2] === "--lab-check") {
  // 异步函数里抛的，原生那边也没人听
  process.on("unhandledRejection", () => {});
  // 死循环里主线程腾不出手，另一条线程盯着内存
  new Worker(`setInterval(() => { if (process.memoryUsage.rss() > ${MEMORY} * 1024 * 1024) { require("node:fs").writeSync(1, ${JSON.stringify(`${JSON.stringify({ cut: `内存超过 ${MEMORY} MB` })}\n`)}); process.kill(process.pid, "SIGKILL"); } }, 50)`, { eval: true });
  try {
    work(JSON.parse(readFileSync(0, "utf8")) as Job);
  } catch (e) {
    if (e instanceof Cut) say({ cut: e.message });
    else if (Array.isArray(e)) say({ broken: e as Wrong[] });
    else if (e instanceof Thrown) say({ broken: [{ line: e.line, message: e.message }] });
    else throw e;
  }
  process.exit(0);
}
