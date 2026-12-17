// 设置（R1）：左边是常驻的枝桠（每次进设置长一遍），七页；有几段的页在标题下面一排切换（3.4.1 由十四页并成七页）。
// 页、段的名字和顺序见 nav 的 SET_PAGES；段的 id 就是以前的页 id，nav.openSettings("keys") 照样落到对的那一段。
import { useEffect, useRef, useState } from "react";
import { Leaf } from "@/shared/marks";
import { useMutation, useQuery } from "@tanstack/react-query";
import { api } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { PALETTES, paletteVars, useLook, type ThemePref } from "@/shared/theme";
import { useNav, SET_PAGES, setPageOf, type SetSection } from "@/app/nav";
import { branch, labelDelay } from "@/app/branch";
import { NotesLogSection, SettingsPage } from "@/settings/SettingsPage";
import { LibrarySettings } from "@/settings/LibrarySettings";
import { ApiSettings } from "@/settings/ApiSettings";
import { PresetSettings } from "@/settings/PresetSettings";
import { UsageSettings } from "@/settings/UsageSettings";
import { Handbook } from "@/settings/Handbook";
import { Skills } from "@/settings/Skills";
import { LocalModels } from "@/settings/LocalModels";
import { CliSettings } from "@/settings/CliSettings";
import { EngineToolsPage } from "@/settings/EngineToolsPage";
import { PithToolsPage } from "@/settings/PithToolsPage";
import { warmWater } from "@/app/water";

/** 宽版的几段（图、表宽） */
const WIDE: SetSection[] = ["agent", "skills", "engine-tools", "pith-tools"];

/** 每一页上次停在哪一段（点枝桠回到那一段；只记这次打开，不存盘） */
const lastPart = new Map<string, SetSection>();

const STEP = 46;
const NODES = [{ kind: "g" as const, y: 36 }, ...SET_PAGES.map((_, i) => ({ kind: "i" as const, y: 92 + i * STEP }))];
// 主枝跟着页数长：长到最后一根小枝的根（节点下 20）再往下 20（和对话历史一样），页多了枝就长（以前写死 470，第十页挂在枝外面）
const TRUNK = NODES[NODES.length - 1].y + 40;
const NAV_H = TRUNK + 30;

export function SettingsScreen({ onRestored }: { onRestored: () => void }) {
  const nav = useNav();
  const part = nav.setSection;
  const page = setPageOf(part);
  const on = SET_PAGES.indexOf(page);
  const { paths, dots } = branch(10, TRUNK, NODES.map((n, k) => ({ ...n, on: k - 1 === on })), { lead: 0.1, step: 0.06 });
  lastPart.set(page.name, part);
  // 换一页、换一段都从头看
  const main = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (main.current) main.current.scrollTop = 0;
  }, [part]);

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
        {SET_PAGES.map((p, i) => (
          <button
            key={p.name}
            className={`br-st pith-row ${p === page ? "is-on" : ""}`}
            style={{ top: 92 + i * STEP - 11 + 20, "--d": `${labelDelay(i + 1, 0.1, 0.06)}s` } as React.CSSProperties}
            onClick={() => nav.openSettings(lastPart.get(p.name) ?? p.parts[0][0])}
          >
            {p.name}
          </button>
        ))}
      </nav>
      <div className="set-main" ref={main}>
        <div className={`inner ${WIDE.includes(part) ? "is-wide" : ""}`} key={page.name}>
          <p className="set-k">设置</p>
          <h2 className={`set-h2 set-h2-page ${page.parts.length > 1 ? "has-seg" : ""}`}>{page.name}</h2>
          {page.parts.length > 1 && (
            <div className="seg set-seg" role="tablist" aria-label={page.name}>
              {page.parts.map(([id, name]) => (
                <button key={id} role="tab" aria-selected={id === part} className={id === part ? "is-on" : ""} onClick={() => id !== part && nav.openSettings(id)}>
                  {name}
                </button>
              ))}
            </div>
          )}
          <div className="set-part" key={part} role={page.parts.length > 1 ? "tabpanel" : undefined}>
            <Part part={part} onRestored={onRestored} />
          </div>
        </div>
      </div>
    </div>
  );
}

