// 联网补全的界面部分（规则都在 Rust：src-tauri/src/metadata/）：
// - 第一次联网前说明范围、征得同意（需求 L3）；
// - 看着后台队列的进度，一轮结束时有没找到、失败、待确认的才提示（几个数字）；
// - 「按 DOI / ISBN 添加」对话框。
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { LoaderCircle } from "lucide-react";
import { api, type AddReport, type MetadataSettings } from "@/shared/ipc";
import { Modal, useUi } from "@/shared/ui";

type MetadataApi = {
  settings: MetadataSettings | undefined;
  /** 已打开就直接 true；还没问过就弹出说明，用户同意才 true；关掉了就提示去设置里开 */
  ensureConsent: () => Promise<boolean>;
  /** 手动联网补全这些文献（后台排队） */
  lookup: (ids: number[]) => Promise<void>;
  /** 按 DOI / ISBN 新建；返回新建的文献 id（取消为 null） */
  addByIdentifier: (collectionId: number | null) => Promise<number[] | null>;
  /** 导入完成后：还没问过就问；同意了就把这次导入的文献排进队列（已打开自动补全的，后端已经排好） */
  afterImport: (runId: number) => Promise<void>;
};

const Ctx = createContext<MetadataApi | null>(null);

export function useMetadata(): MetadataApi {
  const m = useContext(Ctx);
  if (!m) throw new Error("MetadataProvider 缺失");
  return m;
}

const REFRESH = ["items", "item", "overview", "metadata", "tags"];

export function MetadataProvider({ children, onReview }: { children: React.ReactNode; onReview: () => void }) {
  const qc = useQueryClient();
  const ui = useUi();
  const settings = useQuery({ queryKey: ["metadataSettings"], queryFn: api.metadataSettingsGet });
  const status = useQuery({
    queryKey: ["lookupStatus"],
    queryFn: api.metadataStatus,
    refetchInterval: (q) => (q.state.data?.running ? 1000 : false),
  });
  const [consent, setConsent] = useState<((ok: boolean) => void) | null>(null);
  const [adding, setAdding] = useState<{ collectionId: number | null; resolve: (ids: number[] | null) => void } | null>(null);

  // 一轮跑完：刷新列表与详情；有要你看的（没找到、失败、待确认、出错停下）才提示
  const seen = useRef<{ run: number; running: boolean; done: number } | null>(null);
  const p = status.data;
  useEffect(() => {
    if (!p) return;
    const prev = seen.current;
    seen.current = { run: p.run, running: p.running, done: p.done };
    if (p.running) {
      // 查完一条刷新一次（列表、详情里能看到补上的字段）
      if (prev?.done !== p.done) for (const k of REFRESH) qc.invalidateQueries({ queryKey: [k] });
      return;
    }
    if (!prev || (prev.run === p.run && !prev.running) || p.total === 0) return;
    for (const k of REFRESH) qc.invalidateQueries({ queryKey: [k] });
    const bad = !!p.stopped && p.stopped !== "已停止";
    if (!bad && !p.notFound && !p.failed && !p.conflictItems) return;
    const msg = ["联网补全", bad && p.stopped, p.filledItems && `补上 ${p.filledItems}`, p.notFound && `没找到 ${p.notFound}`, p.failed && `失败 ${p.failed}`, p.conflictItems && `待确认 ${p.conflictItems}`].filter(Boolean).join(" · ");
    ui.notify(msg, bad || p.failed ? "error" : "info", p.conflictItems ? { label: "去确认", onClick: onReview } : undefined);
  }, [p, qc, ui, onReview]);

  const ensureConsent = useCallback(async () => {
    const s: MetadataSettings = settings.data ?? (await api.metadataSettingsGet());
    if (s.enabled === true) return true;
    if (s.enabled === false) {
      ui.notify("联网补全已关闭", "error");
      return false;
    }
    return new Promise<boolean>((resolve) => setConsent(() => resolve));
  }, [settings.data, qc, ui]);

  const lookup = useCallback(
    async (ids: number[]) => {
      if (!ids.length || !(await ensureConsent())) return;
      // 排上了不弹通知：文献库页头有进度
      try {
        await api.metadataLookup(ids);
      } catch (e) {
        ui.notify(String(e), "error");
      }
      qc.invalidateQueries({ queryKey: ["lookupStatus"] });
    },
    [ensureConsent, ui, qc],
  );

  const addByIdentifier = useCallback(
    async (collectionId: number | null) => {
      if (!(await ensureConsent())) return null;
      return new Promise<number[] | null>((resolve) => setAdding({ collectionId, resolve }));
    },
    [ensureConsent],
  );

  const afterImport = useCallback(
    async (runId: number) => {
      const s = await qc.fetchQuery({ queryKey: ["metadataSettings"], queryFn: api.metadataSettingsGet, staleTime: 0 });
      if (s.enabled === null && (await ensureConsent())) {
        await api.metadataLookupRun(runId).catch((e) => ui.notify(String(e), "error"));
      }
      qc.invalidateQueries({ queryKey: ["lookupStatus"] });
    },
    [qc, ensureConsent, ui],
  );

  const value = useMemo<MetadataApi>(() => ({ settings: settings.data, ensureConsent, lookup, addByIdentifier, afterImport }), [settings.data, ensureConsent, lookup, addByIdentifier, afterImport]);

  return (
    <Ctx.Provider value={value}>
      {children}
      {consent && (
        <ConsentDialog
          initialEmail={settings.data?.email ?? ""}
          onDone={async (choice) => {
            const resolve = consent;
            setConsent(null);
            if (choice) {
              try {
                await api.metadataSettingsSet({ enabled: true, auto: choice.auto, email: choice.email });
              } catch (e) {
                ui.notify(String(e), "error");
                resolve(false);
                return;
              }
            } else {
              await api.metadataSettingsSet({ enabled: false }).catch(() => {});
            }
            await qc.invalidateQueries({ queryKey: ["metadataSettings"] });
            resolve(!!choice);
          }}
        />
      )}
      {adding && (
        <AddDialog
          collectionId={adding.collectionId}
          onClose={(ids) => {
            adding.resolve(ids);
            setAdding(null);
          }}
        />
      )}
    </Ctx.Provider>
  );
}

