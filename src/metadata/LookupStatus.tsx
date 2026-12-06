// 文献库页头右边：后台联网补全的进度和停（一行小字，下面一道海蓝的进度）
import { useQuery } from "@tanstack/react-query";
import { Square } from "lucide-react";
import { api } from "@/shared/ipc";

export function LookupStatus() {
  const status = useQuery({ queryKey: ["lookupStatus"], queryFn: api.metadataStatus });
  const p = status.data;
  if (!p?.running) return null;
  const pct = p.total ? Math.round((p.done / p.total) * 100) : 0;
  return (
    <div className="lookup">
      <span>
        联网补全{" "}
        <b className="num">
          {p.done} / {p.total}
        </b>
      </span>
      <button className="stop-btn" onClick={() => void api.metadataCancel().then(() => status.refetch())} aria-label="停">
        <Square size={8} fill="currentColor" strokeWidth={0} />
      </button>
      <span className="prog-bar" aria-hidden="true">
        <i style={{ width: `${pct}%` }} />
      </span>
    </div>
  );
}
