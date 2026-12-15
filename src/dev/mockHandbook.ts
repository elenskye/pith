// 仅开发用：设置 › Agent 说明书的假数据（?mock，2.0.0 第 15 期）。真的在 Rust 里从清单取（循环、插件、技能），这里只照样子写一份。
// 技能也在这里：说明书的卡片墙和输入框 / 单子（chat_skills）是同一份；自带的只看，复制一份成「你的」，你的和项目的能改，「＋」新建。
// 插件照后端 defaults/plugins/*/plugin.json 写；关掉的（pluginsOff）工具、技能、权限表那一组都跟着没有（plugin_set）。
import type { Handbook, HandbookPlugin, HandbookSkill, HandbookStation, HandbookTool, SkillFile } from "@/shared/ipc";
import { projects } from "./mockProject";

/** 主对话的工具箱（照后端 TOOLS 的名字，Toolbox::for_chat；不在项目里的那份），加装好的 engine 里读的几个（写的几个只在项目那份） */
const ENGINE_READS = ["pdf_read", "pdf_find", "txt_read", "word_read", "excel_read"];
/** 装好的 engine 里会交回新文件的几个（只在项目里的主对话，交回的文件写进项目，engines.rs） */
const ENGINE_WRITES = ["pdf_edit", "word_create", "word_edit", "excel_edit", "excel_create", "excel_format", "excel_sheet", "excel_chart", "excel_image", "excel_table", "word_math_edit", "word_comment", "word_revise", "word_compare", "word_clean", "word_table", "word_image", "word_fill", "word_note", "word_ref", "word_update"];
/** 3.4.0 起：对话自留的几件 + Pith 自有工具（pith_*，和 MCP 同一套；这里只列插件里写着的） */
const MAIN_TOOLS = [
  "calculate", "ask_user", "update_plan", "conversation_read", "chat_preset", "project_init",
  "pith_search", "pith_read_source",
  "pith_library_search", "pith_library_item", "pith_library_update", "pith_library_tag", "pith_library_collect", "pith_library_merge", "pith_library_trash", "pith_library_complete",
  "pith_web_search", "pith_web_fetch", "pith_web_find",
  "pith_format_spec", "pith_format_plan", "pith_format_apply",
  ...ENGINE_READS,
];
/** 项目里才有的工具 */
const PROJECT_ONLY = ["list_directory", "read_file", "find_files", "search_text", "read_notebook", "undo_round"];

/** 插件（照 plugin.json：name、pith.title、icon（= 名字）、required；固定的工具照 tools，引擎那几组照装好的 engine） */
const PLUGINS: Omit<HandbookPlugin, "enabled" | "auto">[] = [
  { name: "basic", title: "基础", icon: "basic", required: true, tools: [], skills: [] },
  { name: "kb", title: "原文", icon: "kb", required: true, tools: [], skills: [] },
  { name: "library", title: "文献库", icon: "library", required: false, tools: [], skills: [] },
  { name: "web", title: "联网", icon: "web", required: false, tools: [], skills: [] },
  { name: "project", title: "项目", icon: "project", required: true, tools: [], skills: ["project:write-skill"] },
  { name: "pdf", title: "PDF", icon: "pdf", required: false, tools: [], skills: [] },
  { name: "files", title: "文件", icon: "files", required: false, tools: [], skills: [] },
  { name: "word", title: "Word", icon: "word", required: false, tools: [], skills: [] },
  { name: "excel", title: "表格", icon: "excel", required: false, tools: [], skills: [] },
  { name: "format", title: "排版", icon: "format", required: false, tools: [], skills: ["format:extract", "format:plan", "format:apply"] },
];
/** 会写的（后端 handbook::effect_of：TOOLS 的 writes，引擎的照清单） */
const WRITES = ["pith_library_update", "pith_library_tag", "pith_library_collect", "pith_library_merge", "pith_library_trash", "pith_library_complete", "undo_round", "chat_preset", "project_init", "pith_format_spec", "pith_format_plan", "pith_format_apply"];
/** 花钱的（Pith 自有工具清单里按次计费的） */
const PAID = ["pith_web_search"];
const effectOf = (name: string): HandbookTool["effect"] => (PAID.includes(name) ? "paid" : WRITES.includes(name) || ENGINE_WRITES.includes(name) ? "write" : "read");
/** 工具 → 插件（后端 TOOLS 的 plugin；引擎的照 engine 那一组） */
const PLUGIN_OF: Record<string, string> = {
  pdf_read: "pdf", pdf_find: "pdf", txt_read: "files", word_read: "word", excel_read: "excel",
  ...Object.fromEntries(ENGINE_WRITES.map((n) => [n, n.split("_")[0]])),
  ...Object.fromEntries(["pith_search", "pith_read_source"].map((n) => [n, "kb"])),
  ...Object.fromEntries(["pith_web_search", "pith_web_fetch", "pith_web_find"].map((n) => [n, "web"])),
  ...Object.fromEntries(["pith_format_spec", "pith_format_plan", "pith_format_apply"].map((n) => [n, "format"])),
};
const pluginOf = (tool: string) => PLUGIN_OF[tool] ?? (tool.startsWith("pith_library_") ? "library" : PROJECT_ONLY.includes(tool) ? "project" : "basic");
/** 关掉的插件（设置 agent.plugins.off） */
export const pluginsOff = new Set<string>();
/** 「自己决定用」关掉的技能（设置 agent.skills.manual，调用名） */
const manual = new Set<string>();

