// 一条消息：你说的；回答的——任务清单和状态行（Status.tsx）、正文（MarkdownView.tsx；[n] 点开在右边展开页边注，
// Sidenote.tsx）、反方（auditor 交回的原话，3.4.0 第 4 期；最新那条回答的块尾「再来一轮」）、问过的 ASK 卡（一行淡字，点开看全部）、历史交付卡和技能卡、
// 这一回改的文件和「撤销」（都在 cards/），和这一回怎么结束的（停了、月上限、拒答……）。
// 正在回答的那一回（LiveReply）：状态行一格格长出来，正文一边写一边出来。
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { FoldVertical, Pencil, Square, Swords } from "lucide-react";
import { api, type ChatBody, type ChatCite, type ChatLive, type ChatMessage, type ChatRebuttal, type ChatRef, type ChatStep, type ChatSummaryMark } from "@/shared/ipc";
import { useNav } from "@/app/nav";
import { RefMark, useAttachmentStatus } from "@/chat/Composer";
import { refAlive } from "@/chat/attachments";
import { money } from "@/shared/format";
import { paragraphsOf } from "@/chat/markdown";
import { Block } from "@/chat/MarkdownView";
import { Sidenote } from "@/chat/Sidenote";
import { Plan, Status } from "@/chat/Status";
import { AskedLine } from "@/chat/cards/AskedLine";
import { DeliverCard } from "@/chat/cards/DeliverCard";
import { UndoRow } from "@/chat/cards/UndoRow";
import { ChangeRows } from "@/chat/cards/ChangeRow";
import { composing } from "@/shared/ime";

/** 你说的。onEdit：改了这一句再答（重答的一版，2.0.0 第 10 期）；回车发，Esc、点别处收起 */
/** 首字下沉只给够长的第一段：一句短话（「派出去了」）下沉了像排错版 */
const CAP_MIN = 60;

export function YouLine({ body, onEdit }: { body: ChatBody; onEdit?: (text: string) => void }) {
  const [draft, setDraft] = useState<string | null>(null);
  if (draft !== null && onEdit)
    return (
      <div className="you is-editing">
        <textarea
          className="you-edit"
          value={draft}
          autoFocus
          rows={Math.min(8, draft.split("\n").length + 1)}
          onChange={(e) => setDraft(e.target.value)}
          onBlur={() => setDraft(null)}
          onKeyDown={(e) => {
            if (composing(e.nativeEvent)) return;
            if (e.key === "Escape") setDraft(null);
            else if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              const t = draft.trim();
              setDraft(null);
              if (t) onEdit(t);
            }
          }}
        />
      </div>
    );
  return (
    <p className="you selectable">
      你：
      {!!body.refs?.length && <Refs refs={body.refs} />}
      {body.text}
      {onEdit && (
        <button className="you-pen" aria-label="改了再答" onClick={() => setDraft(body.text ?? "")}>
          <Pencil size={13} />
        </button>
      )}
    </p>
  );
}

/** 站主那句 @ 点名的以前的、拖进来的附件：小标签，点了打开；删了、原件没了的画成虚线、点不了 */
export function Refs({ refs }: { refs: ChatRef[] }) {
  const nav = useNav();
  const chats = useQuery({ queryKey: ["chats"], queryFn: api.chatList, enabled: refs.length > 0 });
  const { paths, exists } = useAttachmentStatus(refs);
  return (
    <>
      {refs.map((x) => {
        const alive = refAlive(x, chats.data, paths, exists);
        return (
          <button
            key={x.uid}
            className={`pith-chip is-ref ${alive ? "" : "is-missing"}`}
            disabled={!alive}
            title={x.title}
            onClick={() => x.kind === "file" ? void api.chatAttachOpen(x.path).catch((e) => nav.say(String(e))) : nav.openChat({ kind: "chat", uid: x.uid })}
          >
            <RefMark item={x} />
            <span className="ref-t">{x.title}</span>
          </button>
        );
      })}{" "}
    </>
  );
}

/** 压过的地方：一条细线，点开看摘要。编号是这一支连着编的 [n]（Rust 换好的，2.0.3），点了照回答那样出页边注；
 *  cites 是这一支每个号对着的那一段 */
