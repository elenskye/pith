// 设置 › 命令行工具（3.0.0）：Studio/CLI/ 里的 gcloud、Codex，一个工具一行：装了没有、版本、位置（点了在 Finder 里显示）、登录、一个按钮。
// 没装是「安装」、装了是「更新」，进行中换成细进度条；后台做，进度听 `cli-changed`，没成的原因弹出来。最后一行是「加进命令路径」的开关。
// 规则 0：除了工具名、版本、路径、按钮上的字，不写别的。
import { useEffect } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { listen } from "@tauri-apps/api/event";
import { api, type CliStatus, type CliToolView } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { Switch } from "@/shared/controls";
import { tilde } from "@/app/nav";

const KEY = ["cliStatus"];

export function CliSettings() {
  const qc = useQueryClient();
  const { notify } = useUi();
  const q = useQuery({ queryKey: KEY, queryFn: api.cliStatus, staleTime: 0 });
  // 后台的进度、结果：换上新的；哪一行新出了没成的原因就说出来
  useEffect(() => {
    const off = listen<CliStatus>("cli-changed", (e) => {
      const before = qc.getQueryData<CliStatus>(KEY);
      for (const t of e.payload.tools) {
        const was = before?.tools.find((x) => x.id === t.id);
        if (t.error && (was?.running || was?.error !== t.error)) notify(t.error, "error");
      }
      qc.setQueryData(KEY, e.payload);
    });
    return () => void off.then((f) => f());
  }, [qc, notify]);
  const put = async (f: () => Promise<CliStatus>) => {
    try {
      qc.setQueryData(KEY, await f());
    } catch (e) {
      notify(String(e), "error");
    }
  };
  const s = q.data;
  if (q.error) return <p className="set-line selectable">{String(q.error)}</p>;
  if (!s) return null;
  return (
    <div className="mdl">
      {s.tools.map((t) => (
        <ToolRow key={t.id} t={t} onRun={() => void put(() => api.cliInstall(t.id))} />
      ))}
      <label className="cli-path">
        <Switch on={s.path} onChange={(v) => void put(() => api.cliPathSet(v))} />
        加进命令路径
      </label>
    </div>
  );
}

function ToolRow({ t, onRun }: { t: CliToolView; onRun: () => void }) {
  const { notify } = useUi();
  const pct = t.progress === null ? 100 : Math.round(t.progress * 100);
  return (
    <div className="mdl-key cli-row">
      <div className="mdl-key-name">
        <i className={t.installed ? "is-on" : ""} />
        <b>{t.name}</b>
        {t.version && <span className="num selectable">{t.version}</span>}
        {t.installed && (
          <button className="cli-dir pith-link" title={t.dir} onClick={() => void api.cliReveal(t.id).catch((e) => notify(String(e), "error"))}>
            {tilde(t.dir)}
          </button>
        )}
        <span className={`mdl-dot cli-login ${t.login ? "is-on" : ""}`} title="登录" aria-label="登录" />
      </div>
      <div className="mdl-key-act">
        {t.running ? (
          <span className="prog-bar cli-prog" role="progressbar" aria-valuenow={t.progress === null ? undefined : pct}>
            <i style={{ width: `${pct}%` }} className={t.progress === null ? "is-run" : ""} />
          </span>
        ) : (
          <button className="pith-button pith-button--quiet" onClick={onRun}>
            {t.installed ? "更新" : "安装"}
          </button>
        )}
      </div>
    </div>
  );
}
