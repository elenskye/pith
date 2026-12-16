/// <reference types="node" />
// 设置页的时间和数字框的小函数
import { test } from "node:test";
import assert from "node:assert/strict";
import { clampTo, localDate, localMinute } from "./format.ts";

test("UTC 的 ISO 按本机时区显示，认不出的原样", () => {
  assert.equal(localMinute(new Date(2026, 11, 16, 20, 54, 30).toISOString()), "12-16 20:54");
  assert.equal(localDate(new Date(2026, 0, 1, 0, 30).toISOString()), "2026-01-01");
  assert.equal(localMinute("昨天"), "昨天");
  assert.equal(localDate("2026-11-10 坏的"), "2026-11-10");
});

test("数字框夹到后端给的范围，取整的四舍五入，不是数的交回 null", () => {
  assert.equal(clampTo("0.13", [1, 50]), 1);
  assert.equal(clampTo("88", [1, 50]), 50);
  assert.equal(clampTo("12.5", [1, 50]), 12.5);
  assert.equal(clampTo("4.6", [5, 200], true), 5);
  assert.equal(clampTo("40.4", [5, 200], true), 40);
  assert.equal(clampTo("", [1, 50]), null);
  assert.equal(clampTo("abc", [1, 50]), null);
});
