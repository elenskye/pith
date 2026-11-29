import { type Mark, type MarkId, type ReadAnnotation, type Rect } from "./plan.js";
export interface CaptureOptions {
    source?: number;
    resolveExisting?: (id: string, page: number) => ReadAnnotation | undefined | Promise<ReadAnnotation | undefined>;
    imageBytes?: (bitmap: ImageBitmap) => Promise<number[]>;
    signatureBytes?: (lines: readonly ArrayLike<number>[], rect: Rect, thickness: number, contours: boolean) => Promise<number[]>;
}
export declare function captureEditors(storage: ReadonlyMap<string, unknown>, options?: CaptureOptions): Promise<{
    add: Mark[];
    remove: MarkId[];
}>;
