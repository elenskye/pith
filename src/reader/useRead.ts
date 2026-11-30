// 打开阅读器：外框（App.tsx）提供 read(附件 id, 第几页, 亮出的段落)，文献库的列表与详情、对话的页边注、知识库的面板里调用。
import { createContext, useCallback, useContext } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { api } from "@/shared/ipc";
import { useUi } from "@/shared/ui";

/** read(附件 id, 第几页, 段落)：page 是物理页码（从 1 起），不给就回到上次读到的地方；passage 是知识库的一块，打开后亮出它 */
export const ReadContext = createContext<(attachmentId: number, page?: number, passage?: number) => void>(() => {});
/** readFile(本机文件 id, 第几页, 段落)：种进知识库、还不在文献库的本机 PDF（1.3.0 第 5 期），阅读器只看 */
export const ReadFileContext = createContext<(file: number, page?: number, passage?: number) => void>(() => {});

/** read：在阅读器里打开某个 PDF 附件。
 *  openAttachment：能读就读，否则交给系统程序。openItem：打开文献的第一个能读的 PDF。 */
export function useRead() {
  const read = useContext(ReadContext);
  const readFile = useContext(ReadFileContext);
  const qc = useQueryClient();
  const { notify } = useUi();
  const openAttachment = useCallback(
    async (id: number) => {
      try {
        const a = await qc.fetchQuery({ queryKey: ["attachment", id], queryFn: () => api.attachmentsGet(id) });
        if (a.readable) read(id);
        else await api.attachmentsOpen(id);
      } catch (e) {
        notify(String(e), "error");
      }
    },
    [qc, read, notify],
  );
  const openItem = useCallback(
    async (id: number) => {
      try {
        const d = await qc.fetchQuery({ queryKey: ["item", id], queryFn: () => api.itemsGet(id) });
        const pdf = d.attachments.find((a) => a.readable);
        if (pdf) read(pdf.id);
        else notify("这条文献没有能在 App 里阅读的 PDF");
      } catch (e) {
        notify(String(e), "error");
      }
    },
    [qc, read, notify],
  );
  return { read, readFile, openAttachment, openItem };
}
