"""读 Markdown / txt，分段，盖掉不算正文的字；位置始终能对回原文件。"""

import bisect
import os
import re


class AuditError(Exception):
    """给用的人看的一句话。"""


MARKDOWN = (".md", ".markdown")
SUFFIXES = MARKDOWN + (".txt",)
# 报告文件夹里不是正文的
NOT_BODY = ("大纲.md", "参考文献.md")

# 盖掉的字换成它：长度不变，位置不用换算
HIDDEN = "\x00"

HAN = "\u2e80-\u2fdf\u3005-\u3007\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff\U00020000-\U0003ffff"
# 按字算的：汉字、假名、谚文
CJK = HAN + "\u3040-\u30ff\u31f0-\u31ff\uac00-\ud7af"
IS_CJK = re.compile(f"[{CJK}\u3000-\u303f\uff00-\uffef]")

FENCE = re.compile(r"\s*(`{3,}|~{3,})(.*)$")
HEADING = re.compile(r" {0,3}(#{1,6})(?:\s+(.*?))?(?:\s+#+)?\s*$")
UNDERLINE = re.compile(r" {0,3}(=+|-{2,})\s*$")
RULE = re.compile(r" {0,3}([-*_])(?:[ \t]*\1){2,}[ \t]*$")
QUOTE = re.compile(r" {0,3}>")
ITEM = re.compile(r"[ \t]*(?:[-*+]|\d{1,9}[.)])[ \t]+")
FOOTNOTE = re.compile(r" {0,3}\[\^[^\]]+\]:[ \t]*")
LINK_DEFINITION = re.compile(r" {0,3}\[[^\]^][^\]]*\]:\s*\S+")
TABLE = re.compile(r" {0,3}\|")

REFERENCES = re.compile(
    r"\W*(?:第?[\d一二三四五六七八九十]+[章节、.．]?[\s、.．]*)?"
    r"(?:主要)?(?:参\s*考\s*文\s*献|引用文献|参考书目|references?|bibliography|works cited|literature cited)\W*$",
    re.IGNORECASE,
)
AFTER_REFERENCES = re.compile(r"\W*(?:附\s*录|致\s*谢|后\s*记|appendi(?:x|ces)\b|acknowledge?ments?\b)", re.IGNORECASE)

ESCAPE = re.compile(r"\\([\\`*_{}\[\]()#+\-.!|>~$])")
# （模式，留下的那一组；None 是整个盖掉）
CITED = [
    (re.compile(r"\{\{.*?\}\}", re.DOTALL), None),
    (re.compile(r"\[[^\[\]]*(?<![A-Za-z0-9.])@[^\[\]]+\]"), None),
    (re.compile(r"[\[［]\s*\d+(?:\s*[,，、;；\-–—~～]\s*\d+)*\s*[\]］]"), None),
    (re.compile(r"https?://[^\s<>（）()\[\]【】《》，。；、“”\"]+"), None),
]
INLINE = [
    (re.compile(r"(?<!`)(`+)(?!`).+?(?<!`)\1(?!`)", re.DOTALL), None),
    (re.compile(r"<!--.*?-->", re.DOTALL), None),
    (re.compile(r"\$\$.+?\$\$|\\\(.+?\\\)|\\\[.+?\\\]", re.DOTALL), None),
    (re.compile(r"\$(?![\s$])[^$]*?(?<!\s)\$(?!\d)"), None),
    (re.compile(r"!\[[^\]]*\]\((?:[^()]|\([^()]*\))*\)(?:\{[^}]*\})?"), None),
    (re.compile(r"\[\^[^\]]+\]"), None),
    (re.compile(r"\[\[(?:[^\[\]|]*\|)?([^\[\]|]+)\]\]"), 1),
    (re.compile(r"\[([^\[\]]*)\]\((?:[^()]|\([^()]*\))*\)"), 1),
    (re.compile(r"\[([^\[\]]+)\]\[[^\[\]]*\]"), 1),
    *CITED,
    (re.compile(r"</?[A-Za-z][^<>]*>"), None),
    (re.compile(r"\{[#.][^{}]*\}"), None),
    (re.compile(r"(?<![A-Za-z0-9.@])@[A-Za-z0-9_](?:[A-Za-z0-9_:/\-]|\.(?=[A-Za-z0-9]))*"), None),
    (re.compile(r"\*{1,3}|~~|==|(?<![A-Za-z0-9])_{1,3}|_{1,3}(?![A-Za-z0-9])"), None),
]


