// 设置 › Word：安装 / 卸载 Word 全局模板与桥接脚本，看本机服务和引文排版器的状态。
// 1.2.0 第 6 期照 R1 重画：一行一项的状态（前面一个小圆点）、底下一个拍板的按钮。1.3.5 规则 0：说明不上界面
// （Word 里五个按钮各做什么、macOS 不让写启动文件夹要点「打开」，见 `docs/decisions/word.md` 和用户验收清单）。
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { LoaderCircle } from "lucide-react";
import { api, type WordInstallReport } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { localDate } from "@/shared/format";
import "@/styles/st-word.css";

/** 一行状态：名、值（前面的小圆点：好的是强调色，要留意的是第二色）、小字的补充 */
export function Light({ k, ok, children, sub }: { k: string; ok: boolean; children: React.ReactNode; sub?: React.ReactNode }) {
  return (
    <div className="st-row">
      <span className="st-k">{k}</span>
      <span className={`st-v st-light ${ok ? "" : "is-warn"}`}>
        {children}
        {sub && <small>{sub}</small>}
      </span>
      <span />
    </div>
  );
}

export function WordSettingsSection() {
  const qc = useQueryClient();
  const { confirm } = useUi();
  const status = useQuery({ queryKey: ["wordStatus"], queryFn: api.wordStatus, staleTime: 0 });
  const refresh = () => qc.invalidateQueries({ queryKey: ["wordStatus"] });
  const install = useMutation({
    mutationFn: api.wordInstall,
    onSuccess: (r: WordInstallReport) => {
      refresh();
      if (r.templateError) placeTemplate(r.status.startupDir);
    },
  });
  const uninstall = useMutation({ mutationFn: api.wordUninstall, onSuccess: refresh });
  // macOS 只认用户本人的动作：打开一个已经指向 Word 启动文件夹的对话框，用户点「打开」，Pith 就能写进去
  const into = useMutation({
    mutationFn: async (startupDir: string) => {
      const dir = await api.pickFolder("点「打开」", startupDir);
      return dir ? api.wordInstallInto(dir) : null;
    },
    onSuccess: refresh,
  });
  const placeTemplate = (startupDir: string) => into.mutate(startupDir);
  const reveal = useMutation({ mutationFn: api.wordReveal });
  const s = status.data;
  const inst = s?.install;
  const installed = !!inst?.record;
  const otherDir = inst?.bridgeDataDir && s && inst.bridgeDataDir !== s.dataDir ? inst.bridgeDataDir : null;
  // 桥接脚本要启动的 Pith 不在原处了（清过编译目录，或 Pith 挪进了「应用程序」）
  const moved = !!inst?.bridgeLaunchMissing && !otherDir;

  const askUninstall = async () => {
    const ok = await confirm({ title: "从 Word 卸载 Pith？", confirm: "卸载", danger: true });
    if (ok) uninstall.mutate();
  };

  const busy = install.isPending || uninstall.isPending;

  return (
    <>
      <div className="set-head is-h3">
        <p className="set-h3">Word</p>
        <div className="set-head-acts">
          <button className="pith-button pith-button--s pith-sweep" onClick={() => install.mutate()} disabled={busy || !s}>
            {install.isPending ? "在安装" : !installed ? "安装到 Word" : inst?.upToDate && !otherDir && !moved ? "重新安装" : "更新"}
          </button>
          {installed && (
            <button className="pith-button pith-button--s pith-button--quiet" onClick={askUninstall} disabled={busy}>
              {uninstall.isPending ? "在卸载" : "卸载"}
            </button>
          )}
        </div>
      </div>
      {status.isLoading && (
        <p className="st-empty">
          <LoaderCircle size={14} className="st-spin" />
        </p>
      )}
      {s && inst && (
        <div className="st-rows">
          {!inst.record ? (
            <Light k="Word 模板" ok={false}>
              未安装
            </Light>
          ) : inst.manualTemplate ? (
            <Light k="Word 模板" ok={false}>
              待放入
            </Light>
          ) : (
            <Light k="Word 模板" ok={inst.upToDate} sub={`${inst.record.version} · ${localDate(inst.record.installedAt)}`}>
              {inst.upToDate ? "已安装" : "旧版"}
            </Light>
          )}
          <Light
            k="Word 脚本"
            ok={inst.scriptInstalled && !otherDir && !moved}
            sub={
              otherDir ? <span className="st-path selectable">{otherDir}</span> : undefined
            }
          >
            {inst.scriptInstalled ? (otherDir ? "连着别处" : moved ? "失效" : "已安装") : "未安装"}
          </Light>
          <Light k="本机服务" ok={s.servicePort !== null} sub={s.servicePort !== null ? `127.0.0.1:${s.servicePort}` : (s.serviceError ?? undefined)}>
            {s.servicePort !== null ? "运行" : "未启动"}
          </Light>
          <Light k="引文排版器" ok={s.rendererReady} sub={s.rendererReady ? s.styles[0]?.label : undefined}>
            {s.rendererReady ? "就绪" : "未就绪"}
          </Light>
          {!s.wordInstalled && (
            <Light k="Microsoft Word" ok={false}>
              没找到
            </Light>
          )}
        </div>
      )}
      {inst?.manualTemplate && (
        <div className="st-done is-warn">
          <h4>模板待放入</h4>
          {install.data?.templateError && <p className="selectable">{install.data.templateError}</p>}
          <div className="st-bar">
            <button className="pith-button pith-button--s" onClick={() => placeTemplate(inst.startupDir)} disabled={into.isPending}>
              {into.isPending ? "在放" : "放进去"}
            </button>
            <button className="pith-link" onClick={() => reveal.mutate("manual")}>
              显示模板
            </button>
            <button className="pith-link" onClick={() => reveal.mutate("startup")}>
              启动文件夹
            </button>
          </div>
        </div>
      )}
      {(install.error || uninstall.error || reveal.error || into.error || status.error) && (
        <p className="st-err selectable">{String(install.error ?? uninstall.error ?? reveal.error ?? into.error ?? status.error)}</p>
      )}
    </>
  );
}
