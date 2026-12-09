// 报告里的图：一块 figure → 一段 SVG 字符串。纯函数，报告页和 HTML 导出用同一个，node --test 直接测。
// 单位写在图题旁（页面和导出的 figcaption），图里不再写一遍。照方案 pith 画：细线、圆点、淡格线，颜色只用 --color-chart-1…5、--color-chart-grid、--color-chart-axis（方案里没有时退到现有的色）；
// 导出 HTML 时传 resolvePalette 量好的色值，变量换成当时配色的值。不画模型给的图片：只有程序照数据画的线、柱、点和字。
// 每个点带数和出处编号：悬停（或键盘聚焦）出一个小签，点上的 data-ref 给页面接「点编号跳旁注」。动效照「减弱动态效果」停在终态。
import type { ReportFigure, ReportPoint, ReportSeries } from "@/shared/ipc";
import { tokens } from "../vendor/pith/tokens.ts";

/** 图里的字号：方案 pith 的字号阶（导出的 HTML 读不到 pith.css，所以取 tokens.ts 的数）；量字宽、折行也照这几个数 */
const px = (v: string) => parseFloat(v);
const FS = { tiny: px(tokens.scale.text.tiny), small: px(tokens.scale.text.small), ui: px(tokens.scale.text.ui) };

export type ChartPalette = { series: string[]; grid: string; axis: string; ink: string; page: string };

/** 每一格先找图表色，没有就退到方案里的色（方案里没有图表色的旧版本） */
const SLOTS: { series: [string, string][]; grid: [string, string]; axis: [string, string]; ink: [string, string]; page: [string, string] } = {
  series: [
    ["--color-chart-1", "--color-accent"],
    ["--color-chart-2", "--color-second"],
    ["--color-chart-3", "--color-coral"],
    ["--color-chart-4", "--color-text-3"],
    ["--color-chart-5", "--color-accent-text"],
  ],
  grid: ["--color-chart-grid", "--color-line"],
  axis: ["--color-chart-axis", "--color-text-4"],
  ink: ["--color-text-2", "--color-text"],
  page: ["--color-surface", "--color-page"],
};

const cssVar = ([a, b]: [string, string]) => `var(${a}, var(${b}))`;

/** 页面里用：颜色全是变量，换配色、明暗跟着变 */
export const CSS_PALETTE: ChartPalette = {
  series: SLOTS.series.map(cssVar),
  grid: cssVar(SLOTS.grid),
  axis: cssVar(SLOTS.axis),
  ink: cssVar(SLOTS.ink),
  page: cssVar(SLOTS.page),
};

/** 导出用：照 get（读 CSS 变量的值）量出当时的色值；两个都没有的落到 fallback */
export function resolvePalette(get: (name: string) => string, fallback = "#777777"): ChartPalette {
  const one = (pair: [string, string]) => pair.map((n) => get(n).trim()).find(Boolean) ?? fallback;
  return { series: SLOTS.series.map(one), grid: one(SLOTS.grid), axis: one(SLOTS.axis), ink: one(SLOTS.ink), page: one(SLOTS.page) };
}

/** 动效和小签的样式：报告页挂一次，导出的 HTML 里也放一份（同一份） */
export const CHART_CSS = `
.ch { display: block; width: 100%; height: auto; overflow: visible; font-family: var(--font-sans, "Lato", "Noto Sans SC", "PingFang SC", sans-serif); }
.ch text { font-size: ${FS.tiny}px; }
.ch .ch-head { font-size: ${FS.small}px; font-weight: 700; letter-spacing: .04em; }
.ch .ch-cell { font-size: ${FS.ui}px; }
.ch-hit { cursor: pointer; outline: none; }
.ch-tip { opacity: 0; transition: opacity .15s; pointer-events: none; }
.ch-tip text { font-size: ${FS.tiny}px; font-weight: 700; }
.ch-mark { transform-box: fill-box; transform-origin: center; transition: transform .2s cubic-bezier(.34,1.45,.64,1); }
.ch-draw { stroke-dasharray: 1; stroke-dashoffset: 1; animation: ch-draw 1.1s cubic-bezier(.2,.7,.2,1) .05s forwards; }
.ch-grow { transform-box: fill-box; transform-origin: 50% 100%; animation: ch-grow .7s cubic-bezier(.2,.7,.2,1) both; animation-delay: calc(var(--i, 0) * 40ms); }
.ch-grow.is-x { transform-origin: 0 50%; animation-name: ch-grow-x; }
.ch-pop { transform-box: fill-box; transform-origin: center; animation: ch-pop .45s cubic-bezier(.34,1.45,.64,1) both; animation-delay: calc(.35s + var(--i, 0) * 25ms); }
@keyframes ch-draw { to { stroke-dashoffset: 0; } }
@keyframes ch-grow { from { transform: scaleY(0); } }
@keyframes ch-grow-x { from { transform: scaleX(0); } }
@keyframes ch-pop { from { transform: scale(0); opacity: 0; } }
@media (prefers-reduced-motion: reduce) {
  .ch-draw { animation: none; stroke-dashoffset: 0; }
  .ch-grow, .ch-pop { animation: none; }
  .ch-tip, .ch-mark { transition: none; }
}
`;

