import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { LoaderCircle } from "lucide-react";
import { api, type BackupInfo, type RestoreReport } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { backupLabel, formatSize } from "@/library/labels";
import { MetadataSettingsSection } from "@/metadata/MetadataSettings";
import { ExportSection, RestoreResult } from "@/settings/Transfer";
import { WordSettingsSection } from "@/settings/WordSettings";
import { CiteStylesSection, ZoteroConvertSection } from "@/settings/CiteSettings";
import { AgentSettingsSection } from "@/settings/AgentSettings";
import { ResearchSettingsSection } from "@/settings/ResearchSettings";
import { ConceptSettingsSection } from "@/settings/ConceptSettings";

/** 原来的八页（decisions/0023）。1.0.2 起设置照 R1 分七页（SettingsScreen），这几页是其中的内容块 */
export type SettingsSection = "general" | "backup" | "library" | "word" | "format" | "research" | "concept";

/** onRestored：库被整个换掉（恢复）之后，让外框回到初始状态 */
export function SettingsPage({ section, onKeys, onRestored }: { section: SettingsSection; onKeys: () => void; onRestored: () => void }) {
  const qc = useQueryClient();
  const { confirm, notify } = useUi();
  const info = useQuery({ queryKey: ["appInfo"], queryFn: api.appInfo });
  const backups = useQuery({ queryKey: ["backups"], queryFn: api.backupsList });
  const backupNow = useMutation({ mutationFn: api.backupsCreate, onSuccess: () => qc.invalidateQueries({ queryKey: ["backups"] }) });
  const reveal = useMutation({ mutationFn: api.revealDataDir });
  const rebuild = useMutation({ mutationFn: api.searchRebuild });
  const [restoring, setRestoring] = useState<string | null>(null);
  const [restored, setRestored] = useState<{ b: BackupInfo; r: RestoreReport } | null>(null);
  const i = info.data;

  // 库换掉了：全部数据重新读，外框回到「全部文献」
  const afterRestore = () => {
    qc.invalidateQueries();
    onRestored();
  };

  const restore = async (b: BackupInfo) => {
    const ok = await confirm({
      title: "恢复到这份备份？",
      message: (
        <>
          <p className="mb-1.5 font-medium text-foreground">
            {b.createdAt}（{backupLabel(b.label)}）
          </p>
          现在的整个库会换成这份备份，这之后做的修改都会不见。替换前会自动备份一份「恢复前」，需要时可以再恢复回来。附件文件不受影响。
        </>
      ),
      confirm: "恢复",
      danger: true,
    });
    if (!ok) return;
    setRestoring(b.fileName);
    try {
      const r = await api.backupsRestore(b.fileName);
      setRestored({ b, r });
      afterRestore();
    } catch (e) {
      notify(String(e), "error");
    } finally {
      setRestoring(null);
    }
  };

  return (
    <div className="st">
      {section === "general" && (
        <>
          <div className="st-rows">
            <div className="st-row">
              <span className="st-k">数据目录</span>
              <span className="st-v">
                <span className="st-path selectable">{i?.dataDir}</span>
              </span>
              <span className="st-act">
                <button className="pith-link" onClick={() => reveal.mutate()}>
                  在访达里显示
                </button>
              </span>
            </div>
            <div className="st-row">
              <span className="st-k">数据库</span>
              <span className="st-v">{i ? (i.schemaVersion === null ? "没打开" : `第 ${i.schemaVersion} 版`) : ""}</span>
              <span className="st-act">{i && `这个 App 认到第 ${i.latestSchema} 版`}</span>
            </div>
            <div className="st-row">
              <span className="st-k">App</span>
              <span className="st-v">
                {i?.appVersion}
                {i?.isDev && <span className="st-tag">开发版：数据和正式版分开放</span>}
              </span>
              <span />
            </div>
            <div className="st-row">
              <span className="st-k">搜索索引</span>
              <span className="st-v">
                文献库的搜索靠它
                <small>由文献库自动生成，打开时会看要不要重建。搜索结果不对时可以手动重建，不动文献数据。{rebuild.data !== undefined && `已重建：${rebuild.data} 条。`}</small>
              </span>
              <span className="st-act">
                <button className="pith-link" onClick={() => rebuild.mutate()} disabled={rebuild.isPending}>
                  {rebuild.isPending ? "在重建…" : "重建"}
                </button>
              </span>
            </div>
          </div>
          {reveal.error && <p className="st-err">{String(reveal.error)}</p>}
          {rebuild.error && <p className="st-err">{String(rebuild.error)}</p>}
        </>
      )}

      {section === "backup" && (
        <>
          <p className="set-h3">备份</p>
          <p className="st-note">每天第一次打开时自动备份（留最近 30 份，另外每月留一份）；升级数据库、导入、永久删除、恢复之前也会先备份。备份只有数据库，附件文件共用：还有备份用到的文件不会删，恢复哪一份附件都在。</p>
          <div className="st-bar">
            <button className="pith-button pith-button--s pith-sweep" onClick={() => backupNow.mutate()} disabled={backupNow.isPending}>
              {backupNow.isPending ? "在备份…" : "现在备份一份"}
            </button>
          </div>
          {backupNow.error && <p className="st-err">{String(backupNow.error)}</p>}
          {restored && <RestoreResult r={restored.r} title={`恢复到了 ${restored.b.createdAt} 的备份（${backupLabel(restored.b.label)}）`} onClose={() => setRestored(null)} />}
          {backups.data && backups.data.length === 0 ? (
            <p className="st-empty">还没有备份。</p>
          ) : (
            <div className="st-list">
              {backups.data?.map((b) => (
                <div key={b.fileName} className="st-item" title={b.fileName}>
                  <span>
                    <b className="num">{b.createdAt}</b>
                    <span className="st-sub">
                      {backupLabel(b.label)} · {formatSize(b.size)}
                    </span>
                  </span>
                  <span className="st-act">
                    {restoring === b.fileName ? (
                      <LoaderCircle size={14} className="st-spin" />
                    ) : (
                      <button className="pith-link" onClick={() => restore(b)} disabled={restoring !== null}>
                        恢复到这一份
                      </button>
                    )}
                  </span>
                </div>
              ))}
            </div>
          )}

          <ExportSection exportsDir={i ? `${i.dataDir}/exports` : undefined} onRestored={afterRestore} />
        </>
      )}

      {section === "library" && <MetadataSettingsSection />}

      {section === "word" && (
        <>
          <WordSettingsSection />
          <CiteStylesSection />
          <ZoteroConvertSection />
        </>
      )}

      {section === "format" && <AgentSettingsSection onKeys={onKeys} />}
      {section === "research" && <ResearchSettingsSection onKeys={onKeys} />}
      {section === "concept" && <ConceptSettingsSection onKeys={onKeys} />}
    </div>
  );
}
