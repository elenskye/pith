import assert from "node:assert/strict";
import test from "node:test";
import { MapHistory } from "./ops.ts";
import { MapSave, conflictNotice, type SavedDoc } from "./save.ts";

type Tree = { title: string };

test("撤销栈带着正本走：撤回到哪一步，正本换回那一步的", () => {
  const history = new MapHistory<Tree, string>(100);
  let tree: Tree = { title: "原稿" };
  let original = "正本 0";
  history.record(tree, original);
  tree = { title: "站主改" };
  history.adopt(tree, original, 1);
  tree = { title: "AI 改" };
  original = "正本 1";
  let back = history.undo(tree, original)!;
  assert.deepEqual(back, { tree: { title: "站主改" }, original: "正本 0" });
  back = history.undo(back.tree, back.original)!;
  assert.deepEqual(back, { tree: { title: "原稿" }, original: "正本 0" });
  assert.equal(history.undo(back.tree, back.original), undefined);
  let again = history.redo(back.tree, back.original)!;
  again = history.redo(again.tree, again.original)!;
  assert.deepEqual(again, { tree: { title: "AI 改" }, original: "正本 1" });
  assert.equal(history.redo(again.tree, again.original), undefined);
});

test("同一回 AI 连着写几次只算一步；中间站主改过、撤过，或换了一回，就另起一步", () => {
  const history = new MapHistory<Tree, string>(100);
  const start = { title: "原稿" };
  history.adopt(start, "正本 0", 7);
  history.adopt({ title: "AI 一" }, "正本 1", 7);
  const step = history.undo({ title: "AI 二" }, "正本 2")!;
  assert.deepEqual(step, { tree: start, original: "正本 0" });
  assert.equal(history.undo(step.tree, step.original), undefined, "一步就回到 AI 改之前");

  const other = new MapHistory<Tree, string>(100);
  other.adopt({ title: "原稿" }, "正本 0", 1);
  other.record({ title: "AI 一" }, "正本 1");
  other.adopt({ title: "站主改" }, "正本 1", 1);
  other.adopt({ title: "AI 二" }, "正本 2", 2);
  let n = 0;
  let at: { tree: Tree; original: string } | undefined = { tree: { title: "AI 三" }, original: "正本 3" };
  while ((at = other.undo(at.tree, at.original))) n++;
  assert.equal(n, 4);
});

/** 一个只认字的编辑器：树就是一句话，撤销栈照编辑器的接法接上存盘 */
function editor(start: string) {
  const history = new MapHistory<Tree, string>(100);
  const state = { tree: { title: start }, original: `正本：${start}` };
  return {
    state,
    history,
    show(doc: SavedDoc, round?: string) {
      if (round !== undefined) history.adopt(state.tree, state.original, round);
      else history.clear();
      state.tree = { title: doc.content };
      state.original = `正本：${doc.content}`;
    },
    move(way: "undo" | "redo") {
      const next = history[way](state.tree, state.original);
      if (!next) return false;
      state.tree = next.tree;
      state.original = next.original;
      return true;
    },
  };
}

test("AI 的一回改动（写了两次）安静换进来，一次 ⌘Z 全回去、照常存盘，⌘⇧Z 再回来", async () => {
  const ed = editor("原稿");
  let disk = { content: "原稿", stamp: "1" };
  const writes: [string, string][] = [];
  const save = new MapSave("原稿", "1", {
    snapshot: () => ed.state.tree.title,
    async write(next, base) {
      if (base !== disk.stamp) throw "导图在别处改过，已重新读。";
      writes.push([next, base]);
      disk = { content: next, stamp: String(Number(base) + 1) };
      return disk.stamp;
    },
    async read() { return disk; },
    show: ed.show,
    async keep() { return assert.fail("不该有冲突稿"); },
    say: assert.fail,
  });
  save.receiveAiWrites([{ round: "一", stamps: ["2"] }]);
  disk = { content: "AI 加了两枝", stamp: "2" };
  await save.check();
  save.receiveAiWrites([{ round: "一", stamps: ["2", "3"] }]);
  disk = { content: "AI 加了两枝、改了字号", stamp: "3" };
  await save.check();
  assert.equal(ed.state.tree.title, "AI 加了两枝、改了字号");
  assert.equal(save.dirty, false, "磁盘上就是这一版，不存");
  assert.deepEqual(writes, []);

  assert.equal(ed.move("undo"), true);
  assert.deepEqual(ed.state, { tree: { title: "原稿" }, original: "正本：原稿" });
  save.changed();
  assert.equal(await save.flush("leave"), true);
  assert.deepEqual(writes, [["原稿", "3"]], "撤了照常存盘，戳是 AI 写完那一版的");
  assert.equal(ed.move("undo"), false, "AI 那一回只占一步");

  assert.equal(ed.move("redo"), true);
  assert.deepEqual(ed.state.tree, { title: "AI 加了两枝、改了字号" });
  assert.equal(ed.state.original, "正本：AI 加了两枝、改了字号");
  save.changed();
  assert.equal(await save.flush("leave"), true);
  assert.deepEqual(writes.at(-1), ["AI 加了两枝、改了字号", "4"]);
});

