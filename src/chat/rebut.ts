// 反方块（3.4.0 第 4 期，对峙 Hook）要的纯函数。不碰界面和 IPC，单测在 rebut.test.ts。

/** 块尾「再来一轮」发的那一句（走正常的发送：新的一回，auditor 次数从 0 算） */
export const AGAIN = "再和 auditor 对峙一轮";

/** 「再来一轮」只给这一支最后一条回答、这段对话不在答的时候，而且这条有反方块（按钮在块尾） */
export function offersAgain(index: number, count: number, running: boolean, rebuttals?: readonly unknown[]): boolean {
  return index === count - 1 && !running && !!rebuttals?.length;
}
