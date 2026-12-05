// 右侧浮出栏、任务卡要的纯函数（2.0.0 第 13 期）：多久问一次后台的活、哪几个刚做完、资料点了跳哪、报告里的编号、栏放不放得下。
// 不碰界面和 IPC，单测在 side.test.ts。
import type { ChatCite, CrewKind, SourceGroup, TaskStatus, TaskView } from "@/shared/ipc";

/** 子代理五种的一个字 */
export const CREW_NAME: Record<CrewKind, string> = { find: "查", search: "搜", read: "读", review: "审", work: "工" };

/** 任务卡、浮出栏上的状态：做完不标，别的几个字 */
export const TASK_BADGE: Record<TaskStatus, string | null> = { running: "在做", done: null, unfinished: "没做完", stopped: "停了", failed: "没做成" };

/** 后台的活多久问一次：有在跑的、或者这一回正在答（可能正派出去）时 1 秒；都没有不问 */
export const TASK_POLL_MS = 1000;
export function taskPoll(tasks: TaskView[] | undefined, answering: boolean): number | false {
  return answering || (tasks ?? []).some((t) => t.status === "running") ? TASK_POLL_MS : false;
}

/** 上一次在跑、这一次不在跑了的（做完、停了、没做成）：要刷新对话（任务卡）和资料 */
export function finishedTasks(before: string[], now: TaskView[]): TaskView[] {
  return now.filter((t) => t.status !== "running" && before.includes(t.uid));
}

/** 资料点了跳哪：照页边注的顺序，能在阅读器里看的先看，再是知识库里那一段、网页、文献库 */
export type Jump =
  | { kind: "read"; attachment: number; page?: number; passage?: number }
  | { kind: "file"; file: number; page?: number; passage?: number }
  | { kind: "kb"; kb: string | null; material: string; passage: number | null }
  | { kind: "url"; url: string }
  | { kind: "item"; item: number };
export function jumpOf(c: ChatCite): Jump | null {
  const page = c.pdfPage ?? undefined;
  const passage = c.passage ?? undefined;
  if (typeof c.attachment === "number") return { kind: "read", attachment: c.attachment, page, passage };
  if (typeof c.file === "number") return { kind: "file", file: c.file, page, passage };
  if (c.material) return { kind: "kb", kb: c.kb ?? null, material: c.material, passage: c.passage ?? null };
  if (c.url) return { kind: "url", url: c.url };
  if (typeof c.item === "number") return { kind: "item", item: c.item };
  return null;
}

/** 报告里的 [P123]、[W12]、【P1，P2】、[P12–15] 换成页边注的编号 [n]（P 对 passage、W 对 webPage）；对不上的去掉。已经是 [n] 的不动 */
export function numberReport(report: string, cites: ChatCite[]): string {
  const group = /\s?[[【]\s*([PWpw]\d+(?:\s*(?:[,，;；、]|[–—~～-])\s*[PWpw]?\d+)*)\s*[\]】]/g;
  return report.replace(group, (whole, inner: string) => {
    const ns: number[] = [];
    const add = (h: string, id: number) => {
      const c = h === "W" ? cites.find((x) => x.webPage === id) : cites.find((x) => x.passage === id);
      if (c && !ns.includes(c.n)) ns.push(c.n);
    };
    const parts = inner.split(/\s*[,，;；、]\s*/);
    for (const part of parts) {
      const m = /^([PWpw])(\d+)(?:\s*[–—~～-]\s*[PWpw]?(\d+))?$/.exec(part.trim());
      if (!m) continue;
      const h = m[1].toUpperCase();
      const a = Number(m[2]);
      const b = m[3] ? Number(m[3]) : a;
      for (let id = a; id <= Math.min(b, a + 50); id++) add(h, id);
    }
    if (ns.length === 0) return "";
    const lead = /^\s/.test(whole) ? whole[0] : "";
    return lead + ns.map((n) => `[${n}]`).join("");
  });
}

/** 一条引用的身份（同一段只算一次）：知识库的块、网页、或者出处加原话 */
const citeKey = (c: ChatCite) => (typeof c.passage === "number" ? `p${c.passage}` : typeof c.webPage === "number" ? `w${c.webPage}` : `t${c.src}|${c.loc}|${c.text}`);

/** 按资料分组（?mock 的 chat_sources 用；正式的在 Rust）：资料名是 src，组和组里的条都照第一次出现的顺序，同一段只留一条 */
export function groupSources(cites: ChatCite[]): SourceGroup[] {
  const out: SourceGroup[] = [];
  const seen = new Set<string>();
  for (const c of cites) {
    const k = citeKey(c);
    if (seen.has(k)) continue;
    seen.add(k);
    const g = out.find((x) => x.source === c.src);
    if (g) g.cites.push(c);
    else out.push({ source: c.src, cites: [c] });
  }
  return out;
}

/** 浮出栏的宽、离正文多远（和页边注一样：270、32），再留一点边 */
export const SIDE_W = 270;
export const SIDE_GAP = 32;
const SIDE_EDGE = 16;

/** 栏怎么出：panel 在正文右边（页边注那一栏）；dot 收成输入框旁的小圆点。
 *  放不下（room 是正文右边到窗口右边）、整宽的页（技能）、页边注开着时都是 dot */
export function sideMode(room: number, wide: boolean, noteOpen: boolean): "panel" | "dot" {
  if (wide || noteOpen) return "dot";
  return room >= SIDE_GAP + SIDE_W + SIDE_EDGE ? "panel" : "dot";
}
