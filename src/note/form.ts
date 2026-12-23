// 待办、问卷填一处：写进文件的是 Rust（notes/form.rs），这里只在它写好之前先把画面改过来。
import type { Fill, NoteForm, FormQuestion } from "../shared/ipc.ts";

export const counts = (q: FormQuestion) => q.ask === "single" || q.ask === "multi" || q.ask === "matrix";
export const picked = (q: FormQuestion) =>
  q.options.some((o) => o.on) || (q.rows.length > 0 && q.rows.every((r) => r.cells.some((c) => c?.on)));
export const questions = (form: NoteForm) => form.pages.flatMap((p) => p.questions);
/** 这一页还有没选、又有建议的 */
export const suggestible = (qs: FormQuestion[]) => qs.some((q) => counts(q) && (
  (!q.options.some((o) => o.on) && q.options.some((o) => o.rec)) || q.rows.some((r) => !r.cells.some((c) => c?.on) && r.cells.some((c) => c?.rec))));

export type Spot = {
  id: string;
  /** 照题目、页名认 */
  key: string;
  /** 同名的再看旁边：题看所在的页和说明，页看有哪些题 */
  near: string;
  /** 没有同名的 */
  alone: boolean;
  /** 照 `near` 认得准是哪一处 */
  sure: boolean;
  name: string;
  /** 这一格现在的字 */
  value: string;
  page: number;
  q: number | null;
  op: (text: string) => Fill;
};
/** 能打字的几处：文字题和每页的补充。认得准的 `id` 跟着题走，前面插了别的、换了次序也不变 */
export function spots(form: NoteForm): Spot[] {
  const all = form.pages.flatMap((p, page) => [
    ...p.questions.filter((q) => q.ask === "text").map((q) => ({ key: `q ${q.title}`, near: JSON.stringify([p.title, q.hint]), name: q.title, value: q.answer, page, q: q.n, op: (text: string): Fill => ({ op: "answer", q: q.n, label: q.title, text }) })),
    { key: `p ${p.title}`, near: JSON.stringify(p.questions.map((q) => q.title)), name: [p.title, "补充"].filter(Boolean).join(" · "), value: p.note, page, q: null, op: (text: string): Fill => ({ op: "note", page, label: p.title, text }) },
  ]);
  return all.map((s, i) => {
    const same = all.filter((o) => o.key === s.key);
    const alone = same.length === 1;
    const sure = same.filter((o) => o.near === s.near).length === 1;
    return { ...s, alone, sure, id: alone ? s.key : `${s.key}\n${sure ? s.near : i}` };
  });
}
/** 换了一份以后，原来那处在哪；认不准就没有 */
export function where(all: Spot[], was: Spot): Spot | undefined {
  const same = all.filter((s) => s.key === was.key);
  if (was.alone && same.length === 1) return same[0];
  const near = was.sure ? same.filter((s) => s.near === was.near) : [];
  return near.length === 1 ? near[0] : undefined;
}

/** 只要字：双链取显示的那段，去掉加粗和代码的记号 */
export const plain = (s: string) => s.replace(/\[\[(?:[^\]|]*\|)?([^\]]*)\]\]/g, "$1").replace(/\*\*|__|`/g, "");

/** 照 `fill_body` 的规矩先改一份；对不上的原样交回 */
export function apply(form: NoteForm, fill: Fill): NoteForm {
  const next = structuredClone(form);
  const all = questions(next);
  const q = "q" in fill ? all.find((x) => x.n === fill.q) : undefined;
  switch (fill.op) {
    case "tick":
      for (const g of next.groups) for (const b of g.blocks) if ("item" in b && b.item.n === fill.n) b.item.on = fill.on;
      break;
    case "pick": {
      if (!q) break;
      const one = q.options[fill.n];
      if (q.ask === "single") for (const o of q.options) o.on = false;
      if (one) one.on = fill.on;
      break;
    }
    case "cell":
      q?.rows[fill.row]?.cells.forEach((c, i) => { if (c) c.on = i === fill.col && fill.on; });
      break;
    case "answer":
      if (q) q.answer = fill.text;
      break;
    case "note":
      if (next.pages[fill.page]) next.pages[fill.page].note = fill.text;
      break;
    case "suggest":
      for (const x of fill.page === null ? all : next.pages[fill.page]?.questions ?? []) {
        if (counts(x) && !x.options.some((o) => o.on)) for (const o of x.options) o.on = o.rec;
        for (const r of x.rows) {
          const rec = r.cells.find((c) => c?.rec);
          if (rec && !r.cells.some((c) => c?.on)) rec.on = true;
        }
      }
      break;
    case "submit":
      next.submitted = new Date().toISOString();
  }
  for (const g of next.groups) g.done = g.blocks.filter((b) => "item" in b && b.item.on).length;
  next.done = next.kind === "todo" ? next.groups.reduce((n, g) => n + g.done, 0) : all.filter((x) => counts(x) && picked(x)).length;
  return next;
}
