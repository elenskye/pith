// 设置 › Agent：研究循环、对峙 Hook 的开关（3.4.0 第 4 期，默认开）和每回轮数、对话提示词。
import { useEffect, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { BookOpen, FileText, LoaderCircle, type LucideIcon } from "lucide-react";
import { api, type Handbook as HandbookData, type HandbookStation, type LoopUse, type ModelStatus } from "@/shared/ipc";
import { clampTo } from "@/shared/format";
import { useModelStatus, useSet } from "@/settings/ApiSettings";
import { useNav } from "@/app/nav";
import { onFlush } from "@/app/flush";
import { useUi } from "@/shared/ui";
import { Switch } from "@/shared/controls";
import { SaveTick } from "@/shared/SaveTick";
import { VIEW, layout, type NodeKey } from "@/settings/handbookMap";
import { toolIcon } from "@/settings/tools";
import "@/styles/st-agent.css";
import "@/styles/st-skills.css";

// ---------- 功能的图标（工具的在 tools.tsx） ----------

/** 后端几站里的 feature（`chat/handbook.rs` 的 LOOP）：原文、引擎的读工具（没装时列的那一块） */
const FEATURE_ICONS: Record<string, LucideIcon> = { kb: BookOpen, engine: FileText };
const featureIcon = (id: string): LucideIcon => FEATURE_ICONS[id] ?? toolIcon(id);

// ---------- 整页 ----------

export function Handbook() {
  const hb = useQuery({ queryKey: ["agentHandbook"], queryFn: api.agentHandbook, staleTime: 0 });
  const qc = useQueryClient();
  const ui = useUi();
  // 对峙：标了「结论」没派过 auditor 的退回（关了照样显示反方意见）
  const confront = useMutation({
    mutationFn: api.agentConfrontSet,
    onMutate: (on) => qc.setQueryData<HandbookData>(["agentHandbook"], (h) => (h ? { ...h, confront: on } : h)),
    // 系统提示跟着多一条或少一条：小环重估
    onSuccess: () => void qc.invalidateQueries({ queryKey: ["chatContext"] }),
    onError: (e) => {
      ui.notify(String(e), "error");
      void qc.invalidateQueries({ queryKey: ["agentHandbook"] });
    },
  });
  const [sel, setSel] = useState<NodeKey | null>(null);
  const wrap = useRef<HTMLDivElement>(null);
  const card = useRef<HTMLDivElement>(null);

  // 点别处收回（弹出的下拉单子、确认框不算别处）
  useEffect(() => {
    if (!sel) return;
    const off = (e: MouseEvent) => {
      const t = e.target as Element | null;
      if (!t || wrap.current?.contains(t) || t.closest?.(".pith-menu, .prs-menu, [role=dialog], [role=listbox]")) return;
      setSel(null);
    };
    const esc = (e: KeyboardEvent) => e.key === "Escape" && !(e.target as Element | null)?.closest?.("textarea, input") && setSel(null);
    window.addEventListener("mousedown", off);
    window.addEventListener("keydown", esc);
    return () => {
      window.removeEventListener("mousedown", off);
      window.removeEventListener("keydown", esc);
    };
  }, [sel]);
  // 窄了卡在图下面：出来时滚到看得见
  useEffect(() => {
    if (sel) card.current?.scrollIntoView?.({ block: "nearest", behavior: "smooth" });
  }, [sel]);

  if (hb.isLoading)
    return (
      <p className="st-empty">
        <LoaderCircle size={14} className="st-spin" />
      </p>
    );
  if (hb.error || !hb.data) return <p className="st-err st-pre selectable">{String(hb.error ?? "")}</p>;
  const h = hb.data;
  return (
    <>
      <div className="hb-box">
        <div className={`hb ${sel ? "has-card" : ""}`} ref={wrap}>
          <Diagram h={h} sel={sel} onPick={(k) => setSel(k === sel ? null : k)} onClear={() => setSel(null)} />
          <div className="hb-side" ref={card}>
            {sel && (
              <div className="hb-card" key={sel}>
                <Card h={h} k={sel} />
              </div>
            )}
          </div>
        </div>
      </div>
      <div className="st hb-knobs">
        <div className="st-rows">
          <div className="st-row">
            <span className="st-k">对峙</span>
            <span className="st-v">
              <Switch label="对峙" on={h.confront} onChange={(on) => confront.mutate(on)} disabled={confront.isPending} />
            </span>
            <span />
          </div>
          <Rounds />
        </div>
      </div>
      <PromptBox />
    </>
  );
}

// ---------- 每回轮数（`chat.rounds`，1.3.2；到了再给一轮不查、只写的收尾。3.4.0 第 8 期从「用量与费用」挪来） ----------

function Rounds() {
  const { status, put } = useModelStatus();
  return status.data ? <RoundsEdit s={status.data} onStatus={put} /> : null;
}

function RoundsEdit({ s, onStatus }: { s: ModelStatus; onStatus: (s: ModelStatus) => void }) {
  const run = useSet(onStatus);
  const [n, setN] = useState(String(s.rounds));
  const [busy, setBusy] = useState(false);
  useEffect(() => setN(String(s.rounds)), [s.rounds]);
  const v = clampTo(n, s.roundsRange, true);
  const changed = v !== null && v !== s.rounds;
  const save = async () => {
    if (busy || v === null || !changed) return;
    setBusy(true);
    await run(() => api.modelRoundsSet(v));
    setBusy(false);
  };
  return (
    <div className="st-row">
      <span className="st-k">每回轮数</span>
      <div className="st-v">
        <form
          className="st-inline"
          noValidate
          onSubmit={(e) => {
            e.preventDefault();
            void save();
          }}
        >
          <input className="pith-field pith-field--s st-num" type="number" min={s.roundsRange[0]} max={s.roundsRange[1]} step={1} value={n} onChange={(e) => setN(e.target.value)} onBlur={() => !changed && setN(String(s.rounds))} aria-label="每回轮数" />
          <span className="st-sm">轮</span>
          <SaveTick show={changed} onClick={() => void save()} pending={busy} />
        </form>
      </div>
    </div>
  );
}

// ---------- 对话提示词（3.4.3）：一个大输入框，改了自己存（停手一会儿、离开这个框、离开这一页、退出前） ----------

const PROMPT_IDLE = 800;

function PromptBox() {
  const qc = useQueryClient();
  const ui = useUi();
  const saved = useQuery({ queryKey: ["chatPrompt"], queryFn: api.chatPromptGet });
  // 正在改的字；null 是没在改，显示存着的
  const [draft, setDraft] = useState<string | null>(null);
  const now = useRef({ draft, saved: saved.data, writing: null as Promise<boolean> | null });
  now.current.draft = draft;
  now.current.saved = saved.data;
  // 存：一次只写一份，写的时候又改了就接着再写
  const flush = useRef(async () => true);
  flush.current = async () => {
    while (now.current.writing) await now.current.writing;
    const { draft, saved } = now.current;
    if (draft === null || draft === saved) return true;
    const writing = api.chatPromptSet(draft).then(
      (kept) => {
        qc.setQueryData(["chatPrompt"], kept);
        now.current.saved = kept;
        void qc.invalidateQueries({ queryKey: ["chatContext"] });
        return true;
      },
      (e) => {
        ui.notify(String(e), "error");
        return false;
      },
    );
    now.current.writing = writing;
    const ok = await writing;
    now.current.writing = null;
    return ok;
  };
  useEffect(() => {
    if (draft === null) return;
    const t = setTimeout(() => void flush.current(), PROMPT_IDLE);
    return () => clearTimeout(t);
  }, [draft]);
  useEffect(() => {
    const stop = onFlush(() => flush.current());
    return () => {
      stop();
      void flush.current();
    };
  }, []);
  if (saved.error) return <p className="st-err st-pre selectable">{String(saved.error)}</p>;
  if (saved.data === undefined) return null;
  return (
    <textarea
      className="pith-field hb-prompt"
      aria-label="对话提示词"
      spellCheck={false}
      value={draft ?? saved.data}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={(e) => {
        const left = e.currentTarget.value;
        void flush.current().then((ok) => ok && setDraft((d) => (d === left ? null : d)));
      }}
    />
  );
}

// ---------- 图 ----------

const pct = (v: number, of: number) => `${(v / of) * 100}%`;

function Diagram({ h, sel, onPick, onClear }: { h: HandbookData; sel: NodeKey | null; onPick: (k: NodeKey) => void; onClear: () => void }) {
  const [hover, setHover] = useState<NodeKey | null>(null);
  const l = layout(h);
  const focus = hover ?? sel;
  const cls = (k: NodeKey) => `${k === sel ? "is-on" : ""} ${focus && k !== focus ? "is-dim" : ""}`;
  const node = (k: NodeKey, x: number, y: number) => ({
    className: cls(k),
    style: { left: pct(x, VIEW.w), top: pct(y, VIEW.h) },
    onClick: (e: React.MouseEvent) => (e.stopPropagation(), onPick(k)),
    onMouseEnter: () => setHover(k),
    onMouseLeave: () => setHover(null),
    "aria-pressed": k === sel,
  });

  return (
    <div className="hb-map" style={{ aspectRatio: `${VIEW.w} / ${VIEW.h}` }} onClick={onClear}>
      <svg className="hb-lines" viewBox={`0 0 ${VIEW.w} ${VIEW.h}`} aria-hidden="true">
        <path className="hb-ring" d={l.ring} pathLength={1} />
        <path className="hb-arrow" d={l.arrow} />
      </svg>
      {l.loop.map((p, i) => {
        const s = h.loop[i];
        const n = node(p.key, p.x, p.y);
        return (
          <button key={p.key} {...n} className={`hb-node is-station ${n.className}`} aria-label={s.name} style={{ ...n.style, "--i": i } as React.CSSProperties}>
            <b>{s.name}</b>
          </button>
        );
      })}
    </div>
  );
}

// ---------- 卡 ----------

function Card({ h, k }: { h: HandbookData; k: NodeKey }) {
  const s = h.loop.find((x) => `loop:${x.id}` === k);
  return s ? <StationCard s={s} /> : null;
}

function StationCard({ s }: { s: HandbookStation }) {
  const nav = useNav();
  const icon = (u: LoopUse) => {
    const I = u.kind === "tool" ? toolIcon(u.id) : featureIcon(u.id);
    return (
      <span className="hb-use-ic">
        <I size={15} strokeWidth={1.7} />
      </span>
    );
  };
  return (
    <>
      <div className="hb-head">
        <span className="hb-station-mark">{s.name}</span>
      </div>
      <ul className="hb-uses">
        {s.uses.map((u, i) => {
          const page = u.id.startsWith("pith_") ? "pith-tools" : u.id === "engine" || u.id.endsWith("_read") ? "engine-tools" : null;
          return (
            <li key={`${u.kind}:${u.id}:${i}`}>
              {page ? (
                <button className="hb-use is-go" onClick={() => nav.openSettings(page)} title={u.kind === "tool" ? u.id : undefined}>
                  {icon(u)}
                  <span>{u.label}</span>
                </button>
              ) : (
                <span className="hb-use" title={u.kind === "tool" ? u.id : undefined}>
                  {icon(u)}
                  <span>{u.label}</span>
                </span>
              )}
            </li>
          );
        })}
      </ul>
    </>
  );
}
