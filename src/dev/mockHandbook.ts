// 仅开发用：设置 › Agent 说明书的假数据（?mock，2.0.0 第 15 期）。真的在 Rust 里从清单取（角色、子代理、循环、技能、提示词），这里只照样子写一份。
// 技能也在这里：说明书的卡片墙和输入框 / 单子（chat_skills）是同一份；自带的只看，复制一份成「你的」，你的和项目的能改。
import type { Handbook, HandbookCrew, HandbookSkill, HandbookStation, PresetSlot, Role, SkillFile } from "@/shared/ipc";
import { presetLabel, slotLabel, slotPreset } from "./mockModel";
import { projects } from "./mockProject";

/** 没设预设的角色用的（后端 presets::DAILY） */
export const DAILY = "daily";

const ROLE_TOOLS: Record<string, string[]> = {
  pith: ["ask_user", "update_plan", "delegate", "ask_role", "kb_search", "library_search", "web_search", "pdf_read", "cite", "compute", "kb_add", "library_tag", "chat_preset", "skill_load"],
  companion: ["ask_user", "kb_search", "kb_read", "pdf_read", "cite", "kb_add"],
  reviewer: ["kb_search", "pdf_find", "cite", "delegate"],
  editor: ["word_read", "word_edit", "cite", "kb_search"],
  coding: ["read_file", "write_file", "write_patch", "bash_run", "delegate", "update_plan"],
};

const t = (name: string, plugin: string) => ({ name, plugin });
/** slot 先写格子的键，交出去时照后端换成：slot 中文格名、slotKey 键、preset 那一格选的预设 */
const CREW: (Omit<HandbookCrew, "slot" | "slotKey" | "preset" | "presetLabel"> & { slot: PresetSlot })[] = [
  { kind: "find", name: "查", avatar: "look", slot: "find", tools: [t("kb_search", "kb"), t("kb_read", "kb"), t("library_search", "library"), t("library_get", "library")], prompt: "你是「查」：只在站主自己的知识库和文献库里找。找到的每一段都带出处（哪份资料、哪一页哪一段、原话），找不到就说没找到。交一份短报告就走，不下结论。" },
  { kind: "search", name: "搜", avatar: "seek", slot: "find", tools: [t("web_search", "web"), t("web_fetch", "web"), t("web_find", "web")], prompt: "你是「搜」：到网上找。官方、学术、媒体分头搜；取回的页存快照，原话照抄，标清来源和日期。不评价、不总结立场。" },
  { kind: "read", name: "读", avatar: "read", slot: "subagent", tools: [t("pdf_read", "pdf"), t("pdf_find", "pdf"), t("word_read", "word"), t("txt_read", "txt"), t("web_read", "web"), t("kb_read", "kb")], prompt: "你是「读」：读整章、整本或几篇文献。按段落读原文，页码和段落号用工具给的，不背、不猜。交回要点和每个要点的原文位置。" },
  { kind: "review", name: "审", avatar: "check", slot: "review", tools: [t("pdf_find", "pdf"), t("kb_read", "kb"), t("read_file", "project")], prompt: "你是「审」：拿另一家模型的眼睛，对着原文或改动挑毛病。每条意见指到原文那一段或那一行；只给意见，改不改由派你来的角色定。" },
  { kind: "work", name: "工", avatar: "work", slot: "worker", tools: [t("read_file", "project"), t("write_file", "project"), t("write_patch", "project"), t("bash_run", "project")], prompt: "你是「工」：只改划给你的那几个文件。改之前先读，改完自己跑一遍检查，交回改了什么、跑的结果。" },
];

