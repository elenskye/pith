// 原文阅读器的 AI 侧栏（3.4.0 第 8 期）：读书页、PDF 阅读器右边整高一栏，只有对话；对话只在后端内存里（reader::ai）。
// 收起只是藏起来，对话留着；离开这份原文（宿主按原文换 key、卸下）就清掉。⌘J 开合、Esc 收起都在宿主（useReaderAiKeys）。
import { useEffect, useLayoutEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { X } from "lucide-react";
import { useNav } from "@/app/nav";
import { api, type MapAiView, type PassageAt, type ReaderAiSource, type ReaderAiSpot } from "@/shared/ipc";
import { Mark } from "@/shared/marks";
import { newId } from "@/tmap/xmind";
import { AsideInput, AsideLog, CLOSED, useAsidePoll } from "./AsideChat";
import { asideKey, asideOverlays, asideWidth, quoteOf, refTarget, typing } from "./refs";
import { composing } from "@/shared/ime";

type Session = { id: string; ready: Promise<string | null>; open: boolean };

function openSession(source: ReaderAiSource): Session {
  const id = newId();
  const session = { id, ready: api.readerAiOpen(id, source), open: true };
  void session.ready.catch(() => {});
  return session;
}

/** 开侧栏的按钮（图标用方案的 icons/ai） */
export function ReaderAiButton({ open, toggle, className }: { open: boolean; toggle(): void; className?: string }) {
  return <button type="button" className={`pith-iconbtn pith-ink ai-toggle ${className ?? ""}`} aria-label="AI" aria-expanded={open} title="AI（⌘J）" onClick={toggle}>
    <Mark path="icons/ai" />
  </button>;
}

/** ⌘J 开合（焦点在输入框里不认）；开着时 Esc 收起（开着别的浮层时不收） */
export function useReaderAiKeys(open: boolean, setOpen: (open: boolean | ((open: boolean) => boolean)) => void) {
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (event.defaultPrevented || composing(event)) return;
      if (event.repeat && event.key.toLowerCase() === "j") return;
      if ((event.metaKey || event.ctrlKey) && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "j") {
        if (typing(event.target)) return;
        event.preventDefault();
        setOpen((now) => !now);
        return;
      }
      if (open && event.key === "Escape" && !composing(event)) {
        if (document.querySelector(".pith-dialog, .pith-menu, .source-overlay:not([hidden])")) return;
        const target = event.target as Element | null;
        if (typing(target) && !target?.closest?.(".ai-side")) return;
        event.preventDefault();
        event.stopPropagation();
        setOpen(false);
      }
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [open, setOpen]);
}

/** 正文里选中的字（选在 scope 里的才算）：新选的换掉旧的，点别处不清（点进输入框也不清），发出去或点 × 才清 */
function useQuote(scope: HTMLElement | null) {
  const [quote, setQuote] = useState("");
  useEffect(() => {
    if (!scope) return;
    const change = () => {
      const selection = document.getSelection();
      if (!selection || selection.isCollapsed || !selection.rangeCount) return;
      if (!scope.contains(selection.getRangeAt(0).commonAncestorContainer)) return;
      const text = quoteOf(selection.toString());
      if (text) setQuote(text);
    };
    document.addEventListener("selectionchange", change);
    return () => document.removeEventListener("selectionchange", change);
  }, [scope]);
  return [quote, setQuote] as const;
}

