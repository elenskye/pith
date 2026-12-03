// ASK 卡（2.0.0 第 5 期，decisions/0047「ASK 卡」）：从输入框那里升起来、替掉输入框。上面一排页签（答了的带勾），
// 几题的最后一个页签「核对」列出全部回答、点「提交」；一题单选的点了就交。数字键选、↑↓ 走、←→ 换页签、↵ 确认；
// 多选是方框；选项下面一行说明；落在有预览的选项上时右边出预览（用回答的渲染），预览下能记一句话。
// 「其他」卡片自带；「跳过，直接说」交回跳过、输入框回来。花钱的卡（kind = spend）只有「允许 / 不要」。
import { useEffect, useMemo, useRef, useState } from "react";
import type { AskAnswer, AskCard, AskPicked } from "@/shared/ipc";
import { Agent } from "@/shared/marks";
import { Markdown } from "@/chat/Reply";

const RECOMMENDED = "（推荐）";

/** 选项的字和「推荐」小标签 */
export function labelOf(label: string): { text: string; recommended: boolean } {
  const recommended = label.endsWith(RECOMMENDED) || label.endsWith("(Recommended)");
  return { text: recommended ? label.replace(RECOMMENDED, "").replace("(Recommended)", "").trim() : label, recommended };
}

const empty = (): AskPicked => ({ picked: [], other: "", note: "" });

