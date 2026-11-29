import type { PDFDocumentProxy } from "pdfjs-dist";
import type { Pick } from "./plan.js";
export declare class PageOrganizer {
    #private;
    readonly originalCount: number;
    constructor(pageCount: number);
    get pages(): readonly Pick[];
    plan(): Pick[] | undefined;
    insert(pageCount: number, at?: number): number;
    remove(index: number): void;
    duplicate(index: number): void;
    move(from: number, to: number): void;
    rotate(index: number, degrees?: number): void;
}
export declare function renderThumbnail(document: PDFDocumentProxy, pick: Pick, canvas: HTMLCanvasElement, side?: number): Promise<void>;
