// 设置 › 项目（2.0.0 第 2 期，decisions/0055）：列表（名字、类型的圆点、路径）；新建（选文件夹、类型、名字，用模板的默认回答，不经模型）；
// 每个项目：挂的文件夹和只读 / 能改、引用的知识库、「提议交接」开关、移除。规矩（套着、家目录、数据目录）在 Rust 里查，这里只显示它说的。
import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { TriangleAlert, X } from "lucide-react";
import { api, type Project, type ProjectKind } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { Switch } from "@/shared/controls";
import { useNav, tilde, TONES } from "@/app/nav";

/** 类型的圆点颜色：Code 海蓝、Work 金、Research 绯红，往后的轮着用；没定类型是空心 */
const kindTone = (kinds: ProjectKind[], id: string | null) => {
  const i = kinds.findIndex((k) => k.id === id);
  return i < 0 ? null : TONES[i % TONES.length];
};

export function ProjectSettings() {
  const ui = useUi();
  const qc = useQueryClient();
  const list = useQuery({ queryKey: ["projects"], queryFn: api.projectList });
  const setup = useQuery({ queryKey: ["projectSetup"], queryFn: api.projectSetup });
  const [sel, setSel] = useState<string | null>(null);
  const [draft, setDraft] = useState<{ path: string | null; name: string; slug: string; kind: string } | null>(null);
  const kinds = setup.data?.kinds ?? [];
  const projects = list.data ?? [];
  const p = projects.find((x) => x.uid === sel) ?? (draft ? undefined : projects[0]);
  const refresh = () => {
    void qc.invalidateQueries({ queryKey: ["projects"] });
    void qc.invalidateQueries({ queryKey: ["chats"] });
  };

  const create = async () => {
    if (!draft) return;
    try {
      const made = await api.projectCreate(draft.path, draft.name.trim(), draft.slug.trim() || null, draft.kind || null);
      refresh();
      setDraft(null);
      setSel(made.project.uid);
    } catch (e) {
      ui.notify(String(e), "error");
    }
  };
  const pickFolder = async () => {
    const dir = await api.pickFolder("项目的文件夹", setup.data?.home);
    if (!dir || !draft) return;
    const base = dir.split("/").filter(Boolean).pop() ?? "";
    setDraft({ ...draft, path: dir, name: draft.name || base, slug: draft.slug || slugOf(base) });
  };

  // 「建好」灰着时缺的那一格标出来：没选文件夹就要英文短名（名字是中文时算不出来）；填了别的还没起名字
  const lacksSlug = !!draft && !draft.path && !draft.slug.trim() && !!draft.name.trim();
  const lacksName = !!draft && !draft.name.trim() && !!(draft.path || draft.slug.trim());

  return (
    <>
      <div className="prj-list">
        {projects.map((x) => {
          const tone = kindTone(kinds, x.kind);
          return (
            <button key={x.uid} className={`prj-row pith-row ${x.uid === p?.uid && !draft ? "is-on" : ""} ${x.missing ? "is-missing" : ""}`} onClick={() => (setSel(x.uid), setDraft(null))}>
              <i className="prj-dot" style={tone ? { background: tone } : undefined} />
              <b>{x.name}</b>
              <span className="num">{tilde(x.root)}</span>
            </button>
          );
        })}
        <button className={`prj-row prj-add pith-row ${draft ? "is-on" : ""}`} onClick={() => setDraft({ path: null, name: "", slug: "", kind: kinds[0]?.id ?? "" })}>
          <i className="prj-dot" />
          <b>＋ 新项目</b>
        </button>
      </div>
      {draft ? (
        <section className="mt-8 max-w-[720px] space-y-3" onKeyDown={(e) => e.key === "Escape" && setDraft(null)}>
          <p className="set-k">新项目</p>
          <button className="pith-field prj-pick num" onClick={pickFolder}>
            {tilde(draft.path ?? `${setup.data?.home ?? ""}/${draft.slug || "…"}`)}
          </button>
          <div className="grid grid-cols-2 gap-3">
            <input className="pith-field" placeholder="名字" aria-invalid={lacksName || undefined} value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value, slug: draft.slug === slugOf(draft.name) ? slugOf(e.target.value) : draft.slug })} />
            <input className="pith-field num" placeholder="英文短名" aria-invalid={lacksSlug || undefined} value={draft.slug} onChange={(e) => setDraft({ ...draft, slug: e.target.value })} />
          </div>
          <div className="seg">
            {kinds.map((k) => (
              <button key={k.id} className={draft.kind === k.id ? "is-on" : ""} onClick={() => setDraft({ ...draft, kind: k.id })}>
                <i className="prj-dot" style={{ background: kindTone(kinds, k.id)! }} />
                {k.name}
              </button>
            ))}
          </div>
          <div className="flex gap-2 pt-2">
            <button className="pith-button pith-sweep" onClick={create} disabled={!draft.name.trim() || lacksSlug}>
              建好
            </button>
            <button className="mdl-x" onClick={() => setDraft(null)} aria-label="不建">
              <X size={16} />
            </button>
          </div>
        </section>
      ) : (
        p && <ProjectDetail key={p.uid} p={p} kinds={kinds} onChanged={refresh} onRemoved={() => (setSel(null), refresh())} />
      )}
      <p className="set-h3">默认位置</p>
      <DefaultHome />
      {setup.data && !setup.data.snapshots && (
        <p className="prj-nosnap">
          <TriangleAlert size={14} />
          没有 git
        </p>
      )}
    </>
  );
}

