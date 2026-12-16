// 导图页的 AI 小窗（3.4.0 第 6 期）：「搜原文」（本机，不调模型）和「对话」两页，浮在画布上，拖页签栏挪、拖边角缩放；
// 对话只在内存里（后端 maps::ai），小窗关了、换图、换画布就清掉。AI 改了图，导图页安静换成新版，整回算撤销栈里的一步。
// 初始化面板（种类、挂原文、范围）也在这里。
import { Fragment, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import { Pin, PinOff, Plus, X } from "lucide-react";
import { useNav } from "@/app/nav";
import { Block } from "@/chat/MarkdownView";
import { paragraphsOf } from "@/chat/markdown";
import { Status } from "@/chat/Status";
import { api, type ChatStep, type MapAiKind, type MapAiSaid, type MapAiView, type MapAiWrites, type MapHit } from "@/shared/ipc";
import { Mark } from "@/shared/marks";
import { boxKey, clampBox, numberRefs, pullTarget, resizeBox, savedBox, type Box } from "./ai";
import type { MapEditor, TopicSelection } from "./editor";
import type { MapSave } from "./save";
import { chipLabel } from "./ops";
import { newId } from "./xmind";
import { PassageHits, SourceChips, usePassageSearch, type AttachedSource } from "./MapSources";

export type AiTab = "find" | "chat";
export type AiRequest = { init: { kind: MapAiKind; scope: string } };
/** 导图页交给小窗的：存盘、AI 写了图以后换新版（`useMapDocument`） */
export type AiDocs = { settleForAi(editor: MapEditor, name: string, sheetId: string): Promise<number | undefined> };
type AiSession = { id: string; ready: Promise<null>; open: boolean };
const CLOSED = "MAP_AI_SESSION_CLOSED";

const REVIEW = "点评这张图";
const KINDS: MapAiKind[] = ["读书笔记", "课程和学科大纲", "历史时间线", "国家和制度剖析"];
const ENDING: Partial<Record<NonNullable<MapAiSaid["ending"]>, string>> = { stopped: "停了", budget: "月上限", refusal: "拒答", truncated: "截断", error: "出错", limit: "轮数上限", looping: "打转" };
const EDGES = ["n", "s", "e", "w", "se"] as const;

const STEP_LABEL: Record<string, string> = { think: "思考", read: "读取", lib: "查看", search: "检索", web: "联网", save: "改图", compute: "计算" };
const stepLabel = (step: ChatStep) => step.text === "导图 · 退回对话" ? "退回对话" : STEP_LABEL[step.agent] ?? step.text;

function writesOf(view: MapAiView): MapAiWrites[] {
  const writes = view.messages.flatMap((said) => said.writes ? [said.writes] : []);
  if (view.live) writes.push(view.live.writes);
  return writes;
}

/** 一条回答：原文编号能点开原文面板（网页编号只显示） */
function Answer({ text }: { text: string }) {
  const nav = useNav();
  const { text: shown, refs } = numberRefs(text);
  const open = async (n: number) => {
    const id = Number(refs[n - 1]?.slice(1));
    if (!id) return;
    try {
      const at = await api.kbPassageWhere(id);
      if (at) nav.openSource(at.material, id);
    } catch (error) { nav.say(String(error)); }
  };
  return <>{paragraphsOf(shown).map((p, i) => <Block key={i} text={p} open={null} onRef={(n) => void open(n)} className="pith-p" />)}</>;
}

function Said({ said }: { said: MapAiSaid }) {
  if (said.who === "you") return <p className="m-ai-you selectable">{said.text}</p>;
  const end = said.ending && ENDING[said.ending];
  return <div className="m-ai-said selectable">
    {!!said.steps?.length && <Status steps={said.steps} label={stepLabel} />}
    {said.text && <Answer text={said.text} />}
    {(end || said.note) && <p className="m-ai-note" role="status" title={said.note}>{end ?? "提示"}</p>}
  </div>;
}

function FindPage({ map, books, selection, openHang }: { map: MapEditor; books: AttachedSource[]; selection: TopicSelection[]; openHang(): void }) {
  const [query, setQuery] = useState({ text: "", immediate: true });
  const [composing, setComposing] = useState(false);
  const [excluded, setExcluded] = useState<string[]>([]);
  const found = usePassageSearch(map, query, composing, excluded);
  if (!books.length) return <div className="m-ai-bare">
    <button type="button" className="pith-tag-add is-btn" aria-label="挂原文" onClick={openHang}><Plus /></button>
  </div>;
  const pull = (hit: MapHit) => map.pullPassage(pullTarget(selection, map.tree.root.uid, (uid) => map.isSummary(uid)), hit);
  return <div className="m-ai-page">
    <form className="m-find-top" onSubmit={(event) => {
      event.preventDefault();
      if (!composing) setQuery({ text: query.text, immediate: true });
    }}>
      <label className="pith-search">
        <Mark path="icons/search" />
        <input autoFocus value={query.text} aria-label="搜原文" placeholder="搜原文"
          onCompositionStart={() => setComposing(true)} onCompositionEnd={() => setComposing(false)}
          onChange={(event) => setQuery({ text: event.currentTarget.value, immediate: false })} />
      </label>
    </form>
    {books.length > 1 && <SourceChips books={books} className="m-find-scope" pressed={(key) => !excluded.includes(key)}
      toggle={(key) => setExcluded((list) => list.includes(key) ? list.filter((source) => source !== key) : [...list, key])} />}
    <PassageHits books={books} found={found} busy={composing} pull={pull} />
  </div>;
}

function ChatPage({ map, name, sheetId, session, save, docs, request, consumed, say }: {
  map: MapEditor; name: string; sheetId: string; session: AiSession; save: MapSave;
  docs: AiDocs; request: AiRequest | null; consumed(): void; say(message: string): void;
}) {
  const [view, setView] = useState<MapAiView>({ messages: [], live: null });
  const [running, setRunning] = useState(false);
  const [draft, setDraft] = useState("");
  const log = useRef<HTMLDivElement>(null);
  const follow = useRef(true);
  const sending = useRef(false);

  const send = async (text: string | null, init?: AiRequest["init"]) => {
    if (running || sending.current) {
      if (init) say("还在回答上一句。");
      return;
    }
    sending.current = true;
    try {
      await session.ready;
      if (!session.open) return;
      // 存盘回来以后先核对小窗和编辑器仍是原来的。
      const sheet = await docs.settleForAi(map, name, sheetId);
      if (sheet === undefined || !session.open) return;
      await api.mapAiSend(session.id, name, sheet, sheetId, text, init);
      if (!session.open) return;
      if (text) setDraft("");
      follow.current = true;
      setRunning(true);
    } catch (error) {
      if (session.open && String(error) !== CLOSED) say(String(error));
    } finally {
      sending.current = false;
    }
  };

  const handled = useRef<AiRequest | null>(null);
  useEffect(() => {
    if (!request || handled.current === request) return;
    handled.current = request;
    consumed();
    void send(null, request.init);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [request]);

  useEffect(() => {
    if (!running) return;
    let stop = false;
    let timer = 0;
    const tick = async () => {
      try {
        const next = await api.mapAiLive(session.id);
        if (stop || !session.open) return;
        setView(next);
        save.receiveAiWrites(writesOf(next));
        const writes = next.live?.writes.stamps.length ?? 0;
        if (writes > seen || !next.live) void save.check();
        seen = writes;
        if (!next.live) {
          setRunning(false);
          return;
        }
      } catch (error) {
        if (stop || !session.open) return;
        if (String(error) === CLOSED) {
          setRunning(false);
          return;
        }
      }
      timer = window.setTimeout(() => void tick(), 300);
    };
    let seen = 0;
    void tick();
    return () => { stop = true; window.clearTimeout(timer); };
  }, [running, session, save]);

  useLayoutEffect(() => {
    const box = log.current;
    if (box && follow.current && box.clientHeight) box.scrollTop = box.scrollHeight;
  });

  const submit = () => {
    const text = draft.trim();
    if (text) void send(text);
  };
  const key = (event: ReactKeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key !== "Enter" || event.shiftKey || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
    event.preventDefault();
    submit();
  };
  return <div className="m-ai-page">
    <div ref={log} className="m-ai-log" aria-live="polite" onScroll={(event) => {
      const box = event.currentTarget;
      if (box.clientHeight) follow.current = box.scrollHeight - box.clientHeight - box.scrollTop <= 1;
    }}>
      {view.messages.map((said, i) => <Fragment key={i}><Said said={said} /></Fragment>)}
      {view.live && <div className="m-ai-said">
        <Status steps={view.live.steps} live label={stepLabel} />
        {view.live.text && <Answer text={view.live.text} />}
      </div>}
    </div>
    <form className="m-ai-input" onSubmit={(event) => { event.preventDefault(); submit(); }}>
      <textarea className="pith-field" rows={2} value={draft} aria-label="说点什么" placeholder="说点什么"
        onChange={(event) => setDraft(event.currentTarget.value)} onKeyDown={key} />
      <div className="m-ai-acts">
        <button type="button" className="pith-button pith-button--quiet pith-button--s" disabled={running} onClick={() => void send(REVIEW)}>点评</button>
        {running
          ? <button type="button" className="pith-button pith-button--s" onClick={() => void api.mapAiStop(session.id)}>停止</button>
          : <button type="submit" className="pith-button pith-button--s" disabled={!draft.trim()}>发送</button>}
      </div>
    </form>
  </div>;
}

export function MapAi({ map, name, sheetId, books, selection, canvas, save, docs, tab, setTab, pinned, setPinned, close, openHang, request, consumed, say }: {
  map: MapEditor; name: string; sheetId: string; books: AttachedSource[]; selection: TopicSelection[];
  canvas: HTMLElement | null; save: MapSave; docs: AiDocs; tab: AiTab; setTab(tab: AiTab): void; pinned: boolean; setPinned(pinned: boolean): void;
  close(): void; openHang(): void; request: AiRequest | null; consumed(): void; say(message: string): void;
}) {
  const panel = useRef<HTMLElement>(null);
  const [session, setSession] = useState<AiSession | null>(null);
  const [box, setBox] = useState<Box | null>(null);
  const closeRef = useRef(close);
  closeRef.current = close;

  // 位置和大小：记在 localStorage，舞台变了挪回舞台里
  useLayoutEffect(() => {
    const stage = panel.current?.parentElement;
    if (!stage) return;
    const inset = parseFloat(getComputedStyle(stage).getPropertyValue("--tm-edge-inset"));
    setBox(savedBox(localStorage.getItem(boxKey), stage.clientWidth, stage.clientHeight, inset));
    const observer = new ResizeObserver(() => setBox((now) => now && clampBox(now, stage.clientWidth, stage.clientHeight)));
    observer.observe(stage);
    return () => observer.disconnect();
  }, []);

  // 对话只在内存里：小窗关了（换图、换画布时也重开一个）就清掉
  useLayoutEffect(() => {
    const id = newId();
    const current = { id, ready: api.mapAiOpen(id, name, sheetId), open: true };
    void current.ready.catch(() => {});
    let closing: Promise<MapAiWrites[]> | undefined;
    const read = () => closing ?? api.mapAiLive(id).then(writesOf).catch(() => closing ?? []);
    save.readAiWrites = read;
    setSession(current);
    return () => {
      current.open = false;
      closing = api.mapAiClear(id).catch(() => []);
      void closing.then((writes) => {
        save.receiveAiWrites(writes);
        if (save.readAiWrites === read) save.readAiWrites = undefined;
        if (writes.length) void save.check();
      });
    };
  }, [map, name, sheetId, save]);

  // 不固定：点画布空白处（不是拖）、按 Esc 收起
  useEffect(() => {
    if (pinned) return;
    let down: { x: number; y: number } | null = null;
    const pointerDown = (event: PointerEvent) => {
      const target = event.target as Element;
      down = event.button === 0 && !target.closest("[data-tm-topic], [data-tm-boundary], [data-tm-relationship], [data-tm-fold], .smm-richtext-node-edit-wrap, .tm-note")
        ? { x: event.clientX, y: event.clientY } : null;
    };
    const pointerUp = (event: PointerEvent) => {
      if (down && Math.hypot(event.clientX - down.x, event.clientY - down.y) < 4) closeRef.current();
      down = null;
    };
    // 画布拿着焦点时编辑器自己吃掉 Esc（取消选中），这里在捕获阶段先看一眼；正在改字、开着菜单和别的小窗时不收
    const escape = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.key !== "Escape" || event.isComposing || event.keyCode === 229) return;
      if (document.querySelector(".tm-menu, .tm-field, .pith-dialog, .m-find, .m-init")) return;
      if ((event.target as Element | null)?.closest?.(".smm-richtext-node-edit-wrap")) return;
      event.preventDefault();
      event.stopPropagation();
      closeRef.current();
    };
    canvas?.addEventListener("pointerdown", pointerDown);
    canvas?.addEventListener("pointerup", pointerUp);
    window.addEventListener("keydown", escape, true);
    return () => {
      canvas?.removeEventListener("pointerdown", pointerDown);
      canvas?.removeEventListener("pointerup", pointerUp);
      window.removeEventListener("keydown", escape, true);
    };
  }, [pinned, canvas]);

  /** 拖页签栏挪、拖边角缩放：松手时记下 */
  const drag = (event: ReactPointerEvent<HTMLElement>, edges: string | null) => {
    const stage = panel.current?.parentElement;
    if (event.button !== 0 || !box || !stage) return;
    if (!edges && (event.target as Element).closest("button, input, textarea")) return;
    event.preventDefault();
    const handle = event.currentTarget;
    handle.setPointerCapture(event.pointerId);
    const start = { x: event.clientX, y: event.clientY, box };
    let last = box;
    const move = (e: PointerEvent) => {
      const dx = e.clientX - start.x, dy = e.clientY - start.y;
      last = edges ? resizeBox(start.box, edges, dx, dy, stage.clientWidth, stage.clientHeight)
        : clampBox({ ...start.box, x: start.box.x + dx, y: start.box.y + dy }, stage.clientWidth, stage.clientHeight);
      setBox(last);
    };
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
      localStorage.setItem(boxKey, JSON.stringify(last));
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
  };

  return <section ref={panel} className="m-ai pith-panel" role="dialog" aria-label="AI"
    style={box ? { left: box.x, top: box.y, width: box.w, height: box.h } : { visibility: "hidden" }}>
    <header className="m-ai-bar" onPointerDown={(event) => drag(event, null)}>
      <div className="pith-seg pith-seg--s" role="tablist" aria-label="AI">
        {(["find", "chat"] as const).map((key) => <button key={key} type="button" role="tab" aria-selected={tab === key}
          className={tab === key ? "is-on" : ""} onClick={() => setTab(key)}>{key === "find" ? "搜原文" : "对话"}</button>)}
      </div>
      <button type="button" className={`pith-iconbtn m-ai-icon${pinned ? " is-on" : ""}`} aria-label="固定在屏幕上" aria-pressed={pinned}
        onClick={() => setPinned(!pinned)}>{pinned ? <Pin /> : <PinOff />}</button>
      <button type="button" className="pith-iconbtn m-ai-icon" aria-label="关上" onClick={close}><X /></button>
    </header>
    <div hidden={tab !== "find"} className="m-ai-body">
      <FindPage map={map} books={books} selection={selection} openHang={openHang} />
    </div>
    <div hidden={tab !== "chat"} className="m-ai-body">
      {session && <ChatPage key={session.id} map={map} name={name} sheetId={sheetId} session={session} save={save} docs={docs} request={request} consumed={consumed} say={say} />}
    </div>
    {EDGES.map((edge) => <i key={edge} className={`m-ai-edge is-${edge}`} aria-hidden="true" onPointerDown={(event) => drag(event, edge)} />)}
  </section>;
}

