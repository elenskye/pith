import { test } from "node:test";
import assert from "node:assert/strict";
import type { Fill, FormQuestion, NoteDoc, NoteForm } from "../shared/ipc.ts";
import { FormQueue } from "./fills.ts";
import { apply, spots, suggestible } from "./form.ts";

const q = (n: number, ask: FormQuestion["ask"], more: Partial<FormQuestion> = {}): FormQuestion =>
  ({ n, title: `题${n}`, ask, max: null, hint: "", options: [], scale: [], rows: [], answer: "", ...more });
const opts = (...rec: boolean[]) => rec.map((r, i) => ({ text: `选${i}`, detail: "", on: false, rec: r }));
const survey: NoteForm = { kind: "survey", due: null, submitted: null, done: 0, total: 2, groups: [], pages: [
  { title: "一", lead: "", note: "", questions: [q(0, "single", { options: opts(true, false) })] },
  { title: "二", lead: "", note: "", questions: [q(1, "matrix", { scale: ["这次", "以后"], rows: [{ text: "搜索", cells: [{ on: false, rec: true }, { on: false, rec: false }] }] }), q(2, "text")] },
] };

test("单选换一个，前一个就不选；数跟着变，原来那份不动", () => {
  const a = apply(survey, { op: "pick", q: 0, n: 0, label: "选0", on: true });
  const b = apply(a, { op: "pick", q: 0, n: 1, label: "选1", on: true });
  assert.deepEqual(b.pages[0].questions[0].options.map((o) => o.on), [false, true]);
  assert.equal(b.done, 1);
  assert.equal(survey.pages[0].questions[0].options[0].on, false);
});

test("照建议填只填没选的，也只填那一页", () => {
  const mine = apply(survey, { op: "pick", q: 0, n: 1, label: "选1", on: true });
  assert.equal(suggestible(mine.pages[0].questions), false);
  const all = apply(mine, { op: "suggest", page: null });
  assert.deepEqual([all.pages[0].questions[0].options[0].on, all.pages[1].questions[0].rows[0].cells[0]?.on, all.done], [false, true, 2]);
  assert.equal(apply(survey, { op: "suggest", page: 0 }).pages[1].questions[0].rows[0].cells[0]?.on, false);
});

test("待办各组和整份的数一起变", () => {
  const item = (n: number, on: boolean) => ({ item: { n, depth: 0, on, text: `事${n}`, due: null, detail: "" } });
  const todo: NoteForm = { kind: "todo", due: null, submitted: null, done: 1, total: 3, pages: [], groups: [
    { title: "甲", due: null, done: 1, total: 2, blocks: [item(0, true), { text: "说明" }, item(1, false)] },
    { title: "乙", due: null, done: 0, total: 1, blocks: [item(2, false)] }] };
  const next = apply(todo, { op: "tick", n: 2, label: "事2", on: true });
  assert.deepEqual([next.done, next.groups.map((g) => g.done)], [2, [1, 1]]);
});

const text = (questions: FormQuestion[], rev: string) => ({ path: "Notes/a.md", rev, form: { ...survey, pages: [{ title: "一", lead: "", note: "", questions }] } }) as unknown as NoteDoc;
const tick = (ms = 0) => new Promise((ok) => setTimeout(ok, ms));
function queue(write: (rev: string, op: Fill) => string, read: () => NoteDoc = () => { throw "找不到文件。"; }) {
  const log: string[] = [];
  const said: string[] = [];
  const q = new FormQueue("Notes/a.md", {
    write: async (_, rev, op) => { await tick(1); const next = write(rev, op); log.push(`${rev}>${next}`); return { rev: next } as NoteDoc; },
    read: async () => read(), done: async () => {}, fail: (e) => said.push(String(e)), idle: () => {},
  });
  return { q, log, said };
}
const pick = (n: number): Fill => ({ op: "pick", q: 0, n, label: "", on: true });

test("照旧画面连点几下，按次序接着写；别处改过的不写", async () => {
  const { q, log } = queue((rev, op) => `${rev}${(op as { n: number }).n}`);
  q.fill("r", pick(1));
  q.fill("r", pick(2));
  assert.equal(q.waiting("r").length, 2);
  assert.equal(await q.flush(), true);
  assert.deepEqual(log, ["r>r1", "r1>r12"]);
  assert.equal(q.waiting("r12").length, 0);
});

test("勾上又撤回到一样的字，版本不会绕圈", async () => {
  const { q, log } = queue((rev) => (rev === "a" ? "b" : "a"));
  for (let i = 0; i < 3; i++) q.fill("a", pick(i));
  await q.flush();
  assert.deepEqual(log, ["a>b", "b>a", "a>b"]);
});

test("没存成：后面的提交不写，打的字留着；题目挪了位置照样对上", async () => {
  const ops: Fill[] = [];
  const idea = { ...survey.pages[1].questions[1], n: 0, title: "想法" };
  const later = text([{ ...idea, title: "新加的" }, { ...idea, n: 1 }], "r2");
  const { q, said } = queue((rev, op) => { if (rev === "r1") throw "内容刚改过"; ops.push(op); return `${rev}+`; }, () => later);
  const spot = spots(text([idea], "r1").form!)[0];
  q.type(spot.id, "写了很久", "r1", spot.op);
  q.fill("r1", { op: "submit" });
  await tick(20);
  assert.deepEqual([said, q.draft(spot.id), ops.length], [["内容刚改过"], "写了很久", 0]);
  assert.equal(await q.flush(), true);
  assert.deepEqual(ops, [{ op: "answer", q: 1, label: "想法", text: "写了很久" }]);
  q.leave(spot.id);
  assert.equal(q.draft(spot.id), undefined);
});

test("文件没了：不拦着退出", async () => {
  const { q } = queue(() => { throw "找不到文件。"; });
  q.type("x", "字", "r1", (text) => ({ op: "answer", q: 0, label: "", text }));
  assert.equal(await q.flush(), true);
});
