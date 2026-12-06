// 项目对话顶上一排小标记（2.0.0 第 8 期）：这个项目在跑的后台命令。留着的 dev server 实心点、这一回起的空心点；
// 有地址的写端口，点了在预览窗里看；方块停。没有在跑的就什么都不画。
import { useEffect } from "react";
import { Square } from "lucide-react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { listen } from "@tauri-apps/api/event";
import { api } from "@/shared/ipc";
import { useNav } from "@/app/nav";

export function BackgroundBar({ project }: { project: string }) {
  const nav = useNav();
  const qc = useQueryClient();
  const key = ["projectBackground", project];
  const list = useQuery({ queryKey: key, queryFn: () => api.projectBackground(project), refetchInterval: 4000 });
  useEffect(() => {
    const off = listen<string>("pith:background", (e) => {
      if (e.payload === project) void qc.invalidateQueries({ queryKey: key });
    });
    return () => void off.then((f) => f());
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [project]);
  const running = (list.data ?? []).filter((b) => b.status === "running");
  if (running.length === 0) return null;
  const stop = async (id: string) => {
    try {
      await api.projectBackgroundStop(id);
    } catch (e) {
      nav.say(String(e));
    }
    void qc.invalidateQueries({ queryKey: key });
  };
  return (
    <div className="bg-bar">
      {running.map((b) => (
        <span key={b.id} className={`bg-chip ${b.keep ? "is-kept" : ""}`} title={b.command}>
          <i />
          {b.url ? (
            <button className="num" onClick={() => void api.previewOpen(b.url!).catch((e) => nav.say(String(e)))}>
              :{b.port ?? b.name}
            </button>
          ) : (
            <span>{b.name}</span>
          )}
          <button className="stop-btn" onClick={() => void stop(b.id)} aria-label="停">
            <Square size={7} fill="currentColor" strokeWidth={0} />
          </button>
        </span>
      ))}
    </div>
  );
}
