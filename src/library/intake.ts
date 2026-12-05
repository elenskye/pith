// 文献入库（2.0.0 第 17 期，decisions/0070）的纯函数：拖进来的收哪些、文件夹怎么往下走、贴的字像不像标识、
// 队列的行怎么排、哪几行还露着（好了的停 2 秒淡出，同一份文件的闪一下就收）。规则在 Rust，这里只管界面上的取舍。
import type { IntakeRow, IntakeStatus } from "@/shared/ipc";

/** 只收这三种：PDF 进库，BibTeX / RIS 读成记录 */
export const INTAKE_EXT = ["pdf", "bib", "ris"] as const;
/** 单个文件超过它不收（和 Rust 一样） */
export const MAX_UPLOAD = 200 * 1024 * 1024;
/** 一次拖一个大文件夹最多走这么多个文件 */
export const MAX_WALK = 2000;

export const extOf = (name: string) => {
  const i = name.lastIndexOf(".");
  return i > 0 ? name.slice(i + 1).toLowerCase() : "";
};

/** 收不收这个文件名：隐藏的、下到一半的不收；只收 PDF、bib、ris */
export function acceptName(name: string): boolean {
  if (!name || name.startsWith(".")) return false;
  return (INTAKE_EXT as readonly string[]).includes(extOf(name));
}

