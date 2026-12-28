// 云端预检的声明那一半：照 src-tauri/src/lab/spec.rs 逐项核对 spec.json，规矩变了两边一起改。
import type { Param as Dial, Scalar, Spec as Shell, Step, Values } from "../lab/shell/values.ts";

export type Param = Dial;
export type Range = Extract<Param, { type: "slider" | "stepper" }>;
type Range0 = Pick<Range, "min" | "max" | "step">;
export type Op = "eq" | "approx" | "gt" | "gte" | "lt" | "lte" | "between" | "sum" | "rises" | "falls";
export type Case = {
  op: Op; values: Values; step?: number; round?: number; path?: string; paths: string[];
  value?: Scalar; than?: string; min?: number; max?: number; tol?: number; param?: string; from?: number; to?: number;
};
export type Spec = Omit<Shell, "presets" | "steps" | "seed"> & {
  presets: { label: string; values: Values }[];
  steps: (Step & { marks: string[]; values: Values })[];
  seed: number;
  invariants: { rule: string; cases: Case[] }[];
};

const API = 1;
const REF_CHARS = 300;
const ID_CHARS = 32;
/** 一个数值参数最多分这么多档 */
const NOTCHES = 10_000;
const COMPARE = ["path", "value", "than"];
/** 每种比较自己能写的键 */
const OPS: Record<Op, string[]> = {
  eq: COMPARE, approx: [...COMPARE, "tol"], gt: COMPARE, gte: COMPARE, lt: COMPARE, lte: COMPARE,
  between: ["path", "min", "max"], sum: ["path", "paths", "value", "than", "tol"],
  rises: ["path", "param", "from", "to"], falls: ["path", "param", "from", "to"],
};

export const has = (map: object, key: string) => Object.hasOwn(map, key);
const chars = (text: string) => [...text].length;

// ---- 档 ----

/** 小数位数（照最短写法，`1e-7` 是 7 位） */
function decimals(n: number): number {
  const [digits, power = "0"] = String(n).split("e");
  return Math.max(0, (digits.split(".")[1] ?? "").length - Number(power));
}

export const isRange = (param: Param | undefined): param is Range => param?.type === "slider" || param?.type === "stepper";
export const last = (r: Range0) => Math.round((r.max - r.min) / r.step);
/** 第 `k` 档的值；加 0 把 -0 变成 0 */
export const notchAt = (r: Range0, k: number) => Number((r.min + k * r.step).toFixed(Math.max(decimals(r.min), decimals(r.step)))) + 0;

/** 是哪一档；不在档上是 undefined */
export function notch(r: Range0, n: number): number | undefined {
  const k = (n - r.min) / r.step;
  const near = Math.round(k);
  return Number.isFinite(k) && k > -0.5 && near <= last(r) && Math.abs(k - near) <= 1e-6 ? near + 0 : undefined;
}

/** 从 `from` 档到 `to` 档均匀取最多 `most` 档，两头都在 */
export function spread(from: number, to: number, most: number): number[] {
  const [span, parts] = [to - from, most - 1];
  if (span < parts) return Array.from({ length: span + 1 }, (_, i) => from + i);
  return Array.from({ length: most }, (_, i) => from + Math.floor((span * i) / parts));
}

/** 两头（数）、两边（开关）、每个选项；数另取中间三档 */
export function spots(param: Param): Scalar[] {
  if (isRange(param)) return spread(0, last(param), 5).map((k) => notchAt(param, k));
  return param.type === "toggle" ? [false, true] : param.options.map((o) => o.value);
}

type Accepted = { ok: Scalar } | { bad: string };

export function accept(param: Param, value: unknown): Accepted {
  if (isRange(param)) {
    if (typeof value !== "number") return { bad: "要是一个数" };
    const k = notch(param, value);
    return k === undefined ? { bad: `${value} 不在档上：从 ${param.min} 到 ${param.max}，每档 ${param.step}` } : { ok: notchAt(param, k) };
  }
  if (param.type === "toggle") return typeof value === "boolean" ? { ok: value } : { bad: "要是 true 或 false" };
  if (typeof value !== "string") return { bad: "要是一个选项的 value" };
  return param.options.some((o) => o.value === value) ? { ok: value } : { bad: `没有「${value}」这个选项` };
}

