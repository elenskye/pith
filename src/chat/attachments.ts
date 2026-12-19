import type { ChatRef, DroppedFile, ChatSummary } from "@/shared/ipc";

export function mergeAttachments(current: ChatRef[], files: DroppedFile[]): { refs: ChatRef[]; error?: string } {
  const refs = [...current];
  let error: string | undefined;
  let count = refs.filter((r) => r.kind === "file").length;
  let images = refs.filter((r) => r.kind === "file" && /\.(png|jpe?g|gif|webp|heic|heif|tiff?)$/i.test(r.title)).length;
  for (const file of files) {
    if (refs.some((r) => r.kind === "file" && r.path === file.path)) continue;
    if (count >= 10) { error = "一句最多附 10 个文件。"; continue; }
    if (file.image && images >= 8) { error = "一句最多附 8 张图片。"; continue; }
    refs.push({ kind: "file", uid: file.path, title: file.title, path: file.path });
    count++;
    if (file.image) images++;
  }
  return { refs, error };
}

export function fileDrag(types: readonly string[]): boolean {
  return types.includes("Files");
}

export function refAlive(r: ChatRef, chats: ChatSummary[] | undefined, paths: string[] = [], exists?: boolean[]): boolean {
  return r.kind === "file" ? exists?.[paths.indexOf(r.path)] !== false : !chats || chats.some((s) => s.uid === r.uid);
}
