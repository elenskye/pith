import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowLeft, LoaderCircle, TriangleAlert } from "lucide-react";
import { Checks, AFTER_CHANGE } from "@/shared/ui";
import { api, type FileIssue, type FilePreview, type RunDetail, type RunSummary, type ZoteroPreview } from "@/shared/ipc";
import { formatSize, itemTypeLabel, sourceLabel } from "@/library/labels";
import { localMinute } from "@/shared/format";
import { useMetadata } from "@/metadata/MetadataProvider";
import { ScrollList } from "@/shared/ScrollList";
import { composing } from "@/shared/ime";
import "@/styles/st-import.css";

type Stage =
  | { kind: "choose" }
  | { kind: "zotero"; dir: string; baseDir: string | null }
  | { kind: "file"; path: string }
  | { kind: "report"; run: RunDetail; fresh: boolean };

/** 导入：选来源 → 预览（不写库）→ 导入（先自动备份，一个事务写完并核对）→ 报告。
 *  1.2.0 第 6 期照 R1 重画：入口是两张卡，预览和报告是 .st-rows 的几行加几个大数字，导入记录是 .st-list（styles/st-import.css）。
 *  1.3.5：退出只有顶上的「返回」和 Esc，不另放「取消」「再导入一个」。 */
export function ImportPage({ onDone }: { onDone: () => void }) {
  const [stage, setStage] = useState<Stage>({ kind: "choose" });
  const [pickError, setPickError] = useState<string | null>(null);
  const back = () => setStage({ kind: "choose" });

  const pick = async (what: "zotero" | "file") => {
    setPickError(null);
    try {
      if (what === "zotero") {
        const dir = await api.pickFolder("选择 Zotero 数据目录（副本）");
        if (dir) setStage({ kind: "zotero", dir, baseDir: null });
      } else {
        const path = await api.pickFile("选择 BibTeX、RIS 或 CSL JSON 文件");
        if (path) setStage({ kind: "file", path });
      }
    } catch (e) {
      setPickError(String(e));
    }
  };

  return (
    <div className="st imp" onKeyDown={(e) => e.key === "Escape" && !composing(e.nativeEvent) && stage.kind !== "choose" && back()}>
      {stage.kind !== "choose" && (
        <div className="imp-head">
          <p className="set-h3">{stage.kind === "report" ? "导入报告" : stage.kind === "zotero" ? "从 Zotero 库导入" : "从文献文件导入"}</p>
          <button onClick={back} className="pith-link imp-back" title="返回">
            <ArrowLeft size={14} />
            返回
          </button>
        </div>
      )}
      {stage.kind === "choose" && <Choose onPick={pick} error={pickError} onOpenRun={(run) => setStage({ kind: "report", run, fresh: false })} />}
      {stage.kind === "zotero" && (
        <ZoteroStep
          dir={stage.dir}
          baseDir={stage.baseDir}
          onBaseDir={(baseDir) => setStage({ ...stage, baseDir })}
          onDone={(run) => setStage({ kind: "report", run, fresh: true })}
        />
      )}
      {stage.kind === "file" && <FileStep path={stage.path} onDone={(run) => setStage({ kind: "report", run, fresh: true })} />}
      {stage.kind === "report" && <RunReport run={stage.run} fresh={stage.fresh} onLibrary={onDone} />}
    </div>
  );
}

function Choose({ onPick, error, onOpenRun }: { onPick: (w: "zotero" | "file") => void; error: string | null; onOpenRun: (r: RunDetail) => void }) {
  const runs = useQuery({ queryKey: ["importRuns"], queryFn: api.importRunsList });
  const open = useMutation({ mutationFn: (id: number) => api.importRunsGet(id), onSuccess: onOpenRun });
  return (
    <>
      <div className="st-cards">
        <SourceCard
          title="Zotero 库"
          desc="数据目录 · 副本"
          button="选择文件夹…"
          onClick={() => onPick("zotero")}
        />
        <SourceCard
          title="文献文件"
          desc="BibTeX · RIS · CSL JSON"
          button="选择文件…"
          onClick={() => onPick("file")}
        />
      </div>
      {error && <p className="st-err selectable">{error}</p>}

      {runs.data && runs.data.length > 0 && (
        <>
          <p className="set-h3">导入记录</p>
          <ScrollList label="导入记录">
            {runs.data.map((r) => (
              <div key={r.id} className="st-item" title={r.sourcePath ?? ""}>
                <span>
                  <b className="num">{localMinute(r.startedAt, true)}</b>
                  <span className="st-sub">
                    {[sourceLabel(r.source), baseName(r.sourcePath), summaryText(r)].filter(Boolean).join(" · ")}
                  </span>
                </span>
                <span className="st-act">
                  <button onClick={() => open.mutate(r.id)} className="pith-link">
                    看报告
                  </button>
                </span>
              </div>
            ))}
          </ScrollList>
        </>
      )}
    </>
  );
}

