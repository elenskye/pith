// 整理页面（1.2.0 第 5 期，decisions/0042）：engine-pdf 套件的 PageOrganizer（删页、转页、拖动排序、插入另一份 PDF）
// 和 OutlineEditor（改目录）。改完「存成新附件」：同一条文献下多一份「…（整理过）」，原文件和它上面的标注不动，
// 库里的标注跟着页复制过去（Rust 的 reader::copy）。
import { useEffect, useMemo, useReducer, useRef, useState } from "react";
import { getDocument, type PDFDocumentProxy } from "pdfjs-dist";
import { ArrowDown, ArrowLeft, ArrowRight, ArrowUp, FilePlus2, Plus, RotateCw, Trash2, X } from "lucide-react";
import { OutlineEditor, PageOrganizer, compactPlan, remapOutline, renderThumbnail, type EditorViewer, type OutlineItem, type Pick, type Plan } from "@elenskye/engine-pdf-web";
import { api, type PdfInfo } from "@/shared/ipc";
import { useUi } from "@/shared/ui";

type Source = { path: string; name: string; pdf: PDFDocumentProxy };
type Props = { viewer: EditorViewer; info: PdfInfo; onSave: (plan: Plan, sources: string[]) => Promise<boolean>; onCancel: () => void };

export function Organize({ viewer, info, onSave, onCancel }: Props) {
  const ui = useUi();
  const pdf = viewer.document!;
  const [, bump] = useReducer((n: number) => n + 1, 0);
  const org = useMemo(() => new PageOrganizer(pdf.numPages), [pdf]);
  const outline = useMemo(() => new OutlineEditor(info.outline), [info.outline]);
  const [sources, setSources] = useState<Source[]>([]);
  const [tab, setTab] = useState<"pages" | "outline">("pages");
  const [sel, setSel] = useState(0);
  const [drag, setDrag] = useState<{ from: number; over: number | null } | null>(null);
  const [busy, setBusy] = useState(false);
  const pages = org.pages;
  const changed = org.plan() !== undefined || outline.plan() !== undefined;

  // 关上时放掉插入的 PDF
  const srcRef = useRef(sources);
  srcRef.current = sources;
  useEffect(() => () => srcRef.current.forEach((s) => void s.pdf.loadingTask.destroy()), []);

  const act = (f: () => void) => {
    try {
      f();
      bump();
    } catch (e) {
      ui.notify(String((e as Error)?.message ?? e), "error");
    }
  };

  const insert = async () => {
    const path = await api.pickPdf("插入一份 PDF");
    if (!path) return;
    try {
      const bytes = new Uint8Array(await api.readerSourceRead(path));
      const doc = await getDocument({ data: bytes }).promise;
      const at = Math.min(sel + 1, pages.length);
      act(() => org.insert(doc.numPages, at));
      setSources((s) => [...s, { path, name: path.split("/").pop() ?? "PDF", pdf: doc }]);
      setSel(at);
    } catch (e) {
      const name = (e as Error)?.name;
      ui.notify(name === "PasswordException" ? "这份 PDF 有密码，插不进来" : `插不进来：${String((e as Error)?.message ?? e)}`, "error");
    }
  };

  const remove = (i: number) => {
    act(() => org.remove(i));
    setSel((s) => Math.max(0, Math.min(s > i ? s - 1 : s, pages.length - 2)));
  };

  // 原文件第 p 页 → 新文件里的第几页（第一份）；删掉了是 undefined
  const outputOf = (p: number) => {
    const at = org.pages.findIndex((x) => x.source === 0 && x.page === p);
    return at < 0 ? undefined : at + 1;
  };

  const save = async () => {
    const pagesPlan = org.plan();
    const edited = outline.plan();
    // 改过的目录：页码换成新文件的；没改过的由引擎跟着页序换
    const plan = compactPlan({ pages: pagesPlan, outline: edited && remapOutline(edited, outputOf) });
    setBusy(true);
    const ok = await onSave(plan, sources.map((s) => s.path));
    setBusy(false);
    if (!ok) bump();
  };

  // Esc：先放下拖着的，再关
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null;
      if (t?.closest("input, textarea")) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onCancel();
      } else if ((e.key === "Delete" || e.key === "Backspace") && tab === "pages" && pages.length > 1) {
        e.preventDefault();
        remove(sel);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  });

  const docOf = (p: Pick) => (p.source === 0 ? pdf : sources[p.source - 1]?.pdf);
  const caption = (p: Pick) => (p.source === 0 ? `原 ${viewer.label(p.page) ?? p.page}` : `${sources[p.source - 1]?.name ?? "插入的"} · ${p.page}`);

  return (
    <div className="rd-org" role="dialog" aria-label="整理页面">
      <header className="rd-org-bar">
        <h2>整理页面</h2>
        <div className="rd-org-tabs" role="tablist">
          <button role="tab" aria-selected={tab === "pages"} className={tab === "pages" ? "is-on" : ""} onClick={() => setTab("pages")}>
            页面 <span className="num">{pages.length}</span>
          </button>
          <button role="tab" aria-selected={tab === "outline"} className={tab === "outline" ? "is-on" : ""} onClick={() => setTab("outline")}>
            目录
          </button>
        </div>
        {tab === "pages" && (
          <div className="rd-org-tools">
            <button className="rd-btn" onClick={() => void insert()} title="在选中的页后面插入另一份 PDF">
              <FilePlus2 size={15} /> 插入 PDF…
            </button>
            <button className="rd-btn" onClick={() => act(() => org.rotate(sel, 90))} title="选中的页顺时针转 90°">
              <RotateCw size={15} />
            </button>
            <button className="rd-btn" onClick={() => remove(sel)} disabled={pages.length <= 1} title="删掉选中的页（Delete）">
              <Trash2 size={15} />
            </button>
          </div>
        )}
        <span className="flex-1" />
        <button className="pith-button pith-button--quiet" onClick={onCancel}>
          取消
        </button>
        <button className="pith-button" disabled={!changed || busy} onClick={() => void save()}>
          {busy ? "正在存…" : "存成新附件"}
        </button>
      </header>
      <p className="rd-org-note">
        存成同一条文献下的「整理过」一份，原来的 PDF 和它上面的标注不动；标注跟着页复制过去。
        {info.fields.length > 0 && " 这份有表单：调了页序或转了页，表单会变成页面上的字，不能再填。"}
      </p>
      {tab === "pages" ? (
        <div className="rd-org-grid">
          {pages.map((p, i) => (
            <div
              key={`${i}-${p.source}-${p.page}`}
              className={`rd-org-tile ${i === sel ? "is-on" : ""} ${drag?.over === i && drag.from !== i ? (drag.from < i ? "is-after" : "is-before") : ""}`}
              draggable
              onDragStart={(e) => {
                e.dataTransfer.effectAllowed = "move";
                e.dataTransfer.setData("text/plain", String(i));
                setDrag({ from: i, over: null });
                setSel(i);
              }}
              onDragOver={(e) => {
                if (!drag) return;
                e.preventDefault();
                if (drag.over !== i) setDrag({ ...drag, over: i });
              }}
              onDragEnd={() => setDrag(null)}
              onDrop={(e) => {
                e.preventDefault();
                if (drag && drag.from !== i) {
                  act(() => org.move(drag.from, i));
                  setSel(i);
                }
                setDrag(null);
              }}
              onClick={() => setSel(i)}
            >
              <Thumb doc={docOf(p)} pick={p} />
              <span className="rd-org-num num">{i + 1}</span>
              <span className="rd-org-cap">{caption(p)}</span>
              <div className="rd-org-acts">
                <button onClick={(e) => (e.stopPropagation(), act(() => org.rotate(i, 90)))} title="转 90°" aria-label="转 90°">
                  <RotateCw size={13} />
                </button>
                <button onClick={(e) => (e.stopPropagation(), remove(i))} disabled={pages.length <= 1} title="删掉这一页" aria-label="删掉这一页">
                  <X size={13} />
                </button>
              </div>
            </div>
          ))}
        </div>
      ) : (
        <OutlinePane editor={outline} pages={pages} outputOf={outputOf} selected={pages[sel]} pdf={pdf} onChange={bump} />
      )}
    </div>
  );
}

