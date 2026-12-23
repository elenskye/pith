import { test } from "node:test";
import assert from "node:assert/strict";
import type { Fill, FormQuestion, NoteDoc, NoteForm } from "../shared/ipc.ts";
import { FormQueue, Queues } from "./fills.ts";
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

const text = (questions: FormQuestion[], rev: string) => ({ path: "Notes/a.md", id: "n-1", rev, form: { ...survey, pages: [{ title: "一", lead: "", note: "", questions }] } }) as unknown as NoteDoc;
const tick = (ms = 0) => new Promise((ok) => setTimeout(ok, ms));
function queue(write: (rev: string, op: Fill, path: string) => string, read: (target: string) => NoteDoc = () => { throw "找不到文件。"; }) {
  const log: string[] = [];
  const said: string[] = [];
  const q = new FormQueue("Notes/a.md", "n-1", {
    write: async (path, rev, op) => { await tick(1); const next = write(rev, op, path); log.push(`${rev}>${next}`); return { rev: next } as NoteDoc; },
    read: async (target) => read(target), moved: (from, doc) => log.push(`${from}→${doc.path}`), done: async () => {}, fail: (e) => said.push(String(e)), idle: () => {},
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
  const later = text([{ ...idea, title: "新加的" }, { ...idea, n: 1 }], "r2");
  const { q, said } = queue((rev, op) => { if (rev === "r1") throw "内容刚改过"; ops.push(op); return `${rev}+`; }, () => later);
  const spot = spots(text([idea], "r1").form!)[0];
  q.type(spot, "写了很久", "r1");
  q.fill("r1", { op: "submit" });
  await tick(20);
  assert.deepEqual([said, q.draft(spot.id), ops.length], [["内容刚改过"], "写了很久", 0]);
  assert.equal(await q.flush(), true);
  assert.deepEqual(ops, [{ op: "answer", q: 1, label: "想法", text: "写了很久" }]);
  q.leave(spot.id);
  assert.equal(q.draft(spot.id), undefined);
});

const idea = { ...survey.pages[1].questions[1], n: 0, title: "想法" };

test("读不到文件：字留着，退出前报没存上；读得到了接着写", async () => {
  let there = false;
  const doc = text([idea], "r1");
  const ops: Fill[] = [];
  const { q } = queue((_, op) => { if (!there) throw "找不到文件。"; ops.push(op); return "r2"; }, () => { if (!there) throw "读不了文件：忙"; return doc; });
  const spot = spots(doc.form!)[0];
  q.type(spot, "字", "r1");
  assert.equal(await q.flush(), false);
  assert.equal(q.draft(spot.id), "字");
  there = true;
  assert.equal(await q.flush(), true);
  assert.deepEqual(ops, [{ op: "answer", q: 0, label: "想法", text: "字" }]);
});

test("问卷改了名：按编号找到，接着写到新的那份，不另外说", async () => {
  const doc = { ...text([idea], "r2"), path: "Notes/b.md", id: "n-1" } as NoteDoc;
  const wrote: string[] = [];
  const { q, log, said } = queue((_, op, path) => { if (path !== "Notes/b.md") throw "找不到文件。"; wrote.push(`${path} ${(op as { text: string }).text}`); return "r3"; },
    (target) => { if (target !== "n-1" && target !== "Notes/b.md") throw "找不到文件。"; return doc; });
  q.type(spots(doc.form!)[0], "没存的", "r1");
  assert.equal(await q.flush(), true);
  assert.deepEqual([wrote, said, q.path, log], [["Notes/b.md 没存的"], [], "Notes/b.md", ["Notes/a.md→Notes/b.md", "r2>r3"]]);
});

test("按另一条路径打开：原来的没了、被别的占了才跟过去，还在就是另一份，读不到的先分开", async () => {
  const b = { ...text([idea], "r2"), path: "Notes/b.md" } as NoteDoc;
  const spot = spots(b.form!)[0];
  const cases: [() => NoteDoc, boolean][] = [
    [() => { throw "找不到文件。"; }, true],
    [() => ({ ...text([idea], "x"), id: "n-9" }) as NoteDoc, true],
    [() => text([idea], "r1"), false],
    [() => { throw "读不了文件：忙"; }, false],
  ];
  for (const [there, same] of cases) {
    const ops: string[] = [];
    const { q } = queue((rev, _, path) => { ops.push(path); return `${rev}+`; }, (target) => (target === "Notes/a.md" ? there() : b));
    const all = new Queues();
    all.add(q);
    q.type(spot, "字", "r1");
    // 没认完之前，那一份不给别的路径的字
    assert.equal(all.find(b), undefined);
    await all.claim(b);
    assert.deepEqual([all.find(b), q.path], same ? [q, "Notes/b.md"] : [undefined, "Notes/a.md"]);
    // 画面还没换过来的那一下，旧路径照样认得
    assert.equal(all.find(text([idea], "r1")), q);
    assert.equal(await all.flush(), true);
    assert.deepEqual(ops, [q.path]);
  }
});

test("原来的路径被另一份占了：不写进去，找到了接着写到原来那份，找不到就留着", async () => {
  const other = { ...text([idea], "x1"), id: "n-2" } as NoteDoc;
  for (const found of [true, false]) {
    const mine = { ...text([idea], "r1"), path: "Notes/b.md" } as NoteDoc;
    const wrote: string[] = [];
    const { q } = queue((rev, _, path) => { if (rev !== (path === "Notes/a.md" ? "x1" : "r1")) throw "内容刚改过"; wrote.push(path); return `${rev}+`; },
      (target) => { if (target === "Notes/a.md") return other; if (!found) throw "找不到文件。"; return mine; });
    const spot = spots(mine.form!)[0];
    q.type(spot, "甲的话", "r1");
    assert.equal(q.owns(other), false);
    assert.equal(await q.flush(), found);
    assert.deepEqual([wrote, q.path, found || q.draft(spot.id)], [found ? ["Notes/b.md"] : [], found ? "Notes/b.md" : "Notes/a.md", found || "甲的话"]);
  }
});

test("同名的题换了次序：照说明跟过去；说明也一样的不写，自己写的那几步不算换过", async () => {
  const two = (...hints: string[]) => hints.map((hint, n) => ({ ...idea, title: "建议", n, hint }));
  const run = async (before: FormQuestion[], after: FormQuestion[]) => {
    const ops: Fill[] = [];
    const { q } = queue((rev, op) => { ops.push(op); return `${rev}+`; });
    q.type(spots(text(before, "r1").form!)[1], "第二题的话", "r1");
    q.sync(text(after, "r2"));
    return { ok: await q.flush(), ops, q };
  };
  const swapped = await run(two("本科生", "研究生"), two("研究生", "本科生"));
  assert.deepEqual([swapped.ok, swapped.ops], [true, [{ op: "answer", q: 0, label: "建议", text: "第二题的话" }]]);
  for (const after of [two("", ""), two("", "", "")]) {
    const { ok, ops, q } = await run(two("", ""), after);
    assert.deepEqual([ok, ops, q.lost.map((d) => d.text)], [false, [], ["第二题的话"]]);
  }
  // 说明一样的，接着自己写的那份往下打，照写
  const { q } = queue((rev) => `${rev}+`);
  const spot = spots(text(two("", ""), "r1").form!)[1];
  q.env.done = async (doc) => q.sync(text(two("", ""), doc.rev));
  q.type(spot, "一", "r1");
  const first = q.flush();
  q.type(spot, "一二", "r1");
  await first;
  assert.deepEqual([await q.flush(), q.lost.length], [true, 0]);
});

test("改过又改回来：最后一次没写成，字还留着", async () => {
  let n = 0;
  const { q } = queue((rev) => { if (++n >= 3) throw "磁盘满了"; return `${rev}+`; }, () => text([idea], "r1++"));
  const spot = spots(text([idea], "r1").form!)[0];
  for (const word of ["甲", "甲乙", "甲"]) {
    q.type(spot, word, "r1");
    q.leave(spot.id);
  }
  assert.equal(await q.flush(), false);
  assert.equal(q.draft(spot.id), "甲");
});

test("勾选、提交没写进：这一轮退出报没存上，再退一次就放行", async () => {
  const { q, said } = queue(() => { throw "磁盘满了"; });
  q.fill("r1", pick(0));
  assert.deepEqual([await q.flush(), said], [false, ["磁盘满了"]]);
  assert.equal(await q.flush(), true);
});

test("有认不准的字就不交，丢掉了才交", async () => {
  const ops: Fill[] = [];
  const { q, said } = queue((rev, op) => { ops.push(op); return `${rev}+`; });
  q.type(spots(text([idea], "r1").form!)[0], "写了的", "r1");
  q.sync(text([{ ...idea, title: "换了" }], "r2"));
  assert.deepEqual(q.lost.map((d) => [d.spot.name, d.text]), [["想法", "写了的"]]);
  q.fill("r2", { op: "submit" });
  assert.equal(await q.flush(), false);
  assert.deepEqual([ops.length, said.length], [0, 2]);
  q.drop(q.lost[0]);
  q.fill("r2", { op: "submit" });
  assert.equal(await q.flush(), true);
  assert.deepEqual(ops, [{ op: "submit" }]);
});

test("撤销一次填写后，还能接着填", async () => {
  let disk = "a";
  const { q, said } = queue((rev) => { if (rev !== disk) throw "内容刚改过"; return (disk = "b"); });
  q.fill("a", pick(0));
  await q.flush();
  q.sync(text([idea], "b"));
  // 在设置里撤了，文件回到 a
  disk = "a";
  q.sync(text([idea], "a"));
  q.fill("a", pick(0));
  await q.flush();
  assert.deepEqual([said, disk], [[], "b"]);
});

test("同名的页：照页里的题跟过去，认不准的留着、算没存上，不写到别的页", async () => {
  const page = (title: string, ...names: string[]) => ({ title, lead: "", note: "", questions: names.map((t, n) => ({ ...idea, title: t, n })) });
  const doc = (rev: string, ...pages: ReturnType<typeof page>[]) => ({ path: "Notes/a.md", id: "n-1", rev, form: { ...survey, pages } }) as unknown as NoteDoc;
  const before = doc("r1", page("反馈", "甲"), page("反馈", "乙"));
  const run = async (after: NoteDoc) => {
    const ops: Fill[] = [];
    const { q } = queue((rev, op) => { if (rev === "r1") throw "内容刚改过"; ops.push(op); return `${rev}+`; }, () => after);
    q.type(spots(before.form!).find((s) => s.page === 1 && s.q === null)!, "第二页的话", "r1");
    return { ok: await q.flush(), ops, q };
  };
  const moved = await run(doc("r2", page("反馈", "丙"), page("反馈", "甲"), page("反馈", "乙")));
  assert.deepEqual([moved.ok, moved.ops], [true, [{ op: "note", page: 2, label: "反馈", text: "第二页的话" }]]);
  const after = doc("r2", page("反馈", "甲"), page("反馈", "丁"));
  const { ok, ops, q } = await run(after);
  assert.deepEqual([ok, ops, q.lost.map((d) => d.text)], [false, [], ["第二页的话"]]);
  // 在看得见的那一格另写，照那一格存；留着的那段不受影响
  q.type(spots(after.form!).find((s) => s.page === 1 && s.q === null)!, "另写的", "r2");
  assert.equal(await q.flush(), false);
  assert.deepEqual([ops, q.lost.length], [[{ op: "note", page: 1, label: "反馈", text: "另写的" }], 1]);
});

test("题目没了，没存的字留着；题目回来了接着写", async () => {
  const { q } = queue((rev) => { if (rev === "r1") throw "内容刚改过"; return `${rev}+`; }, () => text([{ ...idea, title: "换了" }], "r2"));
  const spot = spots(text([idea], "r1").form!)[0];
  q.type(spot, "字", "r1");
  assert.equal(await q.flush(), false);
  assert.deepEqual([q.draft(spot.id), q.lost[0].text], [undefined, "字"]);
  q.sync(text([idea], "r3"));
  assert.equal(await q.flush(), true);
});

test("交过的再交一次换时间", () => {
  const sent = apply({ ...survey, submitted: "2026-12-01T08:00+08:00" }, { op: "submit" });
  assert.notEqual(sent.submitted, "2026-12-01T08:00+08:00");
});
