import { useEffect, useLayoutEffect, useRef, useState, type FormEvent, type KeyboardEvent, type ReactNode } from "react";
import { ChevronRight, Minus, Plus } from "lucide-react";
import { Mark } from "@/shared/marks";
import { useNav } from "@/app/nav";
import { api, type ImportRow, type MapExportFormat, type MapSource } from "@/shared/ipc";
import { Modal } from "@/shared/ui";
import type { MapContext, MapEditor, MapHit } from "./editor";
import { MapFormat, StructureButtons } from "./MapFormat";
import { FindPassages, HangSources, SourceChips } from "./MapSources";
import { useMapDocument } from "./source";
import type { Point } from "./xmind";
import "@/styles/tmap.css";

type Page = "topic" | "markers" | "insert" | "annotation" | "blank" | "export";
type Menu = { hit: MapContext; at: Point; canvas: Point; page: Page };
type Field = { type: "链接" | "备注" | "标签" | "改字"; hit: MapHit; at: Point; value: string };
type Find = { map: MapEditor; uid: string; title: string; at: Point };
type MenuItem = { label: string; run(): void; disabled?: boolean; danger?: boolean; checked?: boolean; shortcut?: string; icon?: ReactNode; more?: boolean };
const sideKey = "pith.map.side";
const formats: [MapExportFormat, string][] = [["xmind", ".xmind"], ["mm", ".mm"], ["opml", "OPML"], ["md", "Markdown"]];

