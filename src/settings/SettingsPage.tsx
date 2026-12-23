import { useEffect, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { FileText, LoaderCircle, MessageSquare, Sparkles } from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import { api, type BackupInfo, type RestoreReport } from "@/shared/ipc";
import { flushAll } from "@/app/flush";
import { switchStudio } from "@/note/useFill";
import { useUi } from "@/shared/ui";
import { Switch } from "@/shared/controls";
import { backupLabel, formatSize } from "@/library/labels";
import { localMinute } from "@/shared/format";
import { ExportSection, RestoreResult } from "@/settings/Transfer";
import { WordSettingsSection } from "@/settings/WordSettings";
import { CiteStylesSection, ZoteroConvertSection } from "@/settings/CiteSettings";
import { ScrollList } from "@/shared/ScrollList";

/** 原来的八页。1.0.2 起设置照 R1 分七页（SettingsScreen），这几页是其中的内容块 */
type SettingsSection = "general" | "backup" | "word";

/** onRestored：库被整个换掉（恢复）之后，让外框回到初始状态 */
export function SettingsPage({ section, onRestored }: { section: SettingsSection; onRestored: () => void }) {
  const qc = useQueryClient();
  const { confirm, notify } = useUi();
  const info = useQuery({ queryKey: ["appInfo"], queryFn: api.appInfo });
  const backups = useQuery({ queryKey: ["backups"], queryFn: api.backupsList });
  const backupNow = useMutation({ mutationFn: api.backupsCreate, onSuccess: () => qc.invalidateQueries({ queryKey: ["backups"] }) });
  const reveal = useMutation({ mutationFn: api.revealDataDir });
  const revealStudio = useMutation({ mutationFn: api.studioReveal });
  const held = useRef(false);
  const moveStudio = useMutation({
    mutationFn: async () => {
      const dir = await api.pickFolder("Studio", info.data?.studioDir);
      if (!dir) return;
      // 有没存上的先拦一次，再换一次就放行，和退出一样
      held.current = !(await flushAll()) && !held.current;
      if (held.current) throw "有内容没存上。";
      await switchStudio(qc, dir);
    },
    onSuccess: () => Promise.all([
      qc.invalidateQueries({ queryKey: ["appInfo"] }),
      qc.invalidateQueries({ queryKey: ["notesLog"] }),
    ]),
  });
  const autostart = useQuery({ queryKey: ["autostartStatus"], queryFn: api.autostartStatus });
  const setAutostart = useMutation({
    mutationFn: api.autostartSet,
    onSuccess: async (on) => {
      await qc.cancelQueries({ queryKey: ["autostartStatus"] });
      qc.setQueryData(["autostartStatus"], on);
    },
    onError: (e) => notify(String(e), "error"),
  });
  const [restoring, setRestoring] = useState<string | null>(null);
  const [restored, setRestored] = useState<{ b: BackupInfo; r: RestoreReport } | null>(null);
  const i = info.data;

  // 库换掉了：全部数据重新读，外框回到「全部文献」
  const afterRestore = () => {
    qc.invalidateQueries();
    onRestored();
  };

  const restore = async (b: BackupInfo) => {
    // 替换前自动备份一份「恢复前」（Rust 做），所以只写是哪一份
    const ok = await confirm({ title: `恢复到 ${b.createdAt}？`, confirm: "恢复", danger: true });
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
                  访达
                </button>
              </span>
            </div>
            <div className="st-row">
              <span className="st-k">Studio</span>
              <span className="st-v">
                <span className="st-path selectable">{i?.studioDir}</span>
              </span>
              <span className="st-act">
                <button className="pith-link" onClick={() => revealStudio.mutate()}>
                  访达
                </button>
                <button className="pith-link" onClick={() => moveStudio.mutate()} disabled={moveStudio.isPending}>
                  换
                </button>
              </span>
            </div>
            <div className="st-row">
              <span className="st-k">数据库</span>
              <span className="st-v num">{i ? (i.schemaVersion === null ? "没打开" : `${i.schemaVersion} / ${i.latestSchema}`) : ""}</span>
              <span />
            </div>
            <div className="st-row">
              <span className="st-k">App</span>
              <span className="st-v">
                {i?.appVersion}
                {i?.isDev && <span className="st-tag">开发版</span>}
              </span>
              <span />
            </div>
            <div className="st-row">
              <span className="st-k">开机自启</span>
              <span className="st-v">
                <Switch on={autostart.data ?? false} onChange={(on) => setAutostart.mutate(on)} disabled={autostart.data === undefined || setAutostart.isPending} />
              </span>
              <span />
            </div>
          </div>
          {reveal.error && <p className="st-err">{String(reveal.error)}</p>}
          {(revealStudio.error ?? moveStudio.error) && <p className="st-err">{String(revealStudio.error ?? moveStudio.error)}</p>}
        </>
      )}

      {section === "backup" && (
        <>
          <div className="set-head is-h3">
            <p className="set-h3">备份</p>
            <button className="pith-button pith-button--s pith-sweep" onClick={() => backupNow.mutate()} disabled={backupNow.isPending}>
              {backupNow.isPending ? "在备份" : "现在备份"}
            </button>
          </div>
          {backupNow.error && <p className="st-err">{String(backupNow.error)}</p>}
          {restored && <RestoreResult r={restored.r} title={`恢复到了 ${restored.b.createdAt} 的备份（${backupLabel(restored.b.label)}）`} onClose={() => setRestored(null)} />}
          {backups.data && backups.data.length > 0 && (
            <ScrollList label="备份">
              {backups.data.map((b) => (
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
                        恢复
                      </button>
                    )}
                  </span>
                </div>
              ))}
            </ScrollList>
          )}

          <ExportSection exportsDir={i ? `${i.dataDir}/exports` : undefined} onRestored={afterRestore} />
        </>
      )}

      {section === "word" && (
        <>
          <WordSettingsSection />
          <CiteStylesSection />
          <ZoteroConvertSection />
        </>
      )}
    </div>
  );
}

