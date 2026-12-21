// engine-pdf 的 Web 套件要的资源（阅读器单独打包，第一次阅读时才加载）：PDF.js 的 worker、字体编码表（cmaps）、
// 替代字体、wasm、色彩管理、PDF 自带标注的图标（vite.config.ts 的 pdfjsAssets 提供）。pdfjs-dist 只用 Pith 这一份（vite 的 dedupe）。
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import "pdfjs-dist/web/pdf_viewer.css";
import "./reader.css";

/** 运行时资源，相对当前页面 */
const asset = (dir: string) => new URL(`pdfjs/${dir}/`, document.baseURI).href;

export function assets() {
  return { worker: workerUrl, cmaps: asset("cmaps"), fonts: asset("standard_fonts"), wasm: asset("wasm"), iccs: asset("iccs"), images: asset("images") };
}

/** 从文件库取 PDF（rl-file 协议）。出错时把 Rust 给的中文原因抛出来。 */
export async function fetchPdf(url: string, hashed = false) {
  const r = await fetch(url);
  if (!r.ok) throw new Error((await r.text()) || `读取文件失败（${r.status}）`);
  const bytes = new Uint8Array(await r.arrayBuffer());
  // 指纹只有本机 PDF 要（按它记阅读位置）
  return { bytes, sha256: hashed ? r.headers.get("X-Pith-Pdf-Sha256") ?? await sha256Hex(bytes) : null };
}

/** 响应头读不到时自己算；算的是拿到手的这些字节。 */
async function sha256Hex(bytes: Uint8Array<ArrayBuffer>) {
  if (!globalThis.crypto?.subtle) return null;
  return Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)), (b) => b.toString(16).padStart(2, "0")).join("");
}
