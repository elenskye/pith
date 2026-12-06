// 问过的 ASK 卡：一行淡字「范围 → 16–24 岁 · 口径 → …」，点开看全部。
import { Fragment, useState } from "react";
import { Check } from "lucide-react";
import type { ChatAsk, ChatAsked } from "@/shared/ipc";
import { Agent } from "@/shared/marks";
import { labelOf } from "@/chat/ask";
import { changeSaid, isChangeAnswer, isChangeCard } from "@/chat/change";

export function AskedLine({ asked }: { asked: ChatAsked }) {
  const [open, setOpen] = useState(false);
  if (isChangeCard(asked.card)) return <ChangeAskedLine asked={asked} />;
  const a = isChangeAnswer(asked.answer) ? null : asked.answer;
  const rows = asked.card.questions.map((q, i) => {
    const p = a?.items?.[i];
    const said = [...(p?.picked ?? []).map((l) => labelOf(l).text), ...(p?.other ? [p.other] : [])];
    return { head: q.header || q.question, question: q.question, said: a?.skipped ? "跳过了" : asked.retired ? "没回答" : said.length ? said.join("、") : "—", note: p?.note ?? "" };
  });
  if (!asked.answer && !asked.retired) return null;
  return (
    <div className={`asked-line ${open ? "is-open" : ""}`}>
      <button className="asked-sum" onClick={() => setOpen((o) => !o)}>
        <Agent id="ask" className="pith-agent" once />
        <span>{a?.skipped || asked.retired ? `${rows.map((r) => r.head).join("、")} → ${rows[0]?.said}` : rows.map((r) => `${r.head} → ${r.said}`).join(" · ")}</span>
      </button>
      {open && (
        <dl className="asked-all">
          {rows.map((r, i) => (
            <Fragment key={i}>
              <dt>{r.question}</dt>
              <dd>
                {r.said}
                {r.note && <span className="asked-note">{r.note}</span>}
              </dd>
            </Fragment>
          ))}
        </dl>
      )}
    </div>
  );
}

/** 问过的改库卡（2.0.0 第 14 期）：一行「加标签 · 3 条 → 2 / 3」（全勾一个勾、全不勾「不要」），点开看勾了哪几项 */
function ChangeAskedLine({ asked }: { asked: ChatAsked }) {
  const [open, setOpen] = useState(false);
  const a = isChangeAnswer(asked.answer) ? asked.answer : null;
  if (!a && !asked.retired) return null;
  const n = a ? changeSaid(asked.card, a) : null;
  const said = !n ? "没回答" : n.checked === 0 ? "不要" : n.checked === n.total ? <Check size={13} strokeWidth={2.2} className="asked-tick" /> : `${n.checked} / ${n.total}`;
  return (
    <div className={`asked-line ${open ? "is-open" : ""}`}>
      <button className="asked-sum" onClick={() => setOpen((o) => !o)}>
        <Agent id="ask" className="pith-agent" once />
        <span>
          {asked.card.title} → <span className="num">{said}</span>
        </span>
      </button>
      {open && (
        <ul className="asked-changes">
          {(asked.card.changes ?? []).map((c) => (
            <li key={c.id} className={a?.checked?.includes(c.id) ? "" : "is-off"}>
              <span className={`ask-box ${a?.checked?.includes(c.id) ? "is-on" : ""}`} />
              {c.target}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** 1.1.0–1.3.x 存下的旧问题卡：照「问过的」那一行画（回答在站主下一句里，这里写「—」） */
export function legacyAsked(ask: ChatAsk): ChatAsked {
  const q = typeof ask === "string" ? { question: ask, options: [] as string[] } : ask;
  return {
    card: { questions: [{ question: q.question, header: "", multiSelect: false, options: q.options.map((label) => ({ label })) }] },
    callId: "legacy",
    answer: { skipped: false, items: [{ picked: [], other: "", note: "" }] },
  };
}
