import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, type MapDoc, type MapInfo } from "@/shared/ipc";
import { MapEditor, type MapContext, type TopicSelection } from "./editor";
import { MapSave, type SaveReason } from "./save";
import { newSheet, type Point, type Structure, type XmindSheet } from "./xmind";

const lastMapKey = "pith.map.last";
const resourcePrefix = "xap:resources/";
let departure: Promise<unknown> | undefined;

type Session = { name: string; editor: MapEditor; save: MapSave };

export function useMapDocument(
  el: RefObject<HTMLDivElement | null>,
  say: (message: string) => void,
  onContext: (hit: MapContext, at: Point, canvas: Point) => void,
) {
  const [maps, setMaps] = useState<MapInfo[]>([]);
  const [name, setName] = useState("");
  const [selection, setSelection] = useState<TopicSelection[]>([]);
  const [busy, setBusy] = useState(true);
  const active = useRef<Session>(null);
  const lifetime = useRef<AbortController>(null);
  const editNewRoot = useRef(false);
  const transition = useRef<Promise<void> | null>(null);
  const events = useRef({ say, onContext });
  events.current = { say, onContext };

  function show(doc: MapDoc, signal: AbortSignal, editRoot = false) {
    if (signal.aborted || !el.current) return;
    let sheets = JSON.parse(doc.content) as XmindSheet[];
    if (!sheets[0]?.rootTopic) throw "导图里没有画布。";
    active.current?.editor.destroy();
    setSelection([]);
    const session = { name: doc.name };
    const snapshot = () => JSON.stringify([map.sheet(true), ...sheets.slice(1)]);
    const saver = new MapSave(JSON.stringify(sheets), doc.stamp, {
      snapshot,
      async write(content, base) {
        const stamp = await api.mapSave(session.name, content, base);
        if (!signal.aborted) {
          const info = { name: session.name, title: (JSON.parse(content) as XmindSheet[])[0].rootTopic.title, modified: new Date().toISOString() };
          setMaps((list) => [info, ...list.filter((item) => item.name !== session.name)]);
        }
        return stamp;
      },
      async reload() {
        const latest = await api.mapRead(session.name);
        const next = JSON.parse(latest.content) as XmindSheet[];
        if (!next[0]?.rootTopic) throw "导图里没有画布。";
        sheets = next;
        if (!signal.aborted) map.load(sheets[0], { keepView: true });
        return { content: JSON.stringify(sheets), stamp: latest.stamp };
      },
      say: (message) => events.current.say(message),
    });
    const map = new MapEditor(el.current, sheets[0], {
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
    setName(doc.name);
    localStorage.setItem(lastMapKey, doc.name);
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
      const remembered = localStorage.getItem(lastMapKey);
      const first = list.find((item) => item.name === remembered) ?? list[0];
      if (first) show(await api.mapRead(first.name), signal);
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

  function changeDocument(work: (signal: AbortSignal) => Promise<void>) {
    const signal = lifetime.current?.signal;
    if (busy || transition.current || !signal || signal.aborted) return;
    const session = active.current;
    session?.editor.commitText();
    setBusy(true);
    transition.current = (async () => {
      if (session && !await session.save.flush("switch")) return;
      if (!signal.aborted) await work(signal);
    })().catch((error) => { if (!signal.aborted) events.current.say(String(error)); }).finally(() => {
      transition.current = null;
      if (!signal.aborted) setBusy(false);
    });
  }

  return {
    maps, name, selection, busy, active,
    refreshList() {
      const signal = lifetime.current?.signal;
      void api.mapsList().then((list) => {
        if (!signal?.aborted) setMaps(list);
      }).catch((error) => { if (!signal?.aborted) events.current.say(String(error)); });
    },
    open(next: string) {
      if (next !== name) changeDocument(async (signal) => show(await api.mapRead(next), signal));
    },
    create(structure: Structure) {
      changeDocument(async (signal) => {
        const sheet = newSheet(structure);
        const doc = await api.mapCreate("未命名导图", JSON.stringify([sheet]));
        if (signal.aborted) return;
        setMaps((list) => [{ name: doc.name, title: sheet.rootTopic.title, modified: new Date().toISOString() }, ...list]);
        show(doc, signal, true);
      });
    },
    rename(to: string) {
      const session = active.current;
      if (!session || !to.trim() || to.trim() === name) return;
      changeDocument(async (signal) => {
        const next = await api.mapRename(name, to);
        localStorage.setItem(lastMapKey, next);
        if (signal.aborted) return;
        session.name = next;
        setName(next);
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
        setName("");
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