const LOOP: HandbookStation[] = [
  { id: "ask", name: "问", uses: [{ kind: "feature", id: "ask_card", label: "ASK 卡" }, { kind: "role", id: "pith", label: "Picky" }] },
  { id: "split", name: "拆", uses: [{ kind: "tool", id: "update_plan", label: "任务清单" }] },
  { id: "find", name: "找", uses: [{ kind: "crew", id: "find", label: "查" }, { kind: "crew", id: "search", label: "搜" }, { kind: "feature", id: "bg", label: "后台" }] },
  { id: "read", name: "读", uses: [{ kind: "crew", id: "read", label: "读" }, { kind: "tool", id: "pdf_read", label: "读 PDF" }, { kind: "tool", id: "word_read", label: "读 Word" }, { kind: "tool", id: "txt_read", label: "读文字" }] },
  { id: "review", name: "审", uses: [{ kind: "crew", id: "review", label: "审" }, { kind: "feature", id: "evidence", label: "证据账" }] },
  { id: "write", name: "写", uses: [{ kind: "role", id: "pith", label: "Picky" }, { kind: "tool", id: "cite", label: "引用" }, { kind: "tool", id: "compute", label: "计算" }] },
  { id: "keep", name: "留", uses: [{ kind: "feature", id: "kb", label: "知识库" }, { kind: "tool", id: "kb_add", label: "种进知识库" }, { kind: "feature", id: "ref", label: "@ 旧对话" }] },
];

const PROMPTS: Handbook["prompts"] = [
  { id: "system", label: "系统", editable: false },
  { id: "compact", label: "压缩", editable: false },
  { id: "title", label: "标题", editable: false },
  { id: "organize", label: "/organize", editable: true },
];

/** 和后端一样：title 是 / 单子里写的，plugin 只有自带的有，projectName 交出去时照项目填；body 是正文（不带 `---` 头） */
type Skill = Omit<HandbookSkill, "projectName">;
const md = (_name: string, desc: string, steps: string[]) => `# ${desc}\n\n${steps.map((s, i) => `${i + 1}. ${s}`).join("\n")}\n`;
/** 插件 research 的技能（照 decisions/0069 §1 的样子写；真的在 src-tauri/defaults/plugins/research/skills/survey/SKILL.md） */
const SURVEY = `# 深度调研

站主问的是一个要查证的问题。交出去的是一份报告：短答在前，正文是判断加出处，图由数据画，来源按可信度排。

## 问
先用 ASK 卡问三件事：范围、口径和时间、拿来做什么。没问过就搜，工具会拒。

## 拆
把问题拆成三五个子问题，写进任务清单。

## 找
先派「查」翻站主的知识库和文献库，再派「搜」上网。官方的、学术的、媒体的分头找。

## 读
长的交「读」。数字只认原话里的，抄下位置。

## 审
写完派「审」，带上报告的编号，对着证据账核。改不改你定，改了就是下一版。

## 写
用 report_write 写块：heading、para、quote、list、table、figure。每个数带编号；图的每个点带 ref（段落、网页或计算的 Cn）。来源交给 source_rank 定等级。

不要的写法：「背景、现状、挑战、展望」；每段「综上所述」；没判断的罗列；编不出处。

好的短答：现在公布的 16–24 岁失业率不含在校生[W3]，和 2023 年 6 月以前的 21.3%[W1] 不是一个数。

好的正文：新口径把在找工作的在校生从分子和分母里一起拿掉[P1]，两条线中间的落差[C1]主要来自这一步。

## 留
报告自己种进知识库。站主追问时 report_read 再 report_write 的 edit：加一节、改一段、补一张图，不重跑。
`;

const skills: Skill[] = [
  { name: "project:write-skill", title: "写项目技能", plugin: "project", origin: "builtin", editable: false, description: "把这个项目里摸出来的做法写成一份项目技能", body: md("write-skill", "把做法写成项目技能", ["说清什么时候用", "写方法，不写步骤表", "给一段好的示范"]) },
  { name: "research:survey", title: "深度调研", plugin: "research", origin: "builtin", editable: false, description: "先问清楚，分头查和搜，算、写、审，交一份带出处的报告", body: SURVEY },
  { name: "concept:card", title: "概念卡", plugin: "concept", origin: "builtin", editable: false, description: "读一章，做概念卡和论证卡", body: md("card", "做概念卡", ["找出这一章立起来的概念", "每张卡写定义、来历、反例", "论证卡写前提和结论"]) },
  { name: "cite:check", title: "核引文", plugin: "cite", origin: "builtin", editable: false, description: "对着原文核每一条引文的页码和原话", body: md("check", "核引文", ["一条条找到原文那一页", "原话对不上就标出来", "页码用物理页码"]) },
  { name: "cite-style", title: "引文格式", origin: "user", editable: true, description: "按 APA 第 7 版写参考文献", body: md("cite-style", "按 APA 第 7 版写参考文献", ["作者姓在前、名缩写", "年份放括号", "期刊名斜体"]) },
  { name: "weekly", title: "周记", origin: "user", editable: true, description: "把这一周读过的整理成一页", body: md("weekly", "一周读过的", ["列出这周种进知识库的", "每份一句话", "下周接着读什么"]) },
  { name: "merge-tables", title: "merge-tables", origin: "project", project: "pj-pith", editable: true, description: "合并两张问卷表，按学号对齐", body: md("merge-tables", "合并两张问卷表", ["读两张表的表头", "按学号合并", "数一遍人数"]) },
  { name: "club-notes", title: "读书会纪要", origin: "project", project: "pj-wn", editable: true, description: "读书会每次的纪要怎么写", body: md("club-notes", "读书会纪要", ["谁讲了哪一章", "争论的点和各自的出处", "下次读什么"]) },
];

