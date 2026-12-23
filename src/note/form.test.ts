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

const text = (questions: FormQuestion[], rev: string) => ({ path: "Notes/a.md", id: "n-1", title: "问", rev, form: { ...survey, pages: [{ title: "一", lead: "", note: "", questions }] } }) as unknown as NoteDoc;
const tick = (ms = 0) => new Promise((ok) => setTimeout(ok, ms));
function queue(write: (rev: string, op: Fill, path: string) => string, read: (path: string) => NoteDoc = () => { throw "找不到文件。"; }, id: string | null = "n-1") {
  const log: string[] = [];
  const said: string[] = [];
  const q = new FormQueue({ path: "Notes/a.md", id, title: "问" }, {
    write: async (path, rev, op) => { await tick(1); const next = write(rev, op, path); log.push(`${rev}>${next}`); return { rev: next } as NoteDoc; },
    read: async (path) => read(path), show: async () => {}, fail: (e) => said.push(String(e)), idle: () => {},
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
  assert.deepEqual([said, q.draft(spot, "r2"), ops.length], [["内容刚改过"], "写了很久", 0]);
  // 字这回写进了，没交成的那一下报一次
  assert.deepEqual([await q.flush(), await q.flush()], [false, true]);
  assert.deepEqual(ops, [{ op: "answer", q: 1, label: "想法", text: "写了很久" }]);
  q.leave(spot.id);
  assert.equal(q.draft(spot, "r2+"), undefined);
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
  assert.equal(q.draft(spot, "r1"), "字");
  there = true;
  assert.equal(await q.flush(), true);
  assert.deepEqual(ops, [{ op: "answer", q: 0, label: "想法", text: "字" }]);
});

/** 一个假的 Studio：路径 → 文件。写照版本核对，`stuck` 是一时写不进 */
function studio(files: Record<string, { id: string | null; rev: string; questions?: FormQuestion[] | null }>) {
  const wrote: string[] = [];
  const all = new Queues();
  const s = { files, wrote, all, open, stuck: false };
  const doc = (path: string) => {
    const { id, rev, questions = [idea] } = files[path];
    return { ...text(questions ?? [], rev), path, id, title: path.slice(6, -3), ...(questions ? {} : { form: null }) } as NoteDoc;
  };
  const read = async (path: string) => {
    if (!files[path]) throw "找不到文件。";
    return doc(path);
  };
  const env = {
    write: async (path: string, rev: string, op: Fill) => {
      await tick(1);
      if (s.stuck) throw "写不了文件：没有权限";
      if (!files[path]) throw "找不到文件。";
      if (files[path].rev !== rev) throw "内容刚改过";
      files[path] = { ...files[path], rev: `${rev}+` };
      wrote.push(`${path} ${(op as { text?: string }).text}`);
      return doc(path);
    },
    read, show: async () => {}, fail: () => {}, idle: () => {},
  };
  /** 面板上打开一份 */
  function open(path: string) {
    const d = doc(path);
    const q = all.find(d) ?? all.open(d, env);
    q.sync(d);
    return { q, type: (words: string) => q.type(spots(d.form!)[0], words, d.rev), left: () => all.lost().map((l) => `${l.name}：${l.text}`), draft: () => q.draft(spots(d.form!)[0], d.rev) };
  }
  return s;
}

test("只写原来那条路径：改了名、没了、换了编号的，字留着，不写进别的份", async () => {
  const cases: Record<string, (files: ReturnType<typeof studio>["files"]) => void> = {
    改了名: (f) => { f["Notes/c.md"] = f["Notes/a.md"]; delete f["Notes/a.md"]; },
    "没了，剩下复制件": (f) => { delete f["Notes/a.md"]; },
    换了编号: (f) => { f["Notes/a.md"] = { id: "n-2", rev: "x" }; },
    和复制件互换: (f) => { [f["Notes/a.md"], f["Notes/b.md"]] = [{ id: null, rev: "x" }, f["Notes/a.md"]]; },
  };
  for (const [name, change] of Object.entries(cases)) {
    const s = studio({ "Notes/a.md": { id: "n-1", rev: "a" }, "Notes/b.md": { id: "n-1", rev: "b" } });
    s.open("Notes/a.md").type("甲的");
    change(s.files);
    assert.equal(await s.all.flush(), false, name);
    assert.deepEqual([s.wrote, s.open("Notes/b.md").left()], [[], ["a · 想法：甲的"]], name);
  }
});

test("存盘失败时已经有了复制件，原件再挪走：不写进复制件", async () => {
  const s = studio({ "Notes/a.md": { id: "n-1", rev: "a" } });
  const a = s.open("Notes/a.md");
  a.type("甲的");
  s.files["Notes/b.md"] = { id: "n-1", rev: "a" };
  s.stuck = true;
  a.q.leave("q 想法");
  await tick(20);
  s.stuck = false;
  delete s.files["Notes/a.md"];
  assert.equal(await s.all.flush(), false);
  assert.deepEqual([s.wrote, a.left()], [[], ["a · 想法：甲的"]]);
});

test("同一条路径、同一个编号，外面改过：打着的字一直在，接着写", async () => {
  const s = studio({ "Notes/a.md": { id: "n-1", rev: "a" } });
  const a = s.open("Notes/a.md");
  a.type("甲的");
  s.files["Notes/a.md"] = { id: "n-1", rev: "b" };
  // 新的一版画上来、队列还没对过：也看得到
  assert.equal(a.q.draft(spots(text([idea], "b").form!)[0], "b"), "甲的");
  assert.equal(await s.all.flush(), true);
  assert.deepEqual(s.wrote, ["Notes/a.md 甲的"]);
});

test("没有编号的，正在写时换成另一份：旧的字不带过去，新打的另存", async () => {
  const s = studio({ "Notes/a.md": { id: null, rev: "a" } });
  const a = s.open("Notes/a.md");
  a.type("甲的");
  a.q.leave("q 想法");
  s.files["Notes/a.md"] = { id: null, rev: "x" };
  const other = s.open("Notes/a.md");
  assert.deepEqual([other.q === a.q, other.draft()], [true, undefined]);
  other.type("乙的");
  assert.equal(other.draft(), "乙的");
  assert.equal(await s.all.flush(), false);
  assert.deepEqual([s.wrote, other.left()], [["Notes/a.md 乙的"], ["a · 想法：甲的"]]);
});

test("写好的那份换上来时，字和勾一直看得到", async () => {
  const { q } = queue((rev) => `${rev}+`, undefined, null);
  const spot = spots(text([idea], "r").form!)[0];
  const seen: unknown[] = [];
  q.env.show = async (doc) => void seen.push([q.waiting("r").length, q.draft(spot, "r"), q.draft(spot, doc.rev)]);
  q.fill("r", pick(1));
  q.type(spot, "字", "r");
  await q.flush();
  assert.deepEqual(seen, [[2, "字", "字"], [1, "字", "字"]]);
});

test("换了 Studio：没存的字不写进那边同名同编号的，留着取", async () => {
  const s = studio({ "Notes/a.md": { id: "n-1", rev: "a" } });
  const a = s.open("Notes/a.md");
  a.type("甲的");
  s.stuck = true;
  assert.equal(await s.all.flush(), false);
  s.stuck = false;
  await s.all.move(async () => {
    assert.equal(s.all.moving, true);
    s.files["Notes/a.md"] = { id: "n-1", rev: "x" };
  });
  // 旧画面上还接着打的，也不写
  a.type("又打的");
  assert.equal(await s.all.flush(), false);
  const other = s.open("Notes/a.md");
  assert.deepEqual([s.wrote, other.q === a.q, s.all.moving, other.left()], [[], false, false, ["a · 想法：甲的", "a · 想法：又打的"]]);
  other.type("那边的");
  await s.all.flush();
  assert.deepEqual(s.wrote, ["Notes/a.md 那边的"]);
});

test("换 Studio 时正在写的：等它在原来那边写完再换；换不成的，接着用", async () => {
  const s = studio({ "Notes/a.md": { id: "n-1", rev: "a" } });
  const a = s.open("Notes/a.md");
  a.type("甲的");
  a.q.leave("q 想法");
  let before = 0;
  await assert.rejects(s.all.move(async () => { before = s.wrote.length; throw "不能用"; }));
  assert.equal(before, 1);
  const again = s.open("Notes/a.md");
  again.type("甲的，又加");
  assert.equal(await s.all.flush(), true);
  assert.deepEqual([s.wrote.length, again.left()], [2, []]);
});

test("列出来的字没取走，文件又没了：在别的笔记上照样取得回", async () => {
  const s = studio({ "Notes/a.md": { id: "n-1", rev: "a" }, "Notes/b.md": { id: "n-2", rev: "b" } });
  s.open("Notes/a.md").type("写了的");
  s.files["Notes/a.md"] = { id: "n-1", rev: "a2", questions: null };
  assert.equal(await s.all.flush(), false);
  delete s.files["Notes/a.md"];
  const b = s.open("Notes/b.md");
  assert.deepEqual(b.left(), ["a · 想法：写了的"]);
  // 别的份的字没取走，不挡这一份提交
  b.q.fill("b", { op: "submit" });
  s.all.lost()[0].drop();
  assert.equal(await s.all.flush(), true);
  assert.equal(s.wrote.length, 1);
});

test("没有编号的：接得上自己写的才写，外面换过就留着", async () => {
  const s = studio({ "Notes/a.md": { id: null, rev: "a" } });
  const a = s.open("Notes/a.md");
  a.type("一");
  const first = s.all.flush();
  a.type("一二");
  await first;
  assert.equal(await s.all.flush(), true);
  assert.deepEqual(s.wrote, ["Notes/a.md 一", "Notes/a.md 一二"]);
  a.q.leave("q 想法");
  s.open("Notes/a.md").type("甲的话");
  s.files["Notes/a.md"] = { id: null, rev: "另一份" };
  assert.equal(await s.all.flush(), false);
  assert.deepEqual([s.wrote.length, s.open("Notes/a.md").left()], [2, ["a · 想法：甲的话"]]);
});

test("原来的路径被另一份占了：不写进去，在那份的面板上取得回；丢掉就放行", async () => {
  const s = studio({ "Notes/a.md": { id: "n-1", rev: "a" } });
  s.open("Notes/a.md").type("甲的话");
  s.files["Notes/a.md"] = { id: "n-2", rev: "x" };
  assert.equal(await s.all.flush(), false);
  const other = s.open("Notes/a.md");
  assert.deepEqual([s.wrote, other.left(), other.draft()], [[], ["a · 想法：甲的话"], undefined]);
  s.all.lost()[0].drop();
  assert.equal(await s.all.flush(), true);
});

test("唯一一道题删了：不是问卷了，字也列得出、丢得掉", async () => {
  const s = studio({ "Notes/a.md": { id: "n-1", rev: "a" } });
  s.open("Notes/a.md").type("写了的");
  s.files["Notes/a.md"] = { id: "n-1", rev: "b", questions: null };
  assert.equal(await s.all.flush(), false);
  const now = s.open("Notes/a.md");
  assert.deepEqual(now.left(), ["a · 想法：写了的"]);
  s.all.lost()[0].drop();
  assert.equal(await s.all.flush(), true);
});

test("写到一半面板关了又开：同一条队列接着写，写成的不算没存上", async () => {
  const s = studio({ "Notes/a.md": { id: null, rev: "a" } });
  const a = s.open("Notes/a.md");
  a.type("一");
  a.q.leave("q 想法");
  // 盘上已经写好、回话还没到，这时重开读到的是新的
  s.files["Notes/a.md"] = { id: null, rev: "a+" };
  const again = s.open("Notes/a.md");
  s.files["Notes/a.md"] = { id: null, rev: "a" };
  assert.equal(again.q, a.q);
  assert.equal(await s.all.flush(), true);
  assert.deepEqual([s.wrote, again.left()], [["Notes/a.md 一"], []]);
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
  q.env.show = async (doc) => q.sync(text(two("", ""), doc.rev));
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
  assert.equal(q.draft(spot, "r1++"), "甲");
});

test("勾选、提交没写进：这一轮退出报没存上，再退一次就放行", async () => {
  const { q, said } = queue(() => { throw "磁盘满了"; });
  q.fill("r1", pick(0));
  assert.deepEqual([await q.flush(), said], [false, ["磁盘满了"]]);
  assert.equal(await q.flush(), true);
  // 没写进的消息先到、退出后到，也要报
  q.fill("r1", pick(0));
  await tick(10);
  assert.deepEqual([said.length, await q.flush(), await q.flush()], [2, false, true]);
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
  const doc = (rev: string, ...pages: ReturnType<typeof page>[]) => ({ path: "Notes/a.md", id: "n-1", title: "问", rev, form: { ...survey, pages } }) as unknown as NoteDoc;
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

test("题目没了，没存的字留着；题目回来了也不自动写", async () => {
  const { q } = queue((rev) => { if (rev === "r1") throw "内容刚改过"; return `${rev}+`; }, () => text([{ ...idea, title: "换了" }], "r2"));
  const spot = spots(text([idea], "r1").form!)[0];
  q.type(spot, "字", "r1");
  assert.equal(await q.flush(), false);
  assert.deepEqual([q.draft(spot, "r2"), q.lost[0].text], [undefined, "字"]);
  q.sync(text([idea], "r3"));
  assert.equal(await q.flush(), false);
  assert.equal(q.lost[0].text, "字");
});

test("交过的再交一次换时间", () => {
  const sent = apply({ ...survey, submitted: "2026-12-01T08:00+08:00" }, { op: "submit" });
  assert.notEqual(sent.submitted, "2026-12-01T08:00+08:00");
});

/** 一份文件，格子里的字跟着写 */
function disk(id: string | null, answer = "") {
  const all = new Queues();
  const f = { rev: "r1", answer, id, broken: false, wrote: [] as string[] };
  const doc = (path: string) => ({ ...text([{ ...idea, answer: f.answer }], f.rev), id: f.id, path }) as NoteDoc;
  const open = (path = "Notes/a.md") => {
    const d = doc(path);
    const q = all.find(d) ?? all.open(d, {
      write: async (p, rev, op) => {
        await tick();
        if (f.broken) throw "写不了文件：没有权限";
        if (f.rev !== rev) throw "内容刚改过";
        f.answer = (op as { text: string }).text;
        f.rev = `r:${f.answer}`;
        f.wrote.push(f.answer);
        return doc(p);
      },
      read: async (p) => { if (f.broken) throw "读不了文件：没有权限"; return doc(p); },
      show: async () => {}, fail: () => {}, idle: () => {},
    });
    q.sync(d);
    return { q, type: (words: string) => q.type(spots(doc(path).form!)[0], words, f.rev) };
  };
  return { f, all, open, lost: () => all.lost().map((l) => l.text) };
}

test("同编号的复制件占了原路径：它那一格已经有别的字，不盖掉", async () => {
  const { f, all, open, lost } = disk("n-1");
  open().type("我写的");
  f.broken = true;
  assert.equal(await all.flush(), false);
  Object.assign(f, { broken: false, rev: "copy", answer: "它的" });
  assert.equal(await all.flush(), false);
  assert.deepEqual([f.answer, f.wrote, lost()], ["它的", [], ["我写的"]]);
});

test("接着写的时候文件退回自己写过的旧版：不接着写", async () => {
  for (const id of [null, "n-1"]) {
    const { f, all, open, lost } = disk(id);
    const { type } = open();
    type("初稿");
    assert.equal(await all.flush(), true);
    type("初稿接着写");
    Object.assign(f, { rev: "r1", answer: "" });
    open();
    assert.equal(await all.flush(), false);
    assert.deepEqual([f.answer, lost()], ["", ["初稿接着写"]]);
  }
});

test("文件一直读不了：字取得回来；读得了又接着写", async () => {
  const { f, all, open, lost } = disk("n-1");
  open().type("字");
  f.broken = true;
  assert.equal(await all.flush(), false);
  assert.deepEqual(lost(), ["字"]);
  f.broken = false;
  assert.equal(await all.flush(), true);
  assert.deepEqual([f.answer, lost()], ["字", []]);
  // 丢掉的不再写
  open().type("不要了");
  f.broken = true;
  await all.flush();
  all.lost()[0].drop();
  f.broken = false;
  assert.equal(await all.flush(), true);
  assert.equal(f.answer, "字");
});

test("等别的一份存盘时又打了字：退出前也存上", async () => {
  const { f, all, open } = disk("n-1");
  const { type } = open("Notes/b.md");
  const d = { ...text([idea], "r1"), id: "n-2" } as NoteDoc;
  const slow = all.open(d, { write: async () => { await tick(30); return { ...d, rev: "r2" }; }, read: async () => d, show: async () => {}, fail: () => {}, idle: () => {} });
  slow.type(spots(d.form!)[0], "慢的", "r1");
  type("头");
  const done = all.flush();
  await tick(10);
  type("头尾");
  assert.equal(await done, true);
  assert.equal(f.answer, "头尾");
});

test("没写进、正在重读时又打的字，丢掉了也不写", async () => {
  const wrote: string[] = [];
  let broken = true;
  const doc = text([idea], "r1");
  const all = new Queues();
  const q = all.open(doc, {
    write: async (_, rev, op) => { if (broken) throw "忙"; wrote.push((op as { text: string }).text); return { ...doc, rev: `${rev}+` }; },
    read: async () => { await tick(20); throw "忙"; }, show: async () => {}, fail: () => {}, idle: () => {},
  });
  const [a] = spots(doc.form!);
  q.type(a, "甲", "r1");
  const done = q.flush();
  await tick(5);
  q.type(a, "甲乙", "r1");
  q.leave(a.id);
  q.drop([...q.spare, ...(q as unknown as { drafts: Map<string, never> }).drafts.values()][0]);
  broken = false;
  await done;
  assert.equal(await q.flush(), true);
  assert.deepEqual(wrote, []);
});

test("丢掉时还排着没写的，也不写了", async () => {
  const wrote: string[] = [];
  let broken = true;
  const doc = text([idea, { ...idea, n: 1, title: "另一条" }], "r1");
  const { q } = queue((rev, op) => { if (broken) throw "忙"; wrote.push((op as { text: string }).text); return `${rev}+`; }, () => { throw "忙"; });
  const [a, b] = spots(doc.form!);
  q.type(a, "甲", "r1");
  q.type(b, "乙", "r1");
  assert.equal(await q.flush(), false);
  broken = false;
  q.leave(a.id);
  q.drop(q.spare.find((d) => d.text === "乙")!);
  assert.equal(await q.flush(), true);
  assert.deepEqual(wrote, ["甲"]);
});
