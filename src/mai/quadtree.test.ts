/// <reference types="node" />
import assert from "node:assert/strict";
import { test } from "node:test";
import { Quadtree } from "./quadtree.ts";

test("Barnes–Hut groups distant mass, leaves out the point itself, and reuses its tree", () => {
  const tree = new Quadtree();
  tree.build([{ x: 0, y: 0 }, { x: 100, y: 20 }, { x: 102, y: 20 }, { x: 101, y: 20 }]);
  const v = { vx: 0, vy: 0 };
  tree.repel(0, -50, v);
  const w = -150 / (101 ** 2 + 20 ** 2);
  assert.ok(Math.abs(v.vx - 101 * w) < 1e-12);
  assert.ok(Math.abs(v.vy - 20 * w) < 1e-12);
  tree.build([{ x: 2, y: 3 }]);
  const single = { vx: 0, vy: 0 };
  tree.repel(0, -50, single);
  assert.deepEqual(single, { vx: 0, vy: 0 });
});

test("coincident points contribute finite opposite repulsion", () => {
  const tree = new Quadtree();
  tree.build([{ x: 1, y: 1 }, { x: 1, y: 1 }]);
  const a = { vx: 0, vy: 0 }, b = { vx: 0, vy: 0 };
  tree.repel(0, -50, a);
  tree.repel(1, -50, b);
  assert.ok(a.vx < 0 && Number.isFinite(a.vy));
  assert.equal(a.vx, -b.vx);
  assert.equal(a.vy, -b.vy);
});