const t = (name: string, plugin: string): HandbookTool => ({ name, plugin, effect: effectOf(name) });
/** 几站照后端 chat/handbook.rs 的 LOOP：工具的 label 是工具名；engine 装好时「读」那一站列它读的几个 */
const LOOP: HandbookStation[] = [
  { id: "ask", name: "问", uses: [{ kind: "tool", id: "ask_user", label: "ask_user" }] },
  { id: "split", name: "拆", uses: [{ kind: "tool", id: "update_plan", label: "update_plan" }] },
  { id: "find", name: "找", uses: [{ kind: "tool", id: "pith_search", label: "pith_search" }, { kind: "tool", id: "pith_library_search", label: "pith_library_search" }] },
  { id: "read", name: "读", uses: [{ kind: "tool", id: "pith_read_source", label: "pith_read_source" }, ...ENGINE_READS.filter((n) => n.endsWith("_read")).map((n) => ({ kind: "tool" as const, id: n, label: n }))] },
  { id: "keep", name: "留", uses: [{ kind: "feature", id: "kb", label: "原文" }, { kind: "tool", id: "conversation_read", label: "conversation_read" }] },
];

/** 和后端一样：title 是 / 单子里写的，plugin 只有自带的有，projectName 交出去时照项目填；body 是正文（不带 `---` 头） */
type Skill = Omit<HandbookSkill, "projectName">;
const md = (_name: string, desc: string, steps: string[]) => `# ${desc}\n\n${steps.map((s, i) => `${i + 1}. ${s}`).join("\n")}\n`;

