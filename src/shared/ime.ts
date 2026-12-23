/** 输入法正在选字：这一下键归它，不当快捷键。WebKit 先结束组字再发回车的 keydown（isComposing 已经是 false），只剩 keyCode 229 */
export const composing = (e: Pick<KeyboardEvent, "isComposing" | "keyCode">) => e.isComposing || e.keyCode === 229;
