// 页边注：展开引用的原文、位置和对照译文，可跳到原文面板、阅读器、网页或文献库。
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { api, type ChatCite } from "@/shared/ipc";
import { useNav } from "@/app/nav";
import { useRead } from "@/reader/useRead";
import { mdTable } from "@/source/mdTable";

// 开着几个页边注：右侧浮出栏（SidePanel）看它让开（2.0.0 第 13 期）
let opened = 0;
const listeners = new Set<() => void>();
const subscribe = (f: () => void) => (listeners.add(f), () => void listeners.delete(f));
/** 有页边注开着 */
export const useNoteOpen = () => useSyncExternalStore(subscribe, () => opened > 0);

/** top：对齐点的那个编号所在的行 */
export function Sidenote({ cite: c, top }: { cite: ChatCite; top?: number }) {
  const nav = useNav();
  const { read, readFile } = useRead();
  useEffect(() => {
    opened++;
    listeners.forEach((f) => f());
    return () => {
      opened--;
      listeners.forEach((f) => f());
    };
  }, []);
  // 编号在窗口很靠下时，页边注往上提到整张看得见（最多提到滚动区的顶）；图片晚到、变高了再算一次
  const box = useRef<HTMLSpanElement>(null);
  const lifted = useRef(0);
  const [lift, setLift] = useState(0);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const fit = () => {
      let port: HTMLElement | null = el.parentElement;
      while (port && !/auto|scroll/.test(getComputedStyle(port).overflowY)) port = port.parentElement;
      const frame = (port ?? document.documentElement).getBoundingClientRect();
      const r = el.getBoundingClientRect();
      const natural = r.top + lifted.current;
      const next = Math.round(Math.max(0, Math.min(natural + r.height - (frame.bottom - 16), natural - (frame.top + 16))));
      lifted.current = next;
      setLift(next);
    };
    fit();
    const ro = new ResizeObserver(fit);
    ro.observe(el);
    return () => ro.disconnect();
  }, [top, c.n]);
  return (
    <span ref={box} className="side-note pith-sidenote" style={{ ...(top === undefined ? {} : { top }), ...(lift ? { marginTop: -lift } : {}) }}>
      <span className="pith-sidenote-head">
        <i>{c.n}</i>
        {c.kind}
      </span>
      <b>{c.src}</b>
      {c.loc && <span className="loc num">{c.loc}</span>}
      {mdTable(c.text, "side-note-table") ?? <q className="selectable">{c.text}</q>}
      {!!c.images?.length && (
        <span className="side-note-figs">
          {c.images.map((im) => (
            <figure key={im.id}>
              <img src={api.pictureUrl(im)} alt={im.caption} loading="lazy" />
              {im.caption && <figcaption>{im.caption}</figcaption>}
            </figure>
          ))}
        </span>
      )}
      {c.translation && (
        <span className="side-note-zh">
          {c.translationLoc && <span className="loc num">对照 · {c.translationLoc}</span>}
          <q className="selectable">{c.translation}</q>
        </span>
      )}
      <span className="pith-sidenote-go">
        {c.material && (
          <button className="pith-link" onClick={() => nav.openSource(c.material!, c.passage)}>
            原文
          </button>
        )}
        {c.url && (
          <button className="pith-link" onClick={() => void api.openUrl(c.url!).catch((e) => nav.say(String(e)))}>
            打开网页
          </button>
        )}
        {typeof c.attachment === "number" && (
          <button className="pith-link" onClick={() => read(c.attachment!, c.pdfPage ?? undefined, c.passage ?? undefined)}>
            阅读
          </button>
        )}
        {typeof c.file === "number" && typeof c.attachment !== "number" && (
          <button className="pith-link" onClick={() => readFile(c.file!, c.pdfPage ?? undefined, c.passage ?? undefined)}>
            阅读
          </button>
        )}
        {c.openFile && c.material && (
          <button className="pith-link" onClick={() => void api.kbOpenFile(c.material!).catch((e) => nav.say(String(e)))}>
            打开原文件
          </button>
        )}
        {typeof c.item === "number" && (
          <button className="pith-link" onClick={() => nav.openItem(c.item!)}>
            文献库
          </button>
        )}
      </span>
    </span>
  );
}
