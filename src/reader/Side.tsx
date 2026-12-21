import { useEffect, useRef, useState } from "react";
import { readOutline, renderThumbnail, type EditorViewer, type OutlineEntry } from "@elenskye/engine-pdf-web";

/** 左边一栏：目录（PDF 自己的书签）、缩略图。只看：点了跳页 */
export function Side({ mode, onMode, viewer, pages, current, onGo }: { mode: "outline" | "thumbs"; onMode: (m: "outline" | "thumbs") => void; viewer: EditorViewer; pages: number; current: number; onGo: (n: number | null) => void }) {
  const [outline, setOutline] = useState<OutlineEntry[] | null>(null);
  useEffect(() => {
    const pdf = viewer.document;
    if (pdf) void readOutline(pdf).then(setOutline, () => setOutline([]));
  }, [viewer]);
  return (
    <aside className="rd-side">
      <div className="rd-side-tabs">
        <button className={mode === "outline" ? "is-on" : ""} onClick={() => onMode("outline")}>
          目录
        </button>
        <button className={mode === "thumbs" ? "is-on" : ""} onClick={() => onMode("thumbs")}>
          缩略图
        </button>
      </div>
      <div className="rd-side-body">
        {mode === "outline" ? (
          outline === null ? null : outline.length === 0 ? (
            <p className="empty-note rd-empty">没有</p>
          ) : (
            <Tree items={outline} current={current} onGo={onGo} />
          )
        ) : (
          <Thumbs viewer={viewer} pages={pages} current={current} onGo={onGo} />
        )}
      </div>
    </aside>
  );
}

function Tree({ items, current, onGo, depth = 0 }: { items: OutlineEntry[]; current: number; onGo: (n: number | null) => void; depth?: number }) {
  return (
    <ul className="rd-tree">
      {items.map((o, i) => (
        <li key={`${i}-${o.title}`}>
          <button className={o.page === current ? "is-on" : ""} style={{ paddingLeft: 10 + depth * 14 }} disabled={o.page === null} onClick={() => onGo(o.page)}>
            <span>{o.title}</span>
            {o.page !== null && <i className="num">{o.page}</i>}
          </button>
          {o.children.length > 0 && <Tree items={o.children} current={current} onGo={onGo} depth={depth + 1} />}
        </li>
      ))}
    </ul>
  );
}

/** 缩略图：看得见才画（一页一张小图，画过的留着） */
function Thumbs({ viewer, pages, current, onGo }: { viewer: EditorViewer; pages: number; current: number; onGo: (n: number | null) => void }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const root = box.current;
    const pdf = viewer.document;
    if (!root || !pdf) return;
    const io = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          const c = e.target as HTMLCanvasElement;
          if (!e.isIntersecting || c.dataset.drawn) continue;
          c.dataset.drawn = "1";
          void renderThumbnail(pdf, { source: 0, page: Number(c.dataset.page), rotate: 0 }, c, 150).catch(() => {});
        }
      },
      { root, rootMargin: "200px" },
    );
    root.querySelectorAll("canvas").forEach((c) => io.observe(c));
    return () => io.disconnect();
  }, [viewer, pages]);
  useEffect(() => {
    box.current?.querySelector(`[data-page="${current}"]`)?.closest("button")?.scrollIntoView({ block: "nearest" });
  }, [current]);
  return (
    <div ref={box} className="rd-thumbs">
      {Array.from({ length: pages }, (_, i) => i + 1).map((n) => (
        <button key={n} className={n === current ? "is-on" : ""} onClick={() => onGo(n)} aria-label={`第 ${viewer.label(n) ?? n} 页`}>
          <canvas data-page={n} />
          <span className="num">{viewer.label(n) ?? n}</span>
        </button>
      ))}
    </div>
  );
}

