// 导出 Word 时的图：报告页同一个 chartSvg 画成 SVG，再画到 canvas 上转成 PNG（engine-word 不收 SVG），连同导出请求交给 Rust。
// 颜色用当前配色的亮色（Word 是白纸，暗色模式下导出也一样）；不放动效，去掉悬停小签；白底；按 3 倍像素画，打印够清楚。
// 纸上的宽高照 SVG 的 CSS 像素交（Rust 换成磅，太宽的引擎缩到版心）。
import type { ReportBlock, ReportFigurePng } from "@/shared/ipc";
import { loadLook, paletteVars } from "@/shared/theme";
import { resolvePalette, standaloneSvg, type ChartPalette } from "./chart.ts";

/** 画多宽（CSS 像素）：加上四边留白 672 × 0.75 = 504 磅，比 A4 版心略宽，引擎缩到版心 */
const WIDTH = 640;
const SCALE = 3;

/** 打印用的配色：当前配色的亮色那套，底色是白纸 */
export function printPalette(): ChartPalette {
  const vars = paletteVars(loadLook().palette, "light") as Record<string, string>;
  return { ...resolvePalette((n) => vars[n] ?? ""), page: "#ffffff" };
}

async function toPng(svg: string, width: number, height: number): Promise<string> {
  const img = new Image();
  img.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
  await img.decode();
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(width * SCALE);
  canvas.height = Math.round(height * SCALE);
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("画不了图");
  ctx.fillStyle = "#ffffff";
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.scale(SCALE, SCALE);
  ctx.drawImage(img, 0, 0, width, height);
  return canvas.toDataURL("image/png");
}

/** 报告里每张图 → PNG（base64 的 data URL） */
export async function figurePngs(blocks: ReportBlock[]): Promise<ReportFigurePng[]> {
  const palette = printPalette();
  const out: ReportFigurePng[] = [];
  for (const b of blocks) {
    if (b.type !== "figure") continue;
    const { svg, width, height } = standaloneSvg(b, palette, WIDTH);
    out.push({ id: b.id, png: await toPng(svg, width, height), width, height });
  }
  return out;
}