export function CompactMark({ mark, cites }: { mark: ChatSummaryMark; cites: Map<number, ChatCite> }) {
  const [open, setOpen] = useState(false);
  const [note, setNote] = useState<{ n: number; block: number; top: number } | null>(null);
  // 还没换成 [n] 的原文编号（老的、模拟的）去掉
  const text = mark.text.replace(/\s*[[【](?:[PW]\d+[\s,，、;；/／–-]*)+[\]】]/g, "");
  const paras = paragraphsOf(text);
  const onRefIn = (i: number) => (n: number, at?: HTMLElement) => {
    if (!cites.has(n)) return;
    const block = at?.closest(".pith-block");
    setNote((o) => (o?.n === n && o.block === i ? null : { n, block: i, top: at && block ? Math.max(0, Math.round(at.getBoundingClientRect().top - block.getBoundingClientRect().top - 6)) : 0 }));
  };
  return (
    <div className={`compact-mark ${open ? "is-open" : ""}`}>
      <button className="compact-line" onClick={() => setOpen(!open)} aria-expanded={open} aria-label="压缩的摘要">
        <i />
        <FoldVertical size={13} />
        <i />
      </button>
      {open && (
        <div className="compact-sum">
          {paras.map((p, i) => (
            <div key={i} className="pith-block">
              <Block text={p} open={note?.block === i ? note.n : null} onRef={onRefIn(i)} className="pith-p selectable" />
              {note?.block === i && cites.get(note.n) && <Sidenote cite={cites.get(note.n)!} top={note.top} />}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

/** 回答下面：重答、几版之间来回看 */
function ReplyActs({ you, busy, onRetry, onVariant }: { you: ChatMessage; busy: boolean; onRetry: (position: number) => void; onVariant: (position: number) => void }) {
  const v = you.variants;
  return (
    <span className="reply-acts">
      {v && v.positions.length > 1 && (
        <span className="reply-pager num">
          <button aria-label="上一版" disabled={busy || v.index <= 1} onClick={() => onVariant(v.positions[v.index - 2])}>
            ‹
          </button>
          {v.index} / {v.positions.length}
          <button aria-label="下一版" disabled={busy || v.index >= v.positions.length} onClick={() => onVariant(v.positions[v.index])}>
            ›
          </button>
        </span>
      )}
      <button className="pith-link reply-retry" disabled={busy} onClick={() => onRetry(you.position)}>
        重答
      </button>
    </span>
  );
}

/** 重答要的：这一回前面站主那一句、能不能点、点了做什么 */
type Retry = { you: ChatMessage; busy: boolean; onRetry: (position: number) => void; onVariant: (position: number) => void };

const ENDING: Partial<Record<NonNullable<ChatBody["ending"]>, string>> = {
  stopped: "停了",
  budget: "月上限",
  refusal: "拒答",
  truncated: "截断",
  error: "出错",
  limit: "先停",
  looping: "先停",
};

const WORD_ONLY = new Set<string>(["stopped", "truncated", "limit", "looping"]);

/** 反方（3.4.0 第 4 期，对峙 Hook）：auditor 交回的原话单独一块。块头「反方 · auditor · 模型」，几轮时每轮前面标数字，
 *  几轮模型不一样时模型名标在每一轮上；
 *  编号照回答的页边注能点（cites 是这条回答的）。again：块尾「再来一轮」（只给最新那条回答） */
function Rebuttals({ items, cites, again }: { items?: ChatRebuttal[]; cites?: ChatCite[]; again?: { busy: boolean; onAgain: () => void } }) {
  const [open, setOpen] = useState<number | null>(null);
  const [note, setNote] = useState<{ block: string; top: number } | null>(null);
  if (!items?.length) return null;
  const names = [...new Set(items.map((r) => r.label || r.model))];
  const many = items.length > 1;
  // 几轮的模型不一样：块头不写模型，每轮自己标
  const mixed = names.length > 1;
  const onRefIn = (key: string) => (n: number, at?: HTMLElement) => {
    if (!cites?.some((c) => c.n === n)) return;
    setOpen((o) => (o === n && note?.block === key ? null : n));
    const block = at?.closest(".pith-block");
    setNote({ block: key, top: at && block ? Math.max(0, Math.round(at.getBoundingClientRect().top - block.getBoundingClientRect().top - 6)) : 0 });
  };
  return (
    <section className="rebut">
      <p className="rebut-h">反方 · auditor{mixed ? "" : ` · ${names[0]}`}</p>
      {items.map((r) => (
        <div key={r.round} className={many ? "rebut-round" : undefined}>
          {many && <span className="rebut-n num">{r.round}</span>}
          <div className="rebut-body">
            {mixed && <p className="rebut-h">{r.label || r.model}</p>}
            {paragraphsOf(r.text).map((p, i) => {
              const key = `${r.round}:${i}`;
              const shown = note?.block === key ? cites?.find((c) => c.n === open && p.includes(`[${c.n}]`)) : undefined;
              return (
                <div key={i} className="pith-block">
                  <Block text={p} open={note?.block === key ? open : null} onRef={onRefIn(key)} className="pith-p selectable" />
                  {shown && <Sidenote cite={shown} top={note?.top} />}
                </div>
              );
            })}
          </div>
        </div>
      ))}
      {again && (
        <button className="pith-link rebut-more" disabled={again.busy} onClick={again.onAgain}>
          <Swords size={13} />
          再来一轮
        </button>
      )}
    </section>
  );
}

export function Reply({ msg, conv, first, retry, again }: { msg: ChatMessage; conv: string; first: boolean; retry?: Retry | null; again?: { busy: boolean; onAgain: () => void } }) {
  const b = msg.body;
  const [open, setOpen] = useState<number | null>(null);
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
  // 结束词后面只跟原因（出错、月上限、拒答）；停了、截断、先停只有结束词（旧消息里存着的说明句也不画）
  const why = b.ending && WORD_ONLY.has(b.ending) ? null : b.note;
  return (
    <div className="msg">
      <Plan items={b.plan} />
      <Status steps={b.steps ?? []} />
      {paragraphs.map((p, i) => (
        <div key={i} className="pith-block">
          <Block text={p} open={open} onRef={onRefIn(i)} className={`pith-p selectable ${first && i === 0 && p.length >= CAP_MIN ? "cap" : ""}`} />
          {b.cites
            ?.filter((c) => open === c.n && p.includes(`[${c.n}]`) && (noteAt ? noteAt.block === i : paragraphs.findIndex((x) => x.includes(`[${c.n}]`)) === i))
            .map((c) => <Sidenote key={c.n} cite={c} top={noteAt?.top} />)}
        </div>
      ))}
      <Rebuttals items={b.rebuttals} cites={b.cites} again={again} />
      {(b.asks ?? []).map((a) => (
        <AskedLine key={a.callId} asked={a} />
      ))}
      {(ending || why) && (
        <p className={`reply-note ${b.ending === "done" || b.ending === "asked" ? "" : `is-${b.ending}`}`}>
          {ending && <b>{ending}</b>}
          {why}
        </p>
      )}
      {b.mock && <span className="mock-tag">模拟</span>}
      {b.delivery && <DeliverCard delivery={b.delivery} />}
      <ChangeRows changes={b.changes} conv={conv}>
        {b.undo && b.undo.files.length > 0 && <UndoRow undo={b.undo} conv={conv} position={msg.position} />}
      </ChangeRows>
      {b.model && (
        <p className="reply-meta">
          {b.model}
          {typeof b.costUsd === "number" && b.costUsd > 0 && <span className="num"> · {money(b.costUsd)}</span>}
          {retry && <ReplyActs {...retry} />}
        </p>
      )}
    </div>
  );
}

/** 正在回答的那一回 */
export function LiveReply({ live, onStop }: { live: ChatLive; onStop: () => void }) {
  const steps: ChatStep[] = live.steps.length ? live.steps : [{ agent: "think", text: "在想" }];
  const paragraphs = paragraphsOf(live.text);
  const writing = paragraphs.length > 0;
  const shown: ChatStep[] = writing ? [...steps, { agent: "write", text: "在写" }] : steps;
  return (
    <div className="msg is-live">
      <Plan items={live.plan} live />
      <Status steps={shown} live />
      {paragraphs.map((p, i) => (
        <div key={i} className="pith-block">
          <Block text={p} open={null} onRef={() => {}} className={`pith-p selectable ${i === paragraphs.length - 1 ? "is-writing" : ""}`} />
        </div>
      ))}
      <Rebuttals items={live.rebuttals} />
      <ChangeRows changes={live.changes} conv="" />
      <button className="stop-btn live-stop" aria-label="停" onClick={onStop}>
        <Square size={8} fill="currentColor" strokeWidth={0} />
      </button>
    </div>
  );
}
