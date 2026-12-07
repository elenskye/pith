// 设置 › Agent = 说明书（2.0.0 第 15 期，decisions/0061）：用图说话，不写说明文字。
// 顶上一张图：角色一排（Picky 打头）、中间研究的循环七站（问 拆 找 读 审 写 留，一圈）、下面五种子代理；站和它靠的角色、子代理之间一根细线。
// 点哪个，右边（窄了在下面）出它的卡；再点一下、点别处收回。下面是工具的权限表（第 14 期）。
// 插件、技能在设置 › 插件（Plugins.tsx）：卡里点一个工具，跳到那一页、打开它的插件。
// 数据都是 agent_handbook 交回的（后端从真的清单取），改的走 role_save。
import { useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ChevronDown, FileText, LoaderCircle, Sprout, type LucideIcon } from "lucide-react";
import { api, type Handbook as HandbookData, type HandbookCrew, type HandbookRole, type HandbookStation, type LoopUse, type Role } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { Avatar, CrewAvatar } from "@/shared/marks";
import { useNav } from "@/app/nav";
import { PresetPicker } from "@/chat/PresetPicker";
import { PermSettings } from "@/settings/PermSettings";
import { VIEW, edgeTarget, layout, linked, type NodeKey } from "@/settings/handbookMap";
import { openPlugins } from "@/settings/pluginTarget";
import { ToolRow, toolIcon } from "@/settings/tools";
import "@/styles/st-agent.css";

// ---------- 功能的图标（工具的在 tools.tsx） ----------

/** 后端七站里的 feature（`chat/handbook.rs` 的 LOOP）：知识库、engine 的读工具（没装时列的那一块） */
const FEATURE_ICONS: Record<string, LucideIcon> = { kb: Sprout, engine: FileText };
const featureIcon = (id: string): LucideIcon => FEATURE_ICONS[id] ?? toolIcon(id);

/** 工具 → 它的插件（插件卡上列的工具） */
const pluginOfTool = (h: HandbookData, name: string) => h.plugins.find((p) => p.tools.some((t) => t.name === name))?.name;

// ---------- 整页 ----------

export function Handbook() {
  const hb = useQuery({ queryKey: ["agentHandbook"], queryFn: api.agentHandbook, staleTime: 0 });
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
                <Card h={h} k={sel} onGo={setSel} />
              </div>
            )}
          </div>
        </div>
      </div>
      <p className="set-h3">工具</p>
      <PermSettings />
    </>
  );
}

// ---------- 图 ----------

/** 角色的头像字：后端随说明书交回（没有就用名字头一个字） */
const markOf = (r: Pick<HandbookRole, "mark" | "name">) => r.mark || r.name.slice(0, 1);

const pct = (v: number, of: number) => `${(v / of) * 100}%`;

