/// <reference types="node" />
import assert from "node:assert/strict";
import { test } from "node:test";
import type { GraphNode } from "../shared/ipc.ts";
import { KINDS, EDGE_NAMES, graphData, keepLight, lightAnimation, replayOrder, shortTitle, visibleGraph } from "./data.ts";
import { sleepOffset } from "./timing.ts";

const node = (key: string, props: Partial<GraphNode> = {}): GraphNode => ({
  key, title: key, kind: "note", edits: 0, cited: 0, weight: 0, created: "2026-12-14T00:00:00Z", ...props,
});

test("graph conversion gives radius and depth from edits and cites, and keeps directed edges", () => {
  const graph = graphData({
    nodes: [node("a", { edits: 4, cited: 5 }), node("b", { kind: "chat", edits: 100 }), node("c"), node("d")],
    edges: [{ from: "b", to: "a", kind: "wrote" }, { from: "a", to: "missing", kind: "link" }],
  });
  assert.deepEqual(graph.nodes.map((n) => [n.r0, n.z0]), [[7.65, 0], [4, 0], [3, .5], [3, 1]]);
  assert.equal(graph.edges.length, 1);
  assert.equal(graph.edges[0].a.key, "b");
  assert.equal(graph.edges[0].b.key, "a");
  assert.deepEqual(graph.adj.get(graph.nodes[0])?.map((x) => x.node.key), ["b"]);
  assert.deepEqual(graph.adj.get(graph.nodes[3]), []);
});

test("replay sorts dates chronologically, preserves ties, and puts unknown dates last", () => {
  const nodes = [
    node("z"),
    node("first", { created: "2026-12-14T05:00:00+08:00" }),
    node("unknown", { created: "" }),
    node("a"),
  ];
  assert.deepEqual(replayOrder(nodes), ["first", "z", "a", "unknown"]);
  const graph = graphData({ nodes, edges: [{ from: "first", to: "z", kind: "link" }] });
  const kinds = { note: true, chat: true, map: true, deck: true, lab: true, report: true, source: true };
  assert.equal(visibleGraph(graph, kinds, "", true, 1, null, 1).edges.length, 0);
  assert.equal(visibleGraph(graph, kinds, "", true, 2, null, 1).edges.length, 1);
});

test("local views ignore text and orphan filters, while respecting kinds and replay", () => {
  const graph = graphData({
    nodes: [node("a"), node("b", { kind: "source" }), node("c"), node("d", { title: "d 独立" })],
    edges: [{ from: "a", to: "b", kind: "cite" }, { from: "b", to: "c", kind: "link" }],
  });
  const kinds = { note: true, chat: true, map: true, deck: true, lab: true, report: true, source: true };
  const keys = (visible: ReturnType<typeof visibleGraph>) => visible.nodes.map((n) => n.key);
  assert.deepEqual(keys(visibleGraph(graph, kinds, "原文", true, Infinity, null, 1)), ["b"]);
  assert.deepEqual(keys(visibleGraph(graph, kinds, "原文", false, Infinity, null, 1)), []);
  assert.deepEqual(keys(visibleGraph(graph, kinds, "", false, Infinity, null, 1)), ["a", "b", "c"]);
  assert.deepEqual(keys(visibleGraph(graph, kinds, "独立", false, Infinity, graph.nodes[0], 2)), ["a", "b", "c"]);
  assert.deepEqual(keys(visibleGraph(graph, { ...kinds, source: false }, "", false, Infinity, graph.nodes[0], 2)), ["a"]);
  assert.deepEqual(keys(visibleGraph(graph, kinds, "", false, 2, graph.nodes[0], 2)), ["a", "b"]);
});

test("light reaches the first ring in half a second and keeps the 14 largest second-ring nodes", () => {
  const outer = Array.from({ length: 16 }, (_, i) => node(`outer${i}`, { edits: i }));
  const graph = graphData({
    nodes: [node("center"), node("neighbor"), ...outer],
    edges: [{ from: "center", to: "neighbor", kind: "link" }, ...outer.map((n) => ({ from: "neighbor", to: n.key, kind: "link" as const }))],
  });
  const [center, neighbor, weakest] = graph.nodes;
  const { reaches: reached } = lightAnimation([center], graph.adj, 100, false);
  assert.equal(reached.size, 16);
  assert.equal(reached.get(neighbor)?.at, 600);
  assert.equal(reached.get(graph.byKey.get("outer15")!)?.at, 1100);
  assert.equal(reached.has(weakest), false);
});

