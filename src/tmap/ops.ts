// 导图页里几件不碰画布的小规矩，单独放好测。
import type { Topic } from "./xmind";

/** 多选收起、展开的目标状态：有一枝展开就全收起 */
export function foldTarget(topics: { folded: boolean }[]) {
  return topics.some((topic) => !topic.folded);
}

/** 压进有容量的栈，超了丢最早的 */
export function pushLimited<T>(stack: T[], item: T, limit: number) {
  stack.push(item);
  if (stack.length > limit) stack.splice(0, stack.length - limit);
}

/** 字段小窗提交的值：没变交回 undefined；标签按行或顿号拆开 */
export function fieldEdit(type: "链接" | "备注" | "标签" | "改字", initial: string, value: string) {
  if (value === initial) return undefined;
  return type === "标签" ? value.split(/[、\n]/) : value;
}

/** 切图或重读后丢掉迟到的结果和错误 */
export async function editResult<T>(signal: AbortSignal, work: () => Promise<T>): Promise<T | undefined> {
  if (signal.aborted) return;
  try {
    const value = await work();
    if (!signal.aborted) return value;
  } catch (error) {
    if (!signal.aborted) throw error;
  }
}

/** 书签上显示的名字：最多 12 个字，超了截到 11 个加省略号 */
export function chipLabel(title: string) {
  const chars = [...title];
  return chars.length > 12 ? `${chars.slice(0, 11).join("")}…` : title;
}

export type Located = { topic: Topic; parent: Topic | null; kind: "attached" | "detached" | "summary" };

/** 按编号找主题、它的父主题和挂在哪一组 */
export function locateTopics(root: Topic) {
  const nodes = new Map<string, Located>();
  const visit = (topic: Topic, parent: Topic | null, kind: Located["kind"]) => {
    nodes.set(topic.uid, { topic, parent, kind });
    for (const group of ["attached", "detached", "summary"] as const) topic[group].forEach((child) => visit(child, topic, group));
  };
  visit(root, null, "attached");
  return nodes;
}

function luminance(hex: string) {
  const m = /^#([0-9a-f]{6})$/i.exec(hex);
  if (!m) return undefined;
  const [r, g, b] = [0, 2, 4].map((at) => {
    const c = parseInt(m[1].slice(at, at + 2), 16) / 255;
    return c <= .04045 ? c / 12.92 : ((c + .055) / 1.055) ** 2.4;
  });
  return .2126 * r + .7152 * g + .0722 * b;
}

/** 填了色的主题上的字：平常的字色够清楚（对比 4.5 以上）就用它，不然在备选里挑反差最大的。底色认不出（透明、不是 #rrggbb）照平常的。 */
export function inkOn(fill: string, usual: string, others: string[]) {
  const base = luminance(fill);
  if (base === undefined) return usual;
  const contrast = (color: string) => {
    const l = luminance(color);
    return l === undefined ? 0 : (Math.max(base, l) + .05) / (Math.min(base, l) + .05);
  };
  if (contrast(usual) >= 4.5) return usual;
  return [usual, ...others].reduce((best, color) => contrast(color) > contrast(best) ? color : best);
}
