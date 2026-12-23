import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { X } from "lucide-react";
import { api, type MapHit, type MapSource } from "@/shared/ipc";
import { Mark } from "@/shared/marks";
import { Modal } from "@/shared/ui";
import type { MapEditor } from "./editor";
import { truncateLabel } from "@/shared/format";
import type { Point } from "./xmind";
import { composing as picking } from "@/shared/ime";

export type AttachedSource = { key: string; title: string; number: number };

export function SourceChips({ books, className, pressed, toggle }: {
  books: AttachedSource[]; className: string; pressed(key: string): boolean; toggle(key: string): void;
}) {
  return <div className={`tm-source-chips ${className}`}>
    {books.map(({ key, title, number }) => <button key={key} type="button"
      className={`pith-tag is-col${pressed(key) ? " is-on" : ""}`} aria-label={title} aria-pressed={pressed(key)} onClick={() => toggle(key)}>
      <b className="m-n" aria-hidden="true">{number}</b><span aria-hidden="true">{truncateLabel(title, 12)}</span>
    </button>)}
  </div>;
}

export function HangSources({ books, candidates, loading, failed, apply, close }: {
  books: AttachedSource[]; candidates: MapSource[]; loading: boolean; failed: boolean;
  apply(sources: string[]): Promise<boolean>; close(): void;
}) {
  const [chosen, setChosen] = useState(() => books.map(({ key }) => key));
  const [query, setQuery] = useState("");
  const [saving, setSaving] = useState(false);

  const original = books.map(({ key }) => key);
  const available = [...candidates, ...books.filter(({ key }) => !candidates.some((source) => source.key === key))
    .map(({ key, title }): MapSource => ({ key, title, group: key.startsWith("item:") ? "library" : "sources" }))];
  const matching = available.filter(({ title }) => title.toLowerCase().includes(query.trim().toLowerCase()));
  const dismiss = () => { if (!saving) close(); };

  return <Modal title="挂原文" width="tm-hang-dialog" onClose={dismiss}>
    <input className="pith-field" autoFocus value={query} placeholder="找一本" aria-label="找一本"
      onChange={(event) => setQuery(event.currentTarget.value)} />
    <div className="tm-hang-books">
      {([["library", "文献库"], ["sources", "Sources/"]] as const).map(([group, label]) => {
        const rows = matching.filter((book) => book.group === group);
        return !!rows.length && <section key={group} aria-label={label}>
          <h3 className="x-group">{label}</h3>
          <div className="pith-picklist">
            {rows.map(({ key, title }) => <button key={key} type="button" className={chosen.includes(key) ? "is-on" : ""}
              aria-pressed={chosen.includes(key)} disabled={saving} onClick={() => setChosen((list) => list.includes(key)
                ? list.filter((source) => source !== key) : [...list, key])}>{title}</button>)}
          </div>
        </section>;
      })}
      {!loading && (failed || !matching.length) && <p role="status">{failed ? "读取失败" : "没找到"}</p>}
    </div>
    <div className="pith-dialog-acts">
      <button type="button" className="pith-button pith-sweep" disabled={saving || loading} onClick={async () => {
        setSaving(true);
        try {
          const ordered = [...original.filter((key) => chosen.includes(key)), ...chosen.filter((key) => !original.includes(key))];
          if (await apply(ordered)) close();
        } finally { setSaving(false); }
      }}>{chosen.length ? `挂上 ${chosen.length} 本` : "不挂"}</button>
    </div>
  </Modal>;
}

/** 在挂的几本里按意思 + 按词找（本机，不调模型）：主题右键「搜原文…」和 AI 小窗的「搜原文」页共用 */
export function usePassageSearch(map: MapEditor, query: { text: string; immediate: boolean }, composing: boolean, excluded: string[]) {
  const [hits, setHits] = useState<MapHit[]>([]);
  const [pending, setPending] = useState(false);
  const [status, setStatus] = useState("");
  const [expanded, setExpanded] = useState<string[]>([]);
  const sources = map.sources;

  useEffect(() => {
    const scope = sources.filter((source) => !excluded.includes(source));
    const text = query.text.trim();
    setStatus("");
    if (composing || !scope.length || !text) {
      setPending(false);
      if (!composing) setHits([]);
      return;
    }
    let stale = false;
    const signal = map.editSignal;
    setPending(true);
    const timer = window.setTimeout(() => {
      if (signal.aborted) return;
      void api.mapSourceSearch(scope, text).then((found) => {
        if (stale || signal.aborted) return;
        setHits(found);
        setExpanded([]);
        if (!found.length) setStatus("没找到");
      }).catch(() => {
        if (stale || signal.aborted) return;
        setHits([]);
        setStatus("搜索失败");
      }).finally(() => { if (!stale && !signal.aborted) setPending(false); });
    }, query.immediate ? 0 : 300);
    return () => { stale = true; window.clearTimeout(timer); };
  }, [query, composing, sources, excluded, map]);

  const toggle = (passage: string) => setExpanded((list) => list.includes(passage)
    ? list.filter((item) => item !== passage) : [...list, passage]);
  return { hits, pending, status, expanded, toggle };
}

