// 写了一半没发的，每段对话各记各的（首页是空串）；只在内存里，退出就没了。
import type { ChatCommand, ChatRef } from "@/shared/ipc";

export type Ask = { text: string; command: ChatCommand | null; refs: ChatRef[] };

const drafts = new Map<string, Ask>();
/** 这会儿开着的输入框：怎么把字放进去 */
const boxes = new Map<string, (ask: Ask) => void>();

export const draftOf = (key: string) => drafts.get(key);

export function keepDraft(key: string, ask: Ask) {
  if (ask.text || ask.command || ask.refs.length) drafts.set(key, ask);
  else drafts.delete(key);
}

export function openBox(key: string, put: (ask: Ask) => void): () => void {
  boxes.set(key, put);
  return () => {
    if (boxes.get(key) === put) boxes.delete(key);
  };
}

/** 没发出去：放回去。发的那个输入框可能已经关了，或者换成了新的一个；等的时候又写了的接在后面 */
export function giveBack(key: string, ask: Ask) {
  const since = drafts.get(key);
  const back = since
    ? { text: [ask.text, since.text].filter(Boolean).join("\n"), command: since.command ?? ask.command, refs: [...ask.refs, ...since.refs.filter((r) => !ask.refs.some((x) => x.uid === r.uid))] }
    : ask;
  keepDraft(key, back);
  boxes.get(key)?.(back);
}