/** 一页的小图：看得见才画；转了的页换一张 canvas 重画 */
function Thumb({ doc, pick }: { doc: PDFDocumentProxy | undefined; pick: Pick }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const c = ref.current;
    if (!c || !doc) return;
    const io = new IntersectionObserver(
      ([e]) => {
        if (!e.isIntersecting) return;
        io.disconnect();
        void renderThumbnail(doc, { ...pick, source: 0 }, c, 180).catch(() => {});
      },
      { rootMargin: "300px" },
    );
    io.observe(c);
    return () => io.disconnect();
  }, [doc, pick.page, pick.rotate]); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <div className="rd-org-paper">
      <canvas key={pick.rotate} ref={ref} />
    </div>
  );
}

/** 改目录：改名、删、上下挪、往里缩、往外提；加一条指向选中的那一页 */
function OutlinePane({ editor, pages, outputOf, selected, pdf, onChange }: { editor: OutlineEditor; pages: readonly Pick[]; outputOf: (p: number) => number | undefined; selected: Pick | undefined; pdf: PDFDocumentProxy; onChange: () => void }) {
  const ui = useUi();
  const items = editor.items;
  const run = (f: () => void) => {
    try {
      f();
      onChange();
    } catch (e) {
      ui.notify(String((e as Error)?.message ?? e), "error");
    }
  };
  const add = async () => {
    if (!selected || selected.source !== 0) return;
    const top = (await pdf.getPage(selected.page)).view[3];
    run(() => editor.insert([], { title: `第 ${pages.indexOf(selected) + 1} 页`, target: { kind: "page", page: selected.page, y: top } }));
  };
  const rows: React.ReactNode[] = [];
  const walk = (list: OutlineItem[], parent: number[]) =>
    list.forEach((it, i) => {
      const path = [...parent, i];
      const out = it.target.kind === "page" ? outputOf(it.target.page) : undefined;
      rows.push(
        <li key={path.join(".") + it.title} style={{ paddingLeft: 12 + parent.length * 18 }}>
          <input
            defaultValue={it.title}
            className="selectable"
            aria-label="目录项的名字"
            onBlur={(e) => {
              const t = e.target.value.trim();
              if (t && t !== it.title) run(() => editor.rename(path, t));
              else e.target.value = it.title;
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") (e.target as HTMLInputElement).blur();
              if (e.key === "Escape") {
                (e.target as HTMLInputElement).value = it.title;
                (e.target as HTMLInputElement).blur();
              }
            }}
          />
          <i className="num">{it.target.kind !== "page" ? "" : out === undefined ? "页删了" : `第 ${out} 页`}</i>
          <span className="rd-org-oacts">
            <button title="往上" aria-label="往上" disabled={i === 0} onClick={() => run(() => editor.move(path, parent, i - 1))}>
              <ArrowUp size={13} />
            </button>
            <button title="往下" aria-label="往下" disabled={i === list.length - 1} onClick={() => run(() => editor.move(path, parent, i + 1))}>
              <ArrowDown size={13} />
            </button>
            <button title="往外提一层" aria-label="往外提一层" disabled={parent.length === 0} onClick={() => run(() => editor.move(path, parent.slice(0, -1), parent[parent.length - 1] + 1))}>
              <ArrowLeft size={13} />
            </button>
            <button title="放进上一条里" aria-label="放进上一条里" disabled={i === 0} onClick={() => run(() => editor.move(path, [...parent, i - 1], list[i - 1].children?.length ?? 0))}>
              <ArrowRight size={13} />
            </button>
            <button title="删掉这一条" aria-label="删掉这一条" onClick={() => run(() => editor.remove(path))}>
              <X size={13} />
            </button>
          </span>
        </li>,
      );
      if (it.children?.length) walk(it.children, path);
    });
  walk(items, []);
  return (
    <div className="rd-org-outline">
      {rows.length === 0 ? <p className="rd-empty">这份 PDF 没有目录。在「页面」里选一页，再点下面加一条。</p> : <ul>{rows}</ul>}
      <button className="rd-btn rd-org-add" disabled={!selected || selected.source !== 0} onClick={() => void add()} title={selected?.source === 0 ? "加一条指向选中的那一页" : "先在「页面」里选原文件的一页"}>
        <Plus size={14} /> 加一条：指向选中的那一页
      </button>
    </div>
  );
}
