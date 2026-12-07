// 设置 › 插件：两个页签「插件」「技能」，各一面卡片墙；点一张打开小窗。
// 插件的小窗：大图标、名字、/命令 → 流程图（有做法的才有）→ 带的技能（点了换到那张技能的小窗）→ 工具（只读 / 会写 / 花钱）
// → 它自己的设置（调查：可信度名单）→ 开关（启用；带技能的多一个「自己用」，关了只在 /点名 时用）。
// 技能的小窗：自带的看全文、复制一份；你的挑图标（点一下就存）、就地改、自己用、删；项目的就地改。「＋」新建在技能墙最后一张。
// 数据都是 agent_handbook 交回的（和设置 › Agent 的说明书同一份），改的走 plugin_set、plugin_auto、skill_auto、skill_copy、skill_save、skill_delete。
import { useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Copy, LoaderCircle, Plus, RotateCcw, Trash2, X } from "lucide-react";
import { api, type Handbook as HandbookData, type HandbookPlugin, type HandbookSkill, type ReportTier, type TrustRow } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { Switch } from "@/shared/controls";
import { DEFAULT_SYMBOL, Mark, SYMBOLS, pluginMark, skillMark } from "@/shared/marks";
import { skillKey, tidySkillName } from "@/settings/handbookMap";
import { onTarget, takeTarget } from "@/settings/pluginTarget";
import { PluginFlow } from "@/settings/PluginFlow";
import { Effect, toolIcon } from "@/settings/tools";
import { TIER_NAME, TIERS } from "@/report/text";
import "@/styles/st-agent.css";
import "@/styles/st-plugins.css";

type Tab = "plugins" | "skills";
/** 开着的小窗：一个插件、一张技能卡（skillKey）、新建 */
type Open = { kind: "plugin"; name: string } | { kind: "skill"; key: string } | { kind: "new" };

/** 改了插件、技能以后：说明书换上新的（交回了就直接换），/ 单子、权限表跟着重取 */
function useRefresh() {
  const qc = useQueryClient();
  return async (hb?: HandbookData) => {
    if (hb) qc.setQueryData(["agentHandbook"], hb);
    else await qc.invalidateQueries({ queryKey: ["agentHandbook"] });
    void qc.invalidateQueries({ queryKey: ["chatSkills"] });
    void qc.invalidateQueries({ queryKey: ["agentPermissions"] });
  };
}

