"""文风体检：列出套话、固定句式和读着费劲的长句在哪。只给位置，不打分、不下判断。"""

import json
import os
import re

from documents import CJK, HAN, HIDDEN, IS_CJK, AuditError, collect, read

PATTERNS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "patterns.json")

# 列出来的顺序
TYPES = ("cliche", "not_but", "parallel", "enumeration", "lead_colon", "long_modifier")

# 一句到哪为止；英文句点后面要有空白，免得切开小数和网址
END = re.compile(r"[。！？；!?;…]+[”’\"』」）)]*|(?<=[A-Za-z0-9)\]”\"])\.[”’\")]*(?=\s|$)")
CLAUSE = re.compile(r"[^，,。；;：:！？!?、…—（）()“”\"「」『』《》\s]+")
BRACKETS = re.compile(r"（[^（）]*）|\([^()]*\)|“[^“”]*”|「[^「」]*」|《[^《》]*》")
ORDINAL = re.compile(
    r"^(?:[\s“”\"「『（(]*)(?:第[一二三四五六七八九十\d]+[，、,:：]?|其[一二三四五六七八九十][，、,:：]?"
    r"|[一二三四五六七八九十]+是|[（(]?[一二三四五六七八九十\d]+[）)、.．]|首先[，,]?|其次[，,]?|再次[，,]?|最后[，,]?)?\s*"
)


def add_command(commands, positive):
    p = commands.add_parser("style", help="文风体检", description="列出文风问题的位置，不打分")
    p.add_argument("paths", nargs="+", metavar="稿件", help="Markdown、txt 或报告文件夹")
    p.add_argument("--patterns", default=PATTERNS, metavar="文件", help="换一份词表（默认同目录的 patterns.json）")
    p.add_argument("--limit", type=positive, default=20, metavar="条", help="每类最多列几条（默认 20）")
    p.set_defaults(run=run)


# ---------- 词表 ----------

def load_patterns(path):
    name = os.path.basename(path)

    def bad(why):
        raise AuditError(f"{name} 有问题：{why}。")

    try:
        with open(path, encoding="utf-8-sig") as f:
            raw = json.load(f)
    except OSError as e:
        raise AuditError(f"读不了 {path}：{e.strerror}。")
    except json.JSONDecodeError as e:
        bad(f"第 {e.lineno} 行第 {e.colno} 列不是合规的 JSON")
    except UnicodeDecodeError:
        bad("不是 UTF-8")
    if not isinstance(raw, dict):
        bad("最外层要是一个对象")

    def section(key):
        value = raw.get(key)
        if value is None:
            bad(f"缺 {key}")
        if not isinstance(value, dict):
            bad(f"{key} 要是一个对象")
        if not isinstance(value.get("label"), str) or not value["label"].strip():
            bad(f"缺 {key}.label")
        return value

    def words(key, field):
        value = raw[key].get(field)
        if value is None:
            bad(f"缺 {key}.{field}")
        if not isinstance(value, list):
            bad(f"{key}.{field} 要是一组文字")
        for i, item in enumerate(value, 1):
            if not isinstance(item, str) or not item.strip():
                bad(f"{key}.{field} 第 {i} 条要是文字、不能空")
        return value

    def number(key, field):
        value = raw[key].get(field)
        if value is None:
            bad(f"缺 {key}.{field}")
        if isinstance(value, bool) or not isinstance(value, int) or value < 1:
            bad(f"{key}.{field} 要是正整数")
        return value

    def regexes(key):
        out = []
        for i, item in enumerate(words(key, "regexes"), 1):
            try:
                pattern = re.compile(item, re.IGNORECASE)
            except re.error as e:
                bad(f"{key}.regexes 第 {i} 条不是合规的正则（{e}）")
            if pattern.match(""):
                bad(f"{key}.regexes 第 {i} 条连空的都对得上")
            out.append(pattern)
        return out

    def one_of(items):
        # 长的在前；拉丁文字的两头要是词边界。空的一组什么都对不上
        parts = []
        for item in sorted(items, key=len, reverse=True):
            left = r"\b" if re.match(r"\w", item) and not IS_CJK.match(item) else ""
            right = r"\b" if re.search(r"\w$", item) and not IS_CJK.match(item[-1]) else ""
            parts.append(left + re.escape(item) + right)
        return re.compile("|".join(parts) or r"(?!)", re.IGNORECASE)

    labels = {key: section(key)["label"] for key in TYPES}
    return {
        "labels": labels,
        "cliche": [one_of(words("cliche", "phrases"))] + regexes("cliche"),
        "not_but": regexes("not_but"),
        "lead_colon": regexes("lead_colon"),
        "parallel": {
            "sentences": number("parallel", "min_sentences"),
            "chars": number("parallel", "start_chars"),
            "words": number("parallel", "start_words"),
            "markers": one_of(words("parallel", "markers")),
            "min_markers": number("parallel", "min_markers"),
        },
        "enumeration": {f: number("enumeration", f) for f in ("max_marks", "max_groups")},
        "long_modifier": {
            "max_chars": number("long_modifier", "max_chars"),
            "max_de": number("long_modifier", "max_de"),
            "breaks": one_of(words("long_modifier", "breaks")),
        },
    }


