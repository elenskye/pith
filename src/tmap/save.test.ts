import assert from "node:assert/strict";
import test from "node:test";
import { conflictNotice, MapSave, mapSaveConflict, saveDelay, type MapCopy, type SaveReason } from "./save.ts";

const immediate: SaveReason[] = ["switch", "leave", "blur", "hidden", "close"];
const never = {
  async read(): Promise<never> { throw new Error("unexpected read"); },
  show() { assert.fail("unexpected show"); },
  async keep(): Promise<never> { throw new Error("unexpected keep"); },
  say: assert.fail,
};

test("停手满三秒才存，切图、离页、失焦、隐藏和关窗立即存", () => {
  assert.equal(saveDelay(100, 3099, "idle"), 1);
  assert.equal(saveDelay(100, 3100, "idle"), 0);
  for (const reason of immediate) {
    assert.equal(saveDelay(100, 101, reason), 0);
    assert.equal(saveDelay(undefined, 3100, reason), null);
  }
});

test("一段编辑只写停手时的内容，恢复原样和没改时都不写", async (t) => {
  t.mock.timers.enable({ apis: ["Date", "setTimeout"] });
  let content = "原稿";
  const writes: string[] = [];
  const save = new MapSave(content, "1", {
    snapshot: () => content,
    async write(next) { writes.push(next); return String(writes.length + 1); },
    ...never,
  });
  content = "编";
  save.changed();
  t.mock.timers.tick(2900);
  content = "编辑";
  save.changed();
  t.mock.timers.tick(2999);
  assert.deepEqual(writes, []);
  t.mock.timers.tick(1);
  await save.flush("idle");
  assert.deepEqual(writes, ["编辑"]);

  content = "编辑又撤销";
  save.changed();
  content = "编辑";
  save.changed();
  t.mock.timers.tick(3000);
  await save.flush("leave");
  assert.deepEqual(writes, ["编辑"]);

  for (const reason of immediate) {
    content = reason;
    save.changed();
    await save.flush(reason);
    assert.equal(writes.at(-1), reason);
    await save.flush(reason);
  }
  assert.deepEqual(writes, ["编辑", ...immediate]);
});

test("正在写时切图，后续的内容带最新 stamp 写完才放行", async () => {
  let finishFirst!: (stamp: string) => void;
  const first = new Promise<string>((resolve) => { finishFirst = resolve; });
  let content = "初稿";
  const writes: [string, string][] = [];
  const save = new MapSave(content, "1", {
    snapshot: () => content,
    write(next, base) {
      writes.push([next, base]);
      return writes.length === 1 ? first : Promise.resolve("3");
    },
    ...never,
  });
  content = "改一";
  save.changed();
  const blur = save.flush("blur");
  content = "改二";
  save.changed();
  const switching = save.flush("switch");
  assert.deepEqual(writes, [["改一", "1"]]);
  finishFirst("2");
  assert.equal(await switching, true);
  assert.equal(await blur, true);
  assert.deepEqual(writes, [["改一", "1"], ["改二", "2"]]);
});

test("冲突时本地稿另存成冲突稿，等待重读期间打的字也进冲突稿，编辑器换成磁盘版", async () => {
  let content = "初稿";
  let finishRead!: (doc: { content: string; stamp: string }) => void;
  const kept: [string, MapCopy | undefined][] = [];
  const shown: string[] = [];
  const messages: string[] = [];
  const save = new MapSave(content, "1", {
    snapshot: () => content,
    async write(_next, base) {
      if (base === "1") throw mapSaveConflict;
      return "3";
    },
    read: () => new Promise((resolve) => { finishRead = resolve; }),
    show(doc) { shown.push(doc.content); content = doc.content; },
    async keep(next, copy) {
      kept.push([next, copy]);
      if (!copy) content += "，又打一句";
      return { name: "导图 冲突稿", stamp: String(kept.length) };
    },
    say(message) { messages.push(message); },
  });
  content = "本地编辑";
  save.changed();
  const switching = save.flush("switch");
  await new Promise((resolve) => setTimeout(resolve));
  content = "本地编辑，等待中";
  finishRead({ content: "外部改稿", stamp: "2" });
  assert.equal(await switching, false, "切图不能当成功");
  assert.deepEqual(kept, [
    ["本地编辑，等待中", undefined],
    ["本地编辑，等待中，又打一句", { name: "导图 冲突稿", stamp: "1" }],
  ]);
  assert.deepEqual(shown, ["外部改稿"]);
  assert.deepEqual(messages, [conflictNotice("导图 冲突稿")]);
  assert.equal(save.dirty, false);

  content = "重读后编辑";
  save.changed();
  assert.equal(await save.flush("close"), true);
});

test("磁盘变了而本地没改：安静重读；本地有改动：走冲突稿；戳没变什么也不做", async () => {
  let content = "初稿";
  let disk = { content: "初稿", stamp: "1" };
  const shown: string[] = [];
  const kept: string[] = [];
  const save = new MapSave(content, "1", {
    snapshot: () => content,
    async write() { return "9"; },
    async read() { return disk; },
    show(doc) { shown.push(doc.content); content = doc.content; },
    async keep(next) { kept.push(next); return { name: "冲突稿", stamp: "1" }; },
    say() {},
  });
  await save.check();
  assert.deepEqual(shown, []);
  disk = { content: "外部一", stamp: "2" };
  await save.check();
  assert.deepEqual(shown, ["外部一"]);
  assert.deepEqual(kept, []);

  content = "本地改";
  save.changed();
  disk = { content: "外部二", stamp: "3" };
  await save.check();
  assert.deepEqual(kept, ["本地改"]);
  assert.deepEqual(shown, ["外部一", "外部二"]);
});

test("离开时写盘失败：留着定住的内容，下次 flush 再写；关掉后旧定时器不再写", async (t) => {
  t.mock.timers.enable({ apis: ["Date", "setTimeout"] });
  let content = "初稿";
  let broken = true;
  const writes: [string, string][] = [];
  const messages: string[] = [];
  const save = new MapSave(content, "1", {
    snapshot: () => content,
    async write(next, base) {
      if (broken) throw "Studio 写不进去。";
      writes.push([next, base]);
      return "2";
    },
    ...never,
    say(message) { messages.push(message); },
  });
  content = "离开前的改动";
  save.changed();
  save.close();
  content = "编辑器已销毁";
  assert.equal(await save.flush("leave"), false);
  assert.equal(save.dirty, true);
  assert.deepEqual(messages, ["Studio 写不进去。"]);

  t.mock.timers.tick(5000);
  await save.flush("idle");
  assert.deepEqual(writes, [], "关掉后定时器和 idle 都不写");

  broken = false;
  assert.equal(await save.flush("leave"), true);
  assert.deepEqual(writes, [["离开前的改动", "1"]]);
  assert.equal(save.dirty, false);
});

test("三秒自动存不带没提交的字，离开时带上", async (t) => {
  t.mock.timers.enable({ apis: ["Date", "setTimeout"] });
  const writes: string[] = [];
  const save = new MapSave("原稿", "1", {
    snapshot: (draft) => draft ? "原稿+正在改" : "原稿",
    async write(next) { writes.push(next); return "2"; },
    ...never,
  });
  save.changed();
  t.mock.timers.tick(3000);
  await save.flush("idle");
  assert.deepEqual(writes, []);
  save.changed();
  await save.flush("leave");
  assert.deepEqual(writes, ["原稿+正在改"]);
});
