type Rect = { left: number; top: number; right: number; bottom: number };
type FitInsets = { left: number; top: number; bottom: number };

export function fitPadding(canvas: Rect, base: FitInsets, panel?: Rect, foot?: Rect) {
  const { left, top } = base;
  // 窄窗的调节栏横跨画布，在左侧留白内起头，只在侧栏模式下让出右边。
  const right = panel && panel.left > canvas.left + left ? canvas.right - panel.left : 0;
  const bottom = foot ? canvas.bottom - foot.top + left : 0;
  return { left, right: left + right, top, bottom: Math.max(base.bottom, bottom) };
}
