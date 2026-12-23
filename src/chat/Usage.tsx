// 输入框下面一行：左边是用哪个预设（这里换的只是这段对话的，首页换的是要开的那段的；
// 没换过用默认预设；换过的前面一颗小点，点了跟回默认，见 chat/preset.ts），右边是本月花了多少的小圈（点开看明细）。
// 花钱只看月上限：不逐次确认，这里一直看得见。
// 明细弹出层放在 body 上、贴着小圈：首页先往下放，放不下就翻到上面；对话里先往上；还是放不下就在框里滚（以前会被窗口截掉）。
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { LoaderCircle } from "lucide-react";
import { api, type ChatContext, type UsageSummary } from "@/shared/ipc";
import { PresetPicker } from "@/chat/PresetPicker";
import { ProjectPicker } from "@/chat/ProjectPicker";
import { settle } from "@/chat/turn";
import { offStage, useAnchoredPop, usePresence } from "@/shared/controls";
import { useNav } from "@/app/nav";
import { money } from "@/shared/format";
import { composing } from "@/shared/ime";

/** 一个圈：花了的占上限多少。过了九成换成提醒的颜色 */
export function UsageRing({ spent, budget, size = 18, stroke = 2.2, high = 0.9 }: { spent: number; budget: number; size?: number; stroke?: number; high?: number }) {
  const r = (size - stroke) / 2;
  const f = budget > 0 ? Math.min(1, spent / budget) : 0;
  // pathLength 100：出场时从 0 画到这里（use-ring-draw），之后变了就平滑地走过去
  const off = 100 * (1 - Math.max(f, spent > 0 ? 0.015 : 0));
  return (
    <svg className={`use-ring ${f >= high ? "is-high" : ""}`} width={size} height={size} viewBox={`0 0 ${size} ${size}`} aria-hidden="true">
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
    const esc = (e: KeyboardEvent) => e.key === "Escape" && !composing(e) && close();
    window.addEventListener("mousedown", off);
    window.addEventListener("keydown", esc);
    return () => {
      window.removeEventListener("mousedown", off);
      window.removeEventListener("keydown", esc);
    };
  }, [open, close]); // eslint-disable-line react-hooks/exhaustive-deps
}

const POP_W = 310;

/** 输入框下面的预设：显示哪个、换过没有（chat/preset 的 presetShown）、换、跟回默认 */
type PresetLine = { value: string; overridden: boolean; onPick: (id: string) => void; onReset: () => void };

/** 预设右边的项目（chat/ProjectPicker）：首页给 onPick、onNew，对话里只给 value */
type ProjectLine = { value: string | null; onPick?: (uid: string | null) => void; onNew?: () => void };