test("藏窗期间刷新找回的点亮直接到终态，醒来时不补时", () => {
  const graph = graphData({ nodes: [node("a"), node("b")], edges: [{ from: "a", to: "b", kind: "link" }] });
  const { reaches, at, end } = lightAnimation([graph.nodes[0]], graph.adj, 600, true);
  assert.equal(end, 0);
  assert.deepEqual([...reaches.values()].map((reach) => reach.at), [-Infinity, -Infinity]);
  assert.equal(sleepOffset(at, end, 200, 900), 0);
});

test("只给藏窗那一刻正在跑的动画补时", () => {
  assert.equal(sleepOffset(100, 800, 200, 900), 700);
  assert.equal(sleepOffset(100, 200, 200, 900), 0);
  assert.equal(sleepOffset(300, 800, 200, 900), 0);
});

test("refresh keeps a light by key: still-visible hits stay, a vanished center falls back to the first kept hit", () => {
  const graph = graphData({
    nodes: [node("a"), node("b"), node("c", { kind: "source" })],
    edges: [{ from: "a", to: "b", kind: "link" }, { from: "b", to: "c", kind: "cite" }],
  });
  const kinds = { note: true, chat: true, map: true, deck: true, lab: true, report: true, source: false };
  const { adj } = visibleGraph(graph, kinds, "", true, Infinity, null, 1);
  const kept = keepLight("a", ["a", "c", "gone", "b", "a"], graph.byKey, adj);
  assert.equal(kept?.center.key, "a");
  assert.deepEqual(kept?.hits, ["a", "b"]);
  assert.equal(keepLight("gone", ["c", "b"], graph.byKey, adj)?.center.key, "b");
  assert.equal(keepLight("gone", ["c"], graph.byKey, adj), null);
});

test("paper citation edges preserve direction, label, and source-to-source adjacency", () => {
  assert.equal(EDGE_NAMES.paper, "论文引用");
  const graph = graphData({
    nodes: [node("item:a", { kind: "source", edits: 1, cited: 0 }), node("item:b", { kind: "source", edits: 1, cited: 1 })],
    edges: [{ from: "item:a", to: "item:b", kind: "paper" }],
  });
  assert.equal(graph.edges.length, 1);
  assert.equal(graph.edges[0].kind, "paper");
  assert.equal(graph.edges[0].a.key, "item:a");
  assert.equal(graph.edges[0].b.key, "item:b");
  assert.deepEqual(graph.adj.get(graph.byKey.get("item:b")!)?.map((n) => [n.node.key, n.edge.kind]), [["item:a", "paper"]]);
  const kinds = { note: true, chat: true, map: true, deck: true, lab: true, report: true, source: true };
  const visible = visibleGraph(graph, kinds, "", false, Infinity, null, 1);
  assert.equal(visible.edges.length, 1);
  assert.equal(visible.edges[0].kind, "paper");
});

test("names on the graph are cut to twelve Han characters' width", () => {
  assert.equal(shortTitle("Random Forests"), "Random Forests");
  assert.equal(shortTitle("一二三四五六七八九十一二"), "一二三四五六七八九十一二");
  assert.equal(shortTitle("一二三四五六七八九十一二三"), "一二三四五六七八九十一…");
  assert.equal(shortTitle("A Unified Approach to Interpreting Model Predictions"), "A Unified Approach to I…");
  assert.equal(shortTitle("Health and Political Ef ficacy"), "Health and Political Ef…");
  assert.equal(shortTitle("脉 and 12 mixed 字符的名字很长很长"), "脉 and 12 mixed 字符的…");
  assert.equal(graphData({ nodes: [node("a", { title: "Machine Learning Methods for Wicked Problems" })], edges: [] }).nodes[0].short, "Machine Learning Method…");
});

test("演示是第六种点，可以按种类搜索和筛选", () => {
  const graph = graphData({ nodes: [node("Decks/研究汇报", { kind: "deck", title: "研究汇报" })], edges: [] });
  const kinds = { note: true, chat: true, map: true, deck: true, lab: true, report: true, source: true };
  assert.deepEqual(KINDS.deck, { name: "演示", color: 6 });
  assert.equal(visibleGraph(graph, kinds, "演示", true, Infinity, null, 1).nodes.length, 1);
  assert.equal(visibleGraph(graph, { ...kinds, deck: false }, "", true, Infinity, null, 1).nodes.length, 0);
});
