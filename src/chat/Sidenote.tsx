// 页边注：点开一个编号，在右边展开那一段原文、段落号和页码、对照译文，一步到知识库里那一段、文献库里那本书；
// 网页是那一块、网站和日子，能打开网页、存进知识库（存过了是「知识库里」）。
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type ChatCite } from "@/shared/ipc";
import { useNav } from "@/app/nav";
import { useRead } from "@/reader/useRead";

// 开着几个页边注：右侧浮出栏（SidePanel）看它让开（2.0.0 第 13 期）
let opened = 0;
const listeners = new Set<() => void>();
const subscribe = (f: () => void) => (listeners.add(f), () => void listeners.delete(f));
/** 有页边注开着 */
export const useNoteOpen = () => useSyncExternalStore(subscribe, () => opened > 0);

/** kb：这一回交付卡要存进的库（网页存进同一个）；top：对齐点的那个编号所在的行 */
export function Sidenote({ cite: c, conv, kb, top }: { cite: ChatCite; conv: string; kb: string | null; top?: number }) {
  const nav = useNav();
  const { read, readFile } = useRead();
  useEffect(() => {
    opened++;
    listeners.forEach((f) => f());
    return () => {
      opened--;
      listeners.forEach((f) => f());
    };
  }, []);
  return (
    <span className="side-note pith-sidenote" style={top === undefined ? undefined : { top }}>
      <span className="pith-sidenote-head">
        <i>{c.n}</i>
        {c.kind}
      </span>
      <b>{c.src}</b>
      {c.loc && <span className="loc num">{c.loc}</span>}
      <q className="selectable">{c.text}</q>
      {!!c.images?.length && (
        <span className="side-note-figs">
          {c.images.map((im) => (
            <figure key={im.id}>
              <img src={api.pictureUrl(im)} alt={im.caption} loading="lazy" />
              {im.caption && <figcaption>{im.caption}</figcaption>}
            </figure>
          ))}
        </span>
      )}
      {c.translation && (
        <span className="side-note-zh">
          {c.translationLoc && <span className="loc num">对照 · {c.translationLoc}</span>}
          <q className="selectable">{c.translation}</q>
        </span>
      )}
      <span className="pith-sidenote-go">
        {c.material ? (
          <button className="pith-link" onClick={() => nav.openKb(c.kb ?? null, c.material, c.passage ?? null)}>
            知识库里
          </button>
        ) : (
          typeof c.webPage === "number" && <WebSave cite={c} conv={conv} kb={kb} />
        )}
        {c.url && (
          <button className="pith-link" onClick={() => void api.openUrl(c.url!).catch((e) => nav.say(String(e)))}>
            打开网页
          </button>
        )}
        {typeof c.attachment === "number" && (
          <button className="pith-link" onClick={() => read(c.attachment!, c.pdfPage ?? undefined, c.passage ?? undefined)}>
            阅读
          </button>
        )}
        {typeof c.file === "number" && typeof c.attachment !== "number" && (
          <button className="pith-link" onClick={() => readFile(c.file!, c.pdfPage ?? undefined, c.passage ?? undefined)}>
            阅读
          </button>
        )}
        {c.openFile && c.material && (
          <button className="pith-link" onClick={() => void api.kbOpenFile(c.material!).catch((e) => nav.say(String(e)))}>
            打开原文件
          </button>
        )}
        {typeof c.item === "number" && (
          <button className="pith-link" onClick={() => nav.openItem(c.item!)}>
            文献库
          </button>
        )}
      </span>
    </span>
  );
}

/** 页边注里的网页：存进知识库（存过了就是「知识库里」，点了去看） */
function WebSave({ cite, conv, kb }: { cite: ChatCite; conv: string; kb: string | null }) {
  const nav = useNav();
  const qc = useQueryClient();
  const ref = useRef<HTMLButtonElement>(null);
  const [busy, setBusy] = useState(false);
  const saved = useQuery({ queryKey: ["materials", null], queryFn: () => api.kbMaterials(null), select: (ms) => ms.find((m) => m.sourceKind === "web_page" && m.sourceRef === String(cite.webPage)) ?? null });
  if (saved.data)
    return (
      <button className="pith-link" onClick={() => nav.openKb(saved.data!.kb, saved.data!.uid)}>
        知识库里
      </button>
    );
  return (
    <button
      ref={ref}
      className="pith-link"
      disabled={busy}
      onClick={async () => {
        setBusy(true);
        try {
          await api.kbSaveWeb(cite.webPage!, kb, conv);
          nav.seed(ref.current);
          await qc.invalidateQueries({ queryKey: ["materials"] });
          void qc.invalidateQueries({ queryKey: ["kbs"] });
        } catch (e) {
          nav.say(String(e));
        } finally {
          setBusy(false);
        }
      }}
    >
      存进知识库
    </button>
  );
}
