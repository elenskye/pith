/// <reference types="node" />
// 反方块的纯函数（3.4.0 第 4 期）
import { test } from "node:test";
import assert from "node:assert/strict";
import { offersAgain } from "./rebut.ts";

const one = [{ round: 1 }];

test("again shows only on the last reply, with rebuttals, while nothing is running", () => {
  assert.equal(offersAgain(2, 3, false, one), true);
  assert.equal(offersAgain(1, 3, false, one), false, "不是最后一条");
  assert.equal(offersAgain(2, 3, true, one), false, "正在答");
  assert.equal(offersAgain(2, 3, false, []), false, "没有反方块");
  assert.equal(offersAgain(2, 3, false, undefined), false, "旧回答没有这一项");
});