class Block:
    """一段。`paragraph` 从 1 起，标题没有段号；`masked` 和原文那一截一样长。"""

    __slots__ = ("kind", "paragraph", "start", "end", "masked")

    def __init__(self, kind, start, end, masked):
        self.kind = kind
        self.paragraph = None
        self.start = start
        self.end = end
        self.masked = masked


class Document:
    def __init__(self, name, text, markdown):
        self.name = name
        self.text = text
        self.starts = [0]
        for m in re.finditer("\n", text):
            self.starts.append(m.end())
        self.skipped = []
        self.blocks = _markdown(self) if markdown else _plain(self)
        number = 0
        for block in self.blocks:
            if block.kind != "heading":
                number += 1
                block.paragraph = number

    def line(self, offset):
        return bisect.bisect_right(self.starts, offset)

    def _skip_references(self, first, last):
        self.skipped.append({"file": self.name, "lines": [first + 1, last], "why": "参考文献"})


def _hide(scan, rules):
    for pattern, keep in rules:
        found = list(pattern.finditer(scan))
        if not found:
            continue
        chars = list(scan)
        for m in found:
            a, b = m.span()
            chars[a:b] = HIDDEN * (b - a)
            if keep:
                c, d = m.span(keep)
                chars[c:d] = scan[c:d]
        scan = "".join(chars)
    return scan


def _mask(raw, prefix):
    """盖掉一段 Markdown 里不是正文的字；`prefix` 是行首的列表符号、`>` 这些。"""
    scan = prefix.sub(lambda m: HIDDEN * len(m.group()), raw) if prefix else raw
    escaped = []
    if "\\" in scan:
        def cover(m):
            # `\(`、`\[` 在前面没有配上对时才是转义；公式先认
            escaped.append((m.start() + 1, m.group(1)))
            return HIDDEN + "x"
        scan = _hide(scan, INLINE[2:3])
        scan = ESCAPE.sub(cover, scan)
    scan = _hide(scan, INLINE)
    if escaped:
        chars = list(scan)
        for at, char in escaped:
            if chars[at] != HIDDEN:
                chars[at] = char
        scan = "".join(chars)
    return scan


PREFIX = {
    "heading": re.compile(r"\A {0,3}#{1,6}|\s#+\s*\Z"),
    "quote": re.compile(r"^ {0,3}(?:>[ \t]?)+", re.MULTILINE),
    "list": re.compile(r"\A[ \t]*(?:[-*+]|\d{1,9}[.)])[ \t]+(?:\[[ xX]\][ \t]+)?"),
    "note": re.compile(r"\A {0,3}\[\^[^\]]+\]:[ \t]*"),
}


def _markdown(doc):
    lines = doc.text.split("\n")
    blocks = []
    open_block = []  # [种类, 第一行, 最后一行的下一行]
    references = None  # (标题的级, 哪一行起)

    def close():
        if open_block:
            kind, first, last = open_block
            if references is None:
                start, end = doc.starts[first], doc.starts[last - 1] + len(lines[last - 1])
                masked = _mask(doc.text[start:end], PREFIX.get(kind))
                if masked.strip(HIDDEN + " \t\r\n"):
                    blocks.append(Block(kind, start, end, masked))
            open_block.clear()

    def until(i, done):
        """从第 i 行往下找第一行 `done` 的，交回它的下一行；没有就到文件末尾。"""
        while i < len(lines) and not done(lines[i]):
            i += 1
        return min(i + 1, len(lines))

    i = 0
    if lines[0].rstrip() == "---":
        end = until(1, lambda s: s.rstrip() in ("---", "..."))
        # 没有收尾的不是 YAML 头，是一条分隔线
        if lines[end - 1].rstrip() in ("---", "...") and end > 1:
            i = end
    while i < len(lines):
        line = lines[i]
        bare = line.strip()
        if not bare:
            close()
            i += 1
            continue
        fence = FENCE.match(line)
        if fence and not (fence.group(1)[0] == "`" and "`" in fence.group(2)):
            close()
            mark = fence.group(1)
            i = until(i + 1, lambda s: set(s.strip()) == {mark[0]} and len(s.strip()) >= len(mark))
            continue
        if bare.startswith("$$") and bare.count("$$") == 1:
            close()
            i = until(i + 1, lambda s: "$$" in s)
            continue
        if bare.startswith("\\[") and "\\]" not in bare:
            close()
            i = until(i + 1, lambda s: "\\]" in s)
            continue
        if bare.startswith("<!--") and "-->" not in bare:
            close()
            i = until(i + 1, lambda s: "-->" in s)
            continue
        if not open_block and re.match(r"(?: {4}|\t)", line) and not IS_CJK.search(line) \
                and not ITEM.match(line) and not (blocks and blocks[-1].kind == "list"):
            i += 1  # 缩进的代码；中文稿常拿空格缩进段首，有汉字的不算
            continue
        heading = HEADING.match(line)
        under = open_block and open_block[0] == "text" and open_block[2] - open_block[1] == 1 and UNDERLINE.match(line)
        if heading or under:
            if under:
                level, title = (1 if bare[0] == "=" else 2), lines[i - 1]
                first = i - 1
                open_block.clear()
            else:
                close()
                level, title, first = len(heading.group(1)), heading.group(2) or "", i
            if references and level <= references[0]:
                doc._skip_references(references[1], first)
                references = None
            if references is None:
                if REFERENCES.match(title):
                    references = (level, first)
                else:
                    open_block[:] = ["heading", first, first + 1]
                    close()
            i += 1
            continue
        if RULE.match(line):
            close()
            i += 1
            continue
        if LINK_DEFINITION.match(line) and not open_block:
            i += 1
            continue
        kind = ("quote" if QUOTE.match(line) else "list" if ITEM.match(line)
                else "note" if FOOTNOTE.match(line) else "table" if TABLE.match(line) else "text")
        joins = open_block and (kind == "text" or (kind == open_block[0] and kind in ("quote", "table")))
        if joins and not (open_block[0] == "table" and kind == "text"):
            open_block[2] = i + 1
        else:
            close()
            open_block[:] = [kind, i, i + 1]
        i += 1
    close()
    if references:
        doc._skip_references(references[1], len(lines))
    return blocks


