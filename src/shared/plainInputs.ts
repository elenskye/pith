// macOS 的自动更正、自动大写、拼写检查、写作建议、自动填充会悄悄改写输入框里的字
// （实测：搜索框输入 risk 变成 Risk），它弹出的更正提示还会吞掉紧接着的一两次点击。
// 文献库里的作者名、标题、DOI 必须原样保存，所以 App 里所有文本框一律关掉这些功能。
// spellcheck / writingsuggestions 会从祖先继承，写在 index.html 的 <html> 上；其余逐个加。

const OFF: [string, string][] = [
  ["autocomplete", "off"],
  ["autocorrect", "off"],
  ["autocapitalize", "off"],
  ["spellcheck", "false"],
  ["writingsuggestions", "false"],
];

const NON_TEXT = new Set(["checkbox", "radio", "button", "submit", "reset", "file", "color", "range", "hidden", "image"]);

function quiet(el: Element) {
  const text = el instanceof HTMLTextAreaElement || (el instanceof HTMLInputElement && !NON_TEXT.has(el.type));
  if (!text) return;
  for (const [k, v] of OFF) if (!el.hasAttribute(k)) el.setAttribute(k, v);
}

function scan(node: Node) {
  if (!(node instanceof Element)) return;
  quiet(node);
  node.querySelectorAll("input, textarea").forEach(quiet);
}

/** 启动时调用一次：现在和以后出现的文本框都关掉系统的输入辅助 */
export function installPlainInputs(root: HTMLElement = document.body) {
  scan(root);
  new MutationObserver((records) => {
    for (const r of records) r.addedNodes.forEach(scan);
  }).observe(root, { childList: true, subtree: true });
}

/** 右键的系统菜单只在有用的地方留着：文本框里（剪切、粘贴）、选中了字（拷贝、查询）。别处 WKWebView 给的只有一条「Reload」，拦掉 */
export function keepsSystemMenu(target: EventTarget | null, selected: string): boolean {
  const el = target instanceof Element ? target : null;
  if (el?.closest("input, textarea, [contenteditable]")) return true;
  return selected.trim().length > 0;
}

/** 启动时调用一次（只在打包的 App 里：开发时留着系统菜单的「检查元素」）。自己画菜单的地方照旧，它们本来就拦了 */
export function installContextMenuGuard() {
  window.addEventListener("contextmenu", (e) => {
    if (!keepsSystemMenu(e.target, window.getSelection()?.toString() ?? "")) e.preventDefault();
  });
}
