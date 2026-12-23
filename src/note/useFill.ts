// 填待办、问卷：先改画面，再由那份文件的队列（fills.ts）写进去。
import { useEffect, useMemo, useSyncExternalStore } from "react";
import { useQueryClient, type Query, type QueryClient } from "@tanstack/react-query";
import { onFlush } from "@/app/flush";
import { useNav } from "@/app/nav";
import { api, type NoteDoc, type NoteForm } from "@/shared/ipc";
import { Queues, type FormQueue } from "./fills";
import { apply } from "./form";

const queues = new Queues();
onFlush(() => queues.flush());

function open(doc: NoteDoc, qc: QueryClient, say: (text: string) => void): FormQueue {
  // 同一份可能按路径、编号、名字各开着一处；别的笔记不碰
  const at = (path: string) => ({ predicate: (q: Query) => {
    const on = q.state.data as NoteDoc | undefined;
    return q.queryKey[0] === "noteDoc" && on?.path === path && on.id === doc.id;
  } });
  const queue = queues.open(doc, {
    write: api.noteFill,
    read: api.noteRead,
    show: async (path, doc) => {
      await qc.cancelQueries(at(path));
      qc.setQueriesData<NoteDoc>(at(path), doc);
    },
    fail: (e) => say(String(e)),
    idle: () => void qc.invalidateQueries(at(queue.path)),
  });
  return queue;
}

export type Filling = { form: NoteForm; rev: string; queue: FormQueue };
export type Lost = ReturnType<Queues["lost"]>;

/** `lost`：不能填的也可能有，题全删了、写坏了，字还在 */
export function useFill(doc: NoteDoc | undefined): { filling: Filling | null; lost: Lost } {
  const nav = useNav();
  const qc = useQueryClient();
  const version = useSyncExternalStore(queues.subscribe, queues.snapshot);
  const queue = doc && (queues.find(doc) ?? (doc.form ? open(doc, qc, nav.say) : undefined));
  useEffect(() => { if (doc) queue?.sync(doc); }, [queue, doc]);
  return useMemo(() => ({
    filling: queue && doc?.form ? { form: queue.waiting(doc.rev).reduce(apply, doc.form), rev: doc.rev, queue } : null,
    lost: queues.lost(queue),
  }), [queue, doc, version]); // eslint-disable-line react-hooks/exhaustive-deps
}
