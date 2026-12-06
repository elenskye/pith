// 设置 › Agent = 说明书（2.0.0 第 15 期，decisions/0061）：用图说话，不写说明文字。
// 顶上一张图：角色一排（Picky 打头）、中间研究的循环七站（问 拆 找 读 审 写 留，一圈）、下面五种子代理；站和它靠的角色、子代理之间一根细线。
// 点哪个，右边（窄了在下面）出它的卡；再点一下、点别处收回。下面是插件卡片墙（点开看它的工具、技能，能关的一个开关）、
// 技能卡片墙（自带的只看、复制一份；你的和项目的就地改，「你的」最后一张「＋」新建）和工具的权限表（第 14 期）。
// 数据都是 agent_handbook 交回的（后端从真的清单取），改的走 role_save、plugin_set、skill_copy、skill_save。
import { useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Calculator,
  ChevronDown,
  Copy,
  FilePen,
  FileText,
  FileType,
  FolderSearch,
  Globe,
  Library,
  ListChecks,
  LoaderCircle,
  Lock,
  MessageCircleQuestionMark,
  Plus,
  Quote,
  RotateCcw,
  Sheet,
  SlidersHorizontal,
  Sparkles,
  Sprout,
  Telescope,
  Terminal,
  Users,
  Wrench,
  type LucideIcon,
} from "lucide-react";
import { api, type Handbook as HandbookData, type HandbookCrew, type HandbookPlugin, type HandbookRole, type HandbookSkill, type HandbookStation, type LoopUse, type ReportTier, type Role, type TrustRow } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { Switch } from "@/shared/controls";
import { Avatar, CrewAvatar } from "@/shared/marks";
import { useNav } from "@/app/nav";
import { PresetPicker } from "@/chat/PresetPicker";
import { PermSettings } from "@/settings/PermSettings";
import { VIEW, edgeTarget, groupSkills, layout, linked, skillKey, tidySkillName, type NodeKey } from "@/settings/handbookMap";
import { TIER_NAME, TIERS } from "@/report/text";
import "@/styles/st-agent.css";

// ---------- 图标：工具照名字的前缀，功能照 id ----------

const TOOL_ICONS: [RegExp, LucideIcon][] = [
  [/^library_|zotero/, Library],
  [/^kb_/, Sprout],
  [/^report_read/, FileText],
  [/^report_/, FilePen],
  [/^source_/, Quote],
  [/^web_|search/, Globe],
  [/^pdf_|^txt_/, FileText],
  [/^word_/, FileType],
  [/^excel_/, Sheet],
  [/bash|^run_|shell/, Terminal],
  [/^write_|patch|edit/, FilePen],
  [/^read_file|^list_|glob|grep/, FolderSearch],
  [/ask/, MessageCircleQuestionMark],
  [/plan/, ListChecks],
  [/delegate|crew|role/, Users],
  [/cite|quote/, Quote],
  [/calc|compute/, Calculator],
  [/skill/, Sparkles],
  [/research|concept/, Telescope],
  [/preset/, SlidersHorizontal],
];
const toolIcon = (name: string): LucideIcon => TOOL_ICONS.find(([re]) => re.test(name))?.[1] ?? Wrench;

/** 后端七站里的 feature（`chat/handbook.rs` 的 LOOP）：知识库、engine 的读工具（没装时列的那一块） */
const FEATURE_ICONS: Record<string, LucideIcon> = { kb: Sprout, engine: FileText };
const featureIcon = (id: string): LucideIcon => FEATURE_ICONS[id] ?? toolIcon(id);

/** 插件照名字取这一页的图标；不认得的照 plugin.json 的 icon 走工具的图标表 */
const PLUGIN_ICONS: Record<string, LucideIcon> = {
  basic: ListChecks,
  kb: Sprout,
  library: Library,
  web: Globe,
  project: Terminal,
  pdf: FileText,
  files: FolderSearch,
  word: FileType,
  excel: Sheet,
  research: Telescope,
};
const pluginIcon = (p: Pick<HandbookPlugin, "name" | "icon">): LucideIcon => PLUGIN_ICONS[p.name] ?? toolIcon(p.icon);

/** 一排工具的小图标（按插件分小组），悬停出工具名 */
function ToolRow({ tools }: { tools: { name: string; plugin?: string }[] }) {
  if (tools.length === 0) return null;
  const groups: { plugin: string; names: string[] }[] = [];
  for (const t of tools) {
    const p = t.plugin ?? "";
    const g = groups.find((x) => x.plugin === p) ?? (groups.push({ plugin: p, names: [] }), groups[groups.length - 1]);
    g.names.push(t.name);
  }
  return (
    <div className="hb-tools">
      {groups.map((g) => (
        <span key={g.plugin} className="hb-tool-g">
          {g.names.map((n) => {
            const I = toolIcon(n);
            return (
              <span key={n} className="hb-tool" title={n} aria-label={n} role="img">
                <I size={15} strokeWidth={1.7} />
              </span>
            );
          })}
        </span>
      ))}
    </div>
  );
}

