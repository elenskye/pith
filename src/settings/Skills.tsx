// 设置 › 技能：Studio 技能墙。
import { useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { LoaderCircle, Plus, Trash2, X } from "lucide-react";
import { api, type Handbook as HandbookData, type HandbookSkill } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { Switch } from "@/shared/controls";
import { SaveTick } from "@/shared/SaveTick";
import { DEFAULT_SYMBOL, Mark, SYMBOLS, skillMark } from "@/shared/marks";
import { tidySkillName } from "@/settings/handbookMap";
import "@/styles/st-agent.css";
import "@/styles/st-skills.css";

function useRefresh() {
  const qc = useQueryClient();
  return async (hb?: HandbookData) => {
    if (hb) qc.setQueryData(["agentHandbook"], hb);
    else await qc.invalidateQueries({ queryKey: ["agentHandbook"] });
    void qc.invalidateQueries({ queryKey: ["chatSkills"] });
  };
}

export function Skills() {
  const hb = useQuery({ queryKey: ["agentHandbook"], queryFn: api.agentHandbook, staleTime: 0 });
  const [open, setOpenRaw] = useState<{ kind: "skill"; name: string } | { kind: "new" } | null>(null);
  const [undo, setUndo] = useState(false);
  const close = () => setOpenRaw(null);
  const changed = () => setUndo(true);

  if (hb.isLoading) return <p className="st-empty"><LoaderCircle size={14} className="st-spin" /></p>;
  if (hb.error || !hb.data) return <p className="st-err st-pre selectable">{String(hb.error ?? "")}</p>;
  const { skills } = hb.data;
  const selected = open?.kind === "skill" ? skills.find((s) => s.name === open.name) : undefined;

  return (
    <>
      {undo && <div className="skl-bar"><SkillsUndo onDone={() => setUndo(false)} /></div>}
      <div className="skl-wall">
        {skills.map((s, i) => (
          <button key={s.name} className="skl-card pith-lift pith-ink" style={{ "--i": i } as React.CSSProperties} onClick={() => { setUndo(false); setOpenRaw({ kind: "skill", name: s.name }); }}>
            <Mark path={skillMark(s)} className="skl-ic" />
            <SkillName s={s} />
          </button>
        ))}
        <button className="skl-card skl-new pith-ink" style={{ "--i": skills.length } as React.CSSProperties} onClick={() => { setUndo(false); setOpenRaw({ kind: "new" }); }} aria-label="新建技能" title="新建技能">
          <Plus size={20} strokeWidth={1.6} />
        </button>
      </div>
      {selected && <SkillDialog s={selected} onClose={close} onChanged={changed} />}
      {open?.kind === "new" && <NewSkillDialog onClose={close} onChanged={changed} />}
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

/** 撤回上一回站主的技能的改动；之后又被改过的先列出来，再点一次才照样撤销（和对话里改文件的那一行一样） */
function SkillsUndo({ onDone }: { onDone: () => void }) {
  const { notify } = useUi();
  const refresh = useRefresh();
  const [changed, setChanged] = useState<string[] | null>(null);
  const [busy, setBusy] = useState(false);
  const go = async (force: boolean) => {
    setBusy(true);
    try {
      const r = await api.skillsUndo(force);
      if (r.done) {
        await refresh();
        onDone();
      } else setChanged(r.changed);
    } catch (e) {
      notify(String(e), "error");
    } finally {
      setBusy(false);
    }
  };
  return changed ? (
    <span className="undo-ask skl-undo" onKeyDown={(e) => e.key === "Escape" && setChanged(null)}>
      <span className="num">
        {changed.slice(0, 4).join("、")}
        {changed.length > 4 ? ` … ${changed.length}` : ""} 改过
      </span>
      <button autoFocus className="pith-link act" onClick={() => void go(true)} disabled={busy}>
        照样撤销
      </button>
      <button className="pith-link icon-link" onClick={() => setChanged(null)} disabled={busy} aria-label="不撤销">
        <X size={13} />
      </button>
    </span>
  ) : (
    <button className="pith-link skl-undo" onClick={() => void go(false)} disabled={busy}>
      撤销
    </button>
  );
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
      <div ref={box} className={`pith-dialog skl-dialog ${wide ? "is-wide" : ""}`} role="dialog" aria-modal="true" onMouseDown={(e) => e.stopPropagation()}>
        <header className="skl-head">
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

function SkillDialog({ s, onClose, onChanged }: { s: HandbookSkill; onClose: () => void; onChanged: () => void }) {
  const qc = useQueryClient();
  const ui = useUi();
  const refresh = useRefresh();
  const fail = (e: unknown) => ui.notify(String(e), "error");
  const save = async (body: string) => {
    try {
      await api.skillSave(s.name, body);
      await refresh();
      onClose();
      onChanged();
      return true;
    } catch (e) {
      fail(e);
      return false;
    }
  };
  const setIcon = async (icon: string) => {
    qc.setQueryData<HandbookData>(["agentHandbook"], (x) => x && { ...x, skills: x.skills.map((y) => (y.name === s.name ? { ...y, icon } : y)) });
    try {
      await refresh(await api.skillIcon(s.name, icon));
    } catch (e) {
      fail(e);
      await refresh();
    }
  };
  const setAuto = async (auto: boolean) => {
    qc.setQueryData<HandbookData>(["agentHandbook"], (x) => x && { ...x, skills: x.skills.map((y) => (y.name === s.name ? { ...y, auto } : y)) });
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
      onChanged();
    } catch (e) {
      fail(e);
    }
  };
  return (
    <Shell
      onClose={onClose}
      wide
      head={
        <>
          <Mark path={skillMark(s)} className="skl-big" />
          <div className="skl-title">
            <h2>{s.title || s.name}</h2>
            <code>/{s.name}</code>
          </div>
        </>
      }
    >
      {s.editable && <IconPick value={s.icon} onPick={(i) => void setIcon(i)} />}
      {s.editable ? (
        <SkillEditor body={s.body} onSave={save} />
      ) : (
        <pre className="hb-body skl-body selectable">{s.body}</pre>
      )}
      <footer className="skl-switches">
        <label>
          <Switch on={s.auto} onChange={(v) => void setAuto(v)} />
          自己用
        </label>
        {s.editable && (
          <button className="skl-del" onClick={() => void remove()} aria-label="删掉" title="删掉">
            <Trash2 size={15} />
          </button>
        )}
      </footer>
    </Shell>
  );
}

/** 「＋」：名字、图标、正文；存好就关，新卡出现在墙上 */
function NewSkillDialog({ onClose, onChanged }: { onClose: () => void; onChanged: () => void }) {
  const { notify } = useUi();
  const refresh = useRefresh();
  const [name, setName] = useState("");
  const [icon, setIcon] = useState("");
  const save = async (body: string) => {
    try {
      await api.skillCreate(name, body, icon);
      await refresh();
      onClose();
      onChanged();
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
          <Mark path={`symbols/${icon || DEFAULT_SYMBOL}`} className="skl-big" />
          <div className="skl-title">
            {/* 名字就是 /命令：只收小写字母、数字、-；输入法拼字时先不动，拼完再收拾 */}
            <label className="skl-name">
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

/** 挑图标：十六枚通用的；再点一下挑中的就是不要（用默认的） */
function IconPick({ value, onPick }: { value: string; onPick: (icon: string) => void }) {
  return (
    <div className="skl-pick" role="radiogroup" aria-label="图标">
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
  const canSave = draft !== body && draft.trim().length > 0 && ready;
  const blocked = busy || !canSave;
  const save = async () => {
    if (blocked) return;
    setBusy(true);
    await onSave(draft);
    setBusy(false);
  };
  return (
    <div className="hb-editing skl-editing tick-field">
      <textarea
        className="pith-field hb-area is-mono"
        value={draft}
        autoFocus={focus}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={(e) => e.key === "Enter" && (e.metaKey || e.ctrlKey) && !blocked && (e.preventDefault(), void save())}
      />
      <SaveTick show={canSave} onClick={() => void save()} pending={busy} />
    </div>
  );
}