export function Plugins() {
  const hb = useQuery({ queryKey: ["agentHandbook"], queryFn: api.agentHandbook, staleTime: 0 });
  const [tab, setTab] = useState<Tab>("plugins");
  const [open, setOpen] = useState<Open | null>(null);
  // 从别处跳过来（说明书里点工具、/ 单子的「插件库…」）
  useEffect(() => {
    const apply = () => {
      const t = takeTarget();
      if (!t) return;
      setTab(t.tab);
      setOpen(t.open ? (t.tab === "plugins" ? { kind: "plugin", name: t.open } : { kind: "skill", key: t.open }) : null);
    };
    apply();
    return onTarget(apply);
  }, []);

  if (hb.isLoading)
    return (
      <p className="st-empty">
        <LoaderCircle size={14} className="st-spin" />
      </p>
    );
  if (hb.error || !hb.data) return <p className="st-err st-pre selectable">{String(hb.error ?? "")}</p>;
  const h = hb.data;
  const off = h.plugins.filter((p) => !p.enabled).map((p) => p.name);
  const skills = [...h.skills.filter((s) => s.origin === "builtin"), ...h.skills.filter((s) => s.origin === "user"), ...h.skills.filter((s) => s.origin === "project")];
  const goSkill = (name: string) => {
    const s = h.skills.find((x) => x.origin === "builtin" && x.name === name);
    if (!s) return;
    setTab("skills");
    setOpen({ kind: "skill", key: skillKey(s) });
  };
  const goPlugin = (name: string) => {
    setTab("plugins");
    setOpen({ kind: "plugin", name });
  };

  return (
    <>
      <div className="seg pl-tabs" role="tablist">
        {(
          [
            ["plugins", "插件", h.plugins.length],
            ["skills", "技能", skills.length],
          ] as const
        ).map(([k, name, n]) => (
          <button key={k} role="tab" aria-selected={tab === k} className={tab === k ? "is-on" : ""} onClick={() => setTab(k)}>
            {name}
            <span className="num">{n}</span>
          </button>
        ))}
      </div>
      <div className="pl-wall" key={tab}>
        {tab === "plugins"
          ? h.plugins.map((p, i) => (
              <button key={p.name} className={`pl-card pith-lift pith-ink ${p.enabled ? "" : "is-off"}`} style={{ "--i": i } as React.CSSProperties} onClick={() => setOpen({ kind: "plugin", name: p.name })}>
                <Mark path={pluginMark(p.icon || p.name)} className="pl-ic" />
                <b>{p.title}</b>
                {p.command && <code>{p.command}</code>}
              </button>
            ))
          : [
              ...skills.map((s, i) => {
                const k = skillKey(s);
                return (
                  <button key={k} className={`pl-card pith-lift pith-ink ${s.plugin && off.includes(s.plugin) ? "is-off" : ""}`} style={{ "--i": i } as React.CSSProperties} onClick={() => setOpen({ kind: "skill", key: k })}>
                    <Mark path={skillMark(s)} className="pl-ic" />
                    <SkillName s={s} />
                    <Source s={s} />
                  </button>
                );
              }),
              <button key="+" className="pl-card pl-new pith-ink" style={{ "--i": skills.length } as React.CSSProperties} onClick={() => setOpen({ kind: "new" })} aria-label="新建技能" title="新建技能">
                <Plus size={20} strokeWidth={1.6} />
              </button>,
            ]}
      </div>
      {open?.kind === "plugin" && h.plugins.some((p) => p.name === open.name) && <PluginDialog h={h} p={h.plugins.find((p) => p.name === open.name)!} onClose={() => setOpen(null)} onSkill={goSkill} />}
      {open?.kind === "skill" && skills.some((s) => skillKey(s) === open.key) && (
        <SkillDialog h={h} s={skills.find((s) => skillKey(s) === open.key)!} onClose={() => setOpen(null)} onPlugin={goPlugin} onOpen={(k) => setOpen({ kind: "skill", key: k })} />
      )}
      {open?.kind === "new" && <NewSkillDialog onClose={() => setOpen(null)} />}
    </>
  );
}

/** 技能的名字：有中文名写中文名、下面一行 /调用名；没有就只写 /调用名 */
function SkillName({ s }: { s: HandbookSkill }) {
  const titled = s.title && s.title !== s.name;
  return (
    <>
      {titled ? <b>{s.title}</b> : <b className="is-code">/{s.name}</b>}
      {titled && <code>/{s.name}</code>}
    </>
  );
}

/** 来源的小标签：你的、项目（写项目名）；自带的不标（图标就是它插件的） */
function Source({ s }: { s: HandbookSkill }) {
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projectList, enabled: s.origin === "project" && !s.projectName });
  if (s.origin === "builtin") return null;
  const name = s.origin === "user" ? "你的" : (s.projectName ?? projects.data?.find((p) => p.uid === s.project)?.name ?? "项目");
  return <span className="pl-src">{name}</span>;
}

// ---------- 小窗 ----------

/** 小窗的壳（方案的 Dialog）：Esc、×、点外面关；上面压着别的弹窗（确认）时 Esc 归它 */
function Shell({ head, children, onClose, wide }: { head: React.ReactNode; children: React.ReactNode; onClose: () => void; wide?: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || (e.target as HTMLElement | null)?.closest?.(".pith-menu")) return;
      const all = document.querySelectorAll(".pith-dialog");
      if (all[all.length - 1] !== box.current) return;
      onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  return (
    <div className="pith-scrim" onMouseDown={onClose}>
      <div ref={box} className={`pith-dialog pl-dialog ${wide ? "is-wide" : ""}`} role="dialog" aria-modal="true" onMouseDown={(e) => e.stopPropagation()}>
        <header className="pl-head">
          {head}
          <button onClick={onClose} className="pith-dialog-x" aria-label="关上">
            <X size={16} />
          </button>
        </header>
        {children}
      </div>
    </div>
  );
}

