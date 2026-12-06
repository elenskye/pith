// 任务卡（2.0.0 第 13 期）：后台的活（查、搜、读）结束时对话里的一条（作者是 task）。结果卡同一个壳：那一种的印章、标题、几句；
// 点开一步展开全文（报告里的编号 Rust 存卡时已经换成 [n]，点了照回答那样出页边注），再点收回。做完不标，没做成、停了、没做完是一个圆点几个字。
import { useEffect, useMemo, useState } from "react";
import { ChevronDown } from "lucide-react";
import type { ChatBgTask, ChatBody, ChatMessage } from "@/shared/ipc";
import { CrewAvatar } from "@/shared/marks";
import { money } from "@/shared/format";
import { paragraphsOf } from "@/chat/markdown";
import { Block } from "@/chat/MarkdownView";
import { Sidenote } from "@/chat/Sidenote";
import { CREW_NAME, TASK_BADGE } from "@/chat/side";

/** body.task 是后台的活交回的（不是交接单的卡） */
export const isBgTask = (t: ChatBody["task"]): t is ChatBgTask => !!t && (t.kind === "find" || t.kind === "search" || t.kind === "read");

/** 展开、收起的时长（和 CSS 的 .bg-report 一样）；展开停稳以后页边注才露得出卡外 */
const UNFOLD_MS = 420;

export function BgTaskCard({ msg, conv }: { msg: ChatMessage; conv: string }) {
  const t = msg.body.task;
  const cites = msg.body.cites;
  const [open, setOpen] = useState(false);
  const [settled, setSettled] = useState(false);
  const [note, setNote] = useState<number | null>(null);
  const [noteAt, setNoteAt] = useState<{ block: number; top: number } | null>(null);
  const paragraphs = useMemo(() => (isBgTask(t) ? paragraphsOf(t.report) : []), [t]);
  useEffect(() => {
    if (!open) return;
    const f = setTimeout(() => setSettled(true), UNFOLD_MS);
    return () => clearTimeout(f);
  }, [open]);
  if (!isBgTask(t)) return null;
  const toggle = () => {
    if (open) {
      setNote(null);
      setSettled(false);
    }
    setOpen(!open);
  };
  const onRefIn = (i: number) => (n: number, at?: HTMLElement) => {
    setNote((o) => (o === n ? null : n));
    const block = at?.closest(".pith-block");
    setNoteAt(at && block ? { block: i, top: Math.max(0, Math.round(at.getBoundingClientRect().top - block.getBoundingClientRect().top - 6)) } : null);
  };
  const badge = TASK_BADGE[t.status];
  // 停了、没做成的没有全文：不展开
  const more = paragraphs.length > 0;
  return (
    <article className={`pith-deliver bg-card is-${t.status} ${open ? "is-open" : ""} ${settled ? "is-settled" : ""}`}>
      <button className="bg-card-top" onClick={more ? toggle : undefined} aria-expanded={more ? open : undefined} disabled={!more}>
        <CrewAvatar kind={t.kind} className="bg-card-av" />
        <span className="bg-card-text">
          <b className="pith-deliver-title">{t.title}</b>
          {t.summary && <span className="pith-deliver-desc">{t.summary}</span>}
        </span>
        <span className="bg-card-side">
          {badge && (
            <span className="bg-badge">
              <i className={`st-dot ${t.status === "failed" ? "is-fail" : t.status === "unfinished" ? "is-wait" : ""}`} />
              {badge}
            </span>
          )}
          {more && <ChevronDown size={15} className="bg-chev" />}
        </span>
      </button>
      {more && (
        <div className="bg-report" inert={!open}>
          <div>
            <div className="bg-report-in">
              {paragraphs.map((p, i) => (
                <div key={i} className="pith-block">
                  <Block text={p} open={note} onRef={onRefIn(i)} className="pith-p selectable" />
                  {cites
                    ?.filter((c) => note === c.n && p.includes(`[${c.n}]`) && (noteAt ? noteAt.block === i : paragraphs.findIndex((x) => x.includes(`[${c.n}]`)) === i))
                    .map((c) => <Sidenote key={c.n} cite={c} conv={conv} kb={null} top={noteAt?.top} />)}
                </div>
              ))}
              <p className="reply-meta">
                {CREW_NAME[t.kind]}
                {t.costUsd > 0 && <span className="num"> · {money(t.costUsd)}</span>}
              </p>
            </div>
          </div>
        </div>
      )}
    </article>
  );
}