/** `data-set="参数=值"` 里的值，写法是字 */
export function acceptText(param: Param, text: string): Accepted {
  let value: unknown = text;
  if (param.type !== "choice") {
    try {
      value = JSON.parse(text);
    } catch {
      value = null;
    }
  }
  return accept(param, value);
}

// ---- 一组值 ----

export const defaults = (spec: Spec): Values => Object.fromEntries(spec.params.map((p) => [p.id, p.default]));

/** 真交给画布的一组：默认值，盖上给的，停在某一步时再盖上那一步写的 */
export const valuesAt = (spec: Spec, given: Values, step?: number): Values => ({ ...defaults(spec), ...given, ...(step === undefined ? {} : spec.steps[step]?.values) });

// ---- 读 ----

type Json = Record<string, unknown>;
type Node = { at: string; map: Json };

const isObject = (value: unknown): value is Json => typeof value === "object" && value !== null && !Array.isArray(value);
const under = (node: Node, key: string) => (node.at ? `${node.at}.${key}` : key);
/** JSON 里落单的半个代理对：Rust 那头读不进 */
export const broken = (json: string) => /(?<!\\)(?:\\\\)*\\ud[89a-f]/.test(json);

/** 出处的写法归一：`[P12]`、`p12` → `P12`；双链照原样 */
function place(raw: string): string | undefined {
  const text = raw.trim();
  if (text.startsWith("[[")) {
    const links = [...text.matchAll(/\[\[((?:[^[\]|\r\n]|\[[^[\]|\r\n]*\])+)(?:\|([^\]\r\n]*))?\]\]/g)].filter((m) => (m[2] === undefined ? m[1] : m[1].replace(/\\$/, "")).trim());
    return links.length === 1 && text.endsWith("]]") ? text : undefined;
  }
  const found = /^([PpWw])0*([0-9]{1,18})$/.exec((/^\[([^]*)\]$/.exec(text)?.[1] ?? text).trim());
  return found ? found[1].toUpperCase() + found[2] : undefined;
}

class Reader {
  wrong: string[] = [];

  say(at: string, message: string) {
    this.wrong.push(at ? `${at}：${message}` : message);
  }

  node(value: unknown, at: string, keys: string[]): Node | undefined {
    if (!isObject(value)) {
      this.say(at, "要是一个对象");
      return undefined;
    }
    const node = { at, map: value };
    for (const key of Object.keys(value).sort()) if (!keys.includes(key)) this.say(under(node, key), `没有这一项，这里能写：${keys.join("、")}`);
    return node;
  }

  /** 一段字：去掉两头空白，不空、不超过 `most` 字；不行的是空的 */
  text(node: Node, key: string, most: number): string {
    const value = node.map[key];
    const text = typeof value === "string" ? value.trim() : "";
    const bad = !has(node.map, key) ? "没写" : typeof value !== "string" ? "要是一段字" : !text ? "是空的" : chars(text) > most ? `最多 ${most} 字` : "";
    if (bad) this.say(under(node, key), bad);
    return bad ? "" : text;
  }

  maybeText(node: Node, key: string, most: number): string {
    const value = node.map[key];
    return !has(node.map, key) || (typeof value === "string" && !value.trim()) ? "" : this.text(node, key, most);
  }

  number(node: Node, key: string): number | undefined {
    const n = node.map[key];
    if (typeof n === "number" && Math.abs(n) <= 1e12) return n;
    this.say(under(node, key), has(node.map, key) ? "要是一个数" : "没写");
    return undefined;
  }

  maybeNumber(node: Node, key: string): number | undefined {
    return has(node.map, key) ? this.number(node, key) : undefined;
  }

  whole(node: Node, key: string, from: number, to: number): number | undefined {
    const n = node.map[key];
    if (Number.isInteger(n) && (n as number) >= from && (n as number) <= to) return (n as number) + 0;
    this.say(under(node, key), has(node.map, key) ? `要是 ${from} 到 ${to} 的整数` : "没写");
    return undefined;
  }

