// ?mock 的 Pith 工具矩阵、说明书和 Studio 技能。
import type { Handbook, HandbookSkill, HandbookStation, PermLevel, PithToolRow, PithToolsMatrix, SkillFile } from "@/shared/ipc";

import { recordSkill } from "./mockStudioLog.ts";

export const pithToolFamilies: PithToolsMatrix["families"] = [
  { slug: "pith", label: "Pith", seen: false, client: null },
  { slug: "claude", label: "Claude", seen: true, client: "Claude-AI" },
  { slug: "chatgpt", label: "ChatGPT", seen: false, client: null },
  { slug: "gemini", label: "Gemini", seen: false, client: null },
  { slug: "agy", label: "AGY", seen: false, client: null },
  { slug: "muse", label: "Muse", seen: false, client: null },
  { slug: "other", label: "其他", seen: false, client: null },
];
const PITH_TOOLS = [
  ["pith_save_note", "存笔记", 12],
  ["pith_save_skill", "存技能", 0],
  ["pith_skills", "读技能", 0],
  ["pith_save_chat", "存对话", 3],
  ["pith_activate", "激活脉", 0],
  ["pith_search", "搜 Studio 和原文", 28],
  ["pith_read", "读一个点", 9],
  ["pith_read_source", "读原文", 4],
  ["pith_library_search", "搜文献库", 0],
  ["pith_citation", "拿题录", 0],
  ["pith_merge_notes", "合并笔记", 0],
  ["pith_supersede", "标记取代", 0],
  ["pith_unsorted_chats", "列未整理的旧对话", 0],
  ["pith_map_search", "搜导图", 0],
  ["pith_map_read", "读导图", 0],
  ["pith_map_edit", "改导图", 0],
  ["pith_map_patch", "改导图节点", 0],
  ["pith_decks", "演示稿", 0],
  ["pith_deck_write", "写演示稿件", 0],
  ["pith_deck_readback", "读回演示稿", 0],
  ["pith_deck_publish", "交稿", 0],
  ["pith_deck_style", "演示样式", 0],
  ["pith_report_write", "写报告", 0],
  ["pith_report_check", "核对报告", 0],
  ["pith_report_readback", "读回报告", 0],
  ["pith_report_typeset", "排版报告", 0],
  ["pith_report_bibtex", "报告导出 .bib", 0],
  ["pith_report_fork", "建提交稿", 0],
  ["pith_report_round", "开送检轮次", 0],
  ["pith_report_templates", "报告模板", 0],
  ["pith_format_spec", "排版规范", 0],
  ["pith_format_plan", "排版计划", 0],
  ["pith_format_apply", "应用排版", 0],
  ["pith_library_item", "看条目", 0],
  ["pith_library_list", "盘点文献库", 0],
  ["pith_annotations", "看标注", 0],
  ["pith_web_search", "联网搜", 0],
  ["pith_web_fetch", "取网页", 0],
  ["pith_web_find", "在网页里找", 0],
  ["pith_web_paper", "取论文信息", 0],
  ["pith_web_citations", "查引用关系", 0],
  ["pith_web_paper_pdf", "取论文全文", 0],
  ["pith_web_crawl", "爬网站", 0],
  ["pith_web_map", "列网址", 0],
  ["pith_library_update", "改条目", 0],
  ["pith_library_tag", "加减标签", 0],
  ["pith_library_collect", "放进集合", 0],
  ["pith_library_merge", "合并重复", 0],
  ["pith_library_trash", "移进回收站", 0],
  ["pith_library_complete", "补全条目", 0],
  ["pith_library_add", "加文献", 0],
  ["pith_lab_read", "读实验", 0],
  ["pith_lab_write", "写实验", 0],
] as const;

