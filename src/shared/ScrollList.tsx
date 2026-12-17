// 放列表的滚动窗（3.4.1，设置里会越加越长的列表都用它）：超过 rows + 1 行时，窗口限成 rows 行半（露半行，一看就知道能滚），
// 里面自己滚；不超过照常全列出来。上下两条细线画在窗口上，滚动时不跟着跑；行与行之间一条线（行自己的上下线在窗里不画）。
// 行高照行的实际高度量（ResizeObserver），不写死像素。行里展开的（带 .is-open 的那一行，如「改」展开的编辑区）：
// 窗口多让出它多出来的高度，展开时滚到看得全。下拉、菜单放在 body 上（controls.tsx 的 Menu），不会被窗口裁掉。
import { useLayoutEffect, useRef } from "react";

export function ScrollList({ rows = 6, className = "", label, children }: { rows?: number; className?: string; label?: string; children: React.ReactNode }) {
  const inner = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = inner.current;
    if (!el) return;
    let open: Element | null = null;
    const measure = () => {
      const items = Array.from(el.children) as HTMLElement[];
      const now = items.find((x) => x.classList.contains("is-open")) ?? null;
      if (items.length <= rows + 1) {
        el.style.maxHeight = "";
        delete el.dataset.capped;
      } else {
        // 量一行的高：第一行（窗里第一行没有顶线，借第二行的高，含行间那条线）；展开的那行不算
        const rest = items.filter((x) => x !== now);
        const h = (rest[1] ?? rest[0] ?? items[0]).getBoundingClientRect().height;
        const extra = now ? Math.max(0, now.getBoundingClientRect().height - h) : 0;
        el.style.maxHeight = `${Math.round(h * (rows + 0.5) + extra)}px`;
        el.dataset.capped = "";
      }
      if (now && now !== open) now.scrollIntoView({ block: "nearest" });
      open = now;
    };
    const ro = new ResizeObserver(measure);
    const watch = () => {
      ro.disconnect();
      for (const c of Array.from(el.children)) ro.observe(c);
    };
    // 行加了、少了，哪一行展开、收起：重量一次
    const mo = new MutationObserver((records) => {
      if (records.some((r) => r.type === "childList")) watch();
      if (records.some((r) => r.type === "childList" || r.target.parentElement === el)) measure();
    });
    mo.observe(el, { childList: true, subtree: true, attributes: true, attributeFilter: ["class"] });
    watch();
    measure();
    return () => {
      ro.disconnect();
      mo.disconnect();
    };
  }, [rows]);
  return (
    <div className={`scroll-list no-swipe ${className}`} role={label ? "group" : undefined} aria-label={label}>
      <div className="scroll-list-in" ref={inner}>
        {children}
      </div>
    </div>
  );
}
