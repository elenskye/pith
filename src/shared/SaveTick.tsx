// 存好的 √（3.4.2）：改过才出现，点它或回车保存；出现、消失淡入淡出（进出的时机照 controls 的 usePresence）
import { Check } from "lucide-react";
import { usePresence } from "@/shared/controls";

export function SaveTick({ show, onClick, disabled, pending }: { show: boolean; onClick: () => void; disabled?: boolean; pending?: boolean }) {
  const { mounted, leaving } = usePresence(show, 140);
  if (!mounted) return null;
  return (
    <button
      type="button"
      className={`save-tick ${leaving ? "is-out" : ""}`}
      aria-label="存"
      title="存"
      disabled={disabled || pending}
      onClick={onClick}
    >
      <Check size={16} aria-hidden="true" />
    </button>
  );
}
