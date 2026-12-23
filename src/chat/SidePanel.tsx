// 右侧浮出栏（2.0.0 第 13 期）：页边注那一栏的位置和宽度。放这段用到的资料（按资料分组，前面是正文里的号（整段对话连着编，2.0.3），
// 点一条照页边注那样跳原文），上面放对话的局部脉。两块都空时收起。
// 放不下（窄窗口、整宽的技能页）或者有页边注开着时，收成输入框旁一个小圆点，点开在圆点上面浮出，点别处、Esc、跳走了都收回。
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useQuery } from "@tanstack/react-query";
import { api, type ChatCite, type SourceGroup } from "@/shared/ipc";
import { Agent } from "@/shared/marks";
import { useNav } from "@/app/nav";
import { useRead } from "@/reader/useRead";
import { useNoteOpen } from "@/chat/Sidenote";
import { SIDE_GAP, jumpOf, sideMode } from "@/chat/side";
import { GRAPH_QUERY, GRAPH_STALE_TIME } from "@/mai/GraphView";
import { LocalMai } from "@/mai/LocalMai";
import { composing } from "@/shared/ime";

/** wide：整宽的页（技能）；screen：.thread-screen；dock：输入框那一块（圆点放它旁边） */
export function SidePanel({ uid, wide, screen, dock }: { uid: string; wide: boolean; screen: HTMLElement | null; dock: HTMLElement | null }) {
  const sources = useQuery({ queryKey: ["chatSources", uid], queryFn: () => api.chatSources(uid) });
  const local = useQuery({ queryKey: [...GRAPH_QUERY, "local", uid], queryFn: () => api.graphLocal(uid), staleTime: GRAPH_STALE_TIME });

  const room = useRoom(screen);
  const noteOpen = useNoteOpen();
  const [pop, setPop] = useState(false);
  const popRef = useRef<HTMLDivElement>(null);
  const dotRef = useRef<HTMLButtonElement>(null);
  const groups = sources.data ?? [];
  const graph = local.data;
  const hasMai = graph && (graph.lit.length > 0 || graph.nodes.some((n) => n.key !== graph.center));
  const empty = groups.length === 0 && !hasMai;
  const mode = sideMode(room.room, wide, noteOpen);
  // 点别处、Esc 收回；栏能放下了（窗口拉宽、页边注收了）也收回
  useEffect(() => {
    if (!pop) return;
    const down = (e: PointerEvent) => {
      const at = e.target as Node;
      if (!popRef.current?.contains(at) && !dotRef.current?.contains(at)) setPop(false);
    };
    const key = (e: KeyboardEvent) => e.key === "Escape" && !composing(e) && setPop(false);
    document.addEventListener("pointerdown", down, true);
    document.addEventListener("keydown", key);
    return () => {
      document.removeEventListener("pointerdown", down, true);
      document.removeEventListener("keydown", key);
    };
  }, [pop]);
  useEffect(() => {
    if (mode === "panel" || empty) setPop(false);
  }, [mode, empty]);
  const jump = useJump();
  if (empty) return null;

  const body = (
    <>
      {hasMai && <LocalMai graph={graph} uid={uid} />}
      <SideBody
        groups={groups}
        onJump={(c) => {
          setPop(false);
          jump(c);
        }}
      />
    </>
  );
  // 栏里滚不动的时候把滚轮交给正文（栏是浮在正文上的，不然鼠标在右边时正文滚不动）
  const wheel = (e: React.WheelEvent<HTMLElement>) => {
    const el = e.currentTarget;
    if (el.scrollHeight <= el.clientHeight) screen?.querySelector(".thread")?.scrollBy({ top: e.deltaY });
  };
  return (
    <>
      {room.fits && !wide && (
        <aside className={`side-panel ${mode === "panel" ? "" : "is-away"}`} style={{ left: room.left }} onWheel={wheel} inert={mode !== "panel"}>
          {body}
        </aside>
      )}
      {mode === "dot" &&
        dock &&
        createPortal(
          <>
            <button ref={dotRef} className={`side-dot ${pop ? "is-open" : ""}`} aria-label={groups.length ? (hasMai ? "脉和资料" : "资料") : "脉"} aria-expanded={pop} onClick={() => setPop(!pop)}>
              <i />
            </button>
            {pop && (
              <div ref={popRef} className="side-pop">
                {body}
              </div>
            )}
          </>,
          dock,
        )}
    </>
  );
}

function SideBody({ groups, onJump }: { groups: SourceGroup[]; onJump: (c: ChatCite) => void }) {
  const count = groups.reduce((n, g) => n + g.cites.length, 0);
  return (
    <>
      {groups.length > 0 && (
        <section className="sp-sec">
          <p className="sp-h">
            <Agent id="cite" className="pith-agent" />
            <span className="num">{count}</span>
          </p>
          {groups.map((g) => (
            <div key={g.source} className="sp-src">
              <b>{g.source}</b>
              <ul>
                {g.cites.map((c, i) => (
                  <li key={i}>
                    <button disabled={!jumpOf(c)} onClick={() => onJump(c)}>
                      {c.n > 0 && <b className="pith-ref">{c.n}</b>}
                      {c.loc && <span className="num">{c.loc}</span>}
                      <q>{c.text}</q>
                    </button>
                  </li>
                ))}
              </ul>
            </div>
          ))}
        </section>
      )}
    </>
  );
}

/** 资料点了：照页边注的几个去处挑最直接的那个 */
function useJump() {
  const nav = useNav();
  const { read, readFile } = useRead();
  return useCallback(
    (c: ChatCite) => {
      const j = jumpOf(c);
      if (!j) return;
      if (j.kind === "read") read(j.attachment, j.page, j.passage);
      else if (j.kind === "file") readFile(j.file, j.page, j.passage);
      else if (j.kind === "source") nav.openSource(j.material, j.passage);
      else if (j.kind === "url") void api.openUrl(j.url).catch((e) => nav.say(String(e)));
      else nav.openItem(j.item);
    },
    [nav, read, readFile],
  );
}

/** 正文右边还剩多宽（到窗口右边），栏从哪儿起（正文右边再隔 32，和页边注一样） */
function useRoom(screen: HTMLElement | null) {
  const [room, setRoom] = useState({ room: 0, left: 0, fits: false });
  useLayoutEffect(() => {
    if (!screen) return;
    const measure = () => {
      const art = screen.querySelector<HTMLElement>(".thread .art");
      if (!art) return;
      const s = screen.getBoundingClientRect();
      const a = art.getBoundingClientRect();
      const r = Math.round(s.right - a.right);
      const left = Math.round(a.right - s.left + SIDE_GAP);
      setRoom((o) => (o.room === r && o.left === left ? o : { room: r, left, fits: sideMode(r, false, false) === "panel" }));
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(screen);
    const art = screen.querySelector(".thread .art");
    if (art) ro.observe(art);
    return () => ro.disconnect();
  }, [screen]);
  return room;
}