const CHAT_WRITES = [["chat_preset", "换预设"], ["project_init", "起项目"], ["deck_draft", "改演示草稿"]] as const;
const ENGINE_READS = ["pdf_read", "pdf_find", "txt_read", "word_read", "excel_read"];
const LIBRARY_WRITES = new Set(["pith_library_update", "pith_library_tag", "pith_library_collect", "pith_library_merge", "pith_library_trash", "pith_library_complete", "pith_library_add"]);
const AUTO = new Set([...LIBRARY_WRITES, "chat_preset", "pith_save_note", "pith_save_skill", "pith_save_chat", "pith_merge_notes", "pith_supersede", "pith_map_edit", "pith_map_patch", "pith_lab_write", "pith_report_write", "pith_report_typeset", "pith_report_bibtex", "pith_report_fork", "pith_report_round", "deck_draft", "pith_deck_write", "pith_deck_publish", "pith_deck_style"]);
const ASK_ONLY = new Set(["project_init", "pith_format_spec", "pith_format_plan", "pith_format_apply", "pith_report_templates"]);

const PAID = new Set(["pith_web_search", "pith_web_paper", "pith_web_citations", "pith_web_paper_pdf", "pith_web_crawl", "pith_web_map"]);
const tools: PithToolRow[] = PITH_TOOLS.map(([name, title, calls]) => ({
  name, title, paid: PAID.has(name),
  cells: pithToolFamilies.map(({ slug: family }) => ({
    family,
    enabled: family === "pith" ? name !== "pith_save_chat" && name !== "pith_library_list" : !PAID.has(name) && name !== "pith_map_patch" && !LIBRARY_WRITES.has(name),
    calls: family === "claude" ? calls : 0,
    ...(family === "pith" && (AUTO.has(name) || ASK_ONLY.has(name)) ? {
      level: name === "pith_save_chat" ? "never" : AUTO.has(name) ? "auto" : "ask",
      auto: AUTO.has(name),
    } : {}),
  })),
}));
const chat: PithToolRow[] = CHAT_WRITES.map(([name, title]) => ({
  name, title, paid: false, cells: [{ family: "pith", enabled: true, calls: 0, level: AUTO.has(name) ? "auto" : "ask", auto: AUTO.has(name) }],
}));

/** 七类，和后端 pith_tools/access.rs 的 GROUPS、group_of 一样分：按名字的前缀，剩下的是脉 */
const GROUPS = ["脉", "对话和技能", "文献库", "导图", "报告和排版", "联网", "实验"];
const CHAT_GROUP = ["pith_save_chat", "pith_unsorted_chats", "pith_save_skill", "pith_skills", "chat_preset", "project_init"];
const groupOf = (name: string) =>
  CHAT_GROUP.includes(name) ? 1
  : name.startsWith("pith_library_") || name === "pith_citation" || name === "pith_annotations" ? 2
  : name.startsWith("pith_map_") ? 3
  : name.startsWith("pith_report_") || name.startsWith("pith_format_") || name.startsWith("pith_deck") || name === "deck_draft" ? 4
  : name.startsWith("pith_web_") ? 5
  : name.startsWith("pith_lab_") ? 6
  : 0;

export function pithToolsMatrix(command: string): PithToolsMatrix {
  const rows = [...tools, ...chat];
  const groups = GROUPS.map((title, i) => ({ title, tools: rows.filter((row) => groupOf(row.name) === i) }));
  return structuredClone({ families: pithToolFamilies, groups, command, args: ["--mcp"] });
}

export function setPithTool(family: unknown, tool: unknown, value: unknown) {
  const cell = [...tools, ...chat].find((row) => row.name === tool)?.cells.find((cell) => cell.family === family);
  if (!cell) throw "找不到这个客户端或工具。";
  if (cell.level) {
    if (value !== "never" && value !== "ask" && value !== "auto") throw "这件工具要选一档。";
    if (value === "auto" && !cell.auto) throw "做了不能撤销，不能设成直接做。";
    cell.level = value;
    cell.enabled = value !== "never";
  } else {
    if (typeof value !== "boolean") throw "这件工具只有开关。";
    cell.enabled = value;
  }
}

export function levelOf(tool: string): PermLevel {
  return [...tools, ...chat].find((row) => row.name === tool)?.cells[0].level ?? "ask";
}

const LOOP: HandbookStation[] = [
  { id: "ask", name: "问", uses: [{ kind: "tool", id: "ask_user", label: "ask_user" }] },
  { id: "split", name: "拆", uses: [{ kind: "tool", id: "update_plan", label: "update_plan" }] },
  { id: "find", name: "找", uses: [{ kind: "tool", id: "pith_search", label: "pith_search" }, { kind: "tool", id: "pith_library_search", label: "pith_library_search" }] },
  { id: "read", name: "读", uses: [{ kind: "tool", id: "pith_read_source", label: "pith_read_source" }, ...ENGINE_READS.filter((n) => n.endsWith("_read")).map((n) => ({ kind: "tool" as const, id: n, label: n }))] },
  { id: "keep", name: "留", uses: [{ kind: "tool", id: "pith_save_note", label: "pith_save_note" }, { kind: "tool", id: "pith_report_write", label: "pith_report_write" }] },
];