/** conversation 空着是首页：小环照当前选用的预设估 */
export function UsageLine({ conversation, below, preset, project, running }: { conversation?: string | null; below?: boolean; preset: PresetLine; project?: ProjectLine; running?: boolean }) {
  const nav = useNav();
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

  return (
    <div className={`use-line ${below ? "is-below" : ""}`} ref={wrap}>
      <span className="use-preset">
        {preset.overridden && <button className="prs-follow" onClick={preset.onReset} aria-label="跟回默认" title="跟回默认" />}
        <PresetPicker status={s} value={preset.value} onPick={(id) => id !== preset.value && preset.onPick(id)} variant="line" />
        {project && <ProjectPicker {...project} />}
      </span>
      <ContextRing conversation={conversation ?? null} preset={preset.value || null} running={!!running} below={!!below} />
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
      {u.mock && <p className="mock-tag">模拟</p>}
      <dl className="use-kv">
        {u.conversationUsd !== null && (
          <>
            <dt>这段对话</dt>
            <dd className="num">{money(u.conversationUsd)}</dd>
          </>
        )}
        {u.byProvider.map((p) => (
          <Kv key={p.key} k={p.label} v={money(p.usd)} />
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

function Kv({ k, v, dot }: { k: string; v: string; dot?: string }) {
  return (
    <>
      <dt>
        {dot && <i className={`ctx-dot is-${dot}`} />}
        {k}
      </dt>
      <dd className="num">{v}</dd>
    </>
  );
}

// ---------- 上下文的小环：这段对话用了窗口的多少，点开看各块、现在就压缩 ----------

/** 几块，顺序就是比例条上的先后 */
const PARTS: { key: "system" | "tools" | "summary" | "chat"; label: string }[] = [
  { key: "system", label: "系统" },
  { key: "tools", label: "工具" },
  { key: "summary", label: "摘要" },
  { key: "chat", label: "对话" },
];

/** 12.4 万 / 8,600 */
const tokens = (n: number) => (n >= 10_000 ? `${(n / 10_000).toFixed(n >= 1_000_000 ? 0 : 1)} 万` : n.toLocaleString("en-US"));

const CTX_W = 260;

/** 窗口照现在挑的预设（preset 换了当下就按新的算，2.0.3）；conversation 空着是首页（只算系统和工具） */
function ContextRing({ conversation, preset, running, below }: { conversation: string | null; preset: string | null; running: boolean; below: boolean }) {
  const nav = useNav();
  const qc = useQueryClient();
  const ctx = useQuery({ queryKey: ["chatContext", conversation, preset], queryFn: () => api.chatContext(conversation, preset), staleTime: 5_000, placeholderData: (prev) => prev });
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const anchor = useRef<HTMLButtonElement>(null);
  const popRef = useRef<HTMLDivElement>(null);
  useClickAway(open, [anchor, popRef], () => setOpen(false));
  const pop = usePresence(open);
  const pos = useAnchoredPop({ open: open && pop.mounted, anchor, pop: popRef, width: CTX_W, maxHeight: 420, prefer: below ? "down" : "up", align: "end", gap: 8 });
  const c = ctx.data;
  if (!c || c.window <= 0) return null;
  const compact = async () => {
    if (!conversation) return;
    setBusy(true);
    try {
      await settle(qc, conversation, await api.chatCompact(conversation));
      await qc.invalidateQueries({ queryKey: ["chatContext", conversation] });
      void qc.invalidateQueries({ queryKey: ["usage"] });
      setOpen(false);
    } catch (e) {
      nav.say(String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      <button ref={anchor} className={`use-ctx ${open ? "is-open" : ""}`} onClick={() => setOpen(!open)} aria-label="上下文" aria-expanded={open}>
        <UsageRing spent={c.used} budget={c.window} size={16} stroke={2} high={c.threshold} />
      </button>
      {pop.mounted &&
        createPortal(
          <ContextPop
            ref={popRef}
            c={c}
            busy={busy}
            running={running}
            leaving={pop.leaving}
            up={!!pos?.up}
            style={pos ? { left: pos.left, top: pos.top, bottom: pos.bottom, width: pos.width, maxHeight: pos.maxHeight } : offStage(CTX_W)}
            onCompact={() => void compact()}
          />,
          document.body,
        )}
    </>
  );
}

function ContextPop({ ref, c, busy, running, leaving, up, style, onCompact }: { ref: React.Ref<HTMLDivElement>; c: ChatContext; busy: boolean; running: boolean; leaving: boolean; up: boolean; style: React.CSSProperties; onCompact: () => void }) {
  const pct = Math.round((c.used / c.window) * 100);
  return (
    <div ref={ref} className={`use-pop is-ctx ${up ? "is-up" : ""} ${leaving ? "is-leaving" : ""}`} style={style} role="dialog" aria-label="上下文">
      <div className="use-head">
        <UsageRing spent={c.used} budget={c.window} size={54} stroke={4} high={c.threshold} />
        <div>
          <b className="num">{pct}%</b>
          <span className="num">
            {tokens(c.used)} / {tokens(c.window)}
          </span>
        </div>
      </div>
      <div className="ctx-bar" aria-hidden="true">
        {PARTS.map((p) => c[p.key] > 0 && <i key={p.key} className={`is-${p.key}`} style={{ flexGrow: c[p.key] }} />)}
        <i className="is-free" style={{ flexGrow: Math.max(0, c.window - c.used) }} />
        <span className="ctx-mark" style={{ left: `${c.threshold * 100}%` }} />
      </div>
      <dl className="use-kv">
        {PARTS.filter((p) => c[p.key] > 0).map((p) => (
          <Kv key={p.key} k={p.label} v={tokens(c[p.key])} dot={p.key} />
        ))}
      </dl>
      <button className="pith-button ctx-go" disabled={!c.canCompact || busy || running} onClick={onCompact}>
        {busy && <LoaderCircle size={14} className="st-spin" />}
        压缩
      </button>
    </div>
  );
}