/** 第一次联网前问一句：发什么、发给谁（只列名字，详细的在文档里）；邮箱；要不要自动查 */
function ConsentDialog({ initialEmail, onDone }: { initialEmail: string; onDone: (choice: { auto: boolean; email: string } | null) => void }) {
  const [email, setEmail] = useState(initialEmail);
  const [auto, setAuto] = useState(true);
  return (
    <Modal title="联网补全元数据" onClose={() => onDone(null)} width="w-[460px]">
      <div className="space-y-3 text-xs leading-relaxed">
        <div className="rounded-md bg-muted px-3 py-2">
          <ul className="list-disc space-y-0.5 pl-4 text-muted-foreground">
            <li>DOI、邮箱 → doi.org · Crossref · DataCite</li>
            <li>ISBN → openlibrary.org</li>
          </ul>
        </div>
        <label className="block">
          <span className="text-muted-foreground">邮箱</span>
          <input
            autoFocus
            value={email}
            onChange={(e) => setEmail(e.target.value)}
            placeholder="可留空"
            className="selectable mt-1 w-full rounded-md border bg-background px-2 py-1 outline-none focus:border-ring"
          />
        </label>
        <label className="flex items-center gap-2">
          <input type="checkbox" className="pith-check" checked={auto} onChange={(e) => setAuto(e.target.checked)} />
          自动查
        </label>
      </div>
      <div className="mt-4 flex justify-end gap-2">
        <button onClick={() => onDone(null)} className="rounded-md border px-3 py-1 text-xs hover:bg-muted">
          不联网
        </button>
        <button onClick={() => onDone({ auto, email: email.trim() })} className="rounded-md bg-primary px-3 py-1 text-xs text-primary-foreground">
          同意
        </button>
      </div>
    </Modal>
  );
}

/** 粘贴 DOI / ISBN（可以多个）→ 联网查 → 新建文献；库里已有的不重复建。都成了就关上，有没找到、认不出、失败的才留下来列出 */
function AddDialog({ collectionId, onClose }: { collectionId: number | null; onClose: (ids: number[] | null) => void }) {
  const qc = useQueryClient();
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<AddReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const run = async () => {
    setBusy(true);
    setError(null);
    try {
      const r = await api.metadataAdd(text, collectionId);
      for (const k of ["items", "overview", "collections", "tags", "metadata"]) qc.invalidateQueries({ queryKey: [k] });
      if (!r.notFound.length && !r.invalid.length && !r.failed) return onClose([...r.created, ...r.existing.map((e) => e.itemId)]);
      setReport(r);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };
  const done = () => onClose(report ? [...report.created, ...report.existing.map((e) => e.itemId)] : null);
  return (
    <Modal title="按 DOI / ISBN 添加" onClose={busy ? () => {} : done} width="w-[460px]">
      {!report ? (
        <>
          <textarea
            autoFocus
            value={text}
            onChange={(e) => setText(e.target.value)}
            rows={5}
            placeholder="DOI / ISBN"
            className="selectable w-full rounded-md border bg-background px-2 py-1 font-mono text-xs outline-none focus:border-ring"
          />
          {error && <p className="selectable mt-2 text-xs text-destructive">{error}</p>}
          <div className="mt-3 flex items-center justify-end gap-2">
            {busy && (
              <span className="mr-auto flex items-center gap-1.5 text-xs text-muted-foreground">
                <LoaderCircle size={13} className="animate-spin" />
                在查…
              </span>
            )}
            <button onClick={run} disabled={busy || !text.trim()} className="rounded-md bg-primary px-3 py-1 text-xs text-primary-foreground disabled:opacity-40">
              添加
            </button>
          </div>
        </>
      ) : (
        <>
          <ul className="selectable space-y-1.5 text-xs leading-relaxed">
            {report.created.length > 0 && <li>新建 {report.created.length}</li>}
            {report.existing.length > 0 && (
              <li>
                已有 {report.existing.length}：<span className="text-muted-foreground">{report.existing.map((e) => e.title || e.identifier).join("；")}</span>
              </li>
            )}
            {report.notFound.length > 0 && (
              <li>
                没找到 {report.notFound.length}：<span className="text-muted-foreground">{report.notFound.map((n) => `${n.identifier}（${n.message}）`).join("；")}</span>
              </li>
            )}
            {report.invalid.length > 0 && <li className="text-muted-foreground">认不出：{report.invalid.join("、")}</li>}
            {report.failed && <li className="text-destructive">{report.failed}</li>}
          </ul>
        </>
      )}
    </Modal>
  );
}
