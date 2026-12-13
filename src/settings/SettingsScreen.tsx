// 设置（R1）：左边是常驻的枝桠（每次进设置长一遍），十五页，顺序见 SET_PAGES。
// （1.3.4 把「模型与费用」分成三页）。
// 原来八页的内容（SettingsPage 的各块）分进这几页；角色、外观、知识库的管理是 1.0.2 新的，导入 1.0.3 从文献库挪过来。
import { useEffect, useRef, useState } from "react";
import { Leaf } from "@/shared/marks";
import { X } from "lucide-react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { PALETTES, paletteVars, useLook, type ThemePref } from "@/shared/theme";
import { useNav, SET_PAGES, type SetSection } from "@/app/nav";
import { branch, labelDelay } from "@/app/branch";
import { NotesLogSection, SettingsPage, type SettingsSection } from "@/settings/SettingsPage";
import { LibrarySettings } from "@/settings/LibrarySettings";
import { ApiSettings } from "@/settings/ApiSettings";
import { PresetSettings } from "@/settings/PresetSettings";
import { ProjectSettings } from "@/settings/ProjectSettings";
import { UsageSettings } from "@/settings/UsageSettings";
import { Handbook } from "@/settings/Handbook";
import { Plugins } from "@/settings/Plugins";
import { LocalModels } from "@/settings/LocalModels";
import { CliSettings } from "@/settings/CliSettings";
import { EngineToolsPage } from "@/settings/EngineToolsPage";
import { PithToolsPage } from "@/settings/PithToolsPage";
import { presetOptions } from "@/chat/PresetPicker";
import { Select, Switch } from "@/shared/controls";
import { warmWater } from "@/app/water";

/** 哪几页是旧设置页的块拼的（页的名字和顺序在 nav 的 SET_PAGES） */
const BLOCKS: Partial<Record<SetSection, [SettingsSection, string][]>> = {
  skills: [["format", "排版"]],
  word: [["word", ""]],
  data: [["general", ""], ["backup", "备份与导出"]],
};
const PAGES = SET_PAGES.map(([id, name]) => ({ id, name, blocks: BLOCKS[id] }));

const STEP = 46;
const NODES = [{ kind: "g" as const, y: 36 }, ...PAGES.map((_, i) => ({ kind: "i" as const, y: 92 + i * STEP }))];
// 主枝跟着页数长：长到最后一根小枝的根（节点下 20）再往下 20（和对话历史一样），页多了枝就长（以前写死 470，第十页挂在枝外面）
const TRUNK = NODES[NODES.length - 1].y + 40;
const NAV_H = TRUNK + 30;

export function SettingsScreen({ onRestored }: { onRestored: () => void }) {
  const nav = useNav();
  const page = PAGES.find((p) => p.id === nav.setSection) ?? PAGES[0];
  const on = PAGES.indexOf(page);
  const { paths, dots } = branch(10, TRUNK, NODES.map((n, k) => ({ ...n, on: k - 1 === on })), { lead: 0.1, step: 0.06 });
  // 换一页从头看（以前留着上一页滚到的地方）
  const main = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (main.current) main.current.scrollTop = 0;
  }, [page.id]);

  return (
    <div className="set page-enter">
      <nav className="set-nav no-swipe" aria-label="设置">
        <svg className="br-svg" width={280} height={NAV_H} viewBox={`0 0 280 ${NAV_H}`} style={{ top: 20 }} aria-hidden="true">
          {paths.map((p, i) => (
            <path key={i} className={p.cls} pathLength={1} d={p.d} style={{ "--d": `${p.delay}s` } as React.CSSProperties} />
          ))}
          {dots.map((d, i) => (
            <circle key={i} className={d.on ? "on" : ""} cx={d.cx} cy={d.cy} r={2.8} style={{ "--d": `${d.delay}s` } as React.CSSProperties} />
          ))}
        </svg>
        <p className="br-h" style={{ top: 36 - 12 + 20, "--d": `${labelDelay(0, 0.1, 0.06)}s` } as React.CSSProperties}>
          设置
        </p>
        {PAGES.map((p, i) => (
          <button
            key={p.id}
            className={`br-st pith-row ${p.id === page.id ? "is-on" : ""}`}
            style={{ top: 92 + i * STEP - 11 + 20, "--d": `${labelDelay(i + 1, 0.1, 0.06)}s` } as React.CSSProperties}
            onClick={() => nav.openSettings(p.id)}
          >
            {p.name}
          </button>
        ))}
      </nav>
      <div className="set-main" ref={main}>
        <div className={`inner ${["agent", "plugins", "engine-tools", "pith-tools"].includes(page.id) ? "is-wide" : ""}`} key={page.id}>
          <p className="set-k">设置</p>
          <h2 className="set-h2 set-h2-page">{page.name}</h2>
          {page.id === "roles" && <Roles />}
          {page.id === "projects" && <ProjectSettings />}
          {page.id === "agent" && <Handbook />}
          {page.id === "plugins" && <Plugins />}
          {page.id === "kb" && (
            <>
              <KnowledgeBases />
              <LocalModels />
            </>
          )}
          {page.id === "look" && <Appearance />}
          {page.id === "keys" && <ApiSettings />}
          {page.id === "cli" && <CliSettings />}
          {page.id === "engine-tools" && <EngineToolsPage />}
          {page.id === "pith-tools" && <PithToolsPage />}
          {page.id === "presets" && <PresetSettings />}
          {page.id === "usage" && <UsageSettings />}
          {page.id === "import" && <LibrarySettings onDone={() => nav.go("lib")} />}
          {page.blocks?.map(([s, title]) => (
            <section key={s} className="set-block">
              {title && <h3 className="set-block-title">{title}</h3>}
              <SettingsPage section={s} onKeys={() => nav.openSettings("keys")} onRestored={onRestored} />
            </section>
          ))}
          {page.id === "data" && <NotesLogSection />}
        </div>
      </div>
    </div>
  );
}

