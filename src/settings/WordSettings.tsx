// 设置 › Word：安装 / 卸载 Word 全局模板与桥接脚本，看本机服务和引文排版器的状态（decisions/0016）。
// 1.2.0 第 6 期照 R1 重画：一段说明、一行一项的状态（前面一个小圆点）、底下一个拍板的按钮。
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type WordInstallReport } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import "@/styles/st-word.css";

/** 一行状态：名、值（前面的小圆点：好的是强调色，要留意的是第二色）、小字的补充 */
function Light({ k, ok, children, sub }: { k: string; ok: boolean; children: React.ReactNode; sub?: React.ReactNode }) {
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
  const { confirm, notify } = useUi();
  const status = useQuery({ queryKey: ["wordStatus"], queryFn: api.wordStatus, staleTime: 0 });
  const refresh = () => qc.invalidateQueries({ queryKey: ["wordStatus"] });
  const install = useMutation({
    mutationFn: api.wordInstall,
    onSuccess: (r: WordInstallReport) => {
      refresh();
      if (r.templateError) placeTemplate(r.status.startupDir);
      else notify("已安装。重新打开 Word 后，顶栏会出现「Pith」选项卡");
    },
  });
  const uninstall = useMutation({ mutationFn: api.wordUninstall, onSuccess: refresh });
  // macOS 只认用户本人的动作：打开一个已经指向 Word 启动文件夹的对话框，用户点「打开」，Pith 就能写进去
  const into = useMutation({
    mutationFn: async (startupDir: string) => {
      const dir = await api.pickFolder("Pith 要把模板放进 Word 的启动文件夹：直接点「打开」", startupDir);
      return dir ? api.wordInstallInto(dir) : null;
    },
    onSuccess: (r) => {
      refresh();
      if (r) notify("模板已放进 Word 启动文件夹。重新打开 Word 后，顶栏会出现「Pith」选项卡");
    },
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
    const ok = await confirm({
      title: "从 Word 卸载 Pith？",
      message: "会删掉 Word 启动文件夹里的 Pith.dotm 和 Word 的 Pith 脚本。文档里已经插入的引文不受影响，重新安装后照常刷新。Word 开着的话，重新打开后「Pith」选项卡才会消失。",
      confirm: "卸载",
      danger: true,
    });
    if (ok) uninstall.mutate();
  };

  const busy = install.isPending || uninstall.isPending;

  return (
    <>
      <p className="set-h3">Word</p>
      <p className="st-note">
        安装后重新打开 Word，顶栏会出现「Pith」选项卡（按钮和提示是英文）：<b>Add/Edit Citation</b> 弹出 Pith 的搜索窗选文献、填页码（光标在引文里时改这处引文或删掉它），<b>Bibliography</b> 插入参考文献表，<b>Refresh</b>{" "}
        刷新全部引文，<b>Style</b> 换样式，<b>Convert Zotero</b> 把文档里的 Zotero 引文换成 Pith 引文，<b>Open Pith</b> 切到 Pith。在 Word 里点按钮时 Pith 没开，会在后台自己打开。
      </p>
      <p className="st-note">macOS 不让 Pith 自己写 Word 的启动文件夹：安装时会弹出一个已经打开那个文件夹的对话框，点「打开」就好。</p>
      {status.isLoading && <p className="st-empty">在看 Word 那边…</p>}
      {s && inst && (
        <div className="st-rows">
          {!inst.record ? (
            <Light k="Word 模板" ok={false}>
              未安装
            </Light>
          ) : inst.manualTemplate ? (
            <Light k="Word 模板" ok={false}>
              等你手动放进 Word 启动文件夹
            </Light>
          ) : (
            <Light k="Word 模板" ok={inst.upToDate} sub={`${inst.record.version} · ${inst.record.installedAt.slice(0, 10)}`}>
              {inst.upToDate ? "已安装" : "旧版本，需要更新"}
            </Light>
          )}
          <Light
            k="Word 脚本"
            ok={inst.scriptInstalled && !otherDir && !moved}
            sub={
              moved ? (
                "Word 里点按钮时会打不开 Pith。点「更新」改成现在这个 Pith。"
              ) : otherDir ? (
                <>
                  现在连到 <span className="st-path selectable">{otherDir}</span>（开发版和正式版各自安装时会互相覆盖）。点「更新」改连这里。
                </>
              ) : undefined
            }
          >
            {inst.scriptInstalled ? (otherDir ? "已安装，但连的是另一个数据目录" : moved ? "已安装，但它记的 Pith 已经不在原处" : "已安装") : "未安装"}
          </Light>
          <Light k="本机服务" ok={s.servicePort !== null} sub={s.servicePort !== null ? `127.0.0.1:${s.servicePort}` : (s.serviceError ?? "原因不明")}>
            {s.servicePort !== null ? "运行中" : "没有启动"}
          </Light>
          <Light k="引文排版器" ok={s.rendererReady} sub={s.rendererReady ? `新文档默认 ${s.styles[0]?.label ?? ""}` : undefined}>
            {s.rendererReady ? "就绪" : "还没加载好"}
          </Light>
          {!s.wordInstalled && (
            <Light k="Microsoft Word" ok={false}>
              「应用程序」里没有找到 Microsoft Word
            </Light>
          )}
        </div>
      )}
      <div className="st-bar">
        <button className="pith-button pith-button--s pith-sweep" onClick={() => install.mutate()} disabled={busy || !s}>
          {install.isPending ? "在安装…" : !installed ? "安装到 Word" : inst?.upToDate && !otherDir && !moved ? "重新安装" : "更新"}
        </button>
        {installed && (
          <button className="pith-button pith-button--s pith-button--quiet" onClick={askUninstall} disabled={busy}>
            {uninstall.isPending ? "在卸载…" : "卸载"}
          </button>
        )}
      </div>
      {inst?.manualTemplate && (
        <div className="st-done is-warn">
          <h4>模板还没放进 Word 的启动文件夹</h4>
          <p>
            macOS 不让 Pith 自己写那个文件夹。点「放进 Word 启动文件夹」，弹出的对话框已经打开了那个文件夹，直接点「打开」；然后重新打开 Word。也可以手动放：「显示模板」后把
            Pith.dotm 拖进「打开 Word 启动文件夹」打开的文件夹。
          </p>
          {install.data?.templateError && <p className="selectable">原因：{install.data.templateError}</p>}
          <div className="st-bar">
            <button className="pith-button pith-button--s" onClick={() => placeTemplate(inst.startupDir)} disabled={into.isPending}>
              {into.isPending ? "在放…" : "放进 Word 启动文件夹"}
            </button>
            <button className="pith-link" onClick={() => reveal.mutate("manual")}>
              显示模板
            </button>
            <button className="pith-link" onClick={() => reveal.mutate("startup")}>
              打开 Word 启动文件夹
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
