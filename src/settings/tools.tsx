// 工具的小图标（说明书和改动行共用）：照名字的前缀挑一个 Lucide；影响（只读 / 会写 / 花钱）一个小记号。
import { BookOpen, Calculator, Coins, Eye, FilePen, FileText, FileType, FolderSearch, Globe, Map, NotebookPen, Save, Library, ListChecks, MessageCircleQuestionMark, PenLine, Quote, Sheet, SlidersHorizontal, Sparkles, Terminal, Wrench, type LucideIcon } from "lucide-react";
import type { HandbookTool } from "@/shared/ipc";

const TOOL_ICONS: [RegExp, LucideIcon][] = [
  [/^(?:pith_)?library_|zotero|^pith_citation$/, Library],
  [/^(?:kb_(?:search|read)|pith_(?:search|read|read_source|activate))$/, BookOpen],
  [/^pith_map_/, Map],
  [/^pith_(?:report|format)_/, FileType],
  [/^pith_(?:save_note|merge_notes|supersede)$/, NotebookPen],
  [/^pith_save_chat$/, Save],
  [/^(?:pith_)?web_|search/, Globe],
  [/^pdf_|^txt_/, FileText],
  [/^word_/, FileType],
  [/^excel_/, Sheet],
  [/bash|^run_|shell/, Terminal],
  [/^write_|patch|edit/, FilePen],
  [/^read_file|^list_|glob|grep/, FolderSearch],
  [/ask/, MessageCircleQuestionMark],
  [/plan/, ListChecks],
  [/cite|quote/, Quote],
  [/calc|compute/, Calculator],
  [/skill/, Sparkles],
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