function baseName(p: string | null) {
  return p ? (p.split("/").filter(Boolean).pop() ?? p) : "";
}

function summaryText(r: RunSummary) {
  const s = r.stats;
  const parts = [`${s.items} 条文献`];
  if (s.attachments) parts.push(`${s.attachments} 个附件`);
  if (s.notes) parts.push(`${s.notes} 条笔记`);
  if (s.skipped) parts.push(`跳过 ${s.skipped}`);
  return parts.join(" · ");
}

function attachmentSub(s: RunSummary["stats"]) {
  const parts = [];
  if (s.attachments > 0) parts.push(`复制 ${s.filesCopied} 个文件 · ${formatSize(s.bytesCopied)}`);
  if (s.skippedAttachments > 0) parts.push(`跳过 ${s.skippedAttachments}`);
  return parts.length ? parts.join(" · ") : undefined;
}

function SourceCard({ title, desc, button, onClick }: { title: string; desc: string; button: string; onClick: () => void }) {
  return (
    <div className="st-card">
      <h4>{title}</h4>
      <p>{desc}</p>
      <button onClick={onClick} className="pith-button pith-button--s pith-sweep">
        {button}
      </button>
    </div>
  );
}

function useImportDone(onDone: (r: RunDetail) => void) {
  const qc = useQueryClient();
  const metadata = useMetadata();
  return (r: RunDetail) => {
    for (const k of [...AFTER_CHANGE, "importRuns", "palette-items"]) qc.invalidateQueries({ queryKey: [k] });
    onDone(r);
    // 联网补全：第一次先问；已打开自动补全的，后端已经排进队列
    void metadata.afterImport(r.id);
  };
}

function Busy({ text }: { text: string }) {
  return (
    <p className="imp-busy">
      <LoaderCircle size={15} className="st-spin" />
      {text}
    </p>
  );
}

/** 一个大数字：上面小字的名，下面一行小字的说明 */
function Stat({ label, value, sub }: { label: string; value: React.ReactNode; sub?: React.ReactNode }) {
  return (
    <div className="imp-stat">
      <span>{label}</span>
      <b className="num">{value}</b>
      {sub && <small>{sub}</small>}
    </div>
  );
}

/** 出错是一行梅红的小字（.st-err）；提醒、说明是淡底的一块，提醒带三角 */
function Notice({ tone, children }: { tone: "warn" | "error" | "info"; children: React.ReactNode }) {
  if (tone === "error") return <div className="st-err imp-err selectable">{children}</div>;
  return (
    <div className={`imp-note ${tone === "warn" ? "is-warn" : ""}`}>
      {tone === "warn" && <TriangleAlert size={15} />}
      <div>{children}</div>
    </div>
  );
}

function Actions({ onRun, disabled, running }: { onRun: () => void; disabled?: boolean; running: boolean }) {
  return (
    <div className="st-bar imp-acts">
      <button onClick={onRun} disabled={disabled || running} className="pith-button pith-sweep">
        开始导入
      </button>
      {running && <Busy text="导入中" />}
    </div>
  );
}

