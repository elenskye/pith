import assert from "node:assert/strict";
import test from "node:test";
import { flushAll, onFlush } from "./flush.ts";

test("退出前跑完全部登记的存盘函数，出错的不挡别的，注销后不再跑", async () => {
  const ran: string[] = [];
  const offA = onFlush(() => { ran.push("a"); throw new Error("坏了"); });
  const offB = onFlush(async () => { await new Promise((resolve) => setTimeout(resolve, 5)); ran.push("b"); });
  const offC = onFlush(() => Promise.reject(new Error("也坏了")));
  await flushAll();
  assert.deepEqual(ran.sort(), ["a", "b"]);
  offA(); offB(); offC();
  ran.length = 0;
  await flushAll();
  assert.deepEqual(ran, []);
});
