export function remapOutline(items, mapPage) {
    return items.map(({ title, target, children }) => {
        if (target.kind === "page") {
            const page = mapPage(target.page);
            target = page === undefined ? { kind: "none" } : { ...target, page };
        }
        return { title, target: { ...target }, ...(children?.length && { children: remapOutline(children, mapPage) }) };
    });
}
export class OutlineEditor {
    #items;
    #changed = false;
    constructor(items) {
        this.#items = remapOutline(items, page => page);
    }
    get items() {
        return remapOutline(this.#items, page => page);
    }
    plan() {
        return this.#changed ? this.items : undefined;
    }
    insert(parent, item) {
        this.#children(parent).push(remapOutline([item], page => page)[0]);
        this.#changed = true;
    }
    rename(path, title) {
        this.#item(path).title = title;
        this.#changed = true;
    }
    remove(path) {
        this.#item(path);
        this.#children(path.slice(0, -1)).splice(path[path.length - 1], 1);
        this.#changed = true;
    }
    move(path, parent, index) {
        const item = this.#item(path);
        if (parent.length >= path.length && path.every((part, i) => part === parent[i])) {
            throw new RangeError("目录不能移入自己的下级。");
        }
        const origin = this.#children(path.slice(0, -1));
        const destination = this.#children(parent);
        const length = destination.length - Number(origin === destination);
        if (!Number.isInteger(index) || index < 0 || index > length)
            throw new RangeError("目录位置无效。");
        origin.splice(path[path.length - 1], 1);
        destination.splice(index, 0, item);
        this.#changed = true;
    }
    // 未编辑的目录由 Rust 随页序映射。仅调整已经编辑的输出页码。
    remap(mapPage) {
        this.#items = remapOutline(this.#items, mapPage);
    }
    #item(path) {
        if (!path.length)
            throw new RangeError("缺少目录项。");
        let items = this.#items;
        let item;
        for (const index of path) {
            item = items?.[index];
            if (!item)
                throw new RangeError("找不到目录项。");
            items = item.children;
        }
        return item;
    }
    #children(path) {
        return path.length ? this.#item(path).children ??= [] : this.#items;
    }
}
