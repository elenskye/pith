// 问过的 ASK 卡：一行淡字「范围 → 16–24 岁 · 口径 → …」，点开看全部。
import { Fragment, useState } from "react";
import type { ChatAsk, ChatAsked } from "@/shared/ipc";
import { Agent } from "@/shared/marks";
import { labelOf } from "@/chat/ask";

export function AskedLine({ asked }: { asked: ChatAsked }) {
  const [open, setOpen] = useState(false);
  const rows = asked.card.questions.map((q, i) => {
    const p = asked.answer?.items?.[i];
    const said = [...(p?.picked ?? []).map((l) => labelOf(l).text), ...(p?.other ? [p.other] : [])];
    return { head: q.header || q.question, question: q.question, said: asked.answer?.skipped ? "跳过了" : asked.retired ? "没回答" : said.length ? said.join("、") : "—", note: p?.note ?? "" };
  });
  if (!asked.answer && !asked.retired) return null;
  return (
    <div className={`asked-line ${open ? "is-open" : ""}`}>
      <button className="asked-sum" onClick={() => setOpen((o) => !o)}>
        <Agent id="ask" className="pith-agent" once />
        <span>{asked.answer?.skipped || asked.retired ? `${rows.map((r) => r.head).join("、")} → ${rows[0]?.said}` : rows.map((r) => `${r.head} → ${r.said}`).join(" · ")}</span>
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

/** 1.1.0–1.3.x 存下的旧问题卡：照「问过的」那一行画（回答在站主下一句里，这里写「—」） */
export function legacyAsked(ask: ChatAsk): ChatAsked {
  const q = typeof ask === "string" ? { question: ask, options: [] as string[] } : ask;
  return {
    card: { questions: [{ question: q.question, header: "", multiSelect: false, options: q.options.map((label) => ({ label })) }] },
    callId: "legacy",
    answer: { skipped: false, items: [{ picked: [], other: "", note: "" }] },
  };
}
