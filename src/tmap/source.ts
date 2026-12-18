import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { onFlush } from "@/app/flush";
import { api, type ImportRow, type MapDoc, type MapExportFormat, type MapInfo } from "@/shared/ipc";
import { MapEditor, type MapContext, type TopicSelection } from "./editor";
import { setCamera } from "./camera";
import { mergeOrder } from "./library";
import { MapSave, type SaveReason } from "./save";
import { newSheet, parseSheets, prepareSheet, replaceSheet, sheetIndex, toXmind, type Point, type Structure } from "./xmind";

const lastMapKey = "pith.map.last";
/** 别的页点名要开的图（App.tsx 的 openMap 写）：只用一次，打不开就照旧开上次那张 */
const requestKey = "pith.map.request";
const resourcePrefix = "xap:resources/";
let departure: Promise<unknown> | undefined;
/** 离开导图页时没写成的：下次进来先存完再读盘，退出前也再试一次 */
const leftovers = new Set<MapSave>();

async function settleLeftover() {
  await departure;
  let ok = true;
  for (const pending of leftovers) {
    if (pending.dirty && !await pending.flush("leave")) ok = false;
    if (!pending.dirty) leftovers.delete(pending);
  }
  return ok;
}
onFlush(settleLeftover);

type MapLocation = { name: string; sheet: number };
type Camera = MapLocation & { sheetId?: string; x: number; y: number; scale: number };
type Place = { sheet?: number; id?: string; camera?: Camera };
type Session = MapLocation & { sheetId?: string; editor: MapEditor; save: MapSave };
/** 离页照旧存盘并销毁编辑器，同一窗口回来时把镜头还给原画布。 */
let lastCamera: Camera | undefined;

