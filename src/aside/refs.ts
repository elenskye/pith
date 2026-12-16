// 一次性的 AI 小窗（导图小窗、阅读器侧栏，3.4.0 第 6、8 期）共用的几件小规矩，不碰界面，单独放好测。

/** 回答里的原文编号 [P12]、[P12, P34]（模型偶尔写成 [P12/P34] 也认）换成 [1]、[2]（这一条里先出现的先编），交回换好的字和每个号对应的原文编号 */
export function numberRefs(text: string) {
  const refs: string[] = [];
  const out = text.replace(/\[(P\d+(?:\s*[,，、/]\s*P\d+)*)\]/g, (_, list: string) => list.split(/\s*[,，、/]\s*/).map((handle) => {
    let n = refs.indexOf(handle) + 1;
    if (!n) n = refs.push(handle);
    return `[${n}]`;
  }).join(""));
  return { text: out, refs };
}

/** ⌘J 只在焦点不在输入框时认 */
export function typing(target: EventTarget | null) {
  const el = target as { closest?: (s: string) => unknown; isContentEditable?: boolean } | null;
  return !!el?.isContentEditable || !!el?.closest?.("input, textarea, select, [contenteditable]:not([contenteditable=\"false\"])");
}

/** 一句收尾的样子（答完的不标） */
export const ENDING: Partial<Record<string, string>> = { stopped: "停了", budget: "月上限", refusal: "拒答", truncated: "截断", error: "出错", limit: "轮数上限", looping: "打转" };

const STEP_LABEL: Record<string, string> = { think: "思考", read: "读取", lib: "查看", search: "检索", web: "联网", save: "改图", compute: "计算" };
/** 状态行一格的名字：「x · 退回对话」那一格标「退回对话」 */
export const stepLabel = (step: { agent: string; text: string }) => step.text.endsWith(" · 退回对话") ? "退回对话" : STEP_LABEL[step.agent] ?? step.text;

/** 阅读器侧栏的宽：记在 localStorage */
export const asideKey = "pith.reader.ai.width";
export const asideMin = 300;
export const asideDefault = 360;

/** 侧栏宽多少：没存、坏了用默认；不窄于最小，不宽过窗口的一半（窗口本身很窄时就是最小） */
export function asideWidth(raw: string | number | null, viewport: number) {
  const n = typeof raw === "number" ? raw : Number.parseFloat(raw ?? "");
  const want = Number.isFinite(n) ? n : asideDefault;
  return Math.round(Math.max(asideMin, Math.min(want, viewport / 2)));
}

/** 正文给侧栏让出来以后还剩多少；少于这个就让侧栏浮在正文上（不挤） */
export const roomForText = 560;
export const asideOverlays = (viewport: number, width: number) => viewport - width < roomForText;

/** 选中的字一行带进输入框上面：空白压成一个，太长截断 */
export function quoteOf(text: string, max = 2000) {
  const one = text.replace(/\s+/g, " ").trim();
  return one.length > max ? one.slice(0, max) : one;
}

/** 回答里的一个原文编号该怎么打开：在眼前这一份里就跳过去，不然像导图小窗一样开原文面板。
 *  书：这本书或它的译本里的段落都算这一份（book.text 或 book.original.text 是这本书）；PDF：材料是这一份 */
export function refTarget(
  at: { material: string; book?: { text: string; original?: { text: string } | null } | null } | null,
  current: { material: string | null; text?: string | null },
): "here" | "panel" | "missing" {
  if (!at) return "missing";
  if (current.text) return at.book && (at.book.text === current.text || at.book.original?.text === current.text) ? "here" : "panel";
  return current.material && at.material === current.material ? "here" : "panel";
}

/** 书里眼前看得见的段落：段落的上下沿和视口的上下沿（同一套坐标），交回第一段和最后一段的序号；一段都看不见是 null */
export function visibleRange(rows: { seq: number; top: number; bottom: number }[], viewTop: number, viewBottom: number) {
  const seen = rows.filter((r) => r.bottom > viewTop && r.top < viewBottom).map((r) => r.seq);
  return seen.length ? { first: Math.min(...seen), last: Math.max(...seen) } : null;
}
