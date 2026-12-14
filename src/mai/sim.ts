import { Quadtree } from "./quadtree.ts";

export type Body = {
  x: number; y: number; vx: number; vy: number;
  fx: number | null; fy: number | null; r0: number;
};
export type Spring = { a: Body; b: Body };
export type Forces = { center: number; repel: number; linkForce: number; linkDist: number; nodeSize: number };

export const DEFAULT_FORCES: Forces = { center: .5, repel: .5, linkForce: .5, linkDist: .5, nodeSize: .5 };
const ALPHA_MIN = .001;
const ALPHA_DECAY = 1 - ALPHA_MIN ** (1 / 300);

export class Simulation {
  alpha = 1;
  alphaTarget = 0;
  private gravity = 0;
  private charge = 0;
  private length = 0;
  private linkForce = 0;
  private size = 1;
  private cellSize = 1;
  private nodes: Body[] = [];
  private links: (Spring & { strength: number; bias: number })[] = [];
  private tree = new Quadtree();
  private grid = new Map<number, number>();
  private next = new Int32Array(0);
  private cols = new Int32Array(0);
  private rows = new Int32Array(0);

  constructor(forces: Forces) { this.setForces(forces); }

  get active() { return this.nodes.length > 0 && this.alpha >= ALPHA_MIN; }

  setGraph(nodes: Body[], edges: Spring[]) {
    this.nodes = nodes;
    const degree = new Map<Body, number>();
    for (const { a, b } of edges) {
      degree.set(a, (degree.get(a) ?? 0) + 1);
      degree.set(b, (degree.get(b) ?? 0) + 1);
    }
    this.links = edges.map(({ a, b }) => {
      const da = degree.get(a)!, db = degree.get(b)!;
      return { a, b, strength: 1 / Math.min(da, db), bias: da / (da + db) };
    });
    if (nodes.length > this.next.length) {
      this.next = new Int32Array(nodes.length);
      this.cols = new Int32Array(nodes.length);
      this.rows = new Int32Array(nodes.length);
    }
    this.measureCells();
    this.reheat(.5);
  }

  setForces(f: Forces) {
    this.gravity = f.center * .4 * .3;
    this.charge = -100 * Math.max(.04, f.repel);
    this.length = 30 * 4 ** (f.linkDist - .5);
    this.linkForce = f.linkForce * 2;
    this.size = .5 + f.nodeSize;
    this.measureCells();
    this.reheat(.5);
  }

  reheat(alpha: number) { this.alpha = Math.max(this.alpha, alpha); }

  tick() {
    const alpha = this.alpha += (this.alphaTarget - this.alpha) * ALPHA_DECAY;
    for (const { a, b, strength, bias } of this.links) {
      let x = b.x + b.vx - a.x - a.vx;
      let y = b.y + b.vy - a.y - a.vy;
      if (!x && !y) { x = 1e-6; y = -1e-6; }
      const length = Math.sqrt(x * x + y * y);
      const w = (length - this.length) / length * alpha * strength * this.linkForce;
      x *= w;
      y *= w;
      b.vx -= x * bias;
      b.vy -= y * bias;
      a.vx += x * (1 - bias);
      a.vy += y * (1 - bias);
    }
    const nodes = this.nodes;
    this.tree.build(nodes);
    for (let i = 0; i < nodes.length; i++) {
      const n = nodes[i];
      this.tree.repel(i, this.charge * alpha, n);
      n.vx -= n.x * this.gravity * alpha;
      n.vy -= n.y * this.gravity * alpha;
    }
    for (let pass = 0; pass < 3; pass++) this.collide();
    for (const n of nodes) {
      if (n.fx === null) n.x += n.vx *= .6;
      else { n.x = n.fx; n.vx = 0; }
      if (n.fy === null) n.y += n.vy *= .6;
      else { n.y = n.fy; n.vy = 0; }
    }
  }

  private measureCells() {
    let max = 0;
    for (const n of this.nodes) max = Math.max(max, n.r0);
    this.cellSize = 2 * (max * this.size + 1.5);
  }

  private collide() {
    const { nodes, grid, next, rows, cols, cellSize, size } = this;
    grid.clear();
    let left = Infinity, right = -Infinity;
    for (let i = 0; i < nodes.length; i++) {
      const n = nodes[i];
      cols[i] = Math.floor((n.x + n.vx) / cellSize);
      rows[i] = Math.floor((n.y + n.vy) / cellSize);
      left = Math.min(left, cols[i]);
      right = Math.max(right, cols[i]);
    }
    const stride = right - left + 3;
    for (let i = 0; i < nodes.length; i++) {
      const key = cols[i] - left + rows[i] * stride;
      next[i] = grid.get(key) ?? -1;
      grid.set(key, i);
    }
    for (let i = 0; i < nodes.length; i++) {
      const a = nodes[i], ra = a.r0 * size + 1.5;
      const key = cols[i] - left + rows[i] * stride;
      for (let row = -stride; row <= stride; row += stride) {
        for (let col = -1; col <= 1; col++) {
          for (let j = grid.get(key + row + col) ?? -1; j > i; j = next[j]) {
            const b = nodes[j], rb = b.r0 * size + 1.5, r = ra + rb;
            let x = b.x + b.vx - a.x - a.vx;
            let y = b.y + b.vy - a.y - a.vy;
            if (!x && !y) { x = 1e-6; y = -1e-6; }
            const d2 = x * x + y * y;
            if (d2 >= r * r) continue;
            const d = Math.sqrt(d2), w = (r - d) / d * .5;
            const bias = rb * rb / (ra * ra + rb * rb);
            a.vx -= x * w * bias;
            a.vy -= y * w * bias;
            b.vx += x * w * (1 - bias);
            b.vy += y * w * (1 - bias);
          }
        }
      }
    }
  }
}
