// 首页（V1「生长」）：问候居中，对话框在中间；打开时一片叶子从对话框长出去——主脉从叶柄画到叶尖、穿过对话框，
// 侧脉依次长出去，最后勾叶缘。
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "@/shared/ipc";
import { Leaf } from "@/shared/marks";
import { useNav } from "@/app/nav";
import { Composer, type Ask } from "@/chat/Composer";
import { UsageLine } from "@/chat/Usage";
import { homePick, presetShown } from "@/chat/preset";
import { isTurning, sendHome, watchTurning } from "@/chat/turn";

/** project：在这个项目里开新对话（对话历史组头的「＋」）；输入框下面的项目选择器也能换（3.4.2）。第一句发出去这段对话就属于它 */
export function Home({ project }: { project?: string } = {}) {
  const nav = useNav();
  const [picked, setPicked] = useState<string | null>(project ?? null);
  useEffect(() => setPicked(project ?? null), [project]);
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projectList });
  const p = picked ? projects.data?.find((x) => x.uid === picked) : undefined;
  // 选的项目不在了（移除了）：回到没有项目
  const gone = !!picked && !!projects.data && !p;
  useEffect(() => {
    if (gone) setPicked(null);
  }, [gone]);
  const qc = useQueryClient();
  const busy = useSyncExternalStore(watchTurning, () => isTurning(""));
  const here = useRef(false);
  useEffect(() => {
    here.current = true;
    return () => void (here.current = false);
  }, []);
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
    try {
      return await sendHome(
        qc,
        () => api.chatStart(a.text, p?.uid ?? null, a.command, a.refs, override),
        () => here.current,
        (uid) => nav.openChat({ kind: "chat", uid }),
      );
    } catch (e) {
      nav.say(String(e));
      return false;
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
        <Composer placeholder="问 Pith……" busy={busy} onSend={send} onTyping={setTyping} project={p} />
        <UsageLine
          below
          preset={{ ...shown, onPick: (id) => setOverride(homePick(id, fallback)), onReset: () => setOverride(null) }}
          project={{
            value: p?.uid ?? null,
            onPick: setPicked,
            // 起新项目：/init 只在没有项目时有，先去掉选的项目
            onNew: () => (setPicked(null), nav.compose({ command: "init" })),
          }}
        />
      </div>
    </div>
  );
}