export default function MapScreen() {
  const el = useRef<HTMLDivElement>(null);
  const menuEl = useRef<HTMLDivElement>(null);
  const fieldEl = useRef<HTMLFormElement>(null);
  const pickEl = useRef<HTMLButtonElement>(null);
  const exportEl = useRef<HTMLButtonElement>(null);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [field, setField] = useState<Field | null>(null);
  const [popup, setPopup] = useState<"pick" | "export" | null>(null);
  const [imports, setImports] = useState<ImportRow[] | null>(null);
  const [catalog, setCatalog] = useState<{ candidates: MapSource[]; status: "loading" | "ready" | "failed" }>({ candidates: [], status: "loading" });
  const [catalogRequest, refreshCatalog] = useState(0);
  const [hang, setHang] = useState<MapEditor | null>(null);
  const [find, setFind] = useState<Find | null>(null);
  const [renaming, setRenaming] = useState(false);
  const [invalid, setInvalid] = useState(false);
  const [side, setSide] = useState(() => {
    const saved = localStorage.getItem(sideKey);
    return saved === null ? !matchMedia("(max-width: 820px)").matches : saved === "open";
  });
  const nav = useNav();
  const docs = useMapDocument(el, nav.say, (hit, at, canvas) => {
    setPopup(null);
    setField(null);
    setFind(null);
    setMenu({ hit, at, canvas, page: hit.kind === "topic" || hit.kind === "blank" ? hit.kind : "annotation" });
  });
  const { maps, name, current, selection, busy, active } = docs;
  const map = active.current?.editor;
  const label = current && current.sheets.length > 1 ? `${name} · ${current.sheets[current.sheet]}` : name;
  const books = map?.sources.map((key, index) => ({ key, number: index + 1,
    title: catalog.candidates.find((source) => source.key === key)?.title ?? key.slice(key.indexOf(":") + 1),
  })) ?? [];
  const hasBooks = !!books.length;

  useLayoutEffect(() => { active.current?.editor.fitIfUnmoved(); }, [side, active]);

  useEffect(() => {
    if (!map) return;
    let stale = false;
    setCatalog((load) => ({ ...load, status: "loading" }));
    void api.mapSourceCandidates().then((candidates) => {
      if (!stale) setCatalog({ candidates, status: "ready" });
    }).catch(() => {
      if (!stale) setCatalog((load) => ({ ...load, status: "failed" }));
    });
    return () => { stale = true; };
  }, [map, catalogRequest]);

  useEffect(() => {
    setFind(null);
    setHang(null);
  }, [busy, map]);

  useEffect(() => { if (!hasBooks) setFind(null); }, [hasBooks]);

  useLayoutEffect(() => {
    const floating = field ? fieldEl.current : menuEl.current;
    if (!floating) return;
    const position = () => {
      const trigger = (popup === "pick" ? pickEl.current : popup === "export" ? exportEl.current : null)?.getBoundingClientRect();
      const at = (field ?? menu)?.at ?? (trigger && { x: trigger.left, y: trigger.bottom + 4 });
      if (!at) return;
      if (trigger) floating.style.minWidth = `${Math.max(180, trigger.width)}px`;
      const margin = parseFloat(getComputedStyle(floating).getPropertyValue("--tm-menu-inset"));
      floating.style.left = `${Math.max(margin, Math.min(at.x, innerWidth - floating.offsetWidth - margin))}px`;
      floating.style.top = `${Math.max(margin, Math.min(at.y, innerHeight - floating.offsetHeight - margin))}px`;
    };
    position();
    if (!field && !floating.contains(document.activeElement)) floating.querySelector<HTMLButtonElement>("button:enabled")?.focus({ preventScroll: true });
    window.addEventListener("resize", position);
    return () => window.removeEventListener("resize", position);
  }, [menu, field, popup, maps]);

  useEffect(() => {
    if (!menu && !field && !popup) return;
    const outside = (event: PointerEvent) => {
      if (event.target instanceof Element && event.target.closest(".tm-menu, .tm-field, .tm-picker")) return;
      setMenu(null);
      setField(null);
      setPopup(null);
    };
    window.addEventListener("pointerdown", outside, true);
    return () => window.removeEventListener("pointerdown", outside, true);
  }, [menu, field, popup]);

  const close = () => {
    setMenu(null);
    setField(null);
    setPopup(null);
    setFind(null);
    map?.focus();
  };
  const openHang = () => {
    if (!map) return;
    close();
    refreshCatalog((count) => count + 1);
    setHang(map);
  };
  const toggleSource = (key: string) => map?.highlightSource(map.highlightedSource === key ? undefined : key);
  const startImport = () => { close(); docs.importMaps(setImports); };
  const closeImport = () => {
    if (!imports) return;
    setImports(null);
    docs.finishImport(imports);
  };
  const startExport = (format: MapExportFormat) => { close(); docs.exportMap(format); };
  const editField = (type: Field["type"], value: string) => {
    if (!menu || menu.hit.kind === "blank") return;
    setInvalid(false);
    setField({ type, value, hit: menu.hit, at: menu.at });
    setMenu(null);
  };
  const submitField = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!field || !map) return;
    const value = String(new FormData(event.currentTarget).get("value") ?? "");
    if (field.type === "链接" && !map.setLink(value, field.hit.id)) { setInvalid(true); return; }
    if (field.type === "备注") map.setNote(value, field.hit.id);
    if (field.type === "标签") map.setLabels(value.split(/[、\n]/), field.hit.id);
    if (field.type === "改字") map.setAnnotationTitle(field.hit, value.trim());
    close();
  };

  const topicId = menu?.hit.kind === "topic" ? menu.hit.id : undefined;
  const topic = selection.find(({ uid }) => uid === topicId);
  const pickImage = async (id: string) => {
    try {
      const path = await api.mapPickImage();
      if (path && active.current?.editor === map) await map?.insertImage({ path }, id);
    } catch (error) { nav.say(String(error)); }
  };
  let groups: MenuItem[][] = [];
  if (menu) {
    const next = (page: Page) => () => setMenu({ ...menu, page });
    const action = (run: () => void) => () => { close(); run(); };
    const hit = menu.hit;
    const sourceActions: MenuItem[] = [];
    if (map && topic) {
      if (!hasBooks) sourceActions.push({ label: "挂原文…", run: openHang });
      else if (!map.isSummary(topic.uid)) sourceActions.push({ label: "搜原文…", run: action(() => {
        const rect = map.topicRect(topic.uid);
        const stage = el.current?.getBoundingClientRect();
        if (rect && stage) setFind({ map, uid: topic.uid, title: topic.title, at: { x: rect.right - stage.left + 12, y: rect.top - stage.top - 8 } });
      }) });
      if (topic.refs.length) sourceActions.push({ label: "摘掉原文编号", run: action(() => map.clearRefs(topic.uid)) });
    }
    if (menu.page === "export") {
      groups = [formats.map(([format, label]) => ({ label, run: () => startExport(format) }))];
    } else if (hit.kind === "blank") {
      groups = [[
        { label: "新建导图", run: action(() => docs.create(map?.structure ?? "right")) },
        { label: "导入 .xmind", run: startImport },
        { label: "导出", more: true, disabled: !map, run: next("export") },
        ...(map ? [{ label: "挂原文…", run: openHang }] : []),
      ]];
      if (map) groups.push([
        { label: "加游离主题", run: action(() => map.addDetached(menu.canvas)) },
        { label: "改名", run: action(() => setRenaming(true)) },
        { label: "删掉这张导图", danger: true, run: action(docs.remove) },
      ], [{ label: "看全", run: action(() => map.fit()) }]);
    } else if (map && menu.page === "annotation") {
      groups = [[{ label: "改字", run: () => editField("改字", map.annotationTitle(hit) ?? "") }],
        [{ label: "删掉", danger: true, run: action(() => map.removeAnnotation(hit)) }]];
    } else if (map && menu.page === "markers" && topic) {
      groups = [[
        { label: "问号", checked: selection.every(({ markers }) => markers.includes("symbol-question")), icon: <Mark path="markers/question" />, run: action(() => map.toggleMarker("symbol-question")) },
        { label: "星", checked: selection.every(({ markers }) => markers.includes("star-purple")), icon: <Mark path="markers/star" />, run: action(() => map.toggleMarker("star-purple")) },
      ]];
    } else if (map && menu.page === "insert" && topic) {
      groups = [[
        { label: "图片", run: action(() => { void pickImage(topic.uid); }) },
        { label: "链接", run: () => editField("链接", topic.href ?? "") },
        { label: "备注", run: () => editField("备注", topic.note ?? "") },
        { label: "标签", run: () => editField("标签", topic.labels.join("、")) },
      ], map.hasImage(topic.uid) ? [{ label: "移除图片", run: action(() => { void map.insertImage(null, topic.uid); }) }] : []];
    } else if (map && topic && selection.length > 1) {
      const foldable = selection.filter((item) => item.childCount);
      groups = [[
        ...(foldable.length ? [{ label: foldable.some((item) => !item.folded) ? "收起" : "展开", shortcut: "空格", run: action(() => map.toggleFold()) }] : []),
      ], sourceActions, [
        { label: "概要", disabled: !map.canAddAnnotation(), run: action(() => map.addSummary()) },
        { label: "外框", disabled: !map.canAddAnnotation(), run: action(() => map.addBoundary()) },
        { label: "标记", more: true, run: next("markers") },
      ], [{ label: "删掉", shortcut: "Delete", danger: true, run: action(() => map.remove()) }]];
    } else if (map && topic) {
      const summary = map.isSummary(topic.uid);
      groups = [[
        ...(summary ? [] : [
          { label: "子主题", shortcut: "Tab", run: action(() => { map.addChild(topic.uid); }) },
          { label: "主题", shortcut: "↵", disabled: topic.root, run: action(() => { map.addSibling(topic.uid); }) },
        ]),
        { label: "改字", shortcut: "F2", run: action(() => map.editText(topic.uid)) },
        ...(topic.childCount ? [{ label: topic.folded ? "展开" : "收起", shortcut: "空格", run: action(() => map.toggleFold([topic.uid])) }] : []),
      ], sourceActions, [
        { label: "联系", run: action(() => map.startRelation(topic.uid)) },
        ...(summary ? [] : [
          { label: "概要", disabled: !map.canAddAnnotation(), run: action(() => map.addSummary()) },
          { label: "外框", disabled: !map.canAddAnnotation(), run: action(() => map.addBoundary()) },
        ]),
        { label: "标记", more: true, run: next("markers") },
        { label: "插入", more: true, run: next("insert") },
      ], [
        ...(topic.width === undefined ? [] : [{ label: "自动宽度", run: action(() => map.setWidth(undefined, topic.uid)) }]),
        { label: "删掉", shortcut: "Delete", disabled: topic.root, danger: true, run: action(() => map.remove()) },
      ]];
    }
  }

  const menuKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Escape") {
      if (popup) {
        setPopup(null);
        (popup === "pick" ? pickEl : exportEl).current?.focus();
      } else close();
    } else if (event.key === "ArrowLeft" && menu && (menu.page === "markers" || menu.page === "insert" || menu.page === "export")) {
      setMenu({ ...menu, page: menu.page === "export" ? "blank" : "topic" });
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp" || event.key === "Home" || event.key === "End") {
      const items = [...event.currentTarget.querySelectorAll<HTMLButtonElement>("button:enabled")];
      if (!items.length) return;
      const index = items.indexOf(document.activeElement as HTMLButtonElement);
      const next = event.key === "Home" ? 0 : event.key === "End" ? items.length - 1 : (index + (event.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
      items[next].focus();
    } else if (event.key === "ArrowRight" && (event.target as Element).matches("[aria-haspopup]")) {
      (event.target as HTMLButtonElement).click();
    } else if (event.key === "Tab") close();
    else return;
    event.preventDefault();
    event.stopPropagation();
  };

  return (
    <section className={`tm-stage no-swipe${side ? " tm-side-open" : ""}`} aria-label="思维导图" onKeyDown={(event) => {
      if (busy || !map || event.defaultPrevented) return;
      const target = event.target as Element;
      if (event.key === "Escape" && !hang && map.highlightedSource && !target.closest(".tm-canvas, .tm-menu, .tm-field")) {
        event.preventDefault();
        map.highlightSource();
        map.focus();
        return;
      }
      if (!target.closest(".tm-panel, .m-find button") ||
        !(event.metaKey || event.ctrlKey) || event.key.toLowerCase() !== "z") return;
      event.preventDefault();
      if (event.shiftKey) map.redo(); else map.undo();
    }}>
      <div ref={el} className="tm-canvas no-swipe" tabIndex={0} role="application" aria-label={name || "思维导图"}
        inert={busy} onContextMenu={(event) => {
          if (!map) {
            event.preventDefault();
            setPopup(null);
            setField(null);
            setMenu({ hit: { kind: "blank" }, page: "blank", at: { x: event.clientX, y: event.clientY }, canvas: { x: 0, y: 0 } });
          }
        }} />
      <div className="tm-picker">
        {renaming ? <input className="tm-rename" aria-label="导图名" size={Math.max(8, [...name].length)}
          defaultValue={name} autoFocus onFocus={(event) => event.currentTarget.select()}
          onBlur={(event) => { setRenaming(false); docs.rename(event.currentTarget.value); }}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
            if (event.key === "Enter") event.currentTarget.blur();
            else if (event.key === "Escape") {
              event.currentTarget.value = name;
              event.currentTarget.blur();
            } else return;
            event.preventDefault();
            event.stopPropagation();
          }} />
          : <button ref={pickEl} className={`pith-select pith-select--field${popup === "pick" ? " is-open" : ""}`}
            aria-haspopup="menu" aria-expanded={popup === "pick"} aria-label={label ? `换一张导图：${label}` : "换一张导图"} title={label || undefined} disabled={busy}
            onClick={(event) => {
              if (event.detail > 1) return;
              setMenu(null);
              setField(null);
              if (popup !== "pick") docs.refreshList();
              setPopup(popup === "pick" ? null : "pick");
            }}
            onDoubleClick={() => { if (name) { setPopup(null); setRenaming(true); } }}
            onKeyDown={(event) => {
              if (event.key === "ArrowDown") { event.preventDefault(); docs.refreshList(); setPopup("pick"); setMenu(null); setField(null); }
              if (event.key === "F2" && name) { event.preventDefault(); setPopup(null); setRenaming(true); }
            }}><span className="pith-select-v tm-pick-name">{label || "导图"}</span><span className="tm-pick-short">导图</span></button>}
        {hasBooks && map && <SourceChips books={books} className="m-chips" pressed={(key) => map.highlightedSource === key} toggle={toggleSource} />}
        {map && <button type="button" className="pith-tag-add is-btn" aria-label="挂原文" disabled={busy} onClick={openHang}>+</button>}
        <button className="pith-button pith-button--quiet pith-button--s" disabled={busy} onClick={startImport}>导入 .xmind</button>
        <button ref={exportEl} className="pith-button pith-button--quiet pith-button--s" disabled={busy || !map}
          aria-haspopup="menu" aria-expanded={popup === "export"} onClick={() => {
            setMenu(null);
            setField(null);
            setPopup(popup === "export" ? null : "export");
          }}>导出</button>
      </div>
      {popup === "pick" && <div key="pick" ref={menuEl} className="pith-menu tm-menu tm-map-list" role="menu" aria-label="换一张导图" onKeyDown={menuKey}>
        {maps.map((item) => {
          const sheets = item.sheets ?? [];
          const multi = sheets.length > 1;
          const entries = multi ? sheets : [item.name];
          return <div key={item.name} role="group" aria-label={multi ? item.name : undefined}>
            {multi && <div className="pith-menu-group">{item.name}</div>}
            {entries.map((title, index) => {
              const on = item.name === name && index === current?.sheet;
              return <button key={index} role="menuitemradio" aria-checked={on}
                className={`pith-menu-item${multi ? " tm-sheet-item" : ""}${on ? " is-on" : ""}`}
                onClick={() => { close(); docs.open(item.name, index); }}><span>{title}</span></button>;
            })}
          </div>;
        })}
        {!!maps.length && <hr className="pith-menu-sep" />}
        <button className="pith-menu-item" role="menuitem" onClick={() => { close(); docs.create(map?.structure ?? "right"); }}>新建</button>
      </div>}
      {popup === "export" && <div key="export" ref={menuEl} className="pith-menu tm-menu" role="menu" aria-label="导出" onKeyDown={menuKey}>
        {formats.map(([format, text]) => <button key={format} className="pith-menu-item" role="menuitem" onClick={() => startExport(format)}>{text}</button>)}
      </div>}
      {map && <>
        <button id="m-side-btn" className="pith-iconbtn pith-ink tm-side-btn" aria-label="开合格式侧栏"
          aria-expanded={side} aria-controls="m-side" onClick={() => {
            localStorage.setItem(sideKey, side ? "closed" : "open");
            setSide(!side);
          }}><Mark path="icons/side" /></button>
        <MapFormat map={map} selection={selection} visible={side} busy={busy} books={books} toggleSource={toggleSource} openHang={openHang} />
        <div className="tm-actions" inert={busy}>
          <button className="pith-button pith-button--quiet pith-button--s" onClick={() => { map.fit(); map.focus(); }}>看全</button>
          <button className="pith-button pith-button--quiet pith-button--s tm-square" aria-label="缩小" onClick={() => { map.zoom(.8); map.focus(); }}><Minus size={16} /></button>
          <button className="pith-button pith-button--quiet pith-button--s tm-square" aria-label="放大" onClick={() => { map.zoom(1.25); map.focus(); }}><Plus size={16} /></button>
        </div>
      </>}
      {!name && !busy && !maps.length && <div className="tm-empty"><StructureButtons choose={docs.create} /></div>}
      {menu && <div key={menu.page} ref={menuEl} className="pith-menu tm-menu" role="menu" onKeyDown={menuKey}>
        {groups.filter((group) => group.length).map((group, index) => <div key={index} role="group">
          {index > 0 && <hr className="pith-menu-sep" />}
          {group.map((item) => <button key={item.label} className={`pith-menu-item${item.danger ? " is-danger" : ""}${item.checked ? " is-on" : ""}`}
            role={item.checked === undefined ? "menuitem" : "menuitemcheckbox"} aria-checked={item.checked} aria-haspopup={item.more ? "menu" : undefined}
            onClick={item.run} disabled={item.disabled}>
            {item.icon}<span>{item.label}</span>{item.shortcut && <em>{item.shortcut}</em>}{item.more && <ChevronRight size={13} />}
          </button>)}
        </div>)}
      </div>}
      {field && <form ref={fieldEl} className="pith-menu tm-field" onSubmit={submitField} onKeyDown={(event) => {
        if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); close(); }
        if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing && event.nativeEvent.keyCode !== 229) {
          event.preventDefault();
          event.stopPropagation();
          event.currentTarget.requestSubmit();
        }
      }}>
        {field.type === "备注" ? <textarea className="pith-field" autoFocus name="value" aria-label={field.type} placeholder={field.type} defaultValue={field.value} rows={3} />
          : <input className="pith-field" autoFocus name="value" aria-label={field.type} placeholder={field.type} defaultValue={field.value} aria-invalid={invalid || undefined} onChange={() => setInvalid(false)} />}
      </form>}
      {!busy && find && find.map === map && hasBooks && <FindPassages key={find.uid} map={map} title={find.title}
        at={find.at} books={books} close={close} pull={(hit) => { if (map.pullPassage(find.uid, hit)) nav.say("拉进来了"); }} />}
      {!busy && hang && hang === map && <HangSources books={books} candidates={catalog.candidates}
        loading={catalog.status === "loading"} failed={catalog.status === "failed"}
        close={() => { setHang(null); map.focus(); }} apply={async (sources) => {
          if (!await map.setSources(sources) || active.current?.editor !== map) return false;
          nav.say(sources.length ? `挂着 ${sources.length} 本` : "没挂原文");
          return true;
        }} />}
      {imports && <Modal title="导入清单" width="tm-import-dialog" onClose={closeImport}>
        <div className="tm-import-scroll">
          <table className="tm-import-table">
            <thead><tr>{["导图", "主题", "图片", "联系线", "概要和外框", "没带过来的"].map((text) => <th key={text} scope="col">{text}</th>)}</tr></thead>
            <tbody>{imports.map((row, index) => <tr key={index}>
              <th scope="row">{row.name ?? row.file.split(/[/\\]/).at(-1)}</th>
              {row.error ? <td className="tm-import-missing" colSpan={5}>{row.error}</td> : <>
                <td>{row.topics}</td><td>{row.images}</td><td>{row.relationships}</td><td>{row.summaries + row.boundaries}</td>
                <td className={row.missing.length ? "tm-import-missing" : undefined}>{row.missing.length ? row.missing.join("、") : "无"}</td>
              </>}
            </tr>)}</tbody>
          </table>
        </div>
        <div className="pith-dialog-acts"><button autoFocus className="pith-button pith-sweep" onClick={closeImport}>好</button></div>
      </Modal>}
    </section>
  );
}
