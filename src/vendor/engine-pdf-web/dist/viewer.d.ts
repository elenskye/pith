import { type PDFDocumentProxy, type PDFPageProxy } from "pdfjs-dist";
import { EventBus } from "pdfjs-dist/web/pdf_viewer.mjs";
import type { Field, Plan, Point, ReadAnnotation, Rect } from "./plan.js";
export interface ViewerAssets {
    worker: string;
    images?: string;
    cmaps?: string;
    fonts?: string;
    wasm?: string;
    iccs?: string;
}
export interface ViewerOptions {
    container: HTMLDivElement;
    viewer: HTMLDivElement;
    assets: ViewerAssets;
    annotations?: (page: number) => Promise<readonly ReadAnnotation[]> | readonly ReadAnnotation[];
    search?: (query: string, signal: AbortSignal) => Promise<FindResult> | FindResult;
    onPage?: (number: number, label: string | null) => void;
    onScale?: (scale: number) => void;
    onFind?: (current: number, total: number, state: FindState) => void;
    onChange?: () => void;
}
export interface FindHit {
    location: {
        page: number;
        label?: string;
        rects: readonly Rect[];
    };
    before: string;
    matched: string;
    after: string;
    how: "phrase" | "words";
    source: "text" | "ocr";
}
export interface FindResult {
    hits: readonly FindHit[];
    total: number;
    truncated: boolean;
}
export interface FindState {
    pending: boolean;
    result: FindResult | null;
}
/** PDF 目录的一项：解析好的物理页码（解析不了是 null） */
export interface OutlineEntry {
    title: string;
    page: number | null;
    children: OutlineEntry[];
}
/** 读 PDF 自己的目录（只看的用法：左边一栏点了跳页）。目标是命名目的地、页引用都解析成物理页码 */
export declare function readOutline(pdf: PDFDocumentProxy): Promise<OutlineEntry[]>;
export type NativeTool = "select" | "highlight" | "textBox" | "ink" | "image" | "signature";
type NativeStyle = {
    color?: string;
    opacity?: number;
    width?: number;
    fontSize?: number;
};
export type SignatureInput = {
    kind: "text";
    text: string;
    fontFamily?: string;
} | {
    kind: "draw";
    strokes: Point[][];
    width: number;
    height: number;
    thickness: number;
} | {
    kind: "image";
    file: Blob;
};
export interface PageView {
    div: HTMLDivElement;
    viewport: ReturnType<PDFPageProxy["getViewport"]>;
}
export declare class EditorViewer {
    #private;
    readonly events: EventBus;
    readonly container: HTMLDivElement;
    constructor(options: ViewerOptions);
    get document(): PDFDocumentProxy | null;
    get pageNumber(): number;
    label(page: number): string | null;
    pageView(page: number): PageView | undefined;
    goToPage(page: number): void;
    zoom(scale: number | "page-fit" | "page-width"): void;
    /** 跳到物理页 page 上的一点（PDF 坐标）放在左上角（v0.10.0：接着上次读到的地方；PDF.js 的 `updateviewarea` 交的 location.top、left 就是这一点） */
    goToPoint(page: number, at: {
        x?: number | null;
        y: number;
    }): void;
    /** 跳页亮框：跳到物理页 page，在那一页亮出几个框（PDF 坐标），和查找的高亮分开。
     *  options.scroll 滚到第一个框（或 options.at）居中；没有框只跳页。样式由 App 定：`.engine-pdf-spot` */
    spotlight(page: number, rects: readonly Rect[], options?: {
        scroll?: boolean;
        at?: Rect;
    }): void;
    clearSpotlight(): void;
    zoomBy(steps: number): void;
    find(query: string, direction?: "new" | "next" | "previous"): Promise<void>;
    open(bytes: Uint8Array, password?: string): Promise<PDFDocumentProxy>;
    close(): Promise<void>;
    destroy(): Promise<void>;
    select(tool: NativeTool): Promise<void>;
    setStyle(tool: NativeTool, style: NativeStyle): void;
    insertText(): void;
    deleteSelected(): void;
    undo(): void;
    redo(): void;
    command(apply: () => void, undo: () => void): void;
    setSelectedComment(text: string): boolean;
    insertImage(file: File): Promise<void>;
    insertSignature(input: SignatureInput): Promise<void>;
    capture(fields: readonly Field[]): Promise<Pick<Plan, "add" | "remove" | "fill">>;
}
export {};
