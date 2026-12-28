// 小实验样例的云端预检：原生检查器（src-tauri/src/lab）要 macOS 的 JavaScriptCore，云端跑不了，这里在 Node 里照同样的规矩判一遍。
// 正本是 Rust 那份（check.rs、spec.rs、child.rs），规矩变了这里跟着改；过了也只是候选，回 Mac 还要过原生的。
// 分工和那边一样：labCheckSpec.ts 核声明，labCheckChild.ts 在子进程里跑代码，这里排用例、判。
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import type { Values } from "../lab/shell/values.ts";
import { ALL, type Found, type Job, type Said, type Seen, type Shot, type Wrong } from "./labCheckChild.ts";
import { acceptText, has, isRange, last, notch, notchAt, parseSpec, specNotices, spots, spread, valuesAt, type Case, type Spec } from "./labCheckSpec.ts";

export type Problem = {
  /** `spec.json`、`canvas.js`，「没列」那条是空的 */
  file: string;
  /** 第几行，不知道是 0 */
  line: number;
  message: string;
  /** `native` 照原生检查器，`extra` 是预检另加的 */
  rule: "native" | "extra";
};
/** `problems` 空就是过了；`notices` 不挡；`runs` 是一共跑了几个用例（两遍都算） */
export type Report = { problems: Problem[]; notices: string[]; runs: number };

const SPEC_BYTES = 64 * 1024;
const CANVAS_BYTES = 128 * 1024;
/** 推演型全部用例合起来最多跑几轮 */
const TURNS = 30_000;
/** 一次最多列几处 */
const MOST = 30;
/** `approx`、`sum` 没写 `tol` 时 */
const TOL = 1e-6;

const onSpec = (message: string): Problem => ({ file: "spec.json", line: 0, message, rule: "native" });
const onCanvas = (message: string, line = 0, rule: Problem["rule"] = "native"): Problem => ({ file: "canvas.js", line, message, rule });

// ---- 排用例 ----

/** 第几个用例、第几轮 */
type Place = [number, number];

class Plan {
  shots: Shot[] = [];
  /** 每个用例是为了什么跑的（第一个理由，报错时说） */
  why: string[] = [];
  index = new Map<string, number>();

  /** 要看这组参数、这一步、这一轮；一样的并成一个 */
  look(spec: Spec, given: Values, step: number | undefined, round: number, wants: string[], why: string): Place {
    const values = JSON.stringify(valuesAt(spec, given, step));
    const key = `${step ?? 0} ${values}`;
    let at = this.index.get(key);
    if (at === undefined) {
      at = this.shots.push({ values, step: step ?? 0, looks: [] }) - 1;
      this.why.push(why);
      this.index.set(key, at);
    }
    const { looks } = this.shots[at];
    let look = looks.find((l) => l.round === round);
    if (!look) {
      looks.push((look = { round, wants: [] }));
      looks.sort((a, b) => a.round - b.round);
    }
    for (const want of wants) if (!look.wants.includes(want)) look.wants.push(want);
    return [at, round];
  }

  has(spec: Spec, given: Values, step: number | undefined, round: number): boolean {
    const at = this.index.get(`${step ?? 0} ${JSON.stringify(valuesAt(spec, given, step))}`);
    return at !== undefined && this.shots[at].looks.some((l) => l.round === round);
  }
}

const sayValues = (values: Values) => Object.entries(values).map(([k, v]) => `${k}=${v}`).join("、") || "默认值";

type Layout = {
  plan: Plan;
  steps: Place[];
  /** 一个参数各个取值画出来的，同一步里比 */
  trials: { param: string; groups: Place[][] }[];
  /** 一个底线用例要看的几处；扫一个参数的有好几处 */
  judged: { at: string; rule: string; case: Case; looks: Place[] }[];
};

