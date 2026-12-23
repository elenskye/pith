// 右侧的 Markdown 阅读器：读 Studio 里的笔记、别家的对话摘要、技能。只有待办和问卷能勾、能写答案（FormView），别的只读。
// 不挡左边：脉照样能点，点了换一篇（nav.openNote 每次从头开一叠）；面板里点双链接着读下一篇，左上角回上一篇，滚到哪也记着。
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { keepPreviousData, useQuery, useQueryClient } from "@tanstack/react-query";
import { listen } from "@tauri-apps/api/event";
import { ArrowLeft, CornerDownRight, LoaderCircle, X } from "lucide-react";
import { useNav } from "@/app/nav";
import { KINDS } from "@/mai/data";
import { api, type NoteDoc, type NoteLink } from "@/shared/ipc";
import { localDate } from "@/shared/format";
import { latestOnly } from "@/source/refs";
import { FormProgress, FormView, LostWords } from "./FormView";
import { NoteBody, type BodyActions } from "./NoteBody";
import { dropTitle, findQuote, letters, parse, type Doc } from "./parse";
import { useFill } from "./useFill";
import { useOpenStudio } from "./useOpenStudio";
import "temml/dist/Temml-Local.css";
import "@/styles/note.css";

type Temml = typeof import("temml").default;
type Stop = { target: string; quote?: string; top?: number; n: number };
const NAMES = { note: KINDS.note.name, chat: KINDS.chat.name, skill: "技能", file: "文件", todo: "待办", survey: "问卷" };
const LEVELS = ["低", "中", "高"];
/** `note_read` 的「找不到」（note_read.rs） */
const GONE = "找不到文件。";

