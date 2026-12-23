// 待办、问卷的样例（?mock）：⌘K 搜「搬家」「首页」。真的由 Rust 从 Markdown 解析（notes/form.rs）。
import type { FormItem, FormQuestion, NoteForm } from "@/shared/ipc";

let n = 0;
const item = (text: string, more: Partial<FormItem> = {}) => ({ item: { n: n++, depth: 0, on: false, text, due: null, detail: "", ...more } });
const group = (title: string, due: string | null, blocks: NoteForm["groups"][number]["blocks"]) => {
  const items = blocks.flatMap((b) => ("item" in b ? [b.item] : []));
  return { title, due, blocks, total: items.length, done: items.filter((i) => i.on).length };
};
const groups = [
  group("证件", "2027-01-10", [
    item("**问人事要不要清税**", { detail: "- 连最后一笔工资什么时候发一起问\n- 要书面答复，见 [[分工受市场范围限制]]" }),
    item("问学校注销日期、谁来办"),
    item("下载在读证明、实习证明、工资单", { on: true }),
    item("近 12 个月的账单", { depth: 1, on: true }),
    item("住址证明", { depth: 1, due: "2026-12-20" }),
  ]),
  group("银行甲", null, [
    { text: "> 长期保留" },
    item("测新号码能不能收验证码"),
    item("开电子账单，核对绑定的号码"),
    item("确认借记卡有效期、海外支付权限和几项自动扣款，过期的先换卡再改扣款方式"),
  ]),
  group("银行乙", null, [item("余额清零", { on: true }), item("开电子账单", { on: true }), { text: "不用专门去销户。" }]),
  group("回去以后", "2027-02-10", [item("实测漫游短信"), item("更新住址和税务资料")]),
];

let k = 0;
const ask = (title: string, kind: FormQuestion["ask"], more: Partial<FormQuestion>): FormQuestion =>
  ({ n: k++, title, ask: kind, max: null, hint: "", options: [], scale: [], rows: [], answer: "", ...more });
const opt = (text: string, detail = "", rec = false) => ({ text, detail, on: false, rec });
const pic = (d: string) => "```svg\n<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 160 80\" width=\"160\" height=\"80\"><rect x=\"1\" y=\"1\" width=\"158\" height=\"78\" rx=\"8\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\"/><path d=\"" + d + "\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"6\" stroke-linecap=\"round\"/></svg>\n```";
const row = (text: string, rec: number) => ({ text, cells: [0, 1, 2].map((i) => ({ on: false, rec: i === rec })) });

export const mockForms: Record<string, { title: string; form: NoteForm }> = {
  "Notes/搬家清单.md": { title: "搬家清单", form: { kind: "todo", due: "2027-01-29", submitted: null, groups, pages: [],
    done: groups.reduce((a, g) => a + g.done, 0), total: groups.reduce((a, g) => a + g.total, 0) } },
  "Notes/首页怎么排.md": { title: "首页怎么排", form: { kind: "survey", due: null, submitted: null, done: 0, total: 3, groups: [], pages: [
    { title: "布局", lead: "先看两题，都关于首屏。", note: "", questions: [
      ask("首屏放什么", "single", { hint: "打开 App 第一眼看到的。", options: [
        opt("输入框", `打开就能问，历史放到侧边。\n\n${pic("M40 52H120")}`, true),
        opt("最近的对话", `接着上次的聊，要问新的多点一下。\n\n${pic("M24 22H136M24 40H110M24 58H124")}`)] }),
      ask("要哪几样", "multi", { max: 2, options: [opt("导图", "", true), opt("报告"), opt("演示")] }),
    ] },
    { title: "取舍", lead: "", note: "", questions: [
      ask("哪些这次做", "matrix", { scale: ["这次", "以后", "不要"], rows: [row("搜索", 0), row("提醒", 1), row("换肤", 2)] }),
      ask("还有什么要避开的", "text", { hint: "可不填。" }),
    ] },
  ] } },
};