test("AI 写的时候站主也在改：照冲突稿的规矩，撤销栈从头来", async () => {
  const ed = editor("原稿");
  const kept: string[] = [];
  const messages: string[] = [];
  const save = new MapSave("原稿", "1", {
    snapshot: () => ed.state.tree.title,
    write: async () => assert.fail("不该写"),
    async read() { return { content: "AI 改", stamp: "2" }; },
    show: ed.show,
    async keep(next) { kept.push(next); return { name: "读书 冲突稿", stamp: "1" }; },
    say(message) { messages.push(message); },
  });
  save.receiveAiWrites([{ round: "一", stamps: ["2"] }]);
  ed.history.record(ed.state.tree, ed.state.original);
  ed.state.tree = { title: "站主没存的改动" };
  save.changed();
  await save.check();
  assert.deepEqual(kept, ["站主没存的改动"]);
  assert.deepEqual(messages, [conflictNotice("读书 冲突稿")]);
  assert.equal(ed.state.tree.title, "AI 改");
  assert.equal(ed.move("undo"), false, "冲突稿那样换进来的不能撤回本地稿");
});

for (const { label, changes, undo } of [
  { label: "同一画布开两次小窗各改一回，要撤两步", changes: [
    { content: "第一次", stamp: "2", round: "session-a:1" },
    { content: "第二次", stamp: "3", round: "session-b:1" },
  ], undo: ["第一次", "原稿"] },
  { label: "等回答时外部写入，走 load", changes: [
    { content: "AI 改", stamp: "2", round: "session-a:1" },
    { content: "外部改", stamp: "3", round: "session-a:1", external: true },
  ], undo: [] },
  { label: "点评时外部写入，走 load", changes: [
    { content: "外部改", stamp: "2", round: "session-a:1", external: true },
  ], undo: [] },
  { label: "字段面板推迟查戳，答完关小窗后补查仍算一步", changes: [
    { content: "AI 改", stamp: "2", round: "session-a:1", defer: true },
  ], undo: ["原稿"] },
]) {
  test(label, async () => {
    const ed = editor("原稿");
    let disk: SavedDoc = { content: "原稿", stamp: "1" };
    const save = new MapSave("原稿", "1", {
      snapshot: () => ed.state.tree.title,
      async read() { return disk; },
      show: ed.show,
      async write() { return assert.fail("不该保存"); },
      async keep() { return assert.fail("不该有冲突稿"); },
      say: assert.fail,
    });
    for (const { round, external, defer, ...next } of changes) {
      if (defer) save.setFieldOpen(true);
      disk = next;
      const writes = [{ round, stamps: external ? [] : [disk.stamp] }];
      save.readAiWrites = async () => writes;
      await save.check();
      if (defer) {
        assert.equal(ed.state.tree.title, "原稿");
        save.receiveAiWrites(writes);
      }
      save.readAiWrites = undefined;
      if (defer) await save.setFieldOpen(false);
      assert.equal(ed.state.tree.title, disk.content);
    }
    const titles = [];
    while (ed.move("undo")) titles.push(ed.state.tree.title);
    assert.deepEqual(titles, undo);
  });
}
