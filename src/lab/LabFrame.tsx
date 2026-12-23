// 沙箱：一个只许跑脚本的 iframe（没有 allow-same-origin，碰不到 App 的页面和 Tauri 的调用钥匙），里面是外壳。
// 换一份内容就换一个 iframe（调用方拿 rev 当 key）。
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { LabDoc } from "@/shared/ipc";
import { labDocument, type ShellLook } from "./document";
import { heard } from "./messages";
import type { Spec } from "./shell/values";

function lookNow(): ShellLook {
  const { palette = "paper-sea", theme } = document.documentElement.dataset;
  return { palette, theme: theme === "dark" ? "dark" : "light" };
}

export function LabFrame({ doc, onReady, onFault }: { doc: LabDoc; onReady?: (still: string) => void; onFault?: (message: string) => void }) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [html, setHtml] = useState("");
  const [failed, setFailed] = useState("");
  const on = useRef({ onReady, onFault });
  on.current = { onReady, onFault };
  const session = useMemo(() => crypto.getRandomValues(new Uint32Array(4)).join("-"), []);
  const spec = useMemo(() => JSON.parse(doc.spec!) as Spec, [doc.spec]);

  useEffect(() => {
    let live = true;
    labDocument({ spec, canvas: doc.canvas!, session, still: "", ...lookNow() }).then(
      (text) => live && setHtml(text),
      (e) => live && setFailed(String(e)),
    );
    return () => { live = false; };
  }, [spec, doc.canvas, session]);

  useEffect(() => {
    const hear = (e: MessageEvent) => {
      if (!frame.current || e.source !== frame.current.contentWindow) return;
      const said = heard(e.data, session, spec);
      if (said?.type === "ready") on.current.onReady?.(said.still);
      else if (said?.type === "fault") on.current.onFault?.(said.message);
    };
    window.addEventListener("message", hear);
    return () => window.removeEventListener("message", hear);
  }, [session, spec]);

  const tellLook = useCallback(() => frame.current?.contentWindow?.postMessage({ lab: session, type: "look", ...lookNow() }, "*"), [session]);
  // 配色、明暗写在根上（shared/theme.ts），跟着系统变的也一样
  useEffect(() => {
    const watch = new MutationObserver(tellLook);
    watch.observe(document.documentElement, { attributes: true, attributeFilter: ["data-palette", "data-theme"] });
    return () => watch.disconnect();
  }, [tellLook]);

  if (failed) return <p className="empty selectable">{failed}</p>;
  return <iframe ref={frame} className="lab-sandbox" sandbox="allow-scripts" title={doc.title} srcDoc={html || undefined} onLoad={tellLook} />;
}