function layout(spec: Spec): Layout {
  const plan = new Plan();
  const final = spec.kind === "steps" ? spec.steps.length - 1 : undefined;
  const usual = spec.rounds?.default ?? 0;
  const steps = spec.steps.map((_, i) => plan.look(spec, {}, i, 0, [], `第 ${i + 1} 步`));
  if (!steps.length) plan.look(spec, {}, undefined, usual, [], "默认值");
  if (spec.rounds) for (const round of [0, spec.rounds.max]) plan.look(spec, {}, undefined, round, [], "默认值");
  for (const preset of spec.presets) plan.look(spec, preset.values, final, usual, [], `预设「${preset.label}」`);

  const trials = spec.params.map((param) => {
    // 分步型：在没盖住它的各步里都试，参数多时只挑几步
    let places: (number | undefined)[] = [undefined];
    if (spec.kind === "steps") {
      const open = spec.steps.flatMap((step, i) => (has(step.values, param.id) ? [] : [i]));
      places = open.length ? spread(0, open.length - 1, Math.max(2, Math.floor(60 / spec.params.length))).map((k) => open[k]) : [];
    }
    return {
      param: param.id,
      groups: places.map((place) => spots(param).map((spot) => {
        const values = { [param.id]: spot };
        return plan.look(spec, values, place, usual, [], sayValues(values));
      })),
    };
  });

  const judged = spec.invariants.flatMap(({ rule, cases }, i) => cases.map((c, j) => {
    const range = spec.params.find((p) => p.id === c.param);
    let sets = [c.values];
    if (isRange(range)) {
      const end = (n: number | undefined, or: number) => (n === undefined ? undefined : notch(range, n)) ?? or;
      sets = spread(end(c.from, 0), end(c.to, last(range)), 9).map((k) => ({ ...c.values, [range.id]: notchAt(range, k) }));
    }
    const wants = [c.path, ...c.paths, c.than].filter((p) => p !== undefined);
    return { at: `invariants.${i}.cases.${j}`, rule, case: c, looks: sets.map((values) => plan.look(spec, values, c.step ?? final, c.round ?? usual, wants, sayValues(values))) };
  }));
  return { plan, steps, trials, judged };
}

/** 预检另加的：每个数值参数推到两头，没盖住它的每一步、默认轮和最后一轮都看；原生已经看过的不重跑 */
function extremes(spec: Spec, native: Plan): Plan {
  const plan = new Plan();
  const places: [number | undefined, number, string][] = spec.rounds
    ? [...new Set([spec.rounds.default, spec.rounds.max])].map((round) => [undefined, round, `，到第 ${spec.rounds!.max} 轮`])
    : spec.kind === "steps" ? spec.steps.map((_, i) => [i, 0, `，第 ${i + 1} 步`]) : [[undefined, 0, ""]];
  for (const param of spec.params.filter(isRange)) {
    for (const value of [param.min, param.max]) {
      for (const [step, round, where] of places) {
        const given = { [param.id]: value };
        if (step !== undefined && has(spec.steps[step].values, param.id)) continue;
        if (!native.has(spec, given, step, round)) plan.look(spec, given, step, round, [], sayValues(given) + where);
      }
    }
  }
  return plan;
}

// ---- 判 ----

function sayFound(found: Found): string {
  switch (found.is) {
    case "text": return [...found.value].length > 80 ? `是「${[...found.value].slice(0, 80).join("")}…」` : `是「${found.value}」`;
    case "numbers": return `是 ${found.count} 个数的数组`;
    case "other": return `是${found.value}`;
    case "missing": return found.value;
    default: return `是 ${found.value}`;
  }
}

/** 不成立的抛这个 */
class Failed extends Error {}

function num(seen: Seen, path: string): number {
  const found = seen.found[path];
  if (found.is !== "num") throw new Failed(`${path} ${sayFound(found)}，要是一个数`);
  return found.value;
}

const COMPARE: Partial<Record<Case["op"], [(a: number, b: number) => boolean, string]>> = {
  gt: [(a, b) => a > b, "大于"], gte: [(a, b) => a >= b, "不小于"], lt: [(a, b) => a < b, "小于"], lte: [(a, b) => a <= b, "不大于"],
};

