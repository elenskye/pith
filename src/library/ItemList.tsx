import { Fragment, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { ArrowDown, ArrowUp, FileText, Folder, Paperclip, StickyNote } from "lucide-react";
import { api, type ListQuery, type ListRow, type PdfHit, type RowKind, type Target } from "@/shared/ipc";
import { childrenMap, useMutate, useUi } from "@/shared/ui";
import { useRead } from "@/reader/useRead";
import { useMetadata } from "@/metadata/MetadataProvider";
import { scopeKey, type Scope } from "./scope";
import { askPlant } from "./PlantPdfs";
import { NEW_ITEM_TYPES, contentTypeLabel, creatorsSummary, formatTime, itemTypeLabel } from "./labels";
import { offsetsOf, rangeOf, revealTop } from "./window";

export type Selection = { kind: RowKind; id: number };

type Props = {
  scope: Scope;
  tags: string[];
  q: string;
  itemType: string;
  includeChildren: boolean;
  onShowSubcollections: () => void;
  /** 现在画几列（窄了会藏类型、作者）：整行的格子照它跨，多跨一列表格会凭空多出一列 */
  cols?: number;
  selection: Selection[];
  onSelection: (s: Selection[]) => void;
  onImport: () => void;
  /** 页头下面的两栏：范围、类型、搜索；集合（LibraryScreen 给） */
  bars?: React.ReactNode;
  /** 页头右边的进度（联网补全） */
  status?: React.ReactNode;
  /** 入库中的行（2.0.0 第 17 期）：画在表格最上面；有就算列表是空的也出表格 */
  intake?: React.ReactNode;
  intakeCount?: number;
  /** 从别处跳来要看的那一条（LibraryScreen 给）：列表到了就滚到它 */
  reveal?: Selection | null;
};

const same = (a: Selection, b: Selection) => a.kind === b.kind && a.id === b.id;
const keyOf = (s: Selection) => `${s.kind}-${s.id}`;
/** 视口上下多画的像素（约十行） */
const OVERSCAN = 480;
export const targetsOf = (s: Selection[]): Target[] => s.map(({ kind, id }) => ({ kind, id }));

function toQueryScope(s: Scope, includeChildren: boolean): ListQuery["scope"] {
  return s.kind === "collection" ? { kind: "collection", id: s.id, includeChildren } : { kind: s.kind };
}

/** 中间的列表。切换范围时排序、Shift 选的起点清空，表格回到顶上；不整个重建（页头下面的两栏也在这里，重建会让集合的枝桠再长一遍）。
 *  几万条也不卡：表格只画看得见的行（上下各多画一点），上下用两行空白撑出总高（window.ts）。 */
export function ItemList({ scope, tags, q, itemType, includeChildren, onShowSubcollections, selection, onSelection, onImport, bars, status, intake, intakeCount = 0, reveal = null, cols = 4 }: Props) {
  const ui = useUi();
  const mutate = useMutate();
  const { read, openItem, openAttachment } = useRead();
  const metadata = useMetadata();
  const [sort, setSort] = useState<{ key: string; desc: boolean } | null>(null);
  const anchor = useRef<number | null>(null);
  const tableRef = useRef<HTMLDivElement>(null);
  const sk = scopeKey(scope);
  const [shownScope, setShownScope] = useState(sk);
  if (sk !== shownScope) {
    setShownScope(sk);
    setSort(null);
  }
  // 布局阶段就回顶：要在下面「滚到要看的那一条」之前
  useLayoutEffect(() => {
    anchor.current = null;
    tableRef.current?.scrollTo({ top: 0 });
  }, [sk]);

  const query: ListQuery = { scope: toQueryScope(scope, includeChildren), q, tags, itemType: itemType || null, sort: sort?.key ?? null, desc: sort?.desc ?? false };
  const items = useQuery({ queryKey: ["items", query], queryFn: () => api.itemsList(query), placeholderData: (prev) => prev });
  const rows = useMemo(() => items.data ?? [], [items.data]);
  const trash = scope.kind === "trash";
  const title = { all: "全部文献", unfiled: "未分类", missing: "文件缺失", duplicates: "可能重复", review: "待确认的补全", trash: "回收站" }[scope.kind as string] ?? (scope.kind === "collection" ? scope.name : "");
  const filtered = q !== "" || tags.length > 0 || itemType !== "";
  const collections = useQuery({ queryKey: ["collections"], queryFn: api.collectionsList, enabled: scope.kind === "collection" });
  // 集合本身没有文献时，看子集合里有没有（Zotero 的父集合常常只用来分组）
  const inSubcollections = useMemo(() => {
    if (scope.kind !== "collection" || !collections.data) return 0;
    const kids = childrenMap(collections.data);
    const stack = [...(kids.get(scope.id) ?? [])];
    let n = 0;
    while (stack.length) {
      const c = stack.pop()!;
      n += c.itemCount;
      stack.push(...(kids.get(c.id) ?? []));
    }
    return n;
  }, [scope, collections.data]);

  // 列表变了：去掉已经不在列表里的选择
  useEffect(() => {
    if (!items.data) return;
    const have = new Set(items.data.map(keyOf));
    const kept = selection.filter((s) => have.has(keyOf(s)));
    if (kept.length !== selection.length) onSelection(kept);
  }, [items.data]); // eslint-disable-line react-hooks/exhaustive-deps

  const selected = useMemo(() => new Set(selection.map(keyOf)), [selection]);

  // ---- 窗口化：每行多高（量过的记下来，没量过的按同类的估）、画哪几行 ----
  const measured = useRef(new Map<string, number>());
  const est = useRef({ row: 48, hit: 84, grp: 27 });
  const [measureTick, setMeasureTick] = useState(0);
  // 每行前面有没有「第几组」那一行、下面有没有 PDF 命中那一行：高不一样
  const blocks = useMemo(() => rows.map((it, i) => ({ grp: it.group !== undefined && rows[i - 1]?.group !== it.group, hit: !!it.pdfHit })), [rows]);
  const heightKey = (i: number) => `${keyOf(rows[i])}${blocks[i].grp ? "g" : ""}${blocks[i].hit ? "h" : ""}`;
  const offsets = useMemo(() => {
    const e = est.current;
    const h = new Float64Array(rows.length);
    for (let i = 0; i < rows.length; i++) h[i] = measured.current.get(heightKey(i)) ?? (blocks[i].grp ? e.grp : 0) + (blocks[i].hit ? e.hit : e.row);
    return offsetsOf(h);
  }, [rows, blocks, measureTick]); // eslint-disable-line react-hooks/exhaustive-deps
  // view：视口在列表里的位置（0 是第一行的上沿）；geo：第一行在滚动内容里的位置、吸顶表头的高
  const [view, setView] = useState({ top: 0, height: 800 });
  const geo = useRef({ base: 0, head: 38 });
  const offsetsRef = useRef(offsets);
  const range = rangeOf(offsets, view.top, view.height, OVERSCAN);
  const rangeRef = useRef(range);
  rangeRef.current = range;

  /** 量第一行在哪、表头多高；读 PDF 时文献库藏着（量不到）交回 false */
  const measureGeo = useCallback(() => {
    const el = tableRef.current;
    if (!el || el.clientHeight === 0) return false;
    const pad = el.querySelector<HTMLElement>("tr[data-pad='top']");
    if (!pad) return false;
    geo.current = {
      base: pad.getBoundingClientRect().top - el.getBoundingClientRect().top + el.scrollTop,
      head: el.querySelector("thead")?.getBoundingClientRect().height ?? 0,
    };
    return true;
  }, []);
  /** 滚了、尺寸变了：要画的行变了才重画 */
  const sync = useCallback(() => {
    const el = tableRef.current;
    if (!el || !measureGeo()) return;
    const top = el.scrollTop - geo.current.base;
    const height = el.clientHeight;
    const r = rangeOf(offsetsRef.current, top, height, OVERSCAN);
    if (r.start !== rangeRef.current.start || r.end !== rangeRef.current.end) setView({ top, height });
  }, [measureGeo]);
  /** 让第 i 行露出来（center：放到中间）；文献库藏着量不到时交回 false */
  const revealRow = useCallback(
    (i: number, center = false) => {
      const el = tableRef.current;
      if (!el || !measureGeo()) return false;
      const t = revealTop(offsetsRef.current, i, el.scrollTop, el.clientHeight, geo.current.base, geo.current.head, center);
      if (t !== null) el.scrollTop = t;
      return true;
    },
    [measureGeo],
  );
  // 刚跳去的那一条：它上面的行是估的高，画出来量过以后再对一次位置。只在跳完的半秒里对（过后站主自己在滚，不拽回去）
  const settle = useRef<{ sel: Selection; until: number } | null>(null);

  // 每次画完：量画出来的行，和记的不一样就记下重算；再看要画的行对不对
  useLayoutEffect(() => {
    offsetsRef.current = offsets;
    const el = tableRef.current;
    if (!el || el.clientHeight === 0) return;
    const e = est.current;
    let changed = false;
    const near = (a: number, b: number) => Math.abs(a - b) <= 0.5;
    for (const tr of el.querySelectorAll<HTMLElement>("tbody tr[data-row]")) {
      const i = Number(tr.dataset.row);
      if (!rows[i]) continue;
      let h = tr.getBoundingClientRect().height;
      if (h <= 0) continue;
      if (blocks[i].grp) {
        const g = tr.previousElementSibling;
        const gh = g?.classList.contains("grp") ? g.getBoundingClientRect().height : 0;
        h += gh;
        if (gh > 0 && !near(e.grp, gh)) e.grp = gh;
      } else if (blocks[i].hit) {
        if (!near(e.hit, h)) e.hit = h;
      } else if (!near(e.row, h)) e.row = h;
      const k = heightKey(i);
      const old = measured.current.get(k);
      if (old === undefined || !near(old, h)) {
        measured.current.set(k, h);
        if (!near(offsets[i + 1] - offsets[i], h)) changed = true;
      }
    }
    if (changed) setMeasureTick((t) => t + 1);
    else sync();
    const s = settle.current;
    if (s) {
      const i = rows.findIndex((r) => same(r, s.sel));
      const drawn = i >= rangeRef.current.start && i < rangeRef.current.end;
      if (i < 0 || performance.now() > s.until) settle.current = null;
      else if (drawn && !changed) {
        revealRow(i, true);
        settle.current = null;
      }
    }
  });
  // 视口变高变矮、表格上面入库的行变了：重看要画哪几行
  const hasTable = !!items.data && (rows.length > 0 || intakeCount > 0) && !items.error;
  useEffect(() => {
    const el = tableRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      setShown(el.clientHeight > 0);
      sync();
    });
    ro.observe(el);
    const table = el.querySelector("table");
    if (table) ro.observe(table);
    return () => ro.disconnect();
  }, [sync, hasTable]);

  // 要看的那一条（从别处跳来、刚新建的）：等这次的列表到了，滚到它；列表里没有就算了
  const [pending, setPending] = useState<Selection | null>(null);
  useEffect(() => {
    if (reveal) setPending(reveal);
  }, [reveal]);
  // 文献库藏着（在读 PDF）时滚不了：等它露出来再滚
  const [shown, setShown] = useState(true);
  useLayoutEffect(() => {
    if (!pending || !items.data || items.isPlaceholderData) return;
    const i = rows.findIndex((r) => same(r, pending));
    if (i >= 0) {
      if (!revealRow(i, true)) return;
      settle.current = { sel: pending, until: performance.now() + 500 };
      setPending(null);
    } else if (!items.isFetching) setPending(null);
  }, [pending, rows, items.data, items.isPlaceholderData, items.isFetching, revealRow, shown]);

  const click = (i: number, e: React.MouseEvent) => {
    const row = rows[i];
    const sel = { kind: row.kind, id: row.id };
    if (e.metaKey || e.ctrlKey) {
      onSelection(selection.some((s) => same(s, sel)) ? selection.filter((s) => !same(s, sel)) : [...selection, sel]);
      anchor.current = i;
    } else if (e.shiftKey && anchor.current !== null) {
      const [a, b] = [Math.min(anchor.current, i), Math.max(anchor.current, i)];
      onSelection(rows.slice(a, b + 1).map((r) => ({ kind: r.kind, id: r.id })));
    } else {
      onSelection([sel]);
      anchor.current = i;
    }
  };

  const trashSelected = async (sel: Selection[]) => {
    const targets = targetsOf(sel);
    if (targets.length === 0) return;
    const r = await mutate(() => api.trashMove(targets));
    if (r !== undefined) onSelection([]);
  };

  const deleteForever = async (sel: Selection[]) => {
    const ok = await ui.confirm({
      title: `永久删除 ${sel.length} 项？`,
      confirm: "永久删除",
      danger: true,
    });
    if (!ok) return;
    const r = await mutate(() => api.trashDelete(targetsOf(sel)));
    if (r) onSelection([]);
  };

  const onKey = (e: React.KeyboardEvent) => {
    if ((e.target as HTMLElement).tagName === "INPUT") return;
    const idx = selection.length > 0 ? rows.findIndex((r) => same(r, selection[selection.length - 1])) : -1;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const next = Math.min(rows.length - 1, Math.max(0, idx + (e.key === "ArrowDown" ? 1 : -1)));
      if (rows[next]) {
        onSelection([{ kind: rows[next].kind, id: rows[next].id }]);
        anchor.current = next;
        revealRow(next);
      }
    } else if ((e.key === "Backspace" || e.key === "Delete") && selection.length > 0 && !trash) {
      e.preventDefault();
      trashSelected(selection);
    } else if (e.key === "a" && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      onSelection(rows.map((r) => ({ kind: r.kind, id: r.id })));
    }
  };

  const rowMenu = (e: React.MouseEvent, i: number) => {
    const row = rows[i];
    let sel = selection;
    if (!selection.some((s) => same(s, row))) {
      sel = [{ kind: row.kind, id: row.id }];
      onSelection(sel);
      anchor.current = i;
    }
    const n = sel.length;
    const items = sel.filter((s) => s.kind === "item");
    if (trash) {
      ui.menu(e, [
        { label: `恢复${n > 1 ? ` ${n} 项` : ""}`, onClick: () => mutate(() => api.trashRestore(targetsOf(sel))).then((r) => r !== undefined && onSelection([])) },
        "-",
        { label: "永久删除…", danger: true, onClick: () => deleteForever(sel) },
      ]);
      return;
    }
    const taggable = sel.filter((s) => s.kind !== "collection");
    ui.menu(e, [
      ...(n === 1 && row.kind === "attachment"
        ? [
            { label: "阅读 / 打开", onClick: () => void openAttachment(row.id) },
            { label: "用系统程序打开", onClick: () => mutate(() => api.attachmentsOpen(row.id)) },
            "-" as const,
          ]
        : []),
      ...(n === 1 && row.kind === "item" && row.attachments > 0 ? [{ label: "阅读 PDF", onClick: () => void openItem(row.id) }, "-" as const] : []),
      // 选中的文献的 PDF、选中的独立 PDF 种进知识库（1.2.0 第 3 期）
      ...(sel.some((s) => s.kind === "item" || s.kind === "attachment")
        ? [
            {
              label: "种进知识库…",
              onClick: () => {
                const its = sel.filter((s) => s.kind === "item").map((s) => s.id);
                const atts = sel.filter((s) => s.kind === "attachment").map((s) => s.id);
                askPlant({ title: n > 1 ? `这 ${n} 项` : "这一条", items: its, attachments: atts });
              },
            },
          ]
        : []),
      {
        label: "添加到集合…",
        onClick: async () => {
          const cid = await ui.pickCollection({ title: `把 ${n} 项添加到集合`, confirm: "添加" });
          if (cid) await mutate(() => api.collectionsAdd(cid, targetsOf(sel)));
        },
      },
      ...(scope.kind === "collection"
        ? [{ label: `从「${scope.name}」移除`, onClick: () => mutate(() => api.collectionsRemove(scope.id, targetsOf(sel))) }]
        : []),
      {
        label: "添加标签…",
        disabled: taggable.length === 0,
        onClick: async () => {
          const name = await ui.prompt({ title: `给 ${taggable.length} 项添加标签`, label: "标签名", confirm: "添加" });
          if (name) await mutate(() => api.tagsAdd(targetsOf(taggable), name));
        },
      },
      ...(scope.kind === "duplicates" && items.length >= 2
        ? ["-" as const, { label: "不是重复", onClick: () => mutate(() => api.duplicatesDismiss(items.map((s) => s.id))) }]
        : []),
      "-",
      { label: `移到回收站${n > 1 ? `（${n} 项）` : ""}`, danger: true, onClick: () => trashSelected(sel) },
    ]);
  };

  const newMenu = (e: React.MouseEvent) => {
    const cid = scope.kind === "collection" ? scope.id : null;
    ui.menu(e, [
      ...NEW_ITEM_TYPES.map((t) => ({
        label: `新建${itemTypeLabel(t)}`,
        onClick: async () => {
          const id = await mutate(() => api.itemsCreate(t, cid));
          if (id !== undefined) {
            onSelection([{ kind: "item", id }]);
            setPending({ kind: "item", id });
          }
        },
      })),
      {
        label: "按 DOI / ISBN 添加…",
        onClick: async () => {
          const ids = await metadata.addByIdentifier(cid);
          if (ids?.length) {
            onSelection(ids.map((id) => ({ kind: "item" as const, id })));
            setPending({ kind: "item", id: ids[0] });
          }
        },
      },
      {
        label: "入库文件…",
        onClick: async () => {
          const paths = await api.pickIntakeFiles();
          if (paths.length) await mutate(() => api.intakeAdd({ paths }));
        },
      },
      "-",
      {
        label: "添加独立附件…",
        onClick: async () => {
          const path = await api.pickAnyFile("添加附件");
          if (!path) return;
          const id = await mutate(() => api.attachmentsAdd(null, path));
          if (id !== undefined) {
            if (cid) await mutate(() => api.collectionsAdd(cid, [{ kind: "attachment", id }]));
            onSelection([{ kind: "attachment", id }]);
            setPending({ kind: "attachment", id });
          }
        },
      },
    ]);
  };

  const emptyTrash = async () => {
    const ok = await ui.confirm({
      title: `清空回收站（${rows.length} 项）？`,
      confirm: "清空",
      danger: true,
    });
    if (ok) {
      const r = await mutate(api.trashEmpty);
      if (r) onSelection([]);
    }
  };

  const header = (key: string, label: string, cls: string) => {
    const activeKey = sort?.key ?? (q ? "relevance" : "added");
    const on = activeKey === key;
    return (
      <th className={cls}>
        <button
          onClick={() => setSort(on && sort ? { key, desc: !sort.desc } : { key, desc: key === "added" || key === "year" })}
          className={`flex items-center gap-0.5 hover:text-foreground ${on ? "text-foreground" : ""}`}
        >
          {label}
          {on && sort && (sort.desc ? <ArrowDown size={11} /> : <ArrowUp size={11} />)}
        </button>
      </th>
    );
  };

  return (
    <section className="flex min-h-0 min-w-0 flex-1 flex-col">
      <p className="page-count num">{items.data ? `${rows.length} 条` : " "}</p>
      <div className="lib-head">
        <h1 className="page-h1 truncate">{scope.kind === "all" ? "文献库" : title}</h1>
        <div className="lib-acts">
          {status}
          {trash ? (
            <button onClick={emptyTrash} disabled={rows.length === 0} className="pith-link is-danger disabled:opacity-40">
              清空回收站
            </button>
          ) : (
            <button onClick={newMenu} className="pith-link">
              ＋ 新建
            </button>
          )}
        </div>
      </div>
      {bars}

      <div ref={tableRef} tabIndex={0} onKeyDown={onKey} onScroll={sync} className="lib-table min-h-0 flex-1 overflow-y-auto outline-none">
        {items.error ? (
          <p className="selectable p-6 text-destructive">{String(items.error)}</p>
        ) : items.data && rows.length === 0 && intakeCount === 0 ? (
          <Empty scope={scope} filtered={filtered} onImport={onImport} inSubcollections={includeChildren ? 0 : inSubcollections} onShowSubcollections={onShowSubcollections} />
        ) : (
          <table className="w-full table-fixed border-collapse">
            <thead>
              <tr className="border-b">
                {header("title", "题名", "pl-4")}
                {header("creator", "作者", "w-48 col-a")}
                {trash ? header("added", "删除于", "w-32") : header("year", "年份", "w-16")}
                {header("type", "类型", "w-28 col-t")}
              </tr>
            </thead>
            <tbody>
              {intake}
              <Pad at="top" height={offsets[range.start]} cols={cols} />
              {rows.slice(range.start, range.end).map((it, j) => {
                const i = range.start + j;
                const active = selected.has(keyOf(it));
                const groupStart = blocks[i].grp;
                return (
                  <Fragment key={keyOf(it)}>
                    {groupStart && (
                      <tr className="grp">
                        <td colSpan={cols}>
                          第 {(it.group ?? 0) + 1} 组 · {it.groupReason}
                        </td>
                      </tr>
                    )}
                    <tr
                      data-row={i}
                      onClick={(e) => click(i, e)}
                      onDoubleClick={() => {
                        // 双击：文献打开它的 PDF，附件能读就读、否则交给系统程序（回收站里也能看）
                        if (it.kind === "item") void openItem(it.id);
                        else if (it.kind === "attachment") void openAttachment(it.id);
                      }}
                      onContextMenu={(e) => rowMenu(e, i)}
                      className={`${active ? "is-on" : ""} ${it.pdfHit ? "has-hit" : ""}`}
                    >
                      <td className="ti">
                        <div className="flex min-w-0 items-center gap-3">
                          <i className="sp" style={{ background: spine(it) }} />
                          <KindIcon row={it} />
                          <b className="truncate">{it.title || <span className="text-muted-foreground">（无标题）</span>}</b>
                          <Badges row={it} />
                        </div>
                        {it.pdfHit && <PdfHitLine hit={it.pdfHit} onOpen={() => read(it.pdfHit!.attachmentId, it.pdfHit!.page)} />}
                      </td>
                      <td className="c col-a truncate">{creatorsSummary(it.firstCreator, it.creatorCount)}</td>
                      <td className="c truncate tabular-nums">{trash ? formatTime(it.deletedAt) : (it.year ?? "")}</td>
                      <td className="c f col-t truncate">{typeLabel(it)}</td>
                    </tr>
                  </Fragment>
                );
              })}
              <Pad at="bottom" height={offsets[rows.length] - offsets[range.end]} cols={cols} />
            </tbody>
          </table>
        )}
      </div>
    </section>
  );
}

