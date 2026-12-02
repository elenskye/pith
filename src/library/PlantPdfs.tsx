// 把文献库的 PDF 种进知识库（1.2.0 第 3 期，decisions/0042）：右键一个集合、或选中的几条文献 →「种进知识库…」。
// 集合是一次性的：种的时候集合里有的 PDF（站主 2026-11-29 定），以后加进集合的要再种一次。
// 选一个知识库（或者新建一个）就种；后台还没读完的先种着，读完了自己切好。
import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type KbPlanted } from "@/shared/ipc";
import { Modal, useUi } from "@/shared/ui";
import { useNav } from "@/app/nav";

export type PlantWhat = { title: string; collection?: number; includeChildren?: boolean; items?: number[]; attachments?: number[] };

/** 外面发 `pith:plant-pdfs`（detail 是 PlantWhat），文献库那一屏里挂一个 PlantHost 接着 */
export function askPlant(what: PlantWhat) {
  window.dispatchEvent(new CustomEvent<PlantWhat>("pith:plant-pdfs", { detail: what }));
}

export function PlantDialog({ what, onClose }: { what: PlantWhat; onClose: () => void }) {
  const ui = useUi();
  const nav = useNav();
  const qc = useQueryClient();
  const kbs = useQuery({ queryKey: ["kbs"], queryFn: api.kbList });
  const [busy, setBusy] = useState(false);
  const [name, setName] = useState("");

  const plant = async (kb: string | null, from: Element | null) => {
    setBusy(true);
    try {
      let uid = kb;
      if (uid === null && name.trim()) uid = await api.kbCreate(name.trim(), "");
      const parts: Awaited<ReturnType<typeof api.kbPlantPdfs>>[] = [];
      if (what.collection !== undefined) parts.push(await api.kbPlantPdfs(uid, { collection: what.collection, includeChildren: what.includeChildren }));
      for (const item of what.items ?? []) parts.push(await api.kbPlantPdfs(uid, { item }).catch(() => ({ added: 0, joined: 0, waiting: 0, skipped: 1, material: null })));
      if (what.attachments?.length) parts.push(await api.kbPlantPdfs(uid, { attachments: what.attachments }));
      const sum = parts.reduce((a, r) => ({ added: a.added + r.added, joined: a.joined + r.joined, waiting: a.waiting + r.waiting, skipped: a.skipped + r.skipped, material: null }), { added: 0, joined: 0, waiting: 0, skipped: 0, material: null });
      await qc.invalidateQueries({ queryKey: ["materials"] });
      void qc.invalidateQueries({ queryKey: ["kbs"] });
      void qc.invalidateQueries({ queryKey: ["kbCandidates"] });
      // 种成了：种子飞到顶栏的知识库图标，不弹通知；种不了的才说
      const bad = plantedSay(sum);
      if (bad) ui.notify(bad, "error");
      else nav.seed(from);
      onClose();
    } catch (e) {
      ui.notify(String(e), "error");
    } finally {
      setBusy(false);
    }
  };

  const list = kbs.data ?? [];
  return (
    <Modal title="种进知识库" onClose={onClose} width="w-[440px]">
      <div className="qcard-list">
        {list.map((k) => (
          <button key={k.uid} disabled={busy} onClick={(e) => void plant(k.uid, e.currentTarget)}>
            {k.name}
            <span>{k.count} 份</span>
          </button>
        ))}
      </div>
      <div className="mt-4 flex gap-2">
        <input className="pith-field" placeholder="新知识库" value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && name.trim() && void plant(null, e.currentTarget)} />
        <button className="pith-button pith-sweep shrink-0" disabled={busy || !name.trim()} onClick={(e) => void plant(null, e.currentTarget)}>
          新建并种进
        </button>
      </div>
    </Modal>
  );
}

/** 种完了：只说种不了的（不是 PDF 或文件丢了）；都种成了是空串 */
export function plantedSay(r: KbPlanted): string {
  if (r.skipped) return `种不了 ${r.skipped} 份`;
  return r.added + r.joined + r.waiting ? "" : "没有 PDF";
}
