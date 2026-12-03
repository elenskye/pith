// 预览窗（2.0.0 第 8 期，src-tauri/src/preview.rs）：顶上一条（地址、在浏览器里打开），下面一个 iframe 开本机地址。
// 挡外网的规则装好了（previewGuard）才放 iframe 进来；交付卡再点一个地址，Rust 发 `pith:preview` 换掉。
import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "@/shared/ipc";

export function PreviewApp({ initial }: { initial: string }) {
  const [url, setUrl] = useState(initial);
  const [ready, setReady] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [reload, setReload] = useState(0);
  useEffect(() => {
    api.previewGuard().then(
      () => setReady(true),
      (e) => setError(String(e)),
    );
    const off = listen<string>("pith:preview", (e) => {
      setUrl(e.payload);
      setReload((n) => n + 1);
    });
    return () => void off.then((f) => f());
  }, []);
  useEffect(() => {
    document.title = url;
  }, [url]);
  return (
    <div className="preview-app">
      <div className="preview-bar" data-tauri-drag-region>
        <span className="num selectable">{url}</span>
        <button className="pith-link" onClick={() => setReload((n) => n + 1)}>
          刷新
        </button>
        <button className="pith-link act" onClick={() => void api.previewBrowser(url).catch((e) => setError(String(e)))}>
          在浏览器里打开
        </button>
      </div>
      {error ? <p className="empty selectable">{error}</p> : ready && <iframe key={`${url}#${reload}`} src={url} sandbox="allow-scripts allow-same-origin allow-forms allow-modals" title="预览" />}
    </div>
  );
}
