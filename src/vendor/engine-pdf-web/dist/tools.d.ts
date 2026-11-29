import { type Color, type Mark, type MarkId, type ObjectOp, type PageObject, type Redaction, type Shape, type Target, type TextMarkup } from "./plan.js";
import { EditorViewer, type NativeTool } from "./viewer.js";
export type CustomTool = "underline" | "strikeout" | "note" | Shape["kind"] | "link" | "object" | "redact";
export type Tool = NativeTool | CustomTool;
export interface ToolStyle {
    color: Color;
    width: number;
    fontSize?: number;
    fill?: Color;
    contents?: string;
    target?: Target;
}
export declare class EditorTools {
    #private;
    constructor(viewer: EditorViewer, onChange?: () => void);
    get tool(): Tool;
    get add(): readonly Mark[];
    get remove(): readonly MarkId[];
    get objects(): readonly ObjectOp[];
    get redact(): Redaction[];
    get pendingRedactions(): Redaction[];
    get selectedObjects(): readonly number[];
    setPageObjects(page: number, objects: readonly PageObject[]): void;
    deleteObjects(): boolean;
    confirmRedactions(approve: (drafts: readonly Redaction[]) => boolean | Promise<boolean>): Promise<boolean>;
    select(tool: Tool): Promise<void>;
    setStyle(style: ToolStyle): void;
    markSelection(kind: TextMarkup): boolean;
    addMark(mark: Mark): void;
    removeMark(id: MarkId): void;
    reset(): void;
    destroy(): void;
}
