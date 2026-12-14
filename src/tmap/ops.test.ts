import assert from "node:assert/strict";
import test from "node:test";
import { chipLabel, fieldEdit, foldTarget, pushLimited } from "./ops.ts";

test("多选收起展开算一次目标状态：有展开的就全收起，全收起才全展开", () => {
  assert.equal(foldTarget([{ folded: false }, { folded: true }]), true);
  assert.equal(foldTarget([{ folded: false }, { folded: false }]), true);
  assert.equal(foldTarget([{ folded: true }, { folded: true }]), false);
});

test("撤销栈最多 100 步，超了丢最早的", () => {
  const stack: number[] = [];
  for (let step = 1; step <= 105; step++) pushLimited(stack, step, 100);
  assert.equal(stack.length, 100);
  assert.equal(stack[0], 6);
  assert.equal(stack.at(-1), 105);
});

test("字段小窗：值没变不提交，标签按行或顿号拆开", () => {
  assert.equal(fieldEdit("标签", "研究、方法", "研究、方法"), undefined);
  assert.equal(fieldEdit("备注", "  原样的备注\n", "  原样的备注\n"), undefined);
  assert.deepEqual(fieldEdit("标签", "研究、方法", "研究、方法、史料"), ["研究", "方法", "史料"]);
  assert.deepEqual(fieldEdit("标签", "", "甲\n乙"), ["甲", "乙"]);
  assert.equal(fieldEdit("备注", "旧", "新"), "新");
});

test("书签名最多显示 12 个字，超了截断加省略号", () => {
  assert.equal(chipLabel("国富论"), "国富论");
  assert.equal(chipLabel("一二三四五六七八九十甲乙"), "一二三四五六七八九十甲乙");
  assert.equal(chipLabel("一二三四五六七八九十甲乙丙"), "一二三四五六七八九十甲…");
  assert.equal(chipLabel("𠀀".repeat(20)), `${"𠀀".repeat(11)}…`);
});
