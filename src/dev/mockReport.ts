// 仅开发用：报告的假后端（?mock，2.0.0 第 16 期，decisions/0069 §3、§5、§7）。规则在 Rust（src-tauri/src/report/）：
// 这里存的是原编号（[W3]、[P1]、[C1]），report_get 照出现的先后换成 [n] 和旁注；来源的等级、理由照可信度名单填（中国官方统计默认低一级）。
// 内容是合成的：网址都在 example 域名下，数字只为看样子。对话那条路（先问三题、派查和搜、算、写、审、改；追问「和日本比呢」加一节）在 mockChat。
import { TIER_NAME } from "@/report/text";
import type { ChatCite, ReportBlock, ReportDoc, ReportSource, ReportTier, ReportView, ResearchProducerKind, TrustRow } from "@/shared/ipc";

type Args = Record<string, unknown>;
const now = () => new Date().toISOString();
const ago = (h: number) => new Date(Date.now() - h * 3600000).toISOString();

// ---------- 可信度名单（设置 research.settings 的 trust） ----------

const DEFAULT_TIERS: Record<ResearchProducerKind, ReportTier> = {
  intl_org: "high",
  foreign_gov_stats: "high",
  academic: "high",
  independent_survey: "medium",
  platform_data: "medium",
  industry_report: "medium",
  commercial_media: "medium",
  cn_gov_stats: "low",
  cn_media: "low",
  self_media: "low",
  unknown: "low",
};
const LABEL: Record<ResearchProducerKind, [string, string]> = {
  intl_org: ["国际组织", "国际劳工组织、经合组织、世界银行、联合国机构等"],
  foreign_gov_stats: ["其他国家和地区的政府统计", "中国大陆以外的政府统计机构"],
  academic: ["学术研究", "同行评议的论文，高校、研究机构自己做的调查和估计"],
  independent_survey: ["独立调查机构、智库", "不隶属政府的调查机构、智库"],
  platform_data: ["招聘平台、企业的业务数据", "招聘平台、互联网平台、企业用自己的业务数据做的统计"],
  industry_report: ["企业、行业协会的报告", "企业、咨询公司、行业协会发布的报告"],
  commercial_media: ["其他市场化媒体", "简体中文以外的市场化媒体（繁体中文、外文）自己采访、统计出来的数字"],
  cn_gov_stats: ["中国政府官方统计", "国家统计局、地方统计局、人社部门等中国政府机构"],
  cn_media: ["简体中文媒体", "简体中文的媒体、门户、新闻网站，官方的、市场化的都算；它转述统计局的数也算这一类"],
  self_media: ["自媒体、个人、论坛", "自媒体、个人博客、论坛帖子"],
  unknown: ["看不出是谁统计的", "正文里看不出这个数是谁统计的"],
};
const tiers: Partial<Record<ResearchProducerKind, ReportTier>> = {};
const tierOf = (p: ResearchProducerKind) => tiers[p] ?? DEFAULT_TIERS[p];
const trustRows = (): TrustRow[] => (Object.keys(DEFAULT_TIERS) as ResearchProducerKind[]).map((p) => ({ producer: p, label: LABEL[p][0], hint: LABEL[p][1], tier: tierOf(p), default: DEFAULT_TIERS[p] }));
/** 程序照名单填的理由：是谁、为什么是这一档 */
const reasonOf = (p: ResearchProducerKind, why: string) => {
  const rule = tiers[p] ? "按站主改过的名单" : p === "cn_gov_stats" ? "按站主的名单默认降一级" : "按站主的名单";
  return `${rule}${why ? `；${why}` : ""}`;
};

// ---------- 证据账：原编号 → 那一段（合成的） ----------