// ---------- 整页 ----------

export function Handbook() {
  const hb = useQuery({ queryKey: ["agentHandbook"], queryFn: api.agentHandbook, staleTime: 0 });
  const [sel, setSel] = useState<NodeKey | null>(null);
  // 技能墙上开着的那张（插件卡上点它带的技能跳过来）
  const [skillOpen, setSkillOpen] = useState<string | null>(null);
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
      <p className="set-h3">插件</p>
      <PluginWall plugins={h.plugins} onSkill={(name) => setSkillOpen(skillKey({ origin: "builtin", name }))} />
      <p className="set-h3">技能</p>
      <SkillWall skills={h.skills} off={h.plugins.filter((p) => !p.enabled).map((p) => p.name)} open={skillOpen} setOpen={setSkillOpen} />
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
    return r ? <RoleCard r={r} /> : null;
  }
  if (kind === "crew") {
    const c = h.crew.find((x) => x.kind === id);
    return c ? <CrewCard c={c} /> : null;
  }
  const s = h.loop.find((x) => x.id === id);
  return s ? <StationCard s={s} h={h} onGo={onGo} /> : null;
}

function RoleCard({ r }: { r: HandbookRole }) {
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
      <ToolRow tools={r.tools.map((name) => ({ name }))} />
    </>
  );
}

function CrewCard({ c }: { c: HandbookCrew }) {
  const nav = useNav();
  return (
    <>
      <div className="hb-head">
        <CrewAvatar kind={c.kind} className="hb-av" />
        <h3>{c.name}</h3>
      </div>
      <ToolRow tools={c.tools} />
      <button className="hb-preset pith-link" onClick={() => nav.openSettings("presets")} title={c.slot}>
        {c.presetLabel}
      </button>
      <Folded text={c.prompt} />
    </>
  );
}

