// 阅读器：engine-pdf 的 Web 套件（EditorViewer 看 PDF，AppMarks 画库里的标注）。
// - 标注留在库里（Zotero 的格式），PDF 原文件不动；七种：高亮、下划线、删除线、便签、文本框、手绘、形状。
//   工具画完交回草稿 → 保存标注 → 列表刷新 → 交回给 AppMarks 画。PDF 文件自带的标注由 PDF.js 自己画，只在列表里出现（只读）。
// - 查找走 engine-pdf 的 find（Rust 里：简繁、连字、断词、扫描页都能找）；目录、缩略图只看（点了跳页）。
// - 引用点开（passage）：跳到那一页、亮出那一段（引擎的 spotlight，框是 kb_passage_marks 在那一页上找出来的）。
// - 「导出带标注的 PDF」：库里的标注加进一份副本，存到你选的地方，再用「预览」打开。
// - 1.2.0 第 5 期：整理页面（Organize）、填表（直接在页上填）、签名（SignatureDialog）、去掉密码，都另存成同一条文献下的
//   新附件，存好就打开那一份；设密码另存到你选的地方。有密码的 PDF 打开时问密码，只在这次打开时记在内存里（pw）。
// - 原文层的本机 PDF（file）：只看、记阅读位置，引用点开照样跳页亮段。
import { useCallback, useEffect, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  ArrowLeft,
  ChevronLeft,
  ChevronRight,
  Circle,
  Ellipsis,
  Highlighter,
  LoaderCircle,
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
import { AppMarks, EditorViewer, compactPlan, readOutline, renderThumbnail, type AppMark, type AppMarkDraft, type AppMarkTool, type OutlineEntry, type Plan, type SignatureInput } from "@elenskye/engine-pdf-web";
import { api, type Annotation, type Copied, type CopyRequest, type PdfInfo, type ReadingState } from "@/shared/ipc";
import { Mark } from "@/shared/marks";
import { ReaderAi, useReaderAiKeys } from "@/aside/ReaderAi";
import { useMutate, useUi } from "@/shared/ui";
import { Menu, Select, type MenuEntry } from "@/shared/controls";
import { COLORS, DEFAULT_COLOR, excerptForCopy, pageSpan } from "./colors";
import { AnnotationList } from "./AnnotationList";
import { assets, fetchPdf } from "./engine";
import { fromDraft, splitDraft, toMark, toReshaped } from "./marks";
import { Organize } from "./Organize";
import { SignatureDialog } from "./Signature";
import { LockDialog, PasswordPrompt, UnlockDialog } from "./Passwords";

/** page：打开到这一页（物理页码，从 1 起）；不给就回到上次读到的地方。passage：原文的一段（引用点开时），亮出它 */
type Props = { attachmentId: number; file?: number; page?: number; passage?: number; onClose: () => void; onShowItem: (itemId: number) => void; onOpenAttachment: (id: number) => void };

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
  { tool: "select", label: "选择", icon: <MousePointer2 size={15} /> },
  { tool: "highlight", label: "高亮", icon: <Highlighter size={15} /> },
  { tool: "underline", label: "下划线", icon: <Underline size={15} /> },
  { tool: "strikeout", label: "删除线", icon: <Strikethrough size={15} /> },
  { tool: "note", label: "便签", icon: <StickyNote size={15} /> },
  { tool: "textBox", label: "文本框", icon: <Type size={15} /> },
  { tool: "ink", label: "手绘", icon: <PenLine size={15} /> },
];

const NONE: Annotation[] = [];

/** 焦点在输入框里时，快捷键不抢 */
const typing = (t: EventTarget | null) => t instanceof HTMLElement && (t.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(t.tagName));

