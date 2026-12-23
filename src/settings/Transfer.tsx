// 整库导出、从导出恢复，以及恢复结果（备份恢复共用）。规则与核对都在 Rust（transfer.rs）。
// 1.2.0 第 6 期照 R1 重画：小标题、两个按钮；结果是一张 .st-done 小卡，核对表折在卡里（1.3.5 规则 0：不写说明）。
import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { LoaderCircle, X } from "lucide-react";
import { api, type ExportPreview, type ExportReport, type LibraryCounts, type RestoreReport } from "@/shared/ipc";
import { Checks, Modal, useUi } from "@/shared/ui";
import { formatSize } from "@/library/labels";
import { localMinute } from "@/shared/format";
import { switchStudio } from "@/note/useFill";
import "@/styles/st-word.css";

function countsLine(c: LibraryCounts) {
  return `文献 ${c.items} · 附件 ${c.attachments} · 笔记 ${c.notes} · 标注 ${c.annotations} · 集合 ${c.collections} · 附件文件 ${c.files} 个（${formatSize(c.bytes)}）`;
}

/** 恢复完成后的结果（从备份或从导出） */
export function RestoreResult({ r, title, onClose }: { r: RestoreReport; title: string; onClose: () => void }) {
  return (
    <div className={`st-done ${r.missingFiles > 0 || r.filesKept > 0 ? "is-warn" : ""}`}>
      <h4>{title}</h4>
      <p className="num">{countsLine(r.counts)}</p>
      {r.fromSchema !== r.toSchema && (
        <p className="num">
          数据库 {r.fromSchema} → {r.toSchema}
        </p>
      )}
      {r.missingFiles > 0 && <p className="st-err">缺 {r.missingFiles} 个附件文件</p>}
      {r.filesKept > 0 && <p className="st-err">{r.filesKept} 个同名文件没覆盖</p>}
      <button className="st-x" onClick={onClose} aria-label="关上">
        <X size={14} />
      </button>
      <Checks title="核对" checks={r.checks} columns={["导出里", "库里"]} />
    </div>
  );
}

function ExportResult({ r, onClose }: { r: ExportReport; onClose: () => void }) {
  const { notify } = useUi();
  return (
    <div className={`st-done ${r.missingFiles.length > 0 ? "is-warn" : ""}`}>
      <h4>导出了</h4>
      <p className="num">{countsLine(r.counts)}</p>
      <p>
        <span className="st-path selectable">{r.path}</span>
        <button className="pith-link" onClick={() => api.exportReveal(r.path).catch((e) => notify(String(e), "error"))}>
          访达
        </button>
      </p>
      {r.missingFiles.length > 0 && (
        <p className="st-err" title={r.missingFiles.join("\n")}>
          缺 {r.missingFiles.length} 个附件文件
        </p>
      )}
      <button className="st-x" onClick={onClose} aria-label="关上">
        <X size={14} />
      </button>
      <Checks title="自检" checks={r.checks} columns={["库里", "导出里"]} />
    </div>
  );
}

function PreviewDialog({ p, onCancel, onOk }: { p: ExportPreview; onCancel: () => void; onOk: () => void }) {
  return (
    <Modal title="从导出恢复" onClose={onCancel} width="w-[30rem]">
      <div className="pith-dialog-msg st-dlg">
        <p className="num">
          {localMinute(p.exportedAt, true)} · App {p.appVersion} · 数据库 {p.schemaVersion}
        </p>
        <p className="st-path selectable" title={p.path}>
          {p.path}
        </p>
        <p className="st-sub num">{countsLine(p.counts)}</p>
        {p.missingFiles > 0 && <p className="st-err">缺 {p.missingFiles} 个附件文件</p>}
      </div>
      <div className="pith-dialog-acts">
        <button onClick={onOk} className="pith-button pith-sweep pith-button--danger">
          替换
        </button>
      </div>
    </Modal>
  );
}

/** 设置页「整库导出」一节。onRestored：库被整个换掉之后（界面要回到初始状态、全部刷新） */
export function ExportSection({ exportsDir, onRestored }: { exportsDir: string | undefined; onRestored: () => void }) {
  const { notify } = useUi();
  const qc = useQueryClient();
  const [busy, setBusy] = useState<string | null>(null);
  const [exported, setExported] = useState<ExportReport | null>(null);
  const [preview, setPreview] = useState<{ dir: string; p: ExportPreview } | null>(null);
  const [restored, setRestored] = useState<RestoreReport | null>(null);

  const run = async <T,>(label: string, f: () => Promise<T>): Promise<T | undefined> => {
    setBusy(label);
    try {
      return await f();
    } catch (e) {
      notify(String(e), "error");
      return undefined;
    } finally {
      setBusy(null);
    }
  };

  const doExport = async () => {
    const dir = await api.pickFolder("导出到", exportsDir);
    if (!dir) return;
    setRestored(null);
    const r = await run("在导出", () => api.exportCreate(dir));
    if (r) setExported(r);
  };

  const pickRestore = async () => {
    const dir = await api.pickFolder("整库导出的文件夹", exportsDir);
    if (!dir) return;
    const p = await run("在读", () => api.exportInspect(dir));
    if (p) setPreview({ dir, p });
  };

  const doRestore = async () => {
    if (!preview) return;
    const { dir } = preview;
    setPreview(null);
    setExported(null);
    const r = await run("在恢复", () => switchStudio(qc, `export ${dir}`, () => api.exportRestore(dir)));
    if (r) {
      setRestored(r);
      onRestored();
    }
  };

  return (
    <>
      <div className="set-head is-h3">
        <p className="set-h3">整库导出</p>
        <div className="set-head-acts">
          <button className="pith-button pith-button--s pith-sweep" onClick={doExport} disabled={busy !== null}>
            导出到…
          </button>
          <button className="pith-button pith-button--s pith-button--quiet" onClick={pickRestore} disabled={busy !== null}>
            恢复…
          </button>
        </div>
      </div>
      {busy && (
        <p className="st-wait">
          <LoaderCircle size={13} className="st-spin" />
          {busy}
        </p>
      )}
      {exported && <ExportResult r={exported} onClose={() => setExported(null)} />}
      {restored && <RestoreResult r={restored} title="已从导出恢复" onClose={() => setRestored(null)} />}
      {preview && <PreviewDialog p={preview.p} onCancel={() => setPreview(null)} onOk={doRestore} />}
    </>
  );
}
