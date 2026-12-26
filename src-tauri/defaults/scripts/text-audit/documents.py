"""读 Markdown / txt，分段，盖掉不算正文的字；位置始终能对回原文件。"""

import array
import bisect
import os
import re

INTERFACE = 3


class AuditError(Exception):
    """给用的人看的一句话。"""


def squash(text):
    """去掉所有空白。"""
    return "".join(text.split())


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

# 块的记号，都从一行的正文（缩进、列表符号、`>` 后面）开头认
SPACE = r"[ \t\v\f]"
ESCAPED = r"\\[!-/:-@\[-`{-~]"  # 反斜杠只对标点管用
BLANK = re.compile(SPACE + "*$", re.MULTILINE)
FENCE = re.compile(r"(`{3,}(?=[^`\n]*$)|~{3,})", re.MULTILINE)
HEADING = re.compile(r"(#{1,6})(?=[ \t\v\f\n]|\Z)")
UNDERLINE = re.compile(f"(?:=+|-+){SPACE}*$", re.MULTILINE)
RULE = re.compile(r"([-*_])(?:[ \t]*\1){2,}[ \t]*$", re.MULTILINE)
ITEM = re.compile(r"(?:[-*+]|([0-9]{1,9})[.)])(?=[ \t\n]|\Z)")
TASK = re.compile(r"[ \t]{0,3}\[[ \t\v\fxX]\](?=[ \t\v\f\n])")
FOOTNOTE = re.compile(r"\[\^(?!\s*\])(?:[^\[\]\\\n]|\\.)+\]:" + SPACE + "*")
# 一段开头的链接定义：`[标签]: 网址 "题名"`，网址、题名都可以写在下一行
DEFINITION = re.compile(
    r"\[(?!\s*\])(?:[^\[\]\\]|\\[\s\S])+\]:[ \t]*\n?[ \t]*"
    rf"(?:<(?:[^<>\n\\]|\\.)*>|(?!<)(?:[^\x00-\x20()\\]|{ESCAPED}|\\(?![()])|\((?:[^\x00-\x20()\\]|{ESCAPED}|\\(?![()]))*\))+)"
    r"(?:(?:[ \t]+|[ \t]*\n[ \t]*)(?:\"(?:[^\"\\]|\\[\s\S])*\"|'(?:[^'\\]|\\[\s\S])*'|\((?:[^()\\]|\\[\s\S])*\)))?"
    r"[ \t]*(?:\n|\Z)")
# HTML 块照 CommonMark 分的七类：前五类到收尾的记号为止，后两类到空行为止；最后一类（独占一行的标签）打不断一段话
RAW = re.compile(r"<(?:(pre|script|style|textarea)(?=[\s>]|\Z)|(!--)|(\?)|((?-i:!\[CDATA\[))|![a-z])", re.IGNORECASE | re.ASCII)
RAW_ENDS = {2: "-->", 3: "?>", 4: "]]>", None: ">"}
BLOCK_TAG = re.compile(
    r"</?(?:address|article|aside|base|basefont|blockquote|body|caption|center|col|colgroup|dd|details|dialog|dir|div|dl|dt"
    r"|fieldset|figcaption|figure|footer|form|frame|frameset|h[1-6]|head|header|hr|html|iframe|legend|li|link|main|menu|menuitem"
    r"|nav|noframes|ol|optgroup|option|p|param|search|section|summary|table|tbody|td|tfoot|th|thead|title|tr|track|ul)"
    r"(?=[ \t\n>]|/>|\Z)", re.IGNORECASE | re.ASCII)


def _tag(space, stop):
    """一个完整的 HTML 标签；`stop` 是引号里不许有的字。"""
    value = rf"(?:\"[^\"{stop}]*\"|'[^'{stop}]*'|[^'\" =<>`\n]+)"
    attribute = rf"{space}+[A-Za-z_:][A-Za-z0-9_.:-]*(?:{space}*={space}*{value})?"
    return rf"<(?:/[A-Za-z][A-Za-z0-9-]*|[A-Za-z][A-Za-z0-9-]*(?:{attribute})*{space}*/?){space}*>"