function StationCard({ s, h, onGo }: { s: HandbookStation; h: HandbookData; onGo: (k: NodeKey) => void }) {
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
          return (
            <li key={`${u.kind}:${u.id}:${i}`}>
              {to ? (
                <button className="hb-use is-go" onClick={() => onGo(to)}>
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

// ---------- 插件卡片墙：和技能卡同一种卡；关着的整张变淡。点开：它的工具、它带的技能（点了跳到那张技能卡）、能关的一个开关 ----------

function PluginWall({ plugins, onSkill }: { plugins: HandbookPlugin[]; onSkill: (name: string) => void }) {
  const [open, setOpen] = useState<string | null>(null);
  return (
    <div className="hb-skills hb-plugins">
      {plugins.map((p) => (
        <PluginCard key={p.name} p={p} open={open === p.name} onOpen={(o) => setOpen(o ? p.name : null)} onSkill={onSkill} />
      ))}
    </div>
  );
}

function PluginCard({ p, open, onOpen, onSkill }: { p: HandbookPlugin; open: boolean; onOpen: (o: boolean) => void; onSkill: (name: string) => void }) {
  const qc = useQueryClient();
  const { notify } = useUi();
  const I = pluginIcon(p);
  // 点开关立刻存、立刻生效：先在界面上改，后端交回整本说明书再换上；权限表、/ 单子跟着重取
  const toggle = async (enabled: boolean) => {
    qc.setQueryData<HandbookData>(["agentHandbook"], (h) => h && { ...h, plugins: h.plugins.map((x) => (x.name === p.name ? { ...x, enabled } : x)) });
    try {
      qc.setQueryData(["agentHandbook"], await api.pluginSet(p.name, enabled));
    } catch (e) {
      notify(String(e), "error");
      void qc.invalidateQueries({ queryKey: ["agentHandbook"] });
    }
    void qc.invalidateQueries({ queryKey: ["agentPermissions"] });
    void qc.invalidateQueries({ queryKey: ["chatSkills"] });
  };
  return (
    <div className={`hb-skill hb-plugin ${open ? "is-open" : ""} ${p.enabled ? "" : "is-off"}`} onKeyDown={(e) => e.key === "Escape" && onOpen(false)}>
      <button className="hb-skill-head hb-plugin-head" onClick={() => onOpen(!open)} aria-expanded={open}>
        <i className="hb-plugin-ic">
          <I size={16} strokeWidth={1.7} />
        </i>
        <b>{p.title}</b>
        {p.command && <code>{p.command}</code>}
      </button>
      {open && (
        <div className="hb-plugin-body">
          <ToolRow tools={p.tools} />
          {p.skills.length > 0 && (
            <ul className="hb-uses">
              {p.skills.map((n) => (
                <li key={n}>
                  <button className="hb-use is-go" onClick={() => onSkill(n)}>
                    <span className="hb-use-ic">
                      <Sparkles size={15} strokeWidth={1.7} />
                    </span>
                    <span>/{n}</span>
                  </button>
                </li>
              ))}
            </ul>
          )}
          {!p.required && (
            <label className="hb-plugin-switch">
              <Switch on={p.enabled} onChange={(v) => void toggle(v)} />
              启用
            </label>
          )}
        </div>
      )}
    </div>
  );
}

// ---------- 技能卡片墙 ----------

const ORIGIN_NAME = { builtin: "自带", user: "你的", project: "项目" } as const;

function SkillWall({ skills, off, open, setOpen }: { skills: HandbookSkill[]; off: string[]; open: string | null; setOpen: (k: string | null) => void }) {
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projectList, enabled: skills.some((s) => s.origin === "project" && !s.projectName) });
  const wall = useRef<HTMLDivElement>(null);
  // 从插件卡跳过来：滚到看得见
  useEffect(() => {
    if (open) wall.current?.querySelector(`[data-skill="${CSS.escape(open)}"]`)?.scrollIntoView?.({ block: "nearest", behavior: "smooth" });
  }, [open]);
  const groups = groupSkills(skills);
  return (
    <div className="hb-wall" ref={wall}>
      {groups.map((g) => (
        <section key={g.key} className="hb-wall-g">
          <p className="perm-g">{g.origin === "project" ? (g.skills[0].projectName ?? projects.data?.find((p) => p.uid === g.project)?.name ?? ORIGIN_NAME.project) : ORIGIN_NAME[g.origin]}</p>
          <div className="hb-skills">
            {g.skills.map((s) => {
              const k = skillKey(s);
              return <SkillCard key={k} s={s} off={!!s.plugin && off.includes(s.plugin)} open={open === k} onOpen={(o) => setOpen(o ? k : null)} onOpenKey={setOpen} />;
            })}
            {g.origin === "user" && <NewSkill />}
          </div>
        </section>
      ))}
    </div>
  );
}

/** 「你的」最后一张：只有「＋」；点了就地变成空的编辑卡（名字一行、正文），存好收起、新卡出现在这一组；Esc、点别处收起不存 */
function NewSkill() {
  const qc = useQueryClient();
  const { notify } = useUi();
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const box = useRef<HTMLDivElement>(null);
  const close = () => {
    setOpen(false);
    setName("");
  };
  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => {
      const t = e.target as Element | null;
      if (t && !box.current?.contains(t) && !t.closest?.(".pith-toast, [role=dialog]")) close();
    };
    window.addEventListener("mousedown", away);
    return () => window.removeEventListener("mousedown", away);
  }, [open]);
  const save = async (body: string) => {
    try {
      await api.skillCreate(name, body);
      await qc.invalidateQueries({ queryKey: ["agentHandbook"] });
      void qc.invalidateQueries({ queryKey: ["chatSkills"] });
      close();
      return true;
    } catch (e) {
      notify(String(e), "error");
      return false;
    }
  };
  if (!open)
    return (
      <button className="hb-skill hb-skill-new" onClick={() => setOpen(true)} aria-label="新建技能" title="新建技能">
        <Plus size={18} strokeWidth={1.7} />
      </button>
    );
  return (
    <div className="hb-skill is-open" ref={box} onKeyDown={(e) => e.key === "Escape" && (e.stopPropagation(), close())}>
      <div className="hb-skill-head">
        <input className="pith-field hb-skill-name" value={name} autoFocus spellCheck={false} aria-label="名字" placeholder="名字" onChange={(e) => setName(tidySkillName(e.target.value))} />
      </div>
      <SkillEditor body="" onSave={save} ready={name.trim().length > 0} focus={false} />
    </div>
  );
}

