import type { QueryClient } from "@tanstack/react-query";

const turning = new Set<string>();
const watchers = new Set<() => void>();
const tell = () => watchers.forEach((w) => w());

export const isTurning = (uid: string) => turning.has(uid);
export const watchTurning = (watcher: () => void) => {
  watchers.add(watcher);
  return () => void watchers.delete(watcher);
};

/** 发送、答卡、重答、换版本、换预设各自交回整段对话，晚到的会盖掉新的：前一个没回来，后一个不做，交回 false。按对话记在这里，切走再回来还算数 */
export async function turn(uid: string, run: () => Promise<void>): Promise<boolean> {
  if (turning.has(uid)) return false;
  turning.add(uid);
  tell();
  try {
    await run();
    return true;
  } finally {
    turning.delete(uid);
    tell();
  }
}

/** 换上交回的整段对话。路上那次读的是换之前的，不要了，重读一次 */
export async function settle(qc: QueryClient, uid: string, chat: unknown) {
  const queryKey = ["chat", uid];
  await qc.cancelQueries({ queryKey });
  qc.setQueryData(queryKey, chat);
  void qc.invalidateQueries({ queryKey });
}

/** 首页发第一句，按空串记（和它的草稿一样）：前一句还没回来不再发，切走再回来也是。`here`：还停在首页的才打开新对话，切走了的不拽回来 */
export function sendHome<T extends { uid: string }>(qc: QueryClient, start: () => Promise<T>, here: () => boolean, open: (uid: string) => void): Promise<boolean> {
  return turn("", async () => {
    const chat = await start();
    qc.setQueryData(["chat", chat.uid], chat);
    void qc.invalidateQueries({ queryKey: ["chats"] });
    if (here()) open(chat.uid);
  });
}

/** 在已有的对话里发一句。交回 false：前一个还没回来，这一句没发出去（输入框的字留着） */
export function sendIn(qc: QueryClient, uid: string, send: () => Promise<unknown>): Promise<boolean> {
  return turn(uid, async () => {
    qc.removeQueries({ queryKey: ["chatLive", uid] });
    await settle(qc, uid, await send());
  });
}