/** 撑出没画的行的高：不画线、不随悬停变色（行的样式在 app.css 的 .lib-table tbody tr 上，这里用行内样式盖掉） */
function Pad({ at, height, cols }: { at: "top" | "bottom"; height: number; cols: number }) {
  if (at === "bottom" && height <= 0) return null;
  const h = Math.max(0, height);
  return (
    <tr data-pad={at} aria-hidden="true" style={{ height: h, border: "none", background: "none" }}>
      <td colSpan={cols} style={{ height: h, padding: 0 }} />
    </tr>
  );
}

/** 搜索命中 PDF 里的字：第几页（有印刷页码写印刷的）、那一页里的一句；点开阅读器到那一页 */
function PdfHitLine({ hit, onOpen }: { hit: PdfHit; onOpen: () => void }) {
  const page = hit.label && hit.label !== String(hit.page) ? hit.label : String(hit.page);
  return (
    <button
      className="lib-hit"
      onClick={(e) => {
        e.stopPropagation();
        onOpen();
      }}
      onDoubleClick={(e) => e.stopPropagation()}
    >
      <span className="num">第 {page} 页</span>
      <span className="lib-hit-s">{hit.snippet}</span>
      {hit.pages > 1 && <em className="num">另 {hit.pages - 1} 页</em>}
    </button>
  );
}