const skills: Skill[] = [
  { name: "project:write-skill", title: "写项目技能", plugin: "project", origin: "builtin", editable: false, icon: "", auto: true, description: "把这个项目里摸出来的做法写成一份项目技能", body: md("write-skill", "把做法写成项目技能", ["说清什么时候用", "写方法，不写步骤表", "给一段好的示范"]) },
  { name: "format:extract", title: "提炼排版规范", plugin: "format", origin: "builtin", editable: false, icon: "", auto: true, description: "从学校或期刊规范文档提炼结构化排版规范", body: md("extract", "提炼排版规范", ["读规范文档", "逐条核对摘录并保存"]) },
  { name: "format:plan", title: "生成排版计划", plugin: "format", origin: "builtin", editable: false, icon: "", auto: true, description: "分析论文结构并生成文档排版计划", body: md("plan", "生成排版计划", ["先看结构与片段", "拿不准取指定段全文", "保存计划并看预览"]) },
  { name: "format:apply", title: "应用排版与报告", plugin: "format", origin: "builtin", editable: false, icon: "", auto: true, description: "按计划排版论文副本并输出报告", body: md("apply", "应用排版与报告", ["核对计划预览", "应用并产出新文件与报告"]) },
  { name: "cite-style", title: "引文格式", origin: "user", editable: true, icon: "bookmark", auto: true, description: "按 APA 第 7 版写参考文献", body: md("cite-style", "按 APA 第 7 版写参考文献", ["作者姓在前、名缩写", "年份放括号", "期刊名斜体"]) },
  { name: "weekly", title: "周记", origin: "user", editable: true, icon: "clock", auto: true, description: "把这一周读过的整理成一页", body: md("weekly", "一周读过的", ["列出这周读过的原文", "每份一句话", "下周接着读什么"]) },
  { name: "merge-tables", title: "merge-tables", origin: "project", project: "pj-pith", editable: true, icon: "", auto: true, description: "合并两张问卷表，按学号对齐", body: md("merge-tables", "合并两张问卷表", ["读两张表的表头", "按学号合并", "数一遍人数"]) },
  { name: "club-notes", title: "读书会纪要", origin: "project", project: "pj-wn", editable: true, icon: "", auto: true, description: "读书会每次的纪要怎么写", body: md("club-notes", "读书会纪要", ["谁讲了哪一章", "争论的点和各自的出处", "下次读什么"]) },
];

const view = (s: Skill): HandbookSkill => {
  const out: HandbookSkill = structuredClone(s);
  if (s.origin === "project") out.projectName = projects.find((p) => p.uid === s.project)?.name;
  if (!out.plugin) delete out.plugin;
  return out;
};

export function handbook(): Handbook {
  return {
    loop: structuredClone(LOOP),
    plugins: PLUGINS.map((p) => ({ ...structuredClone(p), enabled: !pluginsOff.has(p.name), auto: p.skills.every((n) => !manual.has(n)), tools: [...MAIN_TOOLS, ...PROJECT_ONLY, ...ENGINE_WRITES].filter((n) => pluginOf(n) === p.name).map((n) => t(n, p.name)) })),
    skills: skills.map((s) => ({ ...view(s), auto: s.origin === "project" || !manual.has(s.name) })),
  };
}

/** 输入框 / 单子里的技能：自带的、站主的、这个项目的 */
export function skillFiles(project: string | null): SkillFile[] {
  return skills
    .filter((s) => s.origin !== "project" || (project && s.project === project))
    .filter((s) => !s.plugin || !pluginsOff.has(s.plugin))
    .map((s) => ({
      name: s.name,
      title: s.title,
      description: s.description,
      origin: s.origin === "builtin" ? `plugin:${s.plugin}` : s.origin,
      path: s.origin === "builtin" ? null : s.origin === "user" ? `skills/${s.name}/SKILL.md` : `.claude/skills/${s.name}/SKILL.md`,
      icon: s.icon,
    }));
}

/** 对话里提议的项目技能点了「存」 */
export function addProjectSkill(project: string | null, name: string, description: string, body: string) {
  if (!project || skills.some((s) => s.origin === "project" && s.project === project && s.name === name)) return;
  skills.push({ name, title: name, origin: "project", project, editable: true, icon: "", auto: true, description, body });
}

/** 站主的技能改之前拍的快照（和后端一样只管站主的；skills_undo 撤回上一回） */
const shots: Skill[][] = [];
const shoot = () => shots.push(structuredClone(skills.filter((s) => s.origin === "user")));

