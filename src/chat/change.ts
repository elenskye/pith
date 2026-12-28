// 改库卡、回答里的改动行要的纯函数（2.0.0 第 14 期）：前后对比怎么拆、答的是不是改库卡、勾了几项。
// 不碰界面和 IPC，单测在 change.test.ts。
import type { AskAnswer, AskCard, ChangeAnswer } from "@/shared/ipc";

/** 前后对比的一截：same 原样、del 删掉的（删除线）、add 加上的（加粗） */
type DiffPart = { text: string; kind: "same" | "del" | "add" };

/** 几样东西用「、」连着（标签、集合、库）：拆开一样样比 */
const SEP = "、";

/**
 * 前后对比：两边都是「、」连着的几样、又有相同的，按样比（留下的原样、去掉的删除线、加上的加粗，照改成的顺序，去掉的排在后面）；
 * 否则整段比：原来的删除线、改成的加粗。null、空的那边不出。
 */
export function diffParts(before: string | null, after: string | null, field?: string): DiffPart[] {
  const b = (before ?? "").trim();
  const a = (after ?? "").trim();
  if (b === a) return a ? [{ text: a, kind: "same" }] : [];
  const bs = b ? b.split(SEP).map((x) => x.trim()).filter(Boolean) : [];
  const as = a ? a.split(SEP).map((x) => x.trim()).filter(Boolean) : [];
  // 作者顺序有意义，机构名也可能带顿号。
  const shared = field !== "作者" && bs.some((x) => as.includes(x));
  if (!shared) return [...(b ? [{ text: b, kind: "del" as const }] : []), ...(a ? [{ text: a, kind: "add" as const }] : [])];
  return [...as.map((x) => ({ text: x, kind: bs.includes(x) ? ("same" as const) : ("add" as const) })), ...bs.filter((x) => !as.includes(x)).map((x) => ({ text: x, kind: "del" as const }))];
}

/** 不变的头尾各留几个字 */
const KEEP = 24;

/**
 * 一段文字前后对比（Word 开着的那份的改动卡）：头尾一样的原样（太长的只留挨着改动的几个字，前后加「…」），中间原来的删除线、改成的加粗。
 * 段里本来就有「、」，不按样比。
 */
export function diffProse(before: string | null, after: string | null): DiffPart[] {
  const b = [...(before ?? "")];
  const a = [...(after ?? "")];
  if (before === null || after === null || b.join("") === a.join("")) return diffParts(before, after);
  let head = 0;
  while (head < b.length && head < a.length && b[head] === a[head]) head++;
  let tail = 0;
  while (tail < b.length - head && tail < a.length - head && b[b.length - 1 - tail] === a[a.length - 1 - tail]) tail++;
  const pre = b.slice(0, head).join("");
  const post = b.slice(b.length - tail).join("");
  const del = b.slice(head, b.length - tail).join("");
  const add = a.slice(head, a.length - tail).join("");
  const out: DiffPart[] = [];
  if (pre) out.push({ text: head > KEEP ? `…${[...pre].slice(-KEEP).join("")}` : pre, kind: "same" });
  if (del) out.push({ text: del, kind: "del" });
  if (add) out.push({ text: add, kind: "add" });
  if (post) out.push({ text: tail > KEEP ? `${[...post].slice(0, KEEP).join("")}…` : post, kind: "same" });
  return out;
}

export const isChangeCard = (card: AskCard | null | undefined): boolean => card?.kind === "change";

export function isChangeAnswer(a: AskAnswer | ChangeAnswer | null | undefined): a is ChangeAnswer {
  return !!a && (a as ChangeAnswer).kind === "change";
}

/** 问过的改库卡那一行：勾了几项（全勾、一部分、不要） */
export function changeSaid(card: AskCard, a: ChangeAnswer): { checked: number; total: number } {
  const ids = new Set((card.changes ?? []).map((c) => c.id));
  // 全不勾时后端存下的回答没有 checked（空的不写）
  return { checked: (a.checked ?? []).filter((id) => ids.has(id)).length, total: ids.size };
}

/** 卡上头那一个总勾：全勾了点了全不勾，否则全勾 */
/** 卡上一开始勾着的：再出的卡（「先关 Word」）照站主上次勾的，否则全勾 */
export function initialChecked(card: AskCard): string[] {
  const all = (card.changes ?? []).map((c) => c.id);
  const kept = card.checked?.length ? all.filter((id) => card.checked!.includes(id)) : [];
  return kept.length ? kept : all;
}

export function toggleAll(all: string[], checked: string[]): string[] {
  return all.every((id) => checked.includes(id)) ? [] : [...all];
}
