// 外框的状态：在哪一屏、哪段对话、设置的哪一页……几屏之间互相跳都经过这里（App.tsx 提供）。
import { createContext, useContext } from "react";
import type { SkillId } from "@/shared/ipc";

/** report：一份调查报告（2.0.0 第 16 期，`nav.report` 是哪一份、哪一版） */
export type Screen = "chat" | "kb" | "lib" | "set" | "report";

/** 对话屏看的是什么：首页（null）、一段对话、还没有对话的一次调查或研究、一本书 */
export type ChatTarget =
  | null
  | { kind: "chat"; uid: string }
  | { kind: "ref"; skill: SkillId; ref: string; title: string }
  /** 打开一本解析好的书（概念研究）；在书里跑起一次研究时才建对话 */
  | { kind: "book"; text: string; title: string }
  /** 在这个项目里开新对话（对话历史组头的「＋」）：首页，发出去的第一句属于这个项目 */
  | { kind: "project"; project: string };

/** 设置的十三页（2.0.0 第 2 期加「项目」，第 14 期加「Agent」，第 15 期「Agent」是说明书、「技能」改叫「旧流程」；之后加「插件」） */
export type SetSection = "roles" | "projects" | "skills" | "agent" | "plugins" | "kb" | "keys" | "presets" | "usage" | "word" | "import" | "data" | "look";

/** 设置各页的名字，按枝桠上的顺序（设置页、⌘K 都从这里取） */
export const SET_PAGES: [SetSection, string][] = [
  ["roles", "角色"],
  ["projects", "项目"],
  ["skills", "旧流程"],
  ["agent", "Agent"],
  ["plugins", "插件"],
  ["kb", "知识库与检索"],
  ["keys", "API 接口"],
  ["presets", "模型预设"],
  ["usage", "用量与费用"],
  ["word", "Word 与引文"],
  ["import", "文献库"],
  ["data", "数据"],
  ["look", "外观"],
];

/** 等着填进输入框的（⌘K 选的提示词、设置 › 角色的「对话」）：下一个输入框拿走 */
export type Draft = { text?: string; role?: string };

/** 从别处跳进文献库：看某一条、待确认的补全 */
export type LibRequest = { kind: "item"; id: number } | { kind: "review" };

export type Nav = {
  screen: Screen;
  go: (s: Screen) => void;
  chat: ChatTarget;
  openChat: (t: ChatTarget) => void;
  setSection: SetSection;
  openSettings: (s: SetSection) => void;
  /** 知识库：哪个库、哪份材料、读到哪一段（空串：照旧） */
  kb: { uid: string | null; material: string | null; passage: number | null };
  openKb: (uid: string | null, material?: string | null, passage?: number | null) => void;
  /** 报告页：哪一份、看第几版（null 是最新的） */
  report: { uid: string; version: number | null } | null;
  openReport: (uid: string, version?: number | null) => void;
  /** 文献库：选中一条、看待确认的补全 */
  openLibrary: (r: LibRequest) => void;
  openItem: (id: number) => void;
  /** 对话历史的枝桠 */
  side: boolean;
  setSide: (v: boolean) => void;
  /** 文献库的标签树（两指往右滑叫出来） */
  tags: boolean;
  openPalette: () => void;
  /** 存进知识库：种子从 from 飞到顶栏的知识库图标 */
  seed: (from: Element | null) => void;
  /** 换配色：湖面波纹从 (x, y) 漾开（颜色从同一点洇开在 shared/theme 的 saveLook） */
  lake: (x: number, y: number) => void;
  say: (text: string) => void;
  /** 待填：输入框在就填进去；不在（别的屏、正停在 ASK 卡上）留着，输入框出来时拿走 */
  draft: Draft | null;
  compose: (d: Draft | null) => void;
};

export const NavContext = createContext<Nav | null>(null);

export function useNav(): Nav {
  const n = useContext(NavContext);
  if (!n) throw new Error("useNav 要在 App 里用");
  return n;
}

// 技能各做什么写在 docs/requirements.md，不上界面（decisions/0052）。/research 是读进技能 research:survey（Composer 的 HEADS，0069 §1）
export const SKILLS: { id: SkillId; cmd: string; name: string }[] = [
  { id: "concept", cmd: "/concept", name: "概念研究" },
  { id: "format", cmd: "/format", name: "排版" },
];

/** 对话头上的技能名 */
const SKILL_NAME: Record<SkillId, string> = { concept: "概念研究", format: "排版" };
export const skillName = (id: SkillId | null | undefined) => (id ? SKILL_NAME[id] : "对话");

/** 四个轮着用的颜色：角色头像的底色（R1：Pith 海蓝、伴读金、审稿人绯红、编辑珊瑚）、项目类型的圆点（Code、Work、Research） */
export const TONES = ["var(--color-accent)", "var(--color-gold)", "var(--color-second)", "var(--color-coral)"];
export const roleTone = (i: number) => TONES[i % TONES.length];

/** 路径里的家目录写成 ~ */
export const tilde = (p: string) => p.replace(/^\/Users\/[^/]+/, "~");

/** 「2 天前」「上周」这样的说法 */
export function when(iso: string): string {
  const d = new Date(iso);
  const days = Math.floor((Date.now() - d.getTime()) / 86400000);
  if (Number.isNaN(days)) return "";
  if (days <= 0) return "今天";
  if (days === 1) return "昨天";
  if (days < 7) return `${days} 天前`;
  if (days < 14) return "上周";
  return `${d.getMonth() + 1} 月 ${d.getDate()} 日`;
}

export function dateOf(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? "" : `${d.getMonth() + 1} 月 ${d.getDate()} 日`;
}
