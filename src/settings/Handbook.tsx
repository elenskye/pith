// 设置 › Agent：研究循环、对峙 Hook 的开关（3.4.0 第 4 期，默认开）、对话提示词和工具清单。
import { useEffect, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { BookOpen, FileText, LoaderCircle, X, type LucideIcon } from "lucide-react";
import { api, type Handbook as HandbookData, type HandbookStation, type LoopUse } from "@/shared/ipc";
import { useNav } from "@/app/nav";
import { useUi } from "@/shared/ui";
import { Switch } from "@/shared/controls";
import { VIEW, layout, type NodeKey } from "@/settings/handbookMap";
import { Effect, toolIcon } from "@/settings/tools";
import "@/styles/st-agent.css";

// ---------- 功能的图标（工具的在 tools.tsx） ----------

/** 后端几站里的 feature（`chat/handbook.rs` 的 LOOP）：原文、引擎的读工具（没装时列的那一块） */
const FEATURE_ICONS: Record<string, LucideIcon> = { kb: BookOpen, engine: FileText };
const featureIcon = (id: string): LucideIcon => FEATURE_ICONS[id] ?? toolIcon(id);

// ---------- 整页 ----------

export function Handbook() {
  const hb = useQuery({ queryKey: ["agentHandbook"], queryFn: api.agentHandbook, staleTime: 0 });
  const qc = useQueryClient();
  const ui = useUi();
  const chatPrompt = useQuery({ queryKey: ["chatPrompt"], queryFn: api.chatPromptGet });
  const [draft, setDraft] = useState<string | null>(null);
  const savePrompt = useMutation({
    mutationFn: api.chatPromptSet,
    onSuccess: (saved) => {
      qc.setQueryData(["chatPrompt"], saved);
      void qc.invalidateQueries({ queryKey: ["chatContext"] });
      setDraft(null);
    },
    onError: (e) => ui.notify(String(e), "error"),
  });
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
      <label className="cli-path">
        <Switch on={h.confront} onChange={(on) => confront.mutate(on)} disabled={confront.isPending} />
        对峙
      </label>
      <p className="set-h3">怎么做事</p>
      {chatPrompt.error && <p className="st-err st-pre selectable">{String(chatPrompt.error)}</p>}
      {draft !== null ? (
        <div className="space-y-3" onKeyDown={(e) => {
          if (e.key !== "Escape") return;
          e.stopPropagation();
          if (!savePrompt.isPending) setDraft(null);
        }}>
          <textarea className="pith-field" aria-label="怎么做事" autoFocus value={draft} readOnly={savePrompt.isPending} onChange={(e) => setDraft(e.target.value)} />
          <div className="flex gap-2 pt-2">
            <button className="pith-button pith-sweep" disabled={savePrompt.isPending} onClick={() => savePrompt.mutate(draft)}>存好</button>
            <button className="mdl-x" disabled={savePrompt.isPending} onClick={() => setDraft(null)} aria-label="不改"><X size={16} /></button>
          </div>
        </div>
      ) : chatPrompt.data !== undefined && (
        <>
          <p className="chat-prompt selectable whitespace-pre-wrap">{chatPrompt.data}</p>
          <button className="pith-button pith-button--quiet mt-5" onClick={() => setDraft(chatPrompt.data ?? null)}>改</button>
        </>
      )}
      <p className="set-h3">工具</p>
      <ul className="hb-tools">
        {h.tools.map((tool) => {
          const Icon = toolIcon(tool.name);
          return <li key={tool.name}><Icon size={15} /><span title={tool.name}>{tool.name}</span><Effect effect={tool.effect} /></li>;
        })}
      </ul>
    </>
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
