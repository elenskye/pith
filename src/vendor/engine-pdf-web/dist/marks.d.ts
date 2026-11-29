import { type Point, type Rect } from "./plan.js";
import type { EditorViewer } from "./viewer.js";
export type AppMarkKind = "highlight" | "underline" | "strikeout" | "note" | "textBox" | "ink" | "rectangle" | "ellipse" | "line" | "arrow";
export type AppMarkTool = "select" | AppMarkKind;
export interface AppMark {
    id: string;
    page: number;
    kind: AppMarkKind;
    /** CSS 颜色 */
    color: string;
    /** 文字标注：一行一个框；便签：图标的框；文本框、矩形、椭圆：外框 */
    rects: readonly Rect[];
    /** 手绘：几笔；直线、箭头：[[起点, 终点]] */
    points?: readonly (readonly Point[])[];
    /** 线宽（pt） */
    width?: number;
    /** 文本框里的字 */
    text?: string;
    /** 字号（pt） */
    fontSize?: number;
    /** 有评论：画一个小角标 */
    comment?: boolean;
    /** 只能看（来自 PDF 文件本身之类）：能点选，不能拖 */
    readOnly?: boolean;
    /** 文字标注跨页（v0.10.0）：后面几页上的框，同一个 id；画、点选都算这一个 */
    continues?: readonly AppMarkPart[];
}
/** 文字标注在后面一页上的那一截 */
export interface AppMarkPart {
    page: number;
    rects: readonly Rect[];
    /** 这一页上选中的字（只在草稿里） */
    selected?: string;
}
/** 拉大小的手柄：框的四个角（屏幕上的左上、右上、左下、右下），直线、箭头的两头 */
export type AppMarkHandle = "nw" | "ne" | "sw" | "se" | "start" | "end";
/** 工具画完交回的：存好以后 App 给它一个 id、放进 setMarks */
export type AppMarkDraft = Omit<AppMark, "id"> & {
    /** 文字标注选中的字 */
    selected?: string;
};
export interface AppMarkStyle {
    color: string;
    /** 手绘、形状的线宽（pt） */
    width: number;
    /** 文本框的字号（pt） */
    fontSize: number;
}
export interface AppMarkOptions {
    /** 画完一个：App 存起来 */
    onCreate?: (draft: AppMarkDraft) => void;
    /** 点选了一个（null：点了空白处） */
    onSelect?: (id: string | null, mark: AppMark | null) => void;
    /** 拖着挪了一个：新的框和线 */
    onMove?: (id: string, moved: Pick<AppMark, "rects" | "points">) => void;
    /** 拉了大小（v0.10.0）：选中的文本框、矩形、椭圆、手绘拖角上的手柄，直线、箭头拖两头。给了才出手柄 */
    onResize?: (id: string, resized: Pick<AppMark, "rects" | "points">) => void;
    /** 文本框在页上写完了（v0.10.0，`editText` 或双击文本框；失焦、Esc、⌘↩ 算写完）：写的字。给了才能在页上写 */
    onText?: (id: string, text: string) => void;
    /** 选字跨页（v0.10.0）：`selectionBox`、`fromSelection` 也认跨页的选区，草稿后面几页的框放在 `continues`。默认不认（和 v0.9.0 一样） */
    acrossPages?: boolean;
}
export declare class AppMarks {
    #private;
    constructor(viewer: EditorViewer, options?: AppMarkOptions);
    get tool(): AppMarkTool;
    get selected(): string | null;
    get marks(): readonly AppMark[];
    /** App 交全部标注（存好、改好、删好以后再交一次） */
    setMarks(marks: readonly AppMark[]): void;
    setTool(tool: AppMarkTool): void;
    setStyle(style: Partial<AppMarkStyle>): void;
    /** 选中一个（App 从列表里点的）；滚到它那一页 */
    select(id: string | null, scroll?: boolean): void;
    /** 把选中的字做成文字标注的草稿（App 在浮动工具条上点了颜色）。不在字上：null；跨页：没开 `acrossPages` 时 null，开了时后面几页在 `continues` */
    fromSelection(kind: "highlight" | "underline" | "strikeout"): AppMarkDraft | null;
    /** 选中的字在哪一页、屏幕上的位置（App 放浮动工具条用）；没选：null；跨页：没开 `acrossPages` 时 null，开了时 `page` 是第一页、`last` 是最后一页 */
    selectionBox(): {
        page: number;
        last: number;
        client: DOMRect;
        text: string;
    } | null;
    /** 在页上写这个文本框的字（App 刚建好一个文本框时调；双击文本框也会）。不是文本框、只能看、那一页没画出来、没给 onText：false */
    editText(id: string): boolean;
    /** 正在页上写的文本框（没有：null） */
    get editing(): string | null;
    /** 一个标注在屏幕上的位置（App 放编辑框用）；那一页没画出来：null */
    clientRect(id: string): DOMRect | null;
    destroy(): void;
}
/** 一个标注占了哪几页（跨页的文字标注不止一页） */
export declare function pagesOf(m: Pick<AppMark, "page" | "continues">): number[];
/** 一个标注在某一页上的框 */
export declare function rectsOn(m: Pick<AppMark, "page" | "rects" | "continues">, page: number): readonly Rect[];
/**
 * 拉一个手柄到 to：新的框和线。直线、箭头：grip 是 "start" / "end"，挪那一头；
 * 别的：grip 是拖着的那个角（PDF 坐标），对角不动来拉（不翻过去，最小 4 pt），手绘照比例缩放
 */
export declare function resize(m: Pick<AppMark, "kind" | "rects" | "points" | "width">, grip: "start" | "end" | Point, to: Point): Pick<AppMark, "rects" | "points">;
export declare function shift(m: Pick<AppMark, "rects" | "points">, dx: number, dy: number): Pick<AppMark, "rects" | "points">;
/** 同一行的几个字框并成一个（选区跨了几个文字块） */
export declare function mergeLines(rects: readonly Rect[]): Rect[];
