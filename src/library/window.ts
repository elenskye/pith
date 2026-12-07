// 文献库表格的窗口化（只画看得见的行）：纯函数，ItemList 用，window.test.ts 测。
// 位置都在「列表坐标」里：0 是第一行的上沿（表头、入库的行不算）。

/** 每行的高 → 每行上沿的位置，多一位是总高：offsets[i] 是第 i 行的上沿，offsets[n] 是总高 */
export function offsetsOf(heights: ArrayLike<number>): Float64Array {
  const out = new Float64Array(heights.length + 1);
  for (let i = 0; i < heights.length; i++) out[i + 1] = out[i] + heights[i];
  return out;
}

/** 位置 y 落在哪一行（二分）；y 在最上面之前给 0，过了最后一行给 n - 1；没有行给 0 */
export function indexAt(offsets: Float64Array, y: number): number {
  const n = offsets.length - 1;
  if (n <= 0) return 0;
  let lo = 0;
  let hi = n - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (offsets[mid] <= y) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

/** 要画的行 [start, end)：视口 [top, top + height) 碰到的行，上下各多画 overscan 像素 */
export function rangeOf(offsets: Float64Array, top: number, height: number, overscan: number): { start: number; end: number } {
  const n = offsets.length - 1;
  if (n <= 0) return { start: 0, end: 0 };
  const from = Math.max(0, top - overscan);
  const to = Math.max(from, top + Math.max(0, height) + overscan);
  if (from >= offsets[n]) {
    // 滚过头（行刚变少，浏览器还没把滚动位置收回来）：画最后几行
    const start = indexAt(offsets, offsets[n] - Math.max(0, height) - overscan);
    return { start, end: n };
  }
  const start = indexAt(offsets, from);
  let end = indexAt(offsets, to) + 1;
  if (end > n) end = n;
  return { start, end };
}

/**
 * 让第 i 行露出来要滚到哪（像 scrollIntoView 的 nearest，但让开吸顶的表头）；已经露全了给 null。
 * scrollTop、viewport 是滚动容器的；base 是第一行在滚动内容里的位置；head 是吸顶表头的高。
 * center：放到视口中间（从别处跳来时用）。
 */
export function revealTop(offsets: Float64Array, i: number, scrollTop: number, viewport: number, base: number, head: number, center = false): number | null {
  const n = offsets.length - 1;
  if (i < 0 || i >= n) return null;
  const top = base + offsets[i];
  const bottom = base + offsets[i + 1];
  const max = Math.max(0, base + offsets[n] - viewport);
  const clamp = (x: number) => Math.min(max, Math.max(0, x));
  if (top >= scrollTop + head && bottom <= scrollTop + viewport) return null;
  if (center) return clamp(top - head - (viewport - head - (bottom - top)) / 2);
  if (top < scrollTop + head) return clamp(top - head);
  if (bottom > scrollTop + viewport) return clamp(bottom - viewport);
  return null;
}