// ---------- 小工具 ----------

export const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;").replace(/'/g, "&#39;");
const r1 = (n: number) => Math.round(n * 10) / 10;

/** 出处编号认成一个字符串：3、"3"、"[3]" → "3"；W3、C1 这样的原样；没有是 null */
export function refOf(ref: ReportPoint["ref"]): string | null {
  if (ref === null || ref === undefined || ref === "") return null;
  if (typeof ref === "number") return Number.isFinite(ref) ? String(ref) : null;
  const t = ref.trim().replace(/^[[【]\s*/, "").replace(/\s*[\]】]$/, "");
  return t || null;
}

/** 数怎么写：整数部分带千分位；小数至少留两位、至少留三位有效数字（0.00333 不写成 0，和报告里补的计算结果同一个规矩），末尾的 0 去掉 */
export function fmt(n: number): string {
  if (!Number.isFinite(n)) return "";
  const a = Math.abs(n);
  const places = a === 0 ? 2 : Math.min(12, Math.max(2, 2 - Math.floor(Math.log10(a))));
  const [i, d] = a.toFixed(places).replace(/\.?0+$/, "").split(".");
  if (i === "0" && !d) return "0";
  const grouped = i.replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  return `${n < 0 ? "−" : ""}${grouped}${d ? `.${d}` : ""}`;
}

/** 一个点的数：数字照数；写成字的数（"21.3"、"21.3%"、"1,234"）也认，和 Rust 核数时（`report::check::number_text`）同一个规矩；认不出是 null */
export function numOf(p: ReportPoint): number | null {
  if (typeof p.y === "number") return Number.isFinite(p.y) ? p.y : null;
  if (typeof p.y === "string" && /^\s*[−-]?\d[\d,]*(\.\d+)?\s*[%％]?\s*$/.test(p.y)) return Number(p.y.replace(/[,%％\s]/g, "").replace("−", "-"));
  return null;
}
/** 一个点在对照表里写的字：y 是字用 y，是数照数写 */
function cellText(p: ReportPoint, unit: string): string {
  if (typeof p.y === "string") return p.y;
  const n = numOf(p);
  return n === null ? "" : `${fmt(n)}${unit}`;
}

/** 估字宽：中日韩字一个字号宽，别的约半个 */
export function textWidth(s: string, size: number): number {
  let w = 0;
  for (const ch of s) w += /[⺀-鿿豈-﫿＀-￯　-〿]/.test(ch) ? size : /[A-Z0-9%]/.test(ch) ? size * 0.62 : size * 0.52;
  return w;
}

/** 按宽度折行（中文任意处断，英文尽量在空格处断） */
export function wrap(s: string, maxW: number, size: number): string[] {
  const lines: string[] = [];
  let cur = "";
  for (const word of s.split(/(?<=\s)|(?=[⺀-鿿])|(?<=[⺀-鿿])/)) {
    if (cur && textWidth(cur + word, size) > maxW) {
      lines.push(cur.trimEnd());
      cur = word.trimStart();
    } else cur += word;
    // 一个英文词就比一行宽：硬断
    while (textWidth(cur, size) > maxW && cur.length > 1) {
      let k = cur.length - 1;
      while (k > 1 && textWidth(cur.slice(0, k), size) > maxW) k--;
      lines.push(cur.slice(0, k));
      cur = cur.slice(k);
    }
  }
  if (cur.trim()) lines.push(cur.trimEnd());
  return lines.length ? lines : [""];
}

