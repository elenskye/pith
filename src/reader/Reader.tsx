// 阅读器（1.2.0 第 4 期，decisions/0042）：engine-pdf 的 Web 套件（EditorViewer 看 PDF，AppMarks 画库里的标注）。
// - 标注留在库里（Zotero 的格式），PDF 原文件不动；七种：高亮、下划线、删除线、便签、文本框、手绘、形状。
//   工具画完交回草稿 → 存进库 → 列表刷新 → 交回给 AppMarks 画。PDF 文件自带的标注由 PDF.js 自己画，只在列表里出现（只读）。
// - 查找走 engine-pdf 的 find（Rust 里：简繁、连字、断词、扫描页都能找）；目录、缩略图只看（点了跳页）。
// - 引用点开（passage）：跳到那一页、亮出那一段（引擎的 spotlight，框是 kb_passage_marks 在那一页上找出来的）。
// - 「导出带标注的 PDF」：库里的标注加进一份副本，存到你选的地方，再用「预览」打开。
import { useCallback, useEffect, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  ArrowLeft,
  ChevronLeft,
  ChevronRight,
  Circle,
  Ellipsis,
  Highlighter,
  Minus,
  MousePointer2,
  MoveUpRight,
  PanelLeft,
  PanelRight,
  PenLine,
  Plus,
  Search,
  Slash,
  Square,
  StickyNote,
  Strikethrough,
  Type,
  Underline,
  X,
} from "lucide-react";
import { AppMarks, EditorViewer, readOutline, renderThumbnail, type AppMark, type AppMarkDraft, type AppMarkTool, type OutlineEntry } from "@elenskye/engine-pdf-web";
import { api, type Annotation, type ReadingState } from "@/shared/ipc";
import { useMutate, useUi } from "@/shared/ui";
import { Menu, Select, type MenuEntry } from "@/shared/controls";
import { COLORS, DEFAULT_COLOR, excerptForCopy } from "./colors";
import { AnnotationList } from "./AnnotationList";
import { assets, fetchPdf } from "./engine";
import { fromDraft, toMark } from "./marks";

/** page：打开到这一页（物理页码，从 1 起）；不给就回到上次读到的地方。passage：知识库的一块（引用点开时），亮出它 */
type Props = { attachmentId: number; page?: number; passage?: number; onClose: () => void; onShowItem: (itemId: number) => void };

const ZOOMS: { value: string; label: string }[] = [
  { value: "page-width", label: "适合宽度" },
  { value: "page-fit", label: "整页" },
  ...[0.5, 0.75, 1, 1.25, 1.5, 2, 3].map((z) => ({ value: String(z), label: `${z * 100}%` })),
];

type Shape = "rectangle" | "ellipse" | "line" | "arrow";

const SHAPES: { tool: Shape; label: string; icon: React.ReactNode }[] = [
  { tool: "rectangle", label: "矩形", icon: <Square size={15} /> },
  { tool: "ellipse", label: "椭圆", icon: <Circle size={15} /> },
  { tool: "line", label: "直线", icon: <Slash size={15} /> },
  { tool: "arrow", label: "箭头", icon: <MoveUpRight size={15} /> },
];
const TOOLS: { tool: AppMarkTool; label: string; icon: React.ReactNode }[] = [
  { tool: "select", label: "选择、选字", icon: <MousePointer2 size={15} /> },
  { tool: "highlight", label: "高亮：选中字就画上", icon: <Highlighter size={15} /> },
  { tool: "underline", label: "下划线", icon: <Underline size={15} /> },
  { tool: "strikeout", label: "删除线", icon: <Strikethrough size={15} /> },
  { tool: "note", label: "便签：点一下放", icon: <StickyNote size={15} /> },
  { tool: "textBox", label: "文本框：拖出一个框", icon: <Type size={15} /> },
  { tool: "ink", label: "手绘", icon: <PenLine size={15} /> },
];

const NONE: Annotation[] = [];

