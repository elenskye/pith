// 工具的小图标（说明书和改动行共用）：照名字的前缀挑一个 Lucide。
import { BookOpen, Calculator, FilePen, FileText, FileType, FolderSearch, Globe, Map, NotebookPen, Presentation, Pyramid, Save, Library, ListChecks, MessageCircleQuestionMark, Quote, Sheet, SlidersHorizontal, Sparkles, Terminal, Wrench, type LucideIcon } from "lucide-react";

const TOOL_ICONS: [RegExp, LucideIcon][] = [
  [/^(?:pith_)?library_|zotero|^pith_(?:citation|annotations)$/, Library],
  [/^(?:kb_(?:search|read)|pith_(?:search|read|read_source|activate))$/, BookOpen],
  [/^pith_map_/, Map],
  [/^pith_lab_/, Pyramid],
  [/^pith_(?:report|format)_/, FileType],
  [/^pith_deck_publish$/, Save],
  [/^pith_deck_style$/, SlidersHorizontal],
  [/^pith_deck_write$|^deck_draft$/, FilePen],
  [/^pith_deck|^ppt_/, Presentation],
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