export default function NotePanel({ request, hidden, covered, onClose }: {
  request: { target: string; quote?: string; n: number };
  hidden: boolean;
  /** 上面盖着原文面板 */
  covered: boolean;
  onClose: () => void;
}) {
  const nav = useNav();
  const qc = useQueryClient();
  const openStudio = useOpenStudio();
  const [from, setFrom] = useState(request.n);
  const [stack, setStack] = useState<Stop[]>([{ target: request.target, quote: request.quote, n: 0 }]);
  if (from !== request.n) {
    setFrom(request.n);
    setStack([{ target: request.target, quote: request.quote, n: stack[stack.length - 1].n + 1 }]);
  }
  const cur = stack[stack.length - 1];
  const scroller = useRef<HTMLDivElement>(null);
  const [clicks] = useState(latestOnly);
  useEffect(() => clicks.cancel, [clicks]);
  useEffect(() => clicks.cancel(), [cur.n, clicks]);

  // 开着的时候改了名（claim 变了文件名跟着变）：旧路径没了，照编号再找
  const ids = useRef(new Map<string, string>());
  const query = useQuery({
    queryKey: ["noteDoc", cur.target],
    queryFn: async () => {
      const id = ids.current.get(cur.target);
      const doc = await api.noteRead(cur.target).catch(async (e) => {
        const doc = id && String(e) === GONE ? await api.noteRead(id) : null;
        // 能填的不照编号换：访达里复制的编号一样，找到的不一定是它（在 Pith 里改名的，旧路径本来就读得到）
        if (doc && doc.kind !== "form") return doc;
        throw e;
      });
      if (doc.id && (doc.kind === "note" || doc.kind === "form")) ids.current.set(cur.target, doc.id);
      return doc;
    },
    placeholderData: keepPreviousData,
    gcTime: 0,
  });
  useEffect(() => {
    const off = listen("studio-changed", () => void qc.invalidateQueries({ queryKey: ["noteDoc"] }));
    return () => void off.then((f) => f()).catch(() => {});
  }, [qc]);

  // 打不开：说一声，退回上一篇（没有就关上）。开着时文件没了：直接关上；别的读错（正写到一半）留着旧的
  const failed = query.isError ? String(query.error) : null;
  const had = query.isRefetchError;
  useEffect(() => {
    if (!failed || (had && failed !== GONE)) return;
    if (!had) {
      nav.say(failed);
      if (stack.length > 1) return setStack((s) => s.slice(0, -1));
    }
    onClose();
  }, [failed, had]); // eslint-disable-line react-hooks/exhaustive-deps

  const data = query.data;
  const doc = useMemo(() => data && parsed(data.body), [data?.body]); // eslint-disable-line react-hooks/exhaustive-deps
  const shown = useMemo(() => doc && data && { ...doc, root: dropTitle(doc.root, data.title) }, [doc, data?.title]); // eslint-disable-line react-hooks/exhaustive-deps
  const { filling, lost } = useFill(data);
  const [turn, setTurn] = useState({ n: cur.n, page: 0 });
  const page = turn.n === cur.n ? turn.page : 0;
  const temml = useTemml(!!doc?.tex);
  const waiting = !!doc?.tex && temml === undefined;
  const ready = !!shown && !waiting && !query.isPlaceholderData;

  // 落点：回来的停在原处，带着一句话来的滚到那一段，别的从头。重读时不动
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!ready || !el) return;
    el.focus({ preventScroll: true });
    unmark(el);
    el.scrollTop = cur.top ?? 0;
    if (cur.top !== undefined || !cur.quote) return;
    const blocks = [...el.querySelectorAll<HTMLElement>("[data-block]")];
    const at = findQuote(blocks.map((b) => b.textContent ?? ""), cur.quote);
    if (at >= 0) mark(el, blocks[at]);
  }, [ready, cur.n]); // eslint-disable-line react-hooks/exhaustive-deps

  const go = useCallback((target: string, quote?: string) => {
    const top = scroller.current?.scrollTop ?? 0;
    setStack((s) => [...s.slice(0, -1), { ...s[s.length - 1], top }, { target, quote, n: s[s.length - 1].n + 1 }]);
  }, []);
  const back = () => setStack((s) => s.slice(0, -1).map((x, i, all) => (i === all.length - 1 ? { ...x, n: cur.n + 1 } : x)));
  const follow = (link: NoteLink, heading?: string) => void openStudio(link, clicks.next(), (path) => go(path, heading));
  const actions: BodyActions = {
    path: data?.path ?? "",
    links: data?.links ?? {},
    onLink: follow,
    onNote: go,
    onUrl: (url) => void api.openUrl(url).catch((e) => nav.say(String(e))),
    onPassage: async (id) => {
      const mine = clicks.next();
      const at = await api.kbPassageWhere(id).catch(() => null);
      if (!mine()) return;
      if (at) nav.openSource(at.material, at.passage);
      else nav.say(`P${id} 不可用`);
    },
    onJump: (to) => {
      const el = scroller.current;
      if (!el) return;
      const all = <T extends HTMLElement>(q: string) => [...el.querySelectorAll<T>(q)];
      const found = "note" in to ? all("[data-fn]").find((x) => x.dataset.fn === to.note)
        : "ref" in to ? all("[data-fnref]").find((x) => x.dataset.fnref === to.ref)?.closest<HTMLElement>("[data-block]")
          : all("[data-level]").find((x) => letters(x.textContent ?? "") === letters(unescaped(to.heading)));
      if (found) mark(el, found);
    },
  };

  return (
    <aside className="note-panel no-swipe" hidden={hidden} inert={covered} aria-label={data?.title ?? "阅读"}>
      <header className="note-bar">
        {stack.length > 1 && <button className="source-icon" onClick={back} aria-label="上一篇"><ArrowLeft /></button>}
        {data && (
          <span className="note-kind" data-kind={data.kind}>
            <i />{NAMES[data.form?.kind ?? (data.kind === "form" ? "note" : data.kind)]}
          </span>
        )}
        <button className="source-icon" onClick={onClose} aria-label="关上"><X /></button>
      </header>
      <div className="note-scroll selectable" ref={scroller} tabIndex={-1}>
        {data && shown && !waiting ? (
          // 换了一篇、新的还没到：旧的留着看，点不了也填不了
          <article className="note-page" inert={query.isPlaceholderData}>
            <Head doc={data} onOpen={follow}>{filling && <FormProgress form={filling.form} />}</Head>
            <div className="note-body">{filling
              ? <FormView key={cur.n} filling={filling} page={page} go={(to) => setTurn({ n: cur.n, page: to })} md={(text) => <Piece text={text} temml={temml ?? null} {...actions} />} />
              : <NoteBody doc={shown} temml={temml ?? null} {...actions} />}</div>
            <LostWords lost={lost} />
          </article>
        ) : (
          <LoaderCircle className="source-loading st-spin" role="status" aria-label="加载" />
        )}
      </div>
    </aside>
  );
}

