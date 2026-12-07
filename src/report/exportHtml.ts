// 报告导出成一页 HTML（2.0.0 第 16 期，decisions/0069 §5）：前端拼，后端 report_save_html 只管存。
// 图用报告页同一个 chartSvg，变量换成当时配色量好的值、不放动效（打印、截图时线和点都在）；字块照回答那一套 Markdown（chat/markdown 的 segments）写成 HTML；
// 编号 [n] 链到页尾的注（旁注那几样：出处、位置、原话；计算是式子和结果）。整页自带样式，不连网、没有脚本。
import type { ChatCite, ReportBlock, ReportView } from "@/shared/ipc";
import { segments } from "../chat/markdown.ts";
import { CHART_CSS, chartSvg, esc, type ChartPalette } from "./chart.ts";
import { blockMarkdown, sortSources, sourceWhy, TIER_NAME, webUrl } from "./text.ts";
import { tokens } from "../vendor/pith/tokens.ts";

/** 字号：方案 pith 的字号阶（导出的页读不到 pith.css，取 tokens.ts 的值） */
const T = tokens.scale.text;

/** 页面的几种色（导出时量好的值） */
export type PageColors = { page: string; surface: string; text: string; text2: string; muted: string; line: string; accent: string; second: string };

const PAGE_SLOTS: Record<keyof PageColors, string> = {
  page: "--color-page",
  surface: "--color-surface",
  text: "--color-text",
  text2: "--color-text-2",
  muted: "--color-text-4",
  line: "--color-line",
  accent: "--color-accent-text",
  second: "--color-second",
};
const PAGE_FALLBACK: PageColors = { page: "#f6f5f1", surface: "#fcfbf7", text: "#353534", text2: "#4a4a46", muted: "#72706d", line: "#e3e3e0", accent: "#00758f", second: "#960462" };

/** 照 get（读 CSS 变量）量出页面的色；读不到的用纸与海的亮色 */
export function resolvePage(get: (name: string) => string): PageColors {
  const out = { ...PAGE_FALLBACK };
  for (const k of Object.keys(PAGE_SLOTS) as (keyof PageColors)[]) out[k] = get(PAGE_SLOTS[k]).trim() || PAGE_FALLBACK[k];
  return out;
}