export default function Reader({ attachmentId, file, page: openAt, passage, onClose: close, onShowItem: showItem, onOpenAttachment }: Props) {
  // 原文层的本机 PDF（只看）和文献库的附件各走各的命令
  const kb = file !== undefined;
  // 每次打开都重新取（阅读位置可能变了），不用缓存
  const doc = useQuery({
    queryKey: ["reader", kb ? `kb-${file}` : attachmentId],
    queryFn: async () => {
      if (file === undefined) return { ...await api.readerGet(attachmentId), bytes: null };
      const { bytes, sha256 } = await fetchPdf(api.kbFileUrl(file));
      if (!sha256) throw new Error("读不了 PDF 文件");
      return { ...await api.kbFileReader(file, sha256), bytes, size: bytes.byteLength };
    },
    staleTime: 0, gcTime: 0, refetchOnWindowFocus: !kb, refetchOnReconnect: !kb,
  });
  const anns = useQuery({ queryKey: ["annotations", attachmentId], queryFn: () => api.annotationsList(attachmentId), enabled: !kb });
  const openSystem = () => void (file !== undefined ? api.kbFileOpen(file) : api.attachmentsOpen(attachmentId)).catch((e) => ui.notify(String(e), "error"));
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
  const [popup, setPopup] = useState<{ x: number; y: number; text: string; page: number; last: number } | null>(null);
  const [menu, setMenu] = useState<null | "shapes" | "more">(null);
  const [cited, setCited] = useState(false);
  // AI 侧栏（3.4.0 第 8 期）：开过一次才建；收起只是藏起来，换 PDF、关阅读器就清掉
  const [ai, setAi] = useState(false);
  const [aiUsed, setAiUsed] = useState(false);
  if (ai && !aiUsed) setAiUsed(true);
  useReaderAiKeys(ai, setAi);
  const shapesBtn = useRef<HTMLButtonElement>(null);
  const moreBtn = useRef<HTMLButtonElement>(null);
  const findInput = useRef<HTMLInputElement>(null);
  // 第 5 期：密码（只在内存里）、文件的字节（放弃改动时重新打开）、页上没存的表单和签名、弹出来的几样
  const pw = useRef<string | null>(null);
  const reopen = useRef<((password?: string, at?: number) => Promise<void>) | null>(null);
  const [locked, setLocked] = useState<{ wrong: boolean; n: number } | null>(null);
  const [encrypted, setEncrypted] = useState(false);
  const [pending, setPending] = useState({ form: false, signed: 0 });
  const [placing, setPlacing] = useState(false);
  const [dialog, setDialog] = useState<null | { kind: "organize"; info: PdfInfo } | { kind: "sign" | "lock" | "unlock" }>(null);
  const dialogRef = useRef(dialog);
  dialogRef.current = dialog;
  const dirty = pending.form || pending.signed > 0;

  const readonly = doc.data?.readonly ?? null;
  const list = anns.data ?? NONE;
  const listRef = useRef(list);
  listRef.current = list;

  // ---- 新建、挪、拉大小、删 ----
  // 刚建好的文本框：库里的标注交给引擎以后在页上写字
  const [writeOn, setWriteOn] = useState<number | null>(null);
  const create = useCallback(
    async (draft: AppMarkDraft) => {
      const v = viewer.current;
      if (!v || readonly) return;
      const pageBox = (n: number): [number, number, number, number] | undefined => {
        const vb = v.pageView(n)?.viewport.viewBox as number[] | undefined;
        return vb && vb.length === 4 ? [vb[0], vb[1], vb[2], vb[3]] : undefined;
      };
      // 跨页选的字：只跨到下一页是一条，跨得更多每页一条
      let a: Annotation | undefined;
      for (const d of splitDraft(draft)) {
        a = await mutate(() => api.annotationsCreate(fromDraft(d, attachmentId, pageBox(d.page) ?? [0, 0, 612, 792], v.label(d.page), pageBox(d.page + 1))));
        if (!a) return;
      }
      if (!a) return;
      setSelected(a.id);
      if (a.kind === "note") {
        setRight(true);
        setFresh(a.id);
        setTool("select");
      } else if (a.kind === "text") {
        setWriteOn(a.id);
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
      // 删的时候不问，这条通知带着「撤销」
      ui.notify(`已删除 ${ids.length}`, "info", { label: "撤销", onClick: () => void mutate(() => api.annotationsRestore(ids)) });
    },
    [mutate, ui],
  );
  const copy = (text: string) =>
    navigator.clipboard.writeText(text).then(
      () => {},
      () => ui.notify("复制失败", "error"),
    );

  // ---- 打开 PDF ----
  const ready = doc.isSuccess;
  useEffect(() => {
    if (!ready || !containerRef.current || !innerRef.current) return;
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let pending: ReadingState | null = null;
    const fileSha256 = doc.data?.fileSha256;
    const save = () => {
      if (pending) {
        if (fileSha256) void api.kbFileSaveState(fileSha256, pending).catch(() => {});
        else if (!kb) void api.readerSaveState(attachmentId, pending).catch(() => {});
      }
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
          (file !== undefined ? api.kbFileFind(file, q) : api.readerFind(attachmentId, q, pw.current)).then(resolve, reject);
        }),
      // 存签名、表单时认出改的是 PDF 自带的哪一条
      annotations: (n) => (file !== undefined ? api.kbFilePdfAnnotations(file, n) : api.readerPdfAnnotations(attachmentId, n, pw.current)),
      onPage: (n, label) => setPage({ n, label }),
      onScale: (s) => {
        setScale((cur) => (ZOOMS.some((z) => z.value === cur && cur.startsWith("page")) ? cur : String(Math.round(s * 100) / 100)));
      },
      onFind: (current, total, { pending: busy }) => setFind((f) => ({ ...f, current, total, pending: busy })),
    });
    viewer.current = v;
    // 读到哪（第 7 期）：页、这一页滚到哪（左上角的 PDF 坐标）、缩放，照 Zotero 的样子存。打开、跳转完了才开始记
    let restored = false;
    v.events.on("updateviewarea", ({ location }: { location?: { pageNumber: number; top: number; left: number; scale: number | string } }) => {
      if (!location || !restored) return;
      const scale = typeof location.scale === "number" ? Math.round(location.scale) / 100 : location.scale;
      remember({ pageIndex: location.pageNumber - 1, top: location.top, left: location.left, scale });
    });
    const m = new AppMarks(v, {
      acrossPages: true,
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
      onResize: (id, resized) => {
        const a = listRef.current.find((x) => String(x.id) === id);
        const old = a && toMark(a);
        if (old) void mutate(() => api.annotationsUpdate(Number(id), { reshaped: toReshaped(old.kind, resized) }));
      },
      // 文本框在页上写完了
      onText: (id, text) => void mutate(() => api.annotationsUpdate(Number(id), { text })),
    });
    marks.current = m;
    m.setMarks(listRef.current.map(toMark).filter((x): x is AppMark => x !== null));
    let bytes: Uint8Array | null = doc.data?.bytes ?? null;
    // 打开（有密码就带上）；at：重新打开时回到这一页（放弃没存的表单、签名）
    const openDoc = async (password?: string, at?: number) => {
      try {
        bytes ??= (await fetchPdf(api.fileUrl(attachmentId))).bytes;
        if (cancelled) return;
        const pdf = await v.open(bytes, password);
        if (cancelled) return;
        pw.current = password ?? null;
        setLocked(null);
        setPending({ form: false, signed: 0 });
        setPlacing(false);
        // 打开要密码的、设了权限密码的：都算有密码（只能「去掉密码」另存一份再改）
        setEncrypted(password !== undefined || (await pdf.getPermissions().catch(() => null)) !== null);
        setPages(pdf.numPages);
        setStatus("ready");
        if (at !== undefined) {
          if (at > 1 && at <= pdf.numPages) v.goToPage(at);
          return;
        }
        const saved = doc.data?.state ?? null;
        if (saved?.scale !== undefined && !openAt && (typeof saved.scale === "number" || saved.scale === "page-fit" || saved.scale === "page-width")) {
          v.zoom(saved.scale);
          setScale(String(saved.scale));
        }
        const to = openAt ?? (saved ? saved.pageIndex + 1 : 1);
        // 接着上次读到的地方：那一页里滚到的位置也回去
        if (!openAt && saved && typeof saved.top === "number" && to <= pdf.numPages) v.goToPoint(to, { x: saved.left, y: saved.top });
        else if (to > 1 && to <= pdf.numPages) v.goToPage(to);
        setTimeout(() => (restored = true), 300);
        // 引用点开：在那一页亮出这一段
        if (passage !== undefined) {
          const spot = await api.kbPassageMarks(passage).catch(() => null);
          if (cancelled || !spot || spot.page < 1 || spot.page > pdf.numPages) return;
          v.spotlight(spot.page, spot.rects, { scroll: true });
          setCited(spot.rects.length > 0);
        }
      } catch (e) {
        if (cancelled) return;
        // 有密码：问密码（输错了再问）
        if ((e as Error)?.name === "PasswordException") setLocked((l) => ({ wrong: password !== undefined, n: (l?.n ?? 0) + 1 }));
        else setStatus({ error: String((e as Error)?.message ?? e) });
      }
    };
    reopen.current = openDoc;
    void openDoc();
    return () => {
      cancelled = true;
      clearTimeout(timer);
      save();
      m.destroy();
      void v.destroy();
      viewer.current = null;
      marks.current = null;
      reopen.current = null;
      pw.current = null;
    };
    // 阅读位置、打开到哪只在打开时用一次
  }, [ready, attachmentId, file]); // eslint-disable-line react-hooks/exhaustive-deps

  // ---- 库里的标注交给引擎画；选中、工具、颜色跟着 ----
  useEffect(() => {
    marks.current?.setMarks(list.map(toMark).filter((x): x is AppMark => x !== null));
    if (writeOn !== null && list.some((a) => a.id === writeOn)) {
      marks.current?.editText(String(writeOn));
      setWriteOn(null);
    }
  }, [list, status, writeOn]);
  useEffect(() => marks.current?.select(selected === null ? null : String(selected)), [selected]);
  useEffect(() => {
    marks.current?.setTool(readonly ? "select" : tool);
    setPopup(null);
    // 换了工具：签名放好了（PDF.js 的签名编辑器退出来）
    setPlacing((p) => {
      if (p) void viewer.current?.select("select").catch(() => {});
      return false;
    });
  }, [tool, readonly, status]);

  // PDF.js 编辑器的按钮没有中文（没接它的 l10n）：签名旁边的「删掉」换成中文提示
  useEffect(() => {
    const box = containerRef.current;
    if (!box) return;
    const mo = new MutationObserver(() => {
      for (const b of box.querySelectorAll<HTMLElement>(".editToolbar .deleteButton:not([data-zh])")) {
        b.dataset.zh = "";
        b.title = "删掉";
        b.setAttribute("aria-label", "删掉");
      }
    });
    mo.observe(box, { childList: true, subtree: true });
    return () => mo.disconnect();
  }, [status]);

  // 页上的表单填了、改了：存的时候另存成「填好的」
  useEffect(() => {
    const box = containerRef.current;
    if (!box || status !== "ready") return;
    const on = (e: Event) => {
      if ((e.target as Element | null)?.closest?.(".annotationLayer")) setPending((p) => (p.form ? p : { ...p, form: true }));
    };
    box.addEventListener("input", on);
    box.addEventListener("change", on);
    return () => {
      box.removeEventListener("input", on);
      box.removeEventListener("change", on);
    };
  }, [status]);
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
  // 滚开了才收起工具条：跨页选字时 WebKit 会把页面挪一两个像素（PDF.js 挪它的 endOfContent），不算（第 7 期在真窗口里看到）
  const popupScroll = useRef(0);
  const onViewerScroll = () => {
    if (popup && Math.abs((containerRef.current?.scrollTop ?? 0) - popupScroll.current) > 24) setPopup(null);
  };
  // 抬起鼠标的那一刻就取选区：PDF.js 在 document 的 pointerup 上把它的 endOfContent 挪回各页末尾，
  // WebKit 跟着把跨页的选区改掉（第 7 期在真窗口里看到工具条出不来）。点颜色时照这一刻的样子放回去
  const selSnap = useRef<{ sc: Node; so: number; ec: Node; eo: number } | null>(null);
  const onPointerUp = () => {
    if (tool !== "select") return;
    const show = (b: ReturnType<AppMarks["selectionBox"]> | undefined) => {
      if (!b) return setPopup(null);
      const at = lastLine() ?? { x: b.client.left + b.client.width / 2, y: b.client.bottom };
      setPopup({ ...at, text: b.text, page: b.page, last: b.last });
    };
    const now = marks.current?.selectionBox() ?? null;
    const r = now ? document.getSelection()?.getRangeAt(0) : null;
    selSnap.current = r ? { sc: r.startContainer, so: r.startOffset, ec: r.endContainer, eo: r.endOffset } : null;
    popupScroll.current = containerRef.current?.scrollTop ?? 0;
    show(now);
    // 再看一眼：点在选区里会在这之后才收起选区；跨页的被 PDF.js 改掉了就留着刚才那一刻的
    setTimeout(() => {
      const later = marks.current?.selectionBox() ?? null;
      if (later) show(later);
      else if (!now || now.page === now.last) {
        selSnap.current = null;
        show(null);
      }
    }, 0);
  };
  // 工具条放在选区最后一行下面：跨页的选区在 WebKit 里外框一直到下一页底（PDF.js 的 endOfContent 撑满整页），按外框会放到窗口外
  const lastLine = (): { x: number; y: number } | null => {
    const sel = document.getSelection();
    const r = sel?.rangeCount ? sel.getRangeAt(0) : null;
    const lines = r ? Array.from(r.getClientRects()).filter((x) => x.width > 0.5 && x.height > 2 && x.height < 120) : [];
    const last = lines[lines.length - 1];
    return last ? { x: last.left + last.width / 2, y: last.bottom } : null;
  };
  const restoreSelection = () => {
    const s = selSnap.current;
    if (!s || !s.sc.isConnected || !s.ec.isConnected) return;
    try {
      const r = document.createRange();
      r.setStart(s.sc, s.so);
      r.setEnd(s.ec, s.eo);
      const sel = document.getSelection();
      sel?.removeAllRanges();
      sel?.addRange(r);
    } catch {
      // 节点变了：照现在的选区
    }
  };
  const fromPopup = (kind: "highlight" | "underline" | "strikeout", c: string) => {
    restoreSelection();
    selSnap.current = null;
    marks.current?.setStyle({ color: c });
    const d = marks.current?.fromSelection(kind);
    marks.current?.setStyle({ color });
    setPopup(null);
    if (d) void create({ ...d, color: c });
  };

  // ---- 键盘 ----
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (dialogRef.current) return;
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
        if (placing) {
          void v?.select("select").catch(() => {});
          setPlacing(false);
        } else if (popup) {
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
  }, [popup, tool, selected, remove, page.n, pages, placing]);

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
    const path = await api.pickSavePath("导出带标注的 PDF", `${title}（带标注）.pdf`);
    if (!path) return;
    // 导出完「预览」自己打开，不弹通知
    await mutate(() => api.annotationsExport(attachmentId, path, true, pw.current));
  };

  // ---- 第 5 期：另存成新附件、签名、密码 ----
  const onClose = async () => {
    if (dirty && !(await ui.confirm({ title: pending.signed ? "丢掉没存的签名？" : "丢掉没存的表单？", confirm: "丢掉", danger: true }))) return;
    close();
  };
  const onShowItem = async (id: number) => {
    if (dirty && !(await ui.confirm({ title: "丢掉没存的签名、表单？", confirm: "丢掉", danger: true }))) return;
    showItem(id);
  };
  // 存好了：打开新的那一份（原来那份不动；不弹通知，标题栏已经换成新的那份）
  const opened = (r: Copied) => onOpenAttachment(r.id);
  const saveCopy = async (request: CopyRequest, password = pw.current) => {
    const r = await mutate(() => api.readerSaveCopy(attachmentId, request, password));
    if (r) opened(r);
    return !!r;
  };
  const startOrganize = async () => {
    try {
      setDialog({ kind: "organize", info: await api.readerPdfInfo(attachmentId, pw.current) });
    } catch (e) {
      ui.notify(String(e), "error");
    }
  };
  // 页上的签名、填的表单另存成新附件
  const saveEdits = async () => {
    const v = viewer.current;
    if (!v) return;
    let plan: Plan;
    try {
      const { fields } = await api.readerPdfInfo(attachmentId, pw.current);
      plan = compactPlan(await v.capture(fields));
    } catch (e) {
      return ui.notify(String((e as Error)?.message ?? e), "error");
    }
    const signed = (plan.add ?? []).some((m) => m.kind === "image");
    await saveCopy({ made: signed ? "signed" : "filled", plan, sources: [] });
  };
  const discard = () => void reopen.current?.(pw.current ?? undefined, page.n);
  const placeSignature = async (input: SignatureInput) => {
    setDialog(null);
    setTool("select");
    try {
      await viewer.current?.insertSignature(input);
      setPending((p) => ({ ...p, signed: p.signed + 1 }));
      setPlacing(true);
    } catch (e) {
      ui.notify(String((e as Error)?.message ?? e), "error");
    }
  };
  const lockCopy = async (o: { password: string; restrict: boolean; withMarks: boolean }) => {
    const title = (doc.data?.title || "PDF").replace(/\.pdf$/i, "").replace(/[/:]/g, " ");
    const path = await api.pickSavePath("设密码另存", `${title}（加了密码）.pdf`);
    if (!path) return;
    setDialog(null);
    // 存好访达自己显示出来，不弹通知
    await mutate(() => api.readerLockExport(attachmentId, { path, ...o }, pw.current));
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
  const locks = encrypted ? "有密码" : undefined;
  const moreMenu: MenuEntry[] = [
    { key: "organize", label: "整理页面…", hint: locks, disabled: !!readonly || encrypted || status !== "ready", onPick: () => void startOrganize() },
    { key: "sign", label: "签名…", hint: locks, disabled: !!readonly || encrypted || status !== "ready", onPick: () => setDialog({ kind: "sign" }) },
    { key: "s1", sep: true },
    { key: "export", label: "导出带标注的 PDF…", hint: locks, disabled: encrypted || kb, onPick: () => void exportPdf() },
    { key: "lock", label: "设密码另存…", disabled: status !== "ready" || kb, onPick: () => setDialog({ kind: "lock" }) },
    ...(encrypted ? [{ key: "unlock", label: "去掉密码…", disabled: !!readonly, onPick: () => setDialog({ kind: "unlock" }) }] : []),
    { key: "s2", sep: true },
    { key: "open", label: "用系统程序打开", onPick: openSystem },
  ];

  // 侧栏回答里的编号在这一份里：翻到那一页、亮出那一段（和引用点开同一套）
  const spotlight = async (passage: number) => {
    const v = viewer.current;
    const spot = await api.kbPassageMarks(passage).catch(() => null);
    if (!v || viewer.current !== v || !spot || spot.page < 1 || spot.page > pages) return;
    if (spot.rects.length) v.spotlight(spot.page, spot.rects, { scroll: true });
    else v.goToPage(spot.page);
    setCited(spot.rects.length > 0);
  };

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      {/* 工具栏；标题栏藏在这条下面（titleBarStyle: Overlay）：左边让出红绿灯，整条能拖动窗口 */}
      <div className="rd-bar" data-tauri-drag-region>
        <ToolButton onClick={() => void onClose()} title="返回">
          <ArrowLeft size={15} />
        </ToolButton>
        <ToolButton onClick={() => setLeft((l) => (l ? null : "outline"))} title="目录" active={left !== null}>
          <PanelLeft size={15} />
        </ToolButton>
        <div className="rd-title">
          <b>{doc.data?.title ?? "…"}</b>
          {doc.data?.parent && <button onClick={() => void onShowItem(doc.data!.parent!.id)}>{doc.data.parent.title || "（无标题文献）"}</button>}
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
                <button ref={shapesBtn} className={`rd-btn ${shapeTool ? "is-on" : ""}`} title="形状" aria-label="形状" onClick={() => setMenu(menu === "shapes" ? null : "shapes")}>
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
              title="查找（⌘F）"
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
        <ToolButton onClick={() => setAi((s) => !s)} title="AI（⌘J）" active={ai}>
          <Mark path="icons/ai" className="rd-ai" />
        </ToolButton>
      </div>

      <div className="relative flex min-h-0 flex-1">
        {left && status === "ready" && viewer.current?.document && <Side mode={left} onMode={setLeft} viewer={viewer.current} pages={pages} current={page.n} onGo={go} />}
        <div className="relative min-w-0 flex-1">
          <div ref={containerRef} tabIndex={0} className={`rl-viewer absolute inset-0 overflow-auto outline-none rd-tool-${tool}`} onPointerUp={onPointerUp} onScroll={onViewerScroll}>
            <div ref={innerRef} className="pdfViewer" />
          </div>
          {(status === "loading" || error || locked) && (
            <div className="rd-cover">
              {locked && !error ? (
                <PasswordPrompt key={locked.n} wrong={locked.wrong} onOpen={(p) => void reopen.current?.(p)} onSystem={openSystem} />
              ) : error ? (
                <div className="rd-error">
                  <p className="selectable">{error}</p>
                  <div>
                    <button className="pith-button pith-button--quiet" onClick={openSystem}>
                      系统程序
                    </button>
                  </div>
                </div>
              ) : (
                <LoaderCircle size={16} className="st-spin" aria-label="在打开" />
              )}
            </div>
          )}
          {cited && (
            <div className="rd-cited">
              引用段落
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
                  if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return;
                  if (e.key === "Enter") runFind(find.query, e.shiftKey ? "previous" : "next");
                  if (e.key === "Escape") closeFind();
                }}
                placeholder="查找"
                className="selectable"
              />
              <span className="num">{!find.query.trim() ? "" : find.pending ? "…" : find.total === 0 ? "0" : `${find.current} / ${find.total}`}</span>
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
          {/* 用工具时不写用法（工具栏上那一格亮着）；摆签名时留一个「Esc 放好」 */}
          {placing && <div className="rd-hint">Esc 放好</div>}
          {dirty && !readonly && status === "ready" && (
            <div className="rd-pending" role="status">
              <span>{[pending.signed && `签名 ${pending.signed}`, pending.form && "表单"].filter(Boolean).join(" · ")} · 未存</span>
              <button className="pith-button pith-button--quiet pith-button--s" onClick={discard}>
                放弃
              </button>
              <button className="pith-button pith-button--s" onClick={() => void saveEdits()}>
                存成新附件
              </button>
            </div>
          )}
        </div>
        {right && (
          <AnnotationList
            list={list}
            readonly={readonly}
            selected={selected}
            fresh={fresh}
            onJump={jump}
            onDelete={(id) => void remove([id])}
            onCopy={(a) => void copy(excerptForCopy(a.text ?? "", pageSpan(a.pageLabel, a.pageIndex, !!a.position?.nextPageRects?.length), a.pageIndex))}
          />
        )}
        {aiUsed && (
          <ReaderAi source={file !== undefined ? { file } : { attachment: attachmentId }} open={ai} close={() => setAi(false)}
            spot={() => ({ page: page.n })} scope={containerRef.current} jump={(id) => void spotlight(id)} />
        )}
      </div>

      {dialog?.kind === "organize" && viewer.current?.document && (
        <Organize viewer={viewer.current} info={dialog.info} onCancel={() => setDialog(null)} onSave={(plan, sources) => saveCopy({ made: "organized", plan, sources }).then((ok) => (ok && setDialog(null), ok))} />
      )}
      {dialog?.kind === "sign" && <SignatureDialog onPick={(input) => void placeSignature(input)} onClose={() => setDialog(null)} />}
      {dialog?.kind === "lock" && <LockDialog hasMarks={list.some((a) => !a.isExternal)} onSave={(o) => void lockCopy(o)} onClose={() => setDialog(null)} />}
      {dialog?.kind === "unlock" && (
        <UnlockDialog
          initial={pw.current ?? ""}
          onSave={(p) => {
            setDialog(null);
            void saveCopy({ made: "unlocked", plan: {}, sources: [] }, p);
          }}
          onClose={() => setDialog(null)}
        />
      )}
      {popup && (
        <SelectionPopup
          at={popup}
          readonly={readonly}
          color={color}
          onMark={fromPopup}
          onCopy={() => {
            const label = (n: number) => viewer.current?.label(n) ?? String(n);
            void copy(excerptForCopy(popup.text, popup.last > popup.page ? `${label(popup.page)}–${label(popup.last)}` : label(popup.page), popup.page - 1));
            setPopup(null);
          }}
        />
      )}
    </div>
  );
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
            <p className="empty-note rd-empty">没有</p>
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
    const top = at.y + h + 12 > window.innerHeight ? at.y - h - 28 : at.y + 8;
    setPos({ left: Math.max(8, Math.min(at.x - w / 2, window.innerWidth - w - 8)), top: Math.max(8, Math.min(top, window.innerHeight - h - 8)) });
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
