import { useEffect, useLayoutEffect, useRef, useState, type FormEvent, type KeyboardEvent, type ReactNode } from "react";
import { ChevronRight, Minus, Plus } from "lucide-react";
import { Mark } from "@/shared/marks";
import { useNav } from "@/app/nav";
import { MapEditor, type MapHit, type MapImages, type TopicSelection } from "./editor";
import { mockMapImages, mockMapSource, type MapSource } from "./source";
import type { Point, Structure } from "./xmind";
import "@/styles/tmap.css";

export type { MapSource } from "./source";
type Page = "topic" | "markers" | "insert" | "canvas" | "structure" | "annotation";
type Menu = { hit: MapHit; at: Point; canvas: Point; page: Page };
type Field = { type: "链接" | "备注" | "标签" | "改字"; hit: MapHit; at: Point; value: string };
type MenuItem = { label: string; run(): void; disabled?: boolean; danger?: boolean; checked?: boolean; shortcut?: string; icon?: ReactNode; more?: boolean };
const structures: [Structure, string][] = [["right", "逻辑图向右"], ["left", "逻辑图向左"], ["org", "组织结构图"], ["time", "竖向时间线"], ["brace", "括号图"]];

export default function MapScreen({ source = mockMapSource, images = mockMapImages }: { source?: MapSource; images?: MapImages }) {
  const el = useRef<HTMLDivElement>(null);
  const editor = useRef<MapEditor>(null);
  const menuEl = useRef<HTMLDivElement>(null);
  const fieldEl = useRef<HTMLFormElement>(null);
  const fileEl = useRef<HTMLInputElement>(null);
  const imageTarget = useRef<string>(undefined);
  const [name, setName] = useState("");
  const [selection, setSelection] = useState<TopicSelection[]>([]);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [field, setField] = useState<Field | null>(null);
  const [invalid, setInvalid] = useState(false);
  const nav = useNav();
  const say = useRef(nav.say);
  say.current = nav.say;

  useEffect(() => {
    let live = true;
    let instance: MapEditor | undefined;
    let saving: Promise<unknown> | undefined;
    void (async () => {
      const [first] = await source.list();
      if (!live || !first) return;
      const content = await source.read(first);
      if (!live || !el.current || !content[0]) return;
      setName(first);
      instance = new MapEditor(el.current, content[0], {
        images,
        onChange: (sheet) => {
          const next = [sheet, ...content.slice(1)];
          const save = () => source.save(first, next);
          saving = (saving ? saving.then(save) : save()).catch((error) => say.current(String(error)));
        },
        onSelect: (topics) => { if (live) setSelection(topics); },
        onContext: (hit, at, canvas) => {
          setField(null);
          setMenu({ hit, at, canvas, page: hit.kind === "topic" ? "topic" : "annotation" });
        },
      });
      editor.current = instance;
    })().catch((error) => { if (live) say.current(String(error)); });
    return () => {
      live = false;
      instance?.destroy();
      editor.current = null;
    };
  }, [source, images]);

  useLayoutEffect(() => {
    const floating = field ? fieldEl.current : menuEl.current;
    const at = (field ?? menu)?.at;
    if (!floating || !at) return;
    const position = () => {
      const margin = parseFloat(getComputedStyle(floating).getPropertyValue("--tm-menu-inset"));
      floating.style.left = `${Math.max(margin, Math.min(at.x, innerWidth - floating.offsetWidth - margin))}px`;
      floating.style.top = `${Math.max(margin, Math.min(at.y, innerHeight - floating.offsetHeight - margin))}px`;
    };
    position();
    if (!field) floating.querySelector<HTMLButtonElement>("button:enabled")?.focus({ preventScroll: true });
    window.addEventListener("resize", position);
    return () => window.removeEventListener("resize", position);
  }, [menu, field]);

  useEffect(() => {
    if (!menu && !field) return;
    const outside = (event: PointerEvent) => {
      if (event.target instanceof Element && event.target.closest(".tm-menu, .tm-field")) return;
      setMenu(null);
      setField(null);
    };
    window.addEventListener("pointerdown", outside, true);
    return () => window.removeEventListener("pointerdown", outside, true);
  }, [menu, field]);

  const close = () => {
    setMenu(null);
    setField(null);
    editor.current?.focus();
  };
  const editField = (type: Field["type"], value: string) => {
    if (!menu) return;
    setInvalid(false);
    setField({ type, value, hit: menu.hit, at: menu.at });
    setMenu(null);
  };
  const submitField = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!field || !editor.current) return;
    const value = String(new FormData(event.currentTarget).get("value") ?? "");
    if (field.type === "链接" && !editor.current.setLink(value, field.hit.id)) { setInvalid(true); return; }
    if (field.type === "备注") editor.current.setNote(value, field.hit.id);
    if (field.type === "标签") editor.current.setLabels(value.split(/[、\n]/), field.hit.id);
    if (field.type === "改字") editor.current.setAnnotationTitle(field.hit, value.trim());
    close();
  };

  const map = editor.current;
  const topic = menu ? selection.find(({ uid }) => uid === menu.hit.id) : undefined;
  let groups: MenuItem[][] = [];
  if (menu && map) {
    const next = (page: Page) => () => setMenu({ ...menu, page });
    const action = (run: () => void) => () => { close(); run(); };
    const hit = menu.hit;
    if (menu.page === "annotation") {
      groups = [[{ label: "改字", run: () => editField("改字", map.annotationTitle(hit) ?? "") }],
        [{ label: "删掉", danger: true, run: action(() => map.removeAnnotation(hit)) }]];
    } else if (menu.page === "markers" && topic) {
      groups = [[
        { label: "问号", checked: topic.markers.includes("symbol-question"), icon: <Mark path="markers/question" />, run: action(() => map.toggleMarker("symbol-question")) },
        { label: "星", checked: topic.markers.includes("star-purple"), icon: <Mark path="markers/star" />, run: action(() => map.toggleMarker("star-purple")) },
      ]];
    } else if (menu.page === "insert" && topic) {
      groups = [[
        { label: "图片", run: action(() => { imageTarget.current = topic.uid; fileEl.current?.click(); }) },
        { label: "链接", run: () => editField("链接", topic.href ?? "") },
        { label: "备注", run: () => editField("备注", topic.note ?? "") },
        { label: "标签", run: () => editField("标签", topic.labels.join("、")) },
      ], map.hasImage(topic.uid) ? [{ label: "移除图片", run: action(() => { void map.insertImage(null, topic.uid); }) }] : []];
    } else if (menu.page === "canvas") {
      groups = [[{ label: "结构", more: true, run: next("structure") }], [
        { label: "纸墨", checked: map.palette === "ink", run: action(() => { map.palette = "ink"; }) },
        { label: "五色枝", checked: map.palette === "branches", run: action(() => { map.palette = "branches"; }) },
      ], [
        { label: "曲线", checked: map.line === "curve", run: action(() => { map.line = "curve"; }) },
        { label: "折线", checked: map.line === "elbow", run: action(() => { map.line = "elbow"; }) },
      ]];
    } else if (menu.page === "structure") {
      groups = [structures.map(([structure, label]) => ({ label, checked: map.structure === structure,
        icon: <Mark path={`structures/${structure}`} />, run: action(() => { map.structure = structure; }) }))];
    } else if (topic) {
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
          { label: "游离主题", run: action(() => map.addDetached({ x: menu.canvas.x, y: menu.canvas.y + 58 })) },
        ]),
        { label: "标记", more: true, run: next("markers") },
        { label: "插入", more: true, run: next("insert") },
      ], [
        ...(topic.root ? [{ label: "画布", more: true, run: next("canvas") }] : []),
        ...(topic.width === undefined ? [] : [{ label: "自动宽度", run: action(() => map.setWidth(undefined, topic.uid)) }]),
        { label: "删掉", shortcut: "Delete", disabled: topic.root, danger: true, run: action(() => map.remove()) },
      ]];
    }
  }

  const menuKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Escape") close();
    else if (event.key === "ArrowLeft" && menu?.page !== "topic" && menu?.page !== "annotation") {
      if (menu) setMenu({ ...menu, page: menu.page === "structure" ? "canvas" : "topic" });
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
    <section className="tm-stage no-swipe" aria-label="思维导图">
      <div ref={el} className="tm-canvas no-swipe" tabIndex={0} role="application" aria-label={name || "思维导图"} />
      {name && <div className="tm-title">{name}</div>}
      <div className="tm-actions">
        <button className="pith-button pith-button--quiet pith-button--s" onClick={() => { map?.fit(); map?.focus(); }}>看全</button>
        <button className="pith-button pith-button--quiet pith-button--s tm-square" aria-label="缩小" onClick={() => { map?.zoom(.8); map?.focus(); }}><Minus size={16} /></button>
        <button className="pith-button pith-button--quiet pith-button--s tm-square" aria-label="放大" onClick={() => { map?.zoom(1.25); map?.focus(); }}><Plus size={16} /></button>
      </div>
      <input ref={fileEl} type="file" accept="image/*" hidden onChange={(event) => {
        const file = event.currentTarget.files?.[0];
        const id = imageTarget.current;
        event.currentTarget.value = "";
        imageTarget.current = undefined;
        if (file && id) void editor.current?.insertImage(file, id).catch(() => say.current("图片打不开"));
      }} />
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
