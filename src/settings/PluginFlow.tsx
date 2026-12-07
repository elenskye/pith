// 插件小窗里的流程图（plugin.json 的 pith.flow，摆法在 flowLayout.ts）：线一段段长出来、节点跟着冒出来（照设置枝桠的长法），
// 减弱动态效果时直接画好。点一步在下面展开技能里那一节的原文，再点收起。
import { useState } from "react";
import type { FlowNode, HandbookSkill } from "@/shared/ipc";
import { FLOW, layoutFlow, sectionOf } from "@/settings/flowLayout";

/** 一段接一段的间隔（秒） */
const STEP = 0.07;

export function PluginFlow({ flow, skills }: { flow: FlowNode[]; skills: HandbookSkill[] }) {
  const [on, setOn] = useState<string | null>(null);
  if (flow.length === 0) return null;
  const l = layoutFlow(flow);
  const picked = l.boxes.find((b) => b.key === on);
  const text = picked?.skill && picked.heading ? sectionOf(skills.find((s) => s.name === picked.skill)?.body ?? "", picked.heading) : "";
  const at = (order: number) => ({ "--d": `${(order * STEP).toFixed(2)}s` }) as React.CSSProperties;
  return (
    <div className="pl-flow">
      <svg viewBox={`${l.view.x} ${l.view.y} ${l.view.w} ${l.view.h}`} style={{ width: l.view.w, maxWidth: "100%" }} role="group" aria-label="流程">
        {l.segs.map((s) => (
          <path key={s.key} className={`pl-seg ${s.back ? "is-back" : ""}`} d={s.d} pathLength={1} style={at(s.order)} />
        ))}
        {l.tags.map((t) => (
          <text key={t.key} className="pl-tag" x={t.x} y={t.y} style={at(t.order)}>
            {t.text}
          </text>
        ))}
        {l.boxes.map((b) =>
          b.kind === "branch" ? (
            <g key={b.key} className="pl-node is-branch" style={at(b.order)}>
              <path d={`M${b.x} ${b.y}L${b.x + FLOW.d} ${b.y - FLOW.d}L${b.x + 2 * FLOW.d} ${b.y}L${b.x + FLOW.d} ${b.y + FLOW.d}Z`} />
              <text x={b.x + FLOW.d} y={b.y}>
                {b.label}
              </text>
            </g>
          ) : (
            <g
              key={b.key}
              className={`pl-node is-step ${on === b.key ? "is-on" : ""}`}
              style={at(b.order)}
              role="button"
              tabIndex={0}
              aria-pressed={on === b.key}
              aria-label={b.label}
              onClick={() => setOn(on === b.key ? null : b.key)}
              onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), setOn(on === b.key ? null : b.key))}
            >
              <rect x={b.x} y={b.y - b.h / 2} width={b.w} height={b.h} rx={b.h / 2} />
              <text x={b.x + b.w / 2} y={b.y}>
                {b.label}
              </text>
            </g>
          ),
        )}
      </svg>
      {text && (
        <div className="pl-section selectable" key={on}>
          {text}
        </div>
      )}
    </div>
  );
}
