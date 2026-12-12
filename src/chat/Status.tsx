// 回答顶上的几行：任务清单（update_plan）、状态行（每一步一个 Agent 图标）。
import type { ChatPlanItem, ChatStep } from "@/shared/ipc";
import { Check } from "lucide-react";
import { Agent } from "@/shared/marks";

/** 状态行：格子一格格排开。live 时最后一格在走 */
export function Status({ steps, live }: { steps: ChatStep[]; live?: boolean }) {
  if (steps.length === 0) return null;
  const last = steps.length - 1;
  return (
    <p className="pith-status">
      {steps.map((s, i) => (
        <span key={i} className={`pith-status-step ${live && i === last ? "is-run" : "is-done"}`}>
          <Agent id={s.agent} className="pith-agent" />
          <span className={live && i === last ? "pith-shimmer" : ""}>{s.text}</span>
        </span>
      ))}
    </p>
  );
}

/** 任务清单（2.0.0 第 11 期）：一项一行，没做是空圈、在做是会呼吸的实心点、做完是勾（字淡下去）。不写说明 */
export function Plan({ items, live }: { items?: ChatPlanItem[]; live?: boolean }) {
  if (!items?.length) return null;
  return (
    <ul className={`plan ${live ? "is-live" : ""}`}>
      {items.map((p, i) => (
        <li key={i} className={`plan-item is-${p.status}`}>
          <i className="plan-mark" aria-label={PLAN_STATUS[p.status]}>
            {p.status === "completed" && <Check size={10} strokeWidth={2.6} />}
          </i>
          <span>{p.content}</span>
        </li>
      ))}
    </ul>
  );
}

const PLAN_STATUS: Record<ChatPlanItem["status"], string> = { pending: "没做", in_progress: "在做", completed: "做完" };
