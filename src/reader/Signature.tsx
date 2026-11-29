// 签名（1.2.0 第 5 期，decisions/0042）：存过的点一下就签；新的三种：手写、打字、图片。
// 选好交给 engine-pdf 套件的 insertSignature（PDF.js 的签名编辑器放在这一页上，能拖、能拉大小），
// 存的时候连同填的表单一起另存成「签好的」新附件。签名存在 Pith 里（Rust 的 reader::signatures）。
import { useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ImagePlus, X } from "lucide-react";
import type { Point, SignatureInput } from "@elenskye/engine-pdf-web";
import { api, type SavedSignature, type SignatureKind } from "@/shared/ipc";
import { Modal, useUi } from "@/shared/ui";

const FONT = "Newsreader";
const PAD = { width: 420, height: 150 };

/** 存下来的签名 → 套件要的 */
export async function toInput(s: { kind: SignatureKind; data: Record<string, unknown> }): Promise<SignatureInput> {
  if (s.kind === "text") return { kind: "text", text: String(s.data.text ?? ""), fontFamily: String(s.data.fontFamily ?? FONT) };
  if (s.kind === "draw") {
    const d = s.data as { strokes: Point[][]; width: number; height: number; thickness: number };
    return { kind: "draw", strokes: d.strokes, width: d.width, height: d.height, thickness: d.thickness };
  }
  return { kind: "image", file: await (await fetch(String(s.data.dataUrl))).blob() };
}

export function SignatureDialog({ onPick, onClose }: { onPick: (input: SignatureInput) => void; onClose: () => void }) {
  const ui = useUi();
  const qc = useQueryClient();
  const saved = useQuery({ queryKey: ["signatures"], queryFn: api.signaturesList });
  const [mode, setMode] = useState<SignatureKind>("draw");
  const [strokes, setStrokes] = useState<Point[][]>([]);
  const [text, setText] = useState("");
  const [image, setImage] = useState<string | null>(null);
  const [keep, setKeep] = useState(true);
  const fileInput = useRef<HTMLInputElement>(null);

  const draft = (): { kind: SignatureKind; data: Record<string, unknown> } | null => {
    if (mode === "draw") return strokes.some((s) => s.length > 1) ? { kind: "draw", data: { strokes: strokes.filter((s) => s.length > 0), ...PAD, thickness: 2.4 } } : null;
    if (mode === "text") return text.trim() ? { kind: "text", data: { text: text.trim(), fontFamily: FONT } } : null;
    return image ? { kind: "image", data: { dataUrl: image } } : null;
  };

  const use = async (s: { kind: SignatureKind; data: Record<string, unknown> }, id?: number) => {
    try {
      if (id !== undefined) void api.signaturesUsed(id).catch(() => {});
      else if (keep) await api.signaturesAdd(s.kind, s.data);
      void qc.invalidateQueries({ queryKey: ["signatures"] });
      onPick(await toInput(s));
    } catch (e) {
      ui.notify(String(e), "error");
    }
  };

  const remove = async (id: number) => {
    try {
      await api.signaturesDelete(id);
      void qc.invalidateQueries({ queryKey: ["signatures"] });
    } catch (e) {
      ui.notify(String(e), "error");
    }
  };

  const pickImage = (f: File | undefined) => {
    if (!f) return;
    if (!/^image\/(png|jpeg)$/.test(f.type)) return ui.notify("签名图片只能是 PNG 或 JPEG", "error");
    if (f.size > 1_400_000) return ui.notify("这张图太大（超过 1.4 MB），换一张小一点的", "error");
    const r = new FileReader();
    r.onload = () => setImage(String(r.result));
    r.readAsDataURL(f);
  };

  const d = draft();
  const list = saved.data ?? [];
  return (
    <Modal title="签名" onClose={onClose} width="w-[520px]">
      {list.length > 0 && (
        <section className="rd-sig-saved">
          <h3>存过的，点一下就签</h3>
          <div>
            {list.map((s) => (
              <div key={s.id} className="rd-sig-card">
                <button onClick={() => void use(s, s.id)} aria-label="用这个签名">
                  <Preview s={s} />
                </button>
                <button className="rd-sig-x" onClick={() => void remove(s.id)} title="删掉这个签名" aria-label="删掉这个签名">
                  <X size={12} />
                </button>
              </div>
            ))}
          </div>
        </section>
      )}
      <section className="rd-sig-new">
        <div className="rd-org-tabs" role="tablist">
          {(
            [
              ["draw", "手写"],
              ["text", "打字"],
              ["image", "图片"],
            ] as const
          ).map(([k, l]) => (
            <button key={k} role="tab" aria-selected={mode === k} className={mode === k ? "is-on" : ""} onClick={() => setMode(k)}>
              {l}
            </button>
          ))}
        </div>
        {mode === "draw" && <DrawPad strokes={strokes} onChange={setStrokes} />}
        {mode === "text" && (
          <div className="rd-sig-type">
            <input autoFocus value={text} onChange={(e) => setText(e.target.value)} placeholder="打你的名字" className="pith-field selectable" maxLength={80} />
            <p style={{ fontFamily: FONT }}>{text.trim() || " "}</p>
          </div>
        )}
        {mode === "image" && (
          <div className="rd-sig-image">
            {image ? <img src={image} alt="签名图片" /> : <p>一张白底或透明底的签名照片（PNG、JPEG）</p>}
            <button className="pith-button pith-button--quiet" onClick={() => fileInput.current?.click()}>
              <ImagePlus size={14} /> {image ? "换一张…" : "选一张图片…"}
            </button>
            <input ref={fileInput} type="file" accept="image/png,image/jpeg" hidden onChange={(e) => pickImage(e.target.files?.[0])} />
          </div>
        )}
      </section>
      <footer className="pith-dialog-acts rd-sig-foot">
        <label className="rd-check">
          <input type="checkbox" className="pith-check" checked={keep} onChange={(e) => setKeep(e.target.checked)} />
          <span>存下来，下次直接用</span>
        </label>
        <span className="flex-1" />
        <button className="pith-button pith-button--quiet" onClick={onClose}>
          取消
        </button>
        <button className="pith-button" disabled={!d} onClick={() => d && void use(d)}>
          放到这一页
        </button>
      </footer>
    </Modal>
  );
}