function slugOf(name: string) {
  return name
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 64);
}

function ProjectDetail({ p, kinds, onChanged, onRemoved }: { p: Project; kinds: ProjectKind[]; onChanged: () => void; onRemoved: () => void }) {
  const ui = useUi();
  const nav = useNav();
  const kbs = useQuery({ queryKey: ["kbs"], queryFn: api.kbList });
  /** 做成了返回 true（没做成已经说过了） */
  const run = async (f: () => Promise<unknown>) => {
    try {
      await f();
      onChanged();
      return true;
    } catch (e) {
      ui.notify(String(e), "error");
      return false;
    }
  };
  const kind = kinds.find((k) => k.id === p.kind);
  const rename = async () => {
    const name = await ui.prompt({ title: "改名", initial: p.name, confirm: "改名" });
    if (name) await run(() => api.projectUpdate(p.uid, { name }));
  };
  const addFolder = async () => {
    const dir = await api.pickFolder("挂一个文件夹");
    if (dir) await run(() => api.projectFolderAdd(p.uid, dir, false));
  };
  const moveRoot = async () => {
    const dir = await api.pickFolder("主文件夹", p.root);
    if (dir) await run(() => api.projectUpdate(p.uid, {}, dir));
  };
  const remove = async () => {
    const ok = await ui.confirm({ title: `移除「${p.name}」？`, confirm: "移除", danger: true });
    if (!ok || !(await run(() => api.projectRemove(p.uid)))) return;
    onRemoved();
  };
  const toggleKb = (uid: string) => run(() => api.projectUpdate(p.uid, { kbs: p.kbs.includes(uid) ? p.kbs.filter((k) => k !== uid) : [...p.kbs, uid] }));

  return (
    <section className="max-w-[760px]">
      <p className="role-k">
        <span className="set-k">{kind ? kind.name : "项目"}</span>
        <button className="pith-link" onClick={() => nav.openChat({ kind: "project", project: p.uid })}>
          对话 →
        </button>
      </p>
      <h3 className="set-h2">{p.name}</h3>
      <dl className="kv">
        <dt>主文件夹</dt>
        <dd className={`prj-path num selectable ${p.missing ? "is-missing" : ""}`}>
          {tilde(p.root)}
          <button className="pith-link" onClick={moveRoot}>
            换
          </button>
        </dd>
        <dt>挂的文件夹</dt>
        <dd className="prj-folders">
          {p.folders.map((f) => (
            <span key={f.path} className={`prj-folder ${f.missing ? "is-missing" : ""}`}>
              <span className="num selectable">{tilde(f.path)}</span>
              <span className="seg seg-sm">
                <button className={!f.writable ? "is-on" : ""} onClick={() => f.writable && void run(() => api.projectFolderSet(p.uid, f.path, false))}>
                  只读
                </button>
                <button className={f.writable ? "is-on" : ""} onClick={() => !f.writable && void run(() => api.projectFolderSet(p.uid, f.path, true))}>
                  能改
                </button>
              </span>
              <button className="chip-x" onClick={() => void run(() => api.projectFolderRemove(p.uid, f.path))} aria-label="不挂了">
                ×
              </button>
            </span>
          ))}
          <button className="pith-link" onClick={addFolder}>
            ＋ 挂一个
          </button>
        </dd>
        <dt>知识库</dt>
        <dd className="prj-kbs">
          {(kbs.data ?? []).map((k) => (
            <button key={k.uid} className={`pith-chip ${p.kbs.includes(k.uid) ? "is-on" : "is-off"}`} onClick={() => void toggleKb(k.uid)}>
              # {k.name}
            </button>
          ))}
        </dd>
        <dt>提议交接</dt>
        <dd>
          <Switch on={p.suggestHandoff} onChange={(v) => void run(() => api.projectUpdate(p.uid, { suggestHandoff: v }))} />
        </dd>
      </dl>
      <div className="mt-5 flex gap-2">
        <button className="pith-button pith-button--quiet" onClick={rename}>
          改名
        </button>
        <button className="pith-button pith-button--quiet" onClick={remove}>
          移除
        </button>
      </div>
    </section>
  );
}

function DefaultHome() {
  const ui = useUi();
  const qc = useQueryClient();
  const setup = useQuery({ queryKey: ["projectSetup"], queryFn: api.projectSetup });
  if (!setup.data) return null;
  const set = async (path: string | null) => {
    try {
      await api.projectHomeSet(path);
      void qc.invalidateQueries({ queryKey: ["projectSetup"] });
    } catch (e) {
      ui.notify(String(e), "error");
    }
  };
  return (
    <div className="flex items-center gap-4">
      <span className="num selectable">{tilde(setup.data.home)}</span>
      <button
        className="pith-link"
        onClick={async () => {
          const dir = await api.pickFolder("项目默认建在哪", setup.data.home);
          if (dir) await set(dir);
        }}
      >
        换
      </button>
      {setup.data.homeSet && (
        <button className="pith-link" onClick={() => void set(null)}>
          回到默认
        </button>
      )}
    </div>
  );
}