function PluginDialog({ h, p, onClose, onSkill }: { h: HandbookData; p: HandbookPlugin; onClose: () => void; onSkill: (name: string) => void }) {
  const qc = useQueryClient();
  const { notify } = useUi();
  const refresh = useRefresh();
  // 开关点了立刻存、立刻生效（下一句就照新的来）：先在界面上改，后端交回整本说明书再换上
  const flip = async (patch: Partial<HandbookPlugin>, call: () => Promise<HandbookData>) => {
    qc.setQueryData<HandbookData>(["agentHandbook"], (x) => x && { ...x, plugins: x.plugins.map((y) => (y.name === p.name ? { ...y, ...patch } : y)) });
    try {
      await refresh(await call());
    } catch (e) {
      notify(String(e), "error");
      await refresh();
    }
  };
  const skills = p.skills.map((n) => h.skills.find((s) => s.origin === "builtin" && s.name === n)).filter((s): s is HandbookSkill => !!s);
  return (
    <Shell
      onClose={onClose}
      wide={p.flow.length > 0}
      head={
        <>
          <Mark path={pluginMark(p.icon || p.name)} className={`pl-big ${p.enabled ? "" : "is-off"}`} />
          <div className="pl-title">
            <h2>{p.title}</h2>
            {p.command && <code>{p.command}</code>}
          </div>
        </>
      }
    >
      <PluginFlow flow={p.flow} skills={h.skills} />
      {skills.length > 0 && (
        <div className="pl-chips">
          {skills.map((s) => (
            <button key={s.name} className="pl-chip pith-ink" onClick={() => onSkill(s.name)}>
              <Mark path={skillMark(s)} className="pl-chip-ic" />
              {s.title || s.name}
            </button>
          ))}
        </div>
      )}
      {p.tools.length > 0 && (
        <ul className="pl-tools">
          {p.tools.map((t) => {
            const I = toolIcon(t.name);
            return (
              <li key={t.name}>
                <I size={14} strokeWidth={1.7} />
                <span>{t.name}</span>
                <Effect effect={t.effect} />
              </li>
            );
          })}
        </ul>
      )}
      {p.name === "research" && <TrustList />}
      {(!p.required || p.skills.length > 0) && (
        <footer className="pl-switches">
          {!p.required && (
            <label>
              <Switch on={p.enabled} onChange={(v) => void flip({ enabled: v }, () => api.pluginSet(p.name, v))} />
              启用
            </label>
          )}
          {p.skills.length > 0 && (
            <label className={p.enabled ? "" : "is-dim"}>
              <Switch on={p.auto} disabled={!p.enabled} onChange={(v) => void flip({ auto: v }, () => api.pluginAuto(p.name, v))} />
              自己用
            </label>
          )}
        </footer>
      )}
    </Shell>
  );
}