/** 一段的内容 */
function Part({ part, onRestored }: { part: SetSection; onRestored: () => void }) {
  const nav = useNav();
  switch (part) {
    case "agent":
      return <Handbook />;
    case "skills":
      return <Skills />;
    case "keys":
      return <ApiSettings />;
    case "presets":
      return <PresetSettings />;
    case "usage":
      return <UsageSettings />;
    case "pith-tools":
      return <PithToolsPage />;
    case "engine-tools":
      return <EngineToolsPage />;
    case "cli":
      return <CliSettings />;
    case "import":
      return <LibrarySettings onDone={() => nav.go("lib")} />;
    case "word":
      return (
        <section className="set-block">
          <SettingsPage section="word" onRestored={onRestored} />
        </section>
      );
    case "data":
      return (
        <>
          <section className="set-block">
            <SettingsPage section="general" onRestored={onRestored} />
          </section>
          <section className="set-block">
            <h3 className="set-block-title">备份与导出</h3>
            <SettingsPage section="backup" onRestored={onRestored} />
          </section>
          <NotesLogSection />
        </>
      );
    case "kb":
      return (
        <>
          <KbIndex />
          <LocalModels />
        </>
      );
    case "look":
      return <Appearance />;
  }
}

// ---------- 外观 ----------

function Appearance() {
  const nav = useNav();
  const [look, setLook] = useLook();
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
    </>
  );
}

/** 检索的两个索引，一行一个（3.4.1 并成一列 .st-rows）：原文（词索引、向量进度，能建、补齐）；
 *  Studio（`search.db`，⌘K 和 Studio 的搜索用，能重建） */
function KbIndex() {
  const ui = useUi();
  const q = useQuery({ queryKey: ["kbIndex"], queryFn: api.kbIndexStatus, refetchInterval: (x) => (x.state.data?.running ? 1000 : false) });
  const rebuild = useMutation({ mutationFn: api.searchRebuild });
  const st = q.data;
  const pct = st?.total ? Math.round((st.done / st.total) * 100) : 100;
  const start = async () => {
    try {
      await api.kbIndexStart();
      void q.refetch();
    } catch (e) {
      ui.notify(String(e), "error");
    }
  };
  return (
    <div className="st kb-index">
      <div className="st-rows">
        {st && (
          <div className="st-row">
            <span className="st-k">原文索引</span>
            <span className="st-v">
              <span className="num">
                {st.materials} 份 · {st.total.toLocaleString()} 块
              </span>
              <small className="num" title={st.model ?? undefined}>
                {st.model ? `语义 ${st.done.toLocaleString()} / ${st.total.toLocaleString()}` : "仅按词"}
              </small>
              {st.model && st.total > 0 && (
                <span className="prog-bar" aria-hidden="true">
                  <i style={{ width: `${pct}%` }} className={st.running ? "is-run" : ""} />
                </span>
              )}
            </span>
            <span className="st-act">
              {st.model && st.done < st.total && (
                <button className="pith-link" onClick={start} disabled={st.running}>
                  {st.running ? "在建" : st.done === 0 ? "建索引" : "补齐"}
                </button>
              )}
            </span>
          </div>
        )}
        <div className="st-row">
          <span className="st-k">Studio 索引</span>
          <span className="st-v num">{rebuild.data !== undefined ? `${rebuild.data} 条` : ""}</span>
          <span className="st-act">
            <button className="pith-link" onClick={() => rebuild.mutate()} disabled={rebuild.isPending}>
              {rebuild.isPending ? "在重建" : "重建"}
            </button>
          </span>
        </div>
      </div>
      {st?.error && !st.running && <p className="st-err selectable">{st.error}</p>}
      {rebuild.error && <p className="st-err">{String(rebuild.error)}</p>}
    </div>
  );
}
