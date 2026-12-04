// 回答顶上的几行：谁在答（点名的角色）、状态行（每一步一个 Agent 图标）、任务板（这一回派的「工」「审」）。
import type { ChatBoardItem, ChatStep, Role } from "@/shared/ipc";
import { Agent } from "@/shared/marks";
import { roleTone } from "@/app/nav";

export function Who({ author, roles }: { author: string; roles: Role[] }) {
  const role = roles.find((r) => r.uid === author);
  const i = roles.findIndex((r) => r.uid === author);
  if (!role || role.uid === "pith") return null;
  return (
    <div className="who">
      <i className="av" style={{ background: `color-mix(in srgb, ${roleTone(i)} 26%, var(--color-page))` }}>
        {role.mark}
      </i>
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

/** 任务板（2.0.0 第 7 期）：这一回派的「工」「审」，一行一个：圆点是状态，后面是划给它的文件 */
export function Board({ items }: { items?: ChatBoardItem[] }) {
  if (!items?.length) return null;
  return (
    <ul className="board">
      {items.map((b) => (
        <li key={b.id} className={`board-item is-${b.status}`}>
          <i className="board-dot" aria-label={BOARD_STATUS[b.status]} />
          <b>{b.kind === "work" ? "工" : "审"}</b>
          <span className="board-title">{b.title}</span>
          {!!b.paths?.length && <span className="board-paths">{b.paths.join("  ")}</span>}
        </li>
      ))}
    </ul>
  );
}

const BOARD_STATUS: Record<ChatBoardItem["status"], string> = { waiting: "排着", running: "在做", done: "做完", failed: "没做成" };
