import type { Field, Fill } from "./plan.js";
export declare function captureFields(fields: readonly Field[], widgets: ReadonlyMap<string, readonly object[]> | null, storage: ReadonlyMap<string, unknown>): Fill[];