# ---------- 一段的字 ----------

class Passage:
    """一段里算正文的字，和每个字在原文的位置。"""

    def __init__(self, doc, block):
        self.doc = doc
        self.block = block
        masked = block.masked
        text, at = [], []
        for i, char in enumerate(masked):
            if char == HIDDEN:
                continue
            if char == "\n":
                # 段内换行：挨着汉字的不算空格
                near = text and IS_CJK.match(text[-1]) or IS_CJK.match(masked[i + 1:].lstrip(HIDDEN + " \t")[:1])
                if near:
                    continue
                char = " "
            text.append(char)
            at.append(block.start + i)
        self.text = "".join(text)
        self.at = at
        self.sentences = []
        start = 0
        for m in END.finditer(self.text):
            self._sentence(start, m.end())
            start = m.end()
        self._sentence(start, len(self.text))

    def _sentence(self, a, b):
        while a < b and self.text[a].isspace():
            a += 1
        while b > a and self.text[b - 1].isspace():
            b -= 1
        if a < b:
            self.sentences.append((a, b))

    def finding(self, kind, a, b, match=None, sentences=None):
        """[a, b) 是命中的字；`text` 是它所在的整句，太长就只留前后一截。"""
        first = max((s for s, e in self.sentences if s <= a), default=a)
        last = min((e for s, e in self.sentences if e >= b), default=b)
        first, last = max(first, a - 60), min(last, max(b, a + 60) + 60)
        raw = self.doc.text[self.at[first]:self.at[last - 1] + 1]
        out = {
            "type": kind,
            "file": self.doc.name,
            "line": self.doc.line(self.at[a]),
            "paragraph": self.block.paragraph,
            "match": match or self.text[a:b],
            "text": raw,
        }
        if sentences:
            out["sentences"] = sentences
        return out


# ---------- 六类 ----------

def matches(passage, patterns):
    """几条模式一起找，重叠的只留先出现、更长的。"""
    spans = sorted((m.span() for p in patterns for m in p.finditer(passage.text) if m.group()),
                   key=lambda s: (s[0], -s[1]))
    out, end = [], 0
    for a, b in spans:
        if a >= end:
            out.append((a, b))
            end = b
    return out


def find_phrases(passage, rules):
    colons = matches(passage, rules["lead_colon"])
    for a, b in colons:
        yield passage.finding("lead_colon", a, b)
    for a, b in matches(passage, rules["cliche"]):
        # 「需要指出的是：」已经按提示语冒号报了
        if not any(a < d and c < b for c, d in colons):
            yield passage.finding("cliche", a, b)
    for a, b in matches(passage, rules["not_but"]):
        yield passage.finding("not_but", a, b)


def _start(sentence, rule):
    if IS_CJK.match(sentence):
        head = re.match(f"[{HAN}]{{{rule['chars']}}}", sentence)
        return head and head.group()
    head = re.match(r"[A-Za-z]+(?:['’][a-z]+)?" + r"\s+[A-Za-z]+(?:['’][a-z]+)?" * (rule["words"] - 1) + r"\b", sentence)
    return head and " ".join(head.group().lower().split())