function ZoteroStep({ dir, baseDir, onBaseDir, onDone }: { dir: string; baseDir: string | null; onBaseDir: (b: string) => void; onDone: (r: RunDetail) => void }) {
  const preview = useQuery({ queryKey: ["zoteroPreview", dir, baseDir], queryFn: () => api.importZoteroPreview(dir, baseDir), staleTime: 0, gcTime: 0 });
  const done = useImportDone(onDone);
  const run = useMutation({ mutationFn: () => api.importZoteroRun(dir, baseDir), onSuccess: done });
  const pickBase = async () => {
    const b = await api.pickFolder("选择 Zotero 的「链接附件根目录」");
    if (b) onBaseDir(b);
  };
  return (
    <>
      <div className="st-rows">
        <div className="st-row">
          <span className="st-k">Zotero 数据目录</span>
          <span className="st-v">
            <span className="st-path selectable">{dir}</span>
            {preview.data && (
              <small>
                Zotero {preview.data.clientVersion ?? "?"} · 数据库 {preview.data.userdataVersion ?? "?"}
              </small>
            )}
          </span>
          <span />
        </div>
      </div>
      {preview.isPending && <Busy text="读取中" />}
      {preview.error && <Notice tone="error">{String(preview.error)}</Notice>}
      {preview.data && <ZoteroSummary p={preview.data} baseDir={baseDir} onPickBase={pickBase} />}
      {run.error && <Notice tone="error">{String(run.error)}</Notice>}
      <Actions onRun={() => run.mutate()} disabled={!preview.data || !!preview.data.blocked} running={run.isPending} />
    </>
  );
}

function ZoteroSummary({ p, baseDir, onPickBase }: { p: ZoteroPreview; baseDir: string | null; onPickBase: () => void }) {
  return (
    <>
      <div className="imp-stats">
        <Stat label="文献条目" value={p.items} sub={p.groupLibraries > 0 ? `群组库 ${p.groupLibraries}` : undefined} />
        <Stat label="附件" value={p.attachments} sub={`${p.files} 个文件 · ${formatSize(p.bytes)}`} />
        <Stat label="笔记" value={p.notes} sub={p.annotations > 0 ? `标注 ${p.annotations}` : undefined} />
        <Stat label="集合 / 标签" value={`${p.collections} / ${p.tags}`} sub={p.trashItems + p.trashCollections > 0 ? `回收站 ${p.trashItems} · ${p.trashCollections}` : undefined} />
      </div>
      {p.blocked && <Notice tone="error">{p.blocked}</Notice>}
      {p.zoteroRunning && <Notice tone="warn">Zotero 未关闭</Notice>}
      {p.baseRelative > 0 && (
        <Notice tone="info">
          相对路径 {p.baseRelative} 个
          <div className="st-bar">
            <button onClick={onPickBase} className="pith-button pith-button--quiet pith-button--s">
              链接附件根目录…
            </button>
            {baseDir && <span className="st-path selectable">{baseDir}</span>}
          </div>
        </Notice>
      )}
      {p.missingFiles.length > 0 && (
        <Issues title={`${p.missingFiles.length} 个附件缺文件`} issues={p.missingFiles} />
      )}
      {p.warnings.length > 0 && <Messages title="提示" items={p.warnings} />}
    </>
  );
}

function FileStep({ path, onDone }: { path: string; onDone: (r: RunDetail) => void }) {
  const [skipDuplicates, setSkip] = useState(true);
  const [intoCollection, setInto] = useState(true);
  const preview = useQuery({ queryKey: ["filePreview", path], queryFn: () => api.importFilePreview(path), staleTime: 0, gcTime: 0 });
  const done = useImportDone(onDone);
  const run = useMutation({ mutationFn: () => api.importFileRun(path, skipDuplicates, intoCollection), onSuccess: done });
  const p = preview.data;
  return (
    <>
      <div className="st-rows">
        <div className="st-row">
          <span className="st-k">文件</span>
          <span className="st-v">
            <span className="st-path selectable">{path}</span>
            {p && <small>{sourceLabel(p.format)}</small>}
          </span>
          <span />
        </div>
      </div>
      {preview.isPending && <Busy text="读取中" />}
      {preview.error && <Notice tone="error">{String(preview.error)}</Notice>}
      {p && (
        <>
          <FileSummary p={p} />
          <div className="imp-opts">
            {p.duplicates.length > 0 && (
              <label className="imp-opt">
                <input type="checkbox" className="pith-check" checked={skipDuplicates} onChange={(e) => setSkip(e.target.checked)} />
                跳过重复 {p.duplicates.length} 条
              </label>
            )}
            <label className="imp-opt">
              <input type="checkbox" className="pith-check" checked={intoCollection} onChange={(e) => setInto(e.target.checked)} />
              新集合「导入：{p.fileName}」
            </label>
          </div>
        </>
      )}
      {run.error && <Notice tone="error">{String(run.error)}</Notice>}
      <Actions onRun={() => run.mutate()} disabled={!p} running={run.isPending} />
    </>
  );
}

