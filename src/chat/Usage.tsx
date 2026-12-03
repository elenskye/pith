// 输入框下面一行（1.1.0，decisions/0036）：左边是用哪个预设（1.3.4 起预设制，换的是「对话」那一格，decisions/0051；2.0.0 第 7 期起项目里的对话换的是
// 这个项目记住的预设，没换过时显示「编码」或「对话」那一格），右边是本月花了多少的小圈（点开看明细）。
// 花钱只看月上限（decisions/0030）：不逐次确认，这里一直看得见。
// 明细弹出层放在 body 上、贴着小圈：首页先往下放，放不下就翻到上面；对话里先往上；还是放不下就在框里滚（以前会被窗口截掉）。
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type Project, type UsageSummary } from "@/shared/ipc";
import { PresetPicker } from "@/chat/PresetPicker";
import { offStage, useAnchoredPop, usePresence } from "@/shared/controls";
import { useNav } from "@/app/nav";
import { money } from "@/research/labels";

/** 一个圈：花了的占上限多少。过了九成换成提醒的颜色 */
export function UsageRing({ spent, budget, size = 18, stroke = 2.2 }: { spent: number; budget: number; size?: number; stroke?: number }) {
  const r = (size - stroke) / 2;
  const f = budget > 0 ? Math.min(1, spent / budget) : 0;
  // pathLength 100：出场时从 0 画到这里（use-ring-draw），之后变了就平滑地走过去
  const off = 100 * (1 - Math.max(f, spent > 0 ? 0.015 : 0));
  return (
    <svg className={`use-ring ${f >= 0.9 ? "is-high" : ""}`} width={size} height={size} viewBox={`0 0 ${size} ${size}`} aria-hidden="true">
      <circle className="bg" cx={size / 2} cy={size / 2} r={r} strokeWidth={stroke} />
      <circle className="fg" cx={size / 2} cy={size / 2} r={r} strokeWidth={stroke} pathLength={100} strokeDasharray="100" strokeDashoffset={off} style={{ "--off": off } as React.CSSProperties} transform={`rotate(-90 ${size / 2} ${size / 2})`} />
    </svg>
  );
}

/** 本月每天花了多少：一排细柱（今天的最深） */
export function DayBars({ days, height = 34 }: { days: number[]; height?: number }) {
  const max = Math.max(...days, 0.0001);
  return (
    <span className="use-days" style={{ height }} aria-hidden="true">
      {days.map((d, i) => (
        <i key={i} className={i === days.length - 1 ? "is-today" : ""} style={{ height: `${Math.max(d > 0 ? 8 : 3, (d / max) * 100)}%`, animationDelay: `${i * 18}ms` }} />
      ))}
    </span>
  );
}

function useClickAway(open: boolean, refs: React.RefObject<HTMLElement | null>[], close: () => void) {
  useEffect(() => {
    if (!open) return;
    const off = (e: MouseEvent) => !refs.some((r) => r.current?.contains(e.target as Node)) && close();
    const esc = (e: KeyboardEvent) => e.key === "Escape" && close();
    window.addEventListener("mousedown", off);
    window.addEventListener("keydown", esc);
    return () => {
      window.removeEventListener("mousedown", off);
      window.removeEventListener("keydown", esc);
    };
  }, [open, close]); // eslint-disable-line react-hooks/exhaustive-deps
}

const POP_W = 310;

