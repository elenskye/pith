// 工具的小图标（说明书、插件小窗共用）：照名字的前缀挑一个 Lucide；影响（只读 / 会写 / 花钱）一个小记号。
import { Calculator, Coins, Eye, FilePen, FileText, FileType, FolderSearch, Globe, Library, ListChecks, MessageCircleQuestionMark, PenLine, Quote, Sheet, SlidersHorizontal, Sparkles, Sprout, Telescope, Terminal, Users, Wrench, type LucideIcon } from "lucide-react";
import type { HandbookTool } from "@/shared/ipc";

const TOOL_ICONS: [RegExp, LucideIcon][] = [
  [/^library_|zotero/, Library],
  [/^kb_/, Sprout],
  [/^report_read/, FileText],
  [/^report_/, FilePen],
  [/^source_/, Quote],
  [/^web_|search/, Globe],
  [/^pdf_|^txt_/, FileText],
  [/^word_/, FileType],
  [/^excel_/, Sheet],
  [/bash|^run_|shell/, Terminal],
  [/^write_|patch|edit/, FilePen],
  [/^read_file|^list_|glob|grep/, FolderSearch],
  [/ask/, MessageCircleQuestionMark],
  [/plan/, ListChecks],
  [/delegate|crew|role/, Users],
  [/cite|quote/, Quote],
  [/calc|compute/, Calculator],
  [/skill/, Sparkles],
  [/research|concept/, Telescope],
  [/preset/, SlidersHorizontal],
];
export const toolIcon = (name: string): LucideIcon => TOOL_ICONS.find(([re]) => re.test(name))?.[1] ?? Wrench;

/** 影响的记号：只读一只眼、会写一支笔、花钱几枚硬币；悬停出两个字 */
const EFFECT: Record<HandbookTool["effect"], [LucideIcon, string]> = { read: [Eye, "只读"], write: [PenLine, "会写"], paid: [Coins, "花钱"] };
export function Effect({ effect }: { effect: HandbookTool["effect"] }) {
  const [I, name] = EFFECT[effect];
  return (
    <i className={`tl-fx is-${effect}`} title={name} aria-label={name} role="img">
      <I size={12} strokeWidth={2} />
    </i>
  );
}

/** 一排工具的小图标（按插件分小组），悬停出工具名；给了 onTool 就能点（跳到它的插件） */
export function ToolRow({ tools, onTool }: { tools: { name: string; plugin?: string }[]; onTool?: (t: { name: string; plugin?: string }) => void }) {
  if (tools.length === 0) return null;
  const groups: { plugin: string; items: { name: string; plugin?: string }[] }[] = [];
  for (const t of tools) {
    const p = t.plugin ?? "";
    const g = groups.find((x) => x.plugin === p) ?? (groups.push({ plugin: p, items: [] }), groups[groups.length - 1]);
    g.items.push(t);
  }
  return (
    <div className="hb-tools">
      {groups.map((g) => (
        <span key={g.plugin} className="hb-tool-g">
          {g.items.map((t) => {
            const I = toolIcon(t.name);
            return onTool ? (
              <button key={t.name} className="hb-tool" title={t.name} aria-label={t.name} onClick={() => onTool(t)}>
                <I size={15} strokeWidth={1.7} />
              </button>
            ) : (
              <span key={t.name} className="hb-tool" title={t.name} aria-label={t.name} role="img">
                <I size={15} strokeWidth={1.7} />
              </span>
            );
          })}
        </span>
      ))}
    </div>
  );
}