function SkillCard({ s, off, open, onOpen, onOpenKey }: { s: HandbookSkill; off: boolean; open: boolean; onOpen: (o: boolean) => void; onOpenKey: (k: string) => void }) {
  const qc = useQueryClient();
  const { notify } = useUi();
  const [busy, setBusy] = useState(false);
  const copy = async () => {
    setBusy(true);
    try {
      const made = await api.skillCopy(s.name);
      await qc.invalidateQueries({ queryKey: ["agentHandbook"] });
      void qc.invalidateQueries({ queryKey: ["chatSkills"] });
      onOpenKey(skillKey(made));
    } catch (e) {
      notify(String(e), "error");
    } finally {
      setBusy(false);
    }
  };
  const save = async (body: string) => {
    try {
      await api.skillSave(s.origin === "project" ? "project" : "user", s.name, body, s.project);
      await qc.invalidateQueries({ queryKey: ["agentHandbook"] });
      void qc.invalidateQueries({ queryKey: ["chatSkills"] });
      onOpen(false);
      return true;
    } catch (e) {
      notify(String(e), "error");
      return false;
    }
  };
  const head = (
    <button className="hb-skill-head" onClick={() => onOpen(!open)} aria-expanded={open}>
      <b>
        /{s.name}
        {!s.editable && <Lock size={11} className="hb-lock" />}
      </b>
      {s.title && s.title !== s.name && <span>{s.title}</span>}
    </button>
  );
  const cls = `hb-skill ${s.editable ? "" : "is-builtin"} ${off ? "is-off" : ""}`;
  if (!open)
    return (
      <div className={cls} data-skill={skillKey(s)}>
        {head}
      </div>
    );
  return (
    <div className={`${cls} is-open`} data-skill={skillKey(s)} onKeyDown={(e) => e.key === "Escape" && onOpen(false)}>
      {head}
      {s.editable ? (
        <SkillEditor body={s.body} onSave={save} />
      ) : (
        <>
          <pre className="hb-body selectable">{s.body}</pre>
          <button className="pith-button pith-button--quiet hb-copy" onClick={() => void copy()} disabled={busy}>
            <Copy size={14} />
            复制一份
          </button>
        </>
      )}
      {s.plugin === "research" && <TrustList />}
    </div>
  );
}

/** 技能打开就是编辑框（就地改）；存好了收起。正文空的存不了；`ready`：别的（新建时的名字）也齐了 */
function SkillEditor({ body, onSave, ready = true, focus = true }: { body: string; onSave: (b: string) => Promise<boolean>; ready?: boolean; focus?: boolean }) {
  const [draft, setDraft] = useState(body);
  const [busy, setBusy] = useState(false);
  const blocked = busy || draft === body || !draft.trim() || !ready;
  const save = async () => {
    setBusy(true);
    await onSave(draft);
    setBusy(false);
  };
  return (
    <div className="hb-editing">
      <textarea
        className="pith-field hb-area is-mono"
        value={draft}
        autoFocus={focus}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={(e) => e.key === "Enter" && (e.metaKey || e.ctrlKey) && !blocked && (e.preventDefault(), void save())}
      />
      <button className="pith-button pith-sweep" onClick={() => void save()} disabled={blocked}>
        存好
      </button>
    </div>
  );
}

// ---------- 「调查」卡上的可信度名单（2.0.0 第 16 期，decisions/0069）：一类来源一行，三颗点选档（高 中 低），点一下就存；
// 改过的那行后面一个小钮改回默认。名单存在设置 research.settings 的 trust，source_rank、报告的来源照它排 ----------

function TrustList() {
  const qc = useQueryClient();
  const { notify } = useUi();
  const rows = useQuery({ queryKey: ["researchTrust"], queryFn: api.researchTrust, staleTime: 0 });
  const set = async (r: TrustRow, tier: ReportTier | null) => {
    const next = tier ?? r.default;
    if (next === r.tier) return;
    qc.setQueryData<TrustRow[]>(["researchTrust"], (all) => all?.map((x) => (x.producer === r.producer ? { ...x, tier: next } : x)));
    try {
      const got = await api.researchTrustSet(r.producer, tier === r.default ? null : tier);
      if (Array.isArray(got)) qc.setQueryData(["researchTrust"], got);
      else void qc.invalidateQueries({ queryKey: ["researchTrust"] });
    } catch (e) {
      notify(String(e), "error");
      void qc.invalidateQueries({ queryKey: ["researchTrust"] });
    }
  };
  if (rows.isLoading)
    return (
      <p className="st-empty trust">
        <LoaderCircle size={14} className="st-spin" />
      </p>
    );
  if (rows.error) return <p className="st-err trust selectable">{String(rows.error)}</p>;
  return (
    <div className="perm trust" role="group" aria-label="可信度">
      <div className="perm-head" aria-hidden="true">
        <span />
        {TIERS.map((t) => (
          <span key={t}>{TIER_NAME[t]}</span>
        ))}
      </div>
      {(rows.data ?? []).map((r) => (
        <div key={r.producer} className="perm-row" role="radiogroup" aria-label={r.label}>
          <span className="perm-label">
            {r.label}
            {r.tier !== r.default && (
              <button className="trust-reset" aria-label="改回默认" title={`默认 ${TIER_NAME[r.default]}`} onClick={() => void set(r, null)}>
                <RotateCcw size={12} />
              </button>
            )}
          </span>
          {TIERS.map((t) => (
            <span key={t} className="perm-cell">
              <button role="radio" aria-checked={r.tier === t} aria-label={TIER_NAME[t]} title={TIER_NAME[t]} className={`perm-dot ${r.tier === t ? "is-on" : ""}`} onClick={() => void set(r, t)} />
            </span>
          ))}
        </div>
      ))}
    </div>
  );
}
