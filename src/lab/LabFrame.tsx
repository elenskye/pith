// 沙箱：一个只许跑脚本的 iframe（没有 allow-same-origin，碰不到 App 的页面和 Tauri 的调用钥匙），里面是外壳。
// 换一份内容就换一个 iframe（调用方拿 rev 当 key）。
import { useCallback, useEffect, useImperativeHandle, useMemo, useRef, useState, type Ref } from "react";
import type { LabDoc, LabSnapshot } from "@/shared/ipc";
import { NO_STILL, labDocument, type ShellLook, type Still } from "./document";
import { heard } from "./messages";
import type { Spec, Values } from "./shell/values";

/** 画出来的那一帧 */
export type LabState = { values: Values; step: number; round: number };
export type LabHandle = {
  /** 导出要的静态图；外壳没答就是空的 */
  still: () => Promise<Still>;
  /** 回到这篇快照笔记记下的那一组 */
  recall: (note: string) => void;
};

/** 推演型要从头推一遍，给够时间 */
const STILL_WAIT = 15_000;

function lookNow(): ShellLook {
  const { palette = "paper-sea", theme } = document.documentElement.dataset;
  return { palette, theme: theme === "dark" ? "dark" : "light" };
}

export function LabFrame({ ref, doc, shots, onReady, onState, onFault }: {
  ref?: Ref<LabHandle>; doc: LabDoc; shots: LabSnapshot[]; onReady?: () => void; onState?: (state: LabState) => void; onFault?: (message: string) => void;
}) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [html, setHtml] = useState("");
  const [failed, setFailed] = useState("");
  const on = useRef({ onReady, onState, onFault });
  on.current = { onReady, onState, onFault };
  const asking = useRef<{ id: number; give: (still: Still) => void }>(null);
  const asks = useRef(0);
  const session = useMemo(() => crypto.getRandomValues(new Uint32Array(4)).join("-"), []);
  const spec = useMemo(() => JSON.parse(doc.spec!) as Spec, [doc.spec]);

  useEffect(() => {
    let live = true;
    labDocument({ spec, canvas: doc.canvas!, session, still: NO_STILL, ...lookNow() }).then(
      (text) => live && setHtml(text),
      (e) => live && setFailed(String(e)),
    );
    return () => { live = false; };
  }, [spec, doc.canvas, session]);

  useEffect(() => {
    const hear = (e: MessageEvent) => {
      if (!frame.current || e.source !== frame.current.contentWindow) return;
      const said = heard(e.data, session, spec);
      if (said?.type === "ready") on.current.onReady?.();
      else if (said?.type === "values") on.current.onState?.({ values: said.values, step: said.step, round: said.round });
      else if (said?.type === "still") {
        // 上一回迟到的不收
        if (asking.current?.id === said.id) asking.current.give(said.still);
      }
      else if (said?.type === "fault") on.current.onFault?.(said.message);
    };
    window.addEventListener("message", hear);
    return () => window.removeEventListener("message", hear);
  }, [session, spec]);

  const tell = useCallback((message: object) => frame.current?.contentWindow?.postMessage({ lab: session, ...message }, "*"), [session]);
  const tellLook = useCallback(() => tell({ type: "look", ...lookNow() }), [tell]);
  const tellShots = useCallback(() => tell({ type: "shots", shots }), [tell, shots]);
  useEffect(tellShots, [tellShots]);
  useImperativeHandle(ref, () => ({
    recall: (note) => tell({ type: "recall", note }),
    still: () => new Promise((resolve) => {
      const id = ++asks.current;
      const give = (still: Still) => { clearTimeout(timer); asking.current = null; resolve(still); };
      const timer = setTimeout(() => give(NO_STILL), STILL_WAIT);
      asking.current = { id, give };
      tell({ type: "still", id });
    }),
  }), [tell]);
  useEffect(() => () => asking.current?.give(NO_STILL), []);
  // 配色、明暗写在根上（shared/theme.ts），跟着系统变的也一样
  useEffect(() => {
    const watch = new MutationObserver(tellLook);
    watch.observe(document.documentElement, { attributes: true, attributeFilter: ["data-palette", "data-theme"] });
    return () => watch.disconnect();
  }, [tellLook]);

  if (failed) return <p className="empty selectable">{failed}</p>;
  return <iframe ref={frame} className="lab-sandbox" sandbox="allow-scripts" title={doc.title} srcDoc={html || undefined} onLoad={() => { tellLook(); tellShots(); }} />;
}