function Diagram({ h, sel, onPick, onClear }: { h: HandbookData; sel: NodeKey | null; onPick: (k: NodeKey) => void; onClear: () => void }) {
  const [hover, setHover] = useState<NodeKey | null>(null);
  const l = layout(h);
  const focus = hover ?? sel;
  const lit = linked(l.edges, focus);
  const cls = (k: NodeKey) => `${k === sel ? "is-on" : ""} ${focus && !lit.has(k) ? "is-dim" : ""}`;
  const node = (k: NodeKey, x: number, y: number) => ({
    className: cls(k),
    style: { left: pct(x, VIEW.w), top: pct(y, VIEW.h) },
    onClick: (e: React.MouseEvent) => (e.stopPropagation(), onPick(k)),
    onMouseEnter: () => setHover(k),
    onMouseLeave: () => setHover(null),
    "aria-pressed": k === sel,
  });
  const roleOf = (uid: string) => h.roles.find((r) => r.uid === uid)!;

  return (
    <div className="hb-map" style={{ aspectRatio: `${VIEW.w} / ${VIEW.h}` }} onClick={onClear}>
      <svg className="hb-lines" viewBox={`0 0 ${VIEW.w} ${VIEW.h}`} aria-hidden="true">
        <path className="hb-ring" d={l.ring} pathLength={1} />
        <path className="hb-arrow" d={l.arrow} />
        {l.edges.map((e) => (
          <path key={`${e.from}>${e.to}`} className={`hb-edge ${focus && lit.has(e.from) && lit.has(e.to) && (e.from === focus || e.to === focus) ? "is-lit" : ""} ${focus && !(e.from === focus || e.to === focus) ? "is-dim" : ""}`} d={e.d} pathLength={1} />
        ))}
      </svg>
      {l.roles.map((p) => {
        const r = roleOf(p.key.slice(5));
        const n = node(p.key, p.x, p.y);
        return (
          <button key={p.key} {...n} className={`hb-node is-person ${n.className}`} aria-label={r.name}>
            <Avatar role={{ mark: markOf(r), avatar: r.avatar ?? "" }} tone="var(--color-second)" />
            <span>{r.name}</span>
          </button>
        );
      })}
      {l.loop.map((p, i) => {
        const s = h.loop[i];
        const n = node(p.key, p.x, p.y);
        return (
          <button key={p.key} {...n} className={`hb-node is-station ${n.className}`} aria-label={s.name} style={{ ...n.style, "--i": i } as React.CSSProperties}>
            <b>{s.name}</b>
          </button>
        );
      })}
      {l.crew.map((p, i) => {
        const c = h.crew[i];
        const n = node(p.key, p.x, p.y);
        return (
          <button key={p.key} {...n} className={`hb-node is-person is-crew ${n.className}`} aria-label={c.name}>
            <CrewAvatar kind={c.kind} />
            <span>{c.name}</span>
          </button>
        );
      })}
    </div>
  );
}

// ---------- 卡 ----------

function Card({ h, k, onGo }: { h: HandbookData; k: NodeKey; onGo: (k: NodeKey) => void }) {
  const [kind, id] = [k.slice(0, k.indexOf(":")), k.slice(k.indexOf(":") + 1)];
  if (kind === "role") {
    const r = h.roles.find((x) => x.uid === id);
    return r ? <RoleCard r={r} h={h} /> : null;
  }
  if (kind === "crew") {
    const c = h.crew.find((x) => x.kind === id);
    return c ? <CrewCard c={c} h={h} /> : null;
  }
  const s = h.loop.find((x) => x.id === id);
  return s ? <StationCard s={s} h={h} onGo={onGo} /> : null;
}

/** 点一个工具：去设置 › 插件，打开它的插件 */
function useToolGo(h: HandbookData) {
  const nav = useNav();
  return (name: string, plugin?: string) => {
    const p = plugin ?? pluginOfTool(h, name);
    if (p) openPlugins(nav, { tab: "plugins", open: p });
  };
}

function RoleCard({ r, h }: { r: HandbookRole; h: HandbookData }) {
  const go = useToolGo(h);
  const qc = useQueryClient();
  const { notify } = useUi();
  const roles = useQuery({ queryKey: ["roles"], queryFn: api.roleList });
  const status = useQuery({ queryKey: ["modelStatus"], queryFn: api.modelStatus, staleTime: 30_000 });
  const full = roles.data?.find((x) => x.uid === r.uid);
  const save = async (patch: Partial<Role>) => {
    if (!full) return false;
    try {
      await api.roleSave({ ...full, ...patch });
      await Promise.all([qc.invalidateQueries({ queryKey: ["agentHandbook"] }), qc.invalidateQueries({ queryKey: ["roles"] })]);
      return true;
    } catch (e) {
      notify(String(e), "error");
      return false;
    }
  };
  return (
    <>
      <div className="hb-head">
        <Avatar role={{ mark: markOf(r), avatar: r.avatar ?? "" }} tone="var(--color-second)" className="hb-av" />
        <h3>{r.name}</h3>
      </div>
      <div className="hb-preset">
        {status.data && full ? <PresetPicker status={status.data} value={r.preset} onPick={(id) => id !== r.preset && void save({ model: id })} /> : <span>{r.presetLabel}</span>}
      </div>
      <EditText text={r.prompt} onSave={(t) => save({ prompt: t })} />
      <ToolRow tools={r.tools.map((name) => ({ name, plugin: pluginOfTool(h, name) }))} onTool={(t) => go(t.name, t.plugin)} />
    </>
  );
}

