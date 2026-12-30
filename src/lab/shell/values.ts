// 参数的取值：和检查器（src-tauri/src/lab/spec.rs）照同一条算，规矩见 docs/schema.md「实验的文件」。
// 外壳和父页面都用：外壳算，父页面核对外壳交来的那组。

export type Scalar = number | boolean | string;
export type Values = Record<string, Scalar>;

type Range = { min: number; max: number; step: number; default: number; unit?: string };
export type Param = { id: string; label: string } & (
  | ({ type: "slider" } & Range)
  | ({ type: "stepper" } & Range)
  | { type: "toggle"; default: boolean }
  | { type: "choice"; options: { value: string; label: string }[]; default: string }
);
/** 数值参数 */
export type Dial = Extract<Param, Range>;
export type Step = { text: string; marks?: string[]; values?: Values; hints?: string[] };
export type Anchor = { ref?: string; attachment?: number; file?: number; page?: number; quote?: string };
export type Spec = {
  api: number;
  id?: string;
  title: string;
  kind: "tune" | "steps" | "rounds";
  /** 谁、在哪、碰到什么事（3.7.2 以前的没有） */
  scene?: string;
  goal: string;
  /** 核心变量的参数 id，开场扫头一个数值的 */
  intent?: { vars: string[] };
  params: Param[];
  presets?: { label: string; values: Values }[];
  steps?: Step[];
  rounds?: { default: number; max: number };
  anchor?: Anchor[];
  assumptions: { from: "source" | "simplified"; text: string; anchor?: number }[];
  seed?: number;
};

/** 小数位数（照最短写法，`1e-7` 是 7 位） */
function decimals(n: number): number {
  const [digits, power = "0"] = String(n).split("e");
  return Math.max(0, (digits.split(".")[1] ?? "").length - Number(power));
}

const last = (r: Range) => Math.round((r.max - r.min) / r.step);

function at(r: Range, k: number): number {
  // 加 0 把 -0 变成 0
  return Number((r.min + k * r.step).toFixed(Math.max(decimals(r.min), decimals(r.step)))) + 0;
}

/** 离得最近的那一档，出了头的夹回来 */
export function snap(r: Range, n: number): number {
  return at(r, Math.min(last(r), Math.max(0, Math.round((n - r.min) / r.step))));
}

/** 数值参数挪 `by` 档 */
export function nudge(r: Range, n: number, by: number): number {
  return snap(r, n + by * r.step);
}

/** 数值写给人看：没写单位、落在 0 到 1 之间的小数写成百分数（0.2 → 20%），小数位照档算。只是写法，值不变 */
export function written({ min, max, step, unit }: Range, n: number): string {
  const places = Math.max(decimals(min), decimals(step));
  if (unit || min < 0 || max > 1 || !places) return `${n}${unit ?? ""}`;
  return `${(n * 100).toFixed(Math.max(0, places - 2))}%`;
}

/** 核对一个值：正好在档上、选项里有才算，别的是 undefined */
export function accept(param: Param, value: unknown): Scalar | undefined {
  if (param.type === "toggle") return typeof value === "boolean" ? value : undefined;
  if (param.type === "choice") return typeof value === "string" && param.options.some((o) => o.value === value) ? value : undefined;
  if (typeof value !== "number" || !Number.isFinite(value)) return undefined;
  const k = (value - param.min) / param.step;
  if (k < -0.5 || Math.round(k) > last(param) || Math.abs(k - Math.round(k)) > 1e-6) return undefined;
  return at(param, Math.round(k));
}

/** `data-set="参数=值"` 里的值，写法是字 */
export function acceptText(param: Param, text: string): Scalar | undefined {
  if (param.type === "choice") return accept(param, text);
  try {
    return accept(param, JSON.parse(text));
  } catch {
    return undefined;
  }
}

/** 每个参数都有、都在范围里、没有多的才算一组 */
export function acceptAll(params: Param[], given: unknown): Values | undefined {
  if (given === null || typeof given !== "object" || Object.keys(given).length !== params.length) return undefined;
  const out: Values = {};
  for (const param of params) {
    const value = Object.hasOwn(given, param.id) ? accept(param, (given as Values)[param.id]) : undefined;
    if (value === undefined) return undefined;
    out[param.id] = value;
  }
  return out;
}

export const defaults = (params: Param[]): Values => Object.fromEntries(params.map((p) => [p.id, p.default]));

export const sameValues = (a: Values, b: Values) => Object.keys(a).every((k) => a[k] === b[k]);

/** 存过的快照（父页面交进来的）：步只分步型有，轮只推演型有 */
export type Shot = { note: string; claim: string; values: Values; step: number | null; round: number | null };

/** 现在是不是正停在这篇快照上；用不到的步、轮不比 */
export const isAt = (shot: Shot, given: Values, step: number, round: number) =>
  sameValues(given, shot.values) && (shot.step ?? step) === step && (shot.round ?? round) === round;
