/** 答卡、重答、换版本、换预设各自交回整段对话，晚到的会盖掉新的：前一个没回来，后一个不做 */
export function oneAtATime(busy: (on: boolean) => void) {
  let on = false;
  return async (run: () => Promise<void>) => {
    if (on) return;
    busy((on = true));
    try {
      await run();
    } finally {
      busy((on = false));
    }
  };
}