function SkillDialog({ h, s, onClose, onPlugin, onOpen }: { h: HandbookData; s: HandbookSkill; onClose: () => void; onPlugin: (name: string) => void; onOpen: (key: string) => void }) {
  const qc = useQueryClient();
  const ui = useUi();
  const refresh = useRefresh();
  const [busy, setBusy] = useState(false);
  const plugin = s.plugin ? h.plugins.find((p) => p.name === s.plugin) : undefined;
  const fail = (e: unknown) => ui.notify(String(e), "error");
  const copy = async () => {
    setBusy(true);
    try {
      const made = await api.skillCopy(s.name);
      await refresh();
      onOpen(skillKey(made));
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };
  const save = async (body: string) => {
    try {
      await api.skillSave(s.origin === "project" ? "project" : "user", s.name, body, s.project);
      await refresh();
      onClose();
      return true;
    } catch (e) {
      fail(e);
      return false;
    }
  };
  const setIcon = async (icon: string) => {
    qc.setQueryData<HandbookData>(["agentHandbook"], (x) => x && { ...x, skills: x.skills.map((y) => (y.origin === "user" && y.name === s.name ? { ...y, icon } : y)) });
    try {
      await refresh(await api.skillIcon(s.name, icon));
    } catch (e) {
      fail(e);
      await refresh();
    }
  };
  const setAuto = async (auto: boolean) => {
    qc.setQueryData<HandbookData>(["agentHandbook"], (x) => x && { ...x, skills: x.skills.map((y) => (y.origin === "user" && y.name === s.name ? { ...y, auto } : y)) });
    try {
      await refresh(await api.skillAuto(s.name, auto));
    } catch (e) {
      fail(e);
      await refresh();
    }
  };
  const remove = async () => {
    if (!(await ui.confirm({ title: `删掉「${s.title || s.name}」？`, confirm: "删掉", danger: true }))) return;
    try {
      await refresh(await api.skillDelete(s.name));
      onClose();
    } catch (e) {
      fail(e);
    }
  };
  const mine = s.origin === "user";
  return (
    <Shell
      onClose={onClose}
      wide
      head={
        <>
          <Mark path={skillMark(s)} className="pl-big" />
          <div className="pl-title">
            <h2>{s.title || s.name}</h2>
            <code>/{s.name}</code>
          </div>
        </>
      }
    >
      {mine && <IconPick value={s.icon} onPick={(i) => void setIcon(i)} />}
      {s.editable ? (
        <SkillEditor body={s.body} onSave={save} />
      ) : (
        <pre className="hb-body pl-body selectable">{s.body}</pre>
      )}
      <footer className="pl-switches">
        {plugin && (
          <button className="pl-chip pith-ink" onClick={() => onPlugin(plugin.name)}>
            <Mark path={pluginMark(plugin.icon || plugin.name)} className="pl-chip-ic" />
            {plugin.title}
          </button>
        )}
        {!s.editable && (
          <button className="pith-button pith-button--quiet pl-copy" onClick={() => void copy()} disabled={busy}>
            <Copy size={14} />
            复制一份
          </button>
        )}
        {mine && (
          <>
            <label>
              <Switch on={s.auto} onChange={(v) => void setAuto(v)} />
              自己用
            </label>
            <button className="pl-del" onClick={() => void remove()} aria-label="删掉" title="删掉">
              <Trash2 size={15} />
            </button>
          </>
        )}
      </footer>
    </Shell>
  );
}

/** 「＋」：名字、图标、正文；存好就关，新卡出现在墙上 */
function NewSkillDialog({ onClose }: { onClose: () => void }) {
  const { notify } = useUi();
  const refresh = useRefresh();
  const [name, setName] = useState("");
  const [icon, setIcon] = useState("");
  const save = async (body: string) => {
    try {
      await api.skillCreate(name, body, icon);
      await refresh();
      onClose();
      return true;
    } catch (e) {
      notify(String(e), "error");
      return false;
    }
  };
  return (
    <Shell
      onClose={onClose}
      wide
      head={
        <>
          <Mark path={`symbols/${icon || DEFAULT_SYMBOL}`} className="pl-big" />
          <div className="pl-title">
            {/* 名字就是 /命令：只收小写字母、数字、-；输入法拼字时先不动，拼完再收拾 */}
            <label className="pl-name">
              <i>/</i>
              <input
                className="pith-field"
                value={name}
                autoFocus
                spellCheck={false}
                aria-label="名字"
                placeholder="name"
                onChange={(e) => setName((e.nativeEvent as InputEvent).isComposing ? e.target.value : tidySkillName(e.target.value))}
                onCompositionEnd={(e) => setName(tidySkillName(e.currentTarget.value))}
              />
            </label>
          </div>
        </>
      }
    >
      <IconPick value={icon} onPick={setIcon} />
      <SkillEditor body="" onSave={save} ready={name.trim().length > 0} focus={false} />
    </Shell>
  );
}

/** 挑图标：十六枚通用的（照设置 › 角色挑印章）；再点一下挑中的就是不要（用默认的） */
function IconPick({ value, onPick }: { value: string; onPick: (icon: string) => void }) {
  return (
    <div className="pl-pick" role="radiogroup" aria-label="图标">
      {SYMBOLS.map((k) => (
        <button key={k} role="radio" aria-checked={value === k} aria-label={k} title={k} className={`pith-ink ${value === k ? "is-on" : ""}`} onClick={() => onPick(value === k ? "" : k)}>
          <Mark path={`symbols/${k}`} />
        </button>
      ))}
    </div>
  );
}

/** 技能的正文就地改；存好了（交回 true）由调用方关小窗。正文空的存不了；`ready`：别的（新建时的名字）也齐了 */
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
    <div className="hb-editing pl-editing">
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

// ---------- 「调查」的可信度名单：一类来源一行，三颗点选档（高 中 低），点一下就存；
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