const manual = new Set<string>();
const skills: HandbookSkill[] = [
  { name: "pith-format", title: "照规范排版", editable: true, icon: "ruler", auto: true, description: "照存好的规范一步排完论文", body: "# 照规范排版\n\n用 pith_format_apply 一步排出副本，额外要求写进 extra。" },
  { name: "pith-format-spec", title: "提炼排版规范", editable: true, icon: "ruler", auto: true, description: "把学校、期刊的排版要求转成能反复用的规范", body: "# 提炼排版规范\n\n用 pith_format_spec 读规范文档、存要求清单。" },
  { name: "pith-curate", title: "整理 Studio", editable: true, icon: "", auto: true, description: "整理笔记和旧对话", body: "# 整理 Studio\n\n用 pith_search 核对已有笔记。" },
  { name: "pith-deai", title: "去 AI 腔", editable: true, icon: "pen", auto: true, description: "在提交稿里删套话、改固定句式", body: "# 去 AI 腔\n\n用 pith_report_fork 建提交稿，每改完一章用 pith_report_check 核对。" },
  { name: "pith-dedup", title: "降重", editable: true, icon: "scissors", auto: true, description: "在提交稿里补引用、改写转述的段落", body: "# 降重\n\n用 pith_report_fork 建提交稿，每改完一章用 pith_report_check 核对。" },
  { name: "pith-empirical", title: "做实证研究", editable: true, icon: "chart", auto: true, description: "从研究设计到论文里的数字", body: "# 做实证研究\n\n脚本把数字写进 metrics.json，稿子里写占位符，用 pith_report_check 核对。" },
  { name: "pith-forms", title: "待办和问卷", editable: true, icon: "list", auto: true, description: "写能勾的待办、能填的问卷", body: "# 待办和问卷\n\n用 pith_save_note 存，头部写 form。" },
  { name: "pith-lab", title: "做小实验", editable: true, icon: "tube", auto: true, description: "把抽象的机制做成能动手调的小实验", body: "# 做小实验\n\n先判断该不该做，再用 pith_lab_write 写。" },
  { name: "pith-lit-review", title: "写文献综述", editable: true, icon: "bookmark", auto: true, description: "从检索、入库到对比表和综述章", body: "# 写文献综述\n\n用 pith_library_add 入库，每格都带出处。" },
  { name: "pith-maps", title: "画导图", editable: true, icon: "map", auto: true, description: "新建或修改导图", body: "# 画导图\n\n用 pith_map_read 读现有画布。" },
  { name: "pith-review", title: "修报告", editable: true, icon: "", auto: true, description: "核对报告稿件", body: "# 修报告\n\n用 pith_report_readback 核对 Word 中的改动。" },
  { name: "pith-scripts", title: "存脚本", editable: true, icon: "", auto: true, description: "会复用的脚本放 Scripts/", body: "# 存脚本\n\n一个脚本一个文件夹，带一份说明。" },
  { name: "pith-survey", title: "调研报告", editable: false, icon: "", auto: true, description: "调研报告原生模板", body: "# 调研报告\n\n用 pith_report_templates 查看模板。" },
  { name: "pith-thesis", title: "毕业论文", editable: false, icon: "", auto: true, description: "毕业论文原生模板", body: "# 毕业论文\n\n用 pith_report_templates 查看模板。" },
  { name: "cite-style", title: "引文格式", editable: true, icon: "bookmark", auto: true, description: "按 APA 第 7 版写参考文献", body: "# 参考文献\n\n作者姓在前，名缩写。" },
  { name: "weekly", title: "周记", editable: true, icon: "clock", auto: true, description: "把这一周读过的整理成一页", body: "# 周记\n\n列出这周读过的原文，每份写一句。" },
];