/** 焦点在输入框里时，快捷键不抢 */
const typing = (t: EventTarget | null) => t instanceof HTMLElement && (t.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(t.tagName));

export default function Reader({ attachmentId, page: openAt, passage, onClose, onShowItem }: Props) {
  // 每次打开都重新取（阅读位置可能变了），不用缓存
  const doc = useQuery({ queryKey: ["reader", attachmentId], queryFn: () => api.readerGet(attachmentId), staleTime: 0, gcTime: 0 });
  const anns = useQuery({ queryKey: ["annotations", attachmentId], queryFn: () => api.annotationsList(attachmentId) });
  const ui = useUi();
  const mutate = useMutate();

  const containerRef = useRef<HTMLDivElement>(null);
  const innerRef = useRef<HTMLDivElement>(null);
  const viewer = useRef<EditorViewer | null>(null);
  const marks = useRef<AppMarks | null>(null);
  const [status, setStatus] = useState<"loading" | "ready" | { error: string }>("loading");
  const [pages, setPages] = useState(0);
  const [page, setPage] = useState<{ n: number; label: string | null }>({ n: 1, label: null });
  const [scale, setScale] = useState("page-width");
  const [tool, setTool] = useState<AppMarkTool>("select");
  const [color, setColor] = useState(DEFAULT_COLOR);
  const [selected, setSelected] = useState<number | null>(null);
  const [fresh, setFresh] = useState<number | null>(null);
  const [left, setLeft] = useState<null | "outline" | "thumbs">(null);
  const [right, setRight] = useState(true);
  const [find, setFind] = useState<{ open: boolean; query: string; current: number; total: number; pending: boolean }>({ open: false, query: "", current: 0, total: 0, pending: false });
  const [popup, setPopup] = useState<{ x: number; y: number; text: string; page: number } | null>(null);
  const [menu, setMenu] = useState<null | "shapes" | "more">(null);
  const [cited, setCited] = useState(false);
  const shapesBtn = useRef<HTMLButtonElement>(null);
  const moreBtn = useRef<HTMLButtonElement>(null);
  const findInput = useRef<HTMLInputElement>(null);

  const readonly = doc.data?.readonly ?? null;
  const list = anns.data ?? NONE;
  const listRef = useRef(list);
  listRef.current = list;

  // ---- 新建、挪、删 ----
  const create = useCallback(
    async (d: AppMarkDraft) => {
      const v = viewer.current;
      if (!v || readonly) return;
      const vb = v.pageView(d.page)?.viewport.viewBox as number[] | undefined;
      const box: [number, number, number, number] = vb && vb.length === 4 ? [vb[0], vb[1], vb[2], vb[3]] : [0, 0, 612, 792];
      const a = await mutate(() => api.annotationsCreate(fromDraft(d, attachmentId, box, v.label(d.page))));
      if (!a) return;
      setSelected(a.id);
      if (a.kind === "note" || a.kind === "text") {
        setRight(true);
        setFresh(a.id);
        setTool("select");
      }
    },
    [attachmentId, mutate, readonly],
  );
  const createRef = useRef(create);
  createRef.current = create;

  const remove = useCallback(
    async (ids: number[]) => {
      if ((await mutate(() => api.annotationsDelete(ids))) === undefined) return;
      setSelected(null);
      ui.notify(`已删除 ${ids.length} 条标注`, "info", { label: "撤销", onClick: () => void mutate(() => api.annotationsRestore(ids)) });
    },
    [mutate, ui],
  );
  const copy = (text: string) =>
    navigator.clipboard.writeText(text).then(
      () => ui.notify("已复制"),
      () => ui.notify("复制失败", "error"),
    );

  // ---- 打开 PDF ----
  const ready = doc.isSuccess;
  useEffect(() => {
    if (!ready || !containerRef.current || !innerRef.current) return;
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let pending: ReadingState | null = null;
    const save = () => {
      if (pending) void api.readerSaveState(attachmentId, pending).catch(() => {});
      pending = null;
    };
    const remember = (s: ReadingState) => {
      pending = { ...(pending ?? {}), ...s };
      clearTimeout(timer);
      timer = setTimeout(save, 800);
    };
    const v = new EditorViewer({
      container: containerRef.current,
      viewer: innerRef.current,
      assets: assets(),
      search: (q, signal) =>
        new Promise((resolve, reject) => {
          signal.addEventListener("abort", () => reject(new DOMException("已停止", "AbortError")));
          api.readerFind(attachmentId, q).then(resolve, reject);
        }),
      onPage: (n, label) => {
        setPage({ n, label });
        remember({ pageIndex: n - 1 });
      },
      onScale: (s) => {
        setScale((cur) => (ZOOMS.some((z) => z.value === cur && cur.startsWith("page")) ? cur : String(Math.round(s * 100) / 100)));
      },
      onFind: (current, total, { pending: busy }) => setFind((f) => ({ ...f, current, total, pending: busy })),
    });
    viewer.current = v;
    const m = new AppMarks(v, {
      onCreate: (d) => void createRef.current(d),
      onSelect: (id) => {
        setSelected(id === null ? null : Number(id));
        if (id !== null) requestAnimationFrame(() => document.getElementById(`rl-card-${id}`)?.scrollIntoView({ block: "nearest" }));
      },
      onMove: (id, moved) => {
        const a = listRef.current.find((x) => String(x.id) === id);
        const old = a && toMark(a);
        if (!old) return;
        const from = old.rects[0] ?? (old.points?.[0]?.[0] ? { x: old.points[0][0].x, y: old.points[0][0].y } : null);
        const to = moved.rects[0] ?? (moved.points?.[0]?.[0] ? { x: moved.points[0][0].x, y: moved.points[0][0].y } : null);
        if (!from || !to) return;
        void mutate(() => api.annotationsUpdate(Number(id), { moved: [to.x - from.x, to.y - from.y] }));
      },
    });
    marks.current = m;
    m.setMarks(listRef.current.map(toMark).filter((x): x is AppMark => x !== null));
    (async () => {
      try {
        const bytes = new Uint8Array(await fetchPdf(api.fileUrl(attachmentId)));
        if (cancelled) return;
        const pdf = await v.open(bytes);
        if (cancelled) return;
        setPages(pdf.numPages);
        setStatus("ready");
        const saved = doc.data?.state ?? null;
        if (saved?.scale && typeof saved.scale === "number" && !openAt) v.zoom(saved.scale);
        const to = openAt ?? (saved ? saved.pageIndex + 1 : 1);
        if (to > 1 && to <= pdf.numPages) v.goToPage(to);
        // 引用点开：在那一页亮出这一段
        if (passage !== undefined) {
          const spot = await api.kbPassageMarks(passage).catch(() => null);
          if (cancelled || !spot || spot.page < 1 || spot.page > pdf.numPages) return;
          v.spotlight(spot.page, spot.rects, { scroll: true });
          setCited(spot.rects.length > 0);
        }
      } catch (e) {
        if (!cancelled) setStatus({ error: String((e as Error)?.message ?? e) });
      }
    })();
    return () => {
      cancelled = true;
      clearTimeout(timer);
      save();
      m.destroy();
      void v.destroy();
      viewer.current = null;
      marks.current = null;
    };
    // 阅读位置、打开到哪只在打开时用一次
  }, [ready, attachmentId]); // eslint-disable-line react-hooks/exhaustive-deps

  // ---- 库里的标注交给引擎画；选中、工具、颜色跟着 ----
  useEffect(() => {
    marks.current?.setMarks(list.map(toMark).filter((x): x is AppMark => x !== null));
  }, [list, status]);
  useEffect(() => marks.current?.select(selected === null ? null : String(selected)), [selected]);
  useEffect(() => {
    marks.current?.setTool(readonly ? "select" : tool);
    setPopup(null);
  }, [tool, readonly, status]);
  useEffect(() => marks.current?.setStyle({ color }), [color]);

  // 「适合宽度」「整页」：两边的栏开合、窗口变大变小时重新适配
  const scaleRef = useRef(scale);
  scaleRef.current = scale;
  useEffect(() => {
    const box = containerRef.current;
    if (!box || status !== "ready") return;
    let frame = 0;
    const refit = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const s = scaleRef.current;
        if (s === "page-width" || s === "page-fit") viewer.current?.zoom(s);
      });
    };
    const ro = new ResizeObserver(refit);
    ro.observe(box);
    return () => {
      ro.disconnect();
      cancelAnimationFrame(frame);
    };
  }, [status]);

  const jump = (a: Annotation) => {
    setSelected(a.id);
    marks.current?.select(String(a.id), true);
    if (a.isExternal) viewer.current?.goToPage(a.pageIndex + 1);
  };

  // ---- 选字：浮动工具条（选择工具时） ----
  const onPointerUp = () => {
    if (tool !== "select") return;
    setTimeout(() => {
      const b = marks.current?.selectionBox();
      setPopup(b ? { x: b.client.left + b.client.width / 2, y: b.client.bottom, text: b.text, page: b.page } : null);
    }, 0);
  };
  const fromPopup = (kind: "highlight" | "underline" | "strikeout", c: string) => {
    marks.current?.setStyle({ color: c });
    const d = marks.current?.fromSelection(kind);
    marks.current?.setStyle({ color });
    setPopup(null);
    if (d) void create({ ...d, color: c });
  };

  // ---- 键盘 ----
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const v = viewer.current;
      const mod = e.metaKey || e.ctrlKey;
      if (mod && e.key === "f") {
        e.preventDefault();
        setFind((f) => ({ ...f, open: true }));
        requestAnimationFrame(() => findInput.current?.select());
        return;
      }
      if (mod && (e.key === "=" || e.key === "+")) {
        e.preventDefault();
        v?.zoomBy(1);
        return;
      }
      if (mod && e.key === "-") {
        e.preventDefault();
        v?.zoomBy(-1);
        return;
      }
      if (mod && e.key === "0") {
        e.preventDefault();
        v?.zoom("page-width");
        setScale("page-width");
        return;
      }
      if (typing(e.target)) return;
      if (e.key === "Escape") {
        if (popup) {
          document.getSelection()?.removeAllRanges();
          setPopup(null);
        } else if (tool !== "select") setTool("select");
        else setSelected(null);
      } else if ((e.key === "Delete" || e.key === "Backspace") && selected !== null) {
        const a = listRef.current.find((x) => x.id === selected);
        if (a?.editable) {
          e.preventDefault();
          void remove([a.id]);
        }
      } else if (!mod && v && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
        const box = containerRef.current;
        if (box && box.scrollWidth <= box.clientWidth + 1) {
          e.preventDefault();
          const to = page.n + (e.key === "ArrowLeft" ? -1 : 1);
          if (to >= 1 && to <= pages) v.goToPage(to);
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [popup, tool, selected, remove, page.n, pages]);

  // ---- 查找 ----
  const findTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const runFind = (query: string, dir: "new" | "next" | "previous") =>
    void viewer.current?.find(query, dir).catch((e) => {
      if ((e as Error)?.name !== "AbortError" && String(e) !== "已停止") ui.notify(String(e), "error");
    });
  const closeFind = () => {
    setFind({ open: false, query: "", current: 0, total: 0, pending: false });
    void viewer.current?.find("");
  };

  // ---- 导出带标注的 PDF ----
  const exportPdf = async () => {
    const title = (doc.data?.title || "PDF").replace(/\.pdf$/i, "").replace(/[/:]/g, " ");
    const path = await api.pickSavePath("导出带标注的 PDF（原文件不动）", `${title}（带标注）.pdf`);
    if (!path) return;
    await mutate(() => api.annotationsExport(attachmentId, path, true), (n) => (n > 0 ? `导出了 ${n} 条标注，用「预览」打开了` : "导出了一份副本（这份 PDF 在库里没有标注）"));
  };

  const go = (n: number | null) => {
    if (n !== null && n >= 1 && n <= pages) viewer.current?.goToPage(n);
  };
  const goLabel = (input: string): boolean => {
    const t = input.trim();
    const v = viewer.current;
    if (!t || !v) return false;
    for (let i = 1; i <= pages; i++) if (v.label(i) === t) return go(i), true;
    const n = Number(t);
    if (Number.isInteger(n) && n >= 1 && n <= pages) return go(n), true;
    return false;
  };

  const scaleOptions = ZOOMS.some((z) => z.value === scale) ? ZOOMS : [...ZOOMS, { value: scale, label: `${Math.round(Number(scale) * 100)}%` }];
  const error = doc.error ? String(doc.error) : typeof status === "object" ? status.error : null;
  const shapeTool = SHAPES.find((s) => s.tool === tool);
  const shapeMenu: MenuEntry[] = SHAPES.map((s) => ({ key: s.tool, label: s.label, on: tool === s.tool, onPick: () => setTool(s.tool) }));
  const moreMenu: MenuEntry[] = [
    { key: "export", label: "导出带标注的 PDF…", hint: "原文件不动", onPick: () => void exportPdf() },
    { key: "open", label: "用系统程序打开", onPick: () => void api.attachmentsOpen(attachmentId).catch((e) => ui.notify(String(e), "error")) },
  ];

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      {/* 工具栏；标题栏藏在这条下面（titleBarStyle: Overlay）：左边让出红绿灯，整条能拖动窗口 */}
      <div className="rd-bar" data-tauri-drag-region>
        <ToolButton onClick={onClose} title="返回">
          <ArrowLeft size={15} />
        </ToolButton>
        <ToolButton onClick={() => setLeft((l) => (l ? null : "outline"))} title="目录、缩略图" active={left !== null}>
          <PanelLeft size={15} />
        </ToolButton>
        <div className="rd-title">
          <b>{doc.data?.title ?? "…"}</b>
          {doc.data?.parent && <button onClick={() => onShowItem(doc.data!.parent!.id)}>{doc.data.parent.title || "（无标题文献）"}</button>}
        </div>
        {status === "ready" && (
          <>
            <div className="rd-group">
              <ToolButton onClick={() => go(page.n - 1)} title="上一页" disabled={page.n <= 1}>
                <ChevronLeft size={15} />
              </ToolButton>
              <PageInput key={`${page.n}-${page.label}`} value={page.label ?? String(page.n)} onGo={goLabel} />
              <span className="rd-of num">{page.label && page.label !== String(page.n) ? `${page.n} / ${pages}` : `/ ${pages}`}</span>
              <ToolButton onClick={() => go(page.n + 1)} title="下一页" disabled={page.n >= pages}>
                <ChevronRight size={15} />
              </ToolButton>
            </div>
            <div className="rd-group rd-zoom">
              <ToolButton onClick={() => viewer.current?.zoomBy(-1)} title="缩小（⌘−）">
                <Minus size={15} />
              </ToolButton>
              <Select
                value={scale}
                onChange={(v) => {
                  setScale(v);
                  viewer.current?.zoom(v === "page-width" || v === "page-fit" ? v : Number(v));
                }}
                title="缩放"
                className="pith-select--s"
              >
                {scaleOptions.map((z) => (
                  <option key={z.value} value={z.value}>
                    {z.label}
                  </option>
                ))}
              </Select>
              <ToolButton onClick={() => viewer.current?.zoomBy(1)} title="放大（⌘+）">
                <Plus size={15} />
              </ToolButton>
            </div>
            {!readonly && (
              <div className="rd-group rd-tools" role="toolbar" aria-label="标注工具">
                {TOOLS.map((t) => (
                  <ToolButton key={t.tool} onClick={() => setTool(t.tool)} title={t.label} active={tool === t.tool}>
                    {t.icon}
                  </ToolButton>
                ))}
                <button ref={shapesBtn} className={`rd-btn ${shapeTool ? "is-on" : ""}`} title="形状：矩形、椭圆、直线、箭头" aria-label="形状" onClick={() => setMenu(menu === "shapes" ? null : "shapes")}>
                  {shapeTool?.icon ?? <Square size={15} />}
                </button>
                <Menu open={menu === "shapes"} anchor={shapesBtn} items={shapeMenu} onClose={() => setMenu(null)} />
                <span className="rd-sep" />
                {COLORS.slice(0, 5).map((c) => (
                  <button key={c.value} className={`rd-swatch ${c.value === color ? "is-on" : ""}`} style={{ "--sw": c.value } as React.CSSProperties} title={`${c.label}色`} aria-label={`${c.label}色`} onClick={() => setColor(c.value)} />
                ))}
              </div>
            )}
            <ToolButton
              onClick={() => {
                setFind((f) => ({ ...f, open: true }));
                requestAnimationFrame(() => findInput.current?.select());
              }}
              title="在文档里查找（⌘F）"
              active={find.open}
            >
              <Search size={15} />
            </ToolButton>
          </>
        )}
        <button ref={moreBtn} className="rd-btn" title="更多" aria-label="更多" onClick={() => setMenu(menu === "more" ? null : "more")}>
          <Ellipsis size={15} />
        </button>
        <Menu open={menu === "more"} anchor={moreBtn} items={moreMenu} onClose={() => setMenu(null)} />
        <ToolButton onClick={() => setRight((s) => !s)} title="标注" active={right}>
          <PanelRight size={15} />
          {list.length > 0 && <span className="num">{list.length}</span>}
        </ToolButton>
      </div>

      <div className="flex min-h-0 flex-1">
        {left && status === "ready" && viewer.current?.document && <Side mode={left} onMode={setLeft} viewer={viewer.current} pages={pages} current={page.n} onGo={go} />}
        <div className="relative min-w-0 flex-1">
          <div ref={containerRef} tabIndex={0} className={`rl-viewer absolute inset-0 overflow-auto outline-none rd-tool-${tool}`} onPointerUp={onPointerUp} onScroll={() => popup && setPopup(null)}>
            <div ref={innerRef} className="pdfViewer" />
          </div>
          {(status === "loading" || error) && (
            <div className="rd-cover">
              {error ? (
                <div className="rd-error">
                  <p className="selectable">{error}</p>
                  <div>
                    <button className="pith-button pith-button--quiet" onClick={() => void api.attachmentsOpen(attachmentId).catch((e) => ui.notify(String(e), "error"))}>
                      用系统程序打开
                    </button>
                    <button className="pith-button pith-button--quiet" onClick={onClose}>
                      返回
                    </button>
                  </div>
                </div>
              ) : (
                <p>正在打开 PDF…</p>
              )}
            </div>
          )}
          {cited && (
            <div className="rd-cited">
              亮着的是引用的那一段
              <button aria-label="不亮了" onClick={() => (viewer.current?.clearSpotlight(), setCited(false))}>
                <X size={12} />
              </button>
            </div>
          )}
          {find.open && (
            <div className="rd-find">
              <Search size={13} />
              <input
                ref={findInput}
                autoFocus
                value={find.query}
                onChange={(e) => {
                  const query = e.target.value;
                  setFind((f) => ({ ...f, query }));
                  clearTimeout(findTimer.current);
                  findTimer.current = setTimeout(() => runFind(query, "new"), 280);
                }}
                onKeyDown={(e) => {
                  if (e.nativeEvent.isComposing) return;
                  if (e.key === "Enter") runFind(find.query, e.shiftKey ? "previous" : "next");
                  if (e.key === "Escape") closeFind();
                }}
                placeholder="查找（简繁、扫描页都能找）"
                className="selectable"
              />
              <span className="num">{!find.query.trim() ? "" : find.pending ? "查找中…" : find.total === 0 ? "没找到" : `${find.current} / ${find.total}`}</span>
              <ToolButton onClick={() => runFind(find.query, "previous")} title="上一个（⇧Enter）">
                <ChevronLeft size={13} />
              </ToolButton>
              <ToolButton onClick={() => runFind(find.query, "next")} title="下一个（Enter）">
                <ChevronRight size={13} />
              </ToolButton>
              <ToolButton onClick={closeFind} title="关闭（Esc）">
                <X size={13} />
              </ToolButton>
            </div>
          )}
          {tool !== "select" && !readonly && <div className="rd-hint">{hint(tool)}（Esc 回到选择）</div>}
        </div>
        {right && (
          <AnnotationList
            list={list}
            readonly={readonly}
            selected={selected}
            fresh={fresh}
            onJump={jump}
            onDelete={(id) => void remove([id])}
            onCopy={(a) => void copy(excerptForCopy(a.text ?? "", a.pageLabel, a.pageIndex))}
          />
        )}
      </div>

      {popup && (
        <SelectionPopup
          at={popup}
          readonly={readonly}
          color={color}
          onMark={fromPopup}
          onCopy={() => {
            void copy(excerptForCopy(popup.text, viewer.current?.label(popup.page) ?? null, popup.page - 1));
            setPopup(null);
          }}
        />
      )}
    </div>
  );
}

