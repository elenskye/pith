// 导图页里几件不碰画布的小规矩，单独放好测。
import type { Structure, Topic } from "./xmind";

/** 同级对齐生效的结构：组织图（二级起竖排缩进）、时间线、鱼骨图不生效 */
export function alignableStructure(structure: Structure) {
  return structure !== "org" && structure !== "time" && structure !== "timeline" && structure !== "fish";
}

/** 会画出来的主题编号：收起枝下的附着子主题和概要不画，游离主题照画 */
export function visibleTopics(root: Topic) {
  const ids = new Set<string>();
  const visit = (topic: Topic) => {
    ids.add(topic.uid);
    if (!topic.folded) {
      for (const child of topic.attached) visit(child);
      const rendered = new Set<string>();
      for (const spec of topic.summaries) {
        const match = /^\(\s*(\d+)\s*,\s*(\d+)\s*\)$/.exec(spec.range);
        if (match && Number(match[1]) <= Number(match[2]) && Number(match[2]) < topic.attached.length) rendered.add(spec.topicId);
      }
      for (const item of topic.summary) if (rendered.has(item.uid)) ids.add(item.uid);
    }
    for (const child of topic.detached) visit(child);
  };
  visit(root);
  return ids;
}

/** 换进磁盘版后确定选中：留着还能画出来的旧选中，都不在了就选中心主题 */
export function resolveReloadSelection(previous: Iterable<string>, visible: ReadonlySet<string>, rootUid: string, keep: boolean) {
  if (keep) {
    const kept = [...previous].filter((uid) => visible.has(uid));
    if (kept.length) return kept;
  }
  return [rootUid];
}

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

/**
 * 编辑器的撤销栈：每一步记改之前的树和那时的正本（`original`，树装不下的字段在它里面）。
 * 导图 AI 写了这张画布、编辑器换成磁盘上的新版时（`adopt`）连正本一起换，撤回去也换回去；
 * 同一回（`round`）里 AI 接着写的几次只算一步：⌘Z 一下回到 AI 改之前，⌘⇧Z 再回来。
 */
export class MapHistory<T extends object, O> {
  private past: T[] = [];
  private future: T[] = [];
  private originals = new WeakMap<T, O>();
  /** 最近一步是哪一回 AI 换进来的；之后有别的改动、撤销、重做就作废 */
  private round?: unknown;
  private readonly limit: number;

  constructor(limit: number) { this.limit = limit; }

  /** 改之前记一步 */
  record(before: T, original: O) {
    this.originals.set(before, original);
    pushLimited(this.past, before, this.limit);
    this.future = [];
    this.round = undefined;
  }

  /** 换进别处写的新版之前：记下现在的样子；同一回接着写的不另记 */
  adopt(current: T, original: O, round: unknown) {
    if (round !== undefined && round === this.round) return;
    this.record(current, original);
    this.round = round;
  }

  undo(current: T, original: O) { return this.move(this.past, this.future, current, original); }
  redo(current: T, original: O) { return this.move(this.future, this.past, current, original); }

  private move(from: T[], to: T[], current: T, original: O) {
    const tree = from.pop();
    if (!tree) return undefined;
    this.originals.set(current, original);
    pushLimited(to, current, this.limit);
    this.round = undefined;
    return { tree, original: this.originals.get(tree) ?? original };
  }

  clear() {
    this.past = [];
    this.future = [];
    this.round = undefined;
  }
}