/** 一个用例成不成立，不成立就抛怎么回事 */
function judge(c: Case, seen: Seen[]): void {
  const [first] = seen;
  const path = c.path ?? "";
  const { op } = c;
  // 右边：写死的值，或另一个路径
  const right = (): [number, string] => {
    if (c.than === undefined) return [c.value as number, String(c.value)];
    const n = num(first, c.than);
    return [n, `${c.than}（${n}）`];
  };
  if (op === "eq") {
    const left = first.found[path];
    if (left.is === "missing") throw new Failed(sayFound(left));
    const kind = { number: "num", boolean: "bool", string: "text" } as const;
    const want = c.than === undefined ? ({ is: kind[typeof c.value as keyof typeof kind], value: c.value } as Found) : first.found[c.than];
    if (!["num", "bool", "text", "null"].includes(want.is)) throw new Failed(`${c.than} ${sayFound(want)}，没法比`);
    if (left.is === want.is && left.value === want.value) return;
    const loose = left.is === "num" && want.is === "num" && Math.abs(left.value - want.value) <= 1e-6;
    throw new Failed(`${path} ${sayFound(left)}，要等于的那个${sayFound(want)}${loose ? "，只差在浮点尾数，用 approx" : ""}`);
  }
  if (op === "approx") {
    const [left, [n, shown], tol] = [num(first, path), right(), c.tol ?? TOL];
    if (!(Math.abs(left - n) <= tol)) throw new Failed(`${path} 是 ${left}，要约等于 ${shown}，容差 ${tol}`);
  } else if (op === "between") {
    const n = num(first, path);
    if (!(n >= c.min! && n <= c.max!)) throw new Failed(`${path} 是 ${n}，要在 ${c.min} 到 ${c.max} 之间`);
  } else if (op === "sum") {
    let total = 0;
    if (c.paths.length) for (const p of c.paths) total += num(first, p);
    else {
      const found = first.found[path];
      if (found.is !== "numbers") throw new Failed(`${path} ${sayFound(found)}，要是一组数`);
      total = found.value;
    }
    const [[n, want], tol] = [right(), c.tol ?? TOL];
    if (!(Math.abs(total - n) <= tol)) throw new Failed(`${c.paths.length ? c.paths.join(" + ") : path} 合计 ${total}，要约等于 ${want}，容差 ${tol}`);
  } else if (op === "rises" || op === "falls") {
    const values = seen.map((s) => num(s, path));
    const [sign, word] = op === "rises" ? [1, "升"] : [-1, "降"];
    // 相邻两个比，差得比浮点尾数还小的算一样
    const gain = (a: number, b: number) => (Math.abs(b - a) <= 1e-12 * Math.max(Math.abs(a), Math.abs(b), 1) ? 0 : (b - a) * sign);
    const shown = values.map((v) => Number(v.toFixed(6))).join("、");
    if (values.some((v, i) => i > 0 && gain(values[i - 1], v) < 0)) throw new Failed(`${c.param} 增大时 ${path} 没有一路${word}：${shown}`);
    if (gain(values[0], values.at(-1)!) <= 0) throw new Failed(`${c.param} 从头到尾 ${path} 没有变：${shown}`);
  } else {
    const [good, word] = COMPARE[op]!;
    const [left, [n, shown]] = [num(first, path), right()];
    if (!good(left, n)) throw new Failed(`${path} 是 ${left}，要${word} ${shown}`);
  }
}

/** 同样的问题并成一条，说在哪几处；列满了的只数个数 */
class Pile {
  list = new Map<string, { problem: Problem; place: string; n: number }>();
  more = 0;

  add(problem: Problem, place: string) {
    const key = `${problem.line} ${problem.message}`;
    const same = this.list.get(key);
    if (same) same.n++;
    else if (this.list.size < MOST) this.list.set(key, { problem, place, n: 1 });
    else this.more++;
  }