function hint(tool: AppMarkTool): string {
  switch (tool) {
    case "highlight":
    case "underline":
    case "strikeout":
      return "选中字就画上";
    case "note":
      return "点页面放一张便签";
    case "textBox":
      return "拖出一个框写字（点一下是默认大小）";
    case "ink":
      return "按住画";
    default:
      return "拖出形状";
  }
}

function ToolButton({ onClick, title, children, disabled, active }: { onClick: () => void; title: string; children: React.ReactNode; disabled?: boolean; active?: boolean }) {
  return (
    <button onClick={onClick} title={title} aria-label={title} aria-pressed={active} disabled={disabled} className={`rd-btn ${active ? "is-on" : ""}`}>
      {children}
    </button>
  );
}

function PageInput({ value, onGo }: { value: string; onGo: (v: string) => boolean }) {
  const [draft, setDraft] = useState(value);
  return (
    <input
      value={draft}
      onChange={(e) => setDraft(e.target.value)}
      onFocus={(e) => e.target.select()}
      onKeyDown={(e) => {
        if (e.key === "Enter" && !onGo(draft)) setDraft(value);
        if (e.key === "Escape") setDraft(value);
      }}
      onBlur={() => setDraft(value)}
      className="selectable rd-page num"
      aria-label="页码"
      title="输入页码（印刷的页码也行）后回车"
    />
  );
}