export const handbookHandlers: Record<string, (a: Record<string, unknown>) => unknown> = {
  skill_copy: ({ name }) => {
    const src = skills.find((s) => s.origin === "builtin" && s.name === name);
    if (!src) throw "没有这个自带的技能。";
    const base = src.name.split(":").pop()!;
    let n = base;
    for (let i = 2; skills.some((s) => s.origin === "user" && s.name === n); i++) n = `${base}-${i}`;
    const { plugin: _p, ...rest } = structuredClone(src);
    const made: Skill = { ...rest, name: n, origin: "user", editable: true, icon: "", auto: true };
    skills.push(made);
    return view(made);
  },
  plugin_set: ({ name, enabled }) => {
    const p = PLUGINS.find((x) => x.name === name);
    if (!p) throw `没有叫 ${String(name)} 的插件。`;
    if (p.required && !enabled) throw `「${p.title}」关不了。`;
    if (enabled) pluginsOff.delete(p.name);
    else pluginsOff.add(p.name);
    return handbook();
  },
  plugin_auto: ({ name, auto }) => {
    const p = PLUGINS.find((x) => x.name === name);
    if (!p) throw `没有叫 ${String(name)} 的插件。`;
    if (p.skills.length === 0) throw `「${p.title}」没有技能。`;
    for (const n of p.skills) {
      if (auto) manual.delete(n);
      else manual.add(n);
    }
    return handbook();
  },
  skill_auto: ({ name, auto }) => {
    if (String(name).includes(":")) throw `没有叫 ${String(name)} 的技能。`;
    if (auto) manual.delete(String(name));
    else manual.add(String(name));
    return handbook();
  },
  skill_icon: ({ name, icon }) => {
    const s = skills.find((x) => x.origin === "user" && x.name === name);
    if (!s) throw "这份技能不在了。";
    s.icon = String(icon ?? "");
    return handbook();
  },
  skills_undo: () => {
    const last = shots.pop();
    if (!last) throw "没有能撤销的。";
    const others = skills.filter((s) => s.origin !== "user");
    skills.splice(0, skills.length, ...others, ...last);
    return { done: true, count: 1, changed: [] };
  },
  skill_delete: ({ name }) => {
    const i = skills.findIndex((s) => s.origin === "user" && s.name === name);
    if (i < 0) throw "这份技能不在了。";
    shoot();
    skills.splice(i, 1);
    manual.delete(String(name));
    return handbook();
  },
  skill_save: ({ origin, name, body, project, create, icon }) => {
    const ICONS = ["lens", "scale", "pen", "chart", "bookmark", "bulb", "talk", "list", "clock", "map", "ruler", "scissors", "mail", "compass", "tube", "flag"];
    if (icon && !ICONS.includes(String(icon))) throw `没有「${String(icon)}」这个图标。`;
    if (create) {
      // 和后端一样：名字小写、空格换成 -，校验；同名的已经有了报错
      const n = String(name).trim().toLowerCase().replace(/[\s_]/g, "-");
      if (!/^[a-z0-9]([a-z0-9-]{0,62}[a-z0-9])?$/.test(n)) throw `技能的名字「${String(name).trim()}」不行：只能用小写字母、数字和 -，最长 64 个。`;
      if (skills.some((s) => s.origin === "user" && s.name === n)) throw `已经有一份叫「${n}」的技能。`;
      const text = String(body);
      if (!text.trim()) throw "技能是空的。";
      shoot();
      const description = text.split(/\n\s*\n/).map((x) => x.trim()).find((x) => x && !x.startsWith("#"))?.replace(/\s+/g, " ") ?? "";
      skills.push({ name: n, title: n, origin: "user", editable: true, icon: icon ? String(icon) : "", auto: true, description, body: text.trim() });
      return;
    }
    const s = skills.find((x) => x.origin === origin && x.name === name && (origin !== "project" || x.project === project));
    if (origin === "builtin" || !s) throw origin === "builtin" ? "自带的技能改不了，先复制一份。" : "这份技能不在了。";
    if (!s.editable) throw "自带的技能改不了，先复制一份。";
    if (!String(body).trim()) throw "技能是空的。";
    if (s.origin === "user") shoot();
    // 和后端一样：正文不带头；带了 `---` 头就当整份，描述照头里的
    const text = String(body);
    const head = /^---\n([\s\S]*?)\n---\n?/.exec(text);
    s.body = head ? text.slice(head[0].length).replace(/^\n+/, "") : text;
    const d = head && /^description: (.*)$/m.exec(head[1])?.[1]?.trim();
    if (d) s.description = d;
    if (typeof icon === "string" && s.origin === "user") s.icon = icon;
  },
};