def _skeleton(sentence, rule):
    body = re.sub(r"[。；！？.;!?\s]+$", "", BRACKETS.sub("", sentence))
    marks = [m.group().lower() for m in re.finditer(rule["markers"].pattern + "|[，,、：:]", body, re.IGNORECASE)]
    if sum(m not in "，,、：:" for m in marks) < rule["min_markers"]:
        return None
    return "…".join(marks).replace("…，", "，").replace("…,", ",")


def find_parallel(passage, rules):
    rule = rules["parallel"]
    heads, frames = [], []
    for a, b in passage.sentences:
        sentence = ORDINAL.sub("", passage.text[a:b], count=1)
        heads.append(_start(sentence, rule))
        frames.append(_skeleton(sentence, rule))
    done = 0
    i = 0
    while i < len(heads):
        best = None
        for keys in (heads, frames):
            j = i
            while keys[i] and j < len(keys) and keys[j] == keys[i]:
                j += 1
            if j - i >= rule["sentences"] and (best is None or j > best[0]):
                best = (j, keys[i] + "…" if keys is heads else keys[i])
        if best and i >= done:
            done = best[0]
            yield passage.finding("parallel", passage.sentences[i][0], passage.sentences[done - 1][1],
                                  best[1], done - i)
            i = done
        else:
            i += 1


def find_enumeration(passage, rules):
    rule = rules["enumeration"]
    for a, b in passage.sentences:
        # 括号、引号、书名里的顿号不算；「一、」「1、」是编号
        body = BRACKETS.sub(lambda m: " " * len(m.group()), passage.text[a:b])
        body = re.sub(r"^\s*[一二三四五六七八九十\d]+、", lambda m: " " * len(m.group()), body)
        marks = [m.start() for m in re.finditer("、", body)]
        groups = sum("、" in part for part in re.split("[，,：:]", body))
        if len(marks) > rule["max_marks"] or groups > rule["max_groups"]:
            count = f"顿号 {len(marks)} 个"
            yield passage.finding("enumeration", a, b, count if groups < 2 else f"{count}，分在 {groups} 处")


def find_long_modifier(passage, rules):
    rule = rules["long_modifier"]
    for clause in CLAUSE.finditer(passage.text):
        text = clause.group()
        # 「的是」「的话」和句末的「的」后面没有被修饰的词
        ends = [m.start() for m in re.finditer(f"的(?=[{CJK}A-Za-z0-9])(?!是|话|确|士)", text)]
        if not ends:
            continue
        found = None
        for at in ends:
            begin = max((m.end() for m in rule["breaks"].finditer(text, 0, at)), default=0)
            # 一个英文词算两个字
            size = len(re.sub(r"[A-Za-z0-9.\-]+", "字字", text[begin:at]))
            if size > rule["max_chars"]:
                found = (begin, at + 1)
        if found is None and len(ends) > rule["max_de"]:
            found = (0, ends[-1] + 1)
        if found:
            yield passage.finding("long_modifier", clause.start() + found[0], clause.start() + found[1])


def run(args):
    rules = load_patterns(args.patterns)
    totals = dict.fromkeys(TYPES, 0)
    findings, files, skipped = [], [], []
    for path in collect(args.paths, deep=False):
        doc = read(path)
        files.append(doc.name)
        skipped += doc.skipped
        here = []
        for block in doc.blocks:
            # 引用块是别人的话；标题、表格不成句
            if block.kind in ("quote", "heading", "table"):
                continue
            passage = Passage(doc, block)
            for find in (find_phrases, find_parallel, find_enumeration, find_long_modifier):
                here += find(passage, rules)
        here.sort(key=lambda f: (f["line"], f["paragraph"], TYPES.index(f["type"])))
        for finding in here:
            totals[finding["type"]] += 1
            if totals[finding["type"]] <= args.limit:
                findings.append(finding)
    return {
        "files": files,
        "skipped": skipped,
        "counts": {key: {"label": rules["labels"][key], "total": totals[key], "listed": min(totals[key], args.limit)}
                   for key in TYPES},
        "findings": findings,
    }
