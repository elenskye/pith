import type { OutlineItem } from "./plan.js";
export declare function remapOutline(items: readonly OutlineItem[], mapPage: (page: number) => number | undefined): OutlineItem[];
export declare class OutlineEditor {
    #private;
    constructor(items: readonly OutlineItem[]);
    get items(): OutlineItem[];
    plan(): OutlineItem[] | undefined;
    insert(parent: readonly number[], item: OutlineItem): void;
    rename(path: readonly number[], title: string): void;
    remove(path: readonly number[]): void;
    move(path: readonly number[], parent: readonly number[], index: number): void;
    remap(mapPage: (page: number) => number | undefined): void;
}
