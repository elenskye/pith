// 设置 › 文献库（2.0.0 第 17 期，decisions/0070「界面」；以前叫「导入」，页的 id 还是 import）。从上往下：
// 盯着的文件夹（每个一行：路径、开关、不在了的圆点、移除；「＋」开文件夹对话框）、联网补全（从「数据」挪来）、
// 文献库 PDF（从「知识库与检索」挪来）、原来的导入（Zotero、文件）。不写说明文字（规则 0）。
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { FileX, Lock, X } from "lucide-react";
import { api } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { Switch } from "@/shared/controls";
import { MetadataSettingsSection } from "@/metadata/MetadataSettings";
import { ImportPage } from "@/import/ImportPage";

export function LibrarySettings({ onDone }: { onDone: () => void }) {
  return (
    <>
      <section className="set-block">
        <h3 className="set-block-title">盯着的文件夹</h3>
        <WatchFolders />
      </section>
      <section className="set-block">
        <h3 className="set-block-title">联网补全</h3>
        <div className="st">
          <MetadataSettingsSection />
        </div>
      </section>
      <section className="set-block">
        <h3 className="set-block-title">文献库 PDF</h3>
        <PdfIndex />
      </section>
      <section className="set-block">
        <h3 className="set-block-title">导入</h3>
        <ImportPage onDone={onDone} />
      </section>
    </>
  );
}

const folderName = (p: string) => p.replace(/\/+$/, "").split("/").pop() || p;

/** 盯着的文件夹：Pith 开着时每 20 秒看一遍第一层，新的 PDF 进入库队列（Rust 的 import/watch.rs）；默认一个都不盯 */
function WatchFolders() {
  const ui = useUi();
  const qc = useQueryClient();
  const q = useQuery({ queryKey: ["watch"], queryFn: api.watchList, refetchInterval: 20_000 });
  const run = async (fn: () => Promise<unknown>) => {
    try {
      await fn();
    } catch (e) {
      ui.notify(String(e), "error");
    }
    void qc.invalidateQueries({ queryKey: ["watch"] });
  };
  const add = async () => {
    const path = await api.pickFolder("盯着的文件夹");
    if (path) await run(() => api.watchAdd(path));
  };
  const list = q.data ?? [];
  return (
    <div className="st">
      {list.length > 0 && (
        <div className="st-rows">
          {list.map((w) => (
            <div key={w.id} className={`st-row watch-row ${w.enabled ? "" : "is-off"}`}>
              <span className="st-k watch-k">
                {w.missing && <i className="watch-miss" aria-label="不在了" />}
                <span className="truncate">{folderName(w.path)}</span>
              </span>
              <span className="st-v">
                <span className="st-path selectable">{w.path}</span>
              </span>
              <span className="st-act watch-act">
                <Switch on={w.enabled} onChange={(v) => void run(() => api.watchSet(w.id, v))} />
                <button className="mdl-x" aria-label="移除" onClick={() => void run(() => api.watchRemove(w.id))}>
                  <X size={14} />
                </button>
              </span>
            </div>
          ))}
        </div>
      )}
      <button className="pith-button pith-sweep mt-4" aria-label="加文件夹" onClick={() => void add()}>
        ＋
      </button>
    </div>
  );
}

/** 文献库的 PDF（1.2.0）：后台一页页读出字（扫描页本机识别），文献库搜索、对话都能找到 PDF 里的字。能暂停 */
function PdfIndex() {
  const ui = useUi();
  const q = useQuery({
    queryKey: ["pdfIndex"],
    queryFn: api.pdfIndexStatus,
    refetchInterval: (x) => {
      const d = x.state.data;
      return d && !d.paused && d.done + d.locked + d.failed < d.files ? 1500 : 15000;
    },
  });
  const st = q.data;
  if (!st) return null;
  const finished = st.done + st.locked + st.failed;
  const pct = st.files ? Math.round((finished / st.files) * 100) : 100;
  const running = !st.paused && finished < st.files;
  const toggle = async () => {
    try {
      q.refetch();
      await api.pdfIndexPause(!st.paused);
      void q.refetch();
    } catch (e) {
      ui.notify(String(e), "error");
    }
  };
  const cur = st.current;
  return (
    <div className="kb-index">
      <div className="kb-index-row">
        <span className="num">
          {st.done.toLocaleString()} / {st.files.toLocaleString()} 份 · {st.pages.toLocaleString()} 页
        </span>
        {st.ocrPages > 0 && <span className="num">识别 {st.ocrPages.toLocaleString()} 页</span>}
        {st.locked > 0 && (
          <span className="num kb-index-ic" title="要密码">
            <Lock size={13} /> {st.locked}
          </span>
        )}
        {st.failed > 0 && (
          <span className="num kb-index-ic" title="打不开">
            <FileX size={13} /> {st.failed}
          </span>
        )}
      </div>
      {st.files > 0 && (
        <span className="kb-index-bar" aria-hidden="true">
          <i style={{ width: `${pct}%` }} className={running && cur ? "is-run" : ""} />
        </span>
      )}
      {running && cur && (
        <p className="pdf-index-now">
          {st.warming ? "准备识别 " : cur.ocr ? "识别 " : "在读 "}
          <b>{cur.title || "无标题"}</b> <span className="num">{cur.page} / {cur.pages}</span>
        </p>
      )}
      {st.error && <p className="mt-2 text-xs text-destructive">{st.error}</p>}
      {finished < st.files && (
        <button className="pith-button pith-sweep mt-4" onClick={toggle}>
          {st.paused ? "接着读" : "暂停"}
        </button>
      )}
    </div>
  );
}
