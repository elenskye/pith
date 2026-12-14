import assert from "node:assert/strict";
import test from "node:test";
import { MapSave, mapSaveConflict, saveDelay, type SaveReason } from "./save.ts";

const immediate: SaveReason[] = ["switch", "leave", "blur", "hidden", "close"];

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
    async reload() { throw new Error("unexpected reload"); },
    say: assert.fail,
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
    async reload() { throw new Error("unexpected reload"); },
    say: assert.fail,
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

test("冲突重读正本，后续编辑使用重读的 stamp", async () => {
  let content = "初稿";
  const writes: [string, string][] = [];
  const messages: string[] = [];
  const save = new MapSave(content, "1", {
    snapshot: () => content,
    async write(next, base) {
      writes.push([next, base]);
      if (base === "1") throw mapSaveConflict;
      return "3";
    },
    async reload() {
      content = "外部改稿";
      return { content, stamp: "2" };
    },
    say(message) { messages.push(message); },
  });
  content = "本地编辑";
  save.changed();
  assert.equal(await save.flush("hidden"), true);
  assert.equal(content, "外部改稿");
  assert.deepEqual(messages, [mapSaveConflict]);

  content = "重读后编辑";
  save.changed();
  await save.flush("close");
  assert.deepEqual(writes, [["本地编辑", "1"], ["重读后编辑", "2"]]);
});