def _plain(doc):
    """txt：一行一段。参考文献从最后一行单独的「参考文献」起，到附录、致谢这类为止。"""
    lines = doc.text.split("\n")
    first = last = len(lines)
    for i in range(len(lines) - 1, -1, -1):
        if len(lines[i]) < 40 and REFERENCES.match(lines[i]):
            first = i
            last = next((j for j in range(i + 1, len(lines))
                         if len(lines[j]) < 40 and AFTER_REFERENCES.match(lines[j])), len(lines))
            doc._skip_references(first, last)
            break
    blocks = []
    for i, line in enumerate(lines):
        if line.strip() and not first <= i < last:
            start = doc.starts[i]
            blocks.append(Block("text", start, start + len(line), _hide(line, CITED)))
    return blocks


def read(path, name=None):
    try:
        with open(path, "rb") as f:
            data = f.read()
    except OSError as e:
        raise AuditError(f"读不了 {path}：{e.strerror}。")
    if data[:2] in (b"\xff\xfe", b"\xfe\xff"):
        tries = ["utf-16"]
    else:
        tries = ["utf-8-sig", "gb18030"]
    for encoding in tries:
        try:
            text = data.decode(encoding)
            break
        except UnicodeDecodeError:
            continue
    else:
        raise AuditError(f"认不出 {path} 的文字编码，请存成 UTF-8。")
    if HIDDEN in text:
        raise AuditError(f"{path} 不是文字文件。")
    text = text.replace("\r\n", "\n").replace("\r", "\n")
    return Document(name or str(path), text, str(path).lower().endswith(MARKDOWN))


def collect(paths, deep):
    """文件和文件夹 → 文件路径，去重。文件夹里跳过隐藏的、大纲和参考文献；`deep` 连子文件夹一起收。"""
    found = []
    for path in paths:
        if os.path.isdir(path):
            here = []
            for folder, folders, names in os.walk(path):
                folders[:] = sorted(d for d in folders if not d.startswith(".")) if deep else []
                here += [os.path.join(folder, n) for n in sorted(names)
                         if n.lower().endswith(SUFFIXES) and not n.startswith((".", "~$")) and n not in NOT_BODY]
            if not here:
                raise AuditError(f"文件夹里没有能读的 .md 或 .txt：{path}")
            found += here
        elif not os.path.exists(path):
            raise AuditError(f"找不到：{path}")
        elif not path.lower().endswith(SUFFIXES):
            raise AuditError(f"只收 Markdown 和 txt：{path}")
        else:
            found.append(path)
    seen, unique = set(), []
    for path in found:
        real = os.path.realpath(path)
        if real not in seen:
            seen.add(real)
            unique.append(path)
    return unique
