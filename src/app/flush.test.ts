import assert from "node:assert/strict";
import test from "node:test";
import { flushAll, onFlush } from "./flush.ts";

test("退出前跑完全部登记的存盘函数，出错的不挡别的，注销后不再跑", async () => {
  const ran: string[] = [];
  const offA = onFlush(() => { ran.push("a"); throw new Error("坏了"); });
  const offB = onFlush(async () => { await new Promise((resolve) => setTimeout(resolve, 5)); ran.push("b"); });
  const offC = onFlush(() => Promise.reject(new Error("也坏了")));
  assert.equal(await flushAll(), false);
  assert.deepEqual(ran.sort(), ["a", "b"]);
  offA(); offB(); offC();
  ran.length = 0;
  assert.equal(await flushAll(), true);
  assert.deepEqual(ran, []);
});

test("退出回执区分存盘失败、成功和没有改动", async () => {
  const offA = onFlush(() => Promise.resolve(false));
  const offB = onFlush(() => true);
  const offC = onFlush(() => {});
  try {
    assert.equal(await flushAll(), false);
    offA();
    assert.equal(await flushAll(), true);
  } finally { offA(); offB(); offC(); }
});
