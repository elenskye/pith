"""读 Markdown / txt，分段，盖掉不算正文的字；位置始终能对回原文件。"""

import array
import bisect
import os
import re

INTERFACE = 1


class AuditError(Exception):
    """给用的人看的一句话。"""


MARKDOWN = (".md", ".markdown")
SUFFIXES = MARKDOWN + (".txt",)
# 报告文件夹里不是正文的
NOT_BODY = ("大纲.md", "参考文献.md")

# 盖掉的字换成它：长度不变，位置不用换算
HIDDEN = "\x00"

HAN = "\u2e80-\u2fdf\u3005-\u3007\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff\U00020000-\U0003ffff"
# 按字算的：汉字、假名（不含「・」这类标点）、谚文
CJK = HAN + "\u3041-\u3096\u309d-\u309f\u30a1-\u30fa\u30fc-\u30ff\u31f0-\u31ff\uac00-\ud7af"
IS_CJK = re.compile(f"[{CJK}\u3000-\u303f\uff00-\uffef]")

FENCE = re.compile(r"\s*(`{3,}|~{3,})(.*)$")
HEADING = re.compile(r" {0,3}(#{1,6})(?=\s|$)(.*)$")
UNDERLINE = re.compile(r" {0,3}(=+|-{2,})\s*$")
RULE = re.compile(r" {0,3}([-*_])(?:[ \t]*\1){2,}[ \t]*$")
QUOTE = re.compile(r" {0,3}>")
ITEM = re.compile(r"[ \t]*(?:[-*+]|\d{1,9}[.)])[ \t]+")
FOOTNOTE = re.compile(r" {0,3}\[\^[^\]]+\]:[ \t]*")
LINK_DEFINITION = re.compile(r" {0,3}\[[^\]^][^\]]*\]:\s*\S+")
TABLE = re.compile(r" {0,3}\|")
# 表头下面那一行；行首的竖线可以省
TABLE_RULE = re.compile(r"[ \t]*\|?[ \t]*:?-+:?[ \t]*(?:\|[ \t]*:?-+:?[ \t]*)*\|?[ \t]*$")

REFERENCES = re.compile(
    r"\W*(?:第?[\d一二三四五六七八九十]+[章节、.．]?[\s、.．]*)?"
    r"(?:主要)?(?:参\s*考\s*文\s*献|引用文献|参考书目|references?|bibliography|works cited|literature cited)\W*$",
    re.IGNORECASE,
)
AFTER_REFERENCES = re.compile(r"\W*(?:附\s*录|致\s*谢|后\s*记|appendi(?:x|ces)\b|acknowledge?ments?\b)", re.IGNORECASE)

