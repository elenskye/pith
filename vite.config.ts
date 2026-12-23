import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { fileURLToPath } from "node:url";
import { createReadStream, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { labShell } from "./scripts/lab-shell.ts";

/**
 * pdf.js 运行时按需取的资源：CJK 等字体编码表（cmaps）、未嵌入字体的替代字体（standard_fonts）、
 * 图片解码与色彩管理（wasm、iccs）。开发时从 node_modules 直接给，打包时复制到 dist/pdfjs/。
 * 不带 PDF 内嵌脚本的解释器（quickjs）与无 wasm 时的后备脚本：App 不运行 PDF 里的脚本，WebKit 支持 wasm。
 */
function pdfjsAssets(): Plugin {
  const root = fileURLToPath(new URL("./node_modules/pdfjs-dist/", import.meta.url));
  // images：PDF 自带标注（便签等）的图标，在 web/ 下面（engine-pdf 的阅读器传 imageResourcesPath）
  const dirs = ["cmaps", "standard_fonts", "wasm", "iccs", "images"];
  const at = (dir: string) => join(root, dir === "images" ? "web/images" : dir);
  const wanted = (dir: string, name: string) => dir !== "wasm" || ["jbig2.wasm", "openjpeg.wasm", "qcms_bg.wasm"].includes(name) || name.startsWith("LICENSE");
  const types: Record<string, string> = { wasm: "application/wasm", ttf: "font/ttf", svg: "image/svg+xml" };
  return {
    name: "pdfjs-assets",
    configureServer(server) {
      server.middlewares.use("/pdfjs/", (req, res, next) => {
        const [dir, name, ...rest] = decodeURIComponent((req.url ?? "").split("?")[0]).replace(/^\/+/, "").split("/");
        if (!dirs.includes(dir) || !name || rest.length > 0 || name.includes("..") || !wanted(dir, name)) return next();
        const file = join(at(dir), name);
        try {
          if (!statSync(file).isFile()) return next();
        } catch {
          return next();
        }
        res.setHeader("Content-Type", types[name.split(".").pop() ?? ""] ?? "application/octet-stream");
        createReadStream(file).pipe(res);
      });
    },
    generateBundle() {
      for (const dir of dirs) {
        for (const name of readdirSync(at(dir)).filter((n) => wanted(dir, n))) {
          this.emitFile({ type: "asset", fileName: `pdfjs/${dir}/${name}`, source: readFileSync(join(at(dir), name)) });
        }
      }
    },
  };
}

// 固定端口：tauri.conf.json 的 devUrl 指向这里（避开 Pomelo 的 1420 与 Word PoC 的 3127）。
export default defineConfig({
  plugins: [react(), tailwindcss(), pdfjsAssets(), labShell()],
  // engine-pdf 的 Web 套件是 link: 进来的（src/vendor/engine-pdf-web，钉 tag 编译好的）：pdfjs-dist 只用 Pith 这一份
  resolve: { alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) }, dedupe: ["pdfjs-dist"] },
  clearScreen: false,
  server: {
    port: 1430,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**", "**/crates/**", "**/local/**", "**/target/**"] },
  },
});
