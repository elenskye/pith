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

test("小窗挡住已经在路上的重读，提交走冲突稿，取消后补查", async () => {
  let content = "原稿";
  let finishRead!: (doc: { content: string; stamp: string }) => void;
  let reads = 0;
  let disk = { content: "外改", stamp: "2" };
  const kept: string[] = [];
  const save = new MapSave(content, "1", {
    ...never,
    snapshot: () => content,
    write: async () => assert.fail("unexpected write"),
    read: () => ++reads === 1 ? new Promise((resolve) => { finishRead = resolve; }) : Promise.resolve(disk),
    show(doc) { content = doc.content; },
    async keep(next) { kept.push(next); return { name: "冲突稿", stamp: "1" }; },
    say() {},
  });
  const checking = save.check();
  save.setFieldOpen(true);
  finishRead(disk);
  await checking;
  await save.check();
  assert.equal(reads, 1);
  assert.equal(content, "原稿");

  content = "小窗提交";
  save.changed();
  await save.setFieldOpen(false);
  assert.deepEqual(kept, ["小窗提交"]);
  assert.equal(content, "外改");

  disk = { content: "又外改", stamp: "3" };
  save.setFieldOpen(true);
  await save.check();
  assert.equal(content, "外改");
  await save.setFieldOpen(false);
  assert.equal(content, "又外改");
  assert.deepEqual(kept, ["小窗提交"]);
});

test("冲突稿写到一半打开小窗，补查时更新同一张，SVG 路径原样", async () => {
  const image = "xap:resources/插图/原图.svg";
  const draft = (title: string) => JSON.stringify({ title, image });
  let content = draft("原稿");
  let finishKeep!: (copy: MapCopy) => void;
  const kept: [string, MapCopy | undefined][] = [];
  const copy = { name: "导图 冲突稿", stamp: "1" };
  const save = new MapSave(content, "1", {
    ...never,
    snapshot: () => content,
    write: async () => { throw mapSaveConflict; },
    read: async () => ({ content: "磁盘稿", stamp: "2" }),
    show(doc) { content = doc.content; },
    keep(next, existing) {
      kept.push([next, existing]);
      if (existing) return Promise.resolve({ ...existing, stamp: "2" });
      return new Promise((resolve) => { finishKeep = resolve; });
    },
    say() {},
  });
  content = draft("本地改");
  save.changed();
  const flushing = save.flush("blur");
  await new Promise((resolve) => setImmediate(resolve));
  save.setFieldOpen(true);
  finishKeep(copy);
  assert.equal(await flushing, false);
  assert.equal(content, draft("本地改"));
  content = draft("小窗提交");
  save.changed();
  await save.setFieldOpen(false);
  assert.deepEqual(kept, [[draft("本地改"), undefined], [draft("小窗提交"), copy]]);
  assert.equal(content, "磁盘稿");
});

test("排在冲突处理前后进锁的显式操作都停下，idle 和下一次操作照常", async () => {
  let content = "原稿";
  let finishKeep!: (copy: MapCopy) => void;
  const save = new MapSave(content, "1", {
    ...never,
    snapshot: () => content,
    write: async () => assert.fail("unexpected write"),
    read: async () => ({ content: "外改", stamp: "2" }),
    show(doc) { content = doc.content; },
    keep: () => new Promise((resolve) => { finishKeep = resolve; }),
    say() {},
  });
  content = "本地改";
  save.changed();
  const checking = save.check();
  const queuedBefore = save.flush("switch");
  await new Promise((resolve) => setImmediate(resolve));
  const queuedDuring = Promise.all([save.flush("export"), save.flush("leave"), save.flush("close"), save.flush("idle")]);
  finishKeep({ name: "冲突稿", stamp: "1" });
  await checking;
  assert.equal(await queuedBefore, false);
  assert.deepEqual(await queuedDuring, [false, false, false, true]);
  assert.equal(await save.flush("switch"), true);
});

test("离页快照抛错时停掉定时器，交回存盘失败", async (t) => {
  t.mock.timers.enable({ apis: ["Date", "setTimeout"] });
  const messages: string[] = [];
  const save = new MapSave("原稿", "1", {
    ...never,
    snapshot: () => { throw "打不开"; },
    write: async () => assert.fail("unexpected write"),
    say(message) { messages.push(message); },
  });
  save.changed();
  save.close();
  t.mock.timers.tick(3000);
  assert.deepEqual(messages, []);
  assert.equal(await save.flush("leave"), false);
  assert.equal(save.dirty, true);
  assert.deepEqual(messages, ["打不开"]);
});

test("安静重读用快照作基线，沿用磁盘戳，直接离页不写盘", async () => {
  let content = JSON.stringify({ title: "原稿" });
  const disk = { content: JSON.stringify({ title: "外改" }, null, 2), stamp: "2" };
  const writes: [string, string][] = [];
  const options = {
    ...never,
    snapshot: () => content,
    async write(next: string, base: string) { writes.push([next, base]); return "3"; },
    async read() { return disk; },
    show(doc: typeof disk) { content = JSON.stringify(JSON.parse(doc.content)); },
  };
  const save = new MapSave(content, "1", options);
  await save.check();
  save.close();
  assert.equal(await save.flush("leave"), true);
  assert.deepEqual(writes, []);

  content = JSON.stringify({ title: "原稿" });
  const edited = new MapSave(content, "1", options);
  await edited.check();
  content = JSON.stringify({ title: "重读后编辑" });
  edited.changed();
  assert.equal(await edited.flush("leave"), true);
  assert.deepEqual(writes, [[content, "2"]]);
});
