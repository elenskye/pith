// 引用编号整段对话连着编（2.0.3）：号在 Rust 存回答时就写死了（body.cites[].n），这里只是界面要的几个纯函数。单测在 numbers.test.ts。
import type { ChatCite, ChatLive } from "@/shared/ipc";

/** 这一支里每个号对着的那一段（摘要里的 [n] 点开用）：先存的在前，同一个号只留第一处 */
export function citesOf(messages: { body: { cites?: ChatCite[] } }[]): Map<number, ChatCite> {
  const out = new Map<number, ChatCite>();
  for (const m of messages) for (const c of m.body.cites ?? []) if (c.n > 0 && !out.has(c.n)) out.set(c.n, c);
  return out;
}

/** 正在答的那一回要画的：接着写进的那一条已经在对话里了（对话刷新过），先存进去的请来的角色也在里面，不再画一遍 */
export function liveShown(live: ChatLive | null, messages: { position: number }[]): ChatLive | null {
  if (!live || live.into == null || !live.guestsSaved || !messages.some((m) => m.position === live.into)) return live;
  return { ...live, guests: (live.guests ?? []).slice(live.guestsSaved) };
}
