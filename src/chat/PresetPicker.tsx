// 选预设（1.3.4 起预设制，decisions/0051）：一层，每一项是预设名，下面一行写它用哪个模型、想多深、多少钱，再一行它适合干什么。
// 输入框下面一行（换「对话」那一格）、设置 › 模型预设的「用在哪」、角色里都用它。下拉框是方案 pith 的 Select（弹出层放在 body 上、
// 贴着按钮、放不下翻上去），这里只拼选项。接口没填密钥的预设灰着、不能选（开发版的模拟模型不看密钥）。
import { Select, type Option } from "@/shared/controls";
import type { ModelStatus, PresetView } from "@/shared/ipc";

export const EFFORT: Record<string, string> = { none: "不想", minimal: "极浅", low: "浅", medium: "中", high: "深", xhigh: "更深", max: "最深" };
export const effortLabel = (e: string | null | undefined) => (e ? (EFFORT[e] ?? e) : "");

/** 「想 · 深」「不想」 */
export const thinkOf = (p: Pick<PresetView, "effort">) => (p.effort ? `想 · ${effortLabel(p.effort)}` : "不想");

const money = (sym: string, n: number) => `${sym}${n < 1 ? Number(n.toFixed(3)) : Number(n.toFixed(2))}`;
/** 每百万 token 的入 / 出，照模型的币种（中国的几家是人民币） */
export const pricePair = (p: Pick<PresetView, "currency" | "input" | "output">) => {
  const sym = p.currency === "cny" ? "¥" : "$";
  return `${money(sym, p.input)} / ${money(sym, p.output)}`;
};

export function presetOptions(status: ModelStatus, withNote = true): Option[] {
  return status.presets.map((p) => ({
    value: p.id,
    label: p.name,
    disabled: !p.ready && !status.mock,
    hint: (
      <span className="prs-opt">
        <span>
          {p.modelLabel} · {thinkOf(p)} · <span className="num">{pricePair(p)}</span>
          {!p.ready && !status.mock && <em>先填 {p.provider ? status.providers.find((x) => x.id === p.provider)?.label : ""} 的密钥</em>}
        </span>
        {withNote && p.note && <span className="prs-opt-note">{p.note}</span>}
      </span>
    ),
  }));
}

type Props = {
  status: ModelStatus;
  value: string;
  onPick: (id: string) => void;
  /** line：输入框下面一行的小字；field：设置里有框的 */
  variant?: "line" | "field";
  placeholder?: string;
  className?: string;
};

export function PresetPicker({ status, value, onPick, variant = "field", placeholder = "选一个预设", className = "" }: Props) {
  const cur = status.presets.find((p) => p.id === value);
  return (
    <Select
      variant={variant === "line" ? "quiet" : "field"}
      className={`prs-pick ${variant === "line" ? "is-line" : ""} ${className}`}
      menuClassName="prs-menu"
      value={value}
      onChange={onPick}
      options={presetOptions(status)}
      placeholder={placeholder}
      title={cur ? `${cur.name}：${cur.modelLabel} · ${thinkOf(cur)}` : undefined}
      render={(o) =>
        o && cur ? (
          <span className="prs-cur">
            <span>{cur.name}</span>
            {variant === "line" && status.mock && <em className="is-mock">模拟</em>}
          </span>
        ) : (
          placeholder
        )
      }
    />
  );
}
