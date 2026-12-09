// 仅开发用：设置 › Agent 说明书的假数据（?mock，2.0.0 第 15 期）。真的在 Rust 里从清单取（角色、子代理、循环、技能、提示词），这里只照样子写一份。
// 技能也在这里：说明书的卡片墙和输入框 / 单子（chat_skills）是同一份；自带的只看，复制一份成「你的」，你的和项目的能改，「＋」新建。
// 插件照后端 defaults/plugins/*/plugin.json 写；关掉的（pluginsOff）工具、技能、权限表那一组都跟着没有（plugin_set）。
import type { FlowNode, Handbook, HandbookCrew, HandbookPlugin, HandbookSkill, HandbookStation, HandbookTool, PresetSlot, Role, SkillFile } from "@/shared/ipc";
// 「调查」的流程图和技能照后端那两份文件（改了技能、图，mock 跟着变）
import researchPlugin from "../../src-tauri/defaults/plugins/research/.claude-plugin/plugin.json";
import surveyFile from "../../src-tauri/defaults/plugins/research/skills/survey/SKILL.md?raw";
import { presetLabel, slotLabel, slotPreset } from "./mockModel";
import { projects } from "./mockProject";

/** 没设预设的角色用的（后端 presets::DAILY） */
export const DAILY = "daily";

/** 主对话的工具箱（照后端 TOOLS 的名字，Toolbox::for_chat；不在项目里的那份），加装好的 engine 里读的几个（写的几个只在项目那份） */
const ENGINE_READS = ["pdf_read", "pdf_find", "txt_read", "word_read", "excel_read"];
/** 装好的 engine 里会交回新文件的几个（只在项目里的主对话，交回的文件写进项目，engines.rs） */
const ENGINE_WRITES = ["pdf_edit", "word_create", "word_edit", "excel_edit", "excel_create", "excel_format", "excel_sheet", "excel_chart", "excel_image", "excel_table", "word_math_edit", "word_comment", "word_revise", "word_compare", "word_clean", "word_table", "word_image", "word_fill", "word_note", "word_ref", "word_update"];
const MAIN_TOOLS = [
  "calculate", "ask_user", "deliver", "delegate", "update_plan", "conversation_read", "ask_role", "load_skill", "concept_start", "chat_preset", "project_init",
  "kb_search", "kb_read", "kb_add", "kb_place", "kb_stage",
  "library_search", "library_item", "library_update", "library_tag", "library_collect", "library_merge", "library_trash", "library_complete",
  "web_search", "web_fetch", "web_find", "report_write", "report_read", "source_rank",
  ...ENGINE_READS,
];
/** 项目里的那份（「编码」角色用）：没有 project_init，多项目的工具 */
const PROJECT_ONLY = ["list_directory", "read_file", "find_files", "search_text", "handoff_write", "takeover_read", "inbox_list", "inbox_plant", "propose_skill", "read_notebook", "write_file", "write_patch", "bash_run", "bash_background", "page_screenshot", "undo_round"];
const PROJECT_TOOLS = [...MAIN_TOOLS.filter((n) => n !== "project_init"), ...PROJECT_ONLY, ...ENGINE_WRITES];

/** plugin.json 的 pith.flow → 节点（和后端 plugins::parse_flow 一样：step 不写 skill 是第一个技能） */
type RawFlow = { step?: string; skill?: string; branch?: string; yes?: RawFlow[]; no?: RawFlow[]; back?: string };
const flowOf = (raw: RawFlow[] | undefined, plugin: string, first: string): FlowNode[] =>
  (raw ?? []).map((n): FlowNode =>
    n.step !== undefined
      ? { kind: "step", skill: `${plugin}:${n.skill ?? first}`, heading: n.step }
      : n.branch !== undefined
        ? { kind: "branch", label: n.branch, yes: flowOf(n.yes, plugin, first), no: flowOf(n.no, plugin, first) }
        : { kind: "back", to: n.back ?? "" },
  );