  maybeWhole(node: Node, key: string, from: number, to: number): number | undefined {
    return has(node.map, key) ? this.whole(node, key, from, to) : undefined;
  }

  /** 一组东西，几个到几个 */
  list(node: Node, key: string, from: number, to: number): [string, unknown][] {
    const at = under(node, key);
    const list = node.map[key];
    if (!has(node.map, key)) {
      if (from > 0) this.say(at, "没写");
      return [];
    }
    if (!Array.isArray(list)) {
      this.say(at, "要是一个数组");
      return [];
    }
    if (list.length < from || list.length > to) this.say(at, `有 ${list.length} 个，要 ${from} 到 ${to} 个`);
    return list.slice(0, to).map((v, i) => [`${at}.${i}`, v]);
  }

  texts(node: Node, key: string, to: number, most: number): string[] {
    return this.list(node, key, 0, to).flatMap(([at, v]) => {
      const text = typeof v === "string" ? v.trim() : "";
      if (text && chars(text) <= most) return [text];
      this.say(at, `要是一段不超过 ${most} 字的字`);
      return [];
    });
  }

  values(node: Node, params: Param[]): Values {
    const at = under(node, "values");
    const out: Values = {};
    if (!has(node.map, "values")) return out;
    const map = node.map.values;
    if (!isObject(map)) {
      this.say(at, "要是一个对象：参数的 id 对着它的值");
      return out;
    }
    for (const key of Object.keys(map).sort()) if (!params.some((p) => p.id === key)) this.say(`${at}.${key}`, "没有这个参数");
    for (const param of params) {
      if (!has(map, param.id)) continue;
      const got = accept(param, map[param.id]);
      if ("ok" in got) out[param.id] = got.ok;
      else this.say(`${at}.${param.id}`, got.bad);
    }
    return out;
  }

  range(node: Node, whole: boolean): (Range0 & { default: number; unit: string }) | undefined {
    const [min, max, step, usual] = ["min", "max", "step", "default"].map((key) => this.number(node, key));
    const unit = this.maybeText(node, "unit", 12);
    if (min === undefined || max === undefined || step === undefined || usual === undefined) return undefined;
    const bad = (at: string, message: string) => {
      this.say(at, message);
      return undefined;
    };
    if (whole && ![min, max, step, usual].every(Number.isInteger)) return bad(node.at, "stepper 只收整数，小数用 slider");
    if (step <= 0 || max <= min) return bad(node.at, "min 要小于 max，step 要大于 0");
    const notches = (max - min) / step;
    if (decimals(step) > 9 || decimals(min) > 9 || notches > NOTCHES || notches < 0.5 || Math.abs(notches - Math.round(notches)) > 1e-6) {
      return bad(under(node, "step"), `max − min 要正好是 step 的整数倍，最多 ${NOTCHES} 档`);
    }
    const range = { min, max, step, default: usual, unit };
    range.max = notchAt(range, last(range));
    if (notchAt(range, 1) <= min) return bad(under(node, "step"), "step 太小，和 min 差得太远");
    const k = notch(range, usual);
    if (k === undefined) return bad(under(node, "default"), `${usual} 不在档上：从 ${min} 到 ${max}，每档 ${step}`);
    range.default = notchAt(range, k);
    return range;
  }