/** 好看的刻度：lo..hi 之间约 count 格，步长是 1、2、2.5、5 乘 10 的幂 */
export function niceTicks(lo: number, hi: number, count = 4): number[] {
  if (!Number.isFinite(lo) || !Number.isFinite(hi)) return [0, 1];
  if (lo === hi) {
    const pad = Math.abs(lo) * 0.1 || 1;
    lo -= pad;
    hi += pad;
  }
  const raw = (hi - lo) / count;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = ([1, 2, 2.5, 5, 10].find((m) => m * mag >= raw) ?? 10) * mag;
  const out: number[] = [];
  for (let k = Math.floor(lo / step + 1e-9); out.length < 50; k++) {
    const v = Number((k * step).toPrecision(12));
    out.push(v === 0 ? 0 : v);
    if (v >= hi - 1e-9) break;
  }
  return out;
}

/** 横轴是日期（2023、2023-06、2023-06-30）：按时间比例摆，空着的月份就空着 */
const DATE = /^(\d{4})(?:-(\d{1,2}))?(?:-(\d{1,2}))?$/;
export function timeOf(x: string): number | null {
  const m = DATE.exec(x.trim());
  if (!m) return null;
  return Number(m[1]) * 12 + (m[2] ? Number(m[2]) - 1 : 0) + (m[3] ? (Number(m[3]) - 1) / 31 : 0);
}

/** 所有系列的横轴值，照出现的先后去重；都是日期就按时间排 */
export function categories(series: ReportSeries[]): string[] {
  const out: string[] = [];
  for (const s of series) for (const p of s.points ?? []) if (!out.includes(p.x)) out.push(p.x);
  if (out.length && out.every((x) => timeOf(x) !== null)) out.sort((a, b) => timeOf(a)! - timeOf(b)!);
  return out;
}

// ---------- 画 ----------

export type ChartOptions = { palette?: ChartPalette; width?: number; animate?: boolean };
type Ctx = { pal: ChartPalette; W: number; anim: boolean; key: string; tips: string[]; hits: string[]; css: string[]; n: number };

const colorOf = (pal: ChartPalette, i: number) => pal.series[i % pal.series.length];
const unitOf = (fig: ReportFigure) => (fig.unit ? (/^[%‰]$/.test(fig.unit) ? fig.unit : ` ${fig.unit}`) : "");

/** 一个点的小签（画在最上面一层）和接鼠标的圈；:has 让悬停、聚焦哪个点就亮哪个签 */
function point(c: Ctx, x: number, y: number, label: string, ref: string | null, aria: string, hit = 10, shape?: { w: number; h: number }) {
  const i = c.n++;
  const tip = ref ? `${label} · ${ref}` : label;
  const tw = textWidth(tip, FS.tiny) + 14;
  const tx = Math.min(Math.max(x, tw / 2 + 2), c.W - tw / 2 - 2);
  const ty = y - 14 < 14 ? y + 26 : y - 12;
  c.tips.push(
    `<g class="ch-tip t${i}" transform="translate(${r1(tx)} ${r1(ty)})"><rect x="${r1(-tw / 2)}" y="-15" width="${r1(tw)}" height="20" rx="4" fill="${c.pal.ink}"/><text y="-1" text-anchor="middle" fill="${c.pal.page}">${esc(tip)}</text></g>`,
  );
  const data = ref ? ` data-ref="${esc(ref)}"` : "";
  const label2 = esc(`${aria}${ref ? ` [${ref}]` : ""}`);
  c.hits.push(
    shape
      ? `<rect class="ch-hit p${i}" x="${r1(x - shape.w / 2)}" y="${r1(y)}" width="${r1(shape.w)}" height="${r1(Math.max(shape.h, 6))}" fill="transparent" tabindex="0" role="${ref ? "button" : "img"}" aria-label="${label2}"${data}/>`
      : `<circle class="ch-hit p${i}" cx="${r1(x)}" cy="${r1(y)}" r="${hit}" fill="transparent" tabindex="0" role="${ref ? "button" : "img"}" aria-label="${label2}"${data}/>`,
  );
  c.css.push(`.${c.key}:has(.p${i}:hover) .t${i},.${c.key}:has(.p${i}:focus-visible) .t${i}{opacity:1}`);
  if (!shape) c.css.push(`.${c.key}:has(.p${i}:hover) .m${i},.${c.key}:has(.p${i}:focus-visible) .m${i}{transform:scale(1.5)}`);
  return i;
}