export function useMapDocument(
  el: RefObject<HTMLDivElement | null>,
  say: (message: string) => void,
  onContext: (hit: MapContext, at: Point, canvas: Point) => void,
  onPassage: (ref: string, signal: AbortSignal) => void,
) {
  const [maps, setMaps] = useState<MapInfo[]>([]);
  const [current, setCurrent] = useState<MapLocation | null>(null);
  const name = current?.name ?? "";
  const [selection, setSelection] = useState<TopicSelection[]>([]);
  const [busy, setBusy] = useState(true);
  const [ready, setReady] = useState(false);
  const active = useRef<Session>(null);
  const lifetime = useRef<AbortController>(null);
  const editNewRoot = useRef(false);
  const transition = useRef<Promise<void> | null>(null);
  const events = useRef({ say, onContext, onPassage });
  events.current = { say, onContext, onPassage };

  /** 打开一张图：先把目标画布解析、校验好，成了才换掉当前的编辑器 */
  function show(doc: MapDoc, signal: AbortSignal, place: Place = {}, editRoot = false) {
    if (signal.aborted || !el.current) return;
    let sheets = parseSheets(doc.content);
    const index = sheetIndex(sheets, place.id, place.sheet ?? 0);
    const prepared = prepareSheet(sheets[index]);
    const baseline = JSON.stringify(replaceSheet(sheets, index, toXmind(prepared.tree, prepared.original)));
    const previous = active.current;
    previous?.save.close();
    previous?.editor.destroy();
    active.current = null;
    setSelection([]);
    const session: MapLocation & { sheetId?: string } = { name: doc.name, sheet: index, sheetId: sheets[index].id };
    const showLocation = () => {
      setCurrent({ name: session.name, sheet: session.sheet });
      localStorage.setItem(lastMapKey, JSON.stringify({ name: session.name, sheet: session.sheet, id: session.sheetId }));
    };
    const saver = new MapSave(baseline, doc.stamp, {
      snapshot: (draft) => JSON.stringify(replaceSheet(sheets, session.sheet, map.sheet(draft))),
      write: (content, base) => api.mapSave(session.name, content, base),
      read: () => api.mapRead(session.name),
      show(latest, round) {
        const next = parseSheets(latest.content);
        const at = sheetIndex(next, session.sheetId, session.sheet);
        const keepView = next[at].id === session.sheetId;
        if (signal.aborted) return;
        if (keepView && round !== undefined) map.adopt(next[at], round);
        else map.load(next[at], { keepView });
        sheets = next;
        Object.assign(session, { sheet: at, sheetId: next[at].id });
        showLocation();
      },
      async keep(content, copy) {
        if (copy) return { ...copy, stamp: await api.mapSave(copy.name, content, copy.stamp) };
        const doc = await api.mapDuplicate(session.name, `${[...session.name].slice(0, 76).join("")} 冲突稿`, content);
        return { name: doc.name, stamp: doc.stamp };
      },
      say: (message) => events.current.say(message),
    });
    const map = new MapEditor(el.current, prepared, {
      images: {
        put: (image) => api.mapImagePut(session.name, image),
        url: (src) => src.startsWith(resourcePrefix) ? api.mapImageUrl(session.name, src.slice(resourcePrefix.length)) : "",
      },
      onChange: () => saver.changed(),
      onSelect: (topics) => { if (!signal.aborted) setSelection(topics); },
      onContext: (...args) => events.current.onContext(...args),
      onPassage: (...args) => events.current.onPassage(...args),
      onError: (message) => events.current.say(message),
    });
    const { camera } = place;
    if (camera?.name === session.name &&
        (camera.sheetId ? camera.sheetId === session.sheetId : camera.sheet === session.sheet)) {
      map.fitNext = false;
      map.adjustedView = true;
      setCamera(map, camera.x, camera.y, camera.scale);
    }
    active.current = Object.assign(session, { editor: map, save: saver });
    editNewRoot.current = editRoot;
    showLocation();
  }

  useLayoutEffect(() => {
    if (busy || !editNewRoot.current) return;
    editNewRoot.current = false;
    active.current?.editor.editRoot();
  }, [busy]);

  useLayoutEffect(() => {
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
      const wanted = sessionStorage.getItem(requestKey);
      sessionStorage.removeItem(requestKey);
      const asked = wanted && wanted !== remembered.name ? list.find((item) => item.name === wanted) : undefined;
      if (asked) {
        try {
          const doc = await api.mapRead(asked.name);
          if (signal.aborted) return;
          show(doc, signal, {});
          return;
        } catch (error) {
          if (signal.aborted) return;
          events.current.say(String(error));
        }
      }
      const last = list.find((item) => item.name === remembered?.name);
      if (last) show(await api.mapRead(last.name), signal, { ...remembered, camera: lastCamera });
      else localStorage.removeItem(lastMapKey);
    })().catch((error) => { if (!signal.aborted) events.current.say(String(error)); })
      .finally(() => { if (!signal.aborted) { setReady(true); setBusy(false); } });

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
      session?.editor.pauseEdits();
      try {
        if (session) {
          // 还没看全过（刚建好就离开，如开发版的严格模式卸了又装）的镜头不记：记下就会把没摆好的 0,0 还回去
          const { x, y, scale } = session.editor.map.view;
          lastCamera = session.editor.fitNext ? undefined : { name: session.name, sheet: session.sheet, sheetId: session.sheetId, x, y, scale };
          try { session.editor.commitText(); } finally { session.save.close(); }
        }
      } finally {
        const saved = session?.save.flush("leave").finally(() => { if (session.save.dirty) leftovers.add(session.save); });
        departure = Promise.allSettled([saved, transition.current]);
        controller.abort();
        unlisten?.();
        stopFlush();
        void stopListen.then((stop) => stop()).catch(() => {});
        active.current = null;
        session?.editor.destroy();
      }
    };
  }, [el]);

  function changeDocument(work: (signal: AbortSignal) => Promise<void>, reason: SaveReason = "switch") {
    const signal = lifetime.current?.signal;
    if (busy || transition.current || !signal || signal.aborted) return;
    const session = active.current;
    if (reason !== "export") session?.editor.pauseEdits();
    session?.editor.commitText();
    setBusy(true);
    transition.current = (async () => {
      if (session && !await session.save.flush(reason)) return;
      if (!signal.aborted) await work(signal);
    })().catch((error) => { if (!signal.aborted) events.current.say(String(error)); }).finally(() => {
      transition.current = null;
      if (!signal.aborted) {
        session?.editor.resumeEdits();
        setBusy(false);
      }
    });
  }

  async function refreshList(signal: AbortSignal) {
    const list = await api.mapsList();
    if (!signal.aborted) setMaps(list);
  }

  /** 已提交文字并存盘，释放编辑器，重新读导图库。 */
  async function showLibrary(signal: AbortSignal) {
    localStorage.removeItem(lastMapKey);
    lastCamera = undefined;
    if (signal.aborted) return;
    active.current?.save.close();
    active.current?.editor.destroy();
    active.current = null;
    setCurrent(null);
    setSelection([]);
    await refreshList(signal);
  }

  return {
    maps, name, current, selection, busy, ready, active,
    /** 导图 AI 要读图之前：正在改的字提交、没存的改动先存（AI 读到的是站主眼前这一版）。存不成交回 false */
    async settleForAi(editor: MapEditor, name: string, sheetId: string) {
      const session = active.current;
      if (!session || session.editor !== editor || session.name !== name || session.sheetId !== sheetId || transition.current) return;
      session.editor.commitText();
      if (!await session.save.flush("blur")) return;
      await session.save.check();
      if (active.current === session && session.name === name && session.sheetId === sheetId && !transition.current) return session.sheet;
    },
    back() {
      changeDocument(showLibrary);
    },
    open(next: string, sheet = 0) {
      if (next !== name || sheet !== current?.sheet) changeDocument(async (signal) => show(await api.mapRead(next), signal, { sheet }));
    },
    /** 导入后留在库里，刷新列表并交回清单。 */
    importMaps(done: (rows: ImportRow[]) => void) {
      changeDocument(async (signal) => {
        const paths = await api.mapPickImport();
        if (!paths?.length || signal.aborted) return;
        const rows = await api.mapImport(paths);
        if (signal.aborted) return;
        try { await refreshList(signal); } finally { if (!signal.aborted) done(rows); }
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
        show(doc, signal, {}, true);
      });
    },
    rename(from: string, to: string) {
      if (to.trim() === from) return;
      changeDocument(async (signal) => {
        await api.mapRename(from, to);
        await refreshList(signal);
      });
    },
    order(names: string[]) {
      changeDocument(async (signal) => {
        setMaps(mergeOrder(maps, names));
        try { await api.mapsOrderSet(names); }
        catch (error) {
          if (!signal.aborted) setMaps(maps);
          throw error;
        }
        await refreshList(signal);
      });
    },
    remove(target = name) {
      if (!target) return;
      changeDocument(async (signal) => {
        await api.mapDelete(target);
        if (active.current?.name === target) await showLibrary(signal);
        else await refreshList(signal);
      });
    },
  };
}