/** 插件（照 plugin.json：name、pith.title、icon（= 名字）、required、command、flow；固定的工具照 tools，引擎那几组照装好的 engine） */
const PLUGINS: Omit<HandbookPlugin, "enabled" | "auto">[] = [
  { name: "basic", title: "基础", icon: "basic", required: true, command: null, tools: [], skills: [], flow: [] },
  { name: "kb", title: "知识库", icon: "kb", required: true, command: null, tools: [], skills: [], flow: [] },
  { name: "library", title: "文献库", icon: "library", required: false, command: null, tools: [], skills: [], flow: [] },
  { name: "web", title: "联网", icon: "web", required: false, command: null, tools: [], skills: [], flow: [] },
  { name: "project", title: "项目", icon: "project", required: true, command: null, tools: [], skills: ["project:write-skill"], flow: [] },
  { name: "pdf", title: "PDF", icon: "pdf", required: false, command: null, tools: [], skills: [], flow: [] },
  { name: "files", title: "文件", icon: "files", required: false, command: null, tools: [], skills: [], flow: [] },
  { name: "word", title: "Word", icon: "word", required: false, command: null, tools: [], skills: [], flow: [] },
  { name: "excel", title: "表格", icon: "excel", required: false, command: null, tools: [], skills: [], flow: [] },
  { name: "research", title: "调查", icon: "research", required: false, command: "/research", tools: [], skills: ["research:survey"], flow: flowOf(researchPlugin.pith.flow as RawFlow[], "research", "survey") },
];
/** 花钱的、会写的（后端 handbook::effect_of：TOOLS 的 writes、PAID，引擎的照清单） */
const PAID = ["web_search", "delegate", "ask_role", "concept_start"];
const WRITES = ["kb_add", "kb_place", "kb_stage", "library_update", "library_tag", "library_collect", "library_merge", "library_trash", "library_complete", "report_write", "write_file", "write_patch", "apply_patch", "bash_run", "bash_background", "handoff_write", "inbox_plant", "undo_round", "chat_preset", "project_init"];
const effectOf = (name: string): HandbookTool["effect"] => (PAID.includes(name) ? "paid" : WRITES.includes(name) || ENGINE_WRITES.includes(name) ? "write" : "read");
/** 工具 → 插件（后端 TOOLS 的 plugin；引擎的照 engine 那一组） */
const PLUGIN_OF: Record<string, string> = {
  pdf_read: "pdf", pdf_find: "pdf", txt_read: "files", word_read: "word", excel_read: "excel",
  ...Object.fromEntries(ENGINE_WRITES.map((n) => [n, n.split("_")[0]])),
  ...Object.fromEntries(["kb_search", "kb_read", "kb_add", "kb_place", "kb_stage"].map((n) => [n, "kb"])),
  ...Object.fromEntries(["web_search", "web_fetch", "web_find"].map((n) => [n, "web"])),
  ...Object.fromEntries(["report_write", "report_read", "source_rank"].map((n) => [n, "research"])),
};
const pluginOf = (tool: string) => PLUGIN_OF[tool] ?? (tool.startsWith("library_") ? "library" : PROJECT_ONLY.includes(tool) ? "project" : "basic");
/** 关掉的插件（设置 agent.plugins.off） */
export const pluginsOff = new Set<string>();
/** 「自己决定用」关掉的技能（设置 agent.skills.manual，调用名） */
const manual = new Set<string>();
const on = (tool: string) => !pluginsOff.has(pluginOf(tool));