// ---------- 角色（只有 Picky：提示词和预设） ----------

function Roles() {
  const ui = useUi();
  const qc = useQueryClient();
  const picky = useQuery({ queryKey: ["picky"], queryFn: api.roleGet });
  // 指定的是预设（`model` 存预设的 id；2.0.0 第 15 期）
  const models = useQuery({ queryKey: ["modelStatus"], queryFn: api.modelStatus, staleTime: 30_000 });
  const presetName = (id: string) => models.data?.presets.find((p) => p.id === id)?.name;
  const [draft, setDraft] = useState<{ prompt: string; model: string } | null>(null);
  const r = picky.data;
  if (!r) return null;

  const save = async () => {
    if (!draft) return;
    try {
      qc.setQueryData(["picky"], await api.roleSave(draft.prompt, draft.model));
      void qc.invalidateQueries({ queryKey: ["chatContext"] });
      setDraft(null);
    } catch (e) {
      ui.notify(String(e), "error");
    }
  };

  return (
    <section className="max-w-[760px]">
      <h3 className="set-h2">{r.name}</h3>
      {draft ? (
        <div className="mt-6 space-y-3" onKeyDown={(e) => e.key === "Escape" && setDraft(null)}>
          <textarea className="pith-field" placeholder="怎么做事" value={draft.prompt} onChange={(e) => setDraft({ ...draft, prompt: e.target.value })} />
          <div className="grid grid-cols-2 gap-3">
            {models.data ? (
              <Select
                variant="field"
                value={presetName(draft.model) ? draft.model : ""}
                onChange={(v) => setDraft({ ...draft, model: v })}
                menuClassName="prs-menu"
                placeholder="预设"
                options={presetOptions(models.data)}
              />
            ) : (
              <span />
            )}
          </div>
          <div className="flex gap-2 pt-2">
            <button className="pith-button pith-sweep" onClick={save} disabled={!presetName(draft.model)}>
              存好
            </button>
            <button className="mdl-x" onClick={() => setDraft(null)} aria-label="不改">
              <X size={16} />
            </button>
          </div>
        </div>
      ) : (
        <>
          <p className="role-desc selectable">{r.prompt}</p>
          <dl className="kv">
            <dt>预设</dt>
            <dd>{presetName(r.model) ?? r.model}</dd>
          </dl>
          <div className="mt-5 flex gap-2">
            <button className="pith-button pith-button--quiet" onClick={() => setDraft({ prompt: r.prompt, model: r.model })}>
              改
            </button>
          </div>
        </>
      )}
    </section>
  );
}

// ---------- 知识库 ----------

function KnowledgeBases() {
  const nav = useNav();
  const ui = useUi();
  const qc = useQueryClient();
  const kbs = useQuery({ queryKey: ["kbs"], queryFn: api.kbList });
  const refresh = () => qc.invalidateQueries({ queryKey: ["kbs"] });
  const create = async () => {
    const name = await ui.prompt({ title: "新建知识库", label: "名字", confirm: "建好" });
    if (!name) return;
    await api.kbCreate(name, "").catch((e) => ui.notify(String(e), "error"));
    void refresh();
  };
  return (
    <>
      {(kbs.data ?? []).map((k) => (
        <div key={k.uid} className="kb-row">
          <div>
            <b>{k.name}</b>
            <p className="num">{k.count}</p>
          </div>
          <div className="flex gap-3">
            <button className="pith-link" onClick={() => nav.openKb(k.uid)}>
              打开
            </button>
            <button
              className="pith-link"
              onClick={async () => {
                const name = await ui.prompt({ title: "改名", initial: k.name, confirm: "改名" });
                if (name === null) return;
                await api.kbUpdate(k.uid, name, k.note).catch((e) => ui.notify(String(e), "error"));
                void refresh();
              }}
            >
              改名
            </button>
            <button
              className="pith-link"
              onClick={async () => {
                const ok = await ui.confirm({ title: `删掉「${k.name}」？`, confirm: "删掉", danger: true });
                if (!ok) return;
                await api.kbDelete(k.uid);
                void refresh();
              }}
            >
              删掉
            </button>
          </div>
        </div>
      ))}
      <button className="pith-button pith-sweep mt-5" onClick={create}>
        ＋ 新知识库
      </button>
      <p className="set-h3">检索</p>
      <SearchIndex />
    </>
  );
}

