// 回答顶上的几行：任务清单（update_plan）、状态行（每一步一个 Agent 图标）。
import type { ChatPlanItem, ChatStep } from "@/shared/ipc";
import { Check } from "lucide-react";
import { Agent } from "@/shared/marks";

/** 主对话逐格排开。并行子代理各成一组，各自显示做到哪一步。连着的同名几格并成一格，后面跟次数 */
export function Status({ steps, live, label }: { steps: ChatStep[]; live?: boolean; label?(step: ChatStep): string }) {
  if (steps.length === 0) return null;
  const shown = (i: number) => label?.(steps[i]) ?? steps[i].text;
  const same = (a: number, b: number) => steps[a].agent === steps[b].agent && shown(a) === shown(b);
  /** 一串格子里连着同名的并成一段 */
  const runs = (list: number[]) => list.reduce<number[][]>((out, i) => {
    const last = out.at(-1);
    if (last && same(last[last.length - 1], i)) last.push(i);
    else out.push([i]);
    return out;
  }, []);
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
  const step = (run: number[], running: boolean) => {
    const i = run[run.length - 1];
    const title = label ? [...new Set(run.map((j) => steps[j].text))].join("\n") : undefined;
    return (
      <span key={run[0]} className={`pith-status-step ${running ? "is-run" : "is-done"}`} title={title}>
        <Agent id={steps[i].agent} className="pith-agent" />
        <span className={running ? "pith-shimmer" : ""}>{shown(i)}</span>
        {run.length > 1 && <span className="num">{run.length}</span>}
      </span>
    );
  };
  // 不属于子代理的格子：连着同名的并起来（中间隔着子代理那一组的不并）
  const items = groups.reduce<{ group: number[]; delegated: boolean }[]>((out, group) => {
    const delegated = !!steps[group[0]].delegate;
    const last = out.at(-1);
    if (!delegated && last && !last.delegated && same(last.group[last.group.length - 1], group[0])) last.group.push(group[0]);
    else out.push({ group: [...group], delegated });
    return out;
  }, []);
  return (
    <p className="pith-status">
      {items.map(({ group, delegated }) => {
        if (!delegated) return step(group, !!live && group[group.length - 1] === steps.length - 1);
        const [first, ...rest] = group;
        const last = rest.at(-1) ?? first;
        const running = !!live && steps[last].delegate?.phase !== "done";
        return (
          <span key={first} className="pith-delegate">
            {step([first], running && last === first)}
            {rest.length > 0 && (
              <span className="pith-delegate-steps">
                {runs(rest).map((run) => step(run, running && run[run.length - 1] === last))}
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
