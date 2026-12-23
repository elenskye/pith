// 填待办、问卷：先改画面，再由那份文件的队列（fills.ts）写进去。
import { useEffect, useMemo, useSyncExternalStore } from "react";
import { useQueryClient, type Query, type QueryClient } from "@tanstack/react-query";
import { onFlush } from "@/app/flush";
import { useNav } from "@/app/nav";
import { api, type NoteDoc, type NoteForm } from "@/shared/ipc";
import { FormQueue, Queues } from "./fills";
import { apply } from "./form";

const queues = new Queues();
onFlush(() => queues.flush());
/** 读到一份、给画面之前：改了名的先接上没存的字，复制出来的分开 */
export const claim = (doc: NoteDoc) => queues.claim(doc);

function queueOf(doc: NoteDoc, qc: QueryClient, say: (text: string) => void): FormQueue {
  const old = queues.find(doc);
  if (old) return old;
  const { path, id } = doc;
  // 同一份可能按路径、编号、名字各开着一处；别的笔记不碰
  const at = (path: string) => ({ predicate: (q: Query) => {
    const on = q.state.data as NoteDoc | undefined;
    return q.queryKey[0] === "noteDoc" && on?.path === path && on.id === id;
  } });
  const queue = new FormQueue(path, id, {
    write: api.noteFill,
    read: api.noteRead,
    done: async (doc) => {
      await qc.cancelQueries(at(doc.path));
      qc.setQueriesData<NoteDoc>(at(doc.path), doc);
    },
    moved: (from, doc) => void qc.setQueriesData<NoteDoc>(at(from), doc),
    fail: (e) => say(String(e)),
    idle: () => void qc.invalidateQueries(at(queue.path)),
  });
  return queues.add(queue);
}

export type Filling = { form: NoteForm; rev: string; queue: FormQueue };

const none = () => () => {};
export function useFill(doc: NoteDoc | undefined): Filling | null {
  const nav = useNav();
  const qc = useQueryClient();
  const queue = doc?.form ? queueOf(doc, qc, nav.say) : null;
  const version = useSyncExternalStore(queue?.subscribe ?? none, queue?.snapshot ?? (() => 0));
  useEffect(() => { if (doc) queue?.sync(doc); }, [queue, doc]);
  return useMemo(() => queue && doc?.form ? { form: queue.waiting(doc.rev).reduce(apply, doc.form), rev: doc.rev, queue } : null, [queue, doc, version]); // eslint-disable-line react-hooks/exhaustive-deps
}