const DOI = /\b10\.\d{4,9}\/\S+/;
const ARXIV = /(?:arxiv:\s*|arxiv\.org\/(?:abs|pdf)\/)?\b(?:\d{4}\.\d{4,5}(?:v\d+)?|[a-z-]+(?:\.[a-z]{2})?\/\d{7}(?:v\d+)?)\b/i;
const ARXIV_STRICT = /(?:arxiv[:\s]|arxiv\.org\/)/i;
const NEW_ARXIV = /^\d{4}\.\d{4,5}(?:v\d+)?$/;
const OLD_ARXIV = /^[a-z-]+(?:\.[a-z]{2})?\/\d{7}(?:v\d+)?$/i;
const ISBN = /^(?:isbn[:\s]*)?(?:97[89][-\s]?)?\d[-\s]?(?:\d[-\s]?){7,8}[\dx]$/i;
const URL_RE = /^https?:\/\/\S+$/i;
const BIBTEX = /@[a-z]+\s*\{/i;
const RIS = /^TY {2}- /m;

/** 贴进来、拖进来的字像不像能入库的东西：DOI、arXiv 号、ISBN、网址、BibTeX、RIS。像就交回整理过的字（交给 intake_add），不像是 null（随手贴的一句话不进队列） */
export function intakeText(raw: string): string | null {
  const s = raw.replace(/\r\n?/g, "\n").trim();
  if (!s || s.length > 2_000_000) return null;
  if (BIBTEX.test(s) || RIS.test(s)) return s;
  // 「arXiv: 2101.00001」「ISBN 978…」「doi: 10.…」：前缀和号连成一个
  const t = s.replace(/\b(arxiv|doi|isbn)\s*:?[ \t]+(?=\S)/gi, "$1:");
  // 一行一个、或空白逗号隔开：每一个都得像标识或网址
  const tokens = t.split(/[\s,，;；]+/).filter(Boolean);
  if (tokens.length > 200) return null;
  const ok = tokens.every((t) => looksLikeId(t));
  return ok ? tokens.join("\n") : null;
}

function looksLikeId(t: string): boolean {
  if (URL_RE.test(t)) return true;
  if (/^doi:\s*/i.test(t) || DOI.test(t)) return DOI.test(t);
  if (ARXIV_STRICT.test(t)) return ARXIV.test(t);
  if (NEW_ARXIV.test(t) || OLD_ARXIV.test(t)) return true;
  if (ISBN.test(t)) {
    const digits = t.replace(/^isbn[:\s]*/i, "").replace(/[-\s]/g, "");
    return digits.length === 10 || digits.length === 13;
  }
  return false;
}

// ---------- 拖进来的文件夹（webkitGetAsEntry 往下走） ----------

/** FileSystemEntry 用到的那一点（测试里用假的） */
export type EntryLike<F> = {
  name: string;
  isFile: boolean;
  isDirectory: boolean;
  file?: (ok: (f: F) => void, err?: (e: unknown) => void) => void;
  createReader?: () => { readEntries: (ok: (es: EntryLike<F>[]) => void, err?: (e: unknown) => void) => void };
};

/** 往下走（子文件夹都进），只取 PDF / bib / ris；隐藏的文件夹不进；最多 limit 个 */
export async function walkEntries<F>(entries: EntryLike<F>[], limit = MAX_WALK): Promise<F[]> {
  const out: F[] = [];
  const stack = [...entries].reverse();
  while (stack.length && out.length < limit) {
    const e = stack.pop()!;
    if (e.name.startsWith(".")) continue;
    if (e.isFile) {
      if (!acceptName(e.name) || !e.file) continue;
      const f = await new Promise<F | null>((ok) => e.file!(ok, () => ok(null)));
      if (f) out.push(f);
    } else if (e.isDirectory && e.createReader) {
      const reader = e.createReader();
      const kids: EntryLike<F>[] = [];
      // readEntries 一次只给一批（Chromium 100 个），读到空为止
      for (;;) {
        const batch = await new Promise<EntryLike<F>[]>((ok) => reader.readEntries(ok, () => ok([])));
        if (!batch.length) break;
        kids.push(...batch);
      }
      kids.sort((a, b) => a.name.localeCompare(b.name));
      for (let i = kids.length - 1; i >= 0; i--) stack.push(kids[i]);
    }
  }
  return out;
}

// ---------- 表格最上面的几行 ----------

/** 本机先挡下的（不是这三种、太大）：不送进 Rust，只在行上说一句，× 收起 */
export type LocalRow = IntakeRow & { local: true };

export type ShownRow = (IntakeRow & { local?: boolean }) & { fading: boolean };

/** 圆点：在认、在补、好了、要你看、出错、同一份 */
export function dotOf(s: IntakeStatus): "read" | "fill" | "done" | "you" | "fail" | "skip" {
  switch (s) {
    case "queued":
    case "reading":
      return "read";
    case "completing":
      return "fill";
    case "done":
      return "done";
    case "needs_you":
      return "you";
    case "failed":
      return "fail";
    case "skipped":
      return "skip";
  }
}

/** 还在做 */
export const working = (r: IntakeRow) => r.status === "queued" || r.status === "reading" || r.status === "completing";

/** 兜底轮询的窗口：在等再试的行，离再试不到这么久才拉（再远的等 Rust 再试时发的 intake-changed） */
export const POLL_AHEAD = 10_000;

/** 要不要每 2 秒兜底拉一次：有还在做、又不是在等很久以后再试的行 */
export function needsPoll(rows: IntakeRow[], now: number): boolean {
  return rows.some((r) => {
    if (!working(r)) return false;
    const at = r.nextTry ? Date.parse(r.nextTry) : NaN;
    return Number.isNaN(at) || at - now < POLL_AHEAD;
  });
}

/** 好了的停多久再淡出、淡出多久；同一份文件的闪多久 */
export const DONE_HOLD = 2000;
export const FADE = 450;
export const SKIP_HOLD = 900;

/** 行的先后：第一次看到的顺序，新的接在后面（后端改了状态不跳位置）；不在了的去掉 */
export function mergeOrder(order: string[], rows: { uid: string }[]): string[] {
  const now = new Set(rows.map((r) => r.uid));
  const kept = order.filter((u) => now.has(u));
  const known = new Set(kept);
  for (const r of rows) if (!known.has(r.uid)) kept.push(r.uid), known.add(r.uid);
  return kept;
}

/** 记下好了、跳过的行第一次被看到是什么时候（淡出从这算）；不在了的忘掉。交回新的表 */
export function markSeen(seen: ReadonlyMap<string, number>, rows: IntakeRow[], now: number): Map<string, number> {
  const next = new Map<string, number>();
  for (const r of rows) {
    if (r.status !== "done" && r.status !== "skipped") continue;
    next.set(r.uid, seen.get(r.uid) ?? now);
  }
  return next;
}

/** 这会儿露哪几行：按 order 排；收起的不露；好了的 DONE_HOLD 以后淡出、再 FADE 以后不露；跳过的同理但更快 */
export function shownRows(rows: (IntakeRow & { local?: boolean })[], order: string[], seen: ReadonlyMap<string, number>, hidden: ReadonlySet<string>, now: number): ShownRow[] {
  const at = new Map(order.map((u, i) => [u, i]));
  const out: ShownRow[] = [];
  for (const r of rows) {
    if (hidden.has(r.uid)) continue;
    let fading = false;
    if (r.status === "done" || r.status === "skipped") {
      const t = seen.get(r.uid) ?? now;
      const hold = r.status === "done" ? DONE_HOLD : SKIP_HOLD;
      if (now >= t + hold + FADE) continue;
      fading = now >= t + hold;
    }
    out.push({ ...r, fading });
  }
  return out.sort((a, b) => (at.get(a.uid) ?? 1e9) - (at.get(b.uid) ?? 1e9));
}

/** 下一次要重画的时刻（还有好了、跳过的行在等淡出）；没有是 null */
export function nextTick(rows: IntakeRow[], seen: ReadonlyMap<string, number>, now: number): number | null {
  let best: number | null = null;
  for (const r of rows) {
    if (r.status !== "done" && r.status !== "skipped") continue;
    const t = seen.get(r.uid) ?? now;
    const hold = r.status === "done" ? DONE_HOLD : SKIP_HOLD;
    for (const x of [t + hold, t + hold + FADE]) if (x > now && (best === null || x < best)) best = x;
  }
  return best;
}
