"""轮次文件夹：读 `round.json` 和送检版各章，存结果；把几份稿子摊成一串字，位置对得回原文件。"""

import array
import bisect
import hashlib
import json
import os
import re
import tempfile

import documents
from documents import HIDDEN, AuditError
from overlap import IS_CHARACTER, TOKEN, WORD, character_table, fold_word

SCHEMA = 1
PLATFORMS = {"cnki": "知网查重", "fanyu": "学校 AIGC 系统"}
DAY = re.compile(r"\d{4}-\d{2}-\d{2}\Z")

PLACEHOLDER = re.compile(r"\{\{m:([^{}\n]+)\}\}")
IMAGE = re.compile(r"!\[((?:[^\[\]]|\[[^\[\]]*\])*)\]\(")

GAP = "\x01"  # Word 里可能有字、稿子里看不出是什么字的地方：引用编号、公式、标题的自动编号
BREAK = "\x02"  # 段和段之间
TABLE_RULE = re.compile(r"^[ |:-]*\|[ |:-]*$", re.MULTILINE)
# 只管样子的记号，Word 里没有字
MARKUP = re.compile(r"[\s*_~=#>\\]*\Z")
QUOTES = str.maketrans("“”„‟‘’‚‛—–―‐‑−…", "\"\"\"\"''''-------")


def load_json(path, what):
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except OSError as e:
        raise AuditError(f"读不了{what} {path}：{e.strerror}。")
    except ValueError:
        raise AuditError(f"{what}不是完整的 JSON：{path}")


def sha256(path):
    try:
        with open(path, "rb") as f:
            return hashlib.sha256(f.read()).hexdigest()
    except OSError as e:
        raise AuditError(f"读不了 {path}：{e.strerror}。")


class Round:
    def __init__(self, folder):
        if not os.path.isdir(folder):
            raise AuditError(f"找不到轮次文件夹：{folder}")
        path = os.path.join(folder, "round.json")
        if not os.path.isfile(path):
            raise AuditError(f"不是轮次文件夹（没有 round.json）：{folder}。先用 pith_report_round 开一轮。")
        data = load_json(path, "轮次说明")
        self.folder = folder
        try:
            if data["schema"] != SCHEMA:
                raise AuditError(f"round.json 是第 {data['schema']} 版的格式，这份脚本只认第 {SCHEMA} 版。")
            self.name, self.platform, self.date = data["name"], data["platform"], data["date"]
            self.number, self.version = data["number"], data["version"]
            self.filled = dict(data.get("filled") or {})
            chapters = [(c["file"], c["sha256"]) for c in data["chapters"]]
            if not all(isinstance(x, str) for c in chapters for x in c) or not all(
                    isinstance(x, str) for x in (self.name, self.platform, self.date, *self.filled.values())):
                raise TypeError
        except (KeyError, TypeError, ValueError):
            raise AuditError(f"round.json 缺了东西或写坏了：{path}")
        self.chapters = dict(chapters)
        self.docs = []
        for file, expected in chapters:
            if os.path.isabs(file) or ".." in file.split("/"):
                raise AuditError(f"round.json 里的章节路径不对：{file}")
            sent = os.path.join(folder, "sent", *file.split("/"))
            if sha256(sent) != expected:
                raise AuditError(f"送检版被改过，和 round.json 对不上：{sent}。重新开一轮，或者把它换回来。")
            doc = documents.read(sent)
            doc.name = file
            self.docs.append(doc)

    def path(self, name):
        return os.path.join(self.folder, name)

    def fill(self, text):
        return PLACEHOLDER.sub(lambda m: lookup(self.filled, m.group(1)) or m.group(), text)

    def save(self, name, result):
        """整份写好才换上去；半路失败不留东西，原来那份也还在。"""
        target, temporary = self.path(name), None
        try:
            handle, temporary = tempfile.mkstemp(prefix=f".{name}-", suffix=".tmp", dir=self.folder)
            with os.fdopen(handle, "w", encoding="utf-8") as f:
                json.dump(result, f, ensure_ascii=False, indent=1)
                f.write("\n")
                f.flush()
                os.fsync(f.fileno())
            os.chmod(temporary, 0o644)
            os.replace(temporary, target)
            temporary = None
        except OSError as e:
            raise AuditError(f"存不进 {target}：{e.strerror}。")
        finally:
            if temporary:
                os.unlink(temporary)
        return target