type Evidence = Omit<ChatCite, "n"> & { producer?: ResearchProducerKind; title?: string; why?: string };
const day = "2026-12-05";
const LEDGER: Record<string, Evidence> = {
  W1: { kind: "网页", src: "上半年国民经济运行情况（示例页）", loc: `stats.example.gov · 第 4 段 · 取于 ${day}`, text: "16—24 岁人口城镇调查失业率：1 月 17.3%，3 月 19.6%，4 月 20.4%，5 月 20.8%，6 月 21.3%。", url: "https://stats.example.gov/2023/06/economy.html", producer: "cn_gov_stats", why: "原始发布" },
  W2: { kind: "网页", src: "关于暂停发布分年龄组失业率的说明（示例页）", loc: `stats.example.gov · 第 1 段 · 取于 ${day}`, text: "自 2023 年 8 月起暂停发布全国青年人等分年龄组失业率数据，待完善统计方法后再恢复。", url: "https://stats.example.gov/2023/08/notice.html", producer: "cn_gov_stats", why: "停发的说明" },
  W3: { kind: "网页", src: "青年失业率统计方法说明（示例页）", loc: `stats.example.gov · 第 2–3 段 · 取于 ${day}`, text: "自 2023 年 12 月起，青年失业率统计不再包含在校学生。全国城镇不含在校生的 16—24 岁劳动力失业率：2023 年 12 月 14.9%，2024 年 3 月 15.3%，8 月 18.8%，12 月 15.7%，2025 年 6 月 14.5%；2024 年各月平均 16.1%。", url: "https://stats.example.gov/2024/01/method.html", producer: "cn_gov_stats", why: "新口径的说明" },
  W4: { kind: "网页", src: "ILOSTAT: Youth unemployment rate（示例页）", loc: `ilostat.example.org · Definition · 取于 ${day}`, text: "Unemployed persons aged 15–24 as a percentage of the labour force aged 15–24. Students who are seeking and available for work are counted as unemployed.", url: "https://ilostat.example.org/youth-unemployment", producer: "intl_org", why: "国际通行的定义" },
  W5: { kind: "网页", src: "労働力調査 2024 年平均（示例页）", loc: `stat.example.go.jp · 表 3 · 取于 ${day}`, text: "15～24 歳の完全失業率は 4.0%（2024 年平均）。通学のかたわら仕事を探している者も失業者に含む。", url: "https://stat.example.go.jp/lfs/2024.html", producer: "foreign_gov_stats", why: "日本的原始发布" },
  W6: { kind: "网页", src: "在校生要不要算进失业率（示例页）", loc: `news.example.com · 第 6 段 · 取于 ${day}`, text: "研究者提醒，6 月是毕业季、12 月不是，拿旧口径的 6 月和新口径的 12 月比，会把口径的影响说大。", url: "https://news.example.com/2024/01/youth.html", producer: "commercial_media", why: "转述研究者的看法" },
  P1: { kind: "原文", src: "《劳动经济学》第 3 章（示例）", loc: "第 3 章 · 第 12 段 · 第 58 页", text: "失业率的分母是劳动力，不是人口；在校学生如果没有在找工作，本就不在劳动力里。把在校生整个剔掉，分子和分母都会变小。", producer: "academic", why: "知识库里的教材" },
  C1: { kind: "calc", src: "计算", loc: "C1", text: "14.9 − 21.3 = −6.4（个百分点）" },
  C2: { kind: "calc", src: "计算", loc: "C2", text: "18.8 − 14.9 = 3.9（个百分点）" },
  C3: { kind: "calc", src: "计算", loc: "C3", text: "16.1 − 4.0 = 12.1（个百分点）" },
};
const src = (ref: string): ReportSource => {
  const e = LEDGER[ref];
  const p = e.producer ?? "unknown";
  return { ref, title: e.src, url: e.url ?? null, producer: p, tier: tierOf(p), reason: "" };
};

// ---------- 三版报告（v1 写、v2 照「审」改一段、v3 追问「和日本比呢」加一节） ----------

const TITLE = "青年失业率怎么算";
const LINE: ReportBlock = {
  id: "b4",
  type: "figure",
  kind: "line",
  title: "16–24 岁城镇调查失业率",
  unit: "%",
  series: [
    { name: "旧口径（含在校生）", points: [{ x: "2023-01", y: 17.3, ref: "W1" }, { x: "2023-03", y: 19.6, ref: "W1" }, { x: "2023-04", y: 20.4, ref: "W1" }, { x: "2023-05", y: 20.8, ref: "W1" }, { x: "2023-06", y: 21.3, ref: "W1" }] },
    { name: "新口径（不含在校生）", points: [{ x: "2023-12", y: 14.9, ref: "W3" }, { x: "2024-03", y: 15.3, ref: "W3" }, { x: "2024-08", y: 18.8, ref: "W3" }, { x: "2024-12", y: 15.7, ref: "W3" }, { x: "2025-06", y: 14.5, ref: "W3" }] },
  ],
  note: "2023 年 7–11 月停发；12 月起不含在校生",
};

