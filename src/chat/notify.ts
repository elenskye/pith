// 系统通知（2.0.0 第 5 期，decisions/0047「通知」）：Pith 不在前台时，弹了 ASK 卡、一回做了一分钟以上做完，发一条；
// 回到 Pith 时打开那段对话。哪段对话在问、在答由外框一直看着（useChatNotices），不用那段对话正开着。浏览器预览（?mock）里不发。
import { useEffect, useRef } from "react";
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import { api } from "@/shared/ipc";

let back: (() => void) | null = null;
if (typeof window !== "undefined")
  window.addEventListener("focus", () => {
    back?.();
    back = null;
  });

// ?mock 里 mockIPC 也会装上 __TAURI_INTERNALS__，要另看地址
const MOCK = typeof location !== "undefined" && new URLSearchParams(location.search).has("mock");

export async function notify(title: string, body: string, open: () => void) {
  if (typeof document === "undefined" || MOCK || document.hasFocus() || !("__TAURI_INTERNALS__" in window)) return;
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

/** 一回从开始算、不算等你答 ASK 卡的时间，过了这么久做完才说「答好了」 */
const LONG_MS = 60_000;

type Watch = { started: number; waited: number; askAt: number | null; ask: string | null };

/** 看着在跑的对话（1.5 秒问一次）：弹了 ASK 卡说「在问你」；做了一分钟以上、自己写完的说「答好了」（点停、出错、停在卡上的不说） */
export function useChatNotices(open: (uid: string) => void) {
  const openRef = useRef(open);
  openRef.current = open;
  useEffect(() => {
    const seen = new Map<string, Watch>();
    let busy = false;
    const tick = async () => {
      if (busy) return;
      busy = true;
      try {
        const running = await api.chatRunning();
        const now = Date.now();
        for (const uid of running) {
          const live = await api.chatLive(uid).catch(() => null);
          if (!live) continue;
          const w = seen.get(uid) ?? { started: Date.parse(live.startedAt) || now, waited: 0, askAt: null, ask: null };
          seen.set(uid, w);
          const ask = live.ask ? live.ask.id || JSON.stringify(live.ask) : null;
          if (ask && ask !== w.ask) void notify("Pith 在问你", live.ask!.questions[0]?.question ?? "", () => openRef.current(uid));
          if (ask && w.askAt === null) w.askAt = now;
          if (!ask && w.askAt !== null) {
            w.waited += now - w.askAt;
            w.askAt = null;
          }
          w.ask = ask;
        }
        for (const [uid, w] of seen) {
          if (running.includes(uid)) continue;
          seen.delete(uid);
          const worked = now - w.started - w.waited - (w.askAt === null ? 0 : now - w.askAt);
          if (worked < LONG_MS) continue;
          const chat = await api.chatGet(uid).catch(() => null);
          const last = chat?.messages[chat.messages.length - 1];
          const ending = last?.body.ending ?? "done";
          if (chat && !chat.pending && last && last.author !== "you" && ending === "done") void notify("Pith 答好了", chat.title, () => openRef.current(uid));
        }
      } catch {
        // 问不到就等下一次
      } finally {
        busy = false;
      }
    };
    const t = setInterval(() => void tick(), 1500);
    return () => clearInterval(t);
  }, []);
}
