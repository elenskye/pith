// 交付卡：「存进……」把它种进知识库，种子落到顶栏的知识库图标，存过了是「已种下 · 去看」。
import { useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type ChatMessage } from "@/shared/ipc";
import { Agent, Stage } from "@/shared/marks";
import { useNav } from "@/app/nav";

export function DeliverCard({ msg, conv }: { msg: ChatMessage; conv: string }) {
  const nav = useNav();
  const qc = useQueryClient();
  const b = msg.body;
  const d = b.delivery;
  const ref = useRef<HTMLButtonElement>(null);
  const sourceRef = `${conv}#${msg.position}`;
  const saved = useQuery({ queryKey: ["materials", null], queryFn: () => api.kbMaterials(null), enabled: !!d, select: (ms) => ms.find((m) => m.sourceKind === "conversation" && m.sourceRef === sourceRef) ?? null });
  const [saving, setSaving] = useState(false);
  if (!d) return null;

  const save = async () => {
    if (saving) return;
    setSaving(true);
    try {
      const kind = d.kind === "concept" || d.kind === "note" ? "note" : d.kind === "excerpt" ? "excerpt" : "answer";
      await api.kbMaterialAdd({ kb: d.kb?.uid ?? "", kind, title: d.title, sub: "Pith", body: d.body?.trim() ? d.body : (b.paragraphs ?? []).join("\n\n"), sourceKind: "conversation", sourceRef, conversation: conv });
      nav.seed(ref.current);
      await qc.invalidateQueries({ queryKey: ["materials"] });
    } catch (e) {
      nav.say(String(e));
    } finally {
      setSaving(false);
    }
  };
  return (
    <article className={`pith-deliver ${saved.data ? "is-saved" : ""}`}>
      <span className="deliver-grow">
        <Stage stage={0} className="g1" />
        <Stage stage={1} className="g2" />
      </span>
      <div>
        <b className={`pith-deliver-title ${saved.data ? "w1" : "w0"}`}>
          {d.title}
        </b>
        <p className="pith-deliver-desc">{d.desc}</p>
        <p className="pith-deliver-meta">{d.meta}</p>
      </div>
      {saved.data ? (
        <span className="pith-deliver-ok">
          <Agent id="save" className="pith-agent" once />
          <span>
            已种下
            <br />
            <button className="pith-link" onClick={() => nav.openKb(saved.data!.kb, saved.data!.uid)}>
              去看
            </button>
          </span>
        </span>
      ) : (
        <button ref={ref} className="pith-link act" onClick={() => void save()} disabled={saving}>
          {d.kb?.name ? `存进「${d.kb.name}」` : "存进知识库"} →
        </button>
      )}
    </article>
  );
}