function legend(c: Ctx, series: ReportSeries[], y: number): string {
  if (series.length < 2) return "";
  let x = 0;
  return series
    .map((s, i) => {
      const g = `<g transform="translate(${r1(x)} ${y})"><rect y="-4" width="14" height="3" rx="1.5" fill="${colorOf(c.pal, i)}"/><text x="20" y="0" dominant-baseline="middle" fill="${c.pal.ink}">${esc(s.name)}</text></g>`;
      x += textWidth(s.name, FS.tiny) + 40;
      return g;
    })
    .join("");
}

function wrapSvg(c: Ctx, H: number, body: string, label: string): string {
  return `<svg class="ch ${c.key}" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${c.W} ${r1(H)}" width="${c.W}" height="${r1(H)}" role="group" aria-label="${esc(label)}"><style>${c.css.join("")}</style>${body}<g class="ch-hits">${c.hits.join("")}</g><g class="ch-tips">${c.tips.join("")}</g></svg>`;
}

/** 折线、柱：纵轴是数，横轴是 x（日期按时间摆） */
function xyChart(fig: ReportFigure, c: Ctx): string {
  const series = fig.series ?? [];
  const cats = categories(series);
  const vals = series.flatMap((s) => s.points.map(numOf)).filter((v): v is number => v !== null);
  const bar = fig.kind === "bar";
  let lo = Math.min(...vals);
  let hi = Math.max(...vals);
  if (bar || (lo >= 0 && lo / (hi || 1) < 0.35)) lo = Math.min(0, lo);
  if (bar) hi = Math.max(0, hi);
  const ticks = niceTicks(lo, hi, 4);
  const [y0, y1] = [ticks[0], ticks[ticks.length - 1]];
  const unit = unitOf(fig);
  const left = Math.max(...ticks.map((t) => textWidth(fmt(t), FS.tiny))) + 12;
  const top = series.length > 1 ? 34 : 14;
  const H = Math.round(Math.min(340, Math.max(220, c.W * 0.46)));
  const bottom = 30;
  const pw = c.W - left - 10;
  const ph = H - top - bottom;
  const sy = (v: number) => top + ph - ((v - y0) / (y1 - y0 || 1)) * ph;
  // 横轴：日期按时间，别的均分（柱子总是均分）
  const times = !bar && cats.every((x) => timeOf(x) !== null) ? cats.map((x) => timeOf(x)!) : null;
  const t0 = times ? Math.min(...times) : 0;
  const t1 = times ? Math.max(...times) : 0;
  const pad = bar ? pw / Math.max(cats.length, 1) / 2 : 8;
  const sx = (x: string) => {
    const k = cats.indexOf(x);
    if (times) return left + pad + (t1 === t0 ? (pw - 2 * pad) / 2 : ((timeOf(x)! - t0) / (t1 - t0)) * (pw - 2 * pad));
    return left + pad + (cats.length <= 1 ? (pw - 2 * pad) / 2 : (k / (cats.length - 1)) * (pw - 2 * pad));
  };
  const parts: string[] = [];
  parts.push(`<g class="ch-grid">${ticks.map((t) => `<line x1="${left}" x2="${c.W - 10}" y1="${r1(sy(t))}" y2="${r1(sy(t))}" stroke="${c.pal.grid}" stroke-width="${t === 0 && y0 < 0 ? 1.2 : 1}"/><text x="${left - 8}" y="${r1(sy(t))}" text-anchor="end" dominant-baseline="middle" fill="${c.pal.axis}">${esc(fmt(t))}</text>`).join("")}</g>`);
  // 横轴的字：从左往右放得下就放（按真的位置量），最后一个总在，挤了就让掉它前面那个
  const shown: string[] = [];
  const gap = (a: string, b: string) => sx(b) - sx(a) >= (textWidth(a, FS.tiny) + textWidth(b, FS.tiny)) / 2 + 10;
  for (const x of cats) if (!shown.length || gap(shown[shown.length - 1], x)) shown.push(x);
  const lastCat = cats[cats.length - 1];
  if (lastCat !== undefined && shown[shown.length - 1] !== lastCat) {
    while (shown.length && !gap(shown[shown.length - 1], lastCat)) shown.pop();
    shown.push(lastCat);
  }
  // 头尾的字不出图：按字宽收进来
  const lx = (x: string) => Math.min(Math.max(sx(x), textWidth(x, FS.tiny) / 2), c.W - textWidth(x, FS.tiny) / 2);
  parts.push(`<g class="ch-x">${shown.map((x) => `<text x="${r1(lx(x))}" y="${H - 10}" text-anchor="middle" fill="${c.pal.axis}">${esc(x)}</text>`).join("")}</g>`);
  parts.push(`<g transform="translate(${left} 12)">${legend(c, series, 0)}</g>`);
  if (bar) {
    const gw = pw / Math.max(cats.length, 1);
    const bw = Math.min(28, (gw * 0.72) / Math.max(series.length, 1));
    const zero = sy(Math.max(y0, Math.min(0, y1)));
    series.forEach((s, si) => {
      s.points.forEach((p) => {
        const v = numOf(p);
        if (v === null) return;
        const cx = sx(p.x) + (si - (series.length - 1) / 2) * (bw + 2);
        const y = Math.min(sy(v), zero);
        const h = Math.abs(sy(v) - zero);
        const i = point(c, cx, y, `${p.x} ${fmt(v)}${unit}`, refOf(p.ref), `${s.name} ${p.x} ${fmt(v)}${unit}`, 10, { w: bw + 2, h });
        parts.push(`<rect class="m${i}${c.anim ? " ch-grow" : ""}" style="--i:${i}" x="${r1(cx - bw / 2)}" y="${r1(y)}" width="${r1(bw)}" height="${r1(Math.max(h, 0.5))}" rx="2" fill="${colorOf(c.pal, si)}"/>`);
      });
    });
    return wrapSvg(c, H, parts.join(""), fig.title);
  }
  series.forEach((s, si) => {
    const col = colorOf(c.pal, si);
    const pts = s.points.filter((p) => cats.includes(p.x)).sort((a, b) => (times ? timeOf(a.x)! - timeOf(b.x)! : cats.indexOf(a.x) - cats.indexOf(b.x)));
    // 断开：y 是空的点
    const runs: ReportPoint[][] = [[]];
    for (const p of pts) numOf(p) === null ? runs.push([]) : runs[runs.length - 1].push(p);
    for (const run of runs.filter((r) => r.length > 1)) {
      const d = run.map((p, k) => `${k ? "L" : "M"}${r1(sx(p.x))} ${r1(sy(numOf(p)!))}`).join("");
      parts.push(`<path class="${c.anim ? "ch-draw" : ""}" d="${d}" pathLength="1" fill="none" stroke="${col}" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>`);
    }
    for (const p of pts) {
      const v = numOf(p);
      if (v === null) continue;
      const [x, y] = [sx(p.x), sy(v)];
      const i = point(c, x, y, `${p.x} ${fmt(v)}${unit}`, refOf(p.ref), `${s.name} ${p.x} ${fmt(v)}${unit}`);
      parts.push(`<g class="${c.anim ? "ch-pop" : ""}" style="--i:${i}"><circle class="ch-mark m${i}" cx="${r1(x)}" cy="${r1(y)}" r="3.4" fill="${col}" stroke="${c.pal.page}" stroke-width="1.6"/></g>`);
    }
  });
  return wrapSvg(c, H, parts.join(""), fig.title);
}

