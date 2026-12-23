// 填待办、问卷：先改画面，再由那份文件的队列（fills.ts）写进去。
import { useEffect, useMemo, useSyncExternalStore } from "react";
import { useQueryClient, type Query, type QueryClient } from "@tanstack/react-query";
import { flushAll, onFlush } from "@/app/flush";
import { useNav } from "@/app/nav";
import { api, type NoteDoc, type NoteForm } from "@/shared/ipc";
import { Queues, type FormQueue } from "./fills";
import { apply } from "./form";

const queues = new Queues();
onFlush(() => queues.flush());

function open(doc: NoteDoc, qc: QueryClient, say: (text: string) => void): FormQueue {
  // 同一份可能按路径、编号、名字各开着一处；别的笔记不碰
  const at = { predicate: (q: Query) => {
    const on = q.state.data as NoteDoc | undefined;
    return q.queryKey[0] === "noteDoc" && on?.path === doc.path && on.id === doc.id;
  } };
  return queues.open(doc, {
    write: api.noteFill,
    read: api.noteRead,
    show: async (doc) => {
      await qc.cancelQueries(at);
      qc.setQueriesData<NoteDoc>(at, doc);
    },
    fail: (e) => say(String(e)),
    idle: () => void qc.invalidateQueries(at),
  });
}

let held = "";
let switching = false;
/** 换 Studio，或者恢复备份（会连 Studio 在哪一起换）。有没存上的先拦一次，同一个 `what` 再来一次就放行，和退出一样；
 * 没存上的不会写到那边去，留着取 */
export async function switchStudio<T>(qc: QueryClient, what: string, go: () => Promise<T>): Promise<T> {
  if (switching) throw "上一次还没做完。";
  switching = true;
  try {
    held = !(await flushAll()) && held !== what ? what : "";
    if (held) throw "有内容没存上。";
    let done!: T;
    await queues.move(async () => {
      done = await go();
      await qc.resetQueries({ queryKey: ["noteDoc"] });
    });
    return done;
  } finally {
    switching = false;
  }
}

export type Filling = { form: NoteForm; rev: string; queue: FormQueue };
export type Lost = ReturnType<Queues["lost"]>;

/** `lost`：不能填的也可能有，题全删了、写坏了，字还在 */
export function useFill(doc: NoteDoc | undefined): { filling: Filling | null; lost: Lost } {
  const nav = useNav();
  const qc = useQueryClient();
  const version = useSyncExternalStore(queues.subscribe, queues.snapshot);
  const queue = doc && !queues.moving ? (queues.find(doc) ?? (doc.form ? open(doc, qc, nav.say) : undefined)) : undefined;
  useEffect(() => { if (doc) queue?.sync(doc); }, [queue, doc]);
  return useMemo(() => ({
    filling: queue && doc?.form ? { form: queue.waiting(doc.rev).reduce(apply, doc.form), rev: doc.rev, queue } : null,
    lost: queues.lost(),
  }), [queue, doc, version]); // eslint-disable-line react-hooks/exhaustive-deps
}
