// 退出前要先存的：各屏登记一个存盘函数，收到 Rust 的 app:flush 时全部跑完再回 app_flushed。

type Flush = () => boolean | void | Promise<boolean | void>;
const flushes = new Set<Flush>();

/** 登记退出前要跑的存盘函数，交回注销函数 */
export function onFlush(flush: Flush) {
  flushes.add(flush);
  return () => { flushes.delete(flush); };
}

/** 跑完全部登记的函数，各自出错也接着跑 */
export async function flushAll() {
  const results = await Promise.allSettled([...flushes].map(async (flush) => flush()));
  return results.every((result) => result.status === "fulfilled" && result.value !== false);
}