  param(at: string, value: unknown): Param | undefined {
    const type = isObject(value) ? value.type : undefined;
    const own = type === "slider" || type === "stepper" ? ["min", "max", "step", "default", "unit"] : type === "toggle" ? ["default"] : type === "choice" ? ["options", "default"] : undefined;
    if (!own) {
      this.say(`${at}.type`, "要是 slider、stepper、toggle、choice 之一");
      return undefined;
    }
    const node = this.node(value, at, ["id", "label", "type", ...own])!;
    const id = this.text(node, "id", ID_CHARS);
    if (id && !/^[a-z][A-Za-z0-9_]*$/.test(id)) this.say(under(node, "id"), "小写英文字母开头，只用字母、数字、下划线");
    const label = this.text(node, "label", 20);
    if (type === "slider" || type === "stepper") {
      const range = this.range(node, type === "stepper");
      return range && { id, label, type, ...range };
    }
    if (type === "toggle") {
      if (typeof node.map.default === "boolean") return { id, label, type, default: node.map.default };
      this.say(under(node, "default"), "要是 true 或 false");
      return undefined;
    }
    const options: { value: string; label: string }[] = [];
    for (const [where, v] of this.list(node, "options", 2, 8)) {
      const option = this.node(v, where, ["value", "label"]);
      if (!option) continue;
      const [value, label] = [this.text(option, "value", 64), this.text(option, "label", 20)];
      if (value.includes("=")) this.say(under(option, "value"), "不能有等号");
      if (options.some((o) => o.value === value)) this.say(under(option, "value"), "和前面的重复");
      options.push({ value, label });
    }
    const usual = this.text(node, "default", 64);
    if (usual && !options.some((o) => o.value === usual)) this.say(under(node, "default"), "不是哪个选项的 value");
    return { id, label, type: "choice", options, default: usual };
  }

  anchor(at: string, value: unknown) {
    const node = this.node(value, at, ["ref", "attachment", "file", "page", "quote"]);
    if (!node) return;
    this.maybeText(node, "quote", 600);
    if (["ref", "attachment", "file"].filter((key) => has(node.map, key)).length !== 1) return this.say(at, "ref、attachment、file 写一个");
    if (has(node.map, "ref")) {
      if (has(node.map, "page")) this.say(under(node, "page"), "写了 ref 就不用写 page");
      const text = this.text(node, "ref", REF_CHARS);
      if (text && !place(text)) this.say(under(node, "ref"), "写原文段落号 P12、网页段落号 W3，或笔记双链 [[n-20261201-0001]]");
      return;
    }
    this.maybeWhole(node, "attachment", 1, 2 ** 63);
    this.maybeWhole(node, "file", 1, 2 ** 63);
    this.whole(node, "page", 1, 100_000);
  }

  step(at: string, value: unknown, params: Param[]): Spec["steps"][number] | undefined {
    const node = this.node(value, at, ["text", "marks", "values", "hints"]);
    if (!node) return undefined;
    const marks = this.texts(node, "marks", 8, 32);
    for (const mark of marks) if (!/^[A-Za-z][A-Za-z0-9_-]*$/.test(mark)) this.say(under(node, "marks"), `「${mark}」：英文字母开头，只用字母、数字、- _`);
    return { text: this.text(node, "text", 400), marks, values: this.values(node, params), hints: this.texts(node, "hints", 3, 200) };
  }

  path(at: string, text: string): string | undefined {
    if (text && Buffer.byteLength(text) <= 200 && text.split(".").every(Boolean)) return text;
    this.say(at, "写成 a.b.0 这样的路径，-1 是最后一个");
    return undefined;
  }