  pour(problems: Problem[]): number {
    for (const { problem, place, n } of this.list.values()) problems.push({ ...problem, message: problem.message + (!place ? "" : n === 1 ? `（${place}）` : `（${place} 等 ${n} 处）`) });
    return this.more;
  }
}

type Seens = (Seen[] | undefined)[];

/** 全跑完以后：底线、步骤的标记、画布里的交互、参数有没有用。交回还有几处没列 */
function verdict(spec: Spec, { plan, steps, trials, judged }: Layout, seens: Seens, problems: Problem[], notices: string[]): number {
  const at = ([shot, round]: Place) => seens[shot]?.find((s) => s.round === round);
  for (const { at: where, rule, case: c, looks } of judged) {
    const seen = looks.map(at);
    // 没跑成的已经报过了
    if (!seen.every((s) => s !== undefined)) continue;
    try {
      judge(c, seen);
    } catch (e) {
      if (!(e instanceof Failed)) throw e;
      const place = c.round !== undefined ? `，第 ${c.round} 轮` : c.step !== undefined ? `，第 ${c.step + 1} 步` : "";
      problems.push(onSpec(`${where}「${rule}」不成立（${sayValues(c.values)}${place}）：${e.message}`));
    }
  }
  steps.forEach((look, i) => {
    const seen = at(look);
    if (seen) for (const mark of spec.steps[i].marks) if (!seen.marks.includes(mark)) problems.push(onSpec(`steps.${i}.marks：这一步的画面里没有 data-mark="${mark}"`));
  });
  const pile = new Pile();
  seens.forEach((list, i) => list?.forEach((seen) => {
    for (const [id, value] of seen.sets) {
      const param = spec.params.find((p) => p.id === id);
      const got = param ? acceptText(param, value) : { bad: "没有这个参数" };
      if ("bad" in got) pile.add(onCanvas(`data-set="${id}=${value}"：${got.bad}`), plan.why[i]);
    }
    for (const id of seen.drags) if (!isRange(spec.params.find((p) => p.id === id))) pile.add(onCanvas(`data-drag 的「${id}」不是 slider 或 stepper 参数`), plan.why[i]);
  }));
  const more = pile.pour(problems);

  const covered = trials.filter((t) => !t.groups.length).map((t) => t.param);
  const still: string[] = [];
  for (const { param, groups } of trials) {
    const pictures = groups.map((group) => group.map((look) => at(look)?.picture));
    if (pictures.flat().includes(undefined)) return more;
    if (groups.length && pictures.every((group) => group.every((p) => p === group[0]))) still.push(param);
  }
  if (still.length + covered.length === spec.params.length) problems.push(onCanvas("调哪个参数画面都不变：实验要有和参数联动的东西"));
  else {
    notices.push(...covered.map((p) => `参数 ${p} 每一步都被盖住，调它没有用`));
    notices.push(...still.map((p) => `试过的几个取值里，参数 ${p} 没有改变画面`));
  }
  return more;
}

// ---- 跑 ----

const CHILD = fileURLToPath(new URL("./labCheckChild.ts", import.meta.url));

function run(job: Job) {
  const { NODE_OPTIONS: _, ...env } = process.env;
  const kid = spawnSync(process.execPath, ["--max-old-space-size=600", CHILD, "--lab-check"], {
    input: JSON.stringify(job), encoding: "utf8", env, timeout: ALL * 2 + 10_000, killSignal: "SIGKILL", maxBuffer: 256 * 1024 * 1024,
  });
  const seens: Seens = [];
  const wrong: { shot: number | null; wrong: Wrong }[] = [];
  let [at, runs, native, ended, cut]: [number | null | undefined, number, boolean, boolean, string] = [undefined, 0, false, false, ""];
  for (const line of kid.stdout.split("\n").slice(0, -1)) {
    const said = JSON.parse(line) as Said;
    if ("start" in said) {
      at = said.start;
      if (at !== null) runs++;
    } else if ("done" in said) {
      // 第二遍只报和第一遍不一样的地方
      if (!said.wrong.length && said.seen.length) seens[said.done] = said.seen;
      for (const w of said.wrong) wrong.push({ shot: said.done, wrong: w });
    } else if ("broken" in said) {
      for (const w of said.broken) wrong.push({ shot: null, wrong: w });
      ended = true;
    } else if ("native" in said) native = true;
    else if ("cut" in said) cut = said.cut;
    else ended = true;
  }
  if (at === undefined) throw new Error(`预检的子进程没起来：${kid.error?.message ?? kid.stderr}`);
  if (!cut && !ended) cut = "检查的进程崩了";
  return { seens, wrong, native, cut: cut ? { why: cut, at } : undefined, runs };
}