/** 点图：一行一类（x），各系列的点排在同一根横着的数轴上，最小到最大连一根细线 */
function dotChart(fig: ReportFigure, c: Ctx): string {
  const series = fig.series ?? [];
  const rows = categories(series);
  const vals = series.flatMap((s) => s.points.map(numOf)).filter((v): v is number => v !== null);
  let lo = Math.min(...vals);
  const hi = Math.max(...vals);
  if (lo >= 0 && lo / (hi || 1) < 0.35) lo = 0;
  const ticks = niceTicks(lo, hi, 4);
  const [v0, v1] = [ticks[0], ticks[ticks.length - 1]];
  const unit = unitOf(fig);
  const left = Math.min(c.W * 0.36, Math.max(...rows.map((x) => textWidth(x, FS.small))) + 16);
  const top = series.length > 1 ? 34 : 12;
  const rowH = 30;
  const H = top + rows.length * rowH + 30;
  const pw = c.W - left - 16;
  const sx = (v: number) => left + ((v - v0) / (v1 - v0 || 1)) * pw;
  const parts: string[] = [];
  parts.push(`<g class="ch-grid">${ticks.map((t) => `<line x1="${r1(sx(t))}" x2="${r1(sx(t))}" y1="${top}" y2="${top + rows.length * rowH}" stroke="${c.pal.grid}"/><text x="${r1(sx(t))}" y="${H - 10}" text-anchor="middle" fill="${c.pal.axis}">${esc(fmt(t))}</text>`).join("")}</g>`);
  parts.push(`<g transform="translate(${left} 12)">${legend(c, series, 0)}</g>`);
  rows.forEach((x, k) => {
    const y = top + k * rowH + rowH / 2;
    const here = series.map((s) => s.points.find((p) => p.x === x)).map((p) => (p ? numOf(p) : null));
    const have = here.filter((v): v is number => v !== null);
    parts.push(`<text x="${left - 12}" y="${y}" text-anchor="end" dominant-baseline="middle" class="ch-cell" fill="${c.pal.ink}">${esc(x)}</text>`);
    if (have.length > 1) parts.push(`<line x1="${r1(sx(Math.min(...have)))}" x2="${r1(sx(Math.max(...have)))}" y1="${y}" y2="${y}" stroke="${c.pal.axis}" stroke-width="1.4" stroke-linecap="round" opacity=".55"/>`);
    series.forEach((s, si) => {
      const p = s.points.find((q) => q.x === x);
      const v = p ? numOf(p) : null;
      if (!p || v === null) return;
      const i = point(c, sx(v), y, `${fmt(v)}${unit}`, refOf(p.ref), `${s.name} ${x} ${fmt(v)}${unit}`);
      parts.push(`<g class="${c.anim ? "ch-pop" : ""}" style="--i:${i}"><circle class="ch-mark m${i}" cx="${r1(sx(v))}" cy="${y}" r="5" fill="${colorOf(c.pal, si)}" stroke="${c.pal.page}" stroke-width="1.6"/></g>`);
    });
  });
  return wrapSvg(c, H, parts.join(""), fig.title);
}

