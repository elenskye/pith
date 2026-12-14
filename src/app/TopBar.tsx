// 顶栏：左边 Logo（点它回对话，打开时长一次、悬停再长），页面图标居中（悬停 0.35 秒后出名字）。
// 整条能拖动窗口（标题栏藏在它下面，tauri.conf.json 的 titleBarStyle: Overlay）。右上角不放 ⌘K 的提示（1.0.3）。
import { useEffect, useRef, useState } from "react";
import { Mark } from "@/shared/marks";
import { MAP_MOCK, useNav, type Screen } from "@/app/nav";

const ICONS: { s: Exclude<Screen, "chat">; icon: string; name: string }[] = [
  { s: "mai", icon: "icons/mai", name: "脉" },
  { s: "map", icon: "icons/tmap", name: "思维导图" },
  { s: "lib", icon: "icons/lib", name: "文献库" },
  { s: "set", icon: "icons/set", name: "设置" },
];

export function TopBar() {
  const nav = useNav();
  const icons = useRef<HTMLElement>(null);
  // App 打开时 Logo 长一次（.is-in，放完拿掉）
  const [intro, setIntro] = useState(true);
  useEffect(() => {
    const t = setTimeout(() => setIntro(false), 2000);
    return () => clearTimeout(t);
  }, []);
  useEffect(() => {
    const current = icons.current?.querySelector<HTMLButtonElement>('[aria-current="page"]');
    if (!current || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    current.classList.remove("is-hover");
    void current.offsetWidth;
    current.classList.add("is-hover");
    const timer = setTimeout(() => current.classList.remove("is-hover"), 1700);
    return () => { clearTimeout(timer); current.classList.remove("is-hover"); };
  }, [nav.screen]);

  return (
    <header className={`top ${nav.screen !== "chat" ? "is-lined" : ""}`} data-tauri-drag-region>
      <button
        className={`pith-brand ${intro ? "is-in" : ""}`}
        onClick={() => {
          if (nav.screen === "chat") nav.openChat(null);
          else nav.go("chat");
        }}
        aria-label="回到对话"
      >
        <Mark path="logo/pith-grow" />
        <span className="pith-wordmark">Pith</span>
      </button>
      <nav className={`top-icons${MAP_MOCK ? " has-map" : ""}`} ref={icons} data-tauri-drag-region>
        {ICONS.filter(({ s }) => MAP_MOCK || s !== "map").map(({ s, icon, name }) => (
          <button
            key={s}
            className={`pith-iconbtn pith-ink ${nav.screen === s ? "is-current" : ""}`}
            onClick={() => nav.go(s)}
            aria-label={name}
            aria-current={nav.screen === s ? "page" : undefined}
          >
            <Mark path={icon} />
            <span className="pith-tip">{name}</span>
          </button>
        ))}
        <i className={`top-dot ${nav.screen !== "chat" ? `at-${nav.screen}` : ""}`} />
      </nav>
    </header>
  );
}
