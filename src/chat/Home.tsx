// 首页（V1「生长」）：问候居中，对话框在中间；打开时一片叶子从对话框长出去——主脉从叶柄画到叶尖、穿过对话框，
// 侧脉依次长出去，最后勾叶缘。
import { useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "@/shared/ipc";
import { Leaf } from "@/shared/marks";
import { useNav } from "@/app/nav";
import { Composer, type Ask } from "@/chat/Composer";
import { UsageLine } from "@/chat/Usage";
import { homePick, presetShown } from "@/chat/preset";

/** project：在这个项目里开新对话（对话历史组头的「＋」）；第一句发出去这段对话就属于它 */
export function Home({ project }: { project?: string } = {}) {
  const nav = useNav();
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projectList, enabled: !!project });
  const p = project ? projects.data?.find((x) => x.uid === project) : undefined;
  // 项目不在了（移除了）：回到没有项目的首页，不然这一页一直没有输入框
  const gone = !!project && !!projects.data && !p;
  useEffect(() => {
    if (gone) nav.openChat(null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [gone]);
  const qc = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [typing, setTyping] = useState(false);
  const leaf = useRef<HTMLDivElement>(null);
  // 预设（2.0.0 第 15 期）：显示对话默认预设；发第一句前换过的随 chat_start 传，作为这段新对话的覆盖
  const fallback = useQuery({ queryKey: ["modelStatus"], queryFn: api.modelStatus, staleTime: 30_000 }).data?.slots.find((s) => s.id === "chat")?.preset;
  const [override, setOverride] = useState<string | null>(null);
  const shown = presetShown({ override, fallback });

  // 侧脉一根根长：照 R1 的节奏写延时
  useEffect(() => {
    leaf.current?.querySelectorAll<SVGElement>(".vn").forEach((v, k) => v.style.setProperty("--d", `${(0.95 + Math.floor(k / 2) * 0.07).toFixed(2)}s`));
  }, []);

  const send = async (a: Ask) => {
    setBusy(true);
    try {
      const chat = await api.chatStart(a.text, a.skill, project ?? null, a.command, a.refs, override);
      qc.setQueryData(["chat", chat.uid], chat);
      void qc.invalidateQueries({ queryKey: ["chats"] });
      nav.openChat({ kind: "chat", uid: chat.uid });
      return true;
    } catch (e) {
      nav.say(String(e));
      return false;
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className={`home ${typing ? "is-typing" : ""}`}>
      <div className="hello">
        <h1>今天想弄清什么？</h1>
      </div>
      <div className="home-leaf" ref={leaf}>
        <Leaf />
      </div>
      <div className="composer-wrap">
        <Composer placeholder="问 Pith……" busy={busy} onSend={send} onTyping={setTyping} project={p} onLeaveProject={p ? () => nav.openChat(null) : undefined} />
        <UsageLine below preset={{ ...shown, onPick: (id) => setOverride(homePick(id, fallback)), onReset: () => setOverride(null) }} />
      </div>
    </div>
  );
}