/** 对照：series 是列、x 是行；格子里是数（带一根按这一行最大值比的细条）或字（折行） */
function compareChart(fig: ReportFigure, c: Ctx): string {
  const series = fig.series ?? [];
  const rows = categories(series);
  const unit = unitOf(fig);
  const labelW = Math.min(c.W * 0.28, Math.max(56, ...rows.map((x) => textWidth(x, FS.small))) + 14);
  const colW = (c.W - labelW) / Math.max(series.length, 1);
  const size = FS.ui;
  const lineH = 19;
  const headH = 30;
  const parts: string[] = [];
  series.forEach((s, si) => {
    const x = labelW + si * colW + 8;
    parts.push(`<rect x="${r1(x)}" y="9" width="10" height="10" rx="2" fill="${colorOf(c.pal, si)}"/><text class="ch-head" x="${r1(x + 16)}" y="14" dominant-baseline="middle" fill="${c.pal.ink}">${esc(s.name)}</text>`);
  });
  let y = headH;
  parts.push(`<line x1="0" x2="${c.W}" y1="${y}" y2="${y}" stroke="${c.pal.axis}" stroke-width="1.2" opacity=".7"/>`);
  rows.forEach((x) => {
    const cells = series.map((s) => s.points.find((p) => p.x === x) ?? null);
    const nums = cells.map((p) => (p ? numOf(p) : null));
    const max = Math.max(0, ...nums.filter((v): v is number => v !== null).map(Math.abs));
    const texts = cells.map((p) => (p ? wrap(cellText(p, unit), colW - 20, size) : [""]));
    const labelLines = wrap(x, labelW - 12, FS.small);
    const h = Math.max(labelLines.length, ...texts.map((t, k) => (nums[k] !== null ? 2 : t.length))) * lineH + 14;
    parts.push(`<text x="0" y="${y + 20}" class="ch-cell" fill="${c.pal.axis}">${labelLines.map((l, k) => `<tspan x="0" dy="${k ? lineH : 0}">${esc(l)}</tspan>`).join("")}</text>`);
    cells.forEach((p, si) => {
      if (!p) return;
      const cx = labelW + si * colW + 8;
      const ref = refOf(p.ref);
      const v = nums[si];
      const shown = texts[si];
      parts.push(`<text x="${r1(cx)}" y="${y + 20}" class="ch-cell" fill="${c.pal.ink}">${shown.map((l, k) => `<tspan x="${r1(cx)}" dy="${k ? lineH : 0}">${esc(l)}</tspan>`).join("")}${ref ? `<tspan dx="4" fill="${colorOf(c.pal, si)}" font-size="${FS.tiny}" dy="-4">${esc(ref)}</tspan>` : ""}</text>`);
      if (v !== null && max > 0) {
        const bw = Math.max(2, (Math.abs(v) / max) * (colW - 28));
        parts.push(`<rect class="${c.anim ? "ch-grow is-x" : ""}" style="--i:${c.n}" x="${r1(cx)}" y="${y + 30}" width="${r1(bw)}" height="4" rx="2" fill="${colorOf(c.pal, si)}" opacity=".85"/>`);
      }
      point(c, cx + (colW - 16) / 2, y + 4, `${series[si].name} ${cellText(p, unit).slice(0, 18)}`, ref, `${series[si].name} ${x} ${cellText(p, unit)}`, 10, { w: colW - 16, h: h - 8 });
    });
    y += h;
    parts.push(`<line x1="0" x2="${c.W}" y1="${y}" y2="${y}" stroke="${c.pal.grid}"/>`);
  });
  return wrapSvg(c, y + 2, parts.join(""), fig.title);
}