  case(at: string, value: unknown, { params, kind, steps, rounds }: Pick<Spec, "params" | "kind" | "steps" | "rounds">): Case | undefined {
    const op = (isObject(value) && typeof value.op === "string" ? value.op : "") as Op;
    if (!has(OPS, op)) {
      this.say(`${at}.op`, `要是 ${Object.keys(OPS).join("、")} 之一`);
      return undefined;
    }
    const node = this.node(value, at, ["op", "values", ...(kind === "steps" ? ["step"] : kind === "rounds" ? ["round"] : []), ...OPS[op]])!;
    const out: Case = {
      op, values: this.values(node, params), paths: [],
      step: this.maybeWhole(node, "step", 0, Math.max(0, steps.length - 1)),
      round: this.maybeWhole(node, "round", 0, rounds?.max ?? 0),
    };
    if (op === "sum" && has(node.map, "paths")) {
      if (has(node.map, "path")) this.say(at, "path、paths 写一个");
      out.paths = this.list(node, "paths", 2, 24).flatMap(([where, v]) => this.path(where, typeof v === "string" ? v : "") ?? []);
    } else {
      const text = this.text(node, "path", 200);
      if (text) out.path = this.path(under(node, "path"), text);
    }
    if (op === "between") {
      out.min = this.number(node, "min");
      out.max = this.number(node, "max");
      if (out.min !== undefined && out.max !== undefined && out.min > out.max) this.say(at, "min 大过了 max");
    } else if (op === "rises" || op === "falls") {
      const id = this.text(node, "param", ID_CHARS);
      const range = params.find((p) => p.id === id);
      if (!isRange(range)) {
        if (id) this.say(under(node, "param"), "要是一个 slider 或 stepper 参数的 id");
        return undefined;
      }
      if (has(out.values, id)) this.say(under(node, "values"), `${id} 由宿主从头扫到尾，这里不写`);
      const end = (key: string) => {
        const n = this.maybeNumber(node, key);
        const k = n === undefined ? undefined : notch(range, n);
        if (n !== undefined && k === undefined) this.say(under(node, key), `${n} 不在 ${id} 的档上`);
        return k;
      };
      const [from, to] = [end("from"), end("to")];
      if ((from ?? 0) >= (to ?? last(range))) this.say(at, "from 要小于 to");
      out.param = id;
      out.from = from === undefined ? undefined : notchAt(range, from);
      out.to = to === undefined ? undefined : notchAt(range, to);
    } else {
      if (has(node.map, "value") === has(node.map, "than")) this.say(at, "value（一个值）、than（另一个路径）写一个");
      else if (has(node.map, "than")) {
        const text = this.text(node, "than", 200);
        if (text) out.than = this.path(under(node, "than"), text);
      } else {
        const given = node.map.value;
        out.value = op === "eq" && (typeof given === "boolean" || typeof given === "string") ? given : this.number(node, "value");
      }
      out.tol = this.maybeNumber(node, "tol");
      if (out.tol !== undefined && out.tol < 0) this.say(under(node, "tol"), "不能小于 0");
    }
    // 在被这一步盖住的参数上比，等于没比
    const step = out.step ?? Math.max(0, steps.length - 1);
    const cover = steps[step]?.values ?? {};
    for (const id of [...Object.keys(out.values), ...(out.param ? [out.param] : [])]) {
      if (has(cover, id)) this.say(at, `${id} 在第 ${step + 1} 步被 steps.${step}.values 盖住了，写 step 换一步`);
    }
    return out;
  }