/** 书脊的颜色：按类型从方案的几种颜色里取 */
function spine(r: ListRow): string {
  if (r.kind !== "item") return "var(--color-line-2)";
  const t = r.itemType ?? "";
  if (t === "book" || t === "bookSection") return "var(--color-accent-text)";
  if (t === "journalArticle" || t === "magazineArticle" || t === "newspaperArticle") return "var(--color-second)";
  if (t === "thesis" || t === "report") return "color-mix(in srgb, var(--color-gold) 70%, var(--color-text-3))";
  return "var(--color-text-3)";
}

function typeLabel(r: ListRow): string {
  switch (r.kind) {
    case "item":
      return itemTypeLabel(r.itemType ?? "");
    case "attachment":
      return contentTypeLabel(r.itemType);
    case "note":
      return "笔记";
    case "collection":
      return "集合";
  }
}

function KindIcon({ row }: { row: ListRow }) {
  const cls = "shrink-0 text-muted-foreground";
  if (row.kind === "attachment") return <FileText size={14} className={cls} />;
  if (row.kind === "note") return <StickyNote size={14} className={cls} />;
  if (row.kind === "collection") return <Folder size={14} className={cls} />;
  return null;
}

/** 子附件个数（回形针）与缺失文件提示 */
function Badges({ row }: { row: ListRow }) {
  return (
    <>
      {row.kind === "item" && row.attachments > 0 && (
        <span className="flex shrink-0 items-center text-muted-foreground" title={`${row.attachments} 个附件`}>
          <Paperclip size={12} />
          {row.attachments > 1 && <span className="t-tiny tabular-nums">{row.attachments}</span>}
        </span>
      )}
      {row.missingFiles > 0 && (
        <span className="issue-tag">
          文件缺失
        </span>
      )}
    </>
  );
}

function Empty({
  scope,
  filtered,
  onImport,
  inSubcollections,
  onShowSubcollections,
}: {
  scope: Scope;
  filtered: boolean;
  onImport: () => void;
  inSubcollections: number;
  onShowSubcollections: () => void;
}) {
  // 空的时候不写话（页头的「0 条」就够）；只留能做的事：看子集合里的、去导入
  if (filtered) return null;
  if (scope.kind === "collection" && inSubcollections > 0)
    return (
      <Centered>
        <button onClick={onShowSubcollections} className="pith-button pith-button--quiet">
          显示子集合 <span className="num">{inSubcollections}</span>
        </button>
      </Centered>
    );
  if (scope.kind !== "all") return null;
  return (
    <Centered>
      <button onClick={onImport} className="pith-button pith-sweep">
        导入 <i className="ar not-italic">→</i>
      </button>
    </Centered>
  );
}

function Centered({ children }: { children?: React.ReactNode }) {
  return <div className="empty">{children}</div>;
}
