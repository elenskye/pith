import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { onFlush } from "@/app/flush";
import { api, type ImportRow, type MapDoc, type MapExportFormat, type MapInfo } from "@/shared/ipc";
import { MapEditor, type MapContext, type TopicSelection } from "./editor";
import { MapSave, type MapCopy, type SaveReason } from "./save";
import { fromXmind, newSheet, parseSheets, replaceSheet, sheetIndex, type Point, type Structure, type XmindSheet } from "./xmind";

const lastMapKey = "pith.map.last";
const resourcePrefix = "xap:resources/";
let departure: Promise<unknown> | undefined;
/** 离开导图页时没写成的：下次进来先存完再读盘，退出前也再试一次 */
const leftovers = new Set<MapSave>();

async function settleLeftover() {
  await departure;
  for (const pending of leftovers) {
    if (pending.dirty) await pending.flush("leave");
    if (!pending.dirty) leftovers.delete(pending);
  }
}
onFlush(settleLeftover);

type MapEntry = MapInfo & { sheets?: string[] };
type MapLocation = { name: string; sheet: number };
type Place = { sheet?: number; id?: string };
type Session = MapLocation & { sheetId?: string; editor: MapEditor; save: MapSave };

function blobData(blob: Blob) {
  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(reader.error);
    reader.onload = () => resolve(String(reader.result).split(",", 2)[1] ?? "");
    reader.readAsDataURL(blob);
  });
}