/** 一行里的 **加粗**、*斜体*、`代码`、[n]、[字](网址)（和 MarkdownView 的 Inline 同一套） */
export function inlineHtml(text: string): string {
  return text
    .split(/(`[^`]+`|\[\d+\]|\*\*[^*]+\*\*|\[[^\]]+\]\(https?:\/\/[^\s)]+\)|(?<![*\w])\*[^*\s][^*]*\*(?![*\w]))/g)
    .map((p) => {
      const link = /^\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)$/.exec(p);
      if (link) return `<a href="${esc(link[2])}">${esc(link[1])}</a>`;
      const code = /^`([^`]+)`$/.exec(p);
      if (code) return `<code>${esc(code[1])}</code>`;
      const ref = /^\[(\d+)\]$/.exec(p);
      if (ref) return `<sup class="ref"><a href="#n${ref[1]}">${ref[1]}</a></sup>`;
      const bold = /^\*\*([^*]+)\*\*$/.exec(p);
      if (bold) return `<strong>${esc(bold[1])}</strong>`;
      const em = /^\*([^*]+)\*$/.exec(p);
      if (em) return `<em>${esc(em[1])}</em>`;
      return esc(p);
    })
    .join("");
}

/** 一段 Markdown → HTML（小标题、列表、引文、表格、段落） */
export function markdownHtml(md: string): string {
  return segments(md)
    .map((s) => {
      switch (s.kind) {
        case "head":
          return s.level >= 3 ? `<h3>${inlineHtml(s.text)}</h3>` : `<h2>${inlineHtml(s.text)}</h2>`;
        case "rule":
          return "<hr>";
        case "code":
          return `<pre><code>${esc(s.lines.join("\n"))}</code></pre>`;
        case "quote":
          return `<blockquote>${s.lines.map(inlineHtml).join("<br>")}</blockquote>`;
        case "list": {
          const tag = s.ordered ? "ol" : "ul";
          return `<${tag}>${s.items.map((t) => `<li>${inlineHtml(t)}</li>`).join("")}</${tag}>`;
        }
        case "table":
          return `<div class="tbl"><table>${s.head ? `<thead><tr>${s.head.map((c) => `<th>${inlineHtml(c)}</th>`).join("")}</tr></thead>` : ""}<tbody>${s.rows.map((r) => `<tr>${r.map((c) => `<td>${inlineHtml(c)}</td>`).join("")}</tr>`).join("")}</tbody></table></div>`;
        case "p":
          return `<p>${s.lines.map(inlineHtml).join("<br>")}</p>`;
      }
    })
    .join("\n");
}

function blockHtml(b: ReportBlock, palette: ChartPalette): string {
  if (b.type !== "figure") return markdownHtml(blockMarkdown(b));
  const unit = b.unit && b.kind !== "compare" ? `<span class="unit">${esc(b.unit)}</span>` : "";
  return `<figure><figcaption>${esc(b.title)}${unit}</figcaption>${chartSvg(b, { palette, width: 680, animate: false })}${b.note ? `<p class="fig-note">${inlineHtml(b.note)}</p>` : ""}</figure>`;
}

const dots = (t: string) => (t === "high" ? "●●●" : t === "medium" ? "●●○" : "●○○");

function noteHtml(c: ChatCite): string {
  const kind = c.kind === "calc" ? "计算" : c.kind;
  // 计算的出处就是「计算」，不再写一遍
  const url = webUrl(c.url);
  const src = c.src === kind ? "" : url ? `<a href="${esc(url)}">${esc(c.src)}</a>` : esc(c.src);
  return `<li id="n${c.n}"><span class="k">${esc(kind)}</span> ${src}${c.loc ? ` <span class="loc">${esc(c.loc)}</span>` : ""}${c.text ? `<q>${esc(c.text)}</q>` : ""}</li>`;
}

/** 整页 HTML（一个文件）：标题、第几版、短答、正文、来源（按等级）、没查到的、注 */
export function reportHtml(view: ReportView, palette: ChartPalette, colors: PageColors): string {
  const d = view.doc;
  const v = view.versions.find((x) => x.version === view.version);
  const date = v?.createdAt ? v.createdAt.slice(0, 10) : "";
  const sources = sortSources(view.sources?.length ? view.sources : d.sources);
  const cites = [...(view.cites ?? [])].sort((a, b) => a.n - b.n);
  const c = colors;
  const css = `
* { box-sizing: border-box; }
body { margin: 0; background: ${c.page}; color: ${c.text}; font: 400 ${T.body}/1.9 "Newsreader", "Noto Serif SC", "Songti SC", Georgia, serif; }
article { max-width: 720px; margin: 0 auto; padding: 56px 28px 80px; }
h1 { margin: 0; font-size: ${T.title}; line-height: 1.22; font-weight: 600; letter-spacing: -.01em; }
.ver { margin: 10px 0 0; font: 400 ${T.ui}/1.5 "Lato", "Noto Sans SC", "PingFang SC", sans-serif; color: ${c.muted}; }
.short { margin: 26px 0 8px; font-size: ${T.head}; line-height: 1.75; color: ${c.text}; }
h2 { margin: 34px 0 0; font-size: ${T.head}; font-weight: 600; }
h3 { margin: 26px 0 0; font-size: ${T.body}; font-weight: 600; }
p { margin: 14px 0 0; color: ${c.text}; }
ul, ol { margin: 12px 0 0; padding-left: 1.4em; }
blockquote { margin: 16px 0 0; padding-left: 14px; border-left: 1.5px solid ${c.accent}; font-style: italic; color: ${c.text2}; }
sup.ref { font: 700 ${T.tiny}/1 "Lato", sans-serif; }
sup.ref a, a { color: ${c.accent}; text-decoration: none; }
a:hover { text-decoration: underline; }
code { font: ${T.ui}/1.5 ui-monospace, Menlo, monospace; }
.tbl { margin-top: 14px; overflow-x: auto; }
table { width: 100%; border-collapse: collapse; font-size: ${T.item}; line-height: 1.6; color: ${c.text2}; }
th { padding: 6px 10px; border-bottom: 1.5px solid ${c.line}; font: 700 ${T.small}/1.4 "Lato", "Noto Sans SC", sans-serif; letter-spacing: .04em; text-align: left; }
td { padding: 8px 10px; border-bottom: 1px solid ${c.line}; vertical-align: top; }
figure { margin: 26px 0 0; }
figcaption { margin-bottom: 10px; font: 700 ${T.ui}/1.4 "Lato", "Noto Sans SC", sans-serif; letter-spacing: .03em; color: ${c.text2}; }
figcaption .unit { margin-left: 8px; font-weight: 400; color: ${c.muted}; }
.fig-note { margin-top: 6px; font: 400 ${T.small}/1.6 "Lato", "Noto Sans SC", sans-serif; color: ${c.muted}; }
.lbl { margin: 44px 0 0; padding-top: 14px; border-top: 1px solid ${c.line}; font: 700 ${T.tiny}/1 "Lato", "Noto Sans SC", sans-serif; letter-spacing: .12em; color: ${c.muted}; }
.src, .notes { margin: 10px 0 0; padding: 0; list-style: none; }
.src li { display: grid; grid-template-columns: 44px 1fr; gap: 2px 10px; padding: 10px 0; border-bottom: 1px solid ${c.line}; font-size: ${T.item}; line-height: 1.5; }
.src .t { font: 400 ${T.tiny}/1.9 "Lato", sans-serif; letter-spacing: .08em; color: ${c.accent}; }
.src .t.low { color: ${c.second}; }
.src .why { grid-column: 2; font: 400 ${T.ui}/1.5 "Lato", "Noto Sans SC", sans-serif; color: ${c.muted}; }
.gaps { color: ${c.text2}; }
.notes li { padding: 8px 0; border-bottom: 1px solid ${c.line}; font: 400 ${T.ui}/1.6 "Lato", "Noto Sans SC", sans-serif; color: ${c.text2}; }
.notes .k { display: inline-block; min-width: 2.4em; font-weight: 700; color: ${c.second}; }
.notes .loc { color: ${c.muted}; }
.notes q { display: block; margin-top: 4px; font: italic 400 ${T.item}/1.6 "Newsreader", "Noto Serif SC", serif; color: ${c.text2}; quotes: none; }
:target { background: ${c.surface}; }
${CHART_CSS}`;
  const body = [
    `<h1>${esc(d.title || view.title)}</h1>`,
    `<p class="ver">第 ${view.version} 版${date ? ` · ${esc(date)}` : ""}</p>`,
    d.short ? `<p class="short">${inlineHtml(d.short)}</p>` : "",
    ...d.blocks.map((b) => blockHtml(b, palette)),
    sources.length
      ? `<p class="lbl">来源</p><ol class="src">${sources
          .map((s) => `<li><span class="t ${esc(s.tier)}" title="${TIER_NAME[s.tier] ?? ""}">${dots(s.tier)}</span><span>${s.n ? `<sup class="ref"><a href="#n${s.n}">${s.n}</a></sup> ` : ""}${webUrl(s.url) ? `<a href="${esc(webUrl(s.url)!)}">${esc(s.title)}</a>` : esc(s.title)}</span>${sourceWhy(s) ? `<span class="why">${esc(sourceWhy(s))}</span>` : ""}</li>`)
          .join("")}</ol>`
      : "",
    d.gaps?.trim() ? `<p class="lbl">没查到</p><div class="gaps">${markdownHtml(d.gaps)}</div>` : "",
    cites.length ? `<p class="lbl">注</p><ol class="notes">${cites.map(noteHtml).join("")}</ol>` : "",
  ]
    .filter(Boolean)
    .join("\n");
  return `<!DOCTYPE html>\n<html lang="zh-CN">\n<head>\n<meta charset="utf-8">\n<meta name="viewport" content="width=device-width, initial-scale=1">\n<title>${esc(d.title || view.title)}</title>\n<style>${css}</style>\n</head>\n<body>\n<article>\n${body}\n</article>\n</body>\n</html>\n`;
}
