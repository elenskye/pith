import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, type ImportRow, type MapDoc, type MapExportFormat, type MapInfo } from "@/shared/ipc";
import { MapEditor, type MapContext, type TopicSelection } from "./editor";
import { MapSave, type SaveReason } from "./save";
import { newSheet, replaceSheet, type Point, type Structure, type XmindSheet } from "./xmind";

const lastMapKey = "pith.map.last";
const resourcePrefix = "xap:resources/";
let departure: Promise<unknown> | undefined;

type MapEntry = MapInfo & { sheets?: string[] };
type MapLocation = { name: string; sheet: number };
type Session = MapLocation & { editor: MapEditor; save: MapSave };

export function useMapDocument(
  el: RefObject<HTMLDivElement | null>,
  say: (message: string) => void,
  onContext: (hit: MapContext, at: Point, canvas: Point) => void,
) {
  const [maps, setMaps] = useState<MapEntry[]>([]);
  const [current, setCurrent] = useState<(MapLocation & { sheets: string[] }) | null>(null);
  const name = current?.name ?? "";
  const [selection, setSelection] = useState<TopicSelection[]>([]);
  const [busy, setBusy] = useState(true);
  const active = useRef<Session>(null);
  const lifetime = useRef<AbortController>(null);
  const editNewRoot = useRef(false);
  const transition = useRef<Promise<void> | null>(null);
  const events = useRef({ say, onContext });
  events.current = { say, onContext };

  function show(doc: MapDoc, signal: AbortSignal, index = 0, editRoot = false) {
    if (signal.aborted || !el.current) return;
    let sheets = JSON.parse(doc.content) as XmindSheet[];
    if (!sheets[0]?.rootTopic) throw "导图里没有画布。";
    active.current?.editor.destroy();
    setSelection([]);
    const session: MapLocation = { name: doc.name, sheet: sheets[index]?.rootTopic ? index : 0 };
    const showLocation = () => {
      const titles = sheets.map((item) => item.title);
      setCurrent({ name: session.name, sheet: session.sheet, sheets: titles });
      setMaps((list) => list.map((item) => item.name === session.name ? { ...item, sheets: titles } : item));
      localStorage.setItem(lastMapKey, JSON.stringify({ name: session.name, sheet: session.sheet }));
    };
    const snapshot = () => JSON.stringify(replaceSheet(sheets, session.sheet, map.sheet(true)));
    const saver = new MapSave(JSON.stringify(sheets), doc.stamp, {
      snapshot,
      async write(content, base) {
        const stamp = await api.mapSave(session.name, content, base);
        if (!signal.aborted) {
          const info = { name: session.name, title: (JSON.parse(content) as XmindSheet[])[0].rootTopic.title,
            modified: new Date().toISOString(), sheets: sheets.map((item) => item.title) };
          setMaps((list) => [info, ...list.filter((item) => item.name !== session.name)]);
        }
        return stamp;
      },
      async reload() {
        const latest = await api.mapRead(session.name);
        const next = JSON.parse(latest.content) as XmindSheet[];
        if (!next[0]?.rootTopic) throw "导图里没有画布。";
        sheets = next;
        const keepView = !!sheets[session.sheet]?.rootTopic;
        if (!keepView) session.sheet = 0;
        if (!signal.aborted) {
          map.load(sheets[session.sheet], { keepView });
          showLocation();
        }
        return { content: JSON.stringify(sheets), stamp: latest.stamp };
      },
      say: (message) => events.current.say(message),
    });
    const map = new MapEditor(el.current, sheets[session.sheet], {
      images: {
        put: (image) => api.mapImagePut(session.name, image),
        url: (src) => src.startsWith(resourcePrefix) ? api.mapImageUrl(session.name, src.slice(resourcePrefix.length)) : "",
      },
      onChange: () => saver.changed(),
      onSelect: (topics) => { if (!signal.aborted) setSelection(topics); },
      onContext: (...args) => events.current.onContext(...args),
      onError: (message) => events.current.say(message),
    });
    active.current = Object.assign(session, { editor: map, save: saver });
    editNewRoot.current = editRoot;
    showLocation();
  }

  useLayoutEffect(() => {
    if (busy || !editNewRoot.current) return;
    editNewRoot.current = false;
    active.current?.editor.editRoot();
  }, [busy]);

  useEffect(() => {
    const controller = new AbortController();
    lifetime.current = controller;
    const { signal } = controller;
    void (async () => {
      await departure;
      if (signal.aborted) return;
      const list = await api.mapsList();
      if (signal.aborted) return;
      setMaps(list);
      const saved = localStorage.getItem(lastMapKey);
      let remembered: MapLocation = { name: saved ?? "", sheet: 0 };
      if (saved?.startsWith("{")) {
        try { remembered = JSON.parse(saved) as MapLocation; } catch { /* 旧版只记导图名。 */ }
      }
      const first = list.find((item) => item.name === remembered?.name) ?? list[0];
      if (first) show(await api.mapRead(first.name), signal, first.name === remembered?.name ? remembered.sheet : 0);
    })().catch((error) => { if (!signal.aborted) events.current.say(String(error)); })
      .finally(() => { if (!signal.aborted) setBusy(false); });

    const flush = (reason: SaveReason) => {
      const session = active.current;
      session?.editor.commitText();
      return session?.save.flush(reason);
    };
    window.addEventListener("blur", () => { void flush("blur"); }, { signal });
    document.addEventListener("visibilitychange", () => {
      if (document.hidden) void flush("hidden");
    }, { signal });
    window.addEventListener("pagehide", () => { void flush("close"); }, { signal });

    let unlisten: (() => void) | undefined;
    if (isTauri()) void getCurrentWindow().onCloseRequested(async (event) => {
      // 主窗口归 Rust 隐藏，前端在请求关窗时把改动交给后端。
      event.preventDefault();
      await flush("close");
    }).then((stop) => {
      if (signal.aborted) stop(); else unlisten = stop;
    }).catch((error) => { if (!signal.aborted) events.current.say(String(error)); });

    return () => {
      const saved = flush("leave");
      departure = Promise.all([saved, transition.current]);
      controller.abort();
      unlisten?.();
      active.current?.editor.destroy();
      active.current = null;
    };
  }, [el]);

  function changeDocument(work: (signal: AbortSignal) => Promise<void>, reason: SaveReason = "switch") {
    const signal = lifetime.current?.signal;
    if (busy || transition.current || !signal || signal.aborted) return;
    const session = active.current;
    session?.editor.commitText();
    setBusy(true);
    transition.current = (async () => {
      if (session && !await session.save.flush(reason)) return;
      if (!signal.aborted) await work(signal);
    })().catch((error) => { if (!signal.aborted) events.current.say(String(error)); }).finally(() => {
      transition.current = null;
      if (!signal.aborted) setBusy(false);
    });
  }

  return {
    maps, name, current, selection, busy, active,
    refreshList() {
      const signal = lifetime.current?.signal;
      if (!signal) return;
      void api.mapsList().then(async (list) => {
        if (signal.aborted) return;
        const known = new Map(maps.map((item) => [item.name, item]));
        const entries: MapEntry[] = list.map((item) => {
          const cached = known.get(item.name);
          return cached?.modified === item.modified ? { ...item, sheets: cached.sheets } : item;
        });
        setMaps(entries);
        const titles = await Promise.allSettled(entries.filter((item) => !item.sheets).map(async (item) => {
          const doc = await api.mapRead(item.name);
          return { ...item, sheets: (JSON.parse(doc.content) as XmindSheet[]).map((sheet) => sheet.title) };
        }));
        if (signal.aborted) return;
        const loaded = new Map(titles.flatMap((result) => result.status === "fulfilled" ? [[result.value.name, result.value] as const] : []));
        setMaps((list) => list.map((item) => {
          const update = loaded.get(item.name);
          return !item.sheets && update?.modified === item.modified ? update : item;
        }));
      }).catch((error) => { if (!signal.aborted) events.current.say(String(error)); });
    },
    open(next: string, sheet = 0) {
      if (next !== name || sheet !== current?.sheet) changeDocument(async (signal) => show(await api.mapRead(next), signal, sheet));
    },
    importMaps(done: (rows: ImportRow[]) => void) {
      changeDocument(async (signal) => {
        const paths = await api.mapPickImport();
        if (!paths?.length || signal.aborted) return;
        const rows = await api.mapImport(paths);
        if (!signal.aborted) done(rows);
      });
    },
    finishImport(rows: ImportRow[]) {
      changeDocument(async (signal) => {
        const list = await api.mapsList();
        if (signal.aborted) return;
        setMaps(list);
        const first = rows.find((row) => row.name && !row.error)?.name;
        if (first) show(await api.mapRead(first), signal);
      });
    },
    exportMap(format: MapExportFormat) {
      const session = active.current;
      if (!session) return;
      changeDocument(async (signal) => {
        const { name, sheet } = session;
        const path = await api.mapPickExport(name, format);
        if (!path || signal.aborted) return;
        await api.mapExport(name, format, path, sheet);
        if (!signal.aborted) events.current.say("导出了");
      }, "export");
    },
    create(structure: Structure) {
      changeDocument(async (signal) => {
        const sheet = newSheet(structure);
        const doc = await api.mapCreate("未命名导图", JSON.stringify([sheet]));
        if (signal.aborted) return;
        setMaps((list) => [{ name: doc.name, title: sheet.rootTopic.title, modified: new Date().toISOString(), sheets: [sheet.title] }, ...list]);
        show(doc, signal, 0, true);
      });
    },
    rename(to: string) {
      const session = active.current;
      if (!session || !to.trim() || to.trim() === name) return;
      changeDocument(async (signal) => {
        const next = await api.mapRename(name, to);
        localStorage.setItem(lastMapKey, JSON.stringify({ name: next, sheet: session.sheet }));
        if (signal.aborted) return;
        session.name = next;
        setCurrent((location) => location && { ...location, name: next });
        setMaps((list) => list.map((item) => item.name === name ? { ...item, name: next } : item));
        session.editor.refreshImages();
      });
    },
    remove() {
      if (!name) return;
      changeDocument(async (signal) => {
        await api.mapDelete(name);
        localStorage.removeItem(lastMapKey);
        if (signal.aborted) return;
        active.current?.editor.destroy();
        active.current = null;
        setCurrent(null);
        setSelection([]);
        const at = maps.findIndex((item) => item.name === name);
        const list = maps.filter((item) => item.name !== name);
        setMaps(list);
        const next = list[at] ?? list.at(-1);
        if (next) show(await api.mapRead(next.name), signal);
      });
    },
  };
}
