// Pith 的图形：同步来的 vendor/pith/marks/ 原样内联（类名留着，bundle.css 的动效零件照类名动）。
// 只在这里取 SVG，组件里不另画图标；界面里零碎的小图标（关闭、箭头）还用 Lucide。
import type { MaterialKind } from "@/shared/ipc";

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