function FileSummary({ p }: { p: FilePreview }) {
  return (
    <>
      <div className="imp-stats">
        <Stat label="文献记录" value={p.records} sub={p.notes > 0 ? `笔记 ${p.notes}` : undefined} />
        <Stat label="可能重复" value={p.duplicates.length} />
        <Stat label="类型" value={p.byType.length} sub={p.byType.slice(0, 3).map((t) => `${itemTypeLabel(t.itemType)} ${t.count}`).join("、")} />
      </div>
      {p.samples.length > 0 && <Messages title="前几条" items={p.samples} muted />}
      {p.duplicates.length > 0 && <Messages title="可能重复" items={p.duplicates.map((d) => `第 ${d.index} 条「${d.title ?? "—"}」：${d.reason}`)} />}
      {p.warnings.length > 0 && <Messages title="提示" items={p.warnings} />}
    </>
  );
}

function Messages({ title, items, muted }: { title: string; items: string[]; muted?: boolean }) {
  return (
    <div className="imp-group">
      <p className="set-h3">{title}</p>
      <ul className={`imp-msgs selectable ${muted ? "is-muted" : ""}`}>
        {items.map((m, i) => (
          <li key={i}>{m}</li>
        ))}
      </ul>
    </div>
  );
}

function Issues({ title, issues }: { title: string; issues: FileIssue[] }) {
  return (
    <div className="imp-group">
      <p className="set-h3">{title}</p>
      <ul className="imp-msgs imp-issues selectable">
        {issues.map((i, n) => (
          <li key={n}>
            <b>{i.title || i.key || "—"}</b>
            {i.inTrash && <span className="st-tag">回收站</span>}
            <span className="st-sub">
              {i.parentTitle && `${i.parentTitle} · `}
              {i.reason}
            </span>
          </li>
        ))}
      </ul>
    </div>
  );
}

function RunReport({ run, fresh, onLibrary }: { run: RunDetail; fresh: boolean; onLibrary: () => void }) {
  const s = run.stats;
  const r = run.report;
  return (
    <>
      {fresh && (
        <div className="st-done">
          <h4>导入完成</h4>
        </div>
      )}
      <div className="st-rows">
        <div className="st-row">
          <span className="st-k">来源</span>
          <span className="st-v">
            {sourceLabel(run.source)}
            <small className="num">{localMinute(run.startedAt, true)}</small>
          </span>
          <span />
        </div>
        <div className="st-row">
          <span className="st-k">位置</span>
          <span className="st-v">
            <span className="st-path selectable">{run.sourcePath}</span>
          </span>
          <span />
        </div>
      </div>
      <div className="imp-stats">
        <Stat label="文献条目" value={s.items} sub={s.skipped > 0 ? `跳过 ${s.skipped}` : undefined} />
        <Stat label="附件" value={s.attachments} sub={attachmentSub(s)} />
        <Stat label="笔记" value={s.notes} sub={s.annotations > 0 ? `标注 ${s.annotations}` : undefined} />
        <Stat label="集合 / 新标签" value={`${s.collections} / ${s.newTags}`} sub={s.trash > 0 ? `回收站 ${s.trash}` : undefined} />
      </div>
      {s.filesReused > 0 && <p className="imp-hint">去重 {s.filesReused} 个文件</p>}
      <Checks title="写入核对" checks={r.checks} />
      <Checks title="读取核对" checks={r.sourceChecks} />
      {r.missingFiles.length > 0 && <Issues title={`${r.missingFiles.length} 个附件缺文件`} issues={r.missingFiles} />}
      {r.fileWarnings.length > 0 && <Issues title="文件提示" issues={r.fileWarnings} />}
      {r.notMigrated.length > 0 && <Messages title="未迁移" items={r.notMigrated.map((n) => `${n.label}：${n.count}`)} muted />}
      {r.skipped.length > 0 && <Messages title="跳过" items={r.skipped} />}
      {r.warnings.length > 0 && <Messages title="提示" items={r.warnings} />}
      {run.backupFile && (
        <p className="imp-foot">
          备份：<span className="st-path selectable">{run.backupFile}</span>
        </p>
      )}
      <div className="st-bar imp-acts">
        <button onClick={onLibrary} className="pith-button pith-sweep">
          查看文献
        </button>
      </div>
    </>
  );
}