const t = (name: string, plugin: string): HandbookTool => ({ name, plugin, effect: effectOf(name) });
/** 子代理（Toolbox::subagent）那一份：只读的，不派、不列清单、不上网搜，没有项目和调查的 */
const SUB = [t("calculate", "basic"), t("kb_search", "kb"), t("kb_read", "kb"), t("library_search", "library"), t("library_item", "library"), t("web_fetch", "web"), t("web_find", "web"), t("pdf_read", "pdf"), t("pdf_find", "pdf"), t("txt_read", "files"), t("word_read", "word"), t("excel_read", "excel")];
const READ_PROJECT = ["list_directory", "read_file", "find_files", "search_text", "read_notebook"].map((n) => t(n, "project"));
/** slot 先写格子的键，交出去时照后端换成：slot 中文格名、preset 那一格选的预设 */
const CREW: (Omit<HandbookCrew, "slot" | "preset" | "presetLabel"> & { slot: PresetSlot })[] = [
  { kind: "find", name: "查", avatar: "look", slot: "find", tools: [t("calculate", "basic"), t("kb_search", "kb"), t("kb_read", "kb"), t("library_search", "library"), t("library_item", "library")], prompt: "你是「查」：只在站主自己的知识库和文献库里找。找到的每一段都带出处（哪份资料、哪一页哪一段、原话），找不到就说没找到。交一份短报告就走，不下结论。" },
  { kind: "search", name: "搜", avatar: "seek", slot: "find", tools: [t("calculate", "basic"), t("web_search", "web"), t("web_fetch", "web"), t("web_find", "web")], prompt: "你是「搜」：到网上找。官方、学术、媒体分头搜；取回的页存快照，原话照抄，标清来源和日期。不评价、不总结立场。" },
  { kind: "read", name: "读", avatar: "read", slot: "subagent", tools: SUB, prompt: "你是「读」：读整章、整本或几篇文献。按段落读原文，页码和段落号用工具给的，不背、不猜。交回要点和每个要点的原文位置。" },
  { kind: "review", name: "审", avatar: "check", slot: "review", tools: [...SUB, ...READ_PROJECT], prompt: "你是「审」：拿另一家模型的眼睛，对着原文或改动挑毛病。每条意见指到原文那一段或那一行；只给意见，改不改由派你来的角色定。" },
  { kind: "work", name: "工", avatar: "work", slot: "worker", tools: [...SUB, ...READ_PROJECT, t("write_file", "project"), t("write_patch", "project"), t("bash_run", "project")], prompt: "你是「工」：只改划给你的那几个文件。改之前先读，改完自己跑一遍检查，交回改了什么、跑的结果。" },
];

/** 七站照后端 chat/handbook.rs 的 LOOP：工具的 label 是工具名；engine 装好时「读」那一站列它读的几个 */
const LOOP: HandbookStation[] = [
  { id: "ask", name: "问", uses: [{ kind: "tool", id: "ask_user", label: "ask_user" }] },
  { id: "split", name: "拆", uses: [{ kind: "tool", id: "update_plan", label: "update_plan" }] },
  { id: "find", name: "找", uses: [{ kind: "crew", id: "find", label: "查" }, { kind: "crew", id: "search", label: "搜" }] },
  { id: "read", name: "读", uses: [{ kind: "crew", id: "read", label: "读" }, { kind: "tool", id: "kb_read", label: "kb_read" }, ...ENGINE_READS.filter((n) => n.endsWith("_read")).map((n) => ({ kind: "tool" as const, id: n, label: n }))] },
  { id: "review", name: "审", uses: [{ kind: "crew", id: "review", label: "审" }, { kind: "tool", id: "source_rank", label: "source_rank" }] },
  { id: "write", name: "写", uses: [{ kind: "role", id: "pith", label: "Picky" }, { kind: "tool", id: "deliver", label: "deliver" }, { kind: "tool", id: "report_write", label: "report_write" }] },
  { id: "keep", name: "留", uses: [{ kind: "feature", id: "kb", label: "知识库" }, { kind: "tool", id: "conversation_read", label: "conversation_read" }] },
];

/** 和后端一样：title 是 / 单子里写的，plugin 只有自带的有，projectName 交出去时照项目填；body 是正文（不带 `---` 头） */
type Skill = Omit<HandbookSkill, "projectName">;
const md = (_name: string, desc: string, steps: string[]) => `# ${desc}\n\n${steps.map((s, i) => `${i + 1}. ${s}`).join("\n")}\n`;
/** 插件 research 的技能：后端那一份去掉 `---` 头 */
const SURVEY = surveyFile.replace(/^---\n[\s\S]*?\n---\n+/, "").trim();

