// 点开 Studio 里的一样东西去哪：脉、⌘K、阅读器里的双链同一个去处。
import type { ChatSummary, NoteLink } from "../shared/ipc.ts";
import { openMapTitle } from "../mai/openMap.ts";

/** 文件是不是 Pith 自己的一段对话（文件名结尾是 uid 后 6 位）：是就交回那段对话 */
export function ownChat<T extends Pick<ChatSummary, "uid">>(path: string, chats: readonly T[] | undefined): T | undefined {
  const tail = /^Chats\/Pith\/.* (\w{6})\.md$/.exec(path)?.[1];
  return tail ? chats?.find((c) => c.uid.endsWith(tail)) : undefined;
}

export type StudioDoors = {
  chats: () => Promise<readonly ChatSummary[]>;
  maps: () => Promise<readonly { name: string }[]>;
  openChat: (uid: string) => void;
  openMap: (name: string) => void;
  openLab: (key: string) => void;
  openReport: (key: string) => Promise<void>;
  openDeck: (key: string) => Promise<void>;
  /** 交给系统打开（顶层单个的导图文件） */
  openFile: (key: string) => Promise<void>;
  openNote: (path: string) => void;
};

/** 报告、演示稿开成品，导图、实验进各自的页，Pith 自己的对话进对话页，别的在阅读器里读。current：等的时候又点了别的就作废 */
export async function openStudio(n: Pick<NoteLink, "kind" | "key">, current: () => boolean, to: StudioDoors): Promise<void> {
  if (n.kind === "map") return openMapTitle(n.key, current, to.maps, to.openMap, to.openFile);
  if (n.kind === "lab") return to.openLab(n.key);
  if (n.kind === "report") return to.openReport(n.key);
  if (n.kind === "deck") return to.openDeck(n.key);
  if (n.kind === "chat") {
    if (n.key.startsWith("chat:")) return to.openChat(n.key.slice(5));
    if (n.key.startsWith("Chats/Pith/")) {
      const chat = ownChat(n.key, await to.chats());
      if (!current()) return;
      if (chat) return to.openChat(chat.uid);
    }
  }
  to.openNote(n.key);
}