const view = (s: Skill): HandbookSkill => {
  const out: HandbookSkill = structuredClone(s);
  if (s.origin === "project") out.projectName = projects.find((p) => p.uid === s.project)?.name;
  if (!out.plugin) delete out.plugin;
  return out;
};

export function handbook(roles: Role[]): Handbook {
  return {
    roles: roles.map((r) => {
      const preset = r.model || DAILY;
      return { uid: r.uid, name: r.name, avatar: r.avatar || null, preset, presetLabel: presetLabel(preset), prompt: r.prompt, builtin: r.builtin, tools: ROLE_TOOLS[r.uid] ?? ["kb_search", "cite"] };
    }),
    crew: CREW.map((c) => {
      const preset = slotPreset(c.slot);
      return { ...structuredClone(c), slot: slotLabel(c.slot), slotKey: c.slot, preset, presetLabel: presetLabel(preset) };
    }),
    loop: structuredClone(LOOP),
    skills: skills.map(view),
    prompts: structuredClone(PROMPTS),
  };
}

/** 输入框 / 单子里的技能：自带的、站主的、这个项目的 */
export function skillFiles(project: string | null): SkillFile[] {
  return skills
    .filter((s) => s.origin !== "project" || (project && s.project === project))
    .map((s) => ({
      name: s.name,
      title: s.title,
      description: s.description,
      origin: s.origin === "builtin" ? `plugin:${s.plugin}` : s.origin,
      path: s.origin === "builtin" ? null : s.origin === "user" ? `skills/${s.name}/SKILL.md` : `.claude/skills/${s.name}/SKILL.md`,
    }));
}

/** 对话里提议的项目技能点了「存」 */
export function addProjectSkill(project: string | null, name: string, description: string, body: string) {
  if (!project || skills.some((s) => s.origin === "project" && s.project === project && s.name === name)) return;
  skills.push({ name, title: name, origin: "project", project, editable: true, description, body });
}

export const handbookHandlers: Record<string, (a: Record<string, unknown>) => unknown> = {
  skill_copy: ({ name }) => {
    const src = skills.find((s) => s.origin === "builtin" && s.name === name);
    if (!src) throw "没有这个自带的技能。";
    const base = src.name.split(":").pop()!;
    let n = base;
    for (let i = 2; skills.some((s) => s.origin === "user" && s.name === n); i++) n = `${base}-${i}`;
    const { plugin: _p, ...rest } = structuredClone(src);
    const made: Skill = { ...rest, name: n, origin: "user", editable: true };
    skills.push(made);
    return view(made);
  },
  skill_save: ({ origin, name, body, project }) => {
    const s = skills.find((x) => x.origin === origin && x.name === name && (origin !== "project" || x.project === project));
    if (origin === "builtin" || !s) throw origin === "builtin" ? "自带的技能改不了，先复制一份。" : "这份技能不在了。";
    if (!s.editable) throw "自带的技能改不了，先复制一份。";
    if (!String(body).trim()) throw "技能是空的。";
    // 和后端一样：正文不带头；带了 `---` 头就当整份，描述照头里的
    const text = String(body);
    const head = /^---\n([\s\S]*?)\n---\n?/.exec(text);
    s.body = head ? text.slice(head[0].length).replace(/^\n+/, "") : text;
    const d = head && /^description: (.*)$/m.exec(head[1])?.[1]?.trim();
    if (d) s.description = d;
  },
};