/** 左边一栏：目录（PDF 自己的书签）、缩略图。只看：点了跳页 */
function Side({ mode, onMode, viewer, pages, current, onGo }: { mode: "outline" | "thumbs"; onMode: (m: "outline" | "thumbs") => void; viewer: EditorViewer; pages: number; current: number; onGo: (n: number | null) => void }) {
  const [outline, setOutline] = useState<OutlineEntry[] | null>(null);
  useEffect(() => {
    const pdf = viewer.document;
    if (pdf) void readOutline(pdf).then(setOutline, () => setOutline([]));
  }, [viewer]);
  return (
    <aside className="rd-side">
      <div className="rd-side-tabs">
        <button className={mode === "outline" ? "is-on" : ""} onClick={() => onMode("outline")}>
          目录
        </button>
        <button className={mode === "thumbs" ? "is-on" : ""} onClick={() => onMode("thumbs")}>
          缩略图
        </button>
      </div>
      <div className="rd-side-body">
        {mode === "outline" ? (
          outline === null ? null : outline.length === 0 ? (
            <p className="rd-empty">这份 PDF 没有目录。</p>
          ) : (
            <Tree items={outline} current={current} onGo={onGo} />
          )
        ) : (
          <Thumbs viewer={viewer} pages={pages} current={current} onGo={onGo} />
        )}
      </div>
    </aside>
  );
}

