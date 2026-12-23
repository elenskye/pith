// 一次性的 AI 小窗（导图小窗、阅读器侧栏，3.4.0 第 6、8 期）共用的零件：对话记录（回答、状态行、收尾）、输入框、轮询实时的那一句。
// 对话只在后端内存里（`crate::aside`），这里只管显示和发。
import { Fragment, useEffect, useLayoutEffect, useRef, type KeyboardEvent as ReactKeyboardEvent, type MutableRefObject, type ReactNode } from "react";
import { Block } from "@/chat/MarkdownView";
import { paragraphsOf } from "@/chat/markdown";
import { Status } from "@/chat/Status";
import type { MapAiSaid, MapAiView } from "@/shared/ipc";
import { ENDING, numberRefs, stepLabel } from "./refs";
import "@/styles/aside.css";
import { composing } from "@/shared/ime";

/** 这一间已经关了（或从没开过）：后端认的那一句，界面不报错 */
export const CLOSED = "AI_SESSION_CLOSED";

/** 一条回答：原文编号换成 [1]、[2]，点了交给 open（原文编号的数字） */
function Answer({ text, open }: { text: string; open(id: number): void }) {
  const { text: shown, refs } = numberRefs(text);
  const pick = (n: number) => {
    const id = Number(refs[n - 1]?.slice(1));
    if (id) open(id);
  };
  return <>{paragraphsOf(shown).map((p, i) => <Block key={i} text={p} open={null} onRef={pick} className="pith-p" />)}</>;
}

function Said({ said, open }: { said: MapAiSaid; open(id: number): void }) {
  if (said.who === "you") return <p className="ai-you selectable">{said.text}</p>;
  const end = said.ending && ENDING[said.ending];
  return <div className="ai-said selectable">
    {!!said.steps?.length && <Status steps={said.steps} label={stepLabel} />}
    {said.text && <Answer text={said.text} open={open} />}
    {(end || said.note) && <p className="ai-note" role="status" title={said.note}>{end ?? "提示"}</p>}
  </div>;
}

/** 对话记录：贴着底跟着新字走，往上翻了就不跟（follow 由发话的那边重新置上） */
export function AsideLog({ view, open, follow }: { view: MapAiView; open(id: number): void; follow: MutableRefObject<boolean> }) {
  const log = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const box = log.current;
    if (box && follow.current && box.clientHeight) box.scrollTop = box.scrollHeight;
  });
  return <div ref={log} className="ai-log" aria-live="polite" onScroll={(event) => {
    const box = event.currentTarget;
    if (box.clientHeight) follow.current = box.scrollHeight - box.clientHeight - box.scrollTop <= 1;
  }}>
    {view.messages.map((said, i) => <Fragment key={i}><Said said={said} open={open} /></Fragment>)}
    {view.live && <div className="ai-said">
      <Status steps={view.live.steps} live label={stepLabel} />
      {view.live.text && <Answer text={view.live.text} open={open} />}
    </div>}
  </div>;
}

/** 输入框：Enter 发、Shift+Enter 换行（输入法选字时不发）；在答时「发送」换成「停止」。extra 放在发送前（导图小窗的「点评」），children 放在输入框上面 */
export function AsideInput({ draft, setDraft, running, submit, stop, extra, children, inputRef }: {
  draft: string; setDraft(text: string): void; running: boolean; submit(): void; stop(): void;
  extra?: ReactNode; children?: ReactNode; inputRef?: MutableRefObject<HTMLTextAreaElement | null>;
}) {
  const key = (event: ReactKeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key !== "Enter" || event.shiftKey || composing(event.nativeEvent)) return;
    event.preventDefault();
    submit();
  };
  return <form className="ai-input" onSubmit={(event) => { event.preventDefault(); submit(); }}>
    {children}
    <textarea ref={inputRef} className="pith-field" rows={2} value={draft} aria-label="说点什么" placeholder="说点什么"
      onChange={(event) => setDraft(event.currentTarget.value)} onKeyDown={key} />
    <div className="ai-acts">
      {extra}
      {running
        ? <button type="button" className="pith-button pith-button--s" onClick={stop}>停止</button>
        : <button type="submit" className="pith-button pith-button--s" disabled={!draft.trim()}>发送</button>}
    </div>
  </form>;
}

/** 在答时每 300 毫秒取一次实时的那一句，答完（或这一间关了）就 done。begin 每一回调一次，交回这一回收每一格的函数 */
export function useAsidePoll({ running, live, alive, begin, done, deps }: {
  running: boolean; live(): Promise<MapAiView>; alive(): boolean; begin(): (view: MapAiView) => void; done(): void; deps: unknown[];
}) {
  const calls = useRef({ live, alive, begin, done });
  calls.current = { live, alive, begin, done };
  useEffect(() => {
    if (!running) return;
    const { live, alive, begin, done } = calls.current;
    const take = begin();
    let stop = false;
    let timer = 0;
    const tick = async () => {
      try {
        const next = await live();
        if (stop || !alive()) return;
        take(next);
        if (!next.live) {
          done();
          return;
        }
      } catch (error) {
        if (stop || !alive()) return;
        if (String(error) === CLOSED) {
          done();
          return;
        }
      }
      timer = window.setTimeout(() => void tick(), 300);
    };
    void tick();
    return () => { stop = true; window.clearTimeout(timer); };
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [running, ...deps]);
}
