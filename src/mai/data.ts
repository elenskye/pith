import type { Graph, GraphEdge, GraphKind, GraphNode } from "../shared/ipc.ts";

export const KINDS = {
  note: { name: "笔记", color: 1 },
  source: { name: "原文", color: 2 },
  report: { name: "报告", color: 3 },
  chat: { name: "对话", color: 4 },
  map: { name: "导图", color: 5 },
  deck: { name: "演示", color: 6 },
  lab: { name: "实验", color: 7 },
} satisfies Record<GraphKind, { name: string; color: number }>;
/** 图表色有几种；点的颜色 0 是不上色，1 到它是各种类，再后面一个是强调色 */
export const CHARTS = 7;
export const EDGE_NAMES = { link: "双链", cite: "原文编号", wrote: "写出笔记", paper: "论文引用" } satisfies Record<GraphEdge["kind"], string>;

export type MaiNode = GraphNode & {
  index: number; r0: number; z0: number; rank: number; searchTitle: string; short: string;
  x: number; y: number; vx: number; vy: number; fx: number | null; fy: number | null;
  z: number; ink: number; label: number; emphasis: boolean; popAt: number;
  sx: number; sy: number; sr: number; opacity: number; blur: number; color: number;
};
export type MaiEdge = { a: MaiNode; b: MaiNode; kind: GraphEdge["kind"]; ink: number };
export type Neighbor = { node: MaiNode; edge: MaiEdge };

/** 图上的名字最多占 12 个汉字宽（西文、数字算半个），多的收成「…」；悬停时画全名 */
export function shortTitle(title: string, limit = 24) {
  const wide = (char: string) => (char.codePointAt(0)! > 0x2e7f ? 2 : 1);
  const chars = Array.from(title);
  let width = 0;
  for (const char of chars) width += wide(char);
  if (width <= limit) return title;
  let kept = "";
  width = 0;
  for (const char of chars) {
    width += wide(char);
    if (width > limit - 1) break;
    kept += char;
  }
  return kept.trimEnd() + "…";
}

function radius(node: GraphNode) {
  return node.kind === "chat" ? 4 : 3 + 1.55 * Math.sqrt(node.edits + node.cited);
}

export function replayOrder(nodes: readonly GraphNode[]) {
  return nodes.map((node) => ({ key: node.key, time: Date.parse(node.created) }))
    .sort((a, b) => (Number.isNaN(a.time) ? Infinity : a.time) - (Number.isNaN(b.time) ? Infinity : b.time) || 0)
    .map(({ key }) => key);
}

export function graphData(graph: Graph) {
  const nodes: MaiNode[] = graph.nodes.map((node, index) => {
    const angle = index * Math.PI * (3 - Math.sqrt(5));
    const distance = 10 * Math.sqrt(.5 + index);
    return {
      ...node, index, r0: radius(node), z0: 0, rank: 0, searchTitle: node.title.toLowerCase(), short: shortTitle(node.title),
      x: distance * Math.cos(angle), y: distance * Math.sin(angle), vx: 0, vy: 0, fx: null, fy: null,
      z: 0, ink: 0, label: 0, emphasis: false, popAt: -Infinity,
      sx: 0, sy: 0, sr: 0, opacity: 0, blur: 0, color: 0,
    };
  });
  const byKey = new Map(nodes.map((n) => [n.key, n]));
  const adj = new Map<MaiNode, Neighbor[]>(nodes.map((node) => [node, []]));
  const edges: MaiEdge[] = [];
  for (const { from, to, kind } of graph.edges) {
    const a = byKey.get(from), b = byKey.get(to);
    if (!a || !b || a === b) continue;
    const edge = { a, b, kind, ink: 0 };
    edges.push(edge);
    adj.get(a)!.push({ node: b, edge });
    adj.get(b)!.push({ node: a, edge });
  }
  [...nodes].sort((a, b) => b.r0 - a.r0).forEach((node, i) => {
    const fraction = i / nodes.length;
    node.z = node.z0 = fraction < .3 ? 0 : fraction < .7 ? .5 : 1;
  });
  replayOrder(nodes).forEach((key, i) => { byKey.get(key)!.rank = i; });
  return { nodes, byKey, edges, adj };
}
type GraphData = ReturnType<typeof graphData>;

export function matches(node: MaiNode, query: string) {
  return node.searchTitle.includes(query) || KINDS[node.kind].name === query;
}

export function visibleGraph(data: GraphData, kinds: Record<GraphKind, boolean>, query: string, orphans: boolean, count: number, center: MaiNode | null, depth: number) {
  const eligible = (node: MaiNode) => kinds[node.kind] && node.rank < count;
  const keep = new Set<MaiNode>();
  if (center && eligible(center)) {
    keep.add(center);
    let frontier = [center];
    for (let ring = 0; ring < depth && frontier.length; ring++) {
      const next: MaiNode[] = [];
      for (const node of frontier) {
        for (const { node: neighbor } of data.adj.get(node)!) {
          if (!eligible(neighbor) || keep.has(neighbor)) continue;
          keep.add(neighbor);
          next.push(neighbor);
        }
      }
      frontier = next;
    }
  } else if (!center) {
    for (const node of data.nodes) if (eligible(node) && (!query || matches(node, query))) keep.add(node);
  }
  const edges = data.edges.filter(({ a, b }) => keep.has(a) && keep.has(b));
  const adj = new Map<MaiNode, Neighbor[]>();
  for (const node of keep) adj.set(node, []);
  for (const edge of edges) {
    adj.get(edge.a)!.push({ node: edge.b, edge });
    adj.get(edge.b)!.push({ node: edge.a, edge });
  }
  if (!orphans && !center) {
    for (const [node, neighbors] of adj) if (!neighbors.length) adj.delete(node);
  }
  return { nodes: [...adj.keys()], edges, adj };
}

/** 刷新后按键找回点亮：只留还在、还看得见的命中；中心不在了就让第一个留下的当中心，一个不剩就熄掉 */
export function keepLight(top: string, hits: string[], byKey: Map<string, MaiNode>, adj: Map<MaiNode, Neighbor[]>) {
  const kept = [...new Set(hits)].map((key) => byKey.get(key)).filter((n): n is MaiNode => !!n && adj.has(n));
  const first = byKey.get(top);
  const center = first && adj.has(first) ? first : kept[0];
  return center ? { center, hits: kept.map((n) => n.key) } : null;
}

export type LightReach = { ring: number; at: number; from?: MaiNode; edge?: MaiEdge };

export function lightAnimation(hits: MaiNode[], adj: Map<MaiNode, Neighbor[]>, now: number, still: boolean) {
  const reached = new Map<MaiNode, LightReach>();
  const start = still ? -Infinity : now;
  for (const node of hits) reached.set(node, { ring: 0, at: start });
  let frontier = hits;
  for (let ring = 1; ring <= 2; ring++) {
    const next = new Map<MaiNode, Neighbor>();
    for (const from of frontier) {
      for (const { node, edge } of adj.get(from) ?? []) {
        if (!reached.has(node) && !next.has(node)) next.set(node, { node: from, edge });
      }
    }
    frontier = [...next.keys()];
    if (ring === 2) frontier = frontier.sort((a, b) => b.r0 - a.r0).slice(0, 14);
    frontier.forEach((node, i) => {
      const parent = next.get(node)!;
      reached.set(node, { ring, at: start + ring * 500 + i * 14, from: parent.node, edge: parent.edge });
    });
  }
  let end = still ? 0 : now + 1700;
  for (const { at } of reached.values()) end = Math.max(end, at + 320);
  return { reaches: reached, at: now, end };
}