function Tree({ items, current, onGo, depth = 0 }: { items: OutlineEntry[]; current: number; onGo: (n: number | null) => void; depth?: number }) {
  return (
    <ul className="rd-tree">
      {items.map((o, i) => (
        <li key={`${i}-${o.title}`}>
          <button className={o.page === current ? "is-on" : ""} style={{ paddingLeft: 10 + depth * 14 }} disabled={o.page === null} onClick={() => onGo(o.page)}>
            <span>{o.title}</span>
            {o.page !== null && <i className="num">{o.page}</i>}
          </button>
          {o.children.length > 0 && <Tree items={o.children} current={current} onGo={onGo} depth={depth + 1} />}
        </li>
      ))}
    </ul>
  );
}

/** 缩略图：看得见才画（一页一张小图，画过的留着） */
function Thumbs({ viewer, pages, current, onGo }: { viewer: EditorViewer; pages: number; current: number; onGo: (n: number | null) => void }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const root = box.current;
    const pdf = viewer.document;
    if (!root || !pdf) return;
    const io = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          const c = e.target as HTMLCanvasElement;
          if (!e.isIntersecting || c.dataset.drawn) continue;
          c.dataset.drawn = "1";
          void renderThumbnail(pdf, { source: 0, page: Number(c.dataset.page), rotate: 0 }, c, 150).catch(() => {});
        }
      },
      { root, rootMargin: "200px" },
    );
    root.querySelectorAll("canvas").forEach((c) => io.observe(c));
    return () => io.disconnect();
  }, [viewer, pages]);
  useEffect(() => {
    box.current?.querySelector(`[data-page="${current}"]`)?.closest("button")?.scrollIntoView({ block: "nearest" });
  }, [current]);
  return (
    <div ref={box} className="rd-thumbs">
      {Array.from({ length: pages }, (_, i) => i + 1).map((n) => (
        <button key={n} className={n === current ? "is-on" : ""} onClick={() => onGo(n)} aria-label={`第 ${viewer.label(n) ?? n} 页`}>
          <canvas data-page={n} />
          <span className="num">{viewer.label(n) ?? n}</span>
        </button>
      ))}
    </div>
  );
}

