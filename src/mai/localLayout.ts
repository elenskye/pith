import type { LocalGraph } from "../shared/ipc.ts";
import { graphData } from "./data.ts";
import { DEFAULT_FORCES, Simulation } from "./sim.ts";

export function localLayout(graph: LocalGraph) {
  const { nodes, edges, byKey } = graphData(graph);
  const center = byKey.get(graph.center);
  const lit = new Set(graph.lit);
  if (center) {
    center.x = center.y = center.fx = center.fy = 0;
    lit.delete(center.key);
  }
  const sim = new Simulation({ ...DEFAULT_FORCES, center: .2, repel: .8, linkDist: .85 });
  sim.setGraph(nodes, edges);
  for (let i = 0; i < 56; i++) sim.tick();

  let horizontal = 0, vertical = 0;
  for (const n of nodes) {
    horizontal = Math.max(horizontal, Math.abs(n.x));
    vertical = Math.max(vertical, Math.abs(n.y));
  }
  const scale = Math.min(2.1, 99 / Math.max(1, horizontal), 80 / Math.max(1, vertical));
  // 按这一片的外框居中，框多高就画多高（上下各留给名字 26），不在栏里留一大块空
  let top = Infinity, bottom = -Infinity, left = Infinity, right = -Infinity;
  for (const n of nodes) {
    top = Math.min(top, n.y * scale); bottom = Math.max(bottom, n.y * scale);
    left = Math.min(left, n.x * scale); right = Math.max(right, n.x * scale);
  }
  const height = Math.round(Math.min(230, Math.max(120, bottom - top + 52)));
  const dx = 135 - (left + right) / 2, dy = height / 2 - (top + bottom) / 2;
  const points = nodes.map((n) => ({
    key: n.key,
    title: n.title,
    x: n.x * scale + dx,
    y: n.y * scale + dy,
    r: n === center ? 4.6 : lit.has(n.key) ? Math.min(6.4, Math.max(5, n.r0)) : Math.min(4, Math.max(3, n.r0 * .6)),
    tone: n === center ? "center" as const : lit.has(n.key) ? "lit" as const : "gray" as const,
  }));
  const pointByKey = new Map(points.map((n) => [n.key, n]));
  const lines = edges.map((e) => {
    let a = pointByKey.get(e.a.key)!;
    let b = pointByKey.get(e.b.key)!;
    if (b.tone === "center") [a, b] = [b, a];
    return { key: JSON.stringify([e.a.key, e.b.key, e.kind]), a, b, lit: a.tone === "center" && b.tone === "lit" };
  });
  const order = { gray: 0, lit: 1, center: 2 };
  points.sort((a, b) => order[a.tone] - order[b.tone]);
  lines.sort((a, b) => Number(a.lit) - Number(b.lit));
  return { points, lines, height };
}
