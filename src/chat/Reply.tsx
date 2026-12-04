// 一条消息：你说的；Pith（或点名的角色）的——状态行和任务板（Status.tsx）、正文（MarkdownView.tsx；[n] 点开在右边展开页边注，
// Sidenote.tsx）、问过的 ASK 卡（一行淡字，点开看全部；2.0.0 以前的问题卡也画成这一行）、交付卡、交接单的卡、提议写的项目技能、
// 这一回改的文件和「撤销」（都在 cards/），和这一回怎么结束的（停了、月上限、拒答……）。
// 正在回答的那一回（LiveReply）：状态行一格格长出来，正文一边写一边出来。
import { useState } from "react";
import type { ChatBody, ChatLive, ChatMessage, ChatStep, Role } from "@/shared/ipc";
import { money } from "@/research/labels";
import { paragraphsOf } from "@/chat/markdown";
import { Block } from "@/chat/MarkdownView";
import { Sidenote } from "@/chat/Sidenote";
import { Board, Status, Who } from "@/chat/Status";
import { AskedLine, legacyAsked } from "@/chat/cards/AskedLine";
import { DeliverCard } from "@/chat/cards/DeliverCard";
import { SkillCard } from "@/chat/cards/SkillCard";
import { TaskCard } from "@/chat/cards/TaskCard";
import { UndoRow } from "@/chat/cards/UndoRow";

export function YouLine({ body, roles }: { body: ChatBody; roles: Role[] }) {
  const r = roles.find((x) => x.uid === body.role);
  return (
    <p className="you selectable">
      你：{r && r.uid !== "pith" && <b>@{r.name} </b>}
      {body.text}
    </p>
  );
}

const ENDING: Partial<Record<NonNullable<ChatBody["ending"]>, string>> = {
  stopped: "停了",
  budget: "月上限",
  refusal: "拒答",
  truncated: "截断",
  error: "出错",
  limit: "先停",
  looping: "先停",
};

export function Reply({ msg, conv, roles, first }: { msg: ChatMessage; conv: string; roles: Role[]; first: boolean }) {
  const b = msg.body;
  const [open, setOpen] = useState<number | null>(null);
  const role = roles.find((r) => r.uid === msg.author);
  // 页边注对齐点的那个编号所在的行（以前总在这一截的顶上：长的一截、表格里点下面的编号，页边注在屏幕外面）
  // 同一个编号在几段里都有时，只在点的那一段旁边出（以前每一段都出一份）
  const [noteAt, setNoteAt] = useState<{ block: number; top: number } | null>(null);
  const onRefIn = (i: number) => (n: number, at?: HTMLElement) => {
    setOpen((o) => (o === n ? null : n));
    const block = at?.closest(".pith-block");
    setNoteAt(at && block ? { block: i, top: Math.max(0, Math.round(at.getBoundingClientRect().top - block.getBoundingClientRect().top - 6)) } : null);
  };
  const paragraphs = b.paragraphs ?? [];
  const ending = b.ending && ENDING[b.ending];
  return (
    <div className="msg">
      <Who author={msg.author} roles={roles} />
      <Status steps={b.steps ?? []} />
      <Board items={b.board} />
      {paragraphs.map((p, i) => (
        <div key={i} className="pith-block">
          <Block text={p} open={open} onRef={onRefIn(i)} className={`pith-p selectable ${first && i === 0 ? "cap" : ""}`} />
          {b.cites
            ?.filter((c) => open === c.n && p.includes(`[${c.n}]`) && (noteAt ? noteAt.block === i : paragraphs.findIndex((x) => x.includes(`[${c.n}]`)) === i))
            .map((c) => <Sidenote key={c.n} cite={c} conv={conv} kb={b.delivery?.kb?.uid ?? null} top={noteAt?.top} />)}
        </div>
      ))}
      {b.ask && <AskedLine asked={legacyAsked(b.ask)} />}
      {(b.asks ?? []).map((a) => (
        <AskedLine key={a.callId} asked={a} />
      ))}
      {(ending || b.note) && (
        <p className={`reply-note ${b.ending === "done" || b.ending === "asked" ? "" : `is-${b.ending}`}`}>
          {ending && <b>{ending}</b>}
          {b.note}
        </p>
      )}
      {b.mock && <span className="mock-note">模拟</span>}
      <DeliverCard msg={msg} conv={conv} by={role ? role.name : "Pith"} />
      {b.task && <TaskCard task={b.task} />}
      {b.skill && <SkillCard skill={b.skill} conv={conv} position={msg.position} />}
      {b.undo && b.undo.files.length > 0 && <UndoRow undo={b.undo} conv={conv} position={msg.position} />}
      {b.model && (
        <p className="reply-meta">
          {b.model}
          {typeof b.costUsd === "number" && b.costUsd > 0 && <span className="num"> · {money(b.costUsd)}</span>}
        </p>
      )}
    </div>
  );
}

/** 正在回答的那一回 */
export function LiveReply({ live, roles, onStop }: { live: ChatLive; roles: Role[]; onStop: () => void }) {
  const steps: ChatStep[] = live.steps.length ? live.steps : [{ agent: "think", text: "在想" }];
  const paragraphs = paragraphsOf(live.text);
  const writing = paragraphs.length > 0;
  const shown: ChatStep[] = writing ? [...steps, { agent: "write", text: "在写" }] : steps;
  return (
    <div className="msg is-live">
      <Who author={live.author} roles={roles} />
      <Status steps={shown} live />
      <Board items={live.board} />
      {paragraphs.map((p, i) => (
        <div key={i} className="pith-block">
          <Block text={p} open={null} onRef={() => {}} className={`pith-p selectable ${i === paragraphs.length - 1 ? "is-writing" : ""}`} />
        </div>
      ))}
      <button className="pith-link live-stop" onClick={onStop}>
        停
      </button>
    </div>
  );
}
