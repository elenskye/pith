// 对话历史里点项目名弹出的小浮层（3.4.1：从设置 › 项目搬来）：改名、换主文件夹、挂的文件夹和只读 / 能改、移除。
import { useEffect, useRef, type RefObject } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { TriangleAlert } from "lucide-react";
import { createPortal } from "react-dom";
import { api, type Project, type ProjectKind } from "@/shared/ipc";
import { useUi } from "@/shared/ui";
import { offStage, useAnchoredPop, usePresence } from "@/shared/controls";
import { tilde, TONES } from "@/app/nav";
import { composing } from "@/shared/ime";

/** 类型的圆点颜色：Work 金、Research 绯红，往后的轮着用；没定类型是空心 */
export const kindTone = (kinds: ProjectKind[], id: string | null) => {
  const i = kinds.findIndex((k) => k.id === id);
  return i < 0 ? null : TONES[i % TONES.length];
};

const POP_W = 360;

export function ProjectPop({ p, anchor, open, onClose }: { p: Project; anchor: RefObject<HTMLElement | null>; open: boolean; onClose: () => void }) {
  const ui = useUi();
  const qc = useQueryClient();
  const setup = useQuery({ queryKey: ["projectSetup"], queryFn: api.projectSetup });
  const kinds = setup.data?.kinds ?? [];
  const { mounted, leaving } = usePresence(open, 140);
  const ref = useRef<HTMLDivElement>(null);
  const picking = useRef(false);
  const pos = useAnchoredPop({ open: open && mounted, anchor, pop: ref, width: POP_W, maxHeight: 460, prefer: "down", align: "start", gap: 6, measure: p.uid });

  useEffect(() => {
    if (open && mounted) ref.current?.focus({ preventScroll: true });
  }, [open, mounted]);

  // 点外面、窗口失焦（选文件夹的系统对话框开着时不算）收起
  useEffect(() => {
    if (!open) return;
    const down = (e: MouseEvent) => {
      const t = e.target instanceof Element ? e.target : null;
      if (t && (ref.current?.contains(t) || anchor?.current?.contains(t) || t.closest(".pith-dialog, .pith-scrim, .pith-menu, .pith-pick-pop, .pith-toasts"))) return;
      onClose();
    };
    const blur = () => {
      if (!picking.current) onClose();
    };
    window.addEventListener("mousedown", down, true);
    window.addEventListener("blur", blur);
    return () => {
      window.removeEventListener("mousedown", down, true);
      window.removeEventListener("blur", blur);
    };
  }, [open, onClose, anchor]);

  // Esc 只关浮层，不让 App 的 Esc 把历史侧栏也收了
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || composing(e)) return;
      const t = e.target instanceof Element ? e.target : null;
      if (t?.closest(".pith-dialog, .pith-scrim, .pith-menu, .pith-pick-pop, .pith-toasts") || document.querySelector(".pith-dialog")) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      onClose();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [open, onClose]);

  const refresh = () => {
    void qc.invalidateQueries({ queryKey: ["projects"] });
    void qc.invalidateQueries({ queryKey: ["chats"] });
  };
  const run = async (f: () => Promise<unknown>) => {
    try {
      await f();
      refresh();
      return true;
    } catch (e) {
      ui.notify(String(e), "error");
      return false;
    }
  };
  const pickFolder = async (title: string, defaultPath?: string) => {
    picking.current = true;
    try {
      return await api.pickFolder(title, defaultPath);
    } catch (e) {
      ui.notify(String(e), "error");
      return null;
    } finally {
      picking.current = false;
    }
  };
  const rename = async () => {
    const name = await ui.prompt({ title: "改名", initial: p.name, confirm: "改名" });
    if (name) await run(() => api.projectUpdate(p.uid, { name }));
  };
  const moveRoot = async () => {
    const dir = await pickFolder("主文件夹", p.root);
    if (dir) await run(() => api.projectUpdate(p.uid, {}, dir));
  };
  const addFolder = async () => {
    const dir = await pickFolder("挂一个文件夹");
    if (dir) await run(() => api.projectFolderAdd(p.uid, dir, false));
  };
  const remove = async () => {
    const ok = await ui.confirm({ title: `移除「${p.name}」？`, confirm: "移除", danger: true });
    if (!ok || !(await run(() => api.projectRemove(p.uid)))) return;
    onClose();
  };

  if (!mounted) return null;
  const tone = kindTone(kinds, p.kind);
  return createPortal(
    <div
      ref={ref}
      role="dialog"
      aria-label={p.name}
      tabIndex={-1}
      onMouseDown={(e) => e.stopPropagation()}
      className={`prj-pop ${pos?.up ? "is-up" : ""} ${leaving ? "is-out" : ""}`}
      style={pos ? { left: pos.left, top: pos.top, bottom: pos.bottom, width: pos.width, maxHeight: pos.maxHeight } : offStage(POP_W)}
    >
      <header className="prj-pop-head">
        <i className="prj-dot" style={tone ? { background: tone } : undefined} />
        <button type="button" className="prj-pop-name" onClick={rename}>
          {p.name}
        </button>
        {setup.data && !setup.data.snapshots && (
          <span className="prj-pop-nogit" role="img" title="没有 git" aria-label="没有 git">
            <TriangleAlert size={14} aria-hidden="true" />
          </span>
        )}
      </header>
      <div className="prj-pop-sec">
        <p className="prj-pop-k">主文件夹</p>
        <p className={`prj-path ${p.missing ? "is-missing" : ""}`}>
          <span className="prj-pop-val num selectable">
            <bdi dir="ltr">{tilde(p.root)}</bdi>
          </span>
          <button type="button" className="pith-link" onClick={moveRoot}>
            换
          </button>
        </p>
      </div>
      <div className="prj-pop-sec">
        <p className="prj-pop-k">挂的文件夹</p>
        <div className="prj-folders">
          {p.folders.map((f) => (
            <div key={f.path} className={`prj-folder ${f.missing ? "is-missing" : ""}`}>
              <span className="num selectable">
                <bdi dir="ltr">{tilde(f.path)}</bdi>
              </span>
              <span className="seg seg-sm">
                <button
                  type="button"
                  className={!f.writable ? "is-on" : ""}
                  onClick={() => {
                    if (f.writable) void run(() => api.projectFolderSet(p.uid, f.path, false));
                  }}
                >
                  只读
                </button>
                <button
                  type="button"
                  className={f.writable ? "is-on" : ""}
                  onClick={() => {
                    if (!f.writable) void run(() => api.projectFolderSet(p.uid, f.path, true));
                  }}
                >
                  能改
                </button>
              </span>
              <button type="button" className="chip-x" onClick={() => void run(() => api.projectFolderRemove(p.uid, f.path))} aria-label="不挂了">
                ×
              </button>
            </div>
          ))}
        </div>
        <button type="button" className="pith-link prj-pop-add" onClick={addFolder}>
          ＋ 挂一个
        </button>
      </div>
      <footer className="prj-pop-foot">
        <button type="button" className="pith-button pith-button--quiet pith-button--s" onClick={remove}>
          移除
        </button>
      </footer>
    </div>,
    document.body,
  );
}
