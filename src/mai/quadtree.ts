// Barnes–Hut：叶子按点的下标串起来，重建时复用格子和链表。
type Point = { x: number; y: number };

type Cell = {
  x: number; y: number; size: number;
  first: number; children: number;
  mass: number; cx: number; cy: number;
};

export class Quadtree {
  private cells: Cell[] = [];
  private used = 0;
  private next = new Int32Array(0);
  private points: readonly Point[] = [];

  build(points: readonly Point[]) {
    this.points = points;
    this.used = 0;
    if (points.length > this.next.length) this.next = new Int32Array(points.length);
    if (!points.length) return;
    let x = Infinity, y = Infinity, right = -Infinity, bottom = -Infinity;
    for (const p of points) {
      x = Math.min(x, p.x);
      y = Math.min(y, p.y);
      right = Math.max(right, p.x);
      bottom = Math.max(bottom, p.y);
    }
    this.cell(x, y, Math.max(1, right - x, bottom - y));
    for (let i = 0; i < points.length; i++) this.insert(this.cells[0], i);
    this.accumulate(this.cells[0]);
  }

  private cell(x: number, y: number, size: number) {
    let cell = this.cells[this.used];
    if (!cell) this.cells[this.used] = cell = { x, y, size, first: -1, children: -1, mass: 0, cx: 0, cy: 0 };
    cell.x = x;
    cell.y = y;
    cell.size = size;
    cell.first = cell.children = -1;
    this.used++;
  }

  private child(cell: Cell, p: Point) {
    const half = cell.size / 2;
    return this.cells[cell.children + (p.x >= cell.x + half ? 1 : 0) + (p.y >= cell.y + half ? 2 : 0)];
  }

  private insert(cell: Cell, i: number) {
    const p = this.points[i];
    if (cell.children >= 0) {
      this.insert(this.child(cell, p), i);
      return;
    }
    const first = cell.first;
    const q = this.points[first];
    if (first < 0 || cell.size < 1e-5 || (p.x === q.x && p.y === q.y)) {
      this.next[i] = first;
      cell.first = i;
      return;
    }
    const half = cell.size / 2;
    cell.children = this.used;
    this.cell(cell.x, cell.y, half);
    this.cell(cell.x + half, cell.y, half);
    this.cell(cell.x, cell.y + half, half);
    this.cell(cell.x + half, cell.y + half, half);
    for (let j = first; j >= 0;) {
      const next = this.next[j];
      this.insert(this.child(cell, this.points[j]), j);
      j = next;
    }
    this.insert(this.child(cell, p), i);
  }

  private accumulate(cell: Cell) {
    let mass = 0, x = 0, y = 0;
    if (cell.children >= 0) {
      for (let i = cell.children; i < cell.children + 4; i++) {
        const child = this.cells[i];
        this.accumulate(child);
        mass += child.mass;
        x += child.cx * child.mass;
        y += child.cy * child.mass;
      }
    } else {
      for (let i = cell.first; i >= 0; i = this.next[i]) {
        const p = this.points[i];
        mass++;
        x += p.x;
        y += p.y;
      }
    }
    cell.mass = mass;
    cell.cx = mass ? x / mass : 0;
    cell.cy = mass ? y / mass : 0;
  }

  repel(i: number, strength: number, target: { vx: number; vy: number }) {
    if (this.used) this.apply(this.cells[0], this.points[i], i, strength, target);
  }

  private apply(cell: Cell, p: Point, i: number, strength: number, target: { vx: number; vy: number }) {
    if (!cell.mass) return;
    const dx = cell.cx - p.x, dy = cell.cy - p.y;
    const d2 = dx * dx + dy * dy;
    if (cell.children >= 0 && cell.size * cell.size < .81 * d2 &&
        (p.x < cell.x || p.y < cell.y || p.x > cell.x + cell.size || p.y > cell.y + cell.size)) {
      const w = strength * cell.mass / (d2 < 1 ? Math.sqrt(d2) : d2);
      target.vx += dx * w;
      target.vy += dy * w;
    } else if (cell.children >= 0) {
      const start = cell.children;
      this.apply(this.cells[start], p, i, strength, target);
      this.apply(this.cells[start + 1], p, i, strength, target);
      this.apply(this.cells[start + 2], p, i, strength, target);
      this.apply(this.cells[start + 3], p, i, strength, target);
    } else {
      for (let j = cell.first; j >= 0; j = this.next[j]) {
        if (j === i) continue;
        const q = this.points[j];
        let x = q.x - p.x, y = q.y - p.y;
        if (x === 0 && y === 0) {
          x = i < j ? 1e-6 : -1e-6;
          y = (i + j) % 2 ? x : -x;
        }
        const l2 = x * x + y * y;
        const w = strength / (l2 < 1 ? Math.sqrt(l2) : l2);
        target.vx += x * w;
        target.vy += y * w;
      }
    }
  }
}
