// 右键「导出 BibTeX」：选地方、写文件。不改文献库，成功了什么都不刷新
import { api, type Scope } from "@/shared/ipc";

type Notify = (msg: string, tone: "error") => void;

/** `title`：默认文件名；取消就什么也不做 */
export async function exportBib(notify: Notify, title: string | null | undefined, ids: number[], scope: Scope | null = null) {
  try {
    const path = await api.pickSavePath("导出 BibTeX", `${(title || "文献").replace(/[/:]/g, " ").slice(0, 80)}.bib`, "bib");
    if (path) await api.bibtexExport(path, ids, scope);
  } catch (e) {
    notify(String(e), "error");
  }
}
