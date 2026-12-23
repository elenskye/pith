// 存快照：点相机那一刻看着的是哪一版、哪一组，心得就配哪一组。写的时候推演照走、实验也可能被别家换掉。
import type { LabState } from "./LabFrame";

export type Seen = LabState & { rev: string };
/** 一次存快照（一个输入框）。at 空着是要重新定；text 是写着的心得：实验坏了一阵又修好，接着写 */
export type Shot = { at: Seen | null; text: string };

const CHANGED = "实验刚改过。";

/** `rev` 是磁盘上最新的版本，`now` 是这会儿画着的（还没画出来是 null），`reread` 重读实验。换了版本就抛错不存，下一次存的是那时看着的 */
export async function shoot<T>(shot: Shot, { rev, now, send, reread }: {
  rev: () => string | undefined; now: () => Seen | null; send: (seen: Seen) => Promise<T>; reread: () => Promise<void>;
}): Promise<T> {
  const at = shot.at ??= now();
  if (!at || at.rev !== rev()) {
    shot.at = null;
    throw CHANGED;
  }
  try {
    return await send(at);
  } catch (error) {
    await reread();
    if (rev() !== at.rev) shot.at = null;
    throw error;
  }
}
