// 技能里「用的哪个预设」那一行（1.3.4，decisions/0051）：写预设名、它用的模型和想多深；换在「设置 › 模型预设 › 用在哪」。
import { useQuery } from "@tanstack/react-query";
import { api, type PresetSlot } from "@/shared/ipc";
import { useNav } from "@/app/nav";
import { pricePair, thinkOf } from "@/chat/PresetPicker";

export function SlotLine({ slot, k }: { slot: PresetSlot; k: string }) {
  const nav = useNav();
  const status = useQuery({ queryKey: ["modelStatus"], queryFn: api.modelStatus, staleTime: 30_000 });
  const s = status.data;
  const id = s?.slots.find((x) => x.id === slot)?.preset;
  const p = s?.presets.find((x) => x.id === id);
  return (
    <div className="st-row">
      <span className="st-k">{k}</span>
      <span className="st-v">
        {p ? p.name : "…"}
        {p && (
          <small className="num">
            {p.modelLabel} · {thinkOf(p)} · {pricePair(p)}
          </small>
        )}
      </span>
      <span className="st-act">
        <button className="pith-link" onClick={() => nav.openSettings("presets")}>
          换
        </button>
      </span>
    </div>
  );
}