/** 手写板：按住画，几笔都行 */
function DrawPad({ strokes, onChange }: { strokes: Point[][]; onChange: (s: Point[][]) => void }) {
  const ref = useRef<SVGSVGElement>(null);
  const live = useRef<Point[] | null>(null);
  const at = (e: React.PointerEvent): Point => {
    const r = ref.current!.getBoundingClientRect();
    return { x: ((e.clientX - r.left) * PAD.width) / r.width, y: ((e.clientY - r.top) * PAD.height) / r.height };
  };
  return (
    <div className="rd-sig-pad">
      <svg
        ref={ref}
        viewBox={`0 0 ${PAD.width} ${PAD.height}`}
        onPointerDown={(e) => {
          e.currentTarget.setPointerCapture(e.pointerId);
          live.current = [at(e)];
          onChange([...strokes, live.current]);
        }}
        onPointerMove={(e) => {
          if (!live.current) return;
          live.current = [...live.current, at(e)];
          onChange([...strokes.slice(0, -1), live.current]);
        }}
        onPointerUp={() => (live.current = null)}
        onPointerCancel={() => (live.current = null)}
        aria-label="手写板：按住画"
      >
        <line x1="24" x2={PAD.width - 24} y1={PAD.height - 34} y2={PAD.height - 34} className="rd-sig-line" />
        {strokes.map((s, i) => (
          <polyline key={i} points={s.map((p) => `${p.x},${p.y}`).join(" ")} />
        ))}
      </svg>
      {strokes.length === 0 ? (
        <span className="rd-sig-hint">在这里按住写</span>
      ) : (
        <button className="pith-link rd-sig-clear" onClick={() => onChange([])}>
          清掉重写
        </button>
      )}
    </div>
  );
}

function Preview({ s }: { s: SavedSignature }) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => setUrl(s.kind === "image" ? String(s.data.dataUrl) : null), [s]);
  if (s.kind === "text") return <span style={{ fontFamily: String(s.data.fontFamily ?? FONT) }}>{String(s.data.text)}</span>;
  if (s.kind === "image") return url ? <img src={url} alt="" /> : null;
  const d = s.data as { strokes: Point[][]; width: number; height: number };
  return (
    <svg viewBox={`0 0 ${d.width} ${d.height}`}>
      {d.strokes.map((st, i) => (
        <polyline key={i} points={st.map((p) => `${p.x},${p.y}`).join(" ")} />
      ))}
    </svg>
  );
}