export function UsageLine({ conversation, below, project, role }: { conversation?: string | null; below?: boolean; project?: Project | null; role?: string }) {
  const nav = useNav();
  const qc = useQueryClient();
  const status = useQuery({ queryKey: ["modelStatus"], queryFn: api.modelStatus, staleTime: 30_000 });
  const usage = useQuery({ queryKey: ["usage", conversation ?? null], queryFn: () => api.usageSummary(conversation), staleTime: 5_000 });
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLDivElement>(null);
  const spend = useRef<HTMLButtonElement>(null);
  const popRef = useRef<HTMLDivElement>(null);
  useClickAway(open, [wrap, popRef], () => setOpen(false));
  const pop = usePresence(open);
  const pos = useAnchoredPop({ open: open && pop.mounted, anchor: spend, pop: popRef, width: POP_W, maxHeight: 560, prefer: below ? "down" : "up", align: "end", gap: 8 });
  const s = status.data;
  const u = usage.data;
  if (!s || !u) return <div className="use-line" />;
  const pick = async (preset: string) => {
    try {
      if (project) {
        await api.projectUpdate(project.uid, { preset });
        await qc.invalidateQueries({ queryKey: ["projects"] });
      } else qc.setQueryData(["modelStatus"], await api.modelSlotSet("chat", preset));
    } catch (e) {
      nav.say(String(e));
    }
  };
  const slot = role === "coding" ? "coding" : "chat";
  const chat = project?.preset || (s.slots.find((x) => x.id === slot)?.preset ?? "");

  return (
    <div className={`use-line ${below ? "is-below" : ""}`} ref={wrap}>
      <PresetPicker status={s} value={chat} onPick={(id) => void pick(id)} variant="line" />
      <button ref={spend} className={`use-spend ${open ? "is-open" : ""}`} onClick={() => setOpen(!open)} aria-label="本月用量" aria-expanded={open}>
        <UsageRing spent={u.spentUsd} budget={u.budgetUsd} />
        <span className="num">{money(u.spentUsd)}</span>
      </button>
      {pop.mounted &&
        createPortal(
          <UsagePop
            ref={popRef}
            u={u}
            leaving={pop.leaving}
            style={pos ? { left: pos.left, top: pos.top, bottom: pos.bottom, width: pos.width, maxHeight: pos.maxHeight } : offStage(POP_W)}
            up={!!pos?.up}
            onMore={() => (setOpen(false), nav.openSettings("usage"))}
          />,
          document.body,
        )}
    </div>
  );
}

function UsagePop({
  ref,
  u,
  leaving,
  style,
  up,
  onMore,
}: {
  ref: React.Ref<HTMLDivElement>;
  u: UsageSummary;
  leaving: boolean;
  style: React.CSSProperties;
  up: boolean;
  onMore: () => void;
}) {
  const left = Math.max(0, u.budgetUsd - u.spentUsd);
  return (
    <div ref={ref} className={`use-pop is-usage ${up ? "is-up" : ""} ${leaving ? "is-leaving" : ""}`} style={style} role="dialog" aria-label="本月用量">
      <div className="use-head">
        <UsageRing spent={u.spentUsd} budget={u.budgetUsd} size={54} stroke={4} />
        <div>
          <b className="num">{money(u.spentUsd)}</b>
          <span>
            本月 · 上限 {money(u.budgetUsd)} · 剩 {money(left)}
          </span>
        </div>
      </div>
      {u.days.length > 0 && <DayBars days={u.days} />}
      {u.ledgerError && <p className="use-warn selectable">{u.ledgerError}</p>}
      {u.mock && <p className="use-note">模拟</p>}
      <dl className="use-kv">
        {u.conversationUsd !== null && (
          <>
            <dt>这段对话</dt>
            <dd className="num">{money(u.conversationUsd)}</dd>
          </>
        )}
        {u.byProvider.map((p) => (
          <Fragment key={p.key} k={p.label} v={money(p.usd)} />
        ))}
        {u.cache.read + u.cache.input > 0 && (
          <>
            <dt>缓存命中</dt>
            <dd className="num">{Math.round(u.cache.hitRate * 100)}%</dd>
          </>
        )}
      </dl>
      <button className="pith-link use-go" onClick={onMore}>
        明细 →
      </button>
    </div>
  );
}

function Fragment({ k, v }: { k: string; v: string }) {
  return (
    <>
      <dt>{k}</dt>
      <dd className="num">{v}</dd>
    </>
  );
}