/** 冲突稿带上原图 resources 里的图：逐张拷进新图，交回改过图片地址的正本 */
async function copyImages(content: string, from: string, to: string, copied: Map<string, string>) {
  const sheets = JSON.parse(content) as XmindSheet[];
  const images: { src: string }[] = [];
  const visit = (topic: XmindSheet["rootTopic"]) => {
    if (topic.image?.src.startsWith(resourcePrefix)) images.push(topic.image);
    for (const kind of ["attached", "detached", "summary"] as const) topic.children?.[kind]?.forEach(visit);
  };
  sheets.forEach((sheet) => visit(sheet.rootTopic));
  let changed = false;
  for (const image of images) {
    const key = `${to}\n${image.src}`;
    if (!copied.has(key)) {
      const file = image.src.slice(resourcePrefix.length);
      try {
        const response = await fetch(api.mapImageUrl(from, file));
        if (!response.ok) throw response.status;
        const data = await blobData(await response.blob());
        copied.set(key, await api.mapImagePut(to, { data, ext: file.slice(file.lastIndexOf(".") + 1).toLowerCase() }));
      } catch {
        copied.set(key, image.src);
      }
    }
    const src = copied.get(key)!;
    if (src !== image.src) {
      image.src = src;
      changed = true;
    }
  }
  return changed ? JSON.stringify(sheets) : content;
}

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

  /** 打开一张图：先把目标画布解析、校验好，成了才换掉当前的编辑器 */
  function show(doc: MapDoc, signal: AbortSignal, place: Place = {}, editRoot = false) {
    if (signal.aborted || !el.current) return;
    let sheets = parseSheets(doc.content);
    const index = sheetIndex(sheets, place.id, place.sheet ?? 0);
    try { fromXmind(sheets[index]); } catch { throw "打不开"; }
    const previous = active.current;
    previous?.save.close();
    previous?.editor.destroy();
    active.current = null;
    setSelection([]);
    const session: MapLocation & { sheetId?: string } = { name: doc.name, sheet: index, sheetId: sheets[index].id };
    const showLocation = () => {
      const titles = sheets.map((item) => item.title);
      setCurrent({ name: session.name, sheet: session.sheet, sheets: titles });
      setMaps((list) => list.map((item) => item.name === session.name ? { ...item, sheets: titles } : item));
      localStorage.setItem(lastMapKey, JSON.stringify({ name: session.name, sheet: session.sheet, id: session.sheetId }));
    };
    const copied = new Map<string, string>();
    const saver = new MapSave(JSON.stringify(sheets), doc.stamp, {
      snapshot: (draft) => JSON.stringify(replaceSheet(sheets, session.sheet, map.sheet(draft))),
      async write(content, base) {
        const stamp = await api.mapSave(session.name, content, base);
        if (!signal.aborted) {
          const info = { name: session.name, title: (JSON.parse(content) as XmindSheet[])[0].rootTopic.title,
            modified: new Date().toISOString(), sheets: sheets.map((item) => item.title) };
          setMaps((list) => [info, ...list.filter((item) => item.name !== session.name)]);
        }
        return stamp;
      },
      read: () => api.mapRead(session.name),
      show(latest) {
        const next = parseSheets(latest.content);
        const at = sheetIndex(next, session.sheetId, session.sheet);
        const keepView = next[at].id === session.sheetId;
        if (signal.aborted) return;
        map.load(next[at], { keepView });
        sheets = next;
        Object.assign(session, { sheet: at, sheetId: next[at].id });
        showLocation();
      },
      async keep(content, copy) {
        let target: MapCopy | undefined = copy;
        if (!target) {
          const doc = await api.mapCreate(`${[...session.name].slice(0, 76).join("")} 冲突稿`, content);
          target = { name: doc.name, stamp: doc.stamp };
          const created = target.name;
          const title = (JSON.parse(content) as XmindSheet[])[0].rootTopic.title ?? "";
          if (!signal.aborted) setMaps((list) => [{ name: created, title, modified: new Date().toISOString() }, ...list]);
        }
        const rewritten = await copyImages(content, session.name, target.name, copied);
        if (copy || rewritten !== content) target = { ...target, stamp: await api.mapSave(target.name, rewritten, target.stamp) };
        return target;
      },
      say: (message) => events.current.say(message),
    });
    const map = new MapEditor(el.current, sheets[index], {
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
      await settleLeftover();
      if (signal.aborted) return;
      const list = await api.mapsList();
      if (signal.aborted) return;
      setMaps(list);
      const saved = localStorage.getItem(lastMapKey);
      let remembered: MapLocation & { id?: string } = { name: saved ?? "", sheet: 0 };
      if (saved?.startsWith("{")) {
        try { remembered = JSON.parse(saved) as MapLocation; } catch { /* 旧版只记导图名。 */ }
      }
      const first = list.find((item) => item.name === remembered?.name) ?? list[0];
      if (first) show(await api.mapRead(first.name), signal, first.name === remembered?.name ? remembered : {});
    })().catch((error) => { if (!signal.aborted) events.current.say(String(error)); })
      .finally(() => { if (!signal.aborted) setBusy(false); });

    const flush = (reason: SaveReason) => {
      const session = active.current;
      session?.editor.commitText();
      return session?.save.flush(reason);
    };
    // 磁盘上的图可能在别处改过：回到窗口、Studio 有变动时对一下戳
    const check = () => { if (!transition.current) void active.current?.save.check(); };
    window.addEventListener("blur", () => { void flush("blur"); }, { signal });
    window.addEventListener("focus", check, { signal });
    document.addEventListener("visibilitychange", () => {
      if (document.hidden) void flush("hidden");
    }, { signal });
    window.addEventListener("pagehide", () => { void flush("close"); }, { signal });
    const stopFlush = onFlush(() => flush("close"));
    const stopListen = listen("studio-changed", check);

    let unlisten: (() => void) | undefined;
    if (isTauri()) void getCurrentWindow().onCloseRequested(async (event) => {
      // 主窗口归 Rust 隐藏，前端在请求关窗时把改动交给后端。
      event.preventDefault();
      await flush("close");
    }).then((stop) => {
      if (signal.aborted) stop(); else unlisten = stop;
    }).catch((error) => { if (!signal.aborted) events.current.say(String(error)); });

    return () => {
      const session = active.current;
      session?.editor.commitText();
      session?.save.close();
      const saved = session?.save.flush("leave").then(() => { if (session.save.dirty) leftovers.add(session.save); });
      departure = Promise.all([saved, transition.current]);
      controller.abort();
      unlisten?.();
      stopFlush();
      void stopListen.then((stop) => stop()).catch(() => {});
      session?.editor.destroy();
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

  const openFirst = async (rows: ImportRow[], signal: AbortSignal) => {
    const list = await api.mapsList();
    if (signal.aborted) return;
    setMaps(list);
    const first = rows.find((row) => row.name && !row.error)?.name;
    if (first) show(await api.mapRead(first), signal);
  };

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
      if (next !== name || sheet !== current?.sheet) changeDocument(async (signal) => show(await api.mapRead(next), signal, { sheet }));
    },
    /** 导入：成了自动打开第一张，再把清单交出去 */
    importMaps(done: (rows: ImportRow[]) => void) {
      changeDocument(async (signal) => {
        const paths = await api.mapPickImport();
        if (!paths?.length || signal.aborted) return;
        const rows = await api.mapImport(paths);
        if (signal.aborted) return;
        try { await openFirst(rows, signal); } finally { if (!signal.aborted) done(rows); }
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
      }, "export");
    },
    create(structure: Structure) {
      changeDocument(async (signal) => {
        const sheet = newSheet(structure);
        const doc = await api.mapCreate("未命名导图", JSON.stringify([sheet]));
        if (signal.aborted) return;
        setMaps((list) => [{ name: doc.name, title: sheet.rootTopic.title, modified: new Date().toISOString(), sheets: [sheet.title] }, ...list]);
        show(doc, signal, {}, true);
      });
    },
    rename(to: string) {
      const session = active.current;
      if (!session || !to.trim() || to.trim() === name) return;
      changeDocument(async (signal) => {
        const next = await api.mapRename(name, to);
        localStorage.setItem(lastMapKey, JSON.stringify({ name: next, sheet: session.sheet, id: session.sheetId }));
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
        active.current?.save.close();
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