/** 初始化面板：种类四选一、挂的原文（「+」挂）、范围、开始 */
export function MapInit({ books, openHang, start, close }: {
  books: AttachedSource[]; openHang(): void; start(init: AiRequest["init"]): void; close(): void;
}) {
  const [kind, setKind] = useState<MapAiKind>(KINDS[0]);
  const [scope, setScope] = useState("");
  const closeRef = useRef(close);
  closeRef.current = close;
  useEffect(() => {
    const escape = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.key !== "Escape" || event.isComposing || event.keyCode === 229 || document.querySelector(".pith-dialog")) return;
      event.preventDefault();
      event.stopPropagation();
      closeRef.current();
    };
    window.addEventListener("keydown", escape, true);
    return () => window.removeEventListener("keydown", escape, true);
  }, []);
  return <section className="m-init pith-panel" role="dialog" aria-label="初始化导图">
    <button type="button" className="pith-iconbtn m-ai-icon m-init-x" aria-label="关上" onClick={close}><X /></button>
    <div className="pith-seg pith-seg--s m-init-kinds" role="radiogroup" aria-label="种类">
      {KINDS.map((item) => <button key={item} type="button" role="radio" aria-checked={kind === item}
        className={kind === item ? "is-on" : ""} onClick={() => setKind(item)}>{item}</button>)}
    </div>
    <div className="m-init-books">
      <div className="tm-source-chips">
        {books.map(({ key, title, number }) => <span key={key} className="pith-tag is-col is-on" title={title}>
          <b className="m-n">{number}</b><span>{chipLabel(title)}</span>
        </span>)}
      </div>
      <button type="button" className="pith-tag-add is-btn" aria-label="挂原文" onClick={openHang}><Plus /></button>
    </div>
    <input className="pith-field" value={scope} aria-label="范围" placeholder="范围" onChange={(event) => setScope(event.currentTarget.value)}
      onKeyDown={(event) => {
        if (event.key === "Enter" && !event.nativeEvent.isComposing && event.nativeEvent.keyCode !== 229) start({ kind, scope });
      }} />
    <button type="button" className="pith-button pith-sweep m-init-go" onClick={() => start({ kind, scope })}>开始</button>
  </section>;
}
