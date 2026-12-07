/// <reference types="node" />
// 插件小窗的流程图：怎么摆、技能里一节怎么取
import { test } from "node:test";
import assert from "node:assert/strict";
import type { FlowNode } from "@/shared/ipc";
import { FLOW, layoutFlow, sectionOf, stepWidth } from "./flowLayout.ts";

const step = (heading: string): FlowNode => ({ kind: "step", skill: "research:survey", heading });
/** 「调查」那张：问 拆 找 读 写 审，要改就回到写，否则留 */
const SURVEY: FlowNode[] = [...["问", "拆", "找", "读", "写", "审"].map(step), { kind: "branch", label: "要改", yes: [{ kind: "back", to: "写" }], no: [] }, step("留")];

test("一条主线从左往右，判断是菱形，回头的线拱回那一步的头顶", () => {
  const l = layoutFlow(SURVEY);
  assert.deepEqual(l.boxes.map((b) => b.label), ["问", "拆", "找", "读", "写", "审", "要改", "留"]);
  assert.ok(l.boxes.every((b) => b.y === 0), "都在主线上");
  for (let i = 1; i < l.boxes.length; i++) assert.equal(l.boxes[i].x, l.boxes[i - 1].x + l.boxes[i - 1].w + FLOW.gap);
  assert.equal(l.boxes[6].kind, "branch");
  // 线：七段接节点的，一道拱回去的（最后长出来）
  const back = l.segs.filter((s) => s.back);
  assert.equal(back.length, 1);
  assert.equal(l.segs.length, 8);
  assert.equal(back[0].order, l.last - 1);
  const write = l.boxes[4];
  assert.ok(back[0].d.includes(` ${write.x + write.w / 2} ${write.y - write.h / 2 - 3}`), back[0].d);
  // 弧在图里：viewBox 比弧还高
  const peak = Math.min(...[...back[0].d.matchAll(/C[\d.-]+ ([\d.-]+)/g)].map((m) => Number(m[1])));
  assert.ok(l.view.y < 0.75 * peak, `${l.view.y} ${peak}`);
  assert.deepEqual(l.tags.map((t) => t.text), ["否", "是"]);
  // 先后：节点和进它的线交替，序号不重
  const orders = [...l.boxes.map((b) => b.order), ...l.segs.map((s) => s.order)];
  assert.equal(new Set(orders).size, orders.length);
});

test("两支都走完的在后面汇合；「是」那支在上面一道", () => {
  const l = layoutFlow([step("甲"), { kind: "branch", label: "够", yes: [step("乙")], no: [step("丙"), step("丁")] }, step("戊")]);
  const at = (s: string) => l.boxes.find((b) => b.label === s)!;
  assert.equal(at("乙").y, -FLOW.lane);
  assert.equal(at("丙").y, 0);
  assert.ok(at("戊").x > at("丁").x && at("戊").x > at("乙").x, "汇合点在两支后面");
  // 戊有两根进来的线
  assert.equal(l.segs.filter((s) => s.key.startsWith(at("戊").key + "-in")).length, 2);
  assert.ok(l.view.y <= -FLOW.lane - FLOW.r, "上面那一道在图里");
});

test("字多的步骤是胶囊；空的图什么都没有", () => {
  assert.equal(stepWidth("问"), FLOW.r * 2);
  assert.ok(stepWidth("先问清楚") > FLOW.r * 2);
  const l = layoutFlow([]);
  assert.equal(l.boxes.length + l.segs.length, 0);
});

test("技能里一节：到下一个同级的小标题为止，下级的小标题算在里面", () => {
  const body = "# 深度调研\n\n开头。\n\n## 问\n\n先问。\n\n## 写\n\n写报告。\n\n### 不要这样写\n\n- 空话\n\n## 留\n\n存好。";
  assert.equal(sectionOf(body, "问"), "先问。");
  assert.equal(sectionOf(body, "写"), "写报告。\n\n### 不要这样写\n\n- 空话");
  assert.equal(sectionOf(body, "留"), "存好。");
  assert.equal(sectionOf(body, "没有"), "");
});
