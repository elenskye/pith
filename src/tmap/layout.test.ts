import assert from "node:assert/strict";
import test from "node:test";
import { avoidObstacles, avoidShift, balanceSides, balanceSplit, branchBox, placeDetached, type Box } from "./layout.ts";

test("枝的外框跳过绝对定位后代和游离主题，也跳过它们的子树", () => {
  const ordinary = { left: 90, top: 20, width: 40, height: 15, children: [], getData: () => undefined };
  const positioned = { ...ordinary, left: 180, children: [{ ...ordinary, left: 260 }], getData: (key: string) => key === "pithPosition" };
  const detached = { ...ordinary, top: -200, getData: (key: string) => key === "pithDetached" };
  const moving = { ...positioned, left: 0, top: 0, width: 100, height: 50, children: [ordinary, positioned, detached] };
  assert.deepEqual(branchBox(moving), { left: 0, top: 0, right: 130, bottom: 50 });
  assert.equal(avoidShift(branchBox(moving), [{ left: 170, top: 30, right: 270, bottom: 80 }], "y", 8), 0);
});

test("自动平衡：前一段在右、后一段在左，找两边高度差最小的分界", () => {
  assert.equal(balanceSplit([], 10), 0);
  assert.equal(balanceSplit([40], 10), 1, "只有一枝放右边");
  assert.equal(balanceSplit([40, 40], 10), 1);
  assert.equal(balanceSplit([40, 40, 40, 40], 10), 2);
  assert.equal(balanceSplit([300, 40, 40, 40], 10), 1, "第一枝很高，右边只放它");
  assert.equal(balanceSplit([40, 40, 40, 300], 10), 3, "最后一枝很高，左边只放它");
  // 右 100+10+100=210 对 左 200；右 100 对 左 100+10+200=310
  assert.equal(balanceSplit([100, 100, 200], 10), 2);
  assert.equal(balanceSplit([10, 30, 10], 10), 2, "一样平时右边多放");
  assert.equal(balanceSplit([20, 20, 20], 10), 2, "三枝一样高，右二左一");
});

test("自动平衡的左右：逆时针的前一段在左", () => {
  assert.deepEqual(balanceSides([40, 40, 40, 40], 10), ["right", "right", "left", "left"]);
  assert.deepEqual(balanceSides([40, 40, 40, 40], 10, true), ["left", "left", "right", "right"]);
  assert.deepEqual(balanceSides([300, 40, 40, 40], 10), ["right", "left", "left", "left"]);
});

const box = (left: number, top: number, width: number, height: number): Box => ({ left, top, right: left + width, bottom: top + height });

test("避让：不重叠不挪", () => {
  assert.equal(avoidShift(box(0, 0, 100, 50), [box(200, 0, 100, 50)], "y", 8), 0);
  assert.equal(avoidShift(box(0, 0, 100, 50), [], "x", 8), 0);
});

test("避让：沿垂直于拖动方向推到最近的不重叠处", () => {
  // 横着拖下来压住下半边：往下推比往上推近
  assert.equal(avoidShift(box(0, 30, 100, 50), [box(0, 0, 100, 50)], "y", 8), 28);
  // 压住上半边：往上推
  assert.equal(avoidShift(box(0, -30, 100, 50), [box(0, 0, 100, 50)], "y", 8), -28);
  // 正好一样远时往下推
  assert.equal(avoidShift(box(0, 0, 100, 50), [box(0, 0, 100, 50)], "y", 8), 58);
  // 竖着拖：左右推
  assert.equal(avoidShift(box(80, 0, 100, 50), [box(0, 0, 100, 50)], "x", 8), 28);
});

test("避让：推开一个又撞上另一个时接着找，挑总距离最近的空位", () => {
  // 往下 48 会撞第二个、越过它要 108；往上 58 就空了
  assert.equal(avoidShift(box(0, 10, 100, 40), [box(0, 0, 100, 50), box(0, 60, 100, 50)], "y", 8), -58);
  // 上面也堵着：往下越过第二个
  assert.equal(avoidShift(box(0, 45, 100, 20), [box(0, -100, 100, 90), box(0, 0, 100, 50), box(0, 70, 100, 50)], "y", 8), 83);
});

test("避让：另一轴上不相交的不算", () => {
  assert.equal(avoidShift(box(0, 10, 100, 50), [box(300, 0, 100, 200), box(0, 0, 100, 50)], "y", 8), 48);
});

test("放下避让的障碍涵盖同枝兄弟、父主题和其他枝里独立定位的后代", () => {
  type TestNode = { left: number; top: number; width: number; height: number; children: TestNode[]; getData(key: string): unknown };
  const node = (left: number, top: number, width: number, height: number, children: TestNode[] = [], tag?: "pithPosition" | "pithDetached"): TestNode => ({
    left, top, width, height, children, getData: (key: string) => key === tag,
  });
  const sibling = node(200, 0, 100, 40);
  const moving = node(200, 20, 100, 40, [], "pithPosition");
  const freeInOther = node(350, 20, 100, 40, [], "pithPosition");
  const branch1 = node(80, 0, 80, 40, [sibling, moving]);
  const branch2 = node(80, 120, 80, 40, [freeInOther]);
  const root = node(0, 40, 60, 40, [branch1, branch2]);

  // 二级主题压住同枝兄弟：往下方推开
  const obstaclesForSub = avoidObstacles(root, moving);
  assert.equal(avoidShift(branchBox(moving), obstaclesForSub, "y", 6), 26);

  // 压住父主题也能避开
  const onParent = node(80, 15, 80, 40, [], "pithPosition");
  const parent = node(80, 0, 80, 40, [onParent]);
  const root2 = node(0, 0, 60, 40, [parent]);
  assert.equal(avoidShift(branchBox(onParent), avoidObstacles(root2, onParent), "y", 6), 31);

  // 拖一级枝压住另一枝里独立定位的二级主题：也能躲开
  const draggedBranch = node(350, 30, 100, 40, [], "pithPosition");
  const root3 = node(0, 40, 60, 40, [draggedBranch, branch2]);
  assert.equal(avoidShift(branchBox(draggedBranch), avoidObstacles(root3, draggedBranch), "y", 20), 50);
});

test("没摆过位置的游离主题压住左侧分支时竖向挪到空处，多个依次错开；不重叠不挪", () => {
  const leftBranches = [box(-260, -80, 180, 100), box(-260, 40, 180, 100)];
  const rootBox = box(-40, -26, 80, 52);
  const d1 = { uid: "d1", center: { x: -138, y: 62 }, box: box(-188, 44, 100, 36) };
  const d2 = { uid: "d2", center: { x: -138, y: 132 }, box: box(-188, 114, 100, 36) };
  const moved = placeDetached([rootBox, ...leftBranches], [d1, d2], 20);
  assert.deepEqual(moved.get("d1"), { x: -138, y: 178 });
  assert.deepEqual(moved.get("d2"), { x: -138, y: 234 });

  // 放在空处时不挪动
  const clear = placeDetached([rootBox, box(80, -40, 180, 120)], [d1], 20);
  assert.equal(clear.size, 0);
});
