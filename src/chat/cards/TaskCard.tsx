// 交接单的卡：交出去（复制路径、在访达里显示）；接回来（报告去看，交回的文件各一个「种进来」）。
import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, Copy, FolderOpen } from "lucide-react";
import { api, type ChatTask } from "@/shared/ipc";
import { useNav, tilde } from "@/app/nav";
import { Planted } from "@/shared/marks";

/** 种过的（路径 → 材料和它的库）：记在查询缓存里，切走再回来还在（重开 App 后再点一次，同一条路径不会种两份） */
type Planted = Record<string, { uid: string; kb: string }>;

export function TaskCard({ task }: { task: ChatTask }) {
  const nav = useNav();
  const qc = useQueryClient();
  const key = ["planted", task.project];
  const planted = useQuery<Planted>({ queryKey: key, queryFn: () => qc.getQueryData<Planted>(key) ?? {}, staleTime: Infinity, gcTime: Infinity }).data ?? {};
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projectList, enabled: task.kind === "takeover" });
  // 种进哪个库：报告种进的那个；没有报告是项目引用的第一个；都没有交给后端（第一个知识库，没有就建「随手存」）
  const kb = task.report?.kbUid ?? projects.data?.find((p) => p.uid === task.project)?.kbs[0] ?? null;
  const [copied, setCopied] = useState(false);
  const reveal = (path: string) => void api.projectReveal(task.project, path).catch((e) => nav.say(String(e)));
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(task.path);
      setCopied(true);
      setTimeout(() => setCopied(false), 1400);
    } catch (e) {
      nav.say(String(e));
    }
  };
  const plant = async (o: { name: string; path: string }, at: HTMLElement) => {
    try {
      const [got] = await api.kbPlantFiles(kb, [o.path]);
      if (!got?.material) throw got?.error ?? "没种进去";
      qc.setQueryData<Planted>(key, (p) => ({ ...p, [o.path]: { uid: got.material!.uid, kb: got.material!.kb } }));
      nav.seed(at);
      void qc.invalidateQueries({ queryKey: ["materials"] });
      void qc.invalidateQueries({ queryKey: ["projectInbox"] });
    } catch (e) {
      nav.say(String(e));
    }
  };
  const no = String(task.number).padStart(3, "0");
  return (
    <article className="pith-deliver task-card">
      <span className="task-no num">{no}</span>
      <div className="task-body">
        <b className="pith-deliver-title">{task.title}</b>
        <p className="pith-deliver-meta num selectable">{tilde(task.path)}</p>
        {task.kind === "takeover" && (
          <>
            {task.report && (
              <span className="task-acts">
                <span>REPORT.md · {task.report.kb}</span>
                {task.report.material && (
                  <button className="pith-link" onClick={() => nav.openKb(task.report!.kbUid, task.report!.material)}>
                    去看
                  </button>
                )}
              </span>
            )}
            {(task.outputs ?? []).map((o) => (
              <span key={o.path} className="task-out">
                <button className="pith-link num" onClick={() => reveal(o.path)}>
                  {o.name.split("/").pop()}
                </button>
                {planted[o.path] ? (
                  <Planted onOpen={() => nav.openKb(planted[o.path].kb, planted[o.path].uid)} />
                ) : (
                  <button className="pith-link act" onClick={(e) => void plant(o, e.currentTarget)}>
                    种进来
                  </button>
                )}
              </span>
            ))}
          </>
        )}
      </div>
      {task.kind === "handoff" && (
        <span className="task-acts">
          <button className="pith-link icon-link" onClick={() => void copy()} aria-label="复制路径">
            {copied ? <Check size={14} /> : <Copy size={14} />}
          </button>
          <button className="pith-link icon-link" onClick={() => reveal(task.path)} aria-label="在访达里显示">
            <FolderOpen size={14} />
          </button>
        </span>
      )}
    </article>
  );
}