const skills: Skill[] = [
  { name: "project:write-skill", title: "写项目技能", plugin: "project", origin: "builtin", editable: false, icon: "", auto: true, description: "把这个项目里摸出来的做法写成一份项目技能", body: md("write-skill", "把做法写成项目技能", ["说清什么时候用", "写方法，不写步骤表", "给一段好的示范"]) },
  { name: "research:survey", title: "深度调研", plugin: "research", origin: "builtin", editable: false, icon: "", auto: true, description: "先问清楚，分头查和搜，算、写、审，交一份带出处的报告", body: SURVEY },
  { name: "cite-style", title: "引文格式", origin: "user", editable: true, icon: "bookmark", auto: true, description: "按 APA 第 7 版写参考文献", body: md("cite-style", "按 APA 第 7 版写参考文献", ["作者姓在前、名缩写", "年份放括号", "期刊名斜体"]) },
  { name: "weekly", title: "周记", origin: "user", editable: true, icon: "clock", auto: true, description: "把这一周读过的整理成一页", body: md("weekly", "一周读过的", ["列出这周种进知识库的", "每份一句话", "下周接着读什么"]) },
  { name: "merge-tables", title: "merge-tables", origin: "project", project: "pj-pith", editable: true, icon: "", auto: true, description: "合并两张问卷表，按学号对齐", body: md("merge-tables", "合并两张问卷表", ["读两张表的表头", "按学号合并", "数一遍人数"]) },
  { name: "club-notes", title: "读书会纪要", origin: "project", project: "pj-wn", editable: true, icon: "", auto: true, description: "读书会每次的纪要怎么写", body: md("club-notes", "读书会纪要", ["谁讲了哪一章", "争论的点和各自的出处", "下次读什么"]) },
];

const view = (s: Skill): HandbookSkill => {
  const out: HandbookSkill = structuredClone(s);
  if (s.origin === "project") out.projectName = projects.find((p) => p.uid === s.project)?.name;
  if (!out.plugin) delete out.plugin;
  return out;
};

/** plugin_set 交回整本说明书时用的角色（mockChat 注册它的那一份） */
let rolesNow: () => Role[] = () => [];
export function setRolesSource(get: () => Role[]) {
  rolesNow = get;
}

export function handbook(roles: Role[]): Handbook {
  return {
    roles: roles.map((r) => {
      const preset = r.model || DAILY;
      return { uid: r.uid, name: r.name, mark: r.mark, avatar: r.avatar || null, preset, presetLabel: presetLabel(preset), prompt: r.prompt, tools: (r.uid === "coding" ? PROJECT_TOOLS : MAIN_TOOLS).filter(on) };
    }),
    crew: CREW.map((c) => {
      const preset = slotPreset(c.slot);
      return { ...structuredClone(c), tools: c.tools.filter((x) => !pluginsOff.has(x.plugin)), slot: slotLabel(c.slot), preset, presetLabel: presetLabel(preset) };
    }),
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
    return handbook(rolesNow());
  },
  plugin_auto: ({ name, auto }) => {
    const p = PLUGINS.find((x) => x.name === name);
    if (!p) throw `没有叫 ${String(name)} 的插件。`;
    if (p.skills.length === 0) throw `「${p.title}」没有技能。`;
    for (const n of p.skills) {
      if (auto) manual.delete(n);
      else manual.add(n);
    }
    return handbook(rolesNow());
  },
  skill_auto: ({ name, auto }) => {
    if (String(name).includes(":")) throw `没有叫 ${String(name)} 的技能。`;
    if (auto) manual.delete(String(name));
    else manual.add(String(name));
    return handbook(rolesNow());
  },
  skill_icon: ({ name, icon }) => {
    const s = skills.find((x) => x.origin === "user" && x.name === name);
    if (!s) throw "这份技能不在了。";
    s.icon = String(icon ?? "");
    return handbook(rolesNow());
  },
  skill_delete: ({ name }) => {
    const i = skills.findIndex((s) => s.origin === "user" && s.name === name);
    if (i < 0) throw "这份技能不在了。";
    skills.splice(i, 1);
    manual.delete(String(name));
    return handbook(rolesNow());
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
      const description = text.split(/\n\s*\n/).map((x) => x.trim()).find((x) => x && !x.startsWith("#"))?.replace(/\s+/g, " ") ?? "";
      skills.push({ name: n, title: n, origin: "user", editable: true, icon: icon ? String(icon) : "", auto: true, description, body: text.trim() });
      return;
    }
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
    if (typeof icon === "string" && s.origin === "user") s.icon = icon;
  },
};