/** 侧栏的宽：左边线拖，松手记下；窗口窄得放不下正文时浮在正文上 */
function useWidth() {
  const [width, setWidth] = useState(() => asideWidth(localStorage.getItem(asideKey), window.innerWidth));
  const [viewport, setViewport] = useState(window.innerWidth);
  useEffect(() => {
    const resize = () => {
      setViewport(window.innerWidth);
      setWidth((w) => asideWidth(w, window.innerWidth));
    };
    window.addEventListener("resize", resize);
    return () => window.removeEventListener("resize", resize);
  }, []);
  const [dragging, setDragging] = useState(false);
  const drag = (event: ReactPointerEvent<HTMLElement>) => {
    if (event.button !== 0) return;
    event.preventDefault();
    const handle = event.currentTarget;
    const pointerId = event.pointerId;
    try { handle.setPointerCapture(pointerId); } catch { /* 指针已经抬起 */ }
    const start = { x: event.clientX, w: width };
    let last = width;
    setDragging(true);
    const move = (e: PointerEvent) => {
      if (e.pointerId !== pointerId) return;
      last = asideWidth(start.w + start.x - e.clientX, window.innerWidth);
      setWidth(last);
    };
    const up = (e: PointerEvent) => {
      if (e.pointerId !== pointerId) return;
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
      handle.removeEventListener("lostpointercapture", up);
      setDragging(false);
      localStorage.setItem(asideKey, String(last));
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
    handle.addEventListener("lostpointercapture", up);
  };
  return { width, over: asideOverlays(viewport, width), drag, dragging };
}

/** 侧栏。source 换了宿主要换 key（离开这份原文就清掉）；open 是 false 时藏起来、对话留着。
 *  spot：发话时读到哪；scope：正文（选中的字只认这里面的）；jump：回答里的编号在这一份里时跳过去 */
export function ReaderAi({ source, open, close, spot, scope, jump }: {
  source: ReaderAiSource; open: boolean; close(): void; spot(): ReaderAiSpot; scope: HTMLElement | null; jump(id: number, at: PassageAt): void;
}) {
  const nav = useNav();
  const [session, setSession] = useState<Session>(() => openSession(source));
  const [view, setView] = useState<MapAiView>({ messages: [], live: null });
  const [running, setRunning] = useState(false);
  const [draft, setDraft] = useState("");
  const [quote, setQuote] = useQuote(scope);
  const follow = useRef(true);
  const sending = useRef(false);
  const input = useRef<HTMLTextAreaElement | null>(null);
  const { width, over, drag, dragging } = useWidth();

  // 离开这份原文（卸下）就清掉
  const current = useRef(session);
  current.current = session;
  useEffect(() => () => {
    const s = current.current;
    s.open = false;
    void api.readerAiClear(s.id).catch(() => {});
  }, []);

  // 打开时焦点进输入框
  useLayoutEffect(() => {
    if (open) input.current?.focus({ preventScroll: true });
  }, [open]);

  useAsidePoll({
    running,
    live: () => api.readerAiLive(session.id),
    alive: () => session.open,
    begin: () => setView,
    done: () => setRunning(false),
    deps: [session],
  });

  const send = async (text: string) => {
    if (running || sending.current) return;
    sending.current = true;
    const at = { ...spot(), selection: quote || null };
    try {
      let s = session;
      await s.ready;
      try {
        await api.readerAiSend(s.id, source, at, text);
      } catch (error) {
        // 这一间被关了（别处开了导图小窗）：换一间重来，旧的对话本来就没了
        if (String(error) !== CLOSED || !s.open) throw error;
        s.open = false;
        s = openSession(source);
        setSession(s);
        setView({ messages: [], live: null });
        await s.ready;
        await api.readerAiSend(s.id, source, at, text);
      }
      if (!s.open) return;
      setDraft("");
      setQuote("");
      follow.current = true;
      setRunning(true);
    } catch (error) {
      if (String(error) !== CLOSED) nav.say(String(error));
    } finally {
      sending.current = false;
    }
  };

  const openRef = async (id: number) => {
    try {
      const material = await session.ready.catch(() => null);
      const at = await api.kbPassageWhere(id);
      const where = refTarget(at, { material, text: source.text ?? null });
      if (!at || where === "missing") nav.say(`P${id} 不可用`);
      else if (where === "here") jump(id, at);
      else nav.openSource(at.material, id);
    } catch (error) { nav.say(String(error)); }
  };

  return <aside className={`ai-side pith-panel${over ? " is-over" : ""}`} hidden={!open} aria-label="AI" style={{ width }}>
    <i className={`ai-side-edge${dragging ? " is-on" : ""}`} aria-hidden="true" onPointerDown={drag} />
    <div className="ai-side-top">
      <button type="button" className="pith-iconbtn" aria-label="收起" onClick={close}><X /></button>
    </div>
    <AsideLog view={view} open={(id) => void openRef(id)} follow={follow} />
    <AsideInput draft={draft} setDraft={setDraft} running={running} inputRef={input}
      submit={() => { const text = draft.trim(); if (text) void send(text); }}
      stop={() => void api.readerAiStop(session.id)}>
      {quote && <p className="ai-quote" title={quote}><span>{quote}</span>
        <button type="button" aria-label="不带" onClick={() => setQuote("")}><X /></button></p>}
    </AsideInput>
  </aside>;
}
