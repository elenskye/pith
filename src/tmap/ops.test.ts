import assert from "node:assert/strict";
import test from "node:test";
import { alignableStructure, chipLabel, editResult, fieldEdit, foldTarget, inkOn, pushLimited, resolveReloadSelection, visibleTopics } from "./ops.ts";
import { newTopic } from "./xmind.ts";

test("切图期间放弃迟到的编辑结果和错误，新会话照常", async () => {
  const leaving = new AbortController();
  let finish!: (value: string) => void;
  let fail!: (error: Error) => void;
  const image = editResult(leaving.signal, () => new Promise<string>((resolve) => { finish = resolve; }));
  const picker = editResult(leaving.signal, () => new Promise<string>((_resolve, reject) => { fail = reject; }));
  leaving.abort();
  finish("已解码");
  fail(new Error("图片打不开"));
  assert.deepEqual(await Promise.all([image, picker]), [undefined, undefined]);
  assert.equal(await editResult(leaving.signal, async () => assert.fail("旧会话不再发请求")), undefined);
  const current = new AbortController().signal;
  assert.equal(await editResult(current, async () => "已解码"), "已解码");
  await assert.rejects(editResult(current, async () => { throw new Error("图片打不开"); }), /图片打不开/);
});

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

test("填了色的主题：平常的字色不够清楚才换，换成反差最大的；认不出的底色照平常的", () => {
  const text = "#353534", page = "#f6f5f1", secondary = "#4a4a46";
  assert.equal(inkOn("#4256a6", secondary, [page, text]), page);
  assert.equal(inkOn("#ebe8e3", secondary, [page, text]), secondary);
  assert.equal(inkOn("#fdd583", page, [page, text]), text);
  // 暗色：字是浅的，图表色是浅的 → 换成深的纸色
  assert.equal(inkOn("#acb8fe", "#dcd9d2", ["#1d1c1a", "#efede8"]), "#1d1c1a");
  assert.equal(inkOn("transparent", secondary, [page, text]), secondary);
  assert.equal(inkOn("none", secondary, [page, text]), secondary);
});

test("同级对齐在组织图、时间线、鱼骨图下不可用，其余结构可用", () => {
  for (const ok of ["right", "left", "brace", "map"] as const) assert.equal(alignableStructure(ok), true);
  for (const off of ["org", "time", "timeline", "fish"] as const) assert.equal(alignableStructure(off), false);
});

test("换进磁盘版后保留可见的旧选中，删掉、收起或换画布时退回中心主题", () => {
  const root = newTopic("中心");
  const open = newTopic("展开枝");
  const visibleChild = newTopic("可见子主题");
  open.attached.push(visibleChild);
  const folded = newTopic("收起枝");
  folded.folded = true;
  const hiddenChild = newTopic("收起下子主题");
  const hiddenSummary = newTopic("收起下概要");
  const detachedUnderFolded = newTopic("收起枝游离主题");
  folded.attached.push(hiddenChild);
  folded.summaries.push({ id: "fs", topicId: hiddenSummary.uid, range: "(0,0)" });
  folded.summary.push(hiddenSummary);
  folded.detached.push(detachedUnderFolded);
  const validSummary = newTopic("有效概要");
  const invalidSummary = newTopic("越界概要");
  root.attached.push(open, folded);
  root.summaries.push(
    { id: "s1", topicId: validSummary.uid, range: "(0,1)" },
    { id: "s2", topicId: invalidSummary.uid, range: "(0,9)" },
  );
  root.summary.push(validSummary, invalidSummary);

  const visible = visibleTopics(root);
  assert.equal(visible.has(root.uid), true);
  assert.equal(visible.has(visibleChild.uid), true);
  assert.equal(visible.has(validSummary.uid), true);
  assert.equal(visible.has(detachedUnderFolded.uid), true);
  assert.equal(visible.has(hiddenChild.uid), false);
  assert.equal(visible.has(hiddenSummary.uid), false);
  assert.equal(visible.has(invalidSummary.uid), false);

  assert.deepEqual(resolveReloadSelection([visibleChild.uid, "已删"], visible, root.uid, true), [visibleChild.uid]);
  assert.deepEqual(resolveReloadSelection(["本地新建"], visible, root.uid, true), [root.uid]);
  assert.deepEqual(resolveReloadSelection([hiddenChild.uid], visible, root.uid, true), [root.uid]);
  assert.deepEqual(resolveReloadSelection([], visible, root.uid, true), [root.uid]);
  assert.deepEqual(resolveReloadSelection([visibleChild.uid], visible, root.uid, false), [root.uid]);
});
