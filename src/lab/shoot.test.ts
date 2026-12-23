import assert from "node:assert/strict";
import { test } from "node:test";
import { shoot, type Seen, type Shot } from "./shoot.ts";

const seen = (rev: string, round: number): Seen => ({ rev, values: { a: round }, step: 0, round });

/** 一个会变的实验：`disk` 是磁盘上的版本，后端照它核 */
function stage() {
  const it = {
    rev: "一", disk: "一", now: seen("一", 20) as Seen | null, sent: [] as Seen[],
    save: (shot: Shot) => shoot(shot, {
      rev: () => it.rev, now: () => it.now,
      send: async (at) => {
        if (at.rev !== it.disk) throw "实验刚改过。";
        it.sent.push(at);
      },
      reread: async () => { it.rev = it.disk; },
    }),
  };
  return it;
}

test("存的是点相机时那一组，写心得时推演走到哪都不管", async () => {
  const it = stage();
  const shot: Shot = { at: it.now, text: "" };
  it.now = seen("一", 50);
  await it.save(shot);
  assert.deepEqual(it.sent, [seen("一", 20)]);
});

test("写心得时实验换了：不存，再存一次存的是新的一版", async () => {
  const it = stage();
  const shot: Shot = { at: it.now, text: "" };
  it.rev = it.disk = "二";
  it.now = null;
  await assert.rejects(it.save(shot), (e) => e === "实验刚改过。");
  await assert.rejects(it.save(shot), (e) => e === "实验刚改过。", "新的一版还没画出来");
  it.now = seen("二", 0);
  await it.save(shot);
  assert.deepEqual(it.sent, [seen("二", 0)]);
});

test("磁盘上换了、界面还不知道：后端退回，重读后下一次存新的；别的错还存原来那一组", async () => {
  const it = stage();
  const shot: Shot = { at: it.now, text: "" };
  it.disk = "二";
  await assert.rejects(it.save(shot), (e) => e === "实验刚改过。");
  assert.equal(shot.at, null);

  const other = stage();
  const same: Shot = { at: other.now, text: "" };
  await assert.rejects(shoot(same, { rev: () => "一", now: () => other.now, send: async () => { throw "磁盘满了"; }, reread: async () => {} }), (e) => e === "磁盘满了");
  assert.deepEqual(same.at, seen("一", 20));
});