export function AskPanel({ card, onAnswer, busy }: { card: AskCard; onAnswer: (a: AskAnswer) => void; busy?: boolean }) {
  // spend（花钱）、confirm（出沙箱、高危命令、撤销冲突）：只有给的几项，没有「其他」「跳过」
  const spend = card.kind === "spend" || card.kind === "confirm";
  const qs = card.questions;
  // 一题单选：点了就交；别的有「核对」页签
  const quick = qs.length === 1 && !qs[0].multiSelect;
  const tabs = quick ? 1 : qs.length + 1;
  const [tab, setTab] = useState(0);
  const [focus, setFocus] = useState<number[]>(() => qs.map(() => 0));
  const [items, setItems] = useState<AskPicked[]>(() => qs.map(empty));
  const otherRef = useRef<HTMLInputElement>(null);
  const noteRef = useRef<HTMLInputElement>(null);
  const review = !quick && tab === qs.length;
  const q = review ? null : qs[tab];
  // 选项的个数（加上「其他」）
  const rows = q ? q.options.length + (spend ? 0 : 1) : 0;
  const at = review ? -1 : focus[tab];
  const done = (i: number) => items[i].picked.length > 0 || items[i].other.trim().length > 0;
  const all = qs.every((_, i) => done(i));

  const submit = (next: AskPicked[] = items) => {
    if (busy) return;
    onAnswer({ skipped: false, items: next.map((p) => ({ ...p, other: p.other.trim(), note: p.note.trim() })) });
  };
  const skip = () => !busy && onAnswer({ skipped: true, items: [] });
  const setFocusAt = (i: number) => setFocus((f) => f.map((x, j) => (j === tab ? i : x)));
  const update = (fn: (p: AskPicked) => AskPicked) => {
    const next = items.map((p, j) => (j === tab ? fn(p) : p));
    setItems(next);
    return next;
  };
  const advance = () => setTab((t) => Math.min(t + 1, tabs - 1));

  /** 选第 i 个（「其他」是最后一个） */
  const choose = (i: number) => {
    if (!q) return;
    setFocusAt(i);
    if (i === q.options.length) {
      otherRef.current?.focus();
      return;
    }
    const label = q.options[i].label;
    if (q.multiSelect) {
      update((p) => ({ ...p, picked: p.picked.includes(label) ? p.picked.filter((x) => x !== label) : [...p.picked, label] }));
      return;
    }
    const next = update((p) => ({ ...p, picked: [label], other: "" }));
    if (quick) submit(next);
    else advance();
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement;
      if (typing) {
        if (e.key === "Enter" && !e.isComposing) {
          e.preventDefault();
          (e.target as HTMLElement).blur();
          if (quick && items[0].other.trim()) submit();
          else if (!quick) advance();
        }
        if (e.key === "Escape") (e.target as HTMLElement).blur();
        return;
      }
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (e.key === "ArrowLeft" && tabs > 1) {
        e.preventDefault();
        setTab((t) => Math.max(0, t - 1));
      } else if (e.key === "ArrowRight" && tabs > 1) {
        e.preventDefault();
        advance();
      } else if (e.key === "ArrowDown" && q) {
        e.preventDefault();
        setFocusAt(Math.min(rows - 1, at + 1));
      } else if (e.key === "ArrowUp" && q) {
        e.preventDefault();
        setFocusAt(Math.max(0, at - 1));
      } else if (e.key === "Enter") {
        e.preventDefault();
        if (review) {
          if (all) submit();
        } else choose(at);
      } else if (/^[1-9]$/.test(e.key) && q) {
        const i = Number(e.key) - 1;
        if (i < rows) {
          e.preventDefault();
          choose(i);
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const preview = q && at >= 0 && at < q.options.length ? q.options[at].preview : undefined;
  const summary = useMemo(() => qs.map((qq, i) => ({ head: qq.header || qq.question, said: [...items[i].picked.map((l) => labelOf(l).text), ...(items[i].other.trim() ? [items[i].other.trim()] : [])] })), [qs, items]);

  return (
    <div className={`ask-panel ${spend ? "is-spend" : ""}`} role="dialog" aria-label="问你">
      <div className="ask-top">
        <Agent id="ask" className="pith-agent ask-mark" />
        {tabs > 1 && (
          <div className="ask-tabs" role="tablist">
            {qs.map((qq, i) => (
              <button key={i} role="tab" aria-selected={tab === i} className={`ask-tab ${tab === i ? "is-on" : ""} ${done(i) ? "is-done" : ""}`} onClick={() => setTab(i)}>
                {done(i) && <span className="ask-tick">✓</span>}
                {qq.header || `${i + 1}`}
              </button>
            ))}
            <button role="tab" aria-selected={review} className={`ask-tab ${review ? "is-on" : ""}`} onClick={() => setTab(qs.length)}>
              核对
            </button>
          </div>
        )}
        {!spend && (
          <button className="pith-link ask-skip" onClick={skip} disabled={busy}>
            跳过，直接说
          </button>
        )}
      </div>
      {q && (
        <div className={`ask-body ${preview !== undefined ? "has-preview" : ""}`}>
          <div className="ask-main">
            <p className="ask-question">{q.question}</p>
            <div className="ask-options" role={q.multiSelect ? "group" : "radiogroup"}>
              {q.options.map((o, i) => {
                const l = labelOf(o.label);
                const on = items[tab].picked.includes(o.label);
                return (
                  <button key={i} className={`ask-option ${i === at ? "is-focus" : ""} ${on ? "is-on" : ""}`} role={q.multiSelect ? "checkbox" : "radio"} aria-checked={on} onMouseEnter={() => setFocusAt(i)} onClick={() => choose(i)}>
                    <span className="ask-key num">{i + 1}</span>
                    {q.multiSelect && <span className={`ask-box ${on ? "is-on" : ""}`} />}
                    <span className="ask-text">
                      <span className="ask-label">
                        {l.text}
                        {l.recommended && <span className="ask-rec">推荐</span>}
                      </span>
                      {o.description && <span className="ask-desc">{o.description}</span>}
                    </span>
                  </button>
                );
              })}
              {!spend && (
                <label className={`ask-option is-other ${at === q.options.length ? "is-focus" : ""}`} onMouseEnter={() => setFocusAt(q.options.length)}>
                  <span className="ask-key num">{q.options.length + 1}</span>
                  <input
                    ref={otherRef}
                    className="ask-other"
                    placeholder="其他"
                    value={items[tab].other}
                    onFocus={() => setFocusAt(q.options.length)}
                    onChange={(e) => update((p) => ({ ...p, other: e.target.value, picked: q.multiSelect ? p.picked : [] }))}
                  />
                </label>
              )}
            </div>
          </div>
          {preview !== undefined && (
            <div className="ask-preview">
              <div className="ask-preview-body">
                <Markdown text={preview} />
              </div>
              <input ref={noteRef} className="ask-note" placeholder="记一句" value={items[tab].note} onChange={(e) => update((p) => ({ ...p, note: e.target.value }))} />
            </div>
          )}
        </div>
      )}
      {review && (
        <div className="ask-review">
          {summary.map((s, i) => (
            <button key={i} className="ask-review-row" onClick={() => setTab(i)}>
              <span className="ask-review-head">{s.head}</span>
              <span className={s.said.length ? "" : "ask-missing"}>{s.said.length ? s.said.join("、") : "—"}</span>
            </button>
          ))}
          <button className="pith-button ask-submit" onClick={() => submit()} disabled={!all || busy}>
            提交
          </button>
        </div>
      )}
    </div>
  );
}