def lookup(filled, inner):
    # 表格里的竖线写成 `\|`
    return filled.get("|".join(part.strip() for part in inner.replace("\\|", "|").split("|")))


def blocks(doc):
    """正文各段，加上单独成段的图（图题也会被标）。"""
    return sorted(doc.blocks + doc.images, key=lambda b: b.start)


class Flat:
    """几份稿子接成一串字：去掉记号，占位符换成填出来的样子，看不出写成什么的地方留一个 GAP。

    一格一个字，`spans[i]` 是它在哪份文件的哪几个字。
    """

    def __init__(self, docs, filled=None):
        self.docs, self.filled = docs, filled or {}
        self.table = character_table()
        self.blocks = []  # (第几份文件, 段)
        self.first = []  # 每段从第几格起
        self.starts, self.ends = array.array("I"), array.array("I")
        out = []
        for number, doc in enumerate(docs):
            for block in blocks(doc):
                self._add(out, BREAK, block.start, block.start)
                self.blocks.append((number, block))
                self.first.append(len(self.starts))
                self._block(out, doc.text[block.start:block.end], block)
        self.text = "".join(out)

    def _add(self, out, chars, start, end, each=False):
        for i, char in enumerate(chars):
            out.append(char)
            self.starts.append(start + i if each else start)
            self.ends.append(start + i + 1 if each else end)

    def _block(self, out, raw, block):
        literal = None
        for m in re.finditer(f"{HIDDEN}+|[^{HIDDEN}]+", block.masked):
            a, b = m.span()
            if m.group()[0] != HIDDEN:
                shown = normalize(raw[a:b], self.table)
                if block.kind == "table":
                    shown = TABLE_RULE.sub(lambda r: " " * len(r.group()), shown).replace("|", GAP)
                self._add(out, shown, block.start + a, 0, each=True)
                continue
            if literal is None:
                literal = documents.hide(raw, documents.LITERAL)
            at = a
            for low, high, text, each in self._shown(literal, raw, a, b):
                self._hidden(out, raw, block.start, at, low)
                self._add(out, normalize(text, self.table), block.start + low, block.start + high, each)
                at = high
            self._hidden(out, raw, block.start, at, b)

    def _hidden(self, out, raw, base, a, b):
        if a < b and not MARKUP.match(raw[a:b]):
            self._add(out, GAP, base + a, base + b)

    def _shown(self, literal, raw, a, b):
        """盖掉的一截里 Word 看得见、也知道是什么字的：填好的占位符、图题。"""
        found = []
        for m in PLACEHOLDER.finditer(literal, a, b):
            value = lookup(self.filled, m.group(1))
            if value:
                found.append((*m.span(), value, False))
        for image in IMAGE.finditer(raw, a, b):
            caption = documents.hide(image.group(1), documents.CITED)
            for m in re.finditer(f"[^{HIDDEN}]+", caption):
                found.append((image.start(1) + m.start(), image.start(1) + m.end(), m.group(), True))
        return sorted(found)

    def block_at(self, i):
        """第 i 格在第几段。"""
        return bisect.bisect_right(self.first, i) - 1

    def raw(self, a, b):
        """第 a 到第 b 格（同一段里）在原文件里的样子。"""
        number, _ = self.blocks[self.block_at(a)]
        return self.docs[number].raw(self.starts[a], max(self.ends[a:b]))


def normalize(text, table):
    """一个字换一个字：简繁、全角半角、引号和横线的写法、大小写；空白都算一个空格。"""
    text = text.translate(table).translate(QUOTES)
    return "".join(" " if c.isspace() else low if len(low := c.lower()) == 1 else c for c in text)


class Units:
    """一串字拆成单位（一个汉字或一个词），每个单位编成一个字符，记着是原来的哪几格。"""

    def __init__(self, text, words):
        self.starts, self.ends = array.array("I"), array.array("I")
        parts = []
        for m in TOKEN.finditer(text):
            a, b = m.span()
            if IS_CHARACTER.match(m.group()):
                parts.append(m.group())
                self.starts.extend(range(a, b))
                self.ends.extend(range(a + 1, b + 1))
            else:
                word = fold_word(m.group())
                parts.append(words.setdefault(word, chr(WORD + len(words))))
                self.starts.append(a)
                self.ends.append(b)
        self.text = "".join(parts)


def visible(text):
    """看得见的字有几个。"""
    return sum(1 for c in text if not c.isspace() and c not in (GAP, BREAK, HIDDEN))