/** 一块 figure → SVG。宽度给多少画多少（字号不跟着缩）；没有数的图交回一张空的小图 */
export function chartSvg(fig: ReportFigure, opt: ChartOptions = {}): string {
  const W = Math.max(280, Math.round(opt.width ?? 640));
  const key = `ch-${(fig.id || "f").replace(/[^\w-]/g, "_")}`;
  const c: Ctx = { pal: opt.palette ?? CSS_PALETTE, W, anim: opt.animate ?? true, key, tips: [], hits: [], css: [], n: 0 };
  // 横轴值一律当字（Rust 写进去时已经换成字，这里再兜一次）
  const series = (fig.series ?? []).filter((s) => s && Array.isArray(s.points)).map((s) => ({ ...s, points: s.points.map((p) => ({ ...p, x: String(p.x ?? "") })) }));
  const f = { ...fig, series };
  const any = series.some((s) => s.points.length > 0);
  if (!any) return wrapSvg(c, 40, `<line x1="0" x2="${W}" y1="20" y2="20" stroke="${c.pal.grid}"/>`, fig.title);
  if (fig.kind === "compare") return compareChart(f, c);
  const numeric = series.some((s) => s.points.some((p) => numOf(p) !== null));
  if (!numeric) return compareChart(f, c);
  if (fig.kind === "dot") return dotChart(f, c);
  return xyChart(f, c);
}

/** 单独成文件的一张图（导出 Word 时画成 PNG 用）：样式放进去、悬停的小签去掉、不放动效。页面上露在框外的字（最右边的横轴标签）
 * 在图片里会被裁掉，四边各留 `pad`。交回 SVG 和它的宽高（CSS 像素） */
export function standaloneSvg(fig: ReportFigure, palette: ChartPalette, width = 640, pad = 16): { svg: string; width: number; height: number } {
  const raw = chartSvg(fig, { palette, width, animate: false }).replace(/<g class="ch-tips">[\s\S]*<\/g><\/svg>$/, "</svg>").replace("<style>", `<style>${CHART_CSS}`);
  const head = /^<svg[^>]*>/.exec(raw)?.[0] ?? "";
  const num = (k: string) => Number(new RegExp(` ${k}="([\\d.]+)"`).exec(head)?.[1] ?? 0);
  const [W, H] = [(num("width") || width) + 2 * pad, (num("height") || width / 2) + 2 * pad];
  const open = head.replace(/ viewBox="[^"]*"/, ` viewBox="${-pad} ${-pad} ${W} ${H}"`).replace(/ width="[^"]*"/, ` width="${W}"`).replace(/ height="[^"]*"/, ` height="${H}"`);
  return { svg: open + raw.slice(head.length), width: W, height: H };
}
