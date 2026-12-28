// 改库卡（ASK 卡的一种，kind = change）：权限是「先问」的写工具，后端先试写过了才出这张卡。
// 一项一行：勾（默认全勾；「先关 Word」再出的卡照上次勾的）、改的是谁、改哪、前后对比（原来的删除线、改成的加粗；加的只有加粗、删的只有删除线），不写说明。
// 一个按钮：勾了几项是「确认」，全不勾变成「不要」（库不变）；三项以上头上多一个总勾。
// Word 开着的那份的改动卡（tool 是 word_*，2.0.5）：一段一行，对比照字比（diffProse），对比占整行；whole 的卡整张要或不要（点哪一行都是全勾、全不勾）。
// 改的是站主的库：照花钱卡、高危卡只认鼠标（数字、回车、空格都不管，勾和按钮不进 Tab 的顺序，`docs/decisions/agent.md`）。确认后卡收起、输入框回来。
import { useEffect, useRef, useState } from "react";
import type { AskCard, ChangeAnswer } from "@/shared/ipc";
import { Agent } from "@/shared/marks";
import { diffParts, diffProse, initialChecked, toggleAll } from "@/chat/change";

export function ChangePanel({ card, onAnswer, busy }: { card: AskCard; onAnswer: (a: ChangeAnswer) => void; busy?: boolean }) {
  const items = card.changes ?? [];
  const all = items.map((c) => c.id);
  const [checked, setChecked] = useState<string[]>(() => initialChecked(card));
  const panelRef = useRef<HTMLDivElement>(null);
  const format = card.tool === "pith_format_spec" && items.every((item) => item.field === "推断");
  const doc = (card.tool ?? "").startsWith("word_");
  const toggle = (id: string) => setChecked((c) => (card.whole ? toggleAll(all, c) : c.includes(id) ? c.filter((x) => x !== id) : [...c, id]));
  // 键盘点出来的「点击」（回车、空格）detail 是 0：不认
  const mouse = (fn: () => void) => (e: React.MouseEvent) => {
    if (e.detail === 0 || busy) return;
    fn();
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const panel = panelRef.current;
      if (!panel || panel.getClientRects().length === 0) return;
      const t = e.target instanceof HTMLElement ? e.target : null;
      if (t && panel.contains(t) && (e.key === "Enter" || e.key === " ")) e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const none = checked.length === 0;
  const every = checked.length === all.length;
  return (
    <div ref={panelRef} className={`ask-panel is-spend is-change ${doc ? "is-doc" : ""}`} role="dialog" aria-label={card.title || "改库"}>
      <div className="ask-top">
        <Agent id="ask" className="pith-agent ask-mark" />
        <p className="chg-title">{card.title}</p>
      </div>
      <div className="chg-list" role="group">
        {items.length >= 3 && (
          <button className={`chg-row chg-all ${none ? "is-off" : ""}`} role="checkbox" aria-checked={every ? true : none ? false : "mixed"} aria-label="全部" tabIndex={-1} onClick={mouse(() => setChecked((c) => toggleAll(all, c)))}>
            <span className={`ask-box ${every ? "is-on" : none ? "" : "is-mixed"}`} />
            <span className="chg-count num">
              {checked.length} / {all.length}
            </span>
          </button>
        )}
        {items.map((c) => {
          const on = checked.includes(c.id);
          const parts = doc ? diffProse(c.before, c.after) : diffParts(c.before, c.after, c.field);
          const list = !doc && parts.some((p) => p.kind === "same");
          return (
            <button key={c.id} className={`chg-row ${on ? "" : "is-off"}`} role="checkbox" aria-checked={on} tabIndex={-1} onClick={mouse(() => toggle(c.id))}>
              <span className={`ask-box ${on ? "is-on" : ""}`} />
              <span className="chg-target" title={c.target}>
                {c.target}
              </span>
              <span className="chg-field">{c.field}</span>
              <span className="chg-diff" title={c.field === "作者" ? [c.before, c.after].filter(Boolean).join(" → ") : undefined}>
                {parts.map((p, i) => (
                  <span key={i}>
                    {i > 0 && !doc && <span className="chg-sep">{list ? "、" : " "}</span>}
                    {p.kind === "del" ? <del>{p.text}</del> : p.kind === "add" ? <b>{p.text}</b> : p.text}
                  </span>
                ))}
              </span>
            </button>
          );
        })}
      </div>
      <div className="chg-acts">
        {format && (
          <button className="pith-button pith-button--quiet" tabIndex={-1} disabled={busy} onClick={mouse(() => onAnswer({ kind: "change", checked: [], skipped: true }))}>
            取消
          </button>
        )}
        <button className={`pith-button ${none && !format ? "pith-button--quiet" : ""}`} tabIndex={-1} disabled={busy} onClick={mouse(() => onAnswer({ kind: "change", checked: all.filter((id) => checked.includes(id)) }))}>
          {none && !format ? "不要" : "确认"}
        </button>
      </div>
    </div>
  );
}
