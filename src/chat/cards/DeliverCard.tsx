// 旧消息的交付卡。
import { ScrollText } from "lucide-react";
import type { ChatDelivery } from "@/shared/ipc";

export function DeliverCard({ delivery: d }: { delivery: ChatDelivery }) {
  return (
    <article className="pith-deliver">
      <ScrollText className="deliver-icon" aria-hidden="true" />
      <div>
        <b className="pith-deliver-title">{d.title}</b>
        {d.desc && <p className="pith-deliver-desc">{d.desc}</p>}
        {d.body?.trim() && <p className="pith-deliver-desc deliver-body selectable">{d.body}</p>}
        {d.meta && <p className="pith-deliver-meta">{d.meta}</p>}
      </div>
    </article>
  );
}