  build(value: unknown): Spec | undefined {
    const node = this.node(value, "", ["api", "id", "title", "kind", "scene", "goal", "intent", "anchor", "params", "presets", "steps", "rounds", "assumptions", "seed", "invariants"]);
    if (!node) return undefined;
    const map = node.map;
    if (map.api !== API) this.say("api", `写 ${API}`);
    const id = this.maybeText(node, "id", 40);
    if (id && !/^[0-9A-HJKMNP-TV-Z]{26}$/.test(id)) this.say("id", "由 Pith 发，新建时不写");
    const title = this.text(node, "title", 60);
    const scene = this.maybeText(node, "scene", 240);
    const goal = this.text(node, "goal", 200);
    const kind = map.kind;
    if (kind !== "tune" && kind !== "steps" && kind !== "rounds") {
      this.say("kind", "要是 tune（调参）、steps（分步）、rounds（推演）之一");
      return undefined;
    }

    // 参数有一个读不出，后面指着它的都会跟着报错：先只报参数这一段
    const before = this.wrong.length;
    const params: Param[] = [];
    for (const [at, v] of this.list(node, "params", 1, 12)) {
      const param = this.param(at, v);
      if (!param) continue;
      if (params.some((p) => p.id === param.id)) this.say(`${at}.id`, "和前面的重复");
      params.push(param);
    }
    if (this.wrong.length > before) return undefined;

    if (!has(map, "intent")) this.say("intent", "没写");
    const intent = has(map, "intent") ? this.node(map.intent, "intent", ["vars", "expect"]) : undefined;
    if (intent) {
      const vars = this.texts(intent, "vars", 12, ID_CHARS);
      if (!vars.length) this.say("intent.vars", "写上核心变量的参数 id");
      for (const name of vars) if (!params.some((p) => p.id === name)) this.say("intent.vars", `没有参数「${name}」`);
      this.text(intent, "expect", 300);
    }

    for (const [at, v] of this.list(node, "anchor", 0, 12)) this.anchor(at, v);
    const presets = this.list(node, "presets", 0, 8).flatMap(([at, v]) => {
      const n = this.node(v, at, ["label", "values"]);
      return n ? [{ label: this.text(n, "label", 20), values: this.values(n, params) }] : [];
    });
    let steps: Spec["steps"] = [];
    if (kind === "steps") steps = this.list(node, "steps", 2, 12).flatMap(([at, v]) => this.step(at, v, params) ?? []);
    else if (has(map, "steps")) this.say("steps", "只有 kind 是 steps 时写");
    let rounds: Spec["rounds"];
    if (kind !== "rounds") {
      if (has(map, "rounds")) this.say("rounds", "只有 kind 是 rounds 时写");
    } else if (!has(map, "rounds")) this.say("rounds", "推演型要写 default（一次跑几轮）、max（最多几轮）");
    else {
      const n = this.node(map.rounds, "rounds", ["default", "max"]);
      const max = n && this.whole(n, "max", 1, 500);
      const usual = n && this.whole(n, "default", 1, max ?? 500);
      if (max !== undefined && usual !== undefined) rounds = { default: usual, max };
    }

    const anchors = Array.isArray(map.anchor) ? map.anchor.length : 0;
    const assumptions = this.list(node, "assumptions", 1, 16).flatMap(([at, v]): Spec["assumptions"] => {
      const n = this.node(v, at, ["from", "text", "anchor"]);
      if (!n) return [];
      const from = n.map.from;
      if (from !== "source" && from !== "simplified") {
        this.say(under(n, "from"), "要是 source（原文有依据）或 simplified（简化）");
        return [];
      }
      const text = this.text(n, "text", 300);
      if (from === "simplified" && !has(n.map, "anchor")) return [{ from, text }];
      if (!anchors) {
        this.say(at, "没有出处（anchor），只能写 simplified");
        return [];
      }
      return [{ from, text, anchor: this.whole(n, "anchor", 1, anchors) }];
    });
    const seed = has(map, "seed") ? (this.whole(node, "seed", 0, 2 ** 32 - 1) ?? 0) : 1;
    const invariants = this.list(node, "invariants", 3, 5).flatMap(([at, v]) => {
      const n = this.node(v, at, ["rule", "cases"]);
      if (!n) return [];
      const rule = this.text(n, "rule", 200);
      return [{ rule, cases: this.list(n, "cases", 1, 8).flatMap(([where, c]) => this.case(where, c, { params, kind, steps, rounds }) ?? []) }];
    });
    // 新写的必有（mod.rs 写入时查；以前的可以没有）
    if (!scene && !this.wrong.some((w) => w.startsWith("scene："))) this.say("", "scene 没写：两三句说清谁、在哪、碰到什么事，没学过的人也看得懂");
    return { api: API, id, title, kind, scene, goal, params, presets, steps, rounds, assumptions, seed, invariants };
  }
}

/** 读一份 `spec.json`；不合规交回每一处 */
export function parseSpec(text: string): Spec | string[] {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch (e) {
    const line = /line (\d+)/.exec(String(e))?.[1];
    return [`不是合规的 JSON${line ? `（第 ${line} 行）` : ""}`];
  }
  if (broken(JSON.stringify(value))) return ["不是合规的 JSON：有半个字符"];
  const reader = new Reader();
  const spec = reader.build(value);
  return spec && !reader.wrong.length ? spec : reader.wrong;
}

/** 自相矛盾、但不挡的：预设重名、预设和默认一样 */
export function specNotices(spec: Spec): string[] {
  const usual = JSON.stringify(defaults(spec));
  return spec.presets.flatMap((preset, i) => [
    ...(spec.presets.slice(0, i).some((p) => p.label === preset.label) ? [`预设「${preset.label}」重名`] : []),
    ...(JSON.stringify(valuesAt(spec, preset.values)) === usual ? [`预设「${preset.label}」和默认值一样`] : []),
  ]);
}
