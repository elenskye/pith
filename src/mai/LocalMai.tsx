import { useMemo } from "react";
import { useNav } from "@/app/nav";
import type { LocalGraph } from "@/shared/ipc";
import { localLayout } from "./localLayout";

export function LocalMai({ graph, uid }: { graph: LocalGraph; uid: string }) {
  const nav = useNav();
  const { points, lines, height } = useMemo(() => localLayout(graph), [graph]);

  return (
    <section className="sp-sec mai-rail">
      <div className="mai-rail-head">
        <b>脉</b>
        <button className="pith-link" onClick={() => nav.openMai({ uid, focus: graph.center, lit: graph.lit, local: graph })}>到脉页看</button>
      </div>
      <svg className="mai-rail-svg" viewBox={`0 0 270 ${height}`} role="img" aria-label="这次对话碰到的那一片脉">
        {lines.map(({ key, a, b, lit }) => (
          <path key={key} className={lit ? "mai-rail-line is-lit" : "mai-rail-line"} pathLength={1} d={`M${a.x} ${a.y}L${b.x} ${b.y}`} />
        ))}
        {points.map((p) => <circle key={p.key} className={`mai-rail-dot is-${p.tone}`} cx={p.x} cy={p.y} r={p.r} />)}
        {points.filter((p) => p.tone !== "gray").map((p) => {
          const title = p.tone === "center" ? "这次对话" : p.title;
          const chars = Array.from(title);
          const label = chars.length > 12 ? chars.slice(0, 11).join("") + "…" : title;
          return (
            <text key={p.key} className={`mai-rail-label is-${p.tone}`} x={Math.max(70, Math.min(200, p.x))} y={p.y + (p.tone === "center" ? 18 : -p.r - 7)} textAnchor="middle">
              {label}{label !== title && <title>{title}</title>}
            </text>
          );
        })}
      </svg>
    </section>
  );
}
