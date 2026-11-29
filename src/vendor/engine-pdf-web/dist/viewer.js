import { AnnotationEditorParamsType as Params, AnnotationEditorType as Mode, AnnotationMode, GlobalWorkerOptions, getDocument, } from "pdfjs-dist";
import { EventBus, PDFLinkService, PDFViewer } from "pdfjs-dist/web/pdf_viewer.mjs";
import { captureEditors } from "./capture.js";
import { captureFields } from "./forms.js";
/** 读 PDF 自己的目录（只看的用法：左边一栏点了跳页）。目标是命名目的地、页引用都解析成物理页码 */
export async function readOutline(pdf) {
    const items = (await pdf.getOutline() ?? []);
    const page = async (dest) => {
        try {
            const d = typeof dest === "string" ? await pdf.getDestination(dest) : dest;
            if (!Array.isArray(d) || d[0] == null)
                return null;
            const ref = d[0];
            const index = typeof ref === "number" ? ref : await pdf.getPageIndex(ref);
            return index + 1;
        }
        catch {
            return null;
        }
    };
    const walk = async (list) => Promise.all(list.map(async (i) => ({ title: i.title, page: await page(i.dest), children: await walk(i.items ?? []) })));
    return walk(items);
}
const MODES = {
    select: Mode.NONE, highlight: Mode.HIGHLIGHT, textBox: Mode.FREETEXT,
    ink: Mode.INK, image: Mode.STAMP, signature: Mode.SIGNATURE,
};
export class EditorViewer {
    events = new EventBus();
    container;
    #viewer;
    #link;
    #options;
    #listeners = new AbortController();
    #load = null;
    #pdf = null;
    #native = null;
    #editorReady = false;
    #pendingStyle = null;
    #labels = null;
    #signature = null;
    #originals = new Map();
    #findRequest = null;
    #findQuery = "";
    #findResult = null;
    #findIndex = -1;
    #findScrollPage = null;
    #findLayers = new Map();
    #spot = null;
    #spotScroll = undefined;
    #spotLayer = null;
    constructor(options) {
        this.container = options.container;
        this.#options = options;
        GlobalWorkerOptions.workerSrc = options.assets.worker;
        this.container.setAttribute("lang", "");
        this.#link = new PDFLinkService({ eventBus: this.events });
        this.#link.externalLinkEnabled = false;
        const signatureManager = {
            loadSignatures() { },
            destroy() { },
            renderEditButton() { return null; },
            getSignature: ({ editor }) => { void this.#placeSignature(editor); },
        };
        const viewerOptions = {
            container: this.container, viewer: options.viewer, eventBus: this.events,
            linkService: this.#link, annotationMode: AnnotationMode.ENABLE_FORMS,
            annotationEditorMode: Mode.NONE, imageResourcesPath: options.assets.images,
            annotationEditorHighlightColors: "yellow=#FFFF98,green=#53FFBC,blue=#80EBFF,pink=#FFCBE6,red=#FF4F5F",
            enableHighlightFloatingButton: false, signatureManager,
        };
        this.#viewer = new PDFViewer(viewerOptions);
        this.#link.setViewer(this.#viewer);
        const signal = this.#listeners.signal;
        this.events.on("annotationeditoruimanager", ({ uiManager }) => {
            this.#native = uiManager;
        }, { signal });
        this.events.on("annotationeditorlayerrendered", ({ error }) => {
            if (this.#editorReady || error)
                return;
            this.#editorReady = true;
            const pending = this.#pendingStyle;
            this.#pendingStyle = null;
            if (pending)
                this.setStyle(pending.tool, pending.style);
        }, { signal });
        this.events.on("switchannotationeditormode", ({ mode, editId, isFromKeyboard, mustEnterInEditMode, editComment }) => {
            if (this.#native)
                this.#viewer.annotationEditorMode = { mode, editId, isFromKeyboard, mustEnterInEditMode, editComment };
        }, { signal });
        this.events.on("pagechanging", ({ pageNumber }) => {
            options.onPage?.(pageNumber, this.label(pageNumber));
        }, { signal });
        this.events.on("scalechanging", ({ scale }) => options.onScale?.(scale), { signal });
        for (const name of ["pagerender", "pagerendered"]) {
            this.events.on(name, ({ pageNumber }) => {
                if (this.#spot?.page === pageNumber) {
                    this.#drawSpot();
                    if (this.#spotScroll !== undefined)
                        this.#scrollToSpot();
                }
                if (!this.#findResult?.hits.length)
                    return;
                this.#drawFindPage(pageNumber);
                if (this.#findScrollPage === pageNumber)
                    this.#scrollToFind();
            }, { signal });
        }
        this.events.on("annotationeditorstateschanged", () => options.onChange?.(), { signal });
        this.container.addEventListener("input", () => options.onChange?.(), { signal });
        this.container.addEventListener("change", () => options.onChange?.(), { signal });
        this.container.addEventListener("pointerdown", event => {
            const element = event.target;
            if (this.#native?.getMode() === Mode.HIGHLIGHT &&
                element?.matches?.(".textLayer, .textLayer :is([role='img'], .endOfContent, .textLayerImages, .textLayerImagePlaceholder)")) {
                event.stopPropagation();
            }
        }, { capture: true, signal });
        for (const name of ["click", "dblclick"]) {
            this.container.addEventListener(name, event => {
                const element = event.target;
                const link = element?.closest?.(".linkAnnotation a");
                const href = link?.getAttribute("href") ?? "";
                // PDF.js 用空锚点绑定附件、重置表单和命名动作。只放行文档内导航。
                if (element?.closest?.(".fileAttachmentAnnotation, .pushButton") ||
                    (link && (!href.startsWith("#") || href.length === 1))) {
                    event.preventDefault();
                    event.stopPropagation();
                }
            }, { capture: true, signal });
        }
    }
    get document() { return this.#pdf; }
    get pageNumber() { return this.#viewer.currentPageNumber; }
    label(page) { return this.#labels?.[page - 1] ?? null; }
    pageView(page) { return this.#viewer.getPageView(page - 1); }
    goToPage(page) {
        if (!Number.isInteger(page) || page < 1 || page > (this.#pdf?.numPages ?? 0))
            throw new RangeError("页码越界。");
        this.#findScrollPage = null;
        this.#viewer.currentPageNumber = page;
    }
    zoom(scale) { this.#viewer.currentScaleValue = String(scale); }
    /** 跳到物理页 page 上的一点（PDF 坐标）放在左上角（v0.10.0：接着上次读到的地方；PDF.js 的 `updateviewarea` 交的 location.top、left 就是这一点） */
    goToPoint(page, at) {
        if (!Number.isInteger(page) || page < 1 || page > (this.#pdf?.numPages ?? 0))
            throw new RangeError("页码越界。");
        if (!Number.isFinite(at.y))
            return this.goToPage(page);
        this.#findScrollPage = null;
        this.#viewer.scrollPageIntoView({ pageNumber: page, destArray: [null, { name: "XYZ" }, Number.isFinite(at.x) ? at.x : null, at.y, null], allowNegativeOffset: true, ignoreDestinationZoom: true });
    }
    /** 跳页亮框：跳到物理页 page，在那一页亮出几个框（PDF 坐标），和查找的高亮分开。
     *  options.scroll 滚到第一个框（或 options.at）居中；没有框只跳页。样式由 App 定：`.engine-pdf-spot` */
    spotlight(page, rects, options = {}) {
        if (!Number.isInteger(page) || page < 1 || page > (this.#pdf?.numPages ?? 0))
            throw new RangeError("页码越界。");
        this.#spot = rects.length ? { page, rects: rects.map(r => ({ ...r })) } : this.#spot && this.#spot.page === page ? this.#spot : null;
        this.#drawSpot();
        if (options.scroll ?? true) {
            this.#spotScroll = options.at ?? rects[0] ?? null;
            this.#spotPage = page;
            this.#scrollToSpot();
        }
    }
    clearSpotlight() {
        this.#spot = null;
        this.#spotScroll = undefined;
        this.#spotLayer?.remove();
        this.#spotLayer = null;
    }
    #spotPage = 0;
    #scrollToSpot() {
        const at = this.#spotScroll;
        const page = this.#spotPage;
        if (at === undefined || !page)
            return;
        if (at && !this.#viewer.getPageView(page - 1)?.pdfPage) {
            this.#viewer.scrollPageIntoView({ pageNumber: page });
            return;
        }
        this.#spotScroll = undefined;
        this.#viewer.scrollPageIntoView({
            pageNumber: page, ignoreDestinationZoom: true, center: "both",
            destArray: at ? [null, { name: "XYZ" }, at.x + at.width / 2, at.y + at.height / 2, null] : undefined,
        });
    }
    #drawSpot() {
        this.#spotLayer?.remove();
        this.#spotLayer = null;
        const spot = this.#spot;
        if (!spot)
            return;
        const view = this.#viewer.getPageView(spot.page - 1);
        if (!view?.pdfPage || !view.div.querySelector(".canvasWrapper"))
            return;
        const doc = view.div.ownerDocument;
        const layer = doc.createElement("div");
        layer.className = "engine-pdf-spot-layer";
        layer.setAttribute("aria-hidden", "true");
        Object.assign(layer.style, { position: "absolute", inset: "0", pointerEvents: "none", overflow: "hidden", zIndex: "2" });
        const { viewport } = view;
        for (const { x, y, width, height } of spot.rects) {
            const [left, top] = viewport.convertToViewportPoint(x, y);
            const [right, bottom] = viewport.convertToViewportPoint(x + width, y + height);
            const rect = doc.createElement("span");
            rect.className = "engine-pdf-spot";
            Object.assign(rect.style, {
                position: "absolute",
                left: `${100 * Math.min(left, right) / viewport.width}%`,
                top: `${100 * Math.min(top, bottom) / viewport.height}%`,
                width: `${100 * Math.abs(right - left) / viewport.width}%`,
                height: `${100 * Math.abs(bottom - top) / viewport.height}%`,
            });
            layer.append(rect);
        }
        view.div.append(layer);
        this.#spotLayer = layer;
    }
    zoomBy(steps) { this.#viewer.updateScale({ steps }); }
    async find(query, direction = "new") {
        query = query.trim();
        const search = this.#options.search;
        if (!query || !this.#pdf || !search) {
            this.#clearFind();
            this.#notifyFind();
            return;
        }
        if (query === this.#findQuery) {
            if (this.#findRequest)
                return;
            if (this.#findResult) {
                const count = this.#findResult.hits.length;
                if (count) {
                    const step = direction === "previous" ? -1 : 1;
                    this.#selectFind(direction === "new" ? 0 : (this.#findIndex + step + count) % count);
                    this.#notifyFind();
                }
                return;
            }
        }
        this.#clearFind();
        this.#findQuery = query;
        const request = new AbortController();
        this.#findRequest = request;
        this.#notifyFind();
        try {
            const result = await search(query, request.signal);
            if (request !== this.#findRequest)
                return;
            this.#findResult = result;
            if (result.hits.length) {
                const firstPage = result.hits[0].location.page;
                this.#selectFind(0);
                for (const page of new Set(result.hits.map(hit => hit.location.page))) {
                    if (page !== firstPage)
                        this.#drawFindPage(page);
                }
            }
        }
        catch (error) {
            if (!request.signal.aborted) {
                this.#clearFind();
                this.#notifyFind();
                throw error;
            }
        }
        finally {
            if (request === this.#findRequest) {
                this.#findRequest = null;
                this.#notifyFind();
            }
        }
    }
    #clearFind() {
        this.#findRequest?.abort();
        this.#findRequest = null;
        this.#findQuery = "";
        this.#findResult = null;
        this.#findIndex = -1;
        this.#findScrollPage = null;
        for (const layer of this.#findLayers.values())
            layer.remove();
        this.#findLayers.clear();
    }
    #notifyFind() {
        this.#options.onFind?.(this.#findIndex + 1, this.#findResult?.total ?? 0, {
            pending: this.#findRequest !== null, result: this.#findResult,
        });
    }
    #selectFind(index) {
        const hits = this.#findResult.hits;
        const previous = hits[this.#findIndex]?.location.page;
        const page = hits[index].location.page;
        this.#findIndex = index;
        if (previous !== undefined && previous !== page)
            this.#drawFindPage(previous);
        this.#drawFindPage(page);
        this.#findScrollPage = page;
        this.#scrollToFind();
    }
    #scrollToFind() {
        const hit = this.#findResult?.hits[this.#findIndex];
        if (!hit)
            return;
        const { page, rects } = hit.location;
        const rect = rects[0];
        if (rect && !this.#viewer.getPageView(page - 1)?.pdfPage) {
            this.#viewer.scrollPageIntoView({ pageNumber: page });
            return;
        }
        this.#findScrollPage = null;
        this.#viewer.scrollPageIntoView({
            pageNumber: page, ignoreDestinationZoom: true, center: "both",
            destArray: rect ? [null, { name: "XYZ" }, rect.x + rect.width / 2, rect.y + rect.height / 2, null] : undefined,
        });
    }
    #drawFindPage(page) {
        const view = this.#viewer.getPageView(page - 1);
        const previous = this.#findLayers.get(page);
        previous?.remove();
        this.#findLayers.delete(page);
        if (!view?.pdfPage || !view.div.querySelector(".canvasWrapper"))
            return;
        const hits = this.#findResult?.hits ?? [];
        if (!hits.some(hit => hit.location.page === page && hit.location.rects.length))
            return;
        const doc = view.div.ownerDocument;
        const layer = doc.createElement("div");
        layer.className = "engine-pdf-find-layer";
        layer.setAttribute("aria-hidden", "true");
        Object.assign(layer.style, { position: "absolute", inset: "0", pointerEvents: "none", overflow: "hidden", zIndex: "4" });
        const { viewport } = view;
        hits.forEach(({ location }, index) => {
            if (location.page !== page)
                return;
            for (const { x, y, width, height } of location.rects) {
                const [left, top] = viewport.convertToViewportPoint(x, y);
                const [right, bottom] = viewport.convertToViewportPoint(x + width, y + height);
                const rect = doc.createElement("span");
                rect.className = "engine-pdf-find-match";
                rect.dataset.current = String(index === this.#findIndex);
                Object.assign(rect.style, {
                    position: "absolute",
                    left: `${100 * Math.min(left, right) / viewport.width}%`,
                    top: `${100 * Math.min(top, bottom) / viewport.height}%`,
                    width: `${100 * Math.abs(right - left) / viewport.width}%`,
                    height: `${100 * Math.abs(bottom - top) / viewport.height}%`,
                });
                layer.append(rect);
            }
        });
        if (layer.childElementCount) {
            view.div.append(layer);
            this.#findLayers.set(page, layer);
        }
    }
    async open(bytes, password) {
        const previous = this.#load;
        this.#reset();
        const assets = this.#options.assets;
        const task = getDocument({
            data: bytes.slice(), password, cMapUrl: assets.cmaps, standardFontDataUrl: assets.fonts,
            wasmUrl: assets.wasm, iccUrl: assets.iccs, enableXfa: false,
        });
        this.#load = task;
        await previous?.destroy();
        try {
            const pdf = await task.promise;
            const labels = await pdf.getPageLabels();
            if (task !== this.#load)
                throw new Error("打开操作已取消。");
            this.#pdf = pdf;
            this.#labels = labels;
            const initialized = new Promise(resolve => {
                this.events.on("pagesinit", () => {
                    this.#viewer.currentScaleValue = "page-width";
                    this.#viewer.setPageLabels(this.#labels);
                    this.#options.onPage?.(1, this.label(1));
                    resolve();
                }, { once: true });
            });
            this.#viewer.setDocument(pdf);
            this.#link.setDocument(pdf);
            await initialized;
            return pdf;
        }
        catch (error) {
            if (task === this.#load)
                this.#reset();
            await task.destroy();
            throw error;
        }
    }
    async close() {
        const task = this.#load;
        this.#reset();
        this.#load = null;
        await task?.destroy();
    }
    async destroy() {
        this.#listeners.abort();
        await this.close();
    }
    #reset() {
        this.clearSpotlight();
        this.#clearFind();
        this.#notifyFind();
        this.#native = null;
        this.#editorReady = false;
        this.#pendingStyle = null;
        this.#pdf = null;
        this.#labels = null;
        this.#originals.clear();
        this.#viewer.setDocument(null);
        this.#link.setDocument(null);
        this.#signature?.reject(new Error("签名操作已取消。"));
        this.#signature = null;
    }
    async select(tool) {
        if (!this.#native)
            throw new Error("请先打开 PDF。");
        const mode = MODES[tool];
        // 6.5 的 setter 接受对象，getter 返回当前模式数字。
        if (this.#viewer.annotationEditorMode === mode)
            return;
        await new Promise(resolve => {
            const changed = (event) => {
                if (event.mode !== mode)
                    return;
                this.events.off("annotationeditormodechanged", changed);
                resolve();
            };
            this.events.on("annotationeditormodechanged", changed);
            this.#viewer.annotationEditorMode = { mode };
        });
    }
    setStyle(tool, style) {
        const native = this.#native;
        if (!native)
            return;
        if (!this.#editorReady) {
            this.#pendingStyle = { tool, style };
            return;
        }
        if (tool === "highlight") {
            if (style.color)
                native.updateParams(Params.HIGHLIGHT_COLOR, style.color);
        }
        else if (tool === "textBox") {
            if (style.color)
                native.updateParams(Params.FREETEXT_COLOR, style.color);
            if (style.fontSize !== undefined)
                native.updateParams(Params.FREETEXT_SIZE, style.fontSize);
        }
        else if (tool === "ink") {
            if (style.color)
                native.updateParams(Params.INK_COLOR, style.color);
            if (style.opacity !== undefined)
                native.updateParams(Params.INK_OPACITY, style.opacity);
            if (style.width !== undefined)
                native.updateParams(Params.INK_THICKNESS, style.width);
        }
    }
    insertText() { this.#native?.updateParams(Params.CREATE, {}); }
    deleteSelected() { this.#native?.delete(); }
    undo() { this.#native?.undo(); }
    redo() { this.#native?.redo(); }
    command(apply, undo) {
        if (!this.#native)
            throw new Error("请先打开 PDF。");
        this.#native.addCommands({ cmd: apply, undo, mustExec: true });
    }
    setSelectedComment(text) {
        const editor = (this.#native?.getActive() ?? this.#native?.firstSelectedEditor);
        if (!editor)
            return false;
        const previous = editor.comment;
        this.command(() => {
            editor.comment = text || null;
            this.#options.onChange?.();
        }, () => {
            editor.comment = previous;
            this.#options.onChange?.();
        });
        return true;
    }
    async insertImage(file) {
        await this.select("image");
        this.#native.updateParams(Params.CREATE, { bitmapFile: file });
    }
    async insertSignature(input) {
        await this.select("signature");
        if (this.#signature)
            throw new Error("正在创建签名。");
        await new Promise((resolve, reject) => {
            this.#signature = { input, resolve, reject };
            try {
                this.#native.updateParams(Params.CREATE, {});
            }
            catch (error) {
                this.#signature = null;
                reject(error);
            }
        });
    }
    async #placeSignature(editor) {
        const pending = this.#signature;
        if (!pending) {
            editor.remove();
            return;
        }
        const { input } = pending;
        try {
            let data;
            if (input.kind === "text") {
                data = editor.getFromText(input.text, { fontFamily: input.fontFamily ?? "serif", fontStyle: "italic", fontWeight: "normal" });
            }
            else if (input.kind === "draw") {
                data = editor.getDrawnSignature({
                    curves: input.strokes.map(stroke => ({ points: stroke.flatMap(({ x, y }) => [x, y]) })),
                    width: input.width, height: input.height, thickness: input.thickness,
                });
            }
            else {
                const bitmap = await createImageBitmap(input.file);
                try {
                    data = await editor.getFromImage(bitmap);
                }
                finally {
                    bitmap.close();
                }
            }
            if (pending !== this.#signature) {
                editor.remove();
                return;
            }
            if (!data)
                throw new Error("签名没有可绘制的内容。");
            editor.addSignature(data, 40, "签名");
            pending.resolve();
        }
        catch (error) {
            editor.remove();
            pending.reject(error);
        }
        finally {
            if (this.#signature === pending)
                this.#signature = null;
        }
    }
    async capture(fields) {
        const pdf = this.#pdf;
        if (!pdf)
            throw new Error("请先打开 PDF。");
        this.#native?.commitOrRemove();
        const map = pdf.annotationStorage.serializable.map ?? new Map();
        const edits = await captureEditors(map, { resolveExisting: (id, page) => this.#findOriginal(id, page) });
        const fill = fields.length ? captureFields(fields, await pdf.getFieldObjects(), map) : [];
        return { ...edits, fill };
    }
    async #findOriginal(id, page) {
        const direct = (await this.#lookup(page)).get(id);
        if (direct)
            return direct;
        for (let other = 1; other <= (this.#pdf?.numPages ?? 0); other++) {
            if (other === page)
                continue;
            const found = (await this.#lookup(other)).get(id);
            if (found)
                return found;
        }
        return undefined;
    }
    #lookup(page) {
        let result = this.#originals.get(page);
        if (!result) {
            result = this.#matchAnnotations(page);
            this.#originals.set(page, result);
        }
        return result;
    }
    async #matchAnnotations(page) {
        const pdf = this.#pdf;
        if (!pdf || !this.#options.annotations)
            return new Map();
        const original = await this.#options.annotations(page);
        const native = (await (await pdf.getPage(page)).getAnnotations({ intent: "any" })).filter(annotation => !["Popup", "Widget"].includes(annotation.subtype));
        const kinds = {
            Highlight: "highlight", Underline: "underline", StrikeOut: "strikeout", Text: "note",
            FreeText: "textBox", Ink: "ink", Square: "rectangle", Circle: "ellipse", Stamp: "image", Link: "link",
        };
        const matchesType = (entry, mark) => entry.subtype === "Line" ? mark.kind === "line" || mark.kind === "arrow" :
            mark.kind === "other" ? mark.subtype === entry.subtype : kinds[entry.subtype] === mark.kind;
        const aligned = native.length === original.length && native.every((entry, i) => matchesType(entry, original[i]));
        const map = new Map();
        native.forEach((entry, i) => {
            const rect = entry.rect;
            if (!rect || rect.length !== 4)
                return;
            const candidates = original.filter(mark => matchesType(entry, mark) &&
                [mark.rect.x, mark.rect.y, mark.rect.x + mark.rect.width, mark.rect.y + mark.rect.height]
                    .every((value, index) => Math.abs(value - rect[index]) < 1));
            if (candidates.length === 1)
                map.set(entry.id, candidates[0]);
            else if (aligned && candidates.includes(original[i]))
                map.set(entry.id, original[i]);
        });
        return map;
    }
}
