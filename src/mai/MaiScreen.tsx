import { useLayoutEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { LoaderCircle, Minus, Plus, X } from "lucide-react";
import { api, type GraphKind } from "@/shared/ipc";
import { Mark } from "@/shared/marks";
import { useNav, type MaiRequest } from "@/app/nav";
import { latestOnly } from "@/source/refs";
import { EDGE_NAMES, KINDS, type MaiNode } from "./data";
import { openMapTitle } from "./openMap";
import { DEFAULT_FORCES } from "./sim";
import { DEFAULT_ADJUSTMENT, EMPTY_STATUS, GRAPH_QUERY, GRAPH_STALE_TIME, GraphView, type Adjustment, type GraphStatus } from "./GraphView";

const kinds = Object.entries(KINDS) as [GraphKind, (typeof KINDS)[GraphKind]][];
const chart = (i: number) => `var(--color-chart-${i})`;
const displaySliders = { textFade: "名字淡出", nodeSize: "点的大小", linkWidth: "线的粗细" } as const;
const forceSliders = { center: "向心力", repel: "排斥力", linkForce: "连线的力", linkDist: "连线的长度" } as const;

export function MaiScreen({ request }: { request?: MaiRequest }) {
  const nav = useNav();
  const client = useQueryClient();
  const query = useQuery({ queryKey: [...GRAPH_QUERY, "full"], queryFn: api.graphGet, staleTime: GRAPH_STALE_TIME });
  const [adj, setAdjustment] = useState(DEFAULT_ADJUSTMENT);
  const [state, setStatus] = useState(EMPTY_STATUS);
  const [panel, setPanel] = useState(() => innerWidth > 820);
  const [mapClicks] = useState(latestOnly);
  const [perf] = useState(() => {
    const params = new URLSearchParams(location.search);
    return import.meta.env.DEV && params.has("mock") && params.has("graph") && params.has("perf");
  });
  const canvas = useRef<HTMLCanvasElement>(null);
  const output = useRef<HTMLOutputElement>(null);
  const view = useRef<GraphView | null>(null);
  const groupId = useRef(0);

  useLayoutEffect(() => {
    const graph = new GraphView(canvas.current!, setStatus, setAdjustment, output.current);
    view.current = graph;
    return () => { graph.destroy(); view.current = null; };
  }, []);
  useLayoutEffect(() => { if (query.data) view.current?.setGraph(query.data, request); }, [query.data, request]);
  useLayoutEffect(() => mapClicks.cancel, [mapClicks, nav.screen]);

  const adjust = (patch: Partial<Adjustment>) => view.current?.setAdjustment({ ...adj, ...patch });
  const toggleKind = (kind: GraphKind) => adjust({ kinds: { ...adj.kinds, [kind]: !adj.kinds[kind] } });
  const slider = (key: keyof typeof displaySliders | keyof typeof forceSliders, label: string) => (
    <label className="mai-slider" key={key}>
      <span>{label}</span>
      <input className="pith-range" type="range" min={0} max={100} value={Math.round(adj[key] * 100)} onChange={(e) => adjust({ [key]: e.target.valueAsNumber / 100 })} />
    </label>
  );

  const open = async (n: MaiNode) => {
    if (n.kind === "source") {
      if (n.material) nav.openSource(n.material);
      else if (n.item != null) nav.openItem(n.item);
      return;
    }
    // 每点一次作废上一次还没回来的；离开脉页也作废
    const current = mapClicks.next();
    if (n.kind === "map") {
      try {
        await openMapTitle(n.key, current, api.mapsList, nav.openMap, api.studioOpenFile);
      } catch (error) {
        if (current()) nav.say(String(error));
      }
      return;
    }
    try {
      if (n.kind === "chat") {
        let uid = n.key === request?.focus ? request.uid : undefined;
        if (n.key.startsWith("chat:")) uid = n.key.slice(5);
        const tail = /^Chats\/Pith\/.* (\w{6})\.md$/.exec(n.key)?.[1];
        if (!uid && tail) {
          const chats = await client.fetchQuery({ queryKey: ["chats"], queryFn: api.chatList });
          if (!current()) return;
          uid = chats.find((c) => c.uid.endsWith(tail))?.uid;
        }
        if (uid) { nav.openChat({ kind: "chat", uid }); return; }
      }
      if (n.kind === "report") await api.reportsOpenLatest(n.key);
      else if (n.kind === "deck") await api.decksOpenLatest(n.key);
      else await api.studioOpenFile(n.key);
    } catch (error) {
      if (current()) nav.say(String(error));
    }
  };

  return (
    <div className="mai-stage no-swipe">
      <canvas className="mai-canvas" ref={canvas} tabIndex={0} aria-label="脉" />
      {!state.ready && (
        <div className="mai-status" role="status">
          {query.isError && !query.data
            ? <button className="pith-button pith-button--quiet" onClick={() => void query.refetch()}>重试</button>
            : <LoaderCircle className="mai-loading" size={18} aria-label="加载脉" />}
        </div>
      )}

      <button type="button" className="mai-panel-toggle pith-iconbtn pith-ink" aria-label="开合调节栏" aria-expanded={panel} onClick={() => setPanel(!panel)}>
        <Mark path="icons/side" />
      </button>
      {panel && (
        <aside className="mai-panel pith-panel" aria-label="调节">
          <h2 className="pith-panel-h">调节</h2>
          <section className="pith-panel-grp">
            <h3 className="pith-panel-grp-h">筛选</h3>
            <input className="mai-input" type="search" value={adj.search} placeholder="搜" aria-label="按名字筛选" onChange={(e) => adjust({ search: e.target.value })} />
            <div className="mai-kinds">
              {kinds.map(([id, kind]) => (
                <label className="mai-check" key={id}>
                  <input className="pith-check" type="checkbox" checked={adj.kinds[id]} onChange={() => toggleKind(id)} />
                  <i className="mai-dot" style={{ backgroundColor: chart(kind.color) }} />
                  {kind.name}
                </label>
              ))}
            </div>
            <label className="mai-check">
              <input className="pith-check" type="checkbox" checked={adj.orphans} onChange={(e) => adjust({ orphans: e.target.checked })} />
              孤点
            </label>
          </section>
          <section className="pith-panel-grp">
            <h3 className="pith-panel-grp-h">分组</h3>
            <label className="mai-check">
              <input className="pith-check" type="checkbox" checked={adj.byKind} onChange={(e) => adjust({ byKind: e.target.checked })} />
              按种类上色
            </label>
            {!!adj.groups.length && (
              <ul className="mai-groups">
                {adj.groups.map((group) => (
                  <li key={group.id}>
                    <button className="mai-swatch" aria-label="换颜色" style={{ backgroundColor: chart(group.color) }} onClick={() => adjust({
                      groups: adj.groups.map((g) => g.id === group.id ? { ...g, color: g.color % 6 + 1 } : g),
                    })} />
                    <input className="mai-input" placeholder="关键词" aria-label="分组的搜索词" value={group.query} onChange={(e) => adjust({
                      groups: adj.groups.map((g) => g.id === group.id ? { ...g, query: e.target.value } : g),
                    })} />
                    <button className="mai-x" aria-label="删掉这个分组" onClick={() => adjust({ groups: adj.groups.filter((g) => g.id !== group.id) })}><X aria-hidden="true" /></button>
                  </li>
                ))}
              </ul>
            )}
            <button className="pith-button pith-button--quiet pith-button--s" disabled={adj.groups.length >= 6} onClick={() => adjust({
              groups: [...adj.groups, { id: groupId.current++, query: "", color: adj.groups.length % 6 + 1 }],
            })}>新分组</button>
          </section>
          <section className="pith-panel-grp">
            <h3 className="pith-panel-grp-h">显示</h3>
            <label className="mai-check">
              <input className="pith-check" type="checkbox" checked={adj.arrows} onChange={(e) => adjust({ arrows: e.target.checked })} />
              箭头
            </label>
            <label className="mai-check">
              <input className="pith-check" type="checkbox" checked={adj.names} onChange={(e) => adjust({ names: e.target.checked })} />
              名字
            </label>
            {Object.entries(displaySliders).map(([k, label]) => (adj.names || k !== "textFade") && slider(k as keyof typeof displaySliders, label))}
          </section>
          <section className="pith-panel-grp">
            <h3 className="pith-panel-grp-h">力</h3>
            {Object.entries(forceSliders).map(([k, label]) => slider(k as keyof typeof forceSliders, label))}
            <button className="pith-button pith-button--quiet pith-button--s" onClick={() => {
              const { center, repel, linkForce, linkDist } = DEFAULT_FORCES;
              adjust({ center, repel, linkForce, linkDist });
            }}>恢复默认</button>
          </section>
        </aside>
      )}

      {state.selected && <MaiCard state={state} view={view.current!} open={open} />}

      {state.ready && (
        <footer className="mai-foot">
          <div className="mai-info">
            <span className="mai-count num">{state.nodes} 个点，{state.edges} 根线</span>
            {state.light && (
              <span className="mai-lit">
                <span>点亮 · {state.light}</span>
                <button aria-label="熄掉" onClick={() => view.current?.clearLight()}><X aria-hidden="true" /></button>
              </span>
            )}
            {adj.byKind && (
              <div className="mai-legend">
                {kinds.map(([id, kind]) => (
                  <button className={adj.kinds[id] ? "" : "is-off"} key={id} aria-pressed={adj.kinds[id]} onClick={() => toggleKind(id)}>
                    <i className="mai-dot" style={{ backgroundColor: chart(kind.color) }} />{kind.name}
                  </button>
                ))}
              </div>
            )}
          </div>
          <div className="mai-actions">
            <button className="pith-button pith-button--quiet pith-button--s" aria-pressed={state.replaying} onClick={() => view.current?.play()}>
              {state.replaying && <LoaderCircle className="st-spin" aria-hidden="true" />}重放
            </button>
            <button className="pith-button pith-button--quiet pith-button--s" onClick={() => view.current?.fit()}>看全</button>
            <button className="pith-button pith-button--quiet pith-button--s mai-square" aria-label="缩小" onClick={() => view.current?.zoom(1 / 1.3)}><Minus aria-hidden="true" /></button>
            <button className="pith-button pith-button--quiet pith-button--s mai-square" aria-label="放大" onClick={() => view.current?.zoom(1.3)}><Plus aria-hidden="true" /></button>
          </div>
        </footer>
      )}
      {perf && <output className="mai-perf num" ref={output} aria-live="off" />}
    </div>
  );
}

function MaiCard({ state, view, open }: { state: GraphStatus; view: GraphView; open: (node: MaiNode) => Promise<void> }) {
  const n = state.selected!;
  const kind = KINDS[n.kind];
  const neighbors = state.neighbors;
  const canOpen = n.kind === "note" || n.kind === "chat" || n.kind === "map" || n.kind === "report" || n.kind === "deck" || (n.kind === "source" && (n.material || n.item != null));
  return (
    <section className="mai-card" aria-label={n.title}>
      <div className="mai-card-head">
        <i className="mai-dot" style={{ backgroundColor: chart(kind.color) }} />
        {kind.name}
        <button className="mai-x" aria-label="关掉" onClick={() => view.select(null)}><X aria-hidden="true" /></button>
      </div>
      <h3>{canOpen ? <button onClick={() => void open(n)}>{n.title}</button> : n.title}</h3>
      <p className="mai-meta num">编辑 {n.edits} 次 · 被引 {n.cited} 次 · 连着 {neighbors.length} 个点</p>
      {neighbors.length ? (
        <ul className="mai-links">
          {neighbors.map(({ node, edge }) => (
            <li key={node.key}><button className="mai-jump pith-row" onClick={() => view.select(node)}>
              <span>{node.title}</span><i>{EDGE_NAMES[edge.kind]}</i>
            </button></li>
          ))}
        </ul>
      ) : <p className="mai-meta">孤点</p>}
      <div className="mai-card-actions">
        <button className="pith-button pith-button--s" onClick={() => view.lightSelected()}>点亮</button>
        <button className="pith-button pith-button--quiet pith-button--s" aria-pressed={state.local} onClick={() => view.toggleLocal()}>{state.local ? "回到全图" : "局部脉"}</button>
      </div>
      {state.local && (
        <label className="mai-depth">
          层数
          <input className="pith-range" type="range" min={1} max={3} step={1} value={state.depth} onChange={(e) => view.setDepth(e.target.valueAsNumber)} />
          <b className="num">{state.depth}</b>
        </label>
      )}
    </section>
  );
}
