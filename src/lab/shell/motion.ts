// 走档和开场：画着的值一帧一帧怎么走。只算取值，每一帧都正好在档上；什么时候问、问不问由 main.ts 定。
import { nudge, type Dial, type Param, type Values } from "./values.ts";

/** `frames` 匀着铺在 `ms` 里，头一帧是现在、最后一帧是终点；算得慢就跳过中间几帧 */
export type Path = { ms: number; frames: Values[] };

/** 走档 calm（≤ 0.6 秒），开场 expressive（≤ 1.4 秒）；都留出最后一帧算和画的工夫 */
const WALK = { ms: 520, frames: 36 };
export const OPENING = 1250;
/** 讲解里换拍的走档是内容，不是过渡：走得慢到看得清一个个挪过去（expressive） */
export const TELLING = { ms: 1300, frames: 80 };
const SWEEP = 72;

const isDial = (param: Param): param is Dial => "min" in param;
/** 隔着几档，往小走是负的 */
const notches = (dial: Dial, from: number, to: number) => Math.round((to - from) / dial.step);
/** 快起慢停，和 shell.css 的曲线一个脾气 */
const settle = (t: number) => 1 - (1 - t) ** 3;
/** 慢起慢停：开场走到头要掉头 */
const swing = (t: number) => t * t * (3 - 2 * t);

/** 只差一档：直接换，不用走 */
export const isNext = (param: Param, from: unknown, to: unknown) => isDial(param) && Math.abs(notches(param, from as number, to as number)) === 1;

/** 从 `from` 走到 `to`：数值沿档位走，选项、开关一上来就换。都差不到两档的不用走，交回 null */
export function walk(params: Param[], from: Values, to: Values, most = WALK): Path | null {
  const legs = params.filter(isDial).map((dial) => {
    const start = from[dial.id] as number;
    const n = notches(dial, start, to[dial.id] as number);
    return { dial, start, n, share: (Math.abs(n) * dial.step) / (dial.max - dial.min) };
  });
  if (legs.every((leg) => Math.abs(leg.n) <= 1)) return null;
  const at = (t: number): Values => ({ ...to, ...Object.fromEntries(legs.map(({ dial, start, n }) => [dial.id, nudge(dial, start, Math.round(n * settle(t)))])) });
  return {
    ms: most.ms * (0.4 + 0.6 * Math.max(...legs.map((leg) => leg.share))),
    frames: Array.from({ length: most.frames + 1 }, (_, i) => at(i / most.frames)),
  };
}

/** 调参型的开场：第一个核心的数值参数从默认走到近的一头、再到远的一头、停回默认。没有就交回 null */
export function sweep(params: Param[], vars: string[], home: Values): Path | null {
  const dial = vars.map((id) => params.find((p) => p.id === id)).find((p) => p && isDial(p)) as Dial | undefined;
  if (!dial) return null;
  const { id, min, max } = dial;
  const start = home[id] as number;
  const [near, far] = start - min <= max - start ? [min, max] : [max, min];
  const legs = [[start, near], [near, far], [far, start]].map(([from, to]) => ({ from, n: notches(dial, from, to) })).filter((leg) => leg.n);
  const all = legs.reduce((sum, leg) => sum + Math.abs(leg.n), 0);
  const frames = [home, ...legs.flatMap(({ from, n }) => {
    const count = Math.max(1, Math.round((SWEEP * Math.abs(n)) / all));
    return Array.from({ length: count }, (_, i) => ({ ...home, [id]: nudge(dial, from, Math.round(n * swing((i + 1) / count))) }));
  })];
  return { ms: OPENING, frames };
}

/** 走了 `ms` 毫秒时该画第几帧 */
export const frameAt = (path: Path, ms: number) => Math.min(path.frames.length - 1, Math.max(0, Math.floor((ms / path.ms) * (path.frames.length - 1))));

/** 推演型的开场：过了 `ms` 毫秒该推到第几轮，轮数多就一帧跨几轮 */
export const roundAt = (total: number, ms: number) => Math.min(total, Math.ceil((ms / OPENING) * total));

/** 讲解的一拍停多久：看一眼画面，加上读完这句话（一秒六个字左右） */
export const dwell = (text: string) => 2200 + [...text].length * 170;