export function NotesLogSection() {
  const qc = useQueryClient();
  useEffect(() => {
    const off = listen("studio-changed", () => void qc.invalidateQueries({ queryKey: ["notesLog"] }));
    return () => { void off.then((unlisten) => unlisten()).catch(() => {}); };
  }, [qc]);
  const { notify } = useUi();
  const log = useQuery({ queryKey: ["notesLog"], queryFn: () => api.notesLog() });
  const undo = useMutation({
    mutationFn: api.notesLogUndo,
    onSuccess: () => Promise.all([
      qc.invalidateQueries({ queryKey: ["notesLog"] }),
      qc.invalidateQueries({ queryKey: ["agentHandbook"] }),
      qc.invalidateQueries({ queryKey: ["chatSkills"] }),
      qc.invalidateQueries({ queryKey: ["chat"] }),
    ]),
    onError: (e) => notify(String(e), "error"),
  });
  const rows = log.data?.filter((row) => row.action !== "undo") ?? [];
  if (!rows.length) return null;

  return (
    <section className="set-block st">
      <h3 className="set-block-title">日志</h3>
      <ScrollList label="日志">
        {rows.map((row) => {
          const Icon = row.kind === "chat" ? MessageSquare : row.kind === "skill" ? Sparkles : FileText;
          return (
            <div key={row.id} className="st-item" title={row.path}>
              <div className="flex min-w-0 items-center gap-2">
                <Icon size={14} className="shrink-0 text-[var(--color-text-4)]" aria-hidden="true" />
                <div className="flex min-w-0 flex-wrap items-baseline gap-x-2">
                  <b className="min-w-0 truncate"><span className={row.undone || row.deleted ? "text-[var(--color-text-4)]" : undefined}>{row.title}</span></b>
                  <span className="st-sub">{row.client} · {localMinute(row.at, true)}{row.deleted && " · 已删除"}</span>
                </div>
              </div>
              {row.can_undo && (
                <button className="pith-link self-center" disabled={undo.isPending} onClick={() => undo.mutate(row.id)}>
                  撤回
                </button>
              )}
            </div>
          );
        })}
      </ScrollList>
    </section>
  );
}