export function reportV1(): ReportDoc {
  return {
    title: TITLE,
    short: "现在公布的 16–24 岁失业率不含在校生[W3]，和 2023 年 6 月以前的 21.3%[W1] 不是一个数。中间停发了五个月[W2]；换口径后第一个月是 14.9%，比旧口径最后一个月低 6.4 个百分点[C1]，这个差大半是口径造成的，不是就业变好了[P1]。",
    blocks: [
      { id: "b1", type: "heading", text: "口径改过一次，停发过五个月" },
      { id: "b2", type: "para", text: "2023 年 8 月起暂停发布分年龄组的失业率[W2]，12 月恢复时换了口径：在校生不再算进劳动力[W3]。旧口径里，正在找工作的在校生会被算成失业，这也是国际上通行的算法[W4]。" },
      { id: "b3", type: "quote", text: "自 2023 年 12 月起，青年失业率统计不再包含在校学生。", ref: "W3" },
      LINE,
      { id: "b5", type: "heading", text: "两个口径能不能接起来" },
      { id: "b6", type: "para", text: "不能直接接。新口径把在找工作的在校生从分子和分母里一起拿掉[P1]，两条线中间的落差[C1]主要来自这一步。新口径自己内部能比：2024 年 8 月毕业季升到 18.8%，比上一年 12 月高 3.9 个百分点[C2]。" },
      { id: "b7", type: "table", head: ["", "旧口径", "新口径"], rows: [["在校生", "找工作的算进来[W4]", "不算[W3]"], ["最后 / 最早一个月", "2023-06：21.3%[W1]", "2023-12：14.9%[W3]"], ["毕业季高点", "21.3%（6 月）[W1]", "18.8%（8 月）[W3]"]] },
    ],
    sources: ["W1", "W2", "W3", "W4", "P1"].map(src),
    gaps: "没查到分省的新口径数据；也没有公布在校生占 16–24 岁劳动力的比例，所以算不出换口径拿掉了多少人。",
  };
}

/** 「审」挑出第二节把落差全算给口径，说过头了：改那一段、短答跟着改，多一条来源 */
export function reportV2(prev: ReportDoc): ReportDoc {
  return {
    ...prev,
    short: "现在公布的 16–24 岁失业率不含在校生[W3]，和 2023 年 6 月以前的 21.3%[W1] 不是一个数。中间停发了五个月[W2]；换口径后第一个月是 14.9%，比旧口径最后一个月低 6.4 个百分点[C1]，这个差里有口径的原因[P1]，也有季节的原因（6 月是毕业季）[W6]，不能读成就业变好了。",
    blocks: prev.blocks.map((b) =>
      b.id === "b6" ? { id: "b6", type: "para", text: "不能直接接。新口径把在找工作的在校生从分子和分母里一起拿掉[P1]；两条线中间的落差[C1]里有口径的部分，也有季节的部分：6 月是毕业季，12 月不是，拿旧口径的 6 月比新口径的 12 月会把落差说大[W6]。新口径自己内部能比：2024 年 8 月毕业季升到 18.8%，比上一年 12 月高 3.9 个百分点[C2]。" } : b,
    ),
    sources: [...prev.sources.map((s) => s.ref!), "W6"].map(src),
  };
}

