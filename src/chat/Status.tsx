// 回答顶上的几行：谁在答（点名的角色）、任务清单（update_plan）、状态行（每一步一个 Agent 图标）、任务板（这一回派的「工」「审」，第 13 期起也有查、搜、读）。
import type { ChatBoardItem, ChatPlanItem, ChatStep, Role } from "@/shared/ipc";
import { Check } from "lucide-react";
import { Agent, Avatar, CrewAvatar } from "@/shared/marks";
import { roleTone, useNav } from "@/app/nav";
import { CREW_NAME } from "@/chat/side";

/** 谁在答：这段对话的主角色（`main`；删了的照 Picky）不写，`@` 点名的、被请来的（`guest`）总写。
 *  点头像：下一句由它答（输入框上出它的小标签，发一句就收回，2.0.0 第 12 期） */
export function Who({ author, main, roles, live, guest }: { author: string; main: string; roles: Role[]; live?: boolean; guest?: boolean }) {
  const nav = useNav();
  const role = roles.find((r) => r.uid === author);
  const i = roles.findIndex((r) => r.uid === author);
  const mainUid = roles.some((r) => r.uid === main) ? main : "pith";
  if (!role || (!guest && role.uid === mainUid)) return null;
  const av = <Avatar role={role} tone={roleTone(i)} />;
  return (
    <div className="who">
      {live ? (
        av
      ) : (
        <button className="who-pick" aria-label={role.name} onClick={() => nav.compose({ role: role.uid })}>
          {av}
        </button>
      )}
      <b>{role.name}</b>
    </div>
  );
}

/** 状态行：主线的格子一格格排开；子代理的步骤收在派它的那一格后面，小一号。live 时最后一格在走 */
export function Status({ steps, live }: { steps: ChatStep[]; live?: boolean }) {
  if (steps.length === 0) return null;
  const last = steps.length - 1;
  return (
    <p className="pith-status">
      {steps.map((s, i) => (
        <span key={i} className={`pith-status-step ${s.sub ? "is-sub" : ""} ${live && i === last ? "is-run" : "is-done"}`}>
          <Agent id={s.agent} className="pith-agent" />
          <span className={live && i === last ? "pith-shimmer" : ""}>{s.text}</span>
        </span>
      ))}
    </p>
  );
}

/** 任务板（2.0.0 第 7 期）：这一回派的子代理，一行一个：圆点是状态、它那一种的印章，后面是划给它的文件 */
export function Board({ items }: { items?: ChatBoardItem[] }) {
  if (!items?.length) return null;
  return (
    <ul className="board">
      {items.map((b) => (
        <li key={b.id} className={`board-item is-${b.status}`}>
          <i className={`st-dot ${BOARD_DOT[b.status]}`} aria-label={BOARD_STATUS[b.status]} />
          <span title={CREW_NAME[b.kind] ?? b.kind}>
            <CrewAvatar kind={b.kind} className="board-av" />
          </span>
          <span className="board-title">{b.title}</span>
          {!!b.paths?.length && <span className="board-paths">{b.paths.join("  ")}</span>}
        </li>
      ))}
    </ul>
  );
}

const BOARD_STATUS: Record<ChatBoardItem["status"], string> = { waiting: "排着", running: "在做", done: "做完", failed: "没做成" };
const BOARD_DOT: Record<ChatBoardItem["status"], string> = { waiting: "", running: "is-run", done: "is-done", failed: "is-fail" };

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
