/// <reference types="node" />
import assert from "node:assert/strict";
import { test } from "node:test";
import { DEFAULT_FORCES, Simulation, type Body } from "./sim.ts";

const body = (x: number, r0 = 4): Body => ({ x, y: 0, vx: 0, vy: 0, fx: null, fy: null, r0 });

test("one step pulls along links, cools at the configured rate, and keeps a pinned point fixed", () => {
  const a = body(0), b = body(100);
  a.fx = a.fy = 0;
  const sim = new Simulation({ ...DEFAULT_FORCES, center: 0 });
  sim.setGraph([a, b], [{ a, b }]);
  sim.tick();
  assert.equal(a.x, 0);
  assert.equal(a.vx, 0);
  assert.ok(b.x < 100 && b.x > 30);
  assert.ok(Math.abs(sim.alpha - .001 ** (1 / 300)) < 1e-12);
});

test("grid collisions separate discs across a cell boundary by squared radius", () => {
  const a = body(12, 3), b = body(14, 5);
  const sim = new Simulation({ ...DEFAULT_FORCES, center: 0, repel: 0 });
  sim.setGraph([a, b], []);
  sim.alpha = 0;
  sim.tick();
  assert.ok(b.x - a.x > 2);
  assert.ok(12 - a.x > b.x - 14);
});
