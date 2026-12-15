import type { KbFile, Material } from "../shared/ipc.ts";

export const sourcePanelKeys = (material: string) => [["source", material], ["kbFile", material]] as const;

export function sourceFileState(material: Pick<Material, "missing"> | undefined, file: Pick<KbFile, "id" | "format" | "missingAt"> | null | undefined) {
  const missing = !!(material?.missing || file?.missingAt);
  return { missing, canOpenFile: !!file && !missing, localPdf: file?.format === "pdf" && !missing ? file.id : null };
}
