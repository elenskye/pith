/// <reference types="node" />
import assert from "node:assert/strict";
import { test } from "node:test";
import type { GraphNode, LocalGraph } from "../shared/ipc.ts";
import { localLayout } from "./localLayout.ts";

test("local layout pins the conversation, keeps neighbors in frame, and writes lit lines from the center", () => {
  const node = (key: string, kind: GraphNode["kind"]): GraphNode => ({
    key, kind, title: key, edits: 1, cited: 0, weight: 1, created: "2026-12-14T00:00:00Z",
  });
  const graph: LocalGraph = {
    center: "chat", lit: ["source"],
    nodes: [node("source", "source"), node("chat", "chat"), node("note", "note")],
    edges: [{ from: "source", to: "chat", kind: "cite" }, { from: "note", to: "source", kind: "link" }],
  };
  const layout = localLayout(graph);
  assert.deepEqual(localLayout(graph), layout);
  const { points, lines } = layout;
  assert.deepEqual(points.map((p) => p.tone), ["gray", "lit", "center"]);
  const { height } = layout;
  assert.ok(height >= 120 && height <= 230);
  const xs = points.map((p) => p.x), ys = points.map((p) => p.y);
  assert.ok(Math.abs((Math.min(...xs) + Math.max(...xs)) / 2 - 135) < 1e-6, "左右居中");
  assert.ok(Math.abs((Math.min(...ys) + Math.max(...ys)) / 2 - height / 2) < 1e-6, "上下居中");
  assert.ok(points.every(({ x, y }) => x >= 36 && x <= 234 && y >= 26 && y <= height - 26));
  assert.equal(lines[0].lit, false);
  assert.equal(lines[1].lit, true);
  assert.equal(lines[1].a.key, "chat");
  assert.equal(lines[1].b.key, "source");
});