/** 一列段落：第几本、书名和出处、「拉进来」，原文点开看全 */
export function PassageHits({ books, found, busy, pull }: {
  books: AttachedSource[]; found: ReturnType<typeof usePassageSearch>; busy: boolean; pull(hit: MapHit): void;
}) {
  const { hits, pending, status, expanded, toggle } = found;
  return <ul className="m-find-hits" aria-busy={pending || undefined}>
    {status && <li className="m-find-status" role="status">{status}</li>}
    {hits.map((hit) => {
      const book = books.find(({ key }) => key === hit.source);
      if (!book) return null;
      const open = expanded.includes(hit.passage);
      return <li key={hit.passage}>
        <div className="m-find-h">
          <b className="m-n" aria-hidden="true">{book.number}</b>
          <span>{book.title}{hit.at && ` · ${hit.at}`}</span>
          <button type="button" className="pith-link" disabled={pending || busy} onClick={() => pull(hit)}>拉进来</button>
        </div>
        <button type="button" className="m-find-quote" aria-expanded={open} onClick={() => toggle(hit.passage)}><q>{hit.text}</q></button>
      </li>;
    })}
  </ul>;
}

export function FindPassages({ map, title, at, books, pull, close }: {
  map: MapEditor; title: string; at: Point; books: AttachedSource[]; pull(hit: MapHit): void; close(): void;
}) {
  const panel = useRef<HTMLDivElement>(null);
  const closeRef = useRef(close);
  closeRef.current = close;
  const [query, setQuery] = useState({ text: title, immediate: true });
  const [composing, setComposing] = useState(false);
  const [excluded, setExcluded] = useState<string[]>([]);
  const found = usePassageSearch(map, query, composing, excluded);

  useLayoutEffect(() => {
    const box = panel.current!;
    const stage = box.parentElement!;
    const position = () => {
      const margin = parseFloat(getComputedStyle(box).getPropertyValue("--tm-menu-inset"));
      const width = stage.clientWidth, height = stage.clientHeight;
      box.style.left = `${Math.max(margin, Math.min(at.x, width - box.offsetWidth - margin))}px`;
      box.style.setProperty("--tm-find-top", `${Math.max(margin, Math.min(at.y, height - box.offsetHeight - margin))}px`);
    };
    position();
    const observer = new ResizeObserver(position);
    observer.observe(box);
    observer.observe(stage);
    return () => observer.disconnect();
  }, [at]);

  useEffect(() => {
    const outside = (event: PointerEvent) => {
      if (event.target instanceof Node && !panel.current?.contains(event.target)) closeRef.current();
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || picking(event)) return;
      event.preventDefault();
      event.stopPropagation();
      closeRef.current();
    };
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("keydown", escape, true);
    return () => {
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("keydown", escape, true);
    };
  }, []);

  return <div ref={panel} className="m-find" role="dialog" aria-label="搜原文">
    <form className="m-find-top" onSubmit={(event) => {
      event.preventDefault();
      if (!composing) setQuery({ text: query.text, immediate: true });
    }}>
      <label className="pith-search">
        <Mark path="icons/search" />
        <input autoFocus value={query.text} aria-label="搜原文" placeholder="搜原文" onFocus={(event) => event.currentTarget.select()}
          onCompositionStart={() => setComposing(true)} onCompositionEnd={() => setComposing(false)}
          onChange={(event) => setQuery({ text: event.currentTarget.value, immediate: false })} />
      </label>
      <button type="button" className="pith-iconbtn m-find-close" aria-label="关上" onClick={close}><X size={16} /></button>
    </form>
    <SourceChips books={books} className="m-find-scope" pressed={(key) => !excluded.includes(key)}
      toggle={(key) => setExcluded((list) => list.includes(key) ? list.filter((source) => source !== key) : [...list, key])} />
    <PassageHits books={books} found={found} busy={composing} pull={pull} />
  </div>;
}
