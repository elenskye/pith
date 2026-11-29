import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowLeft, LoaderCircle, TriangleAlert } from "lucide-react";
import { Checks } from "@/shared/ui";
import { api, type FileIssue, type FilePreview, type RunDetail, type RunSummary, type ZoteroPreview } from "@/shared/ipc";
import { formatSize, formatTime, itemTypeLabel, sourceLabel } from "@/library/labels";
import { useMetadata } from "@/metadata/MetadataProvider";
import "@/styles/st-import.css";

type Stage =
  | { kind: "choose" }
  | { kind: "zotero"; dir: string; baseDir: string | null }
  | { kind: "file"; path: string }
  | { kind: "report"; run: RunDetail; fresh: boolean };

/** 导入：选来源 → 预览（不写库）→ 导入（先自动备份，一个事务写完并核对）→ 报告。
 *  1.2.0 第 6 期照 R1 重画：入口是两张卡，预览和报告是 .st-rows 的几行加几个大数字，导入记录是 .st-list（styles/st-import.css）。 */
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
    <div className="st imp">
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
          onCancel={back}
          onDone={(run) => setStage({ kind: "report", run, fresh: true })}
        />
      )}
      {stage.kind === "file" && <FileStep path={stage.path} onCancel={back} onDone={(run) => setStage({ kind: "report", run, fresh: true })} />}
      {stage.kind === "report" && <RunReport run={stage.run} fresh={stage.fresh} onLibrary={onDone} onAgain={back} />}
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
          desc="选择 Zotero 数据目录的副本（含 zotero.sqlite 与 storage）。条目、集合、标签、附件、笔记、标注和回收站原样导入，不改动副本。"
          button="选择文件夹…"
          onClick={() => onPick("zotero")}
        />
        <SourceCard
          title="文献文件"
          desc="BibTeX（.bib）、RIS（.ris）、CSL JSON（.json），来自其他文献软件、数据库或期刊网站的导出。"
          button="选择文件…"
          onClick={() => onPick("file")}
        />
      </div>
      {error && <p className="st-err selectable">{error}</p>}
      <p className="st-note">导入前会自动备份数据库；导入在一个事务里完成，写完逐类核对，不一致就整批撤销。</p>

      <p className="set-h3">导入记录</p>
      {runs.data && runs.data.length === 0 ? (
        <p className="st-empty">还没有导入过。</p>
      ) : (
        <div className="st-list">
          {runs.data?.map((r) => (
            <div key={r.id} className="st-item" title={r.sourcePath ?? ""}>
              <span>
                <b className="num">{formatTime(r.startedAt)}</b>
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
        </div>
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
    for (const k of ["overview", "items", "collections", "importRuns", "backups", "item", "attachment", "note"]) qc.invalidateQueries({ queryKey: [k] });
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

function Actions({ onCancel, onRun, disabled, running }: { onCancel: () => void; onRun: () => void; disabled?: boolean; running: boolean }) {
  return (
    <div className="st-bar imp-acts">
      <button onClick={onRun} disabled={disabled || running} className="pith-button pith-sweep">
        开始导入
      </button>
      <button onClick={onCancel} disabled={running} className="pith-button pith-button--quiet">
        取消
      </button>
      {running && <Busy text="正在导入：先备份数据库，再复制附件、写入并核对…" />}
    </div>
  );
}

function ZoteroStep({ dir, baseDir, onBaseDir, onCancel, onDone }: { dir: string; baseDir: string | null; onBaseDir: (b: string) => void; onCancel: () => void; onDone: (r: RunDetail) => void }) {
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
                Zotero {preview.data.clientVersion ?? "版本未知"} · 数据库版本 {preview.data.userdataVersion ?? "?"}
              </small>
            )}
          </span>
          <span />
        </div>
      </div>
      {preview.isPending && <Busy text="正在读取（只读，不改动副本）…" />}
      {preview.error && <Notice tone="error">{String(preview.error)}</Notice>}
      {preview.data && <ZoteroSummary p={preview.data} baseDir={baseDir} onPickBase={pickBase} />}
      {run.error && <Notice tone="error">导入没有完成，库里没有任何改动：{String(run.error)}</Notice>}
      <Actions onCancel={onCancel} onRun={() => run.mutate()} disabled={!preview.data || !!preview.data.blocked} running={run.isPending} />
    </>
  );
}

function ZoteroSummary({ p, baseDir, onPickBase }: { p: ZoteroPreview; baseDir: string | null; onPickBase: () => void }) {
  return (
    <>
      <div className="imp-stats">
        <Stat label="文献条目" value={p.items} sub={p.groupLibraries > 0 ? `含 ${p.groupLibraries} 个群组库` : undefined} />
        <Stat label="附件" value={p.attachments} sub={`${p.files} 个文件 · ${formatSize(p.bytes)}`} />
        <Stat label="笔记" value={p.notes} sub={p.annotations > 0 ? `标注 ${p.annotations}` : undefined} />
        <Stat label="集合 / 标签" value={`${p.collections} / ${p.tags}`} sub={p.trashItems + p.trashCollections > 0 ? `回收站 ${p.trashItems} 条、${p.trashCollections} 个集合` : undefined} />
      </div>
      {p.blocked && <Notice tone="error">{p.blocked}</Notice>}
      {p.zoteroRunning && <Notice tone="warn">这个目录旁边有 Zotero 正在使用的临时文件。请先关闭 Zotero，或按指南复制一份数据目录再导入，否则可能读到不完整的数据。</Notice>}
      {p.baseRelative > 0 && (
        <Notice tone="info">
          有 {p.baseRelative} 个链接附件使用相对路径，需要 Zotero 首选项里的「链接附件根目录」才能找到文件。
          <div className="st-bar">
            <button onClick={onPickBase} className="pith-button pith-button--quiet pith-button--s">
              选择根目录…
            </button>
            {baseDir && <span className="st-path selectable">{baseDir}</span>}
          </div>
        </Notice>
      )}
      {p.missingFiles.length > 0 && (
        <Issues
          title={`${p.missingFiles.length} 个附件找不到文件（条目照常导入，标记为「文件缺失」）`}
          issues={p.missingFiles}
          hint="只在 Zotero 云端的文件：卸载 Zotero 之前，先在 Zotero 里下载它们，再重新导入。"
        />
      )}
      {p.warnings.length > 0 && <Messages title="提示" items={p.warnings} />}
    </>
  );
}

function FileStep({ path, onCancel, onDone }: { path: string; onCancel: () => void; onDone: (r: RunDetail) => void }) {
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
            {p && <small>{sourceLabel(p.format)} 格式</small>}
          </span>
          <span />
        </div>
      </div>
      {preview.isPending && <Busy text="正在读取…" />}
      {preview.error && <Notice tone="error">{String(preview.error)}</Notice>}
      {p && (
        <>
          <FileSummary p={p} />
          <div className="imp-opts">
            {p.duplicates.length > 0 && (
              <label className="imp-opt">
                <input type="checkbox" className="pith-check" checked={skipDuplicates} onChange={(e) => setSkip(e.target.checked)} />
                跳过可能重复的 {p.duplicates.length} 条
              </label>
            )}
            <label className="imp-opt">
              <input type="checkbox" className="pith-check" checked={intoCollection} onChange={(e) => setInto(e.target.checked)} />
              放进新集合「导入：{p.fileName}」
            </label>
          </div>
        </>
      )}
      {run.error && <Notice tone="error">导入没有完成，库里没有任何改动：{String(run.error)}</Notice>}
      <Actions onCancel={onCancel} onRun={() => run.mutate()} disabled={!p} running={run.isPending} />
    </>
  );
}

function FileSummary({ p }: { p: FilePreview }) {
  return (
    <>
      <div className="imp-stats">
        <Stat label="文献记录" value={p.records} sub={p.notes > 0 ? `带 ${p.notes} 条笔记` : undefined} />
        <Stat label="可能重复" value={p.duplicates.length} sub="DOI 或标题 + 年份相同" />
        <Stat label="类型" value={p.byType.length} sub={p.byType.slice(0, 3).map((t) => `${itemTypeLabel(t.itemType)} ${t.count}`).join("、")} />
      </div>
      {p.samples.length > 0 && <Messages title="前几条" items={p.samples} muted />}
      {p.duplicates.length > 0 && <Messages title="可能重复" items={p.duplicates.map((d) => `第 ${d.index} 条「${d.title ?? "（无标题）"}」：${d.reason}`)} />}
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

function Issues({ title, issues, hint }: { title: string; issues: FileIssue[]; hint?: string }) {
  return (
    <div className="imp-group">
      <p className="set-h3">{title}</p>
      <ul className="imp-msgs imp-issues selectable">
        {issues.map((i, n) => (
          <li key={n}>
            <b>{i.title || i.key || "（无标题附件）"}</b>
            {i.inTrash && <span className="st-tag">回收站</span>}
            <span className="st-sub">
              {i.parentTitle && `${i.parentTitle} · `}
              {i.reason}
            </span>
          </li>
        ))}
      </ul>
      {hint && <p className="imp-hint">{hint}</p>}
    </div>
  );
}

function RunReport({ run, fresh, onLibrary, onAgain }: { run: RunDetail; fresh: boolean; onLibrary: () => void; onAgain: () => void }) {
  const s = run.stats;
  const r = run.report;
  return (
    <>
      {fresh && (
        <div className="st-done">
          <h4>导入完成</h4>
          <p>下面是这次导入的明细和核对结果。</p>
        </div>
      )}
      <div className="st-rows">
        <div className="st-row">
          <span className="st-k">来源</span>
          <span className="st-v">
            {sourceLabel(run.source)}
            <small className="num">{formatTime(run.startedAt)}</small>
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
        <Stat label="附件" value={s.attachments} sub={s.attachments > 0 ? `复制 ${s.filesCopied} 个文件 · ${formatSize(s.bytesCopied)}` : undefined} />
        <Stat label="笔记" value={s.notes} sub={s.annotations > 0 ? `标注 ${s.annotations}` : undefined} />
        <Stat label="集合 / 新标签" value={`${s.collections} / ${s.newTags}`} sub={s.trash > 0 ? `回收站 ${s.trash}` : undefined} />
      </div>
      {s.filesReused > 0 && <p className="imp-hint">{s.filesReused} 个文件与已有的内容相同，只存了一份。</p>}
      <Checks title="写入核对（来源 ↔ 库）" checks={r.checks} />
      <Checks title="读取核对（Zotero 数据库 ↔ 读出的数据）" checks={r.sourceChecks} />
      {r.missingFiles.length > 0 && <Issues title={`${r.missingFiles.length} 个附件文件缺失`} issues={r.missingFiles} hint="条目照常导入，在列表里标记为「文件缺失」。" />}
      {r.fileWarnings.length > 0 && <Issues title="文件提示" issues={r.fileWarnings} />}
      {r.notMigrated.length > 0 && <Messages title="按设计没有迁移" items={r.notMigrated.map((n) => `${n.label}：${n.count}`)} muted />}
      {r.skipped.length > 0 && <Messages title="跳过" items={r.skipped} />}
      {r.warnings.length > 0 && <Messages title="提示" items={r.warnings} />}
      {run.backupFile && (
        <p className="imp-foot">
          导入前的备份：<span className="st-path selectable">{run.backupFile}</span>（在「设置 › 数据」的备份列表里）
        </p>
      )}
      <div className="st-bar imp-acts">
        <button onClick={onLibrary} className="pith-button pith-sweep">
          查看文献
        </button>
        <button onClick={onAgain} className="pith-button pith-button--quiet">
          {fresh ? "再导入一个" : "返回"}
        </button>
      </div>
    </>
  );
}
