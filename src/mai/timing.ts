/** 只给藏窗那一刻正在跑的动画补时间。 */
export function sleepOffset(start: number, end: number, sleptAt: number, now: number) {
  return start <= sleptAt && sleptAt < end ? now - sleptAt : 0;
}