ESCAPE = re.compile(r"\\([\\`*_{}\[\]()#+\-.!|>~$])")
# （模式，留下的那一组；None 是整个盖掉）。成对的记号写成（开, 收）：没收尾的一找就停，不用每个开头都扫到底
CITED = [
    ("{{", "}}"),
    (re.compile(r"\[(?=[^\[\]]*\])[^\[\]]*(?<![A-Za-z0-9.])@[^\[\]]+\]"), None),
    (re.compile(r"[\[［]\s*\d+(?:\s*[,，、;；\-–—~～]\s*\d+)*\s*[\]］]"), None),
    (re.compile(r"https?://[^\s<>（）()\[\]【】《》，。；、“”\"]+"), None),
]
MATH = [("$$", "$$"), ("\\(", "\\)"), ("\\[", "\\]")]
# 代码、注释、公式：里面的 `{{m:…}}` 不是占位符
LITERAL = [
    (re.compile(r"(?<!`)(`+)(?!`).+?(?<!`)\1(?!`)", re.DOTALL), None),
    ("<!--", "-->"),
    *MATH,
    (re.compile(r"\$(?![\s$])[^$]*?(?<!\s)\$(?!\d)"), None),
]
INLINE = [
    *LITERAL,
    (re.compile(r"!\[[^\[\]]*\]\((?:[^()]|\([^()]*\))*\)(?:\{[^}]*\})?"), None),
    (re.compile(r"\[\^[^\[\]]+\]"), None),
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
    def __init__(self, name, original, markdown):
        self.name = name
        self.original = original
        # 解析只认 \n；换掉的 \r\n 记着位置，交回原文时照原样切
        self.shrunk = array.array("I", (m.start() - i for i, m in enumerate(re.finditer("\r\n", original))))
        text = self.text = original.replace("\r\n", "\n").replace("\r", "\n")
        self.starts = [0]
        for m in re.finditer("\n", text):
            self.starts.append(m.end())
        self.skipped = []
        self.others = []  # 没有正文的块：单独成段的图（图题在 Word 里看得见）、公式、代码
        self.blocks = _markdown(self) if markdown else _plain(self)
        self.block_starts = [b.start for b in self.blocks]
        number = 0
        for block in self.blocks:
            if block.kind != "heading":
                number += 1
                block.paragraph = number

    def line(self, offset):
        return bisect.bisect_right(self.starts, offset)

    def raw(self, a, b):
        """text[a:b] 在原文件里的样子。"""
        return self.original[a + bisect.bisect_left(self.shrunk, a):b + bisect.bisect_left(self.shrunk, b)]

    def _skip_references(self, first, last):
        self.skipped.append({"file": self.name, "lines": [first + 1, last], "why": "参考文献"})


def _pairs(scan, left, right):
    at = 0
    while True:
        a = scan.find(left, at)
        b = scan.find(right, a + len(left)) if a >= 0 else -1
        if b < 0:
            return
        at = b + len(right)
        yield a, at


def hide(scan, rules):
    for pattern, keep in rules:
        if isinstance(pattern, str):
            found = [(a, b, a, a) for a, b in _pairs(scan, pattern, keep)]
        else:
            found = [m.span() + (m.span(keep) if keep else (0, 0)) for m in pattern.finditer(scan)]
        if not found:
            continue
        chars = list(scan)
        for a, b, c, d in found:
            chars[a:b] = HIDDEN * (b - a)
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
        scan = hide(scan, MATH)
        scan = ESCAPE.sub(cover, scan)
    scan = hide(scan, INLINE)
    if escaped:
        chars = list(scan)
        for at, char in escaped:
            if chars[at] != HIDDEN:
                chars[at] = char
        scan = "".join(chars)
    return scan


def _dollars(raw):
    """只留下算数的 `$$`：代码、注释里的和转义的盖掉。"""
    return hide(raw, LITERAL[:2]).replace("\\$", HIDDEN * 2) if "$$" in raw else ""


def _formulas(raw):
    """一段里的 `$$…$$` 各在哪。"""
    return list(_pairs(_dollars(raw), "$$", "$$"))


def _lone(lines):
    """这几行里有没有一个 `$$` 还没收尾。"""
    return sum(_dollars(line).count("$$") for line in lines) % 2 == 1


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
    unclosed = False  # 开着的这一段里有个 `$$` 还没收尾
    references = None  # (标题的级, 哪一行起)
    items = []  # 正在哪几层列表里：每层的正文从第几列起

    def put(kind, start, end, masked):
        if masked.strip(HIDDEN + " \t\r\n"):
            blocks.append(Block(kind, start, end, masked))
        elif "![" in doc.text[start:end]:
            other("image", start, end)

    def other(kind, start, end):
        if references is None:
            doc.others.append(Block(kind, start, end, HIDDEN * (end - start)))

    def close():
        if open_block:
            kind, first, last = open_block
            if references is None:
                start, end = doc.starts[first], ending(last)
                raw = doc.text[start:end]
                masked = _mask(raw, PREFIX.get(kind))
                formulas = _formulas(raw) if kind not in ("table", "heading") else []
                at = 0
                for a, b in [*formulas, (len(raw), len(raw))] if formulas else []:
                    # 夹在公式前后的字各成一段
                    low, high = at + len(raw[at:a]) - len(raw[at:a].lstrip()), at + len(raw[at:a].rstrip())
                    if low < high:
                        put(kind, start + low, start + high, masked[low:high])
                    if a < b:
                        other("formula", start + a, start + b)
                    at = b
                if not formulas:
                    put(kind, start, end, masked)
            open_block.clear()

    def ending(last):
        """第 last 行（从 1 起）的末尾。"""
        return doc.starts[last - 1] + len(lines[last - 1])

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
        indent = _indent(line)
        while items and indent < items[-1]:
            items.pop()
        inside = line[len(line) - len(line.lstrip()):]
        base = items[-1] if items else 0
        item = ITEM.match(line)
        if item and not RULE.match(line):
            base = _indent(re.sub(r"\S", " ", line[:item.end()]))
            items.append(base)
            inside, indent = line[item.end():], base
        fence = FENCE.match(inside)
        if fence and indent - base < 4 and not (fence.group(1)[0] == "`" and "`" in fence.group(2)):
            close()
            mark, first = fence.group(1), i
            i += 1
            while i < len(lines):
                s = lines[i].strip()
                if s and _indent(lines[i]) < base:
                    break  # 列表到头了，没收尾的代码也到头
                i += 1
                if set(s) == {mark[0]} and len(s) >= len(mark):
                    break
            other("code", doc.starts[first], ending(i))
            continue
        if bare.startswith("$$") and _lone([bare]) and not (open_block and unclosed):
            end = until(i + 1, lambda s: "$$" in _dollars(s) or not s.strip())
            # 空行之前没有收尾的不是公式
            if end - 1 > i and "$$" in _dollars(lines[end - 1]):
                # 前后紧挨着的字和它是一段，收的时候再切开
                if open_block and open_block[0] not in ("table", "heading"):
                    open_block[2] = end
                else:
                    close()
                    open_block[:] = ["list" if items else "text", i, end]
                unclosed = _lone(lines[i:end])
                i = end
                continue
        if bare.startswith("\\[") and "\\]" not in bare:
            close()
            i = until(i + 1, lambda s: "\\]" in s)
            continue
        if bare.startswith("<!--") and "-->" not in bare:
            close()
            i = until(i + 1, lambda s: "-->" in s)
            continue
        if not open_block and indent - base >= 4 and not IS_CJK.search(line):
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
                level, title, first = len(heading.group(1)), re.sub(r"(?:^|\s)#+$", "", heading.group(2).strip()), i
            if references and level <= references[0]:
                doc._skip_references(references[1], first)
                references = None
            if references is None:
                if len(title) < 60 and REFERENCES.match(title):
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
        if "|" in line and i + 1 < len(lines) and "|" in lines[i + 1] and TABLE_RULE.match(lines[i + 1]) \
                and not (open_block and open_block[0] == "table"):
            close()
            open_block[:] = ["table", i, i + 2]
            i += 2
            continue
        kind = ("quote" if QUOTE.match(line) else "list" if item
                else "note" if FOOTNOTE.match(line) else "table" if TABLE.match(line) else "text")
        if kind == "quote":
            quoted = PREFIX["quote"].sub("", line, 1)
            if not quoted.strip():
                close()  # 只有 `>` 的行：前后是两段
                i += 1
                continue
            if ITEM.match(quoted):
                close()
        joins = open_block and (kind == "text" or (kind == open_block[0] and kind in ("quote", "table")))
        if joins:
            open_block[2] = i + 1
            unclosed ^= _lone([line])
        else:
            close()
            # 一条里另起的段也算列表的
            open_block[:] = ["list" if kind == "text" and items else kind, i, i + 1]
            unclosed = _lone([line])
        i += 1
    close()
    if references:
        doc._skip_references(references[1], len(lines))
    return blocks


def _indent(line):
    """行首空白占几列。"""
    space = line[:len(line) - len(line.lstrip(" \t"))]
    return len(space.expandtabs(4))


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
            blocks.append(Block("text", start, start + len(line), hide(line, CITED)))
    return blocks


def read(path):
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
    return Document(str(path), text, str(path).lower().endswith(MARKDOWN))


def read_all(paths, deep, skipped, but=()):
    """读文件和文件夹，去重。文件夹里跳过隐藏的、大纲和参考文献；`deep` 连子文件夹一起收。

    点名给的文件读不了就报错；文件夹里的记进 `skipped`，接着读别的。`but` 里的（真实路径）不读。
    """
    found = []  # (路径, 是不是点名给的)
    for path in paths:
        if os.path.isdir(path):
            here = []
            for folder, folders, names in os.walk(path):
                folders[:] = sorted(d for d in folders if not d.startswith(".")) if deep else []
                here += [os.path.join(folder, n) for n in sorted(names)
                         if n.lower().endswith(SUFFIXES) and not n.startswith((".", "~$")) and n not in NOT_BODY]
            if not here:
                raise AuditError(f"文件夹里没有能读的 .md 或 .txt：{path}")
            found += [(p, False) for p in here]
        elif not os.path.exists(path):
            raise AuditError(f"找不到：{path}")
        elif not path.lower().endswith(SUFFIXES):
            raise AuditError(f"只收 Markdown 和 txt：{path}")
        else:
            found.append((path, True))
    named = {os.path.realpath(p) for p, explicit in found if explicit}
    seen, docs = set(), []
    for path, _ in found:
        real = os.path.realpath(path)
        if real in seen:
            continue
        seen.add(real)
        if real in but:
            skipped.append({"file": path, "why": "就是稿件"})
            continue
        try:
            doc = read(path)
        except AuditError as e:
            if real in named:
                raise
            skipped.append({"file": path, "why": str(e)})
            continue
        docs.append(doc)
        skipped += doc.skipped
    return docs
