// 右侧浮出栏（2.0.0 第 13 期）：页边注那一栏的位置和宽度。上半是这段对话在跑的后台的活（印章、标题、到哪一步、停），
// 下半是这段用到的资料（按资料分组，点一条照页边注那样跳原文）。两块都没有就不出现。
// 放不下（窄窗口、整宽的技能页）或者有页边注开着时，收成输入框旁一个小圆点（有在跑的会呼吸），点开在圆点上面浮出，点别处、Esc、跳走了都收回。
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Square } from "lucide-react";
import { api, type ChatCite, type SourceGroup, type TaskView } from "@/shared/ipc";
import { Agent, CrewAvatar } from "@/shared/marks";
import { useNav } from "@/app/nav";
import { useRead } from "@/reader/useRead";
import { useNoteOpen } from "@/chat/Sidenote";
import { SIDE_GAP, finishedTasks, jumpOf, sideMode, taskPoll } from "@/chat/side";

/** answering：这一回正在答（可能正派出去，先问着）；wide：整宽的页（技能）；screen：.thread-screen；dock：输入框那一块（圆点放它旁边） */
export function SidePanel({ uid, answering, wide, screen, dock }: { uid: string; answering: boolean; wide: boolean; screen: HTMLElement | null; dock: HTMLElement | null }) {
  const nav = useNav();
  const qc = useQueryClient();
  const tasks = useQuery({ queryKey: ["chatTasks", uid], queryFn: () => api.chatTasks(uid), refetchInterval: (q) => taskPoll(q.state.data, answering) });
  const sources = useQuery({ queryKey: ["chatSources", uid], queryFn: () => api.chatSources(uid) });
  // 刚做完的（在跑 → 不在跑）：对话里多了一张任务卡、主角色可能接着开了一回，资料也多了
  const before = useRef<string[]>([]);
  useEffect(() => {
    const now = tasks.data;
    if (!now) return;
    const done = finishedTasks(before.current, now);
    before.current = now.filter((t) => t.status === "running").map((t) => t.uid);
    if (done.length === 0) return;
    void qc.invalidateQueries({ queryKey: ["chat", uid] });
    void qc.invalidateQueries({ queryKey: ["chatSources", uid] });
    void qc.invalidateQueries({ queryKey: ["chatContext", uid] });
    void qc.invalidateQueries({ queryKey: ["chats"] });
    void qc.invalidateQueries({ queryKey: ["usage"] });
  }, [tasks.data, uid, qc]);

  const room = useRoom(screen);
  const noteOpen = useNoteOpen();
  const [pop, setPop] = useState(false);
  const popRef = useRef<HTMLDivElement>(null);
  const dotRef = useRef<HTMLButtonElement>(null);
  const running = (tasks.data ?? []).filter((t) => t.status === "running");
  const groups = sources.data ?? [];
  const empty = running.length === 0 && groups.length === 0;
  const mode = sideMode(room.room, wide, noteOpen);
  // 点别处、Esc 收回；栏能放下了（窗口拉宽、页边注收了）也收回
  useEffect(() => {
    if (!pop) return;
    const down = (e: PointerEvent) => {
      const at = e.target as Node;
      if (!popRef.current?.contains(at) && !dotRef.current?.contains(at)) setPop(false);
    };
    const key = (e: KeyboardEvent) => e.key === "Escape" && setPop(false);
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

  const stop = async (task: string) => {
    try {
      await api.chatTaskStop(task);
    } catch (e) {
      nav.say(String(e));
    }
    void qc.invalidateQueries({ queryKey: ["chatTasks", uid] });
  };
  const body = (
    <SideBody
      running={running}
      groups={groups}
      onStop={(t) => void stop(t)}
      onJump={(c) => {
        setPop(false);
        jump(c);
      }}
    />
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
            <button ref={dotRef} className={`side-dot ${running.length ? "is-run" : ""} ${pop ? "is-open" : ""}`} aria-label="在干的和资料" aria-expanded={pop} onClick={() => setPop(!pop)}>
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

function SideBody({ running, groups, onStop, onJump }: { running: TaskView[]; groups: SourceGroup[]; onStop: (task: string) => void; onJump: (c: ChatCite) => void }) {
  const count = groups.reduce((n, g) => n + g.cites.length, 0);
  return (
    <>
      {running.length > 0 && (
        <section className="sp-sec">
          <p className="sp-h is-run">
            <Agent id="bg" className="pith-agent" />
            <span className="num">{running.length}</span>
          </p>
          <ul className="sp-tasks">
            {running.map((t) => (
              <li key={t.uid} className="sp-task">
                <CrewAvatar kind={t.kind} className="sp-av" />
                <span className="sp-t">
                  <b>{t.title}</b>
                  {t.step && <span className="sp-step">{t.step}</span>}
                </span>
                <button className="sp-stop" aria-label="停" onClick={() => onStop(t.uid)}>
                  <Square size={8} fill="currentColor" strokeWidth={0} />
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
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
      else if (j.kind === "kb") nav.openKb(j.kb, j.material, j.passage);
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