/** 待办、问卷里的一小段 */
function Piece({ text, ...rest }: { text: string; temml: Temml | null } & BodyActions) {
  const doc = useMemo(() => parsed(text), [text]);
  return <NoteBody doc={doc} figures {...rest} />;
}

function Head({ doc, onOpen, children }: { doc: NoteDoc; onOpen: (link: NoteLink) => void; children?: ReactNode }) {
  const nav = useNav();
  const level = LEVELS.indexOf(doc.confidence ?? "") + 1;
  const date = doc.updated ?? doc.created;
  const day = date && localDate(date);
  const relations = [["已被取代", doc.superseded_by], ["取代了", doc.supersedes]] as const;
  return (
    <header className="note-head">
      <h1>{doc.title}</h1>
      {(doc.client || day || doc.confidence || doc.as_of) && (
        <p className="note-meta num">
          {doc.client && <span title={doc.model ?? undefined}>{doc.client}</span>}
          {day && <span>{day}</span>}
          {doc.as_of && doc.as_of !== day && <span>截至 {doc.as_of}</span>}
          {doc.confidence && (
            <span className="note-sure" title="置信度">
              {level > 0 && <i data-level={level} aria-hidden="true"><b /><b /><b /></i>}
              {doc.confidence}
            </span>
          )}
        </p>
      )}
      {relations.map(([name, ids]) => ids?.map((id) => {
        const link = doc.links[id];
        return (
          <p key={name + id} className="note-rel" data-old={name === "已被取代" || undefined}>
            <CornerDownRight aria-hidden="true" />
            <span>{name}</span>
            {link ? <button className="note-link is-wiki" onClick={() => onOpen(link)}>{link.title}</button> : <span className="note-dead">{id}</span>}
          </p>
        );
      }))}
      {shotOf(doc.lab) !== null && (
        <p className="note-rel">
          <CornerDownRight aria-hidden="true" />
          <span>快照</span>
          {doc.shot ? <button className="note-link is-wiki" onClick={() => nav.openLab(shotOf(doc.lab)!, doc.id ?? doc.path)}>{doc.shot.title}</button> : <span className="note-dead">实验</span>}
        </p>
      )}
      {children}
    </header>
  );
}

/** 快照笔记头部 `lab` 里的实验编号（lab/snap.rs） */
const shotOf = (lab: unknown) => (typeof lab === "object" && lab !== null && "id" in lab && typeof lab.id === "string" ? lab.id : null);

/** 解析出错不挡着读：整份照原样显示 */
function parsed(body: string): Doc {
  try {
    return parse(body);
  } catch (e) {
    console.error("Markdown 没解析成", e);
    return { root: { type: "root", children: [{ type: "code", value: body }] }, links: new Map(), notes: [], tex: false };
  }
}

/** 公式库：正文里有公式才载入。undefined 是还没好，null 是载不进来 */
function useTemml(wanted: boolean): Temml | null | undefined {
  const [temml, setTemml] = useState<Temml | null>();
  useEffect(() => {
    if (!wanted || temml) return;
    let on = true;
    import("temml").then((m) => on && setTemml(() => m.default), () => on && setTemml(null));
    return () => void (on = false);
  }, [wanted, temml]);
  return temml;
}

const unescaped = (s: string) => {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
};

function unmark(root: HTMLElement) {
  for (const x of root.querySelectorAll("[data-focus]")) x.removeAttribute("data-focus");
}

/** 这一块亮一下；没整个露出来才滚过去 */
function mark(root: HTMLElement, el: HTMLElement) {
  unmark(root);
  void el.offsetWidth;
  el.setAttribute("data-focus", "");
  const box = root.getBoundingClientRect();
  const at = el.getBoundingClientRect();
  if (at.top < box.top || at.bottom > box.bottom) root.scrollTop += at.top - box.top - Math.max(0, (box.height - at.height) / 3);
}
