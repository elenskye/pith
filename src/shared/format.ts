// 几处共用的显示小工具。

/** 美元：不到一分钱的写到 4 位，免得显示成 $0.00 */
export function money(n: number): string {
  if (n > 0 && n < 0.01) return `$${n.toFixed(4)}`;
  return `$${n.toFixed(2)}`;
}