/** 选中字以后的浮动工具条：点颜色是高亮；下划线、删除线用现在的颜色；复制带页码 */
function SelectionPopup({ at, readonly, color, onMark, onCopy }: { at: { x: number; y: number }; readonly: string | null; color: string; onMark: (kind: "highlight" | "underline" | "strikeout", c: string) => void; onCopy: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: at.x, top: at.y + 6 });
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const w = el.offsetWidth;
    const h = el.offsetHeight;
    setPos({ left: Math.max(8, Math.min(at.x - w / 2, window.innerWidth - w - 8)), top: at.y + h + 12 > window.innerHeight ? at.y - h - 28 : at.y + 8 });
  }, [at]);
  return (
    // 不抢选区：按下时不让浏览器把焦点和选区移走
    <div ref={ref} onMouseDown={(e) => e.preventDefault()} style={{ left: pos.left, top: pos.top }} className="rd-pop">
      {!readonly && (
        <>
          {COLORS.slice(0, 5).map((c) => (
            <button key={c.value} onClick={() => onMark("highlight", c.value)} title={`${c.label}色高亮`} aria-label={`${c.label}色高亮`} className={`rd-swatch ${c.value === color ? "is-on" : ""}`} style={{ "--sw": c.value } as React.CSSProperties} />
          ))}
          <span className="rd-sep" />
          <button onClick={() => onMark("underline", color)} title="下划线" aria-label="下划线" className="rd-btn">
            <Underline size={14} />
          </button>
          <button onClick={() => onMark("strikeout", color)} title="删除线" aria-label="删除线" className="rd-btn">
            <Strikethrough size={14} />
          </button>
        </>
      )}
      <button onClick={onCopy} className="rd-btn rd-copy">
        复制
      </button>
      {readonly && <span className="rd-ro">只读</span>}
    </div>
  );
}