// ---------- 外观 ----------

function Appearance() {
  const nav = useNav();
  const [look, setLook] = useLook();
  const qc = useQueryClient();
  const { notify } = useUi();
  const autostartKey = ["autostartStatus"];
  const autostart = useQuery({ queryKey: autostartKey, queryFn: api.autostartStatus });
  const setAutostart = useMutation({
    mutationFn: api.autostartSet,
    onSuccess: async (on) => {
      await qc.cancelQueries({ queryKey: autostartKey });
      qc.setQueryData(autostartKey, on);
    },
    onError: (e) => notify(String(e), "error"),
  });
  useEffect(warmWater, []);
  const [theme, setTheme] = useState(document.documentElement.dataset.theme ?? "light");
  useEffect(() => setTheme(document.documentElement.dataset.theme ?? "light"), [look]);
  return (
    <>
      <div className="pals">
        {PALETTES.map((p) => (
          <button
            key={p.id}
            className={`pal-card ${look.palette === p.id ? "is-on" : ""}`}
            onClick={(e) => {
              if (look.palette === p.id) return;
              nav.lake(e.clientX, e.clientY);
              setLook({ ...look, palette: p.id }, { x: e.clientX, y: e.clientY });
            }}
            aria-label={`换成${p.name}`}
          >
            <span className="pv" style={paletteVars(p.id, theme === "dark" ? "dark" : "light")}>
              <Leaf className="lv" />
              <b>今天想弄清什么？</b>
              <i className="in">
                问 Pith……<em>→</em>
              </i>
              <i className="bt">存进知识库</i>
            </span>
            <span className="nm">
              <b>{p.name}</b>
              <i className="ck" />
            </span>
          </button>
        ))}
      </div>
      <p className="set-h3">明暗</p>
      <div className="seg">
        {(
          [
            ["system", "跟随系统"],
            ["light", "亮"],
            ["dark", "暗"],
          ] as [ThemePref, string][]
        ).map(([t, n]) => (
          <button
            key={t}
            className={look.theme === t ? "is-on" : ""}
            onClick={(e) => {
              if (look.theme === t) return;
              nav.lake(e.clientX, e.clientY);
              setLook({ ...look, theme: t }, { x: e.clientX, y: e.clientY });
            }}
          >
            {n}
          </button>
        ))}
      </div>
      <div>
        <label className="cli-path">
          <Switch
            on={autostart.data ?? false}
            onChange={(on) => setAutostart.mutate(on)}
            disabled={autostart.data === undefined || setAutostart.isPending}
          />
          开机自启
        </label>
      </div>
    </>
  );
}

/** 知识库的检索：材料切成块，按词随时能找；按意思找要本机向量模型把每块算一遍（只算一次，之后种进来的随手补） */
function SearchIndex() {
  const ui = useUi();
  const q = useQuery({ queryKey: ["kbIndex"], queryFn: api.kbIndexStatus, refetchInterval: (x) => (x.state.data?.running ? 1000 : false) });
  const st = q.data;
  if (!st) return null;
  const pct = st.total ? Math.round((st.done / st.total) * 100) : 100;
  const start = async () => {
    try {
      await api.kbIndexStart();
      void q.refetch();
    } catch (e) {
      ui.notify(String(e), "error");
    }
  };
  return (
    <div className="kb-index">
      <div className="kb-index-row">
        <span className="num">
          {st.materials} 份 · {st.total.toLocaleString()} 块
        </span>
        {st.model ? (
          <span className="num" title={st.model}>
            语义 {st.done.toLocaleString()} / {st.total.toLocaleString()}
          </span>
        ) : (
          <span>仅按词</span>
        )}
      </div>
      {st.model && st.total > 0 && (
        <span className="prog-bar" aria-hidden="true">
          <i style={{ width: `${pct}%` }} className={st.running ? "is-run" : ""} />
        </span>
      )}
      {st.issue && <p className="mt-2 t-small text-muted-foreground">{st.issue}</p>}
      {st.error && !st.running && <p className="mt-2 t-small text-destructive">{st.error}</p>}
      {st.model && st.done < st.total && (
        <button className="pith-button pith-sweep mt-4" onClick={start} disabled={st.running}>
          {st.running ? "在建" : st.done === 0 ? "建索引" : "补齐"}
        </button>
      )}
    </div>
  );
}
