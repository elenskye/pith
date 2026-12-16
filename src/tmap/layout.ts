/** 排版和拖放用到的几条纯几何规矩，不碰画布 */
import type { MapTree, Point, Topic } from "./xmind";

export type Box = { left: number; top: number; right: number; bottom: number };
export type Side = "left" | "right";

/** 一侧几枝叠起来的高度：各枝高度加枝间距 */
const stack = (heights: number[], gap: number) => heights.reduce((sum, height) => sum + height, 0) + Math.max(0, heights.length - 1) * gap;

/**
 * 自动平衡：保持原顺序，前 k 枝在右、其余在左，交回两边高度差最小的 k；一样平时右边多放。
 */
export function balanceSplit(heights: number[], gap: number): number {
  let best = 0, bestDiff = Infinity;
  for (let k = 0; k <= heights.length; k++) {
    const diff = Math.abs(stack(heights.slice(0, k), gap) - stack(heights.slice(k), gap));
    if (diff <= bestDiff) { best = k; bestDiff = diff; }
  }
  return best;
}

/** 每枝放哪边；逆时针的前一段在左 */
export function balanceSides(heights: number[], gap: number, firstLeft = false): Side[] {
  const k = balanceSplit(heights, gap);
  const [first, rest]: Side[] = firstLeft ? ["left", "right"] : ["right", "left"];
  return heights.map((_, index) => index < k ? first : rest);
}

/** 依屏上左右定住一级分支，每侧内部顺序照旧 */
export function freezeMapSides(tree: MapTree, rendered: ReadonlyMap<string, Side>) {
  const left: Topic[] = [], right: Topic[] = [];
  const fallback = balanceSides(tree.root.attached.map(() => 1), 0, tree.variant === "anticlockwise");
  for (const [index, topic] of tree.root.attached.entries()) {
    const side = rendered.get(topic.uid) ?? fallback[index];
    (side === "left" ? left : right).push(topic);
  }
  tree.root.attached = [...right, ...left];
  tree.rightNumber = right.length;
  tree.balanced = false;
  delete tree.variant;
}

type BranchNode = {
  left: number; top: number; width: number; height: number; children: BranchNode[];
  getData(key: "pithDetached" | "pithPosition"): unknown;
};

/** 只量随枝一起挪的部分，碰到独立坐标就截断 */
export function branchBox(node: BranchNode): Box {
  const box = { left: node.left, top: node.top, right: node.left + node.width, bottom: node.top + node.height };
  for (const child of node.children) {
    if (child.getData("pithDetached") || child.getData("pithPosition")) continue;
    const inner = branchBox(child);
    box.left = Math.min(box.left, inner.left);
    box.top = Math.min(box.top, inner.top);
    box.right = Math.max(box.right, inner.right);
    box.bottom = Math.max(box.bottom, inner.bottom);
  }
  return box;
}

/** 放下避让要躲开的障碍：除了正在挪的那一枝（随它一起挪的部分），其余主题和独立定位的后代都算 */
export function avoidObstacles(root: BranchNode, moving: BranchNode): Box[] {
  const movingSet = new Set<BranchNode>();
  const markMoving = (node: BranchNode) => {
    movingSet.add(node);
    for (const child of node.children) {
      if (child.getData("pithDetached") || child.getData("pithPosition")) continue;
      markMoving(child);
    }
  };
  markMoving(moving);

  const ancestors = new Set<BranchNode>();
  const findAncestors = (node: BranchNode): boolean => {
    if (node === moving) return true;
    for (const child of node.children) {
      if (findAncestors(child)) {
        ancestors.add(node);
        return true;
      }
    }
    return false;
  };
  findAncestors(root);

  const obstacles: Box[] = [];
  const ownBox = (node: BranchNode): Box => ({ left: node.left, top: node.top, right: node.left + node.width, bottom: node.top + node.height });
  const collect = (node: BranchNode) => {
    if (movingSet.has(node)) {
      for (const child of node.children) collect(child);
      return;
    }
    if (ancestors.has(node)) {
      obstacles.push(ownBox(node));
      for (const child of node.children) collect(child);
      return;
    }
    obstacles.push(branchBox(node));
    const collectIndependent = (current: BranchNode) => {
      for (const child of current.children) {
        if (child.getData("pithDetached") || child.getData("pithPosition")) collect(child);
        else collectIndependent(child);
      }
    };
    collectIndependent(node);
  };
  collect(root);
  return obstacles;
}

/** 没摆过位置的游离主题压住主树或别的游离主题时，沿竖向挪到最近的空处（只算显示坐标，不改原数据） */
export function placeDetached(obstacles: Box[], unpositioned: { uid: string; center: Point; box: Box }[], gap: number) {
  const placed = [...obstacles];
  const moved = new Map<string, Point>();
  for (const item of unpositioned) {
    const shift = avoidShift(item.box, placed, "y", gap);
    if (shift) {
      moved.set(item.uid, { x: item.center.x, y: item.center.y + shift });
      placed.push({ left: item.box.left, top: item.box.top + shift, right: item.box.right, bottom: item.box.bottom + shift });
    } else {
      placed.push(item.box);
    }
  }
  return moved;
}

/**
 * 放下的一枝（外框 moving）压住了别的（obstacles）时，沿 axis 挪多少才不压、且和别的至少隔 gap；不压交回 0。
 * 只看另一轴上和它相交的。挑挪得最少的；一样远时往正方向（下、右）。
 */
export function avoidShift(moving: Box, obstacles: Box[], axis: "x" | "y", gap: number): number {
  const [start, end, crossStart, crossEnd] = axis === "y" ? ["top", "bottom", "left", "right"] as const : ["left", "right", "top", "bottom"] as const;
  const inLane = obstacles.filter((box) => box[crossStart] < moving[crossEnd] && box[crossEnd] > moving[crossStart]);
  const hits = (shift: number, pad: number) => inLane.some((box) =>
    moving[start] + shift < box[end] + pad && moving[end] + shift > box[start] - pad);
  if (!hits(0, 0)) return 0;
  const candidates = inLane.flatMap((box) => [box[start] - gap - moving[end], box[end] + gap - moving[start]])
    .sort((a, b) => Math.abs(a) - Math.abs(b) || b - a);
  // 正好隔 gap 不算压住
  return candidates.find((shift) => !hits(shift, gap - 1e-6)) ?? 0;
}