/** 追问「和日本比呢」：加一节、一张对照图、两条要点 */
export function reportV3(prev: ReportDoc): ReportDoc {
  const add: ReportBlock[] = [
    { id: "b8", type: "heading", text: "和日本比" },
    { id: "b9", type: "para", text: "日本按 15–24 岁算，在找工作的学生也算进劳动力[W5]，和国际劳工组织的定义一致[W4]。2024 年平均 4.0%[W5]，比中国新口径的年均 16.1%[W3] 低 12.1 个百分点[C3]。中国的数去掉了在校生，口径反而更窄；按同一口径比，差距只会更大或持平，不会因为口径变小[P1]。" },
    {
      id: "b10",
      type: "figure",
      kind: "compare",
      title: "中日口径对照",
      series: [
        { name: "中国", points: [{ x: "年龄段", y: "16–24 岁" }, { x: "在校生", y: "不算（2023 年 12 月起）", ref: "W3" }, { x: "2024 年平均", y: 16.1, ref: "W3" }, { x: "发布", y: "每月，停发过五个月", ref: "W2" }] },
        { name: "日本", points: [{ x: "年龄段", y: "15–24 岁" }, { x: "在校生", y: "在找工作的算", ref: "W5" }, { x: "2024 年平均", y: 4.0, ref: "W5" }, { x: "发布", y: "每月" }] },
      ],
      unit: "%",
      note: "2024 年平均之差 12.1 个百分点（C3）",
    },
    { id: "b11", type: "list", items: ["日本多算一岁（15 岁），这一岁的人大多在上学，影响很小[W5]", "两国都用劳动力调查，不是登记失业[W4]"] },
  ];
  const at = prev.blocks.findIndex((b) => b.id === "b7");
  const blocks = [...prev.blocks.slice(0, at + 1), ...add, ...prev.blocks.slice(at + 1)];
  return {
    ...prev,
    short: `${prev.short}和日本比，日本 2024 年平均 4.0%[W5]，按的是更宽的口径，差距不是口径造成的[C3]。`,
    blocks,
    sources: [...prev.sources.map((s) => s.ref!), "W5"].map(src),
  };
}

// ---------- 存着的报告 ----------

/** legacyRun：迁过来的旧调查 uid（report_get 也认它） */
type Stored = { uid: string; conversation: string | null; title: string; legacyRun: string | null; versions: { version: number; createdAt: string; doc: ReportDoc }[] };
const reports = new Map<string, Stored>();
let seq = 0;

/** 写一版：没有就建（第 1 版），有了接着出一版；交回第几版 */
export function writeReport(uid: string | null, conversation: string | null, doc: ReportDoc, at = now()): { uid: string; version: number } {
  const id = uid ?? `rp${++seq}`;
  const r = reports.get(id) ?? (reports.set(id, { uid: id, conversation, title: doc.title, legacyRun: null, versions: [] }), reports.get(id)!);
  const version = r.versions.length + 1;
  r.versions.push({ version, createdAt: at, doc: structuredClone(doc) });
  r.title = doc.title;
  return { uid: id, version };
}
export const latestDoc = (uid: string) => reports.get(uid)?.versions.at(-1)?.doc ?? null;
export const reportOfChat = (conv: string) => [...reports.values()].find((r) => r.conversation === conv) ?? null;

// 一份从旧调查迁过来的（没有对话），知识库「随手存」里那张调查报告卡点开是它
export const SAMPLE_REPORT = "rp-sample";
{
  const v1 = reportV1();
  const v2 = reportV2(v1);
  writeReport(SAMPLE_REPORT, null, v1, ago(30));
  writeReport(SAMPLE_REPORT, null, v2, ago(29));
  writeReport(SAMPLE_REPORT, null, reportV3(v2), ago(5));
  reports.get(SAMPLE_REPORT)!.legacyRun = "RUN2";
}
/** 报告 uid 或旧调查的 uid */
const findReport = (uid: string) => reports.get(uid) ?? [...reports.values()].find((r) => r.legacyRun === uid);