function CrewCard({ c, h }: { c: HandbookCrew; h: HandbookData }) {
  const nav = useNav();
  const go = useToolGo(h);
  return (
    <>
      <div className="hb-head">
        <CrewAvatar kind={c.kind} className="hb-av" />
        <h3>{c.name}</h3>
      </div>
      <ToolRow tools={c.tools} onTool={(t) => go(t.name, t.plugin)} />
      <button className="hb-preset pith-link" onClick={() => nav.openSettings("presets")} title={c.slot}>
        {c.presetLabel}
      </button>
      <Folded text={c.prompt} />
    </>
  );
}

function StationCard({ s, h, onGo }: { s: HandbookStation; h: HandbookData; onGo: (k: NodeKey) => void }) {
  const go = useToolGo(h);
  const icon = (u: LoopUse) => {
    if (u.kind === "crew") return <CrewAvatar kind={u.id} />;
    if (u.kind === "role") {
      const r = h.roles.find((x) => x.uid === u.id);
      return <Avatar role={{ mark: r ? markOf(r) : u.label.slice(0, 1), avatar: r?.avatar ?? "" }} tone="var(--color-second)" />;
    }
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
          const to = edgeTarget(u, h);
          // 工具：跳到设置 › 插件里它的那个插件
          const tool = u.kind === "tool" ? pluginOfTool(h, u.id) : undefined;
          return (
            <li key={`${u.kind}:${u.id}:${i}`}>
              {to || tool ? (
                <button className="hb-use is-go" onClick={() => (to ? onGo(to) : go(u.id, tool))} title={u.kind === "tool" ? u.id : undefined}>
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

/** 就地改的一段字：点了变成编辑框，「存好」存了收起；Esc 不改；⌘↩ 也是存 */
function EditText({ text, onSave, mono }: { text: string; onSave: (t: string) => Promise<boolean>; mono?: boolean }) {
  const [draft, setDraft] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const save = async () => {
    if (draft === null) return;
    if (draft === text) return setDraft(null);
    setBusy(true);
    const ok = await onSave(draft);
    setBusy(false);
    if (ok) setDraft(null);
  };
  if (draft === null)
    return (
      <button className={`hb-text is-edit ${mono ? "is-mono" : ""}`} onClick={() => setDraft(text)}>
        {text}
      </button>
    );
  return (
    <div className="hb-editing">
      <textarea
        className={`pith-field hb-area ${mono ? "is-mono" : ""}`}
        value={draft}
        autoFocus
        onFocus={(e) => e.currentTarget.setSelectionRange(e.currentTarget.value.length, e.currentTarget.value.length)}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") (e.stopPropagation(), setDraft(null));
          if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) (e.preventDefault(), void save());
        }}
      />
      <button className="pith-button pith-sweep" onClick={() => void save()} disabled={busy}>
        存好
      </button>
    </div>
  );
}

/** 只看的一段字：折着，点了展开、再点折回 */
function Folded({ text, mono }: { text: string; mono?: boolean }) {
  const [open, setOpen] = useState(false);
  if (!text) return null;
  return (
    <div className={`hb-fold ${open ? "is-open" : ""}`}>
      <p className={`hb-text selectable ${mono ? "is-mono" : ""}`}>{text}</p>
      <button className="hb-fold-btn" onClick={() => setOpen(!open)} aria-expanded={open} aria-label={open ? "折起" : "展开"}>
        <ChevronDown size={15} />
      </button>
    </div>
  );
}
