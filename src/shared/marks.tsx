// Pith 的图形：同步来的 vendor/pith/marks/ 原样内联（类名留着，bundle.css 的动效零件照类名动）。
// 只在这里取 SVG，组件里不另画图标；界面里零碎的小图标（关闭、箭头）还用 Lucide。
import type { MaterialKind, Role } from "@/shared/ipc";

const FILES = import.meta.glob("../vendor/pith/marks/**/*.svg", { query: "?raw", import: "default", eager: true }) as Record<string, string>;

/** 去掉 xmlns，加上要的类名 */
function svgOf(path: string, cls?: string): string {
  const raw = FILES[`../vendor/pith/marks/${path}.svg`];
  if (!raw) return "";
  const svg = raw.replace(' xmlns="http://www.w3.org/2000/svg"', "").replace("<svg ", '<svg aria-hidden="true" ');
  return cls ? svg.replace('class="', `class="${cls} `) : svg;
}

/** 一个图形：path 是 marks/ 下去掉 .svg 的路径，如 "icons/kb"、"agents/think"、"stages/seed" */
export function Mark({ path, className, svgClass, style }: { path: string; className?: string; svgClass?: string; style?: React.CSSProperties }) {
  return <span className={`mark ${className ?? ""}`} style={style} dangerouslySetInnerHTML={{ __html: svgOf(path, svgClass) }} />;
}

const STAGES = ["seed", "sprout", "evergreen"];
export const STAGE_NAMES = ["发芽", "生长", "常青"];

/** 生长阶段：种子 → 四瓣 → 八瓣 */
export function Stage({ stage, className }: { stage: number; className?: string }) {
  return <Mark path={`stages/${STAGES[Math.max(0, Math.min(2, stage))]}`} className={`stg ${className ?? ""}`} />;
}

/** Agent 图标（Pith 在想）：agents/<id>；once 只演一次 */
export function Agent({ id, className, once }: { id: string; className?: string; once?: boolean }) {
  return <Mark path={`agents/${FILES[`../vendor/pith/marks/agents/${id}.svg`] ? id : "think"}`} className={`ag ${className ?? ""}`} svgClass={once ? "once" : undefined} />;
}

export const KIND_NAMES: Record<MaterialKind, string> = {
  full: "全文",
  excerpt: "摘抄",
  note: "笔记",
  web: "网页快照",
  file: "本机文件",
  scan: "扫描件",
  concept: "概念卡",
  report: "调查报告",
  wonder: "WonderLab 作品",
  answer: "存下的回答",
  image: "图片",
};

/** 十一种记录的类型图标（图片 1.3.0 第 4 期加的，图标是方案 `pith` 1.5.0 的） */
export function KindIcon({ kind, className }: { kind: MaterialKind; className?: string }) {
  return <Mark path={`types/${kind}`} className={`tyi ${className ?? ""}`} />;
}

/** 头像库（方案 pith 1.6.2，植物印章：一笔画 + 一颗强调色圆点）：角色能挑的十三枚（内置五个的、给自建的八枚）；子代理的五枚固定，不给角色挑 */
export const ROLE_AVATARS = ["picky", "companion", "reviewer", "editor", "coding", "acorn", "ginkgo", "lotus", "bamboo", "pinecone", "clover", "moss", "sunflower"];
/** 子代理（delegate 的 kind，第 13 期加查 find、搜 search）→ 它的头像；印章的键本身也认 */
export const CREW_AVATAR: Record<string, string> = { find: "look", search: "seek", read: "read", review: "check", work: "work", look: "look", seek: "seek", check: "check" };

/** 角色的头像：挑了库里的一枚就是那枚印（第二色），没挑是头像字。tone：头像字的底色 */
export function Avatar({ role, tone, className }: { role: Pick<Role, "mark" | "avatar">; tone?: string; className?: string }) {
  const key = role.avatar ?? "";
  if (key && FILES[`../vendor/pith/marks/avatars/${key}.svg`]) return <Mark path={`avatars/${key}`} className={`av is-seal ${className ?? ""}`} />;
  return (
    <i className={`av ${className ?? ""}`} style={tone ? { background: `color-mix(in srgb, ${tone} 26%, var(--color-page))` } : undefined}>
      {role.mark}
    </i>
  );
}

/** 子代理的头像（delegate 的 kind） */
export function CrewAvatar({ kind, className }: { kind: string; className?: string }) {
  return <Mark path={`avatars/${CREW_AVATAR[kind] ?? "read"}`} className={`av is-seal ${className ?? ""}`} />;
}

/** 首页的叶子（marks/garden/leaf.svg） */
export function Leaf({ className }: { className?: string }) {
  return <Mark path="garden/leaf" className={className} />;
}

/** 种进知识库了：「已种下」，点了去知识库看它（交付卡、页边注、交接卡、附件同一个样子） */
export function Planted({ onOpen, className = "pith-link" }: { onOpen: () => void; className?: string }) {
  return (
    <button className={`planted ${className}`} onClick={onOpen}>
      <Agent id="save" className="pith-agent" once />
      已种下
    </button>
  );
}

/** 给站主的技能挑的通用图标（方案 pith 1.7.0 的 marks/symbols/，和后端 plugins::SYMBOLS 一样）；没挑的给 DEFAULT_SYMBOL */
export const SYMBOLS = ["lens", "scale", "pen", "chart", "bookmark", "bulb", "talk", "list", "clock", "map", "ruler", "scissors", "mail", "compass", "tube", "flag"];
export const DEFAULT_SYMBOL = "list";

/** 插件的图标（marks/plugins/<名字>）；不认得的给默认的通用图标 */
export const pluginMark = (name: string) => (FILES[`../vendor/pith/marks/plugins/${name}.svg`] ? `plugins/${name}` : `symbols/${DEFAULT_SYMBOL}`);

/** 技能的图标：挑了的用它；自带插件带的用插件的；别的给默认的。origin 认说明书的 builtin（带 plugin）和 / 单子的 plugin:<名字> */
export function skillMark(s: { icon?: string; origin: string; plugin?: string }): string {
  if (s.icon && SYMBOLS.includes(s.icon)) return `symbols/${s.icon}`;
  const plugin = s.plugin ?? (s.origin.startsWith("plugin:") ? s.origin.slice(7) : "");
  return plugin ? pluginMark(plugin) : `symbols/${DEFAULT_SYMBOL}`;
}
