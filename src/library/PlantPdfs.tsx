// 把文献库的 PDF 种进知识库（1.2.0 第 3 期，decisions/0042）：右键一个集合、或选中的几条文献 →「种进知识库…」。
// 集合是一次性的：种的时候集合里有的 PDF（站主 2026-11-29 定），以后加进集合的要再种一次。
// 选一个知识库（或者新建一个）就种；后台还没读完的先种着，读完了自己切好。
import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type KbPlanted } from "@/shared/ipc";
import { Modal, useUi } from "@/shared/ui";

export type PlantWhat = { title: string; collection?: number; includeChildren?: boolean; items?: number[]; attachments?: number[] };

/** 外面发 `pith:plant-pdfs`（detail 是 PlantWhat），文献库那一屏里挂一个 PlantHost 接着 */
export function askPlant(what: PlantWhat) {
  window.dispatchEvent(new CustomEvent<PlantWhat>("pith:plant-pdfs", { detail: what }));
}

export function PlantDialog({ what, onClose }: { what: PlantWhat; onClose: () => void }) {
  const ui = useUi();
  const qc = useQueryClient();
  const kbs = useQuery({ queryKey: ["kbs"], queryFn: api.kbList });
  const [busy, setBusy] = useState(false);
  const [name, setName] = useState("");

  const plant = async (kb: string | null) => {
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
      const kbName = (await qc.fetchQuery({ queryKey: ["kbs"], queryFn: api.kbList })).find((k) => k.uid === uid)?.name;
      ui.notify(plantedSay(sum, kbName));
      onClose();
    } catch (e) {
      ui.notify(String(e), "error");
    } finally {
      setBusy(false);
    }
  };

  const list = kbs.data ?? [];
  return (
    <Modal title={`把${what.title}的 PDF 种进知识库`} onClose={onClose} width="w-[440px]">
      <p className="text-sm text-muted-foreground">
        {what.collection !== undefined ? "种的是集合里现在有的 PDF；以后再加进来的，要再种一次。" : "每条文献的 PDF 都种进去。"}
        切成段落，对话里找得到、能引用，引用点开回到那一页。
      </p>
      <div className="qcard-list">
        {list.map((k) => (
          <button key={k.uid} disabled={busy} onClick={() => void plant(k.uid)}>
            {k.name}
            <span>{k.count} 份</span>
          </button>
        ))}
      </div>
      <div className="mt-4 flex gap-2">
        <input className="pith-field" placeholder={list.length ? "或者新建一个知识库" : "知识库的名字"} value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && name.trim() && void plant(null)} />
        <button className="pith-button pith-sweep shrink-0" disabled={busy || !name.trim()} onClick={() => void plant(null)}>
          新建并种进
        </button>
      </div>
    </Modal>
  );
}

/** 种完了说一句 */
export function plantedSay(r: KbPlanted, kb?: string): string {
  const where = kb ? `「${kb}」` : "知识库";
  const parts: string[] = [];
  if (r.added) parts.push(`${r.added} 份种进了${where}`);
  if (r.joined) parts.push(`${r.joined} 份已经在知识库里，也放进了${where}`);
  if (r.waiting) parts.push(`${r.waiting} 份后台还在读，读完就切好`);
  if (r.skipped) parts.push(`${r.skipped} 份种不了（不是 PDF 或文件丢了）`);
  return parts.length ? parts.join("；") : "没有能种的 PDF";
}