LONE_TAG = re.compile(_tag(SPACE, r"\n") + SPACE + "*$", re.MULTILINE)
# 一段里要认的：转义、代码、HTML、公式
MARK = re.compile(ESCAPED + r"|(?P<code>`+)|(?P<note><!--|<\?|<!\[CDATA\[|<![A-Za-z])|(?P<html>" + _tag(r"[ \t\v\f\n\x00]", "") + r")|(?P<math>\$)")
BRACE = re.compile(ESCAPED + "|[${}]")
# 占位符里的竖线不分格
SLOT = re.compile(r"\{\{[ \t]*[mM][ \t]*[:：][^{}\r\n]*\}\}")
# 表头下面那一行
TABLE_RULE = re.compile(r"[ \t>]*\|?[ \t]*:?-+:?[ \t]*(?:\|[ \t]*:?-+:?[ \t]*)*\|?[ \t]*$")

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
IMAGE = re.compile(r"!\[[^\[\]]*\]\((?:[^()]|\([^()]*\))*\)")
INLINE = [
    *LITERAL,
    (re.compile(IMAGE.pattern + r"(?:\{[^}]*\})?"), None),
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
    """一段。`paragraph` 从 1 起，标题没有段号；`masked` 和原文那一截一样长。
    `level` 是几级标题；不是标题、在引用和列表和脚注里的是 0，不分章节。"""

    __slots__ = ("kind", "paragraph", "start", "end", "masked", "level")

    def __init__(self, kind, start, end, masked, level=0):
        self.kind = kind
        self.paragraph = None
        self.start = start
        self.end = end
        self.masked = masked
        self.level = level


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


def _mask(scan):
    """盖掉一段 Markdown 里不是正文的字；行首的列表符号、`>` 这些先盖好了。"""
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


def _marks(scan):
    """一段里的 `$$…$$`、HTML 标签和注释各在哪。"""
    dollars, stack, count = {}, [], 0  # 每个 `$` 在哪一层花括号里：同一层的才配得上
    for m in BRACE.finditer(scan) if "$$" in scan else ():
        char = m.group()
        if char == "$":
            stack = stack or [-1]
            dollars[m.start()] = stack[-1]
        elif char == "{" and stack:
            stack.append(count)
            count += 1
        elif char == "}" and len(stack) == 1:
            stack[0] -= 1
        elif char == "}" and stack:
            stack.pop()
    levels = {}  # 每一层里依次有哪些
    for i in sorted(dollars):
        levels.setdefault(dollars[i], []).append(i)
    formulas, tags, at = [], [], 0
    lost = set()  # 找不到收尾的记号，不用每次都扫到底
    while True:
        m = MARK.search(scan, at)
        if not m:
            return formulas, tags
        a, at = m.span()
        if m.group("html"):
            tags.append((a, at))
        elif m.group("code") or m.group("note"):
            mark = m.group()
            if m.group("note"):
                mark = re.escape({"<!--": "-->", "<?": "?>", "<![CDATA[": "]]>"}.get(mark, ">"))
            close = None if mark in lost else re.compile(f"(?<!`){mark}(?!`)" if m.group("code") else mark).search(scan, at)
            if not close:
                lost.add(mark)
                continue
            at = close.end()
            if m.group("note"):
                tags.append((a, at))
        elif m.group("math") and a in dollars:
            display = a + 1 in dollars
            if not display and scan[at:at + 1].isspace():
                continue
            same = levels[dollars[a]]
            following = bisect.bisect_left(same, a + 1 + display)
            close = same[following] if following < len(same) else None
            if close is None or not (close + 1 in dollars if display else not scan[close - 1].isspace()):
                continue
            if display:
                formulas.append((a, close + 2))
            at = close + 1 + display


class _Cursor:
    """一行的开头看到了哪。制表符补到 4 的倍数，没用完的几格记在 `spare`。"""

    __slots__ = ("text", "at", "tab", "spare")

    def __init__(self, text, at):
        self.text, self.at, self.tab, self.spare = text, at, at, 0

    def save(self):
        return self.at, self.tab, self.spare

    def back(self, saved):
        self.at, self.tab, self.spare = saved

    def space(self, most):
        """最多吃掉几格空白，交回吃了几格。"""
        left = most - min(self.spare, most)
        self.spare -= most - left
        while left:
            char = self.text[self.at:self.at + 1]
            if char == " ":
                self.at, left = self.at + 1, left - 1
            elif char == "\t":
                wide = 4 - (self.at - self.tab) % 4
                self.at = self.tab = self.at + 1
                self.spare = max(wide - left, 0)
                left = max(left - wide, 0)
            else:
                break
        return most - left

    def skip(self):
        self.spare = 0
        while self.text[self.at:self.at + 1] in (" ", "\t"):
            self.at += 1

    def done(self):
        """后面没字了。"""
        return self.text[self.at:self.at + 1] in ("", "\n")


class _Reader:
    """把 Markdown 切成一块一块，只管块不管行内。照 pulldown-cmark 的 `firstpass.rs`，改之前先看它。

    `leaves`：[(种类, 在哪种容器里, [(每行正文从哪到哪)], 标题的级)]。
    """

    def __init__(self, text, at):
        self.text, self.at = text, at
        self.inside = []  # 正在哪几层里，外层在前：(quote, None)、(list, 符号)、(item, 正文缩进几格)、(note, 4)
        self.blank = False  # 上一行是空的
        self.empty = False  # 刚开了一条，符号那一行没字
        self.leaves = []

    def read(self):
        while self.at < len(self.text):
            self.at = self.block(self.at)
        return self.leaves

    def line(self, at):
        """从 `at` 到行尾。"""
        end = self.text.find("\n", at)
        return at, len(self.text) if end < 0 else end

    def next(self, at):
        return min(self.line(at)[1] + 1, len(self.text))

    def add(self, kind, lines, level=0):
        kinds = {kind for kind, _ in self.inside}
        self.leaves.append((kind, next((k for k in ("quote", "note", "list") if k in kinds), "text"), lines, level))

    # ---------- 容器 ----------

    def enter(self, cursor):
        """这一行还在哪几层里，交回层数；`cursor` 停在那一层的正文前。"""
        for i, (kind, width) in enumerate(self.inside):
            saved = cursor.save()
            if kind == "quote":
                cursor.space(3)
                if cursor.spare or self.text[cursor.at:cursor.at + 1] != ">":
                    cursor.back(saved)
                    return i
                cursor.at += 1
                cursor.space(1)
            elif kind != "list" and cursor.space(width) < width and not cursor.done():
                cursor.back(saved)
                return i
        return len(self.inside)

    def leave(self, depth):
        if any(kind == "list" for kind, _ in self.inside[depth:]):
            self.empty = False
        del self.inside[depth:]

    def top(self):
        return self.inside[-1] if self.inside else (None, None)

    def drop_empty(self):
        """空着的一条后面又空一行：后面的不在它里面。"""
        if self.empty and self.blank and self.top()[0] == "item":
            self.leave(len(self.inside) - 1)
        self.empty = False

    def close_list(self):
        self.drop_empty()
        if self.top()[0] == "list":
            self.leave(len(self.inside) - 1)
        self.blank = False

    def open_item(self, symbol, width):
        self.drop_empty()
        if self.top() != ("list", symbol):
            self.close_list()
            self.inside.append(("list", symbol))
        self.blank = False
        self.inside.append(("item", width))

    # ---------- 块 ----------

    def block(self, start):
        """读一块（或只读到一个空行），交回下一行从哪起。"""
        text, cursor = self.text, _Cursor(self.text, start)
        self.leave(self.enter(cursor))
        while True:
            saved = cursor.save()
            outer = cursor.space(4)
            if outer == 4:
                cursor.back(saved)
                break
            note = FOOTNOTE.match(text, cursor.at)
            if note:
                self.close_list()
                if self.top()[0] == "note":
                    self.leave(len(self.inside) - 1)
                self.inside.append(("note", 4))
                cursor = _Cursor(text, note.end())
                continue
            item = None if RULE.match(text, cursor.at) else ITEM.match(text, cursor.at)
            if item:
                cursor.at = item.end()
                cursor.space(1)
                width = outer + len(item.group()) + 1
                hollow = BLANK.match(text, cursor.at)
                if not hollow:
                    saved = cursor.save()
                    more = cursor.space(4)
                    if more == 4:
                        cursor.back(saved)
                    else:
                        width += more
                self.open_item(item.group()[-1], width)
                task = None if hollow else TASK.match(text, cursor.at)
                if task:
                    cursor.at, cursor.spare = task.end(), 0
                    hollow = BLANK.match(text, cursor.at)
                if hollow:
                    self.empty = True
                    return self.next(cursor.at)
                if task:
                    cursor.skip()
                    return self.paragraph(cursor.at)
                continue
            if text[cursor.at:cursor.at + 1] != ">":
                cursor.back(saved)
                break
            cursor.at += 1
            cursor.space(1)
            self.close_list()
            self.inside.append(("quote", None))
        if BLANK.match(text, cursor.at):
            if self.top()[0] == "item" and self.empty:
                self.inside[-1] = ("item", 0)
            self.blank = self.blank or self.top()[0] != "quote"
            return self.next(cursor.at)
        indent, at = cursor.space(4), cursor.at
        if indent == 4:
            if not text.startswith(">", at) and IS_CJK.search(text, *self.line(at)):
                cursor.skip()  # 中文稿常拿空格缩进段首，有汉字的不当代码
                return self.paragraph(cursor.at, True)
            self.close_list()
            return self.indented(at)
        raw = RAW.match(text, at)
        fence = FENCE.match(text, at)
        title = HEADING.match(text, at)
        if raw or BLOCK_TAG.match(text, at) or LONE_TAG.match(text, at):
            self.close_list()
            return self.html(at, raw and (f"</{raw.group(1).lower()}>" if raw.group(1) else RAW_ENDS[raw.lastindex]))
        if RULE.match(text, at):
            self.close_list()
            return self.next(at)
        if title:
            self.close_list()
            self.add("heading", [self.line(at)], len(title.group(1)))
            return self.next(at)
        if fence:
            self.close_list()
            return self.fenced(at, indent, fence.group(1))
        return self.paragraph(at)

    def html(self, at, stop):
        lines = []
        while True:
            lines.append(self.line(at))
            following = self.next(at)
            cursor = _Cursor(self.text, following)
            if self.enter(cursor) < len(self.inside) or cursor.at >= len(self.text) \
                    or (self.text.find(stop, *lines[-1]) >= 0 if stop else BLANK.match(self.text, cursor.at)):
                break
            at = cursor.at
        self.add("html", lines)
        return following

    def indented(self, at):
        lines = []
        self.blank = False
        while True:
            if not self.blank:
                lines.append(self.line(at))
            following = self.next(at)
            cursor = _Cursor(self.text, following)
            if self.enter(cursor) < len(self.inside) or cursor.space(4) < 4 and not cursor.done() or cursor.at >= len(self.text) \
                    or self.blank and IS_CJK.search(self.text, *self.line(cursor.at)):
                break
            at = cursor.at
            self.blank = bool(BLANK.match(self.text, at))
        self.add("code", lines)
        return following

    def fenced(self, at, indent, mark):
        close = re.compile(f"{mark}{mark[0]}* *$", re.MULTILINE)
        lines = [self.line(at)]
        following = self.next(at)
        while following < len(self.text):
            cursor = _Cursor(self.text, following)
            if self.enter(cursor) < len(self.inside):
                break
            cursor.space(indent)
            lines.append(self.line(cursor.at))
            following = self.next(cursor.at)
            if cursor.space(4 - indent) < 4 - indent and close.match(self.text, cursor.at):
                break
        self.add("code", lines)
        return following

    def paragraph(self, at, loose=False):
        """一段话、一张表，或者下面画了线的标题。`loose`：空四格起头的中文，下一行也空着四格照样是表。"""
        self.close_list()
        text = self.text
        lines, under, following = self.gather(at)
        joined, skipped = None, 0
        while text.startswith("[", lines[0][0]):  # 开头的链接定义不算字
            if joined is None:
                joined, skipped = "\n".join(text[a:b] for a, b in lines), 0
            found = DEFINITION.match(joined, skipped)
            if not found:
                break
            skipped = found.end()
            del lines[:found.group().count("\n") + (not found.group().endswith("\n"))]
            if not lines:
                if under is None or self.breaks(under, True):
                    return following
                # 定义下面画的线不是标题，是一段话
                lines, under, following = self.gather(under)
                joined = None
        at = lines[0][0]
        if self.columns(at, loose):
            return self.table(at, loose)
        self.add("text" if under is None else "heading", lines, 0 if under is None else 1 if text[under] == "=" else 2)
        return following if under is None else self.next(under)

    def gather(self, at):
        """从 `at` 起的一段话：[每行从哪到哪]、下面画的线在哪（没有是 None）、下一行从哪起。"""
        lines = [self.line(at)]
        while True:
            following = self.next(at)
            cursor = _Cursor(self.text, following)
            here = self.enter(cursor) == len(self.inside)
            if cursor.space(4) < 4:
                if here and UNDERLINE.match(self.text, cursor.at):
                    return lines, cursor.at, following
                if self.breaks(cursor.at, here):
                    return lines, None, following
            cursor.skip()
            if cursor.done():
                return lines, None, following
            at = cursor.at
            lines.append(self.line(at))

    def breaks(self, at, here, table=False):
        """这一行打得断一段话。`here`：还在同一层里；`table`：断的是表格。"""
        text = self.text
        if text[at:at + 1] in ("", "\n", ">") or any(p.match(text, at) for p in (RULE, HEADING, FENCE, RAW, BLOCK_TAG, FOOTNOTE)):
            return True
        item = ITEM.match(text, at)
        if item:
            # 空的一条、编号不从 1 起的打不断
            return not here or table or int(item.group(1) or 1) == 1 and not BLANK.match(text, item.end())
        return not table and text[at] == "|" and self.columns(at)

    def columns(self, at, loose=False):
        """这一行是表头的话有几格：下一行是分隔线，在同一层里，格数一样。"""
        text, (_, end) = self.text, self.line(at)
        pipes = [m.start() for m in re.compile(r"(?<!\\)\|").finditer(text, at, end)]
        if not pipes or end == len(text) or len(re.search(r"\\*\Z", text[at:end]).group()) % 2:
            return 0
        cursor = _Cursor(text, end + 1)
        if self.enter(cursor) < len(self.inside) or cursor.space(4) == 4 and not loose:
            return 0
        if loose:
            cursor.skip()
        rule = text[slice(*self.line(cursor.at))]
        cells = (rule[1:] if rule.startswith("|") else rule).split("|")
        if "|" not in rule or "-" not in rule or rule.strip(" :|-") or not all("-" in cell for cell in cells[:-1]):
            return 0
        said = len(pipes) - (text[at] == "|") + (not BLANK.match(text, pipes[-1] + 1))
        return said if said == len(cells) - (not cells[-1].strip()) else 0

    def table(self, at, loose):
        lines = [self.line(at)]
        cursor = _Cursor(self.text, self.next(at))
        self.enter(cursor)
        while True:
            cursor.skip()
            lines.append(self.line(cursor.at))
            following = self.next(cursor.at)
            cursor = _Cursor(self.text, following)
            if self.enter(cursor) < len(self.inside):
                break
            cursor.skip()
            if self.breaks(cursor.at, True, True) or re.compile(rf"\|?{SPACE}*$", re.MULTILINE).match(self.text, cursor.at):
                break
        self.add("table", lines)
        return following


def _markdown(doc):
    """块的边界照 Pith 核对时用的（`reports/against.rs`，解析是 pulldown-cmark）；两边的测试共用 `blocks.json`。"""
    text, blocks = doc.text, []
    references = None  # (标题的级, 哪一行起)

    def put(kind, start, end, masked, rest="", level=0):
        """`masked` 是 text[start:end] 盖好的样子；没有正文的，只有图的才记下。`rest` 是标签以外还有什么。"""
        end = start + len(text[start:end].rstrip())
        masked = masked[:end - start]
        if masked.replace(HIDDEN, "").strip():
            blocks.append(Block(kind, start, end, masked, level if kind == "heading" else 0))
        elif "![" in text[start:end]:
            # 单独一张图才算图；标题里的、两张挨着的、带链接的不算
            rest, images = IMAGE.subn("", rest)
            other("image" if images == 1 and kind != "heading" and not rest.strip(f"{HIDDEN}*_~") else kind, start, end)

    def other(kind, start, end):
        end = start + len(text[start:end].rstrip())
        doc.others.append(Block(kind, start, end, HIDDEN * (end - start)))

    def cut(kind, place, lines, level):
        """一段话或标题：夹着的 `$$…$$` 单独算，前后的字各成一段；标题只剩最后一截。"""
        start, end = doc.starts[doc.line(lines[0][0]) - 1], lines[-1][1]
        scan = _covered(text, start, lines)
        if kind == "heading":
            start, scan = lines[0][0], scan[lines[0][0] - start:]
            scan = re.sub(r"\A#{1,6}|(?<=[ \t])#+[ \t]*\Z", lambda m: HIDDEN * len(m.group()), scan) if scan[0] == "#" else scan
        formulas, tags = _marks(scan)
        masked = _mask(scan)
        bare = list(scan)
        for a, b in tags:
            bare[a:b] = [c if c == "\n" else HIDDEN for c in scan[a:b]]
        # 行尾的反斜杠是换行
        bare = re.sub(r"(?<!\\)((?:\\\\)*)\\(?=\n)", rf"\1{HIDDEN}", "".join(bare))
        # 两个标签之间的空格也算字
        bare = re.sub(f"(?<={HIDDEN})[ \\t](?=[ \\t]*{HIDDEN})", "x", bare)
        tags = [(start + a, start + b) for a, b in tags]
        at = 0
        for a, b in [*formulas, (len(scan), len(scan))]:
            # 全角空格也能占着一行；末尾的空白由 `put` 去掉
            inner = re.search(f"[^{HIDDEN} \\t\\v\\f\\n](?:.*[^{HIDDEN} \\t\\v\\f\\n])?", bare[at:a], re.DOTALL)
            if inner:
                low, high = at + inner.start(), at + inner.end()
                # 只有标签、注释的整行不算；同一行里的留着
                low = max(at, scan.rfind("\n", at, low) + 1) if at == 0 else low
                high = min((i for i in (scan.find("\n", high, a), a) if i >= 0))
                *whole, tail = (line.lstrip(" \t") for line in bare[low:a].split("\n"))
                rest = "".join(line.rstrip(" \t") for line in whole) + (tail.rstrip(" \t") if a == len(scan) else tail)
                put(kind if a == len(scan) or kind != "heading" else place, start + low, start + high, masked[low:high], rest, level)
            if a < b:
                other("formula", start + a, start + b)
            at = b

    first = 0
    if doc.text.split("\n", 1)[0].rstrip() == "---":
        # 没有收尾的不是 YAML 头，是一条分隔线
        end = re.compile(r"^(?:---|\.\.\.)[^\S\n]*$", re.MULTILINE).search(text, doc.starts[1] if len(doc.starts) > 1 else len(text))
        first = min(end.end() + 1, len(text)) if end else 0
    scan = SLOT.sub(lambda m: re.sub(r"\\?\||_", lambda c: "x" * len(c.group()), m.group()), text)
    for kind, place, lines, level in _Reader(scan, first).read():
        if kind == "heading" and place == "text":
            line = doc.line(lines[0][0]) - 1
            title = " ".join(text[a:b].strip() for a, b in lines)
            if text[lines[0][0]] == "#" and len(lines) == 1:
                title = re.sub(r"(?:^|\s)#+$", "", title.lstrip("#").strip())
            if references and level <= references[0]:
                doc._skip_references(references[1], line)
                references = None
            if references is None and len(title) < 60 and REFERENCES.match(title):
                references = (level, line)
        if references or kind == "html":
            continue
        start, end = doc.starts[doc.line(lines[0][0]) - 1], lines[-1][1]
        if kind == "code":
            other(kind, start, end)
        elif kind == "table":
            put(kind, start, end, _mask(_covered(text, start, lines)))
        else:
            cut(kind if kind == "heading" else place, place, lines, level if place == "text" else 0)
    if references:
        doc._skip_references(references[1], len(doc.starts))
    return blocks


def _covered(text, start, lines):
    """从 `start` 到最后一行，盖掉每行正文前面的列表符号、`>`；只有空白的不用盖。"""
    out, at = [], start
    for a, b in lines:
        # 上一行的换行留着
        gap = text[at:a]
        kept = len(gap) - len(gap.lstrip("\n"))
        out.append(gap if gap.isspace() else gap[:kept] + HIDDEN * (len(gap) - kept))
        out.append(text[a:b])
        at = b
    return "".join(out)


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
