// 几处共用的显示小工具。

/** 美元：不到一分钱的写到 4 位，免得显示成 $0.00 */
export function money(n: number): string {
  if (n > 0 && n < 0.01) return `$${n.toFixed(4)}`;
  return `$${n.toFixed(2)}`;
}

const pad = (n: number) => String(n).padStart(2, "0");

/** 库里的 UTC 时间按本机时区显示到分钟，可带年份；认不出就原样 */
export function localMinute(iso: string | null, withYear = false): string {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return `${withYear ? `${d.getFullYear()}-` : ""}${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** 同上，只要本机的日期 `YYYY-MM-DD` */
export function localDate(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso.slice(0, 10);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** 输入框里的数夹到 [下限, 上限]（范围从后端交回的取）；`whole` 先取整；不是数的交回 null */
export function clampTo(raw: string | number, [lo, hi]: [number, number], whole = false): number | null {
  const n = typeof raw === "number" ? raw : raw.trim() === "" ? NaN : Number(raw);
  if (!Number.isFinite(n)) return null;
  return Math.min(hi, Math.max(lo, whole ? Math.round(n) : n));
}

/** 最多 max 个字（含省略号） */
export function truncateLabel(text: string, max: number): string {
  const chars = [...text];
  return chars.length > max ? `${chars.slice(0, max - 1).join("")}…` : text;
}
