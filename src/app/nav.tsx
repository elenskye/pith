// 外框的状态：在哪一屏、哪段对话、设置的哪一页……几屏之间互相跳都经过这里（App.tsx 提供）。
import { createContext, useContext } from "react";
import type { ChatCommand, LocalGraph, PassageAt, SkillId } from "@/shared/ipc";

export type Screen = "chat" | "mai" | "map" | "lab" | "lib" | "set";

export type MaiRequest = { focus?: string; lit?: string[]; local?: LocalGraph; uid?: string };
export type BookLanding = { unit: number; seq?: number; translation?: string };
export type BookTarget = { kind: "book"; text: string; title: string; request: number; landing?: BookLanding };

/** 对话屏看的是什么：首页（null）、一段对话、一本书 */
export type ChatTarget =
  | null
  | { kind: "chat"; uid: string }
  /** 打开一本解析好的书；问这本书时才建对话 */
  | BookTarget
  /** 在这个项目里开新对话（对话历史组头的「＋」）：首页，发出去的第一句属于这个项目 */
  | { kind: "project"; project: string };

/** 设置的一段（3.4.1 起一页里能有几段，页顶切换；以前一段就是一页，id 照旧） */
export type SetSection = "agent" | "skills" | "kb" | "keys" | "cli" | "engine-tools" | "pith-tools" | "presets" | "usage" | "word" | "import" | "data" | "look";

/** 设置的一页：枝桠上的名字、页里的几段（id · 名字）。只有一段的页不显示切换 */
type SetPage = { name: string; parts: [SetSection, string][] };

/** 设置各页，按枝桠上的顺序（设置页、⌘K 都从这里取） */
export const SET_PAGES: SetPage[] = [
  { name: "Agent", parts: [["agent", "做事"], ["skills", "技能"]] },
  { name: "模型", parts: [["keys", "API 接口"], ["presets", "模型预设"]] },
  { name: "用量", parts: [["usage", "用量"]] },
  { name: "工具", parts: [["pith-tools", "Pith 工具"], ["engine-tools", "引擎工具"], ["cli", "命令行工具"]] },
  { name: "文献库", parts: [["import", "文献库"], ["word", "Word 与引文"]] },
  { name: "数据", parts: [["data", "数据"], ["kb", "检索"]] },
  { name: "外观", parts: [["look", "外观"]] },
];

/** 这一段在哪一页 */
export const setPageOf = (s: SetSection): SetPage => SET_PAGES.find((p) => p.parts.some(([id]) => id === s)) ?? SET_PAGES[0];

/** 等着填进输入框的（⌘K 选的提示词）：下一个输入框拿走 */
/** command：填进输入框的命令（项目选择器的「＋」填 /init） */
export type Draft = { text?: string; command?: ChatCommand };

/** 从别处跳进文献库：看某一条、待确认的补全 */
export type LibRequest = { kind: "item"; id: number } | { kind: "review" };

export type Nav = {
  screen: Screen;
  go: (s: Screen) => void;
  chat: ChatTarget;
  openChat: (t: ChatTarget) => void;
  openMai: (request?: MaiRequest) => void;
  /** 记下这张并进入导图页，调用前先确认打开请求仍有效。name 是 Maps/ 下的文件夹名。 */
  openMap: (name: string) => void;
  /** 进实验页开这一个：编号、文件夹名、`WonderLab/<名>` 都认。shot 是快照笔记的编号，开好了回到它记下的那一组 */
  openLab: (lab: string, shot?: string) => void;
  setSection: SetSection;
  openSettings: (s: SetSection) => void;
  openSource: (material: string, passage?: number | null) => void;
  /** 右侧的阅读器：读 Studio 里的一份 Markdown。target 是相对路径（带不带 .md 都认）、笔记编号或双链里写的文件名；quote 是要定位的一句话 */
  openNote: (target: string, quote?: string) => void;
  openBook: (text: string, title: string, landing?: BookLanding) => void;
  openPassage: (at: PassageAt) => void;
  /** 文献库：选中一条、看待确认的补全 */
  openLibrary: (r: LibRequest) => void;
  openItem: (id: number) => void;
  /** 对话历史的枝桠 */
  side: boolean;
  setSide: (v: boolean) => void;
  /** 文献库的标签树（两指往右滑叫出来） */
  tags: boolean;
  openPalette: () => void;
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

/** 对话头上的技能名（旧记录里可能留着 skill） */
const SKILL_NAME: Record<string, string> = { format: "排版" };
export const skillName = (id: SkillId | null | undefined) => (id ? (SKILL_NAME[id] ?? id) : "对话");

/** 四个轮着用的颜色：项目类型的圆点（Work、Research） */
export const TONES = ["var(--color-gold)", "var(--color-second)", "var(--color-coral)", "var(--color-accent)"];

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
