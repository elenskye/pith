// 回答顶上的几行：任务清单（update_plan）、状态行（每一步一个 Agent 图标）。
import type { ChatPlanItem, ChatStep } from "@/shared/ipc";
import { Check } from "lucide-react";
import { Agent } from "@/shared/marks";

/** 主对话逐格排开。并行子代理各成一组，各自显示做到哪一步。 */
export function Status({ steps, live, label }: { steps: ChatStep[]; live?: boolean; label?(step: ChatStep): string }) {
  if (steps.length === 0) return null;
  const groups: number[][] = [];
  const active = new Map<string, number[]>();
  steps.forEach(({ delegate }, i) => {
    if (!delegate) {
      groups.push([i]);
      return;
    }
    const group = active.get(delegate.id) ?? [];
    if (!group.length) {
      groups.push(group);
      active.set(delegate.id, group);
    }
    group.push(i);
    if (delegate.phase === "done") active.delete(delegate.id);
  });
  const step = (i: number, running: boolean) => (
    <span key={i} className={`pith-status-step ${running ? "is-run" : "is-done"}`} title={label ? steps[i].text : undefined}>
      <Agent id={steps[i].agent} className="pith-agent" />
      <span className={running ? "pith-shimmer" : ""}>{label?.(steps[i]) ?? steps[i].text}</span>
    </span>
  );
  return (
    <p className="pith-status">
      {groups.map(([first, ...rest]) => {
        if (!steps[first].delegate) return step(first, !!live && first === steps.length - 1);
        const last = rest.at(-1) ?? first;
        const running = !!live && steps[last].delegate?.phase !== "done";
        return (
          <span key={first} className="pith-delegate">
            {step(first, running && last === first)}
            {rest.length > 0 && (
              <span className="pith-delegate-steps">
                {rest.map((i) => step(i, running && i === last))}
              </span>
            )}
          </span>
        );
      })}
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
