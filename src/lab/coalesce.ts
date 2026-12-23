/** 同一时间只跑一个；跑着时又叫的合成一次，接着跑。交回的 Promise 等到都跑完。 */
export function coalesce(work: () => Promise<void>): () => Promise<void> {
  let running: Promise<void> | undefined;
  let again = false;
  return () => {
    again = true;
    return running ??= (async () => {
      try {
        while (again) {
          again = false;
          await work();
        }
      } finally { running = undefined; }
    })();
  };
}
