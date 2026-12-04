// 交付卡：一页网页（点开是预览窗）；别的「存进……」把它种进知识库，种子落到顶栏的知识库图标，存过了是「已种下 · 去看」。
import { useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type ChatMessage } from "@/shared/ipc";
import { Agent, Stage } from "@/shared/marks";
import { useNav } from "@/app/nav";

export function DeliverCard({ msg, conv, by }: { msg: ChatMessage; conv: string; by: string }) {
  const nav = useNav();
  const qc = useQueryClient();
  const b = msg.body;
  const d = b.delivery;
  const ref = useRef<HTMLButtonElement>(null);
  const sourceRef = `${conv}#${msg.position}`;
  const saved = useQuery({ queryKey: ["materials", null], queryFn: () => api.kbMaterials(null), enabled: !!d && d.kind !== "page", select: (ms) => ms.find((m) => m.sourceKind === "conversation" && m.sourceRef === sourceRef) ?? null });
  const [saving, setSaving] = useState(false);
  if (!d) return null;
  if (d.kind === "page")
    return d.url ? (
      <article className="pith-deliver is-page">
        <div>
          <b className="pith-deliver-title">{d.title}</b>
          <p className="pith-deliver-desc">{d.desc}</p>
          <p className="pith-deliver-meta num">{d.url}</p>
        </div>
        <button className="pith-link act" onClick={() => void api.previewOpen(d.url!).catch((e) => nav.say(String(e)))}>
          预览 →
        </button>
      </article>
    ) : null;

  const save = async () => {
    if (saving) return;
    setSaving(true);
    try {
      const kind = (["answer", "note", "concept", "excerpt"].includes(d.kind) ? d.kind : "answer") as "answer";
      await api.kbMaterialAdd({ kb: d.kb?.uid ?? "", kind, title: d.title, sub: by, body: d.body?.trim() ? d.body : (b.paragraphs ?? []).join("\n\n"), sourceKind: "conversation", sourceRef, conversation: conv });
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
        <b className="pith-deliver-title" style={{ fontWeight: saved.data ? 520 : 300 }}>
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
