// 系统通知（2.0.0 第 5 期，decisions/0047「通知」）：Pith 不在前台时，弹了 ASK 卡、一回做了一分钟以上做完，发一条；
// 回到 Pith 时打开那段对话。浏览器预览（?mock）里不发。
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";

let back: (() => void) | null = null;
if (typeof window !== "undefined")
  window.addEventListener("focus", () => {
    back?.();
    back = null;
  });

export async function notify(title: string, body: string, open: () => void) {
  if (typeof document === "undefined" || document.hasFocus() || !("__TAURI_INTERNALS__" in window)) return;
  try {
    let ok = await isPermissionGranted();
    if (!ok) ok = (await requestPermission()) === "granted";
    if (!ok) return;
    sendNotification({ title, body });
    back = open;
  } catch {
    // 发不了就算了
  }
}