/** 原编号换成 [n]：照短答、块、来源、没查到的先后编号；几个挤在一起的 [W1, W2] 拆开 */
function view(uid: string, version: number | null): ReportView {
  const r = findReport(uid);
  if (!r) throw "这份报告不在了。";
  const v = version === null ? r.versions.at(-1)! : r.versions.find((x) => x.version === version);
  if (!v) throw "没有这一版。";
  const doc = structuredClone(v.doc);
  const order: string[] = [];
  const num = (ref: string) => {
    if (!LEDGER[ref]) return null;
    if (!order.includes(ref)) order.push(ref);
    return order.indexOf(ref) + 1;
  };
  const text = (s: string) => s.replace(/\[((?:[PWC]\d+[\s,，、]*)+)\]/g, (_, inner: string) => inner.split(/[\s,，、]+/).filter(Boolean).map((x) => (num(x) ? `[${num(x)}]` : "")).join(""));
  // 和 Rust 的 render 一样：字段里的 ref 也换成 [n]，没有的是空字
  const ref = (x: unknown) => (typeof x === "string" && num(x) ? `[${num(x)}]` : "");
  doc.short = text(doc.short);
  doc.blocks = doc.blocks.map((b): ReportBlock => {
    switch (b.type) {
      case "heading":
      case "para":
        return { ...b, text: text(b.text) };
      case "quote":
        return { ...b, text: text(b.text), ref: ref(b.ref) };
      case "list":
        return { ...b, items: b.items.map(text) };
      case "table":
        return { ...b, head: b.head.map(text), rows: b.rows.map((row) => row.map(text)) };
      case "figure":
        return { ...b, note: b.note ? text(b.note) : b.note, series: b.series.map((s) => ({ ...s, points: s.points.map((p) => ({ ...p, ref: ref(p.ref) })) })) };
    }
  });
  // 「来源」一节照 Rust 的 render::SourceRow：没有原编号，n 是旁注的号
  const sources: ReportSource[] = doc.sources.map((s) => {
    const p = s.producer as ResearchProducerKind;
    const tier = tierOf(p);
    return { n: num(s.ref!), title: s.title, url: s.url ?? "", producer: p, label: LABEL[p][0], tier, tierLabel: TIER_NAME[tier], reason: reasonOf(p, LEDGER[s.ref!]?.why ?? "") };
  });
  doc.gaps = doc.gaps ? text(doc.gaps) : doc.gaps;
  const cites: ChatCite[] = order.map((k, i) => {
    const { producer: _p, why: _w, title: _t, ...c } = LEDGER[k];
    return { ...c, n: i + 1 };
  });
  return { uid: r.uid, title: r.title, conversation: r.conversation, versions: r.versions.map((x) => ({ version: x.version, createdAt: x.createdAt })), version: v.version, createdAt: v.createdAt, doc, cites, sources };
}

const fileOf = (title: string) => title.replace(/[\\/:*?"<>|]+/g, " ").trim();

export const reportHandlers: Record<string, (a: Args) => unknown> = {
  report_list: () =>
    [...reports.values()]
      .map((r) => ({ uid: r.uid, title: r.title, conversation: r.conversation, legacyRun: r.legacyRun, updatedAt: r.versions.at(-1)?.createdAt ?? "" }))
      .sort((a, b) => b.updatedAt.localeCompare(a.updatedAt)),
  report_get: ({ uid, version }) => view(String(uid), typeof version === "number" ? version : null),
  report_export: ({ uid, version, format, dir }) => {
    const r = findReport(String(uid));
    if (!r) throw "这份报告不在了。";
    return `${dir}/${fileOf(r.title)}（第 ${version} 版）.${format === "docx" ? "docx" : "md"}`;
  },
  // 前端拼好的 HTML：模拟的不写盘，留在 window.__mockReportHtml 里看
  report_save_html: ({ uid, version, html, dir }) => {
    const r = findReport(String(uid));
    if (!r) throw "这份报告不在了。";
    (globalThis as { __mockReportHtml?: string }).__mockReportHtml = String(html);
    return `${dir}/${fileOf(r.title)}（第 ${version} 版）.html`;
  },
  report_reveal: () => undefined,
  research_trust: () => trustRows(),
  research_trust_set: ({ producer, tier }) => {
    const p = producer as ResearchProducerKind;
    if (!(p in DEFAULT_TIERS)) throw "没有这一类来源。";
    if (tier === null || tier === undefined || tier === DEFAULT_TIERS[p]) delete tiers[p];
    else tiers[p] = tier as ReportTier;
    return trustRows();
  },
};