/** 对峙 Hook 开着（agent_confront_set 改它，mockIpc.ts） */
let confront = true;
export function setConfront(on: unknown) {
  confront = on !== false;
}

export function handbook(): Handbook {
  return {
    loop: structuredClone(LOOP),
    skills: skills.map((s) => ({ ...s, auto: !manual.has(s.name) })),
    confront,
  };
}

export function skillFiles(): SkillFile[] {
  return skills.map(({ name, title, description, icon }) => ({ name, title, description, icon, path: `${name}/SKILL.md` }));
}

function logSkill(before: HandbookSkill | undefined, after: HandbookSkill | undefined) {
  const name = (after ?? before)!.name;
  const previous = before && { ...before };
  const saved = after && { ...after };
  if (JSON.stringify(previous) === JSON.stringify(saved)) return;
  recordSkill(name, previous ? saved ? "update" : "delete" : "save", () => {
    const i = skills.findIndex((s) => s.name === name);
    if (JSON.stringify(skills[i]) !== JSON.stringify(saved)) throw new Error(`后来又改过：${name}/SKILL.md`);
    if (previous) {
      if (i < 0) skills.push(previous);
      else skills[i] = previous;
    } else skills.splice(i, 1);
  });
}

export const handbookHandlers: Record<string, (a: Record<string, unknown>) => unknown> = {
  skill_auto: ({ name, auto }) => {
    if (!skills.some((s) => s.name === name)) throw `没有叫 ${String(name)} 的技能。`;
    if (auto) manual.delete(String(name));
    else manual.add(String(name));
    return handbook();
  },
  skill_icon: ({ name, icon }) => {
    const s = skills.find((x) => x.name === name);
    if (!s) throw "这份技能不在了。";
    if (!s.editable) throw "原生模板的技能改不了。";
    const before = { ...s };
    s.icon = String(icon ?? "");
    logSkill(before, s);
    return handbook();
  },
  skill_delete: ({ name }) => {
    const i = skills.findIndex((s) => s.name === name);
    if (i < 0) throw "这份技能不在了。";
    if (!skills[i].editable) throw "原生模板的技能改不了。";
    logSkill(skills[i], undefined);
    skills.splice(i, 1);
    manual.delete(String(name));
    return handbook();
  },
  skill_save: ({ name, body, create, icon }) => {
    const ICONS = ["lens", "scale", "pen", "chart", "bookmark", "bulb", "talk", "list", "clock", "map", "ruler", "scissors", "mail", "compass", "tube", "flag"];
    if (icon && !ICONS.includes(String(icon))) throw `没有「${String(icon)}」这个图标。`;
    if (create) {
      // 和后端一样：名字小写、空格换成 -，校验；同名的已经有了报错
      const n = String(name).trim().toLowerCase().replace(/[\s_]/g, "-");
      if (!/^[a-z0-9]([a-z0-9-]{0,62}[a-z0-9])?$/.test(n)) throw `技能的名字「${String(name).trim()}」不行：只能用小写字母、数字和 -，最长 64 个。`;
      if (skills.some((s) => s.name === n)) throw `已经有一份叫「${n}」的技能。`;
      const text = String(body);
      if (!text.trim()) throw "技能是空的。";
      const description = text.split(/\n\s*\n/).map((x) => x.trim()).find((x) => x && !x.startsWith("#"))?.replace(/\s+/g, " ") ?? "";
      skills.push({ name: n, title: n, editable: true, icon: icon ? String(icon) : "", auto: true, description, body: text.trim() });
      logSkill(undefined, skills.at(-1));
      return;
    }
    const s = skills.find((x) => x.name === name);
    if (!s) throw "这份技能不在了。";
    if (!s.editable) throw "原生模板的技能改不了。";
    if (!String(body).trim()) throw "技能是空的。";
    const before = { ...s };
    // 和后端一样：正文不带头；带了 `---` 头就当整份，描述照头里的
    const text = String(body);
    const head = /^---\n([\s\S]*?)\n---\n?/.exec(text);
    s.body = head ? text.slice(head[0].length).replace(/^\n+/, "") : text;
    const d = head && /^description: (.*)$/m.exec(head[1])?.[1]?.trim();
    if (d) s.description = d;
    if (typeof icon === "string") s.icon = icon;
    logSkill(before, s);
  },
};
