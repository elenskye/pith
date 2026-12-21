// 设置 › 文献库（以前叫「导入」，页的 id 还是 import）。从上往下：
// 盯着的文件夹（每个一行：路径、开关、不在了的圆点、移除；「＋」开文件夹对话框）、联网补全（从「数据」挪来）、
// 文献库 PDF、解析成文本（PDF 页数上限）、原来的导入（Zotero、文件）。不写说明文字（规则 0）。
import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { FileX, Lock, X } from "lucide-react";
import { api } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { Switch } from "@/shared/controls";
import { clampTo, money } from "@/shared/format";
import { SaveTick } from "@/shared/SaveTick";
import { InfoTip } from "@/shared/InfoTip";
import { MetadataSettingsSection } from "@/metadata/MetadataSettings";
import { ScrollList } from "@/shared/ScrollList";
import { ImportPage } from "@/import/ImportPage";
import "@/styles/st-skills.css";

export function LibrarySettings({ onDone }: { onDone: () => void }) {
  return (
    <>
      <section className="set-block">
        <WatchFolders />
      </section>
      <section className="set-block">
        <MetadataSettingsSection />
      </section>
      <section className="set-block">
        <PdfIndex />
      </section>
      <section className="set-block">
        <h3 className="set-block-title">解析成文本</h3>
        <TextSettings />
      </section>
      <section className="set-block">
        <h3 className="set-block-title">导入</h3>
        <ImportPage onDone={onDone} />
      </section>
    </>
  );
}

const folderName = (p: string) => p.replace(/\/+$/, "").split("/").pop() || p;

/** 盯着的文件夹：Pith 开着时盯着第一层（文件监听，放稳几秒后），新的 PDF、BibTeX、RIS 进入库队列（Rust 的 import/watch.rs）；默认一个都不盯 */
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
      <div className="set-head is-block">
        <h3 className="set-block-title">盯着的文件夹</h3>
        <button className="pith-button pith-button--s pith-sweep" aria-label="加文件夹" onClick={() => void add()}>
          ＋
        </button>
      </div>
      {list.length > 0 && (
        <ScrollList label="盯着的文件夹">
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
        </ScrollList>
      )}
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
  if (!st)
    return (
      <div className="st">
        <div className="set-head is-block">
          <h3 className="set-block-title">文献库 PDF</h3>
        </div>
      </div>
    );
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
    <div className="st">
      <div className="set-head is-block">
        <h3 className="set-block-title">文献库 PDF</h3>
        {finished < st.files && (
          <button className="pith-button pith-button--s pith-sweep" onClick={toggle}>
            {st.paused ? "接着读" : "暂停"}
          </button>
        )}
      </div>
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
          <span className="prog-bar" aria-hidden="true">
            <i style={{ width: `${pct}%` }} className={running && cur ? "is-run" : ""} />
          </span>
        )}
        {running && cur && (
          <p className="pdf-index-now">
            {st.warming ? "准备识别 " : cur.ocr ? "识别 " : "在读 "}
            <b>{cur.title || "无标题"}</b> <span className="num">{cur.page} / {cur.pages}</span>
          </p>
        )}
        {st.error && <p className="mt-2 t-small text-destructive">{st.error}</p>}
      </div>
    </div>
  );
}

/** 解析成文本：PDF 超过多少页提示改用 EPUB；Mathpix 每页的价 */
function TextSettings() {
  const qc = useQueryClient();
  const ui = useUi();
  const q = useQuery({ queryKey: ["conceptTextSettings"], queryFn: api.conceptTextSettings });
  const v = q.data;
  const [limit, setLimit] = useState("");
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    if (v) setLimit(String(v.settings.pdfPageLimit));
  }, [v?.settings.pdfPageLimit]);
  if (!v) return null;
  const n = clampTo(limit, v.pdfPageRange, true);
  const changed = n !== null && n !== v.settings.pdfPageLimit;
  const save = async (pdfPageLimit: number) => {
    setSaving(true);
    try {
      qc.setQueryData(["conceptTextSettings"], await api.conceptTextSettingsSet({ ...v.settings, pdfPageLimit }));
    } catch (e) {
      ui.notify(String(e), "error");
    } finally {
      setSaving(false);
    }
  };
  const submit = () => {
    if (saving) return;
    const n = clampTo(limit, v.pdfPageRange, true);
    if (n === null) return void setLimit(String(v.settings.pdfPageLimit));
    if (n === v.settings.pdfPageLimit) return;
    setLimit(String(n));
    void save(n);
  };
  return (
    <div className="st">
      <div className="st-rows">
        <div className="st-row">
          <span className="st-k">
            PDF 上限
            <InfoTip text={`Mathpix ${money(v.mathpixPageUsd)} / 页`} />
          </span>
          <div className="st-v">
            <form
              className="st-inline"
              noValidate
              onSubmit={(e) => {
                e.preventDefault();
                submit();
              }}
            >
              <input name="limit" type="number" min={v.pdfPageRange[0]} max={v.pdfPageRange[1]} value={limit} onChange={(e) => setLimit(e.target.value)} className="pith-field pith-field--s st-num" aria-label="PDF 页数上限" />
              <span className="st-sm">页</span>
              <SaveTick show={changed} onClick={submit} pending={saving} />
            </form>
          </div>
        </div>
      </div>
    </div>
  );
}
