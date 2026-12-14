import { useEffect, useLayoutEffect, useRef, useState, type FormEvent, type KeyboardEvent, type ReactNode } from "react";
import { ChevronRight, Minus, Plus } from "lucide-react";
import { Mark } from "@/shared/marks";
import { useNav } from "@/app/nav";
import { api } from "@/shared/ipc";
import type { MapContext, MapHit } from "./editor";
import { MapFormat, StructureButtons } from "./MapFormat";
import { useMapDocument } from "./source";
import type { Point } from "./xmind";
import "@/styles/tmap.css";

type Page = "topic" | "markers" | "insert" | "annotation" | "blank";
type Menu = { hit: MapContext; at: Point; canvas: Point; page: Page };
type Field = { type: "链接" | "备注" | "标签" | "改字"; hit: MapHit; at: Point; value: string };
type MenuItem = { label: string; run(): void; disabled?: boolean; danger?: boolean; checked?: boolean; shortcut?: string; icon?: ReactNode; more?: boolean };
const sideKey = "pith.map.side";

export default function MapScreen() {
  const el = useRef<HTMLDivElement>(null);
  const menuEl = useRef<HTMLDivElement>(null);
  const fieldEl = useRef<HTMLFormElement>(null);
  const pickEl = useRef<HTMLButtonElement>(null);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [field, setField] = useState<Field | null>(null);
  const [picking, setPicking] = useState(false);
  const [renaming, setRenaming] = useState(false);
  const [invalid, setInvalid] = useState(false);
  const [side, setSide] = useState(() => {
    const saved = localStorage.getItem(sideKey);
    return saved === null ? !matchMedia("(max-width: 820px)").matches : saved === "open";
  });
  const nav = useNav();
  const docs = useMapDocument(el, nav.say, (hit, at, canvas) => {
    setPicking(false);
    setField(null);
    setMenu({ hit, at, canvas, page: hit.kind === "topic" || hit.kind === "blank" ? hit.kind : "annotation" });
  });
  const { maps, name, selection, busy, active } = docs;
  const map = active.current?.editor;

  useLayoutEffect(() => { active.current?.editor.fitIfUnmoved(); }, [side, active]);

  useLayoutEffect(() => {
    const floating = field ? fieldEl.current : menuEl.current;
    if (!floating) return;
    const position = () => {
      const trigger = picking ? pickEl.current?.getBoundingClientRect() : undefined;
      const at = (field ?? menu)?.at ?? (trigger && { x: trigger.left, y: trigger.bottom + 4 });
      if (!at) return;
      if (trigger) floating.style.minWidth = `${Math.max(180, trigger.width)}px`;
      const margin = parseFloat(getComputedStyle(floating).getPropertyValue("--tm-menu-inset"));
      floating.style.left = `${Math.max(margin, Math.min(at.x, innerWidth - floating.offsetWidth - margin))}px`;
      floating.style.top = `${Math.max(margin, Math.min(at.y, innerHeight - floating.offsetHeight - margin))}px`;
    };
    position();
    if (!field) floating.querySelector<HTMLButtonElement>("button:enabled")?.focus({ preventScroll: true });
    window.addEventListener("resize", position);
    return () => window.removeEventListener("resize", position);
  }, [menu, field, picking]);

  useEffect(() => {
    if (!menu && !field && !picking) return;
    const outside = (event: PointerEvent) => {
      if (event.target instanceof Element && event.target.closest(".tm-menu, .tm-field, .tm-picker")) return;
      setMenu(null);
      setField(null);
      setPicking(false);
    };
    window.addEventListener("pointerdown", outside, true);
    return () => window.removeEventListener("pointerdown", outside, true);
  }, [menu, field, picking]);

  const close = () => {
    setMenu(null);
    setField(null);
    setPicking(false);
    map?.focus();
  };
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
    if (hit.kind === "blank") {
      groups = [[{ label: "新建导图", run: action(() => docs.create(map?.structure ?? "right")) }]];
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
      ], [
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
      if (picking) { setPicking(false); pickEl.current?.focus(); } else close();
    } else if (event.key === "ArrowLeft" && menu && (menu.page === "markers" || menu.page === "insert")) {
      setMenu({ ...menu, page: "topic" });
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
      if (busy || !map || !(event.target as Element).closest(".tm-panel") || !(event.metaKey || event.ctrlKey) || event.key.toLowerCase() !== "z") return;
      event.preventDefault();
      if (event.shiftKey) map.redo(); else map.undo();
    }}>
      <div ref={el} className="tm-canvas no-swipe" tabIndex={0} role="application" aria-label={name || "思维导图"}
        inert={busy} onContextMenu={(event) => {
          if (!map) {
            event.preventDefault();
            setMenu({ hit: { kind: "blank" }, page: "blank", at: { x: event.clientX, y: event.clientY }, canvas: { x: 0, y: 0 } });
          }
        }} />
      {(name || !!maps.length) && <div className="tm-picker">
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
          : <button ref={pickEl} className={`pith-select pith-select--field${picking ? " is-open" : ""}`}
            aria-haspopup="menu" aria-expanded={picking} aria-label={name ? `换一张导图：${name}` : "换一张导图"} disabled={busy}
            onClick={(event) => {
              if (event.detail > 1) return;
              setMenu(null);
              setField(null);
              if (!picking) docs.refreshList();
              setPicking(!picking);
            }}
            onDoubleClick={() => { if (name) { setPicking(false); setRenaming(true); } }}
            onKeyDown={(event) => {
              if (event.key === "ArrowDown") { event.preventDefault(); docs.refreshList(); setPicking(true); }
              if (event.key === "F2" && name) { event.preventDefault(); setPicking(false); setRenaming(true); }
            }}><span className="pith-select-v">{name || "导图"}</span></button>}
      </div>}
      {picking && <div ref={menuEl} className="pith-menu tm-menu tm-map-list" role="menu" aria-label="换一张导图" onKeyDown={menuKey}>
        {maps.map((item) => <button key={item.name} role="menuitemradio" aria-checked={item.name === name}
          className={`pith-menu-item${item.name === name ? " is-on" : ""}`} onClick={() => { close(); docs.open(item.name); }}>
          <span>{item.name}</span>
        </button>)}
        {!!maps.length && <hr className="pith-menu-sep" />}
        <button className="pith-menu-item" role="menuitem" onClick={() => { close(); docs.create(map?.structure ?? "right"); }}>新建</button>
      </div>}
      {map && <>
        <button id="m-side-btn" className="pith-iconbtn pith-ink tm-side-btn" aria-label="开合格式侧栏"
          aria-expanded={side} aria-controls="m-side" onClick={() => {
            localStorage.setItem(sideKey, side ? "closed" : "open");
            setSide(!side);
          }}><Mark path="icons/side" /></button>
        <MapFormat map={map} selection={selection} visible={side} busy={busy} />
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
    </section>
  );
}
