// 整库导出、从导出恢复，以及恢复结果（备份恢复共用）。规则与核对都在 Rust（transfer.rs）。
// 1.2.0 第 6 期照 R1 重画：小标题、一段说明、两个按钮；结果是一张 .st-done 小卡，核对表折在卡里。
import { useState } from "react";
import { LoaderCircle, X } from "lucide-react";
import { api, type ExportPreview, type ExportReport, type LibraryCounts, type RestoreReport } from "@/shared/ipc";
import { Checks, Modal, useUi } from "@/shared/ui";
import { formatSize, formatTime } from "@/library/labels";
import "@/styles/st-word.css";

export function countsLine(c: LibraryCounts) {
  return `文献 ${c.items} · 附件 ${c.attachments} · 笔记 ${c.notes} · 标注 ${c.annotations} · 集合 ${c.collections} · 附件文件 ${c.files} 个（${formatSize(c.bytes)}）`;
}

/** 恢复完成后的结果（从备份或从导出） */
export function RestoreResult({ r, title, onClose }: { r: RestoreReport; title: string; onClose: () => void }) {
  return (
    <div className={`st-done ${r.missingFiles > 0 ? "is-warn" : ""}`}>
      <h4>{title}</h4>
      <p className="num">{countsLine(r.counts)}</p>
      {r.fromSchema !== r.toSchema && (
        <p>
          数据库从第 {r.fromSchema} 版升级到了第 {r.toSchema} 版。
        </p>
      )}
      {r.missingFiles > 0 && <p className="st-err">{r.missingFiles} 个附件文件找不到，这些附件打不开（记录还在）。</p>}
      {r.safetyBackup && <p>恢复前的库已经自动备份了一份（备份列表里的「恢复前」），需要时可以再恢复回来。</p>}
      <button className="st-x" onClick={onClose} aria-label="关上">
        <X size={14} />
      </button>
      <Checks title="核对（导出 ↔ 恢复后的库）" checks={r.checks} columns={["导出里", "库里"]} />
    </div>
  );
}

function ExportResult({ r, onClose }: { r: ExportReport; onClose: () => void }) {
  const { notify } = useUi();
  return (
    <div className={`st-done ${r.missingFiles.length > 0 ? "is-warn" : ""}`}>
      <h4>导出好了</h4>
      <p className="num">{countsLine(r.counts)}</p>
      <p>
        <span className="st-path selectable">{r.path}</span>
        <button className="pith-link" onClick={() => api.exportReveal(r.path).catch((e) => notify(String(e), "error"))}>
          在访达里显示
        </button>
      </p>
      {r.missingFiles.length > 0 && (
        <p className="st-err">
          {r.missingFiles.length} 个附件文件在文件库里本来就找不到，没有导出：{r.missingFiles.slice(0, 5).join("、")}
          {r.missingFiles.length > 5 ? " 等" : ""}
        </p>
      )}
      <button className="st-x" onClick={onClose} aria-label="关上">
        <X size={14} />
      </button>
      <Checks title="自检（库里 ↔ 按导出重建的库）" checks={r.checks} columns={["库里", "导出里"]} />
    </div>
  );
}

function PreviewDialog({ p, onCancel, onOk }: { p: ExportPreview; onCancel: () => void; onOk: () => void }) {
  return (
    <Modal title="从导出恢复" onClose={onCancel} width="w-[30rem]">
      <div className="pith-dialog-msg st-dlg">
        <p>
          导出于 {formatTime(p.exportedAt)} · App {p.appVersion} · 数据库第 {p.schemaVersion} 版
        </p>
        <p className="st-path selectable" title={p.path}>
          {p.path}
        </p>
        <p className="st-sub num">{countsLine(p.counts)}</p>
        {p.missingFiles > 0 && <p className="st-err">{p.missingFiles} 个附件文件在导出里找不到（或大小不对），恢复后这些附件打不开。</p>}
        <p>现在的整个库会换成这份导出。替换前会自动备份一份「恢复前」，需要时可以从备份列表恢复回来。</p>
      </div>
      <div className="pith-dialog-acts">
        <button onClick={onCancel} className="pith-button pith-button--quiet">
          算了
        </button>
        <button onClick={onOk} className="pith-button pith-sweep pith-button--danger">
          替换现在的库
        </button>
      </div>
    </Modal>
  );
}

/** 设置页「整库导出」一节。onRestored：库被整个换掉之后（界面要回到初始状态、全部刷新） */
export function ExportSection({ exportsDir, onRestored }: { exportsDir: string | undefined; onRestored: () => void }) {
  const { notify } = useUi();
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
    const dir = await api.pickFolder("选择导出到哪个文件夹（会在里面新建一个文件夹）", exportsDir);
    if (!dir) return;
    setRestored(null);
    const r = await run("正在导出并自检…", () => api.exportCreate(dir));
    if (r) setExported(r);
  };

  const pickRestore = async () => {
    const dir = await api.pickFolder("选择整库导出的文件夹（里面有 library.json）", exportsDir);
    if (!dir) return;
    const p = await run("正在读取导出…", () => api.exportInspect(dir));
    if (p) setPreview({ dir, p });
  };

  const doRestore = async () => {
    if (!preview) return;
    const { dir } = preview;
    setPreview(null);
    setExported(null);
    const r = await run("正在恢复…", () => api.exportRestore(dir));
    if (r) {
      setRestored(r);
      onRestored();
    }
  };

  return (
    <>
      <p className="set-h3">整库导出</p>
      <p className="st-note">
        把整个库（文献、笔记、标注、设置）连同全部附件文件导出到一个文件夹，导出后自动核对一遍。<b>library.json</b> 是普通 JSON，不靠这个 App 也能读。换电脑、从开发版搬到正式版时，在新的地方「从导出恢复」。
      </p>
      <div className="st-bar">
        <button className="pith-button pith-button--s pith-sweep" onClick={doExport} disabled={busy !== null}>
          导出到…
        </button>
        <button className="pith-button pith-button--s pith-button--quiet" onClick={pickRestore} disabled={busy !== null}>
          从导出恢复…
        </button>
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