/** 把一份实验从头查一遍 */
export function checkLab(specText: string, canvas: string): Report {
  const early: Problem[] = [];
  if (Buffer.byteLength(canvas) > CANVAS_BYTES || canvas.includes("\0")) early.push(onCanvas(`要是不超过 ${CANVAS_BYTES / 1024} KB 的文字`));
  if (Buffer.byteLength(specText) > SPEC_BYTES) early.push(onSpec(`超过 ${SPEC_BYTES / 1024} KB`));
  const spec = parseSpec(specText);
  if (Array.isArray(spec)) early.push(...spec.map(onSpec));
  if (early.length || Array.isArray(spec)) return { problems: early, notices: [], runs: 0 };

  const plans = layout(spec);
  const { shots, why } = plans.plan;
  const turns = shots.reduce((sum, shot) => sum + shot.looks.at(-1)!.round, 0);
  if (turns > TURNS) return { problems: [onSpec(`全部用例合起来要推 ${turns} 轮，最多 ${TURNS}：把 rounds 调小，或者少写几个扫参数的用例`)], notices: [], runs: 0 };
  const extra = extremes(spec, plans.plan);
  const places = [...why, ...extra.why];
  const ran = run({ canvas, seed: spec.seed, rounds: spec.kind === "rounds", shots, extra: extra.shots });

  const problems: Problem[] = [];
  const notices = specNotices(spec);
  const isExtra = (shot: number | null) => shot !== null && shot >= shots.length;
  const pile = new Pile();
  const said = new Set<string>();
  for (const { shot, wrong } of ran.wrong) {
    if (isExtra(shot)) continue;
    said.add(`${wrong.line} ${wrong.message}`);
    pile.add(onCanvas(wrong.message, wrong.line), shot === null ? "" : why[shot]);
  }
  let more = pile.pour(problems);
  if (ran.cut && !ran.native) problems.push(onCanvas(`${ran.cut.why}（${ran.cut.at === null ? "载入 canvas.js 时" : `停在：${places[ran.cut.at]}`}）`));
  // 代码载不进来的不用再判
  else if (ran.native && ran.seens.slice(0, shots.length).some(Boolean)) more += verdict(spec, plans, ran.seens.slice(0, shots.length), problems, notices);
  more += Math.max(0, problems.length - MOST);
  problems.splice(MOST);
  if (more > 0) problems.push({ file: "", line: 0, message: `还有 ${more} 处没列`, rule: "native" });

  // 预检另加的，单独一摞
  const mine = new Pile();
  for (const { shot, wrong } of ran.wrong) {
    // 原生那几条已经说过的不重说
    if (isExtra(shot) && !said.has(`${wrong.line} ${wrong.message}`)) mine.add(onCanvas(wrong.message, wrong.line, "extra"), places[shot!]);
  }
  ran.seens.forEach((list, i) => list?.forEach((seen) => {
    for (const odd of seen.odd) mine.add(onCanvas(odd, 0, "extra"), places[i]);
  }));
  const left = mine.pour(problems);
  if (left) problems.push({ file: "", line: 0, message: `还有 ${left} 处没列`, rule: "extra" });
  if (ran.cut && ran.native) problems.push(onCanvas(`${ran.cut.why}（${ran.cut.at === null ? "载入 canvas.js 时" : `停在：${places[ran.cut.at]}`}）`, 0, "extra"));
  return { problems, notices, runs: ran.runs };
}
